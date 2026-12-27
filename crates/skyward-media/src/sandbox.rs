//! Guarded launcher and IPC bridge for AERA's `aera-media` worker.
//!
//! The AERA Media runtime is a musl GStreamer program. It is kept in its
//! own mount namespace and chroot, given read-only internal storage, a
//! private `/tmp` and shared memory, and run as the media UID with only
//! the `media_rw` supplementary group. Video frames come back through a
//! sealed shared-memory fd; PCM goes to Skyward's existing AERA audio
//! bridge over the abstract socket the runtime already knows.

use crate::protocol::{frame_bytes, Kind, Message, FRAME_BYTES, FRAME_SLOTS, SHARED_BYTES};
use anyhow::{Context, Result};
use std::ffi::{CStr, CString};
use std::fs::{self, File};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicU64, Ordering};

const MEDIA_UID: libc::uid_t = 99092;
const MEDIA_GID: libc::gid_t = 99092;
const MEDIA_RW_GID: libc::gid_t = 1023;
const STDERR_CAP: usize = 16_384;
/// AERA gives its media jail these limits: 1 GiB of memory, 512 descriptors,
/// 192 tasks, no core and no output file over 64 MiB.
const MEMORY_LIMIT: u64 = 1_073_741_824;
const NOFILE_LIMIT: u64 = 512;
const NPROC_LIMIT: u64 = 192;
const FILE_SIZE_LIMIT: u64 = 64 * 1024 * 1024;
static CGROUP_ID: AtomicU64 = AtomicU64::new(0);

const MEDIA_ENV: &[&CStr] = &[
    c"PATH=/usr/bin:/bin",
    c"HOME=/tmp",
    c"TMPDIR=/tmp",
    c"LANG=C.UTF-8",
    c"LC_ALL=C.UTF-8",
    c"LD_LIBRARY_PATH=/usr/lib:/lib",
    c"GST_PLUGIN_SYSTEM_PATH=/usr/lib/gstreamer-1.0",
    c"GST_PLUGIN_SCANNER=/usr/libexec/gstreamer-1.0/gst-plugin-scanner",
    c"GST_REGISTRY=/tmp/gstreamer-registry.bin",
    c"GST_REGISTRY_REUSE_PLUGIN_SCANNER=no",
    c"XDG_RUNTIME_DIR=/tmp",
    c"XDG_CACHE_HOME=/tmp/cache",
    c"XDG_DATA_HOME=/tmp/data",
    c"XDG_CONFIG_HOME=/tmp/config",
    c"GSETTINGS_BACKEND=memory",
];

pub struct LaunchConfig {
    pub rootfs: PathBuf,
    pub work_dir: PathBuf,
}

pub struct MediaSession {
    child: libc::pid_t,
    sock: OwnedFd,
    stderr_fd: OwnedFd,
    stderr_buf: String,
    _memfd: OwnedFd,
    shm: *mut u8,
    memory: Option<MemoryGroup>,
}

/// The memory cgroup of one media process tree, removed when the session
/// ends. Skyward mounts the v1 memory controller itself when the recovery's
/// init did not.
struct MemoryGroup {
    dir: PathBuf,
}

impl MemoryGroup {
    fn create() -> Result<Self> {
        let root = memory_cgroup_root()?;
        let id = CGROUP_ID.fetch_add(1, Ordering::Relaxed);
        let dir = root.join(format!("skyward-media-{}-{id}", std::process::id()));
        fs::create_dir(&dir).with_context(|| format!("make memory cgroup {}", dir.display()))?;
        let group = Self { dir };
        fs::set_permissions(&group.dir, fs::Permissions::from_mode(0o700))?;
        fs::write(group.dir.join("memory.limit_in_bytes"), MEMORY_LIMIT.to_string())
            .with_context(|| format!("set memory limit in {}", group.dir.display()))?;
        let memsw = group.dir.join("memory.memsw.limit_in_bytes");
        if memsw.exists() {
            fs::write(&memsw, MEMORY_LIMIT.to_string())
                .with_context(|| format!("set memory+swap limit in {}", group.dir.display()))?;
        }
        Ok(group)
    }

    fn procs(&self) -> Result<CString> {
        cstr(&self.dir.join("cgroup.procs"))
    }
}

impl Drop for MemoryGroup {
    fn drop(&mut self) {
        for _ in 0..20 {
            if fs::remove_dir(&self.dir).is_ok() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    }
}

fn memory_cgroup_root() -> Result<PathBuf> {
    for root in ["/dev/memcg", "/sys/fs/cgroup/memory"] {
        let root = PathBuf::from(root);
        if root.join("memory.limit_in_bytes").is_file() && root.join("cgroup.procs").is_file() {
            return Ok(root);
        }
    }
    let root = PathBuf::from("/dev/memcg");
    fs::create_dir_all(&root).with_context(|| format!("make {}", root.display()))?;
    if !root.join("memory.limit_in_bytes").is_file() {
        let mounted = unsafe {
            libc::mount(
                c"none".as_ptr(),
                c"/dev/memcg".as_ptr(),
                c"cgroup".as_ptr(),
                libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC,
                c"memory".as_ptr().cast(),
            )
        };
        if mounted != 0 && !root.join("memory.limit_in_bytes").is_file() {
            return Err(std::io::Error::last_os_error()).context("mount the memory cgroup");
        }
    }
    if !root.join("memory.limit_in_bytes").is_file() {
        anyhow::bail!("the kernel has no memory cgroup controller at /dev/memcg");
    }
    Ok(root)
}

// SAFETY: `shm` points at an `OwnedFd`-backed memfd kept alive until Drop
// (`munmap`), and is read by the single owner of this session.
unsafe impl Send for MediaSession {}

struct ChildMounts {
    rootfs: CString,
    jail: CString,
    jail_tmp: CString,
    jail_proc: CString,
    jail_dev_shm: CString,
    jail_sdcard: CString,
    dev_targets: [CString; 4],
}

impl ChildMounts {
    fn prepare(rootfs: &Path, jail: &Path) -> Result<Self> {
        Ok(Self {
            rootfs: cstr(rootfs)?,
            jail: cstr(jail)?,
            jail_tmp: cstr(&jail.join("tmp"))?,
            jail_proc: cstr(&jail.join("proc"))?,
            jail_dev_shm: cstr(&jail.join("dev/shm"))?,
            jail_sdcard: cstr(&jail.join("sdcard"))?,
            dev_targets: [
                cstr(&jail.join("dev/null"))?,
                cstr(&jail.join("dev/zero"))?,
                cstr(&jail.join("dev/urandom"))?,
                cstr(&jail.join("dev/random"))?,
            ],
        })
    }
}

impl MediaSession {
    /// Start `aera-media` against `cfg.rootfs`. The child keeps fds 3
    /// (shared pixels) and 4 (sequenced control socket).
    pub fn spawn(cfg: &LaunchConfig) -> Result<Self> {
        fs::create_dir_all(&cfg.work_dir).with_context(|| format!("make {}", cfg.work_dir.display()))?;
        let rootfs = fs::canonicalize(&cfg.rootfs).context("resolve the media runtime")?;
        if !rootfs.join("usr/bin/aera-media").is_file() {
            anyhow::bail!("the media runtime has no usr/bin/aera-media");
        }
        if !Path::new("/sdcard").is_dir() {
            anyhow::bail!("internal storage is not available to the media player");
        }
        let jail = cfg.work_dir.join("jail");
        prepare_stubs(&rootfs, &jail)?;
        let memory = MemoryGroup::create()?;
        let cgroup_procs = memory.procs()?;
        let filter = crate::seccomp::policy();

        let memfd = create_shared_memfd()?;
        let shm = unsafe {
            libc::mmap(
                ptr::null_mut(),
                SHARED_BYTES,
                libc::PROT_READ,
                libc::MAP_SHARED,
                memfd.as_raw_fd(),
                0,
            )
        };
        if shm == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error()).context("mmap the media frame memfd");
        }

        let mut sv = [-1i32; 2];
        if unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_SEQPACKET | libc::SOCK_CLOEXEC, 0, sv.as_mut_ptr()) } != 0 {
            unsafe { libc::munmap(shm.cast(), SHARED_BYTES) };
            return Err(std::io::Error::last_os_error()).context("socketpair for media IPC");
        }
        // SAFETY: socketpair returned two valid descriptors on success.
        let parent_sock = unsafe { OwnedFd::from_raw_fd(sv[0]) };
        let child_sock = unsafe { OwnedFd::from_raw_fd(sv[1]) };

        let mut err_pipe = [-1i32; 2];
        if unsafe { libc::pipe2(err_pipe.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            unsafe { libc::munmap(shm.cast(), SHARED_BYTES) };
            return Err(std::io::Error::last_os_error()).context("pipe for media stderr");
        }
        // SAFETY: pipe2 returned two valid descriptors on success.
        let stderr_rd = unsafe { OwnedFd::from_raw_fd(err_pipe[0]) };
        let stderr_wr = unsafe { OwnedFd::from_raw_fd(err_pipe[1]) };

        set_nonblocking(parent_sock.as_raw_fd(), "media IPC socket")?;
        set_nonblocking(stderr_rd.as_raw_fd(), "media stderr pipe")?;
        let memfd_src = dup_above(memfd.as_raw_fd(), "media frame memfd")?;
        let sock_src = dup_above(child_sock.as_raw_fd(), "media IPC socket")?;

        // Prepare every path before fork: the child allocates nothing.
        let mounts = ChildMounts::prepare(&rootfs, &jail)?;

        let pid = unsafe { libc::fork() };
        if pid < 0 {
            unsafe { libc::munmap(shm.cast(), SHARED_BYTES) };
            return Err(std::io::Error::last_os_error()).context("fork media launcher");
        }
        if pid == 0 {
            child_exec(
                &mounts,
                memfd_src.as_raw_fd(),
                sock_src.as_raw_fd(),
                stderr_wr.as_raw_fd(),
                &filter,
                cgroup_procs.as_ptr(),
            );
        }

        // The parent keeps only its side of the channels and the memfd it
        // maps; every child-side descriptor is closed here.
        drop(child_sock);
        drop(stderr_wr);
        drop(memfd_src);
        drop(sock_src);
        Ok(Self {
            child: pid,
            sock: parent_sock,
            stderr_fd: stderr_rd,
            stderr_buf: String::new(),
            _memfd: memfd,
            shm: shm.cast(),
            memory: Some(memory),
        })
    }

    pub fn fd(&self) -> RawFd {
        self.sock.as_raw_fd()
    }

    pub fn send(&mut self, message: &Message) -> Result<()> {
        let bytes = message.as_bytes();
        let rc = unsafe { libc::send(self.sock.as_raw_fd(), bytes.as_ptr().cast(), bytes.len(), libc::MSG_NOSIGNAL) };
        if rc != bytes.len() as isize {
            return Err(std::io::Error::last_os_error()).context("send media IPC message");
        }
        Ok(())
    }

    pub fn try_recv(&mut self) -> Result<Option<Message>> {
        let mut buf = [0u8; std::mem::size_of::<Message>()];
        let rc = unsafe {
            libc::recv(
                self.sock.as_raw_fd(),
                buf.as_mut_ptr().cast(),
                buf.len(),
                libc::MSG_DONTWAIT | libc::MSG_TRUNC,
            )
        };
        if rc < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::WouldBlock {
                return Ok(None);
            }
            if err.kind() == std::io::ErrorKind::Interrupted {
                return self.try_recv();
            }
            return Err(self.why_it_ended().context(err));
        }
        if rc == 0 {
            return Err(self.why_it_ended());
        }
        let msg = Message::from_bytes(&buf[..rc as usize]).context("invalid media IPC packet")?;
        if !msg.is_valid(true) {
            anyhow::bail!("invalid media IPC packet from the worker");
        }
        Ok(Some(msg))
    }

    /// Copy frame `slot` (0 or 1) out of the shared memfd. The frame is
    /// stored as sent by the worker: BGRA, ready for `Canvas::blit_argb*`.
    pub fn copy_frame(&self, slot: u32, width: u32, height: u32) -> Result<Vec<u8>> {
        let bytes = frame_bytes(width as i32, height as i32).context("the media worker sent an invalid frame size")?;
        let index = slot as usize % FRAME_SLOTS;
        let offset = index * FRAME_BYTES;
        if offset + bytes as usize > SHARED_BYTES {
            anyhow::bail!("media frame {slot} lies outside the shared buffer");
        }
        let source = unsafe { std::slice::from_raw_parts(self.shm.add(offset), bytes as usize) };
        Ok(source.to_vec())
    }

    pub fn drain_stderr(&mut self) {
        let mut chunk = [0u8; 1024];
        loop {
            let n = unsafe { libc::read(self.stderr_fd.as_raw_fd(), chunk.as_mut_ptr().cast(), chunk.len()) };
            if n <= 0 {
                break;
            }
            if self.stderr_buf.len() < STDERR_CAP {
                let text = String::from_utf8_lossy(&chunk[..n as usize]);
                for ch in text.chars() {
                    if self.stderr_buf.len() + ch.len_utf8() > STDERR_CAP {
                        break;
                    }
                    self.stderr_buf.push(ch);
                }
            }
        }
    }

    pub fn take_stderr(&mut self) -> String {
        self.drain_stderr();
        self.stderr_buf.trim().replace('\n', " | ")
    }

    /// Why the worker is no longer there to be read, as far as this end
    /// can tell: what it wrote as it went, and the code it ended with.
    fn why_it_ended(&mut self) -> anyhow::Error {
        let status = self.wait_brief_exit();
        let log = self.take_stderr();
        match (status, log.is_empty()) {
            (Some(code), false) => anyhow::anyhow!("media worker exited ({code}): {log}"),
            (Some(code), true) => anyhow::anyhow!("media worker exited ({code}), and said nothing"),
            (None, false) => anyhow::anyhow!("media worker said: {log}"),
            (None, true) => anyhow::anyhow!("media worker is gone, and said nothing"),
        }
    }

    fn wait_brief_exit(&mut self) -> Option<i32> {
        for _ in 0..10 {
            if let Some(code) = self.poll_exit() {
                return Some(code);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        None
    }

    pub fn poll_exit(&mut self) -> Option<i32> {
        if self.child <= 0 {
            return None;
        }
        let mut status = 0;
        let waited = unsafe { libc::waitpid(self.child, &mut status, libc::WNOHANG) };
        if waited == self.child {
            self.child = 0;
            return Some(if libc::WIFEXITED(status) {
                libc::WEXITSTATUS(status)
            } else if libc::WIFSIGNALED(status) {
                -libc::WTERMSIG(status)
            } else {
                -1
            });
        }
        None
    }
}

impl Drop for MediaSession {
    fn drop(&mut self) {
        let _ = self.send(&Message::new(Kind::Close));
        unsafe { libc::munmap(self.shm.cast(), SHARED_BYTES) };
        let child = self.child;
        if child > 0 {
            let mut exited = false;
            for _ in 0..20 {
                if self.poll_exit().is_some() {
                    exited = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            // The child starts a session of its own, and seccomp keeps its
            // descendants in that process group. Kill the group even if the
            // leader has already gone, so no plugin scanner outlives it.
            unsafe {
                libc::kill(-child, libc::SIGKILL);
                if !exited {
                    libc::kill(child, libc::SIGKILL);
                    let mut status = 0;
                    libc::waitpid(child, &mut status, 0);
                }
            }
            self.child = 0;
        }
        // Removing the group after the process tree has gone also makes its
        // 1 GiB allowance available to the next Media session.
        self.memory.take();
    }
}

fn prepare_stubs(rootfs: &Path, jail: &Path) -> Result<()> {
    for rel in ["tmp", "proc", "dev", "dev/shm", "etc", "sdcard"] {
        let dir = rootfs.join(rel);
        fs::create_dir_all(&dir).with_context(|| format!("create stub {rel}"))?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755))
            .with_context(|| format!("chmod stub {}", dir.display()))?;
    }
    for dev in ["dev/null", "dev/zero", "dev/urandom", "dev/random"] {
        let p = rootfs.join(dev);
        if !p.exists() {
            File::create(&p).with_context(|| format!("create stub {}", p.display()))?;
        }
        fs::set_permissions(&p, fs::Permissions::from_mode(0o644))?;
    }
    fs::set_permissions(rootfs, fs::Permissions::from_mode(0o755))
        .with_context(|| format!("chmod {}", rootfs.display()))?;
    fs::create_dir_all(jail).with_context(|| format!("make {}", jail.display()))?;
    fs::set_permissions(jail, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

fn create_shared_memfd() -> Result<OwnedFd> {
    let name = CString::new("aera-media").expect("literal has no NUL");
    let fd = unsafe { libc::syscall(libc::SYS_memfd_create, name.as_ptr(), libc::MFD_ALLOW_SEALING) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error()).context("memfd_create");
    }
    // SAFETY: memfd_create succeeded and returned a new fd.
    let owned = unsafe { OwnedFd::from_raw_fd(fd as RawFd) };
    if unsafe { libc::ftruncate(owned.as_raw_fd(), SHARED_BYTES as libc::off_t) } != 0 {
        return Err(std::io::Error::last_os_error()).context("ftruncate media memfd");
    }
    let seals = libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_SEAL;
    let _ = unsafe { libc::fcntl(owned.as_raw_fd(), libc::F_ADD_SEALS, seals) };
    Ok(owned)
}

fn set_nonblocking(fd: RawFd, what: &str) -> Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } != 0 {
        return Err(std::io::Error::last_os_error()).with_context(|| format!("set {what} nonblocking"));
    }
    Ok(())
}

fn dup_above(fd: RawFd, what: &str) -> Result<OwnedFd> {
    let moved = unsafe { libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 10) };
    if moved < 0 {
        return Err(std::io::Error::last_os_error()).with_context(|| format!("duplicate {what} above the stdio descriptors"));
    }
    // SAFETY: fcntl returned a new descriptor.
    Ok(unsafe { OwnedFd::from_raw_fd(moved) })
}

fn cstr(path: &Path) -> Result<CString> {
    CString::new(path.as_os_str().as_bytes()).with_context(|| format!("invalid path {}", path.display()))
}

unsafe fn fail_child(msg: &[u8], code: i32) -> ! {
    unsafe {
        let _ = libc::write(2, msg.as_ptr().cast(), msg.len());
        libc::_exit(code);
    }
}

unsafe fn mount(src: *const libc::c_char, dst: *const libc::c_char, fstype: *const libc::c_char, flags: libc::c_ulong, data: *const libc::c_void) -> bool {
    unsafe { libc::mount(src, dst, fstype, flags, data.cast()) == 0 }
}

/// Put this process (the media worker) into its memory cgroup. The child
/// has not dropped privileges yet, so the write is permitted.
unsafe fn join_cgroup(procs: *const libc::c_char) -> bool {
    unsafe {
        let fd = libc::open(procs, libc::O_WRONLY | libc::O_CLOEXEC);
        if fd < 0 {
            return false;
        }
        let data = b"0\n";
        let written = libc::write(fd, data.as_ptr().cast(), data.len());
        libc::close(fd);
        written == data.len() as isize
    }
}

fn child_exec(
    mounts: &ChildMounts,
    memfd: RawFd,
    sock: RawFd,
    stderr_wr: RawFd,
    filter: &[libc::sock_filter],
    cgroup_procs: *const libc::c_char,
) -> ! {
    unsafe {
        // The worker's stderr is what says why GStreamer or a plugin did
        // not come up; stdout is made the same so nothing disappears.
        if libc::dup2(stderr_wr, 1) != 1 || libc::dup2(stderr_wr, 2) != 2 {
            fail_child(b"media: setting stderr failed\n", 100);
        }
        if libc::setsid() < 0 {
            fail_child(b"media: setsid failed\n", 107);
        }
        // recovery leaves its children at oom_score_adj -1000. The memory
        // cgroup can then find no killable process when the media worker
        // reaches its 1 GiB limit, and the kernel retries the OOM killer
        // over and over. AERA's media jail is normally killable; restore
        // that before the privileges used to set it are dropped.
        let oom_path = c"/proc/self/oom_score_adj";
        let fd = libc::open(oom_path.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
        if fd < 0 {
            fail_child(b"media: opening oom_score_adj failed\n", 112);
        }
        let score = b"1000\n";
        let mut written = 0usize;
        while written < score.len() {
            let n = libc::write(fd, score[written..].as_ptr().cast(), score.len() - written);
            if n <= 0 {
                if n < 0 && *libc::__errno() == libc::EINTR {
                    continue;
                }
                libc::close(fd);
                fail_child(b"media: setting oom_score_adj failed\n", 112);
            }
            written += n as usize;
        }
        libc::close(fd);
        let limits = [
            (libc::RLIMIT_NOFILE, NOFILE_LIMIT),
            (libc::RLIMIT_NPROC, NPROC_LIMIT),
            (libc::RLIMIT_CORE, 0),
            (libc::RLIMIT_FSIZE, FILE_SIZE_LIMIT),
        ];
        for (resource, value) in limits {
            let limit = libc::rlimit { rlim_cur: value as libc::rlim_t, rlim_max: value as libc::rlim_t };
            if libc::setrlimit(resource, &limit) != 0 {
                fail_child(b"media: setting resource limits failed\n", 108);
            }
        }
        if !join_cgroup(cgroup_procs) {
            fail_child(b"media: joining the memory cgroup failed\n", 109);
        }

        if libc::unshare(libc::CLONE_NEWNS) != 0 {
            fail_child(b"media: unshare(CLONE_NEWNS) failed\n", 91);
        }
        if !mount(ptr::null(), c"/".as_ptr(), ptr::null(), libc::MS_REC | libc::MS_PRIVATE, ptr::null()) {
            fail_child(b"media: mount private failed\n", 92);
        }
        if !mount(mounts.rootfs.as_ptr(), mounts.jail.as_ptr(), ptr::null(), libc::MS_BIND, ptr::null()) {
            fail_child(b"media: bind runtime failed\n", 93);
        }

        const TMPFS_FLAGS: libc::c_ulong = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC;
        const ROOT_FLAGS: libc::c_ulong = libc::MS_NOSUID | libc::MS_NODEV | libc::MS_NOEXEC | libc::MS_RDONLY;
        if !mount(c"tmpfs".as_ptr(), mounts.jail_tmp.as_ptr(), c"tmpfs".as_ptr(), TMPFS_FLAGS, c"mode=1777,size=512m".as_ptr().cast()) {
            fail_child(b"media: /tmp mount failed\n", 94);
        }
        if !mount(c"tmpfs".as_ptr(), mounts.jail_dev_shm.as_ptr(), c"tmpfs".as_ptr(), TMPFS_FLAGS, c"mode=1777,size=128m".as_ptr().cast()) {
            fail_child(b"media: /dev/shm mount failed\n", 95);
        }
        if !mount(c"proc".as_ptr(), mounts.jail_proc.as_ptr(), c"proc".as_ptr(), ROOT_FLAGS, c"hidepid=2".as_ptr().cast()) {
            fail_child(b"media: /proc mount failed\n", 96);
        }

        // Stock storage is read-only to the player, including every mount
        // below it; nothing it reads can be written back to the phone.
        if !mount(c"/sdcard".as_ptr(), mounts.jail_sdcard.as_ptr(), ptr::null(), libc::MS_BIND, ptr::null()) {
            fail_child(b"media: /sdcard bind failed\n", 97);
        }
        if !mount(ptr::null(), mounts.jail_sdcard.as_ptr(), ptr::null(), libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY, ptr::null()) {
            fail_child(b"media: /sdcard read-only mount failed\n", 98);
        }

        for (src, dst) in [
            (c"/dev/null", &mounts.dev_targets[0]),
            (c"/dev/zero", &mounts.dev_targets[1]),
            (c"/dev/urandom", &mounts.dev_targets[2]),
            (c"/dev/random", &mounts.dev_targets[3]),
        ] {
            if !mount(src.as_ptr(), dst.as_ptr(), ptr::null(), libc::MS_BIND, ptr::null()) {
                fail_child(b"media: device bind failed\n", 99);
            }
        }
        if !mount(ptr::null(), mounts.jail.as_ptr(), ptr::null(), libc::MS_BIND | libc::MS_REMOUNT | libc::MS_RDONLY, ptr::null()) {
            fail_child(b"media: runtime read-only mount failed\n", 100);
        }
        if libc::chroot(mounts.jail.as_ptr()) != 0 || libc::chdir(c"/".as_ptr()) != 0 {
            fail_child(b"media: chroot failed\n", 101);
        }

        for cap in 0..=40 {
            if libc::prctl(libc::PR_CAPBSET_DROP, cap, 0, 0, 0) != 0 && *libc::__errno() != libc::EINVAL {
                fail_child(b"media: dropping capabilities failed\n", 102);
            }
        }
        if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
            fail_child(b"media: no_new_privs failed\n", 103);
        }
        let group = MEDIA_RW_GID;
        if libc::setgroups(1, &group) != 0
            || libc::setresgid(MEDIA_GID, MEDIA_GID, MEDIA_GID) != 0
            || libc::setresuid(MEDIA_UID, MEDIA_UID, MEDIA_UID) != 0
        {
            fail_child(b"media: dropping uid and group failed\n", 104);
        }

        if libc::dup2(memfd, 3) != 3 || libc::dup2(sock, 4) != 4 {
            fail_child(b"media: dup2(3/4) failed\n", 105);
        }
        // Only stdio, the pixels and the control socket remain.
        for fd in 5..1024 {
            libc::close(fd);
        }
        let _ = libc::fcntl(3, libc::F_SETFD, 0);
        let _ = libc::fcntl(4, libc::F_SETFD, 0);

        if !crate::seccomp::install(filter) {
            fail_child(b"media: installing the seccomp filter failed\n", 110);
        }
        if libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) != 0 {
            fail_child(b"media: clearing dumpable failed\n", 111);
        }

        let envp: [*const libc::c_char; MEDIA_ENV.len() + 1] = [
            MEDIA_ENV[0].as_ptr(),
            MEDIA_ENV[1].as_ptr(),
            MEDIA_ENV[2].as_ptr(),
            MEDIA_ENV[3].as_ptr(),
            MEDIA_ENV[4].as_ptr(),
            MEDIA_ENV[5].as_ptr(),
            MEDIA_ENV[6].as_ptr(),
            MEDIA_ENV[7].as_ptr(),
            MEDIA_ENV[8].as_ptr(),
            MEDIA_ENV[9].as_ptr(),
            MEDIA_ENV[10].as_ptr(),
            MEDIA_ENV[11].as_ptr(),
            MEDIA_ENV[12].as_ptr(),
            MEDIA_ENV[13].as_ptr(),
            MEDIA_ENV[14].as_ptr(),
            ptr::null(),
        ];
        let argv: [*const libc::c_char; 3] = [c"/usr/bin/aera-media".as_ptr(), c"aera-media".as_ptr(), ptr::null()];
        libc::execve(c"/usr/bin/aera-media".as_ptr(), argv.as_ptr(), envp.as_ptr());
        fail_child(b"media: execve aera-media failed\n", 106);
    }
}
