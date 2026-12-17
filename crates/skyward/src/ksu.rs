//! Installing a KernelSU module from a zip, on a thread of its own.
//!
//! A module's zip is not an update package: it holds a `module.prop` naming
//! it, the files it puts under `/data/adb/modules/<id>`, and usually a
//! `customize.sh` that sets permissions and unpacks what it carries.
//!
//! The installer is KernelSU's own, the script its `ksud` runs for a module
//! installed from the system: it is carried in the recovery, unpacked to the
//! module's folder and `customize.sh` is sourced with the environment it
//! expects. The zip's own `update-binary` is not run: it belongs to Magisk
//! and looks for `/data/adb/magisk/util_functions.sh`, which a KernelSU phone
//! does not have.
//!
//! The installer runs on a pseudo-terminal, and what it says is sent to the
//! page a line at a time, so the screen shows the install as it goes.

use anyhow::{Context, Result, bail};
use skyward_sys::worker::{self, Teller};
use std::fs::{self, File};
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

/// Set when the page asks the install to stop: the installer's process group
/// is ended, and the module it replaced is put back.
static STOP: AtomicBool = AtomicBool::new(false);

/// Ask the module install that is running to stop.
pub fn stop() {
    STOP.store(true, Ordering::Relaxed);
}

/// Where KernelSU keeps the modules it loads, one folder each.
const MODULES: &str = "/data/adb/modules";
/// Where a module is unpacked while it is installed.
const WORK: &str = "/tmp/ksu-work";
/// The shell the installer is run with: the zip's own shebang names a path
/// a recovery may not have.
const SHELL: &str = "/system/bin/sh";
/// KernelSU's module installer script, as `ksud` runs it: the functions a
/// module's `customize.sh` calls and the `install_module` that unpacks it.
const INSTALLER: &str = include_str!("ksu-installer.sh");

/// What installing a module came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    /// The folder it takes under [`MODULES`], which is its id.
    pub id: String,
    pub name: String,
    pub version: String,
}

/// What the page asks of the thread.
pub enum Job {
    Install(PathBuf),
}

/// What the thread tells the page.
pub enum Report {
    /// A line the install has to show.
    Print(String),
    /// The install is over: the module that went in, or why none did.
    Done(Box<Result<Installed, String>>),
}

pub struct Worker {
    inbox: Teller<Job>,
    worker: worker::Worker<Report>,
}

impl Worker {
    pub fn start() -> Result<Worker> {
        let (inbox, asked) = worker::telling().context("make the module installer's inbox")?;
        let worker = worker::Worker::start("ksu", move |tell| {
            loop {
                let mut fds = [libc::pollfd { fd: asked.fd(), events: libc::POLLIN, revents: 0 }];
                if unsafe { libc::poll(fds.as_mut_ptr(), 1, -1) } < 0 {
                    let e = std::io::Error::last_os_error();
                    if e.kind() == std::io::ErrorKind::Interrupted {
                        continue;
                    }
                    return;
                }
                for job in asked.take() {
                    match job {
                        Job::Install(zip) => {
                            let done = install(&zip, &tell);
                            tell.tell(Report::Done(Box::new(done.map_err(|e| format!("{e:#}")))));
                        }
                    }
                }
            }
        })?;
        Ok(Worker { inbox, worker })
    }

    pub fn install(&self, zip: PathBuf) {
        self.inbox.tell(Job::Install(zip));
    }

    pub fn told(&self) -> Vec<Report> {
        self.worker.events()
    }

    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }
}

/// Install the module `zip` holds, telling `tell` what the install says.
fn install(zip: &Path, tell: &Teller<Report>) -> Result<Installed> {
    STOP.store(false, Ordering::Relaxed);
    let say = |line: &str| {
        let _ = skyward_sys::kmsg(&format!("ksu: {line}"));
        tell.tell(Report::Print(line.to_string()));
    };
    let work = Path::new(WORK);
    let _ = fs::remove_dir_all(work);
    fs::create_dir_all(work).with_context(|| format!("make {}", work.display()))?;
    say(&format!("unpacking {}", zip.display()));
    unpack(zip, work)?;
    let prop = fs::read_to_string(work.join("module.prop")).context("the zip carries no module.prop, so it is not a module")?;
    let named = Named::of(&prop);
    if named.id.is_empty() {
        bail!("the module's module.prop names no id");
    }
    say(&format!("module {} {}", named.id, named.version));
    let at = Path::new(MODULES).join(&named.id);
    // What the module held before, kept beside it while the installer runs:
    // an install that does not end takes nothing of the old one with it, and
    // leaves nothing of the new one behind.
    let old = Path::new(MODULES).join(format!("{}.skyward-old", named.id));
    let _ = fs::remove_dir_all(&old);
    if at.is_dir() {
        fs::rename(&at, &old).with_context(|| format!("set {} aside", at.display()))?;
    }
    let done = (|| -> Result<()> {
        // The installer puts the module where KernelSU reads it; the zip's
        // own update-binary is Magisk's and is not run.
        run_installer(zip, work, &say)?;
        if !at.is_dir() {
            bail!("the module {} did not appear at {}", named.id, at.display());
        }
        // What the installer left is judged before the module is called
        // installed: its own module.prop has to name the module that was
        // asked for.
        let left = fs::read_to_string(at.join("module.prop")).with_context(|| {
            format!("the module {} left no module.prop at {}", named.id, at.display())
        })?;
        let after = Named::of(&left);
        if after.id != named.id {
            bail!("the installer left {} where {} was asked for", after.id, named.id);
        }
        // A module installed over an older one keeps the markers the old one
        // carried, which would leave it turned off or taken away at the next
        // start: an install is the module as its author shipped it.
        for marker in ["disable", "remove"] {
            let _ = fs::remove_file(at.join(marker));
        }
        // What KernelSU does after a module of its own went in: the update
        // mark, and the preinit files rebuilt for the next start. Those live
        // on /metadata, which the recovery keeps read-only.
        let _ = fs::write(at.join("update"), b"");
        let _ = skyward_vab::metadata_writable(true);
        let refresh = Command::new("/data/adb/ksud").args(["initrc", "refresh"]).status();
        let _ = skyward_vab::metadata_writable(false);
        if let Ok(status) = refresh
            && !status.success()
        {
            let _ = skyward_sys::kmsg(&format!("ksu: ksud initrc refresh ended with {status}"));
        }
        Ok(())
    })();
    match &done {
        Ok(()) => {
            let _ = fs::remove_dir_all(&old);
            let _ = fs::remove_dir_all(work);
            say(&format!("{} is installed at {}", named.id, at.display()));
        }
        Err(e) => {
            let _ = fs::remove_dir_all(&at);
            if old.is_dir() {
                let _ = fs::rename(&old, &at);
            }
            let _ = fs::remove_dir_all(work);
            let _ = skyward_sys::kmsg(&format!("ksu: {} did not go in; the module it replaced is back: {e:#}", named.id));
        }
    }
    done?;
    Ok(named.into())
}

/// What a module's `module.prop` says of it.
struct Named {
    id: String,
    name: String,
    version: String,
}

impl Named {
    fn of(prop: &str) -> Named {
        let mut named = Named { id: String::new(), name: String::new(), version: String::new() };
        for line in prop.lines() {
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim().to_string();
            match key.trim() {
                "id" => named.id = value,
                "name" => named.name = value,
                "version" => named.version = value,
                _ => {}
            }
        }
        if named.name.is_empty() {
            named.name = named.id.clone();
        }
        named
    }
}

impl From<Named> for Installed {
    fn from(named: Named) -> Installed {
        Installed { id: named.id, name: named.name, version: named.version }
    }
}

/// Every entry of `zip` under `into`, keeping the folders it names.
fn unpack(zip: &Path, into: &Path) -> Result<()> {
    let file = fs::File::open(zip).with_context(|| format!("open {}", zip.display()))?;
    let mut archive = zip::ZipArchive::new(file).with_context(|| format!("read {} as a zip", zip.display()))?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(name) = entry.enclosed_name() else { continue };
        let to = into.join(&name);
        if entry.is_dir() {
            fs::create_dir_all(&to).with_context(|| format!("make {}", to.display()))?;
            continue;
        }
        if let Some(folder) = to.parent() {
            fs::create_dir_all(folder).with_context(|| format!("make {}", folder.display()))?;
        }
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut bytes)?;
        fs::write(&to, &bytes).with_context(|| format!("write {}", to.display()))?;
        // A zip keeps whether an entry was executable, and the installer is.
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&to, fs::Permissions::from_mode(mode));
        }
    }
    Ok(())
}

/// Run the zip's own installer, which copies the module where KernelSU reads
/// it. Its words go to the page a line at a time, so the install shows as it
/// goes.
///
/// It runs on a pseudo-terminal of its own: a module whose installer asks a
/// question reads its answer from the terminal, and one that checks whether
/// it is on a terminal, or sets its output unbuffered, only behaves that way
/// when it is. The terminal's own words, the echo and the carriage returns,
/// are the installer's to send.
fn run_installer(zip: &Path, work: &Path, say: &dyn Fn(&str)) -> Result<()> {
    let (mut master, mut slave) = (-1, -1);
    let size = libc::winsize { ws_row: 40, ws_col: 100, ws_xpixel: 0, ws_ypixel: 0 };
    if unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), &size) } != 0 {
        return Err(std::io::Error::last_os_error()).context("open a pseudo-terminal for the installer");
    }
    let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
    let fd = master.as_raw_fd();
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } != 0
        || flags < 0
        || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } != 0
    {
        return Err(std::io::Error::last_os_error()).context("set the installer's terminal up");
    }
    // The script is read by the shell and then `install_module` runs, as
    // KernelSU runs it: the zip as `$0` and as `$ZIPFILE` for the unzipping.
    let script = format!("{INSTALLER}\ninstall_module\nexit 0\n");
    let mut command = Command::new(SHELL);
    command
        .arg("-c")
        .arg(script)
        .arg(zip)
        .current_dir(work)
        .env("TERM", "linux")
        .env("TMPDIR", "/dev/tmp")
        .env("ZIPFILE", zip)
        .env("MODULES", MODULES)
        .env("OUTFD", "1")
        // KernelSU's installer reads these to know where it is.
        .env("KSU", "true")
        .env("KSU_VER", "recovery")
        .env("KSU_VER_CODE", "30000")
        .env("KSU_KERNEL_VER_CODE", "30000")
        .stdin(Stdio::from(slave.try_clone().context("share the terminal")?))
        .stdout(Stdio::from(slave.try_clone().context("share the terminal")?))
        .stderr(Stdio::from(slave));
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut child = command.spawn().with_context(|| format!("start the installer for {}", zip.display()))?;
    let mut terminal = File::from(master);
    // The terminal may hand back less than a line: what is in hand is said up
    // to its last newline, and the rest waits for the next read.
    let mut pending: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match terminal.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                pending.extend_from_slice(&buf[..n]);
                while let Some(end) = pending.iter().position(|&b| b == b'\n' || b == b'\r') {
                    let line: Vec<u8> = pending.drain(..end).collect();
                    if matches!(pending.first(), Some(b'\n' | b'\r')) {
                        pending.remove(0);
                    }
                    let text = String::from_utf8_lossy(&line);
                    if let Some(text) = spoken(text.trim()) {
                        say(text);
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                if STOP.load(Ordering::Relaxed) {
                    // Its own session holds the installer and what it started
                    // — the key listeners included; the group goes together.
                    unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
                    let _ = child.wait();
                    bail!("the install was stopped");
                }
                if child.try_wait()?.is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) if e.raw_os_error() == Some(libc::EIO) => break,
            Err(e) => return Err(e).context("read the installer's terminal"),
        }
    }
    if !pending.is_empty() {
        let text = String::from_utf8_lossy(&pending);
        if let Some(text) = spoken(text.trim()) {
            say(text);
        }
    }
    let ended = child.wait().with_context(|| format!("wait for {}", zip.display()))?;
    if !ended.success() {
        bail!("the module's installer ended with {ended}");
    }
    Ok(())
}

/// What a line of the installer's output says on the page: its `ui_print`
/// protocol writes `ui_print <text>` and a bare `ui_print` after it, and the
/// rest of its words stand as they are.
fn spoken(line: &str) -> Option<&str> {
    if line.is_empty() || line == "ui_print" {
        return None;
    }
    Some(line.strip_prefix("ui_print ").unwrap_or(line))
}
