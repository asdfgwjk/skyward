//! AERA's browser audio bridge, with the connected A2DP source when there is
//! one and the phone's speaker otherwise.
//!
//! The AERA runtime's GStreamer audio sink sends every browser video's PCM to
//! a root-owned abstract Unix socket. Without a listener the sink's start
//! fails and a video's GStreamer pipeline never plays. Skyward accepts the
//! stream and speaks the same fixed hello as AERA's bridge; it forwards the
//! 48 kHz stereo S16LE audio to BlueALSA when a headset has an A2DP source,
//! and to the stock AGM/PAL speaker stack when none is connected.

use anyhow::{Context, Result, bail};
use std::collections::VecDeque;
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::io::FromRawFd;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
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
const BROWSER_BITS: u32 = 16;
/// The stock Qualcomm player the AGM/PAL stack exposes, and its speaker path.
const AGM_PLAY: &str = "/vendor/bin/agmplay";
const AGM_INTERFACE: &str = "MI2S-LPAIF-RX-SECONDARY";
/// Started by the app once /data is open, as AERA does after FBE.
const AERA_AUDIO_BOOTSTRAP: &str = "/system/bin/aera-audio-bootstrap";
const AGM_READY_FILE: &str = "/tmp/aera-audio-agm-ready";
/// AERA's optional media-volume file; its default of 30% is used when absent.
pub const LOCAL_VOLUME: &str = "/tmp/aera-audio-volume";
const DEFAULT_LOCAL_VOLUME: u8 = 30;
/// The speaker is already at its useful limit by here, and above it the
/// output distorts without getting meaningfully louder. The volume bar and
/// the file both stop at this value.
pub const LOCAL_VOLUME_MAX: u8 = 60;
/// The Binder ABI directory the bootstrap builds from the recovery's own
/// libbinder, ahead of the stock vendor libraries.
const LOCAL_LIBS: &str = "/tmp/aera-audio-abi:/vendor/lib64:/system/lib64";
/// AERA's four-word PCM hello: magic, rate, channels, bits.
const HELLO_MAGIC: u32 = 0x4152_5041;

static STARTED: OnceLock<()> = OnceLock::new();
static CONNECTED: OnceLock<()> = OnceLock::new();
static LOCAL_STARTED: OnceLock<()> = OnceLock::new();
static LOCAL_READY: AtomicBool = AtomicBool::new(false);
static LOCAL_ID: AtomicU64 = AtomicU64::new(0);
/// How many speaker output streams are currently running.
static LOCAL_ACTIVE: AtomicUsize = AtomicUsize::new(0);
/// AERA's bridge serves one speaker stream at a time. Two AGM players on the
/// same route can clip or double the sound, so the later stream waits.
static LOCAL_SERIAL: Mutex<()> = Mutex::new(());

/// Start the root-owned bridge once, before the browser can open a video.
pub fn start() {
    STARTED.get_or_init(|| {
        if let Err(e) = thread::Builder::new().name("browser-audio".into()).spawn(serve) {
            let _ = skyward_sys::kmsg(&format!("browser audio bridge did not start: {e}"));
        }
    });
}

/// Bring up AERA's AGM/PAL speaker stack after the data partition is open.
/// The browser can play through a Bluetooth headset before this; the speaker
/// path becomes available once the stock AGM/PAL services have registered.
pub fn start_local() {
    LOCAL_STARTED.get_or_init(|| {
        if let Err(e) = thread::Builder::new().name("aera-audio".into()).spawn(start_local_backend) {
            let _ = skyward_sys::kmsg(&format!("AERA audio backend did not start: {e}"));
        }
    });
}

fn start_local_backend() {
    // The stock machine driver can register its sound card long after /data
    // opens (70 seconds into one r271 boot). A single attempt gave up while
    // the card was still absent and never tried again. Keep trying until the
    // card is there; each attempt already waits for it and for AGM to publish
    // its ready file.
    let mut attempts = 0u32;
    loop {
        attempts = attempts.saturating_add(1);
        let result = Command::new(AERA_AUDIO_BOOTSTRAP).stdin(Stdio::null()).output();
        let (ready, said) = match result {
            Ok(out) => {
                let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
                let said = said.trim().replace('\n', "; ");
                (out.status.success() && Path::new(AGM_READY_FILE).exists(), said)
            }
            Err(e) => (false, format!("could not run the bootstrap: {e}")),
        };
        if ready {
            LOCAL_READY.store(true, Ordering::Release);
            let _ = skyward_sys::kmsg(&format!("AERA audio backend ready after {attempts} attempt(s): {said}"));
            return;
        }
        if attempts == 1 {
            let _ = skyward_sys::kmsg(&format!("AERA audio backend not ready: {said}; retrying until the sound card registers"));
        }
        thread::sleep(Duration::from_secs(2));
    }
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
                // One GStreamer pipeline opens one stream. Its own thread
                // keeps a stalled client from holding the next one out.
                if let Err(e) = thread::Builder::new().name("browser-audio-pcm".into()).spawn(move || {
                    // A thumbnail's pipeline sends only the hello and closes.
                    // Opening AGM for that made browsing the library start and
                    // stop the speaker for every preview, so wait for PCM.
                    let mut rest = read_hello(&mut client);
                    let mut retry_at = Instant::now();
                    let mut output: Option<Output> = None;
                    let mut buffer = [0u8; 8192];
                    loop {
                        if rest.is_empty() {
                            match client.read(&mut buffer) {
                                Ok(0) => break,
                                Ok(n) => rest.extend_from_slice(&buffer[..n]),
                                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                                Err(_) => break,
                            }
                        }
                        // A headset may connect later, or the AGM/PAL backend
                        // may finish starting after the video.
                        if output.is_none() && Instant::now() >= retry_at {
                            output = Output::choose();
                            retry_at = Instant::now() + Duration::from_secs(2);
                        }
                        if let Some(sink) = output.as_mut()
                            && !sink.write(&rest)
                        {
                            let _ = skyward_sys::kmsg("browser audio: the output stream ended");
                            output = None;
                            retry_at = Instant::now() + Duration::from_secs(2);
                        }
                        rest.clear();
                    }
                    if let Some(sink) = output {
                        sink.finish();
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


/// Read AERA's optional PCM hello. If it is not there (or does not have
/// the parameters this bridge knows), the bytes are ordinary PCM and are
/// handed to the output instead.
fn read_hello(client: &mut UnixStream) -> Vec<u8> {
    let mut hello = [0u8; 16];
    let mut got = 0;
    while got < hello.len() {
        match client.read(&mut hello[got..]) {
            Ok(0) => break,
            Ok(n) => got += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    let magic = u32::from_le_bytes(hello[0..4].try_into().expect("four bytes"));
    let rate = u32::from_le_bytes(hello[4..8].try_into().expect("four bytes"));
    let channels = u32::from_le_bytes(hello[8..12].try_into().expect("four bytes"));
    let bits = u32::from_le_bytes(hello[12..16].try_into().expect("four bytes"));
    if got == hello.len() && magic == HELLO_MAGIC && rate == BROWSER_RATE && channels == BROWSER_CHANNELS && bits == BROWSER_BITS
    {
        Vec::new()
    } else {
        hello[..got].to_vec()
    }
}

/// Where browser PCM is played: a headset first, the speaker otherwise.
enum Output {
    A2dp(A2dp),
    Local(Local),
}

impl Output {
    fn choose() -> Option<Self> {
        if let Some(a2dp) = A2dp::open() {
            return Some(Self::A2dp(a2dp));
        }
        Local::open().map(Self::Local)
    }

    fn write(&mut self, bytes: &[u8]) -> bool {
        match self {
            Self::A2dp(sink) => sink.write(bytes),
            Self::Local(sink) => sink.write(bytes),
        }
    }

    fn finish(self) {
        match self {
            Self::A2dp(sink) => sink.finish(),
            Self::Local(sink) => sink.finish(),
        }
    }
}

/// The stock AGM/PAL speaker player for one browser audio stream.
struct Local {
    _serial: MutexGuard<'static, ()>,
    _guard: Option<LocalGuard>,
    child: Child,
    output: File,
    fifo: PathBuf,
    pending: Vec<u8>,
    volume: u8,
    writes: u32,
}

impl Local {
    fn open() -> Option<Self> {
        if !LOCAL_READY.load(Ordering::Acquire) {
            return None;
        }
        if !Path::new(AGM_PLAY).is_file() {
            let _ = skyward_sys::kmsg(&format!("browser audio: {AGM_PLAY} is missing"));
            return None;
        }
        let serial = match LOCAL_SERIAL.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                let _ = skyward_sys::kmsg("browser audio: another speaker stream is playing; waiting");
                LOCAL_SERIAL.lock().unwrap_or_else(|e| e.into_inner())
            }
        };
        let seq = LOCAL_ID.fetch_add(1, Ordering::Relaxed);
        let fifo = PathBuf::from(format!("/tmp/aera-browser-audio-{}-{seq}", std::process::id()));
        let _ = fs::remove_file(&fifo);
        let name = match CString::new(fifo.as_os_str().as_bytes()) {
            Ok(name) => name,
            Err(_) => return None,
        };
        if unsafe { libc::mkfifo(name.as_ptr(), 0o600) } != 0 {
            let _ = skyward_sys::kmsg(&format!("browser audio: could not make {}: {}", fifo.display(), std::io::Error::last_os_error()));
            return None;
        }
        let file = match OpenOptions::new().read(true).write(true).open(&fifo) {
            Ok(file) => file,
            Err(e) => {
                let _ = skyward_sys::kmsg(&format!("browser audio: could not open {}: {e}", fifo.display()));
                let _ = fs::remove_file(&fifo);
                return None;
            }
        };
        let child = match Command::new(AGM_PLAY)
            .arg(&fifo)
            .args(["-D", "100", "-d", "100", "-c", "2", "-r", "48000", "-b", "16", "-i", AGM_INTERFACE])
            .env("LD_LIBRARY_PATH", LOCAL_LIBS)
            .env("ANDROID_ROOT", "/system")
            .env("ANDROID_DATA", "/data")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(child) => child,
            Err(e) => {
                let _ = skyward_sys::kmsg(&format!("browser audio: could not start {AGM_PLAY}: {e}"));
                let _ = fs::remove_file(&fifo);
                return None;
            }
        };
        let volume = read_local_volume();
        let mut local = Self {
            _serial: serial,
            _guard: None,
            child,
            output: file,
            fifo,
            pending: Vec::new(),
            volume,
            writes: 0,
        };
        if local.output.write_all(&wav_header()).is_err() {
            let _ = skyward_sys::kmsg("browser audio: the speaker player would not take the WAV header");
            local.finish();
            return None;
        }
        LOCAL_ACTIVE.fetch_add(1, Ordering::Relaxed);
        local._guard = Some(LocalGuard);
        let _ = skyward_sys::kmsg(&format!("browser audio: speaker at 48000 Hz, volume {volume}%"));
        Some(local)
    }

    fn write(&mut self, bytes: &[u8]) -> bool {
        self.writes = self.writes.wrapping_add(1);
        if self.writes % 12 == 0 {
            self.volume = read_local_volume();
        }
        // Keep a sample from being split across two reads; agmplay takes
        // 16-bit stereo PCM, so an odd byte cannot be written on its own.
        self.pending.extend_from_slice(bytes);
        let even = self.pending.len() & !1;
        if even == 0 {
            return true;
        }
        let result = if self.volume >= 100 {
            self.output.write_all(&self.pending[..even])
        } else {
            let mut scaled = Vec::with_capacity(even);
            let factor = self.volume as i32;
            for pair in self.pending[..even].chunks_exact(2) {
                let sample = i16::from_le_bytes([pair[0], pair[1]]) as i32;
                let sample = ((sample * factor) / 100).clamp(i16::MIN as i32, i16::MAX as i32) as i16;
                scaled.extend_from_slice(&sample.to_le_bytes());
            }
            self.output.write_all(&scaled)
        };
        self.pending.drain(..even);
        result.is_ok()
    }

    fn finish(mut self) {
        // Closing the read/write end of the FIFO gives agmplay EOF. Give it
        // a moment to leave, then make sure it does.
        drop(self.output);
        let mut stopped = false;
        for _ in 0..20 {
            match self.child.try_wait() {
                Ok(Some(_)) | Err(_) => {
                    stopped = true;
                    break;
                }
                Ok(None) => thread::sleep(Duration::from_millis(25)),
            }
        }
        if !stopped {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        let _ = fs::remove_file(&self.fifo);
    }
}

struct LocalGuard;

impl Drop for LocalGuard {
    fn drop(&mut self) {
        LOCAL_ACTIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Whether the speaker has a live output stream. The UI uses this to let the
/// volume keys move the speaker's own volume bar.
pub fn local_output_active() -> bool {
    LOCAL_ACTIVE.load(Ordering::Relaxed) > 0
}

fn read_local_volume() -> u8 {
    fs::read_to_string(LOCAL_VOLUME)
        .ok()
        .and_then(|value| value.trim().parse::<i32>().ok())
        .map(|value| value.clamp(0, i32::from(LOCAL_VOLUME_MAX)) as u8)
        .unwrap_or(DEFAULT_LOCAL_VOLUME)
}

/// The WAV header AERA's bridge writes before the browser's raw PCM. The
/// lengths are deliberately huge: the stream ends when the client closes.
fn wav_header() -> [u8; 44] {
    let mut header = [0u8; 44];
    header[0..4].copy_from_slice(b"RIFF");
    header[4..8].copy_from_slice(&0x7fff_f024u32.to_le_bytes());
    header[8..16].copy_from_slice(b"WAVEfmt ");
    header[16..20].copy_from_slice(&16u32.to_le_bytes());
    header[20..22].copy_from_slice(&1u16.to_le_bytes());
    header[22..24].copy_from_slice(&(BROWSER_CHANNELS as u16).to_le_bytes());
    header[24..28].copy_from_slice(&BROWSER_RATE.to_le_bytes());
    header[28..32].copy_from_slice(&(BROWSER_RATE * BROWSER_CHANNELS * (BROWSER_BITS / 8)).to_le_bytes());
    header[32..34].copy_from_slice(&(BROWSER_CHANNELS as u16 * (BROWSER_BITS as u16 / 8)).to_le_bytes());
    header[34..36].copy_from_slice(&(BROWSER_BITS as u16).to_le_bytes());
    header[36..40].copy_from_slice(b"data");
    header[40..44].copy_from_slice(&0x7fff_f000u32.to_le_bytes());
    header
}

/// A BlueALSA A2DP source PCM that can be written to.
struct A2dp {
    child: Child,
    stdin: ChildStdin,
    resampler: Option<Resampler>,
}

/// One BlueALSA PCM the daemon lists.
#[derive(Clone, Default)]
struct PcmInfo {
    path: String,
    transport: Option<String>,
    mode: Option<String>,
    format: Option<String>,
    channels: Option<u32>,
    rate: Option<u32>,
    volume: Option<u8>,
    muted: Option<bool>,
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
            "Volume" => self.volume = volume_percent(value),
            "Muted" => self.muted = Some(value.to_ascii_lowercase().contains("true")),
            _ => {}
        }
    }

    fn playable(&self) -> bool {
        let source = self.transport.as_deref() == Some("A2DP-source");
        let sink = self.mode.as_deref() == Some("sink");
        let format = self.format.as_deref() == Some("S16_LE");
        let channels = self.channels == Some(BROWSER_CHANNELS);
        let rate = self.rate.unwrap_or(0);
        source && sink && format && channels && (rate == 44_100 || rate == BROWSER_RATE)
    }
}

/// BlueALSA prints the A2DP volume as `L: 127 R: 127`; take the louder
/// channel and scale it to a percentage.
fn volume_percent(value: &str) -> Option<u8> {
    let raw = value
        .split(|ch: char| !ch.is_ascii_digit())
        .filter_map(|part| part.parse::<u16>().ok())
        .max()?;
    Some(((raw.min(127) * 100 + 127 / 2) / 127) as u8)
}

/// Find a connected A2DP source PCM and its sample rate.
fn selected_pcm() -> Option<PcmInfo> {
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
            if let Some(pcm) = current.take().filter(PcmInfo::playable)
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
    picked.or_else(|| current.filter(PcmInfo::playable))
}

pub(crate) fn a2dp_pcm() -> Option<(String, u32)> {
    selected_pcm().and_then(|pcm| Some((pcm.path, pcm.rate?)))
}

/// The connected A2DP source's current volume, as a percentage, and mute.
pub(crate) fn volume_state() -> Option<(u8, bool)> {
    let pcm = selected_pcm()?;
    Some((pcm.volume?, pcm.muted.unwrap_or(false)))
}

fn audio_cli(args: &[&str]) -> Result<()> {
    let out = Command::new(BLUEALSA_CLI)
        .args(args)
        .env("LD_LIBRARY_PATH", DEBIAN_LIBS)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("run bluealsa-cli {}", args.join(" ")))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr).trim().to_string();
        bail!("bluealsa-cli {} failed: {}", args.join(" "), why);
    }
    Ok(())
}

/// Set the connected A2DP source's volume, from 0 to 100%.
pub(crate) fn set_volume(percent: u8) -> Result<()> {
    let (path, _) = a2dp_pcm().context("no connected A2DP source PCM")?;
    let raw = ((percent.min(100) as u16 * 127 + 50) / 100) as u16;
    audio_cli(&["volume", &path, &raw.to_string()])
}

/// Mute or unmute the connected A2DP source.
pub(crate) fn set_mute(muted: bool) -> Result<()> {
    let (path, _) = a2dp_pcm().context("no connected A2DP source PCM")?;
    audio_cli(&["mute", &path, if muted { "on" } else { "off" }])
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
