//! Background worker bridging the guarded AERA Media runtime with Skyward's
//! UI loop: the library scan, runtime preparation, playback control, and
//! frames and status events coming back.

use anyhow::{Context, Result};
use skyward_media::protocol::{frame_bytes, frame_slot, Kind, Message};
use skyward_media::runtime::{self, PrepareStage};
use skyward_media::sandbox::{LaunchConfig, MediaSession};
use skyward_media::scan;
use skyward_net::http::Servers;
use skyward_sys::worker;
use skyward_ui::app::{MediaCmd, MediaFile, MediaPhase};
use std::fs;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};

const SDCARD_MEDIA_DIR: &str = "Download/Skyward/media";
const POLL_MS: i32 = 500;

pub enum Event {
    Phase(MediaPhase),
    Library(Vec<MediaFile>),
    Frame { width: u32, height: u32, bgra: Arc<Vec<u8>> },
    Thumbnail { token: u32, width: u32, height: u32, bgra: Arc<Vec<u8>> },
    Status { playing: bool, position_ms: i64, duration_ms: i64 },
    Error(String),
    Failed(String),
}

pub struct Worker {
    stop: Arc<AtomicBool>,
    cmds: mpsc::Sender<MediaCmd>,
    cmd_wake: OwnedFd,
    worker: worker::Worker<Event>,
}

impl Worker {
    pub fn start(data_open: bool, servers: Servers) -> Result<Self> {
        if !data_open {
            anyhow::bail!("internal storage is not open");
        }
        let efd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        if efd < 0 {
            return Err(std::io::Error::last_os_error()).context("create media command eventfd");
        }
        // SAFETY: eventfd returned a valid descriptor owned by this struct.
        let cmd_wake = unsafe { OwnedFd::from_raw_fd(efd) };
        let wake_rd = cmd_wake.as_raw_fd();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let (tx, rx) = mpsc::channel();
        let worker = worker::Worker::start("media", move |tell| {
            let work_dir = Path::new(skyward_sys::RUN).join("media");
            if let Err(err) = run_worker(data_open, &work_dir, servers, &stop_bg, &tell, wake_rd, rx)
                && !stop_bg.load(Ordering::Relaxed)
            {
                let _ = skyward_sys::kmsg(&format!("the media player did not come up: {err:#}"));
                tell.tell(Event::Failed(format!("{err:#}")));
            }
        })?;
        Ok(Self { stop, cmds: tx, cmd_wake, worker })
    }

    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }

    pub fn events(&self) -> Vec<Event> {
        self.worker.events()
    }

    pub fn send(&self, cmd: MediaCmd) {
        if self.cmds.send(cmd).is_ok() {
            let one: u64 = 1;
            unsafe { libc::write(self.cmd_wake.as_raw_fd(), (&one as *const u64).cast(), std::mem::size_of::<u64>()) };
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        let one: u64 = 1;
        unsafe { libc::write(self.cmd_wake.as_raw_fd(), (&one as *const u64).cast(), std::mem::size_of::<u64>()) };
    }
}

fn ensure_media_dirs(directory: &Path) -> Result<()> {
    fs::create_dir_all(directory).with_context(|| format!("make {}", directory.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

fn prepare_cache(data_open: bool) -> Result<Option<PathBuf>> {
    if !data_open {
        return Ok(None);
    }
    let parent = Path::new(skyward_crypto::data::SDCARD).join("Download/Skyward");
    fs::create_dir_all(&parent).with_context(|| format!("make {}", parent.display()))?;
    let directory = Path::new(skyward_crypto::data::SDCARD).join(SDCARD_MEDIA_DIR);
    ensure_media_dirs(&directory)?;
    let cache = directory.join("runtime.xz");
    if cache.is_file() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&cache, fs::Permissions::from_mode(0o644));
        }
    }
    Ok(Some(cache))
}

fn run_worker(
    data_open: bool,
    work_dir: &Path,
    servers: Servers,
    stop: &AtomicBool,
    tell: &worker::Teller<Event>,
    wake_fd: RawFd,
    rx: mpsc::Receiver<MediaCmd>,
) -> Result<()> {
    fs::create_dir_all(work_dir).with_context(|| format!("make {}", work_dir.display()))?;
    tell.tell(Event::Phase(MediaPhase::Checking));

    let scanned = scan::scan_media();
    let _ = skyward_sys::kmsg(&format!("media library: {} item(s)", scanned.len()));
    tell.tell(Event::Library(
        scanned
            .into_iter()
            .map(|file| MediaFile { path: file.path, name: file.name, video: file.video })
            .collect(),
    ));
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }

    let cache = prepare_cache(data_open)?;
    let rootfs = runtime::prepare_runtime(cache.as_deref(), work_dir, servers, stop, &mut |stage| {
        let phase = match stage {
            PrepareStage::CheckingCache => MediaPhase::Checking,
            PrepareStage::Downloading { done, total } => MediaPhase::Downloading { done, total },
            PrepareStage::Unpacking { done, total } => MediaPhase::Unpacking { done, total },
        };
        tell.tell(Event::Phase(phase));
    })?;
    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    tell.tell(Event::Phase(MediaPhase::Starting));
    let mut session = MediaSession::spawn(&LaunchConfig { rootfs, work_dir: work_dir.to_path_buf() })?;
    let _ = skyward_sys::kmsg("media worker ready: seccomp, 1 GiB memory cgroup, rlimits and OOM kill enabled");
    tell.tell(Event::Phase(MediaPhase::Ready));

    let mut fds = [
        libc::pollfd { fd: session.fd(), events: libc::POLLIN, revents: 0 },
        libc::pollfd { fd: wake_fd, events: libc::POLLIN, revents: 0 },
    ];
    let mut commands = Vec::new();
    let mut current: Option<String> = None;
    while !stop.load(Ordering::Relaxed) {
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, POLL_MS) };
        if rc < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err).context("poll media IPC");
        }
        if fds[1].revents & libc::POLLIN != 0 {
            let mut val: u64 = 0;
            while unsafe { libc::read(wake_fd, (&mut val as *mut u64).cast(), std::mem::size_of::<u64>()) } > 0 {}
            commands.extend(rx.try_iter());
        }
        for cmd in commands.drain(..) {
            dispatch(&mut session, cmd, tell, &mut current)?;
        }
        if fds[0].revents & (libc::POLLIN | libc::POLLERR | libc::POLLHUP) != 0 {
            while let Some(msg) = session.try_recv()? {
                let Some(kind) = msg.kind() else { continue };
                match kind {
                    Kind::Frame | Kind::ThumbnailFrame => {
                        let (width, height) = (msg.x, msg.y);
                        if frame_bytes(width, height).is_none() {
                            session.send(&Message::new(Kind::Close))?;
                            anyhow::bail!("the media worker sent a frame with invalid dimensions");
                        }
                        let slot = frame_slot(msg.sequence) as u32;
                        let pixels = session.copy_frame(slot, width as u32, height as u32)?;
                        let mut ack = Message::new(Kind::Ack);
                        ack.sequence = msg.sequence;
                        session.send(&ack)?;
                        if kind == Kind::ThumbnailFrame {
                            tell.tell(Event::Thumbnail {
                                token: msg.position_ms as u32,
                                width: width as u32,
                                height: height as u32,
                                bgra: Arc::new(pixels),
                            });
                        } else {
                            tell.tell(Event::Frame {
                                width: width as u32,
                                height: height as u32,
                                bgra: Arc::new(pixels),
                            });
                        }
                    }
                    Kind::Status | Kind::Ended => {
                        tell.tell(Event::Status {
                            playing: kind == Kind::Status && msg.value != 0,
                            position_ms: msg.position_ms,
                            duration_ms: msg.duration_ms,
                        });
                    }
                    Kind::Error => {
                        let why = msg.text_str().to_string();
                        let _ = skyward_sys::kmsg(&format!(
                            "media playback error for {}: {why}",
                            current.as_deref().unwrap_or("(nothing)")
                        ));
                        tell.tell(Event::Error(why));
                    }
                    _ => {}
                }
            }
        }
        session.drain_stderr();
        if let Some(code) = session.poll_exit() {
            if !stop.load(Ordering::Relaxed) {
                let log = session.take_stderr();
                if log.is_empty() {
                    anyhow::bail!("media worker exited ({code})");
                }
                anyhow::bail!("media worker exited ({code}): {log}");
            }
            break;
        }
    }
    Ok(())
}

fn dispatch(
    session: &mut MediaSession,
    cmd: MediaCmd,
    tell: &worker::Teller<Event>,
    current: &mut Option<String>,
) -> Result<()> {
    let message = match cmd {
        MediaCmd::Open(path) => {
            if !path.starts_with("/sdcard/") {
                tell.tell(Event::Error("Invalid media path".into()));
                return Ok(());
            }
            let _ = skyward_sys::kmsg(&format!("media open: {path}"));
            *current = Some(path.clone());
            Message::with_text(Kind::Open, &path)?
        }
        MediaCmd::Play => Message::new(Kind::Play),
        MediaCmd::Pause => Message::new(Kind::Pause),
        MediaCmd::SeekRelative(seconds) => {
            let mut msg = Message::new(Kind::SeekRelative);
            msg.x = seconds as i32;
            msg
        }
        MediaCmd::Thumbnail { path, token } => {
            if !path.starts_with("/sdcard/") {
                return Ok(());
            }
            let mut msg = Message::with_text(Kind::Thumbnail, &path)?;
            msg.x = token as i32;
            msg
        }
    };
    session.send(&message)
}

