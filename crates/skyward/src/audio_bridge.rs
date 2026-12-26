//! The quiet side of AERA's browser audio bridge, with an A2DP source when
//! a Bluetooth headset is available.
//!
//! The AERA runtime's GStreamer audio sink sends every browser video's PCM to
//! a root-owned abstract Unix socket. Without a listener the sink's start
//! fails and a video's GStreamer pipeline never plays. Skyward accepts the
//! stream; when BlueALSA has a connected A2DP source PCM, it forwards the
//! fixed 48 kHz stereo S16LE audio there, and otherwise drains it silently.

use std::collections::VecDeque;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::io::FromRawFd;
use std::os::unix::net::UnixListener;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::OnceLock;
use std::thread;
use std::time::{Duration, Instant};

/// The name AERA's `autoaudiosink` connects to, in the abstract namespace.
const SOCKET_NAME: &[u8] = b"aera-browser-audio-v1";
/// The BlueALSA command that opens a PCM for raw audio on stdin.
const BLUEALSA_CLI: &str = "/usr/bin/bluealsa-cli";
const DEBIAN_LIBS: &str = "/usr/lib/aarch64-linux-gnu";
/// The browser fixes its PCM stream to these parameters.
const BROWSER_RATE: u32 = 48_000;
const BROWSER_CHANNELS: u32 = 2;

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
    let _ = skyward_sys::kmsg("browser audio: bridge listening");
    for client in listener.incoming() {
        match client {
            Ok(mut client) => {
                if CONNECTED.set(()).is_ok() {
                    let _ = skyward_sys::kmsg("browser audio: sink connected");
                }
                // One GStreamer pipeline opens one stream. Each is played to
                // the connected A2DP headset, if BlueALSA has one, and
                // drained otherwise; its own thread keeps a stalled client
                // from holding the next one out.
                if let Err(e) = thread::Builder::new().name("browser-audio-pcm".into()).spawn(move || {
                    let mut sink = A2dp::open();
                    // If no headset was connected when the video started,
                    // or the headset dropped and came back, look for its
                    // PCM again while the stream continues.
                    let mut retry_at = Instant::now() + Duration::from_secs(2);
                    let mut buffer = [0u8; 8192];
                    loop {
                        match client.read(&mut buffer) {
                            Ok(0) => break,
                            Ok(n) => {
                                if sink.is_none() && Instant::now() >= retry_at {
                                    sink = A2dp::open();
                                    retry_at = Instant::now() + Duration::from_secs(2);
                                }
                                if let Some(a2dp) = sink.as_mut()
                                    && !a2dp.write(&buffer[..n])
                                {
                                    let _ = skyward_sys::kmsg("browser audio: the A2DP stream ended");
                                    sink = None;
                                    retry_at = Instant::now() + Duration::from_secs(2);
                                }
                            }
                            Err(e) if e.kind() == ErrorKind::Interrupted => {}
                            Err(_) => break,
                        }
                    }
                    if let Some(a2dp) = sink {
                        a2dp.finish();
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


/// A BlueALSA A2DP source PCM that can be written to.
struct A2dp {
    child: Child,
    stdin: ChildStdin,
    resampler: Option<Resampler>,
}

/// One BlueALSA PCM the daemon lists.
#[derive(Default)]
struct PcmInfo {
    path: String,
    transport: Option<String>,
    mode: Option<String>,
    format: Option<String>,
    channels: Option<u32>,
    rate: Option<u32>,
}

impl PcmInfo {
    fn note(&mut self, key: &str, value: &str) {
        let value = value.trim();
        match key {
            "Transport" => self.transport = Some(value.to_string()),
            "Mode" => self.mode = Some(value.to_string()),
            "Format" => self.format = Some(value.to_string()),
            "Channels" => self.channels = value.parse().ok(),
            "Sampling" => self.rate = value.split_whitespace().next().and_then(|n| n.parse().ok()),
            _ => {}
        }
    }

    fn into_pcm(self) -> Option<(String, u32)> {
        let source = self.transport.as_deref() == Some("A2DP-source");
        let sink = self.mode.as_deref() == Some("sink");
        let format = self.format.as_deref() == Some("S16_LE");
        let channels = self.channels == Some(BROWSER_CHANNELS);
        let rate = self.rate?;
        (source && sink && format && channels && (rate == 44_100 || rate == BROWSER_RATE))
            .then_some((self.path, rate))
    }
}

/// Find a connected A2DP source PCM and its sample rate.
fn a2dp_pcm() -> Option<(String, u32)> {
    let out = Command::new(BLUEALSA_CLI)
        .args(["-v", "list-pcms"])
        .env("LD_LIBRARY_PATH", DEBIAN_LIBS)
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut current: Option<PcmInfo> = None;
    let mut picked = None;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with("/org/bluealsa/") {
            if let Some(pcm) = current.take().and_then(PcmInfo::into_pcm)
                && picked.is_none()
            {
                picked = Some(pcm);
            }
            current = Some(PcmInfo { path: line.to_string(), ..PcmInfo::default() });
        } else if let Some(info) = current.as_mut()
            && let Some((key, value)) = line.split_once(':')
        {
            info.note(key.trim(), value);
        }
    }
    if let Some(pcm) = current.and_then(PcmInfo::into_pcm)
        && picked.is_none()
    {
        picked = Some(pcm);
    }
    picked
}

impl A2dp {
    fn open() -> Option<Self> {
        let (path, rate) = match a2dp_pcm() {
            Some(pcm) => pcm,
            None => return None,
        };
        let mut child = Command::new(BLUEALSA_CLI)
            .args(["open", &path])
            .env("LD_LIBRARY_PATH", DEBIAN_LIBS)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let stdin = child.stdin.take()?;
        let _ = skyward_sys::kmsg(&format!("browser audio: A2DP source {path} at {rate} Hz"));
        Some(Self {
            child,
            stdin,
            resampler: (rate != BROWSER_RATE).then(|| Resampler::new(rate)),
        })
    }

    fn write(&mut self, bytes: &[u8]) -> bool {
        match self.resampler.as_mut() {
            Some(resampler) => {
                let mut out = Vec::new();
                resampler.push(bytes, &mut out);
                self.stdin.write_all(&out).is_ok()
            }
            None => self.stdin.write_all(bytes).is_ok(),
        }
    }

    fn finish(mut self) {
        drop(self.stdin);
        let _ = self.child.wait();
    }
}

/// A small linear resampler from the browser's 48 kHz stereo S16LE to a
/// BlueALSA A2DP PCM that negotiated another sample rate (44.1 kHz).
struct Resampler {
    step: f64,
    pos: f64,
    frames: VecDeque<[i16; 2]>,
    carry: Vec<u8>,
}

impl Resampler {
    fn new(rate: u32) -> Self {
        Self {
            step: BROWSER_RATE as f64 / rate as f64,
            pos: 0.0,
            frames: VecDeque::new(),
            carry: Vec::new(),
        }
    }

    fn push(&mut self, bytes: &[u8], out: &mut Vec<u8>) {
        self.carry.extend_from_slice(bytes);
        let complete = self.carry.len() / 4 * 4;
        let ready = self.carry[..complete].to_vec();
        self.carry.drain(..complete);
        for frame in ready.chunks_exact(4) {
            self.frames.push_back([
                i16::from_le_bytes([frame[0], frame[1]]),
                i16::from_le_bytes([frame[2], frame[3]]),
            ]);
        }
        while let Some(&first) = self.frames.get(self.pos.floor() as usize)
            && let Some(&second) = self.frames.get(self.pos.floor() as usize + 1)
        {
            let frac = self.pos - self.pos.floor();
            let left = lerp(first[0], second[0], frac);
            let right = lerp(first[1], second[1], frac);
            out.extend_from_slice(&left.to_le_bytes());
            out.extend_from_slice(&right.to_le_bytes());
            self.pos += self.step;
            let drop = self.pos.floor() as usize;
            if drop > 0 {
                let drop = drop.min(self.frames.len().saturating_sub(1));
                for _ in 0..drop {
                    self.frames.pop_front();
                }
                self.pos -= drop as f64;
            }
        }
    }
}

fn lerp(a: i16, b: i16, frac: f64) -> i16 {
    (a as f64 + (b as f64 - a as f64) * frac).round().clamp(i16::MIN as f64, i16::MAX as f64) as i16
}
