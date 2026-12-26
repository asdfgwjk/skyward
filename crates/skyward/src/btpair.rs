//! Driving BlueZ's bluetoothctl for the pairing page.
//!
//! Bluetoothctl uses its built-in auto agent, so a device that takes Just
//! Works, numeric comparison or an authorization prompt can be paired
//! without a prompt on the recovery. It is run in non-interactive mode: one
//! command per process, and the result is read from its output.

use anyhow::{Context, Result, bail};
use std::process::{Command as ProcessCommand, Output, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

const BLUETOOTHCTL: &str = "/usr/bin/bluetoothctl";
const GLIBC: &str = "/usr/lib/aarch64-linux-gnu";

#[derive(Clone, Debug)]
pub struct Device {
    pub address: String,
    pub name: String,
}

pub enum Command {
    Scan,
    Pair { address: String, name: String },
    /// Ask which connected device reports a battery and how full it is.
    Status,
}

pub enum Outcome {
    Devices(Vec<Device>),
    ScanFailed(String),
    PairDone { name: String, result: Result<bool, String>, devices: Vec<Device> },
    /// The connected audio device's battery, when BlueZ has one.
    Status { battery: Option<u8> },
}

pub struct Worker {
    commands: Sender<Command>,
    outcomes: Receiver<Outcome>,
}

impl Worker {
    pub fn start() -> Result<Self> {
        let (commands, queue) = mpsc::channel::<Command>();
        let (out_tx, outcomes) = mpsc::channel::<Outcome>();
        thread::Builder::new()
            .name("bluetooth-pairing".into())
            .spawn(move || {
                while let Ok(command) = queue.recv() {
                    let outcome = match command {
                        Command::Scan => match scan() {
                            Ok(devices) => Outcome::Devices(devices),
                            Err(e) => Outcome::ScanFailed(format!("{e:#}")),
                        },
                        Command::Pair { address, name } => {
                            let result = pair(&address).map_err(|e| format!("{e:#}"));
                            let devices = devices().unwrap_or_default();
                            Outcome::PairDone { name, result, devices }
                        }
                        Command::Status => Outcome::Status { battery: connected_battery() },
                    };
                    if out_tx.send(outcome).is_err() {
                        break;
                    }
                }
            })
            .context("start the Bluetooth pairing worker")?;
        Ok(Self { commands, outcomes })
    }

    pub fn send(&self, command: Command) -> Result<()> {
        self.commands.send(command).map_err(|_| anyhow::anyhow!("the Bluetooth pairing worker has ended"))
    }

    pub fn poll(&self) -> Option<Outcome> {
        self.outcomes.try_recv().ok()
    }
}

fn scan() -> Result<Vec<Device>> {
    // --timeout makes the non-interactive command end even when the scan
    // would otherwise stay on.
    let _ = run(&["--timeout", "8", "scan", "on"])?;
    devices()
}

fn devices() -> Result<Vec<Device>> {
    let out = run(&["--timeout", "5", "devices"])?;
    let text = text(&out);
    if !out.status.success() && text.trim().is_empty() {
        bail!("bluetoothctl devices failed");
    }
    let mut devices = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("Device ") else { continue };
        let (address, name) = match rest.split_once(' ') {
            Some((address, name)) => (address, name.trim()),
            None => (rest, ""),
        };
        if address.len() != 17 || !address.as_bytes().iter().enumerate().all(|(i, b)| if i % 3 == 2 { *b == b':' } else { b.is_ascii_hexdigit() }) {
            continue;
        }
        if devices.iter().any(|d: &Device| d.address == address) {
            continue;
        }
        devices.push(Device { address: address.to_string(), name: name.to_string() });
    }
    Ok(devices)
}

fn pair(address: &str) -> Result<bool> {
    // Outgoing pairing does not require the adapter to be pairable, but the
    // stock systems set it while pairing is under way; doing the same makes
    // the phone's side of a Just Works pair happier.
    let _ = run(&["--timeout", "3", "pairable", "on"]);
    let out = run(&["--agent", "auto", "--timeout", "40", "pair", address])?;
    let answer = text(&out);
    let mut paired = answer.contains("Pairing successful")
        || answer.contains("AlreadyExists")
        || answer.contains("Already paired")
        || answer.to_ascii_lowercase().contains("already paired");
    // The pair command can end on an event line while the bond is already
    // in place. Ask the device itself before treating that as a failure.
    if !paired {
        paired = is_paired(address);
    }
    if !paired {
        let _ = skyward_sys::kmsg(&format!("bluetoothctl pair {address}: {}", answer.replace('\n', " | ")));
        let lines: Vec<&str> = answer.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let why = lines
            .iter()
            .rev()
            .find(|l| l.contains("Failed") || l.contains("failed") || l.contains("Error") || l.contains("error") || l.contains("not available"))
            .or_else(|| lines.last())
            .copied()
            .unwrap_or("bluetoothctl pair failed");
        bail!("{why}");
    }

    let _ = run(&["--timeout", "5", "trust", address]);
    let out = run(&["--timeout", "20", "connect", address])?;
    let answer = text(&out);
    Ok(answer.contains("Connection successful") || answer.contains("Already Connected"))
}

fn connected_battery() -> Option<u8> {
    let out = run(&["--timeout", "3", "devices", "Connected"]).ok()?;
    let listed = text(&out);
    for line in listed.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("Device ") else { continue };
        let Some((address, _)) = rest.split_once(' ') else { continue };
        if address.len() != 17 {
            continue;
        }
        let Ok(info) = run(&["--timeout", "3", "info", address]) else { continue };
        if let Some(percent) = battery_percent(&text(&info)) {
            return Some(percent);
        }
    }
    None
}

/// BlueZ prints the battery as `0x64 (100)` in recent releases and as a
/// figure in older ones; both forms are read here.
fn battery_percent(text: &str) -> Option<u8> {
    let line = text.lines().find(|l| l.trim_start().starts_with("Battery Percentage:"))?;
    let rest = line.split_once(':')?.1;
    let value = if let (Some(left), Some(right)) = (rest.find('('), rest.find(')')) {
        rest[left + 1..right].trim().trim_end_matches('%').parse::<u8>().ok()?
    } else {
        let value = rest.trim();
        let hex = value.strip_prefix("0x").or_else(|| value.strip_prefix("0X"));
        match hex {
            Some(hex) => u8::from_str_radix(hex.split_whitespace().next()?, 16).ok()?,
            None => value.split_whitespace().next()?.parse::<u8>().ok()?,
        }
    };
    Some(value.min(100))
}

fn is_paired(address: &str) -> bool {
    run(&["--timeout", "5", "info", address])
        .map(|out| text(&out).contains("Paired: yes"))
        .unwrap_or(false)
}

fn run(args: &[&str]) -> Result<Output> {
    let mut command = ProcessCommand::new(BLUETOOTHCTL);
    command
        .args(args)
        .env("LD_LIBRARY_PATH", GLIBC)
        .env("TERM", "xterm-256color")
        .stdin(Stdio::null());
    command.output().with_context(|| format!("run bluetoothctl {}", args.join(" ")))
}

fn text(out: &Output) -> String {
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    let errors = String::from_utf8_lossy(&out.stderr);
    if !errors.trim().is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&errors);
    }
    strip_ansi(&text)
}

fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}'
            && let Some('[') = chars.peek()
        {
            chars.next();
            for ch in chars.by_ref() {
                if ('@'..='~').contains(&ch) {
                    break;
                }
            }
        } else if ch != '\r' {
            out.push(ch);
        }
    }
    out
}
