//! The experimental Bluetooth controller: its power, firmware and HCI
//! device. This is the first step only; no Bluetooth stack, pairing, audio
//! or file transfer is here yet.

use anyhow::{Context, Result, bail};
use skyward_config::DeviceConfig;
use std::fs::{self, File, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

/// The firmware files the controller asks its loader for. The phone keeps
/// them in this partition, under `image/qca`; the loader looks in
/// `/etc/firmware`, where the files are put, as the WLAN's are.
const BLUETOOTH_PARTITION: &str = "bluetooth";
const FIRMWARE_DIR: &str = "/etc/firmware";
const FIRMWARE_AT: &str = "/mnt/bt_firmware";
const FIRMWARE_PATH: &str = "/sys/module/firmware_class/parameters/path";

/// Where the power driver and the HCI UART are on this phone. The UART is
/// SE14, the one the firmware and the power node name `bt_kiwi`.
const BTPOWER: &str = "/dev/btpower";
const TTY: &str = "/dev/ttyHS0";
const HCI0: &str = "/sys/class/bluetooth/hci0";
const RFKILL: &str = "/sys/class/rfkill";

/// The kernel's power ioctl and HCI line discipline. The latter comes from
/// `drivers/bluetooth/hci_uart.h`; no userspace header in the recovery
/// carries it.
const BT_CMD_PWR_CTRL: libc::c_ulong = 0xbfad;
const HCIUARTSETPROTO: libc::c_ulong = 0x4004_55c8;
const TIOCSETD: libc::c_ulong = 0x5423;
const N_HCI: libc::c_int = 15;
const HCI_UART_QCA: libc::c_int = 8;

#[derive(Clone, Copy)]
pub enum Command {
    On,
    Off,
}

pub struct Outcome {
    pub on: bool,
    pub result: Result<String, String>,
}

/// The work runs on one thread, one command at a time, so the page loop
/// never waits for firmware.
pub struct Worker {
    commands: Sender<Command>,
    outcomes: Receiver<Outcome>,
}

impl Worker {
    pub fn start(cfg: DeviceConfig) -> Result<Self> {
        let (commands, asked) = mpsc::channel();
        let (told, outcomes) = mpsc::channel();
        thread::Builder::new().name("bluetooth".into()).spawn(move || {
            let controller = Controller { cfg };
            while let Ok(command) = asked.recv() {
                let on = matches!(command, Command::On);
                let result = if on { controller.enable() } else { controller.disable() }
                    .map_err(|e| format!("{e:#}"));
                if told.send(Outcome { on, result }).is_err() {
                    break;
                }
            }
        })?;
        Ok(Self { commands, outcomes })
    }

    pub fn send(&self, command: Command) -> Result<()> {
        self.commands.send(command).map_err(|_| anyhow::anyhow!("the Bluetooth worker has ended"))
    }

    pub fn poll(&self) -> Option<Outcome> {
        self.outcomes.try_recv().ok()
    }
}

struct Controller {
    cfg: DeviceConfig,
}

impl Controller {
    fn enable(&self) -> Result<String> {
        // A second start finds the controller already there: only its radio
        // may have been blocked by the switch.
        if Path::new(HCI0).exists() {
            unblock_hci()?;
            return Ok(hci_name());
        }
        install_firmware()?;
        self.load_modules()?;

        // A serdev HCI device can appear at module load, without a
        // userspace attach. Give it time before asking for the UART.
        if let Some(hci) = wait_hci(Duration::from_secs(6)) {
            let _ = unblock_all();
            return Ok(hci);
        }

        power_on()?;
        let tty = attach_uart()?;
        if let Some(hci) = wait_hci(Duration::from_secs(25)) {
            // The line discipline is bound to this open tty; closing it
            // would take hci0 down again.
            std::mem::forget(tty);
            unblock_hci()?;
            Ok(hci)
        } else {
            drop(tty);
            bail!("hci0 did not appear after the Bluetooth UART was attached")
        }
    }

    fn disable(&self) -> Result<String> {
        if !Path::new(HCI0).exists() {
            return Ok(String::new());
        }
        let at = hci_rfkill()?.context("the controller has no Bluetooth rfkill switch")?;
        write_rfkill(&at, true)?;
        Ok(String::new())
    }

    fn load_modules(&self) -> Result<()> {
        let dirs: Vec<PathBuf> = self
            .cfg
            .modules
            .sources
            .iter()
            .flat_map(|source| skyward_modules::source_dirs(source).unwrap_or_default())
            .filter(|dir| dir.is_dir())
            .collect();
        if dirs.is_empty() {
            bail!("the phone has no module folders");
        }
        let required = [
            "rfkill".to_string(),
            "bluetooth".to_string(),
            "hci_uart".to_string(),
            "btqca".to_string(),
        ];
        skyward_modules::load(&dirs, &required).context("load the Bluetooth HCI modules")?;
        // The power driver is a vendor module. It may be absent on a phone
        // whose kernel brings the controller up itself; the rest of the
        // start then reports that there is no power node.
        for name in ["btpower", "btfmcodec", "btfm_slim_codec", "radio-i2c-rtc6226-qca"] {
            if let Err(e) = skyward_modules::load(&dirs, &[name.to_string()]) {
                note(&format!("bluetooth module {name} was not loaded: {e:#}"));
            }
        }
        Ok(())
    }
}

/// Put every file the Bluetooth partition holds under `qca/` in the folder
/// the firmware loader reads. Flattening is deliberate: the phone keeps
/// them under `image/qca`, and the driver asks for `qca/<name>`.
fn install_firmware() -> Result<()> {
    let dst = Path::new(FIRMWARE_DIR).join("qca");
    fs::create_dir_all(&dst).with_context(|| format!("make {}", dst.display()))?;
    let mut copied = 0usize;
    let at = Path::new(FIRMWARE_AT);
    fs::create_dir_all(at).with_context(|| format!("make {}", at.display()))?;
    // This partition is one per slot; `/by-name/bluetooth` itself is not
    // there. The phone's own table says which slot's is mounted, and that
    // table's slot select is what resolves it to bluetooth_a or _b.
    let mounted = (|| -> Result<()> {
        let (device, filesystem, options) = match skyward_block::fstab::partition(BLUETOOTH_PARTITION)? {
            Some(entry) => (skyward_block::fstab::device(&entry)?, entry.filesystem, entry.options),
            None => {
                let suffix = skyward_block::slot_suffix()?.unwrap_or_default();
                let by_name = Path::new(skyward_block::BY_NAME).join(format!("{BLUETOOTH_PARTITION}{suffix}"));
                if !by_name.exists() {
                    bail!("the phone has no {} partition", by_name.display());
                }
                (by_name.to_string_lossy().into_owned(), "vfat".to_string(), vec!["ro".to_string()])
            }
        };
        note(&format!("the Bluetooth firmware device is {device} ({filesystem})"));
        // The Bluetooth firmware partition is vfat, which mount_ro does
        // not try; the phone's own table gives the filesystem and options.
        skyward_block::mount::mount(Path::new(&device), at, &filesystem, &options)
    })();
    match &mounted {
        Ok(()) => note(&format!("the Bluetooth firmware partition is mounted at {}", at.display())),
        Err(e) => note(&format!("the Bluetooth firmware partition did not mount: {e:#}")),
    }
    if mounted.is_ok() {
        copied = copy_tree(at, &dst).with_context(|| format!("copy {} to {}", at.display(), dst.display()))?;
        let _ = skyward_block::mount::umount(at);
    }
    if copied == 0 {
        for source in ["/vendor/bt_firmware", "/bt_firmware"] {
            let source = Path::new(source);
            if source.is_dir() {
                copied = copy_tree(source, &dst).unwrap_or(0);
                if copied > 0 {
                    break;
                }
            }
        }
    }
    if copied == 0 {
        bail!("no Bluetooth firmware was found in the bluetooth partition");
    }
    // Make the kernel's direct loader search the folder too. The browser
    // sets this for its GPU firmware; setting it here again covers the case
    // where it has run since.
    let _ = fs::write(FIRMWARE_PATH, FIRMWARE_DIR);
    note(&format!("{copied} Bluetooth firmware files are in {}", dst.display()));
    Ok(())
}

fn copy_tree(from: &Path, to: &Path) -> Result<usize> {
    let mut count = 0;
    for entry in fs::read_dir(from).with_context(|| format!("read {}", from.display()))? {
        let entry = entry?;
        let path = entry.path();
        if path.is_dir() {
            count += copy_tree(&path, to)?;
        } else {
            let name = entry.file_name();
            fs::copy(&path, to.join(&name)).with_context(|| format!("copy {}", path.display()))?;
            count += 1;
        }
    }
    Ok(count)
}

/// Power the controller through the vendor power driver. When the driver
/// has an rfkill of its own, that is used: its unblock path is the same
/// power call the stock HAL reaches through its ioctl.
fn power_on() -> Result<()> {
    if let Some(at) = btpower_rfkill()? {
        write_rfkill(&at, false)?;
        return Ok(());
    }
    let until = Instant::now() + Duration::from_secs(3);
    while !Path::new(BTPOWER).exists() {
        if Instant::now() >= until {
            bail!("the Bluetooth power node {BTPOWER} did not appear");
        }
        thread::sleep(Duration::from_millis(100));
    }
    let node = OpenOptions::new()
        .read(true)
        .write(true)
        .open(BTPOWER)
        .with_context(|| format!("open {BTPOWER}"))?;
    if unsafe { libc::ioctl(node.as_raw_fd(), BT_CMD_PWR_CTRL as _, 1 as libc::c_ulong) } < 0 {
        return Err(std::io::Error::last_os_error()).with_context(|| format!("power {BTPOWER}"));
    }
    note("the Bluetooth controller was powered on");
    Ok(())
}

/// Bind the HCI line discipline to the controller's UART. The file is kept
/// open by the caller while the kernel registers hci0.
fn attach_uart() -> Result<File> {
    let tty = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY)
        .open(TTY)
        .with_context(|| format!("open {TTY}"))?;
    let discipline = N_HCI;
    if unsafe { libc::ioctl(tty.as_raw_fd(), TIOCSETD as _, &discipline) } < 0 {
        return Err(std::io::Error::last_os_error()).with_context(|| format!("set N_HCI on {TTY}"));
    }
    if unsafe { libc::ioctl(tty.as_raw_fd(), HCIUARTSETPROTO as _, HCI_UART_QCA as libc::c_ulong) } < 0 {
        return Err(std::io::Error::last_os_error()).with_context(|| format!("set the QCA protocol on {TTY}"));
    }
    note(&format!("the QCA HCI protocol is bound to {TTY}"));
    Ok(tty)
}

fn wait_hci(timeout: Duration) -> Option<String> {
    let until = Instant::now() + timeout;
    loop {
        if Path::new(HCI0).exists() {
            return Some(hci_name());
        }
        if Instant::now() >= until {
            return None;
        }
        thread::sleep(Duration::from_millis(200));
    }
}

fn hci_name() -> String {
    match fs::read_to_string(Path::new(HCI0).join("address")) {
        Ok(address) if !address.trim().is_empty() => format!("hci0 {}", address.trim()),
        _ => "hci0".to_string(),
    }
}

fn hci_rfkill() -> Result<Option<PathBuf>> {
    rfkill(b"hci")
}

fn btpower_rfkill() -> Result<Option<PathBuf>> {
    rfkill(b"bt_power")
}

fn rfkill(name: &[u8]) -> Result<Option<PathBuf>> {
    let root = Path::new(RFKILL);
    if !root.is_dir() {
        return Ok(None);
    }
    for entry in fs::read_dir(root).with_context(|| format!("read {}", root.display()))? {
        let at = entry?.path();
        if fs::read_to_string(at.join("type")).ok().is_some_and(|t| t.trim() == "bluetooth")
            && fs::read_to_string(at.join("name")).ok().is_some_and(|n| n.trim().as_bytes() == name)
        {
            return Ok(Some(at));
        }
    }
    Ok(None)
}

fn unblock_hci() -> Result<()> {
    if let Some(at) = hci_rfkill()? {
        write_rfkill(&at, false)?;
    }
    Ok(())
}

fn unblock_all() -> Result<()> {
    for at in all_bluetooth()? {
        write_rfkill(&at, false)?;
    }
    Ok(())
}

fn all_bluetooth() -> Result<Vec<PathBuf>> {
    let root = Path::new(RFKILL);
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(root).with_context(|| format!("read {}", root.display()))? {
        let at = entry?.path();
        if fs::read_to_string(at.join("type")).ok().is_some_and(|t| t.trim() == "bluetooth") {
            out.push(at);
        }
    }
    Ok(out)
}

fn write_rfkill(at: &Path, blocked: bool) -> Result<()> {
    fs::write(at.join("state"), if blocked { "1\n" } else { "0\n" })
        .with_context(|| format!("write the rfkill state of {}", at.display()))
}

fn note(text: &str) {
    let _ = skyward_sys::kmsg(text);
}
