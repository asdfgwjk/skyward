//! Background worker bridging the sandboxed WebKit browser with Skyward's UI loop.

use anyhow::{Context, Result, ensure};
use skyward_browser::protocol::{normalize_address, Kind, Message, FRAME_BYTES};
use skyward_browser::runtime::{self, PrepareStage};
use skyward_browser::sandbox::{self, BrowserSession, LaunchConfig};
use skyward_net::http::Servers;
use skyward_sys::worker;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};

const SDCARD_BROWSER_DIR: &str = "Download/Skyward";
const PROFILE_DIR: &str = "/data/skyward/browser/profile";
const DEFAULT_HOME_URL: &str = skyward_ui::app::BROWSER_HOME_URL;
/// Where the browser starts if the loopback home page cannot be served.
const FALLBACK_HOME_URL: &str = "https://www.bing.com";
const FRAME_POOL_CAP: usize = 3;

pub fn start_page_html(desktop: bool) -> String {
    // Tiles point at the mobile host outright in mobile mode:
    // a tile tap navigates inside the page, where no address-bar
    // rewrite stands between the tap and the desktop host.
    let pick = |mobile: &'static str, desk: &'static str| if desktop { desk } else { mobile };
    let links: [(&str, &str); 12] = [
        ("百度", pick("https://m.baidu.com/", "https://www.baidu.com/")),
        ("哔哩哔哩", pick("https://m.bilibili.com/", "https://www.bilibili.com/")),
        ("知乎", "https://www.zhihu.com/"),
        ("微博", pick("https://m.weibo.cn/", "https://weibo.com/")),
        ("京东", pick("https://m.jd.com/", "https://www.jd.com/")),
        ("淘宝", pick("https://m.taobao.com/", "https://www.taobao.com/")),
        ("网易新闻", pick("https://3g.163.com/", "https://www.163.com/")),
        ("GitHub", "https://github.com/"),
        ("抖音", "https://www.douyin.com/"),
        ("小红书", "https://www.xiaohongshu.com/"),
        ("搜狐", pick("https://m.sohu.com/", "https://www.sohu.com/")),
        ("新浪", pick("https://sina.cn/", "https://www.sina.com.cn/")),
    ];
    let search_action = pick("https://m.baidu.com/s", "https://www.baidu.com/s");
    let mut tiles = String::new();
    for (name, url) in links {
        tiles.push_str(&format!("<a class=tile href=\"{url}\">{name}</a>"));
    }
    format!(
        "<!DOCTYPE html><html lang=zh-CN><head><meta charset=utf-8>\
<meta name=viewport content=\"width=device-width,initial-scale=1\">\
<title>Skyward 浏览器</title><style>\
*{{box-sizing:border-box}}\
body{{font-family:sans-serif;margin:0;padding:6vw 4vw;background:#f3f3f3;color:#111;overflow-x:hidden}}\
h1{{font-size:7vw;margin:2vw 0 5vw;white-space:nowrap}}\
form{{display:flex;gap:3vw}}\
input{{flex:1;min-width:0;font-size:4.2vw;padding:3.5vw 5vw;border:0;border-radius:999px;background:#fff;outline:none}}\
button{{flex:none;font-size:4.2vw;padding:3.5vw 6vw;border:0;border-radius:999px;background:#4a80f7;color:#fff;white-space:nowrap}}\
.grid{{display:grid;grid-template-columns:1fr 1fr;gap:3vw;margin-top:6vw}}\
.tile{{display:block;padding:6vw 2vw;background:#fff;border-radius:4vw;color:#111;text-decoration:none;font-size:4.6vw;text-align:center;white-space:nowrap;overflow:hidden}}\
p{{color:#888;font-size:3.4vw;margin-top:6vw;line-height:1.6}}\
</style></head><body><h1>Skyward 浏览器</h1>\
<form action=\"{search_action}\" method=get>\
<input name=wd type=search placeholder=\"搜索或输入网址\" autocomplete=off>\
<button type=submit>搜索</button></form>\
<div class=grid>{tiles}</div>\
<p>点上方地址栏可输入任意网址；底部边缘上滑退出浏览器。</p>\
</body></html>"
    )
}


type FramePool = Arc<Mutex<Vec<Vec<u8>>>>;

pub enum Event {
    Phase(skyward_ui::app::BrowserPhase),
    Status { progress: u8, can_back: bool, can_forward: bool, uri: String, error: Option<String> },
    Frame(Arc<Vec<u8>>),
    Keyboard(bool),
    DownloadStarted { id: u32, name: String },
    DownloadProgress { id: u32, name: String, percent: u8, received_kib: u64, total_kib: u64 },
    DownloadFinished { id: u32, name: String },
    DownloadFailed { id: u32, error: String },
    DownloadCancelled { id: u32, name: String },
    Failed(String),
}

pub struct Worker {
    stop: Arc<AtomicBool>,
    cmds: mpsc::Sender<skyward_ui::app::BrowserCmd>,
    cmd_wake: OwnedFd,
    pool: FramePool,
    worker: worker::Worker<Event>,
}

impl Worker {
    pub fn start(data_open: bool, servers: Servers, zoom: u32) -> Result<Self> {
        let efd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        if efd < 0 {
            return Err(std::io::Error::last_os_error()).context("create browser command eventfd");
        }
        // SAFETY: `eventfd` returned a valid descriptor owned by this struct.
        let cmd_wake = unsafe { OwnedFd::from_raw_fd(efd) };
        let wake_rd = cmd_wake.as_raw_fd();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();
        let pool: FramePool = Arc::new(Mutex::new(Vec::with_capacity(FRAME_POOL_CAP)));
        let pool_bg = pool.clone();
        let (tx, rx) = mpsc::channel();

        let worker = worker::Worker::start("browser", move |tell| {
            let work_dir = Path::new(skyward_sys::RUN).join("browser");
            if let Err(err) = run_worker(data_open, &work_dir, servers, zoom, &stop_bg, &tell, wake_rd, rx, &pool_bg) && !stop_bg.load(Ordering::Relaxed) {
                // Why the browser did not come up goes to the kernel log as
                // well: the screen shows as much as fits, and the worker's
                // own words are longer than that.
                let _ = skyward_sys::kmsg(&format!("the browser did not come up: {err:#}"));
                tell.tell(Event::Failed(format!("{err:#}")));
            }
        })?;

        Ok(Self { stop, cmds: tx, cmd_wake, pool, worker })
    }

    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }

    pub fn events(&self) -> Vec<Event> {
        self.worker.events()
    }

    pub fn recycle(&self, arc: Arc<Vec<u8>>) {
        if let Ok(buf) = Arc::try_unwrap(arc)
            && buf.len() == FRAME_BYTES
        {
            let mut pool = self.pool.lock().expect("frame pool lock not poisoned");
            if pool.len() < FRAME_POOL_CAP {
                pool.push(buf);
            }
        }
    }

    pub fn send(&self, cmd: skyward_ui::app::BrowserCmd) {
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

#[allow(clippy::too_many_arguments)]
fn run_worker(
    data_open: bool,
    work_dir: &Path,
    servers: Servers,
    zoom: u32,
    stop: &AtomicBool,
    tell: &worker::Teller<Event>,
    wake_fd: RawFd,
    rx: mpsc::Receiver<skyward_ui::app::BrowserCmd>,
    pool: &FramePool,
) -> Result<()> {
    let (cache_path, downloads_dir, profile_dir) = if data_open {
        let dl = Path::new(skyward_crypto::data::SDCARD).join(SDCARD_BROWSER_DIR);
        let prof = PathBuf::from(PROFILE_DIR);
        sandbox::ensure_storage_dirs(&dl, &prof)?;
        let cache = dl.join("runtime.xz");
        (Some(cache), Some(dl), Some(prof))
    } else {
        (None, None, None)
    };

    let rootfs = runtime::prepare_runtime(cache_path.as_deref(), work_dir, servers.clone(), stop, &mut |stage| {
        let phase = match stage {
            PrepareStage::CheckingCache => skyward_ui::app::BrowserPhase::Checking,
            PrepareStage::Downloading { done, total } => skyward_ui::app::BrowserPhase::Downloading { done, total },
            PrepareStage::Unpacking { done, total } => skyward_ui::app::BrowserPhase::Unpacking { done, total },
        };
        tell.tell(Event::Phase(phase));
    })?;

    if stop.load(Ordering::Relaxed) {
        return Ok(());
    }
    tell.tell(Event::Phase(skyward_ui::app::BrowserPhase::Starting));
    ensure_gpu();

    let dns_servers = servers.lock().expect("DNS servers lock not poisoned").clone();
    let mut session = BrowserSession::spawn(&LaunchConfig {
        rootfs,
        work_dir: work_dir.to_path_buf(),
        downloads_dir,
        profile_dir,
        dns_servers,
    })?;
    let home = browser_home_url();
    session.send(&Message::with_text(Kind::Open, &home)?)?;
    let mut zoom_message = Message::new(Kind::SetZoom);
    zoom_message.value = zoom.clamp(50, 300);
    session.send(&zoom_message)?;

    let mut fds = [
        libc::pollfd { fd: session.fd(), events: libc::POLLIN, revents: 0 },
        libc::pollfd { fd: wake_fd, events: libc::POLLIN, revents: 0 },
    ];

    while !stop.load(Ordering::Relaxed) {
        let rc = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, 500) };
        if rc < 0 {
            let err = std::io::Error::last_os_error();
            if err.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err).context("poll browser IPC");
        }

        if fds[1].revents & libc::POLLIN != 0 {
            let mut val: u64 = 0;
            while unsafe { libc::read(wake_fd, (&mut val as *mut u64).cast(), std::mem::size_of::<u64>()) } > 0 {}
            let mut pending_move: Option<(i32, i32)> = None;
            for cmd in rx.try_iter() {
                if let skyward_ui::app::BrowserCmd::TouchMove(x, y) = cmd {
                    pending_move = Some((x, y));
                } else {
                    if let Some((mx, my)) = pending_move.take() {
                        dispatch_cmd(&session, skyward_ui::app::BrowserCmd::TouchMove(mx, my), tell)?;
                    }
                    dispatch_cmd(&session, cmd, tell)?;
                }
            }
            if let Some((mx, my)) = pending_move {
                dispatch_cmd(&session, skyward_ui::app::BrowserCmd::TouchMove(mx, my), tell)?;
            }
        }

        if fds[0].revents & (libc::POLLIN | libc::POLLERR | libc::POLLHUP) != 0 {
            let mut latest_frame: Option<u32> = None;
            while let Some(msg) = session.try_recv()? {
                if matches!(msg.kind(), Some(Kind::Frame)) {
                    if let Some(prev) = latest_frame.replace(msg.sequence) {
                        let mut ack = Message::new(Kind::Ack);
                        ack.sequence = prev;
                        session.send(&ack)?;
                    }
                } else {
                    handle_worker_msg(&msg, tell)?;
                }
            }
            if let Some(seq) = latest_frame {
                let mut rgba = pool
                    .lock()
                    .expect("frame pool lock not poisoned")
                    .pop()
                    .unwrap_or_else(|| vec![0u8; FRAME_BYTES]);
                session.copy_frame_rgba(seq, &mut rgba);
                let mut ack = Message::new(Kind::Ack);
                ack.sequence = seq;
                session.send(&ack)?;
                tell.tell(Event::Frame(Arc::new(rgba)));
            }
        }

        session.drain_stderr();

        if let Some(code) = session.poll_exit() {
            if !stop.load(Ordering::Relaxed) {
                let log = session.take_stderr();
                if log.is_empty() {
                    anyhow::bail!("browser worker exited ({code})");
                }
                anyhow::bail!("browser worker exited ({code}): {log}");
            }
            break;
        }
    }
    Ok(())
}

fn dispatch_cmd(session: &BrowserSession, cmd: skyward_ui::app::BrowserCmd, tell: &worker::Teller<Event>) -> Result<()> {
    use skyward_ui::app::BrowserCmd;
    let msg = match cmd {
        BrowserCmd::Open(raw) => {
            let Some(url) = normalize_address(&raw) else {
                tell.tell(Event::Status {
                    progress: 0,
                    can_back: false,
                    can_forward: false,
                    uri: raw,
                    error: Some("Only HTTP and HTTPS addresses are supported.".into()),
                });
                return Ok(());
            };
            Message::with_text(Kind::Open, &url)?
        }
        BrowserCmd::Back => Message::new(Kind::Back),
        BrowserCmd::Forward => Message::new(Kind::Forward),
        BrowserCmd::Reload => Message::new(Kind::Reload),
        BrowserCmd::Stop => Message::new(Kind::Stop),
        BrowserCmd::TouchDown(x, y) => {
            let mut m = Message::new(Kind::TouchDown);
            m.x = x;
            m.y = y;
            m
        }
        BrowserCmd::TouchMove(x, y) => {
            let mut m = Message::new(Kind::TouchMove);
            m.x = x;
            m.y = y;
            m
        }
        BrowserCmd::TouchUp(x, y) => {
            let mut m = Message::new(Kind::TouchUp);
            m.x = x;
            m.y = y;
            m
        }
        BrowserCmd::Key(code) => {
            let mut m = Message::new(Kind::Key);
            m.value = code;
            m
        }
        BrowserCmd::CancelDownload(id) => {
            let mut m = Message::new(Kind::DownloadCancel);
            m.sequence = id;
            m
        }
        BrowserCmd::SetZoom(percent) => {
            let mut m = Message::new(Kind::SetZoom);
            m.value = percent.clamp(50, 300);
            m
        }
        BrowserCmd::FingerDown(id, x, y) => {
            let mut m = Message::new(Kind::TouchDown);
            m.value = id.min(1);
            m.x = x;
            m.y = y;
            m
        }
        BrowserCmd::FingerMove(id, x, y) => {
            let mut m = Message::new(Kind::TouchMove);
            m.value = id.min(1);
            m.x = x;
            m.y = y;
            m
        }
        BrowserCmd::FingerUp(id, x, y) => {
            let mut m = Message::new(Kind::TouchUp);
            m.value = id.min(1);
            m.x = x;
            m.y = y;
            m
        }
    };
    session.send(&msg)
}

/// The browser's start page, served on loopback for the AERA browser's
/// home. The page is the one the old browser wrote and loaded: a search
/// box and the sites a first open is likely to want. Its foot now names the
/// bottom-edge gesture the AERA page has: minimize, not exit.
fn browser_home_url() -> String {
    static STARTED: std::sync::OnceLock<Result<(), String>> = std::sync::OnceLock::new();
    match STARTED.get_or_init(|| start_home_server().map_err(|e| format!("{e:#}"))) {
        Ok(()) => DEFAULT_HOME_URL.to_string(),
        Err(e) => {
            let _ = skyward_sys::kmsg(&format!("the browser home page could not start: {e}"));
            FALLBACK_HOME_URL.to_string()
        }
    }
}

fn start_home_server() -> Result<()> {
    // The loopback interface is not always up in recovery; bring it up
    // before the page served on 127.0.0.1 is requested.
    if !Command::new("/system/bin/ifconfig").args(["lo", "up"]).status().is_ok_and(|status| status.success()) {
        let _ = Command::new("/system/bin/toybox").args(["ifconfig", "lo", "up"]).status();
    }
    let port = DEFAULT_HOME_URL
        .strip_prefix("http://127.0.0.1:")
        .and_then(|rest| rest.split('/').next())
        .and_then(|port| port.parse::<u16>().ok())
        .context("the browser home URL must name a port on 127.0.0.1")?;
    let listener = TcpListener::bind(("127.0.0.1", port)).with_context(|| format!("bind 127.0.0.1:{port} for the browser home"))?;
    let html = Arc::new(
        start_page_html(false)
            .replace("底部边缘上滑退出浏览器", "底部边缘上滑最小化浏览器"),
    );
    std::thread::Builder::new()
        .name("browser-home".into())
        .spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let _ = serve_home(&mut stream, &html);
            }
        })
        .context("start the browser home page server")?;
    let _ = skyward_sys::kmsg(&format!("browser: the start page is served at {DEFAULT_HOME_URL}"));
    Ok(())
}

fn serve_home(stream: &mut TcpStream, html: &str) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(1)))?;
    stream.set_write_timeout(Some(Duration::from_secs(1)))?;
    let mut request = [0u8; 2048];
    let n = stream.read(&mut request).unwrap_or(0);
    let request = String::from_utf8_lossy(&request[..n]);
    let path = request.lines().next().and_then(|line| line.split_whitespace().nth(1)).unwrap_or("/");
    let (status, body, content_type) = if path == "/" || path == "/start.html" {
        ("200 OK", html, "text/html; charset=utf-8")
    } else {
        ("404 Not Found", "Not found", "text/plain; charset=utf-8")
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )?;
    stream.write_all(body.as_bytes())?;
    stream.flush()
}

fn handle_worker_msg(msg: &Message, tell: &worker::Teller<Event>) -> Result<()> {
    match msg.kind() {
        Some(Kind::Status) => {
            tell.tell(Event::Status {
                progress: msg.value.min(100) as u8,
                can_back: msg.x != 0,
                can_forward: msg.y != 0,
                uri: msg.text_str().to_string(),
                error: None,
            });
        }
        Some(Kind::Error) => {
            let err = msg.text_str();
            // WebKit emits "Frame load interrupted" when handing a link response to the download manager.
            if err != "Frame load interrupted" {
                tell.tell(Event::Status {
                    progress: 0,
                    can_back: false,
                    can_forward: false,
                    uri: String::new(),
                    error: Some(err.to_string()),
                });
            }
        }
        Some(Kind::KeyboardShow) => {
            tell.tell(Event::Keyboard(msg.value > 0));
        }
        Some(Kind::KeyboardHide) => {
            tell.tell(Event::Keyboard(false));
        }
        Some(Kind::DownloadStarted) => {
            tell.tell(Event::DownloadStarted {
                id: msg.sequence,
                name: msg.text_str().to_string(),
            });
        }
        Some(Kind::DownloadProgress) => {
            tell.tell(Event::DownloadProgress {
                id: msg.sequence,
                name: msg.text_str().to_string(),
                percent: msg.x.clamp(0, 100) as u8,
                received_kib: u64::from(msg.value),
                total_kib: msg.y.max(0) as u64,
            });
        }
        Some(Kind::DownloadFinished) => {
            tell.tell(Event::DownloadFinished {
                id: msg.sequence,
                name: msg.text_str().to_string(),
            });
        }
        Some(Kind::DownloadFailed) => {
            tell.tell(Event::DownloadFailed {
                id: msg.sequence,
                error: msg.text_str().to_string(),
            });
        }
        Some(Kind::DownloadCancelled) => {
            tell.tell(Event::DownloadCancelled {
                id: msg.sequence,
                name: msg.text_str().to_string(),
            });
        }
        _ => {}
    }
    Ok(())
}

/// Make the GPU usable before the sandboxed browser starts.
///
/// The recovery kernel does not bring the GPU up on its own: the driver is a
/// `vendor_dlkm` module, and its firmware lives in the vendor image's
/// `firmware` directory, which the vfat `firmware_mnt` mount hides from the
/// kernel's search path. Turnip opens `/dev/kgsl-3d0`, so copy the GPU's
/// firmware out of the vendor image into `/lib/firmware` and load the module
/// before the jail is built.
fn ensure_gpu() {
    use std::os::unix::fs::PermissionsExt;

    let node = Path::new("/dev/kgsl-3d0");
    if opens(node) {
        let _ = fs::set_permissions(node, fs::Permissions::from_mode(0o666));
        return;
    }
    if let Err(e) = prepare_gpu() {
        let _ = skyward_sys::kmsg(&format!("browser: the GPU is not ready: {e:#}"));
        return;
    }
    // devtmpfs makes the node while the driver probes; give it a moment.
    for _ in 0..20 {
        if opens(node) {
            let _ = fs::set_permissions(node, fs::Permissions::from_mode(0o666));
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = skyward_sys::kmsg("browser: /dev/kgsl-3d0 still does not open; the page will say so");
}

/// Copy the GPU's firmware out of the vendor image and load `msm_kgsl`.
fn prepare_gpu() -> Result<()> {
    let firmware = Path::new("/lib/firmware");
    fs::create_dir_all(firmware).with_context(|| format!("make {}", firmware.display()))?;

    // The vendor image is mounted at /vendor, but its `firmware` directory is
    // covered by the firmware_mnt vfat mount; mount the image once more at a
    // private point and copy what the GPU driver asks for.
    if let Some(source) = block_source_of("/vendor") {
        let mount_point = Path::new("/skyward/run/vendor");
        fs::create_dir_all(mount_point).with_context(|| format!("make {}", mount_point.display()))?;
        let _ = Command::new("/system/bin/umount").arg(mount_point).status();
        let mounted = Command::new("/system/bin/mount")
            .arg("-o")
            .arg("ro")
            .arg(&source)
            .arg(mount_point)
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
        if mounted {
            if let Err(e) = copy_gpu_firmware(&mount_point.join("firmware"), firmware) {
                let _ = skyward_sys::kmsg(&format!("browser: copying the GPU firmware: {e:#}"));
            }
            let _ = Command::new("/system/bin/umount").arg(mount_point).status();
        } else {
            let _ = skyward_sys::kmsg(&format!("browser: could not mount {source} at {}", mount_point.display()));
        }
    }
    // Some devices expose the files directly; take them when they are there.
    if !has_gpu_firmware(firmware) {
        let _ = copy_gpu_firmware(Path::new("/vendor/firmware"), firmware);
    }
    // The kernel's compiled-in search path does not always include
    // /lib/firmware; the loader's own path parameter does.
    let _ = fs::write("/sys/module/firmware_class/parameters/path", firmware.to_string_lossy().as_bytes());

    if !module_loaded("msm_kgsl") {
        let module = ["/vendor_dlkm/lib/modules/msm_kgsl.ko", "/vendor/lib/modules/msm_kgsl.ko"]
            .into_iter()
            .map(Path::new)
            .find(|path| path.is_file())
            .context("no msm_kgsl.ko under /vendor_dlkm/lib/modules or /vendor/lib/modules")?;
        let status = Command::new("/system/bin/insmod")
            .arg(module)
            .status()
            .with_context(|| format!("run insmod {}", module.display()))?;
        ensure!(status.success(), "insmod {} failed ({status})", module.display());
    }
    Ok(())
}

/// Whether a device node can be opened for reading and writing.
fn opens(path: &Path) -> bool {
    fs::OpenOptions::new().read(true).write(true).open(path).is_ok()
}

/// Whether `/proc/modules` lists a module.
fn module_loaded(name: &str) -> bool {
    fs::read_to_string("/proc/modules")
        .map(|modules| modules.lines().any(|line| line.split(' ').next() == Some(name)))
        .unwrap_or(false)
}

/// The block device behind a mount point, from `/proc/mounts`.
fn block_source_of(target: &str) -> Option<String> {
    let mounts = fs::read_to_string("/proc/mounts").ok()?;
    for line in mounts.lines() {
        let mut fields = line.split_whitespace();
        let source = fields.next()?;
        let point = fields.next()?;
        if point == target && source.starts_with("/dev/block/") {
            return Some(source.to_string());
        }
    }
    None
}

/// Whether the directory holds at least one file the GPU driver asks for.
fn has_gpu_firmware(dir: &Path) -> bool {
    fs::read_dir(dir)
        .map(|entries| entries.flatten().any(|entry| is_gpu_firmware(&entry.file_name().to_string_lossy())))
        .unwrap_or(false)
}

/// Copy the files the GPU driver asks for; returns how many were new.
fn copy_gpu_firmware(from: &Path, to: &Path) -> Result<usize> {
    use std::os::unix::fs::PermissionsExt;

    let mut copied = 0;
    let entries = fs::read_dir(from).with_context(|| format!("read {}", from.display()))?;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        if !is_gpu_firmware(&name.to_string_lossy()) {
            continue;
        }
        let dest = to.join(&name);
        if dest.is_file() {
            continue;
        }
        fs::copy(entry.path(), &dest).with_context(|| format!("copy {} to {}", entry.path().display(), dest.display()))?;
        let _ = fs::set_permissions(&dest, fs::Permissions::from_mode(0o644));
        copied += 1;
    }
    Ok(copied)
}

/// The names the Adreno driver asks the firmware loader for.
fn is_gpu_firmware(name: &str) -> bool {
    name.ends_with("_sqe.fw")
        || name.ends_with("_aqe.fw")
        || name.starts_with("gmu_gen")
        || name.ends_with("_gmu.bin")
        || name.contains("_zap.")
}
