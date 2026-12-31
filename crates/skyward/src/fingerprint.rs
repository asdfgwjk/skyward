//! The AERA screen lock's fingerprint: the helper that asks Android's
//! enrolled fingerprint through the installed Ophone HAL, and the property
//! that lets init bring that HAL up only while the lock needs it.

use anyhow::{Context, Result};
use serde_json::Value;
use skyward_ui::app::{App, Data, Screen};
use skyward_ui::lock::FingerprintError;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, RawFd};
use std::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command, Stdio};

const PROGRAM: &str = "/system/bin/aera-fingerprint";
const START: &str = "vendor.skyward.fingerprint.start";
const MAX_ATTEMPTS: u32 = 24;
const RETRY_MS: u64 = 500;
const STARTUP_MS: u64 = 15_000;

/// The helper process and the state the lock screen shows for it.
pub struct Watcher {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    stdout: Option<ChildStdout>,
    stderr: Option<ChildStderr>,
    pending: Vec<u8>,
    errors: Vec<u8>,
    property: bool,
    attempts: u32,
    retry_at: u64,
    started: u64,
    gave_up: bool,
    authenticated: bool,
}

impl Watcher {
    pub fn new() -> Self {
        Watcher {
            child: None,
            stdin: None,
            stdout: None,
            stderr: None,
            pending: Vec::new(),
            errors: Vec::new(),
            property: false,
            attempts: 0,
            retry_at: 0,
            started: 0,
            gave_up: false,
            authenticated: false,
        }
    }

    /// The pipe init waits on along with the rest of the page's work.
    pub fn fd(&self) -> Option<RawFd> {
        self.stdout.as_ref().map(AsRawFd::as_raw_fd)
    }

    /// Keep the HAL and helper in step with the lock screen. Called before
    /// the frame is drawn, and again whenever the helper's pipe wakes the
    /// loop.
    pub fn sync(&mut self, app: &mut App, now: u64) -> Result<()> {
        // Like AERA, the ODM HAL only starts after the owner's data is
        // open: it creates /data/vendor/fingerprint and reads the enrolled
        // templates under /data/vendor_de/0.  Starting it while data is
        // still locked made every helper attempt fail before the lock screen
        // could use it.
        if !matches!(app.state.data, Data::Open) {
            self.shutdown(app, true);
            return Ok(());
        }
        let wake = if app.ambient() {
            app.state.lock_skin.aod_fingerprint
        } else {
            app.display_on() && app.screen() == Screen::Lock
        };
        let desired = wake && app.state.lock_credential.as_ref().is_some_and(|credential| credential.fingerprint);
        if !desired {
            self.shutdown(app, true);
            return Ok(());
        }
        if self.gave_up {
            return Ok(());
        }
        if self.child.is_none() && now >= self.retry_at {
            if self.attempts >= MAX_ATTEMPTS {
                self.fail(app, FingerprintError::Unavailable);
                return Ok(());
            }
            self.start(app, now)?;
        }
        if !self.authenticated && self.child.is_some() && now.saturating_sub(self.started) > STARTUP_MS && !app.state.fingerprint.ready {
            self.fail(app, FingerprintError::Unavailable);
            return Ok(());
        }
        self.read(app, now)?;
        if self.authenticated {
            app.fingerprint_unlocked(now);
            self.shutdown(app, false);
            self.gave_up = true;
            return Ok(());
        }
        if let Some(status) = self.child.as_mut().and_then(|child| child.try_wait().ok()).flatten() {
            // The client writes its last JSON error (for example
            // "unavailable") just before exiting.  Read what is left in the
            // pipe before closing it, or the reason is lost and the kernel
            // log only shows the exit status.
            let _ = self.read(app, now);
            let _ = skyward_sys::kmsg(&format!("fingerprint helper exited: {status}"));
            self.close();
            if self.attempts < MAX_ATTEMPTS && !self.gave_up {
                self.retry_at = now + RETRY_MS;
            } else {
                self.fail(app, FingerprintError::Unavailable);
            }
        }
        Ok(())
    }

    fn start(&mut self, app: &mut App, now: u64) -> Result<()> {
        if !self.property {
            if let Err(e) = skyward_sys::set_prop(START, "1") {
                let _ = skyward_sys::kmsg(&format!("fingerprint service start property: {e:#}"));
            } else {
                self.property = true;
            }
        }
        let mut child = match Command::new(PROGRAM)
            .arg("--watch")
            // AERA's helper is built against Android 16's libbinder_ndk; the
            // recovery's copy lacks the API 36 trace-name setter it imports.
            .env("LD_PRELOAD", "/system/lib64/libskyward-binder-compat.so")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("start {PROGRAM}"))
        {
            Ok(child) => child,
            Err(e) => {
                let _ = skyward_sys::kmsg(&format!("fingerprint helper: {e:#}"));
                self.attempts = MAX_ATTEMPTS;
                self.fail(app, FingerprintError::Unavailable);
                return Ok(());
            }
        };
        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        if let Some(pipe) = &stdout {
            set_nonblocking(pipe.as_raw_fd());
        }
        if let Some(pipe) = &stderr {
            set_nonblocking(pipe.as_raw_fd());
        }
        self.child = Some(child);
        self.stdin = stdin;
        self.stdout = stdout;
        self.stderr = stderr;
        self.pending.clear();
        self.errors.clear();
        self.attempts += 1;
        self.started = now;
        self.retry_at = 0;
        app.fingerprint_stopped();
        Ok(())
    }

    fn read(&mut self, app: &mut App, now: u64) -> Result<()> {
        let mut bytes = [0u8; 2048];
        loop {
            let Some(stdout) = self.stdout.as_mut() else { break };
            match stdout.read(&mut bytes) {
                Ok(0) => break,
                Ok(n) => self.pending.extend_from_slice(&bytes[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
            if self.pending.len() > 16384 {
                self.pending.clear();
                break;
            }
        }
        let mut err = [0u8; 2048];
        loop {
            let Some(stderr) = self.stderr.as_mut() else { break };
            match stderr.read(&mut err) {
                Ok(0) => break,
                Ok(n) => self.errors.extend_from_slice(&err[..n]),
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
            if self.errors.len() > 16384 {
                self.errors.clear();
                break;
            }
        }
        while let Some(at) = self.errors.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = self.errors.drain(..=at).collect();
            let text = String::from_utf8_lossy(&line[..at]);
            let _ = skyward_sys::kmsg(&format!("fingerprint helper: {}", text.trim()));
        }
        while let Some(at) = self.pending.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=at).collect();
            let text = String::from_utf8_lossy(&line[..at]);
            self.event(app, text.trim(), now);
            if self.authenticated {
                break;
            }
        }
        Ok(())
    }

    fn event(&mut self, app: &mut App, line: &str, now: u64) {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            if !line.is_empty() {
                let _ = skyward_sys::kmsg(&format!("fingerprint helper: {line}"));
            }
            return;
        };
        let event = value.get("event").and_then(Value::as_str).unwrap_or("");
        match event {
            "sensor" => {
                let x = value.get("x").and_then(Value::as_i64).unwrap_or(0).clamp(0, 16384) as i32;
                let y = value.get("y").and_then(Value::as_i64).unwrap_or(0).clamp(0, 16384) as i32;
                let radius = value.get("radius").and_then(Value::as_i64).unwrap_or(0).clamp(0, 2048) as i32;
                let light = value.get("controlsIllumination").and_then(Value::as_bool).unwrap_or(false);
                app.fingerprint_sensor(x, y, radius, light);
            }
            "ready" => {
                app.fingerprint_ready();
                self.attempts = 0;
            }
            "acquired" => {
                app.fingerprint_ready();
            }
            "authenticated" => {
                let _ = skyward_sys::kmsg("fingerprint: authenticated");
                self.authenticated = true;
                let _ = now;
            }
            "rejected" => {
                app.fingerprint_rejected();
            }
            "unavailable" => {
                let message = value.get("message").and_then(Value::as_str).unwrap_or("Fingerprint service is not available.");
                let _ = skyward_sys::kmsg(&format!("fingerprint: service unavailable: {message}"));
                if app.state.fingerprint.ready {
                    self.fail(app, FingerprintError::Stopped);
                }
            }
            "no_enrollment" => {
                let _ = skyward_sys::kmsg("fingerprint: no Android fingerprint is enrolled");
                self.fail(app, FingerprintError::NoEnrollment);
            }
            "lockout" => {
                let _ = skyward_sys::kmsg("fingerprint: sensor is locked out");
                self.fail(app, FingerprintError::Lockout);
            }
            "unsupported" => {
                let _ = skyward_sys::kmsg("fingerprint: sensor is unsupported");
                self.fail(app, FingerprintError::Unsupported);
            }
            "error" => {
                let _ = skyward_sys::kmsg(&format!("fingerprint: {}", value.get("message").and_then(Value::as_str).unwrap_or("authentication error")));
                self.fail(app, FingerprintError::Stopped);
            }
            _ => {}
        }
    }

    fn fail(&mut self, app: &mut App, error: FingerprintError) {
        app.fingerprint_error(Some(error));
        self.gave_up = true;
        self.shutdown_service();
    }

    fn shutdown(&mut self, app: &mut App, reset: bool) {
        self.shutdown_service();
        app.fingerprint_stopped();
        if reset {
            self.attempts = 0;
            self.gave_up = false;
            self.retry_at = 0;
        }
        self.authenticated = false;
    }

    fn shutdown_service(&mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = stdin.write_all(b"cancel\n");
        }
        if let Some(mut child) = self.child.take() {
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
        self.stdin = None;
        self.stdout = None;
        self.stderr = None;
        self.pending.clear();
        self.errors.clear();
        if self.property {
            let _ = skyward_sys::set_prop(START, "0");
            self.property = false;
        }
    }

    fn close(&mut self) {
        // Dropping the child handle without clearing it made every later
        // wake see the same exit status again: the helper was never
        // retried, and the kernel log filled with that one exit.  Take the
        // exited child out here so the next sync can start another.
        self.child = None;
        self.stdin = None;
        self.stdout = None;
        self.stderr = None;
        self.pending.clear();
        self.errors.clear();
    }
}

fn set_nonblocking(fd: RawFd) {
    unsafe {
        let flags = libc::fcntl(fd, libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
    }
}
