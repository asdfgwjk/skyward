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
const DBUS_SEND: &str = "/usr/bin/dbus-send";
const GLIBC: &str = "/usr/lib/aarch64-linux-gnu";

#[derive(Clone, Debug)]
pub struct Device {
    pub address: String,
    pub name: String,
    pub paired: bool,
    pub trusted: bool,
    pub connected: bool,
}

/// What the device page asks of one device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceAction {
    Connect,
    Disconnect,
    Forget,
    Rename,
}

pub enum Command {
    Scan,
    Pair { address: String, name: String },
    /// Ask which connected device reports a battery and how full it is.
    Status,
    /// Connect, disconnect, remove or rename one device.
    Device { address: String, name: String, action: DeviceAction, alias: Option<String> },
    /// Forget which devices were connected before the power change.
    Reset,
}

pub enum Outcome {
    Devices(Vec<Device>),
    ScanFailed(String),
    PairDone { name: String, result: Result<bool, String>, devices: Vec<Device> },
    /// The connected devices, and the audio device's battery when BlueZ has
    /// one.
    Status { connected: Vec<Device>, battery: Option<u8> },
    /// One device action finished; the devices are refreshed for the list.
    DeviceDone { address: String, name: String, action: DeviceAction, result: Result<(), String>, devices: Vec<Device> },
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
                // The last Status showed these addresses. A headset that
                // has just come back is asked to connect its profiles,
                // which gives the A2DP source its transport again.
                let mut connected_before: Vec<String> = Vec::new();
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
                        Command::Status => {
                            let report = status();
                            let outcome = Outcome::Status {
                                connected: report.connected.clone(),
                                battery: report.battery,
                            };
                            if out_tx.send(outcome).is_err() {
                                break;
                            }
                            let fresh: Vec<String> = report
                                .audio
                                .iter()
                                .filter(|address| !connected_before.contains(address))
                                .cloned()
                                .collect();
                            connected_before = report.connected.iter().map(|d| d.address.clone()).collect();
                            for address in fresh {
                                let _ = skyward_sys::kmsg(&format!("Bluetooth auto-connect {address}"));
                                let _ = connect_only(&address);
                            }
                            continue;
                        }
                        Command::Device { address, name, action, alias } => {
                            let result = match action {
                                DeviceAction::Connect => connect_device(&address),
                                DeviceAction::Disconnect => disconnect_device(&address),
                                DeviceAction::Forget => forget_device(&address),
                                DeviceAction::Rename => rename_device(&address, alias.as_deref().unwrap_or("")),
                            }
                            .map_err(|e| format!("{e:#}"));
                            let devices = devices().unwrap_or_default();
                            Outcome::DeviceDone { address, name, action, result, devices }
                        }
                        Command::Reset => {
                            connected_before.clear();
                            continue;
                        }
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
    let all = device_lines(None)?;
    let paired = addresses(Some("Paired"));
    let trusted = addresses(Some("Trusted"));
    let connected = addresses(Some("Connected"));
    Ok(all
        .into_iter()
        .map(|(address, name)| Device {
            paired: paired.contains(&address),
            trusted: trusted.contains(&address),
            connected: connected.contains(&address),
            address,
            name,
        })
        .collect())
}

/// The devices `bluetoothctl devices` lists, filtered by a Device1
/// property when `filter` is given, in the order it prints them.
fn device_lines(filter: Option<&str>) -> Result<Vec<(String, String)>> {
    let mut args = vec!["--timeout", "5", "devices"];
    if let Some(filter) = filter {
        args.push(filter);
    }
    let out = run(&args)?;
    let text = text(&out);
    if !out.status.success() && text.trim().is_empty() {
        bail!("bluetoothctl devices failed");
    }
    let mut devices: Vec<(String, String)> = Vec::new();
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
        if devices.iter().any(|(seen, _)| seen == address) {
            continue;
        }
        devices.push((address.to_string(), name.to_string()));
    }
    Ok(devices)
}

fn addresses(filter: Option<&str>) -> Vec<String> {
    device_lines(filter).map(|devices| devices.into_iter().map(|(address, _)| address).collect()).unwrap_or_default()
}

struct StatusReport {
    connected: Vec<Device>,
    battery: Option<u8>,
    audio: Vec<String>,
}

fn status() -> StatusReport {
    let lines = device_lines(Some("Connected")).unwrap_or_default();
    let mut connected = Vec::new();
    let mut audio = Vec::new();
    let mut battery = None;
    for (address, name) in lines {
        let Ok(info) = run(&["--timeout", "3", "info", &address]) else {
            connected.push(Device { address, name, paired: false, trusted: false, connected: true });
            continue;
        };
        let info = text(&info);
        if battery.is_none() {
            battery = battery_percent(&info);
        }
        if is_audio(&info) {
            audio.push(address.clone());
        }
        let field = |key: &str| info.lines().any(|line| line.trim() == format!("{key}: yes"));
        connected.push(Device {
            address,
            name,
            paired: field("Paired"),
            trusted: field("Trusted"),
            connected: true,
        });
    }
    StatusReport { connected, battery, audio }
}

fn is_audio(info: &str) -> bool {
    let info = info.to_ascii_lowercase();
    info.contains("audio sink") || info.contains("audio source") || info.contains("0000110b") || info.contains("0000110a")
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
    connect_only(address)
}

fn connect_only(address: &str) -> Result<bool> {
    let out = run(&["--timeout", "20", "connect", address])?;
    let answer = text(&out);
    Ok(answer.contains("Connection successful") || answer.contains("Already Connected"))
}

fn connect_device(address: &str) -> Result<()> {
    let _ = run(&["--timeout", "5", "trust", address]);
    if connect_only(address)? {
        Ok(())
    } else {
        bail!("the headset did not connect")
    }
}

fn disconnect_device(address: &str) -> Result<()> {
    let out = run(&["--timeout", "20", "disconnect", address])?;
    let answer = text(&out);
    if !out.status.success() {
        bail!("{}", useful_line(&answer).unwrap_or_else(|| "the headset did not disconnect".into()));
    }
    Ok(())
}

fn forget_device(address: &str) -> Result<()> {
    let out = run(&["--timeout", "5", "remove", address])?;
    let answer = text(&out);
    if !out.status.success() {
        bail!("{}", useful_line(&answer).unwrap_or_else(|| "BlueZ would not remove it".into()));
    }
    Ok(())
}

fn rename_device(address: &str, name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() {
        bail!("a device needs a name");
    }
    let path = format!("/org/bluez/hci0/dev_{}", address.replace(':', "_"));
    let out = ProcessCommand::new(DBUS_SEND)
        .args([
            "--system",
            "--print-reply",
            "--dest=org.bluez",
            &path,
            "org.freedesktop.DBus.Properties.Set",
            "string:org.bluez.Device1",
            "string:Alias",
            &format!("variant:string:{name}"),
        ])
        .env("LD_LIBRARY_PATH", GLIBC)
        .stdin(Stdio::null())
        .output()
        .context("rename the Bluetooth device")?;
    let answer = text(&out);
    if !out.status.success() {
        bail!("{}", useful_line(&answer).unwrap_or_else(|| "BlueZ refused the new name".into()));
    }
    Ok(())
}

fn useful_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .find(|line| line.contains("Failed") || line.contains("failed") || line.contains("Error") || line.contains("error") || line.contains("not available"))
        .or_else(|| text.lines().map(str::trim).filter(|line| !line.is_empty()).last())
        .map(str::to_string)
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
