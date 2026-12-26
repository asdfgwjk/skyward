//! Driving BlueZ's bluetoothctl for the pairing page.
//!
//! Pairing runs bluetoothctl interactively with its KeyboardDisplay agent so
//! numeric confirmation, legacy PIN codes and passkeys can be answered on the
//! recovery's screen. Other bluetoothctl jobs run once per process.

use anyhow::{Context, Result, anyhow, bail};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{ChildStdin, Command as ProcessCommand, Output, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

const BLUETOOTHCTL: &str = "/usr/bin/bluetoothctl";
const DBUS_SEND: &str = "/usr/bin/dbus-send";
const OBEXCTL: &str = "/system/bin/obexctl";
const OBEX_READER: &str = "/usr/bin/skyward-obex";
const GLIBC: &str = "/usr/lib/aarch64-linux-gnu";

#[derive(Clone, Debug)]
pub struct Device {
    pub address: String,
    pub name: String,
    pub paired: bool,
    pub trusted: bool,
    pub connected: bool,
    /// The remote advertises the PBAP phonebook server and/or MAP message server.
    pub contacts: bool,
    pub messages: bool,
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
    /// Scan, and if the last audio device is remembered, retry on its
    /// classic and LE bearers when it has not appeared yet.
    Scan { target: Option<String> },
    /// Read the devices again without starting a scan.
    Devices,
    Pair { address: String, name: String },
    /// Answer the prompt the running pairing agent is waiting on.
    PairAnswer { answer: String },
    /// Ask which connected device reports a battery and how full it is.
    Status,
    /// Connect, disconnect, remove or rename one device.
    Device { address: String, name: String, action: DeviceAction, alias: Option<String> },
    /// Set the connected A2DP source's volume.
    Volume { percent: u8 },
    /// Mute or unmute the connected A2DP source.
    Mute { muted: bool },
    /// Send one file over OBEX Object Push.
    SendFile { address: String, path: String },
    /// Read the phone's contact list over PBAP.
    Contacts { address: String },
    /// Read the phone's messages over MAP.
    Messages { address: String },
    /// Control the remote AVRCP media player.
    Media { action: MediaAction },
    /// Connect the audio device that was connected last, after the
    /// controller has come up again.
    Reconnect { address: String },
    /// Forget which devices were connected before the power change.
    Reset,
}

/// What a remote AVRCP player can be asked to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaAction {
    Play,
    Pause,
    Next,
    Previous,
}

/// Questions the BlueZ agent asks while pairing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prompt {
    Pin,
    Passkey,
    Confirm(u32),
    Authorize,
}

pub enum Outcome {
    Devices(Vec<Device>),
    ScanFailed(String),
    PairDone { name: String, result: Result<bool, String>, devices: Vec<Device> },
    /// The pairing agent is waiting for this prompt's answer.
    PairPrompt { name: String, prompt: Prompt },
    /// The connected devices, whether any is an audio device, and the audio
    /// device's battery, volume and mute state where BlueALSA knows them.
    Status { connected: Vec<Device>, battery: Option<u8>, audio: bool, audio_address: Option<String>, volume: Option<u8>, muted: bool, media: Option<String> },
    /// A remote AVRCP media command finished, with the state that followed.
    MediaDone { result: Result<(), String>, media: Option<String> },
    /// A volume or mute command finished.
    AudioDone { result: Result<(), String> },
    /// An OBEX file transfer finished.
    SendDone { result: Result<(), String> },
    /// A PBAP contact listing finished.
    ContactsDone { result: Result<Vec<String>, String> },
    /// A MAP message listing finished.
    MessagesDone { result: Result<Vec<String>, String> },
    /// One device action finished; the devices are refreshed for the list.
    DeviceDone { address: String, name: String, action: DeviceAction, result: Result<(), String>, devices: Vec<Device> },
    /// The remembered audio device was asked to connect again.
    ReconnectDone { address: String, result: Result<(), String> },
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
                // The channel the running pairing thread listens on for the
                // answer to the prompt it showed.
                let mut answer_tx: Option<Sender<String>> = None;
                while let Ok(command) = queue.recv() {
                    let outcome = match command {
                        Command::Scan { target } => match scan(target.as_deref()) {
                            Ok(devices) => Outcome::Devices(devices),
                            Err(e) => Outcome::ScanFailed(format!("{e:#}")),
                        },
                        Command::Devices => match devices() {
                            Ok(devices) => Outcome::Devices(devices),
                            Err(e) => Outcome::ScanFailed(format!("{e:#}")),
                        },
                        Command::Pair { address, name } => {
                            // A new pairing replaces one whose prompt was still
                            // open, and clears it before the new agent starts.
                            drop(answer_tx.take());
                            let (answers_tx, answers_rx) = mpsc::channel::<String>();
                            answer_tx = Some(answers_tx);
                            let out = out_tx.clone();
                            let thread_name = name.clone();
                            thread::Builder::new()
                                .name("bluetooth-pair".into())
                                .spawn(move || {
                                    let result = pair_interactive(&address, &thread_name, &out, &answers_rx)
                                        .map_err(|e| format!("{e:#}"));
                                    let devices = devices().unwrap_or_default();
                                    let _ = out.send(Outcome::PairDone { name: thread_name, result, devices });
                                })
                                .ok();
                            continue;
                        }
                        Command::PairAnswer { answer } => {
                            if let Some(tx) = &answer_tx {
                                let _ = tx.send(answer);
                            }
                            continue;
                        }
                        Command::Status => {
                            let report = status();
                            let outcome = Outcome::Status {
                                connected: report.connected.clone(),
                                battery: report.battery,
                                audio: !report.audio.is_empty(),
                                audio_address: report.audio.first().cloned(),
                                volume: report.volume,
                                muted: report.muted,
                                media: report.media,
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
                        Command::Volume { percent } => Outcome::AudioDone {
                            result: crate::audio_bridge::set_volume(percent).map_err(|e| format!("{e:#}")),
                        },
                        Command::Mute { muted } => Outcome::AudioDone {
                            result: crate::audio_bridge::set_mute(muted).map_err(|e| format!("{e:#}")),
                        },
                        Command::SendFile { address, path } => Outcome::SendDone {
                            result: send_file(&address, &path).map_err(|e| format!("{e:#}")),
                        },
                        Command::Contacts { address } => Outcome::ContactsDone {
                            result: read_phone(&address, "contacts").map_err(|e| format!("{e:#}")),
                        },
                        Command::Messages { address } => Outcome::MessagesDone {
                            result: read_phone(&address, "messages").map_err(|e| format!("{e:#}")),
                        },
                        Command::Media { action } => {
                            let result = media_control(action).map_err(|e| format!("{e:#}"));
                            let media = remote_player().map(|(_, status)| status);
                            Outcome::MediaDone { result, media }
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
                        Command::Reconnect { address } => {
                            // Reconnecting at power-on can take a while and
                            // must not hold up a scan the user asks for. It
                            // runs beside the worker as pairing does.
                            let out = out_tx.clone();
                            thread::Builder::new()
                                .name("bluetooth-reconnect".into())
                                .spawn(move || {
                                    // A missing key need not mean the headset is
                                    // unreachable: one that no longer advertises
                                    // may still answer a page to the address
                                    // recovery remembers. Keep a target entry for
                                    // that case and try it directly, while the
                                    // controller may still hold the bond. BlueZ
                                    // may still be loading at power-on, hence the
                                    // second look.
                                    let mut state = link_state(&address);
                                    if !state.known {
                                        thread::sleep(Duration::from_secs(2));
                                        state = link_state(&address);
                                    }
                                    let result = if state.known {
                                        let mut result = connect_device(&address).map_err(|e| format!("{e:#}"));
                                        // A miss at power-on can be the headset
                                        // still settling; retry when this recovery
                                        // really has its pairing.
                                        let retries = if state.paired { 2 } else { 0 };
                                        for _ in 0..retries {
                                            if result.is_ok() {
                                                break;
                                            }
                                            thread::sleep(Duration::from_secs(5));
                                            result = connect_device(&address).map_err(|e| format!("{e:#}"));
                                        }
                                        result
                                    } else {
                                        Err("the headset is not known in this recovery".into())
                                    };
                                    let _ = out.send(Outcome::ReconnectDone { address, result });
                                })
                                .ok();
                            continue;
                        }
                        Command::Reset => {
                            drop(answer_tx.take());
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

fn scan(target: Option<&str>) -> Result<Vec<Device>> {
    // --timeout makes the non-interactive command end even when the scan
    // would otherwise stay on. The auto scan first sees both bearers. If the
    // remembered audio device is still missing, ask for a classic inquiry
    // and then an LE-only scan: a classic headset often advertises its LE
    // side under another address, and the auto interleaving can miss the
    // classic address that its audio link needs.
    let target = target.map(str::to_ascii_lowercase);
    let mut found = Vec::new();
    for (pass, mode) in ["on", "bredr", "le"].into_iter().enumerate() {
        let _ = run_with_timeout(&["--timeout", "5", "scan", mode], Duration::from_secs(8))?;
        found = devices()?;
        let hit = target.as_deref().is_none_or(|address| {
            found.iter().any(|device| device.address.eq_ignore_ascii_case(address))
        });
        let _ = skyward_sys::kmsg(&format!(
            "Bluetooth scan pass {} ({mode}): {} devices; last target {}",
            pass + 1,
            found.len(),
            if hit { "found" } else { "missing" }
        ));
        if hit {
            return Ok(found);
        }
    }
    Ok(found)
}

fn devices() -> Result<Vec<Device>> {
    // Each filter is its own bluetoothctl process. They read the same BlueZ
    // cache, so ask all four at once rather than waiting for four startups
    // in a row.
    let (all, paired, trusted, connected) = std::thread::scope(|scope| {
        let all = scope.spawn(|| device_lines(None));
        let paired = scope.spawn(|| addresses(Some("Paired")));
        let trusted = scope.spawn(|| addresses(Some("Trusted")));
        let connected = scope.spawn(|| addresses(Some("Connected")));
        let all = all
            .join()
            .map_err(|_| anyhow!("the Bluetooth device query did not finish"))
            .and_then(|lines| lines);
        let paired = paired.join().unwrap_or_default();
        let trusted = trusted.join().unwrap_or_default();
        let connected = connected.join().unwrap_or_default();
        (all, paired, trusted, connected)
    });
    let all = all?;
    Ok(all
        .into_iter()
        .map(|(address, name)| Device {
            paired: paired.contains(&address),
            trusted: trusted.contains(&address),
            connected: connected.contains(&address),
            contacts: false,
            messages: false,
            address,
            name,
        })
        .collect())
}

/// The devices `bluetoothctl devices` lists, filtered by a Device1
/// property when `filter` is given, in the order it prints them.
fn device_lines(filter: Option<&str>) -> Result<Vec<(String, String)>> {
    let mut args = vec!["devices"];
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
    volume: Option<u8>,
    muted: bool,
    media: Option<String>,
}

fn status() -> StatusReport {
    let lines = device_lines(Some("Connected")).unwrap_or_default();
    let mut connected = Vec::new();
    let mut audio = Vec::new();
    let mut battery = None;
    for (address, name) in lines {
        let Ok(info) = run(&["info", &address]) else {
            connected.push(Device { address, name, paired: false, trusted: false, connected: true, contacts: false, messages: false });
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
        let contacts = has_contacts(&info);
        let messages = has_messages(&info);
        connected.push(Device {
            address,
            name,
            paired: field("Paired"),
            trusted: field("Trusted"),
            connected: true,
            contacts,
            messages,
        });
    }
    let (volume, muted) = if audio.is_empty() {
        (None, false)
    } else {
        crate::audio_bridge::volume_state().map(|(volume, muted)| (Some(volume), muted)).unwrap_or((None, false))
    };
    let media = if connected.is_empty() {
        None
    } else {
        let addresses: Vec<String> = connected.iter().map(|device| device.address.clone()).collect();
        remote_player_for(&addresses).map(|(_, status)| status)
    };
    StatusReport { connected, battery, audio, volume, muted, media }
}

fn remote_player() -> Option<(String, String)> {
    let addresses: Vec<String> = device_lines(Some("Connected")).ok()?.into_iter().map(|(address, _)| address).collect();
    remote_player_for(&addresses)
}

fn remote_player_for(addresses: &[String]) -> Option<(String, String)> {
    for address in addresses {
        let device = address.replace(':', "_");
        for index in 0..3 {
            let path = format!("/org/bluez/hci0/dev_{device}/player{index}");
            let out = ProcessCommand::new(DBUS_SEND)
                .args([
                    "--system",
                    "--print-reply",
                    "--dest=org.bluez",
                    &path,
                    "org.freedesktop.DBus.Properties.Get",
                    "string:org.bluez.MediaPlayer1",
                    "string:Status",
                ])
                .env("LD_LIBRARY_PATH", GLIBC)
                .stdin(Stdio::null())
                .output()
                .ok()?;
            if !out.status.success() {
                continue;
            }
            let answer = text(&out);
            for status in ["playing", "paused", "stopped"] {
                if answer.contains(&format!("\"{status}\"")) {
                    return Some((path, status.to_string()));
                }
            }
        }
    }
    None
}

fn media_control(action: MediaAction) -> Result<()> {
    let (path, _) = remote_player().context("no remote AVRCP media player")?;
    let method = match action {
        MediaAction::Play => "Play",
        MediaAction::Pause => "Pause",
        MediaAction::Next => "Next",
        MediaAction::Previous => "Previous",
    };
    let out = ProcessCommand::new(DBUS_SEND)
        .args(["--system", "--print-reply", "--dest=org.bluez", &path, &format!("org.bluez.MediaPlayer1.{method}")])
        .env("LD_LIBRARY_PATH", GLIBC)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("control the remote media player with {method}"))?;
    if !out.status.success() {
        bail!("{}", useful_line(&text(&out)).unwrap_or_else(|| "BlueZ refused the media command".into()));
    }
    Ok(())
}

fn is_audio(info: &str) -> bool {
    let info = info.to_ascii_lowercase();
    info.contains("audio sink") || info.contains("audio source") || info.contains("0000110b") || info.contains("0000110a")
}

/// The remote offers the PBAP phonebook server (PSE) that the contacts page
/// reads. A plain headset does not.
fn has_contacts(info: &str) -> bool {
    let info = info.to_ascii_lowercase();
    info.contains("phonebook access") || info.contains("0000112f")
}

/// The remote offers the MAP message server (MSE) that the messages page
/// reads. A plain headset does not.
fn has_messages(info: &str) -> bool {
    let info = info.to_ascii_lowercase();
    info.contains("message access") || info.contains("00001132")
}

#[derive(Clone, Copy)]
enum AgentPrompt {
    Pin,
    Passkey,
    Confirm(u32),
    Authorize,
    AuthorizeService,
}

/// The prompt at the end of what bluetoothctl has printed, if one is waiting
/// for an answer. The KeyboardDisplay agent prints these through readline,
/// so they are recognized before any newline.
fn take_prompt(buffer: &str) -> Option<AgentPrompt> {
    if buffer.contains("Enter PIN code:") {
        return Some(AgentPrompt::Pin);
    }
    if buffer.contains("Enter passkey (number in 0-999999):") {
        return Some(AgentPrompt::Passkey);
    }
    if let Some(rest) = buffer.split_once("Confirm passkey ").map(|(_, rest)| rest) {
        if let Some((digits, _)) = rest.split_once("(yes/no):") {
            let digits: String = digits.chars().filter(|ch| ch.is_ascii_digit()).collect();
            if let Ok(passkey) = digits.parse::<u32>() {
                return Some(AgentPrompt::Confirm(passkey));
            }
        }
    }
    if buffer.contains("Accept pairing (yes/no):") {
        return Some(AgentPrompt::Authorize);
    }
    if buffer.split_once("Authorize service ").is_some_and(|(_, rest)| rest.contains("(yes/no):")) {
        return Some(AgentPrompt::AuthorizeService);
    }
    None
}

fn failure_line(buffer: &str) -> Option<String> {
    buffer
        .lines()
        .map(str::trim)
        .find(|line| {
            line.contains("Failed to pair")
                || line.contains("AuthenticationFailed")
                || line.contains("AuthenticationRejected")
                || line.contains("AuthenticationCanceled")
                || line.contains("not available")
        })
        .map(str::to_string)
}

fn starts_pairing(buffer: &str) -> bool {
    let lower = buffer.to_ascii_lowercase();
    lower.contains("pairing successful") || lower.contains("alreadyexists") || lower.contains("already paired")
}

/// Pair with bluetoothctl's interactive KeyboardDisplay agent. The agent's
/// questions are sent to the UI; their answers come back over `answers`.
fn pair_interactive(address: &str, name: &str, out: &Sender<Outcome>, answers: &Receiver<String>) -> Result<bool> {
    let mut child = ProcessCommand::new(BLUETOOTHCTL)
        .args(["--agent", "KeyboardDisplay"])
        .env("LD_LIBRARY_PATH", GLIBC)
        .env("TERM", "xterm-256color")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("start bluetoothctl for pairing {address}"))?;
    let mut stdin = child.stdin.take().context("bluetoothctl has no input")?;
    let stdout = child.stdout.take().context("bluetoothctl has no output")?;
    let stderr = child.stderr.take();
    let (data_tx, data_rx) = mpsc::channel::<Vec<u8>>();
    thread::Builder::new()
        .name("bluetooth-pair-out".into())
        .spawn(move || {
            let mut stdout = stdout;
            let mut buffer = [0u8; 2048];
            loop {
                match stdout.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => {
                        if data_tx.send(buffer[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        })
        .context("start the bluetoothctl output reader")?;
    if let Some(stderr) = stderr {
        let _ = thread::Builder::new().name("bluetooth-pair-err".into()).spawn(move || {
            let mut stderr = stderr;
            let mut sink = [0u8; 512];
            while let Ok(n) = stderr.read(&mut sink) {
                if n == 0 {
                    break;
                }
            }
        });
    }

    let result = pair_session(&mut stdin, &data_rx, answers, out, address, name);
    let _ = child.kill();
    let _ = child.wait();
    let paired = match result {
        Ok(()) => true,
        Err(e) if is_paired(address) => {
            let _ = skyward_sys::kmsg(&format!("Bluetooth pairing {address}: {e:#}; the bond is present"));
            true
        }
        Err(e) => return Err(e),
    };
    if !paired {
        return Ok(false);
    }
    let _ = run(&["trust", address]);
    match connect_only(address) {
        Ok(connected) => Ok(connected),
        Err(e) => {
            let _ = skyward_sys::kmsg(&format!("Bluetooth pair {address}: the bond is made but connect failed: {e:#}"));
            Ok(false)
        }
    }
}

fn pair_session(
    stdin: &mut ChildStdin,
    data: &Receiver<Vec<u8>>,
    answers: &Receiver<String>,
    out: &Sender<Outcome>,
    address: &str,
    name: &str,
) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(180);
    let mut buffer = String::new();
    let mut registered = false;
    let ready_until = Instant::now() + Duration::from_secs(12);
    let mut alive = true;
    while Instant::now() < ready_until {
        if buffer.contains("Agent registered") || buffer.contains("Agent is already registered") {
            registered = true;
            break;
        }
        if buffer.contains("Failed to register agent") {
            bail!("the Bluetooth pairing agent was refused");
        }
        if !alive {
            break;
        }
        alive = pump(data, &mut buffer);
    }
    if !registered {
        bail!("the Bluetooth pairing agent did not register");
    }
    buffer.clear();
    write!(stdin, "default-agent\n").context("make the pairing agent the default")?;
    let _ = stdin.flush();
    let default_until = Instant::now() + Duration::from_secs(5);
    loop {
        if buffer.contains("Default agent request successful") {
            break;
        }
        if buffer.contains("Failed to request default agent") || buffer.contains("No agent is registered") {
            bail!("the Bluetooth pairing agent was not made the default");
        }
        if !alive {
            bail!("bluetoothctl ended before the pairing agent was ready");
        }
        if Instant::now() >= default_until {
            bail!("the Bluetooth pairing agent was not made the default");
        }
        alive = pump(data, &mut buffer);
    }
    buffer.clear();
    write!(stdin, "pairable on\npair {address}\n").context("send the pairing commands")?;
    let _ = stdin.flush();

    alive = true;
    loop {
        if let Some(prompt) = take_prompt(&buffer) {
            buffer.clear();
            if matches!(prompt, AgentPrompt::AuthorizeService) {
                write!(stdin, "yes\n").context("answer the service authorization")?;
                let _ = stdin.flush();
                continue;
            }
            let shown = match prompt {
                AgentPrompt::Pin => Prompt::Pin,
                AgentPrompt::Passkey => Prompt::Passkey,
                AgentPrompt::Confirm(passkey) => Prompt::Confirm(passkey),
                AgentPrompt::Authorize => Prompt::Authorize,
                AgentPrompt::AuthorizeService => unreachable!(),
            };
            out.send(Outcome::PairPrompt { name: name.to_string(), prompt: shown })
                .context("give the pairing prompt to the page")?;
            let answer = match answers.recv_timeout(Duration::from_secs(120)) {
                Ok(answer) => answer,
                Err(RecvTimeoutError::Timeout) => {
                    let _ = write!(stdin, "no\n");
                    let _ = stdin.flush();
                    bail!("no answer came to the Bluetooth pairing prompt");
                }
                Err(RecvTimeoutError::Disconnected) => bail!("the Bluetooth pairing prompt was closed"),
            };
            let answer = answer.replace(['\r', '\n'], "");
            write!(stdin, "{answer}\n").context("answer the pairing prompt")?;
            let _ = stdin.flush();
            continue;
        }
        if starts_pairing(&buffer) {
            return Ok(());
        }
        if let Some(why) = failure_line(&buffer) {
            let _ = skyward_sys::kmsg(&format!("bluetoothctl pair {address}: {}", buffer.replace('\n', " | ")));
            bail!("{why}");
        }
        if !alive {
            bail!("bluetoothctl ended before the pairing finished");
        }
        if Instant::now() >= deadline {
            bail!("the Bluetooth pairing timed out");
        }
        alive = pump(data, &mut buffer);
    }
}

fn pump(data: &Receiver<Vec<u8>>, buffer: &mut String) -> bool {
    match data.recv_timeout(Duration::from_millis(200)) {
        Ok(chunk) => {
            buffer.push_str(&String::from_utf8_lossy(&chunk));
            true
        }
        Err(RecvTimeoutError::Timeout) => true,
        Err(RecvTimeoutError::Disconnected) => false,
    }
}


fn obex_shell_quote(path: &str) -> String {
    format!("'{}'", path.replace('\'', "'\\''"))
}

fn obex_transfer_status(path: &str) -> Result<String> {
    let out = ProcessCommand::new(DBUS_SEND)
        .args([
            "--system",
            "--print-reply",
            "--dest=org.bluez.obex",
            path,
            "org.freedesktop.DBus.Properties.Get",
            "string:org.bluez.obex.Transfer1",
            "string:Status",
        ])
        .env("LD_LIBRARY_PATH", GLIBC)
        .stdin(Stdio::null())
        .output()
        .context("ask OBEX about the transfer")?;
    if !out.status.success() {
        bail!("{}", useful_line(&text(&out)).unwrap_or_else(|| "OBEX refused the status query".into()));
    }
    let answer = text(&out);
    for state in ["complete", "error", "queued", "active", "suspended"] {
        if answer.contains(&format!("\"{state}\"")) {
            return Ok(state.to_string());
        }
    }
    bail!("unknown OBEX transfer status: {}", answer.trim());
}

fn remove_obex_session(transfer: &str) {
    let Some((session, _)) = transfer.rsplit_once("/transfer") else { return };
    let _ = ProcessCommand::new(DBUS_SEND)
        .args([
            "--system",
            "--print-reply",
            "--dest=org.bluez.obex",
            "/org/bluez/obex",
            "org.bluez.obex.Client1.RemoveSession",
            &format!("objpath:{session}"),
        ])
        .env("LD_LIBRARY_PATH", GLIBC)
        .stdin(Stdio::null())
        .output();
}

/// Ask the glibc OBEX helper for contacts or messages. The helper exits
/// before the worker goes on; a failed session or a phone that was not
/// reachable is reported through the OBEX error text.
fn read_phone(address: &str, mode: &str) -> Result<Vec<String>> {
    let output = ProcessCommand::new(OBEX_READER)
        .arg(mode)
        .arg(address)
        .env("LD_LIBRARY_PATH", GLIBC)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("start the OBEX {mode} reader"))?;
    if !output.status.success() {
        let why = text(&output);
        let why = why.trim();
        bail!("{}", if why.is_empty() { format!("the OBEX {mode} reader failed") } else { why.to_string() });
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(text.lines().filter(|line| !line.trim().is_empty()).map(str::to_string).collect())
}

fn send_file(address: &str, path: &str) -> Result<()> {
    let mut child = ProcessCommand::new(OBEXCTL)
        .env("LD_LIBRARY_PATH", GLIBC)
        .env("TERM", "xterm-256color")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("start obexctl to send {path}"))?;
    let mut stdin = child.stdin.take().context("obexctl has no input")?;
    let stdout = child.stdout.take().context("obexctl has no output")?;
    let (line_tx, line_rx) = mpsc::channel::<String>();
    thread::Builder::new()
        .name("bluetooth-obex-out".into())
        .spawn(move || {
            let reader = BufReader::new(stdout);
            for line in reader.lines() {
                match line {
                    Ok(line) => {
                        if line_tx.send(line).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        })
        .context("start the obexctl reader")?;

    let result = send_file_session(&mut stdin, &line_rx, address, path);
    let _ = child.kill();
    let _ = child.wait();
    result
}

fn send_file_session(
    stdin: &mut ChildStdin,
    lines: &Receiver<String>,
    address: &str,
    path: &str,
) -> Result<()> {
    write!(stdin, "connect {address}\n").context("ask OBEX to connect")?;
    let _ = stdin.flush();
    let until = Instant::now() + Duration::from_secs(35);
    let mut failure = None;
    let mut connected = false;
    while Instant::now() < until {
        match lines.recv_timeout(Duration::from_millis(200)) {
            Ok(line) => {
                if line.contains("Connection successful") {
                    connected = true;
                    break;
                }
                if line.contains("Failed to connect") || line.contains("Client proxy not available") {
                    failure = Some(line.trim().to_string());
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                failure = Some("obexctl ended before the session opened".into());
                break;
            }
        }
    }
    if !connected {
        bail!("{}", failure.unwrap_or_else(|| "the OBEX session did not open".into()));
    }

    write!(stdin, "send {}\n", obex_shell_quote(path)).context("ask OBEX to send the file")?;
    let _ = stdin.flush();
    let until = Instant::now() + Duration::from_secs(35);
    let mut transfer = None;
    failure = None;
    while Instant::now() < until {
        match lines.recv_timeout(Duration::from_millis(200)) {
            Ok(line) => {
                let line = line.trim();
                if let Some(path) = line.strip_prefix("Transfer ") {
                    transfer = Some(path.to_string());
                    break;
                }
                if line.contains("Failed to send")
                    || line.contains("Command not supported")
                    || line.contains("Session not available")
                {
                    failure = Some(line.to_string());
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                failure = Some("obexctl ended before the transfer started".into());
                break;
            }
        }
    }
    let Some(transfer) = transfer else {
        bail!("{}", failure.unwrap_or_else(|| "OBEX did not start the transfer".into()));
    };

    let until = Instant::now() + Duration::from_secs(180);
    loop {
        match obex_transfer_status(&transfer)? {
            state if state == "complete" => break,
            state if state == "error" => {
                remove_obex_session(&transfer);
                bail!("the OBEX transfer ended in error");
            }
            _ => {}
        }
        if Instant::now() >= until {
            remove_obex_session(&transfer);
            bail!("the OBEX transfer timed out");
        }
        thread::sleep(Duration::from_millis(250));
    }
    remove_obex_session(&transfer);
    Ok(())
}

fn connect_only(address: &str) -> Result<bool> {
    let out = run_with_timeout(&["connect", address], Duration::from_secs(20))?;
    let answer = text(&out);
    Ok(answer.contains("Connection successful") || answer.contains("Already Connected"))
}

fn connect_device(address: &str) -> Result<()> {
    // Pairing already trusts the device. Trusting it again before every
    // connection cost another bluetoothctl startup before the headset was
    // even asked to connect.
    if connect_only(address)? {
        Ok(())
    } else {
        bail!("the headset did not connect")
    }
}

fn disconnect_device(address: &str) -> Result<()> {
    let out = run_with_timeout(&["disconnect", address], Duration::from_secs(20))?;
    let answer = text(&out);
    if !out.status.success() {
        bail!("{}", useful_line(&answer).unwrap_or_else(|| "the headset did not disconnect".into()));
    }
    Ok(())
}

fn forget_device(address: &str) -> Result<()> {
    let out = run(&["remove", address])?;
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
    run(&["info", address])
        .map(|out| text(&out).contains("Paired: yes"))
        .unwrap_or(false)
}

/// Whether BlueZ has an entry for `address`, and whether it carries a
/// pairing key. A remembered target may be present without one.
struct LinkState {
    known: bool,
    paired: bool,
}

fn link_state(address: &str) -> LinkState {
    run(&["info", address])
        .map(|out| {
            let text = text(&out);
            let known = text.lines().any(|line| line.trim_start().starts_with("Device ")) && !text.contains("not available");
            LinkState { known, paired: text.contains("Paired: yes") }
        })
        .unwrap_or(LinkState { known: false, paired: false })
}

/// Run one bluetoothctl command and wait for its own completion, with an
/// outer bound in case BlueZ does not answer. A command that finishes
/// quickly is not held until the bound: bluetoothctl's own `--timeout`
/// option deliberately waits out the whole timeout even after the command
/// has completed, which made device queries and status checks take five
/// seconds each. A short bound gives the same protection without the wait.
fn run(args: &[&str]) -> Result<Output> {
    run_with_timeout(args, Duration::from_secs(5))
}

fn run_with_timeout(args: &[&str], limit: Duration) -> Result<Output> {
    let mut command = ProcessCommand::new(BLUETOOTHCTL);
    command
        .args(args)
        .env("LD_LIBRARY_PATH", GLIBC)
        .env("TERM", "xterm-256color")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().with_context(|| format!("run bluetoothctl {}", args.join(" ")))?;
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        bail!("bluetoothctl {} gave no output pipe", args.join(" "));
    };
    let Some(stderr) = child.stderr.take() else {
        let _ = child.kill();
        let _ = child.wait();
        bail!("bluetoothctl {} gave no error pipe", args.join(" "));
    };
    let out = thread::spawn(move || {
        let mut stdout = stdout;
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });
    let err = thread::spawn(move || {
        let mut stderr = stderr;
        let mut bytes = Vec::new();
        let _ = stderr.read_to_end(&mut bytes);
        bytes
    });
    let until = Instant::now() + limit;
    let mut timed_out = false;
    let status = loop {
        if let Some(status) = child.try_wait().context("wait for bluetoothctl")? {
            break status;
        }
        if Instant::now() >= until {
            timed_out = true;
            let _ = child.kill();
            break child.wait().context("wait for timed-out bluetoothctl")?;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let stdout = out.join().unwrap_or_default();
    let mut stderr = err.join().unwrap_or_default();
    if timed_out {
        stderr.extend_from_slice(format!("\nbluetoothctl timed out after {}s\n", limit.as_secs()).as_bytes());
    }
    Ok(Output { status, stdout, stderr })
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
