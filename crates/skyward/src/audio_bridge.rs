//! The silent side of AERA's browser audio bridge.
//!
//! The AERA runtime's GStreamer audio sink sends every browser video's PCM to
//! a root-owned abstract Unix socket. Without a listener the sink's start
//! fails and a video's GStreamer pipeline never plays. Skyward has no sound
//! backend of its own, so this bridge accepts the stream and drains it, the
//! same narrow fallback AERA keeps for devices without recovery audio.
//! Playback continues without sound.

use std::io::{ErrorKind, Read};
use std::os::unix::io::FromRawFd;
use std::os::unix::net::UnixListener;
use std::sync::OnceLock;
use std::thread;

/// The name AERA's `autoaudiosink` connects to, in the abstract namespace.
const SOCKET_NAME: &[u8] = b"aera-browser-audio-v1";

static STARTED: OnceLock<()> = OnceLock::new();
static CONNECTED: OnceLock<()> = OnceLock::new();

/// Start the root-owned bridge once, before the browser can open a video.
pub fn start() {
    STARTED.get_or_init(|| {
        if let Err(e) = thread::Builder::new().name("browser-audio".into()).spawn(serve) {
            let _ = skyward_sys::kmsg(&format!("browser audio bridge did not start: {e}"));
        }
    });
}

fn serve() {
    let listener = match listen() {
        Ok(listener) => listener,
        Err(e) => {
            let _ = skyward_sys::kmsg(&format!("browser audio bridge could not listen: {e}"));
            return;
        }
    };
    let _ = skyward_sys::kmsg("browser audio: silent bridge listening");
    for client in listener.incoming() {
        match client {
            Ok(mut client) => {
                if CONNECTED.set(()).is_ok() {
                    let _ = skyward_sys::kmsg("browser audio: sink connected");
                }
                // One GStreamer pipeline opens one stream. Draining each on
                // its own thread keeps a stalled client from holding the
                // next one out.
                if let Err(e) = thread::Builder::new().name("browser-audio-pcm".into()).spawn(move || {
                    let mut buffer = [0u8; 8192];
                    loop {
                        match client.read(&mut buffer) {
                            Ok(0) => break,
                            Ok(_) => {}
                            Err(e) if e.kind() == ErrorKind::Interrupted => {}
                            Err(_) => break,
                        }
                    }
                }) {
                    let _ = skyward_sys::kmsg(&format!("browser audio client did not start: {e}"));
                }
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
}

fn listen() -> std::io::Result<UnixListener> {
    // Android's std does not expose abstract addresses, so this one socket
    // is made with the libc call and then handed to a UnixListener.
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    address.sun_family = libc::AF_UNIX as _;
    unsafe {
        std::ptr::copy_nonoverlapping(
            SOCKET_NAME.as_ptr() as *const libc::c_char,
            address.sun_path.as_mut_ptr().add(1),
            SOCKET_NAME.len(),
        );
    }
    let length = (std::mem::offset_of!(libc::sockaddr_un, sun_path) + 1 + SOCKET_NAME.len()) as libc::socklen_t;
    if unsafe { libc::bind(fd, &address as *const _ as *const libc::sockaddr, length) } != 0 {
        let error = std::io::Error::last_os_error();
        unsafe { libc::close(fd) };
        return Err(error);
    }
    if unsafe { libc::listen(fd, 16) } != 0 {
        let error = std::io::Error::last_os_error();
        unsafe { libc::close(fd) };
        return Err(error);
    }
    Ok(unsafe { UnixListener::from_raw_fd(fd) })
}
