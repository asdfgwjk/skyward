//! The experimental Bluetooth controller, through the vendor Bluetooth HAL.
//! It brings up hci0, starts BlueZ and its D-Bus, and runs the audio and OBEX
//! daemons. Pairing, the device page, audio, OBEX, PBAP/MAP and AVRCP are
//! driven from the UI and the workers beside it.

use anyhow::{Context, Result, bail};
use skyward_binder::driver::Binder;
use skyward_binder::parcel::{Parcel, Reader};
use skyward_binder::serve::{Object, Objects};
use skyward_binder::service;
use skyward_binder::status::{self, Refusal};
use skyward_config::DeviceConfig;
use std::collections::HashMap;
use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

/// Where the controller firmware lives in the installed system. Its files
/// are under `image/` on the Bluetooth partition.
const HAL_FIRMWARE: &str = "/vendor/bt_firmware";
const FIRMWARE_DIR: &str = "/etc/firmware";
const FIRMWARE_PATH: &str = "/sys/module/firmware_class/parameters/path";

/// The AIDL interface the vendor HAL registers, and the class of its
/// callbacks. The program loads the recovery's libbinder, so its AIDL
/// calls carry the same mark as the recovery's service directory.
const HAL_PROGRAM: &str = "/vendor/bin/hw/android.hardware.bluetooth@aidl-service-qti";
/// The vendor Bluetooth HAL asks the thermal service for the chip's
/// temperature while it powers the controller up. The recovery has no
/// lazy-service start for it, so bring it up beside the HAL.
const THERMAL_PROGRAM: &str = "/vendor/bin/hw/android.hardware.thermal-service.qti";
const HAL_SERVICE: &str = "android.hardware.bluetooth.IBluetoothHci/default";
const HAL_INTERFACE: &str = "android.hardware.bluetooth.IBluetoothHci";
const CALLBACK_INTERFACE: &str = "android.hardware.bluetooth.IBluetoothHciCallbacks";
const DBUS_PROGRAM: &str = "/usr/bin/dbus-daemon";
const BLUEZ_PROGRAM: &str = "/usr/libexec/bluetooth/bluetoothd";
const DBUS_CONFIG: &str = "/skyward/bluez/dbus.conf";
const DBUS_SOCKET: &str = "/run/dbus/system_bus_socket";
const DBUS_SEND: &str = "/usr/bin/dbus-send";
const OBEXD_PROGRAM: &str = "/usr/lib/bluetooth/obexd";
const OBEXD_LIBRARIES: &str = "/skyward/bluez/musl/lib";
const OBEXD_ROOT: &str = "/sdcard/Bluetooth";
const BLUEALSA_PROGRAM: &str = "/usr/bin/bluealsa";
const BLUEALSA_APLAY_PROGRAM: &str = "/usr/bin/bluealsa-aplay";
const AVRCP_PLAYER_PROGRAM: &str = "/usr/bin/skyward-avrcp-player";
const BLUEALSA_LIBRARIES: &str = "/usr/lib/aarch64-linux-gnu";
const BLUEALSA_STATE: &str = "/var/lib/bluealsa";
/// Pairing keys and device cache kept across recovery starts. The recovery
/// root is a ramdisk, so BlueZ's own /var/lib/bluetooth would start empty
/// every reboot; the persist partition is small, permanent and available
/// before the data partition.
const BLUEZ_STORAGE: &str = "/mnt/vendor/persist/skyward/bluetooth";
/// A separate copy of the pairings, keyed only by device address. The
/// remembered target is restored into the current adapter directory, so a
/// store that did not survive can still be recovered.
const BLUEZ_BACKUP: &str = "/mnt/vendor/persist/skyward/bluetooth-backup";
/// The adapter directory BlueZ actually used on the last start, so the
/// target entry can be made before BlueZ starts next time.
const BLUEZ_ADAPTER_FILE: &str = "/mnt/vendor/persist/skyward/bluetooth-adapter";
/// Android's classic pairing records. The recovery has no Android Bluetooth
/// stack of its own, but the user's already-paired headset can be handed to
/// BlueZ instead of making them pair it again in recovery.
const ANDROID_BT_CONFIGS: [&str; 4] = [
    "/data/misc/bluetooth/bt_config.conf",
    "/data/misc/bluedroid/bt_config.conf",
    "/data/misc/bluetooth/bt_config.bak",
    "/data/misc/bluedroid/bt_config.bak",
];
/// The controller address BlueZ uses for its storage directory.
const HCI0_ADDRESS: &str = "/sys/class/bluetooth/hci0/address";
/// The phone's Bluetooth address, read from Android's store and kept so it
/// can be given to the vendor HAL before /data is opened next time.
const BT_CONTROLLER_ADDRESS_FILE: &str = "/mnt/vendor/persist/skyward/bluetooth-address";
/// Properties the vendor Bluetooth HAL reads for the controller address.
const BT_CONTROLLER_ADDRESS_PROPERTIES: [&str; 5] = [
    "ro.boot.btmacaddr",
    "persist.vendor.service.bdroid.bdaddr",
    "persist.service.bdroid.bdaddr",
    "persist.bluetooth.bdaddr",
    "persist.vendor.bluetooth.bdaddr",
];

/// The methods of IBluetoothHci, in the order it declares them, and of
/// IBluetoothHciCallbacks.
const CLOSE: u32 = 1;
const INITIALIZE: u32 = 2;
const SEND_ACL: u32 = 3;
const SEND_COMMAND: u32 = 4;
const SEND_ISO: u32 = 5;
const SEND_SCO: u32 = 6;
const ACL_RECEIVED: u32 = 1;
const EVENT_RECEIVED: u32 = 2;
const INITIALIZATION_COMPLETE: u32 = 3;
const ISO_RECEIVED: u32 = 4;
const SCO_RECEIVED: u32 = 5;

/// The marks the HCI virtual controller driver puts before each packet.
const HCI_COMMAND: u8 = 0x01;
const HCI_ACL: u8 = 0x02;
const HCI_SCO: u8 = 0x03;
const HCI_EVENT: u8 = 0x04;
const HCI_ISO: u8 = 0x05;

/// The H4 protocol of the kernel's HCI UART line discipline. The bridge
/// gives it a pseudo-terminal, so the kernel makes hci0 without hci_vhci.
const N_HCI: libc::c_int = 15;
const TIOCSETD: libc::c_int = 0x5423;
const HCIUARTSETPROTO: libc::c_int = 0x4004_55c8;
const HCI_UART_H4: libc::c_ulong = 0;

/// Bringing up an HCI device, as BlueZ's `hciconfig up` does it.
const AF_BLUETOOTH: libc::c_int = 31;
const BTPROTO_HCI: libc::c_int = 1;
const HCIDEVUP: libc::c_int = 0x4004_48c9;
const HCIDEVDOWN: libc::c_int = 0x4004_48ca;

#[derive(Clone)]
pub enum Command {
    /// Bring the controller up. `target` is the audio device last used, so
    /// the store can keep a connectable entry for it when discovery is off.
    On { target: Option<String> },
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
            let mut controller = Controller { cfg, bridge: None };
            while let Ok(command) = asked.recv() {
                let (on, result) = match command {
                    Command::On { target } => (true, controller.enable(target)),
                    Command::Off => (false, controller.disable()),
                };
                let result = result.map_err(|e| format!("{e:#}"));
                match &result {
                    Ok(what) => note(&format!("Bluetooth switch {} succeeded: {what}", if on { "on" } else { "off" })),
                    Err(e) => note(&format!("Bluetooth switch {} failed: {e}", if on { "on" } else { "off" })),
                }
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
    bridge: Option<Bridge>,
}

impl Controller {
    fn enable(&mut self, target: Option<String>) -> Result<String> {
        install_firmware()?;
        self.load_modules()?;
        // Android's controller address is on the data partition, and the
        // vendor HAL chooses the controller address when its service starts.
        // If data is still locked then, it falls back to a fresh 22:22
        // address every boot and no link key can match. Give it the real
        // address before starting the service. Once known, the saved copy
        // lets Bluetooth start before data is unlocked on later boots;
        // otherwise wait for data.
        let mut address = read_android_adapter();
        let mut from_android = address.is_some();
        if address.is_none() {
            address = read_saved_controller_address();
        }
        if address.is_none() {
            wait_for_data_open();
            address = read_android_adapter();
            from_android = address.is_some();
            if address.is_none() {
                address = read_saved_controller_address();
            }
        }
        if let Some(address) = address {
            if from_android {
                note(&format!("Bluetooth controller address from Android: {address}"));
            } else {
                note(&format!("Bluetooth controller address from the saved copy: {address}"));
            }
            set_controller_address_properties(&address);
        } else {
            note("Bluetooth controller address was not found in Android's config or in the saved copy");
        }
        start_hal()?;
        let (packets, waiting) = mpsc::channel();
        let active = Arc::new(AtomicBool::new(false));
        initialize_hal(packets, active.clone())?;
        let bridge = match Bridge::start(waiting, active) {
            Ok(bridge) => bridge,
            Err(e) => {
                let _ = close_hal();
                return Err(e);
            }
        };
        let up = match bridge.bring_up() {
            Ok(()) => {
                note("the virtual HCI device is up");
                true
            }
            Err(e) => {
                note(&format!("the virtual HCI device was made but did not come up: {e:#}"));
                false
            }
        };
        if let Err(e) = start_bluez(target.as_deref()) {
            note(&format!("the BlueZ daemons did not start: {e:#}"));
            bridge.stop();
            let _ = close_hal();
            return Err(e);
        }
        if let Err(e) = start_avrcp_player() {
            note(&format!("the AVRCP media player did not start: {e:#}"));
        }
        if let Err(e) = start_obexd() {
            note(&format!("the OBEX file transfer daemon did not start: {e:#}"));
        }
        if let Err(e) = start_bluealsa() {
            note(&format!("the BlueALSA audio daemon did not start: {e:#}"));
        } else if let Err(e) = start_bluealsa_player() {
            note(&format!("the BlueALSA A2DP receiver did not start: {e:#}"));
        }
        self.bridge = Some(bridge);
        Ok(if up { "hci0 is up; BlueZ is running".into() } else { "hci0 was created; BlueZ is running".into() })
    }

    fn disable(&mut self) -> Result<String> {
        if let Some(bridge) = self.bridge.take() {
            bridge.stop();
        }
        close_hal()?;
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
        let required = ["rfkill".to_string(), "bluetooth".to_string(), "hci_uart".to_string(), "btqca".to_string()];
        skyward_modules::load(&dirs, &required).context("load the Bluetooth HCI modules")?;
        // The vendor power driver and the codecs the vendor HAL expects.
        // rfcomm is what BlueZ uses to listen for Object Push; it is optional
        // because a kernel may have it built in, or not have it at all.
        for name in ["btpower", "btfmcodec", "btfm_slim_codec", "radio-i2c-rtc6226-qca", "rfcomm", "bnep"] {
            if let Err(e) = skyward_modules::load(&dirs, &[name.to_string()]) {
                note(&format!("bluetooth module {name} was not loaded: {e:#}"));
            }
        }
        Ok(())
    }
}

/// Mount the firmware partition where the vendor HAL looks for it and put
/// the same files where the kernel's loader does as well.
fn install_firmware() -> Result<()> {
    let at = mount_bluetooth()?;
    let dst = Path::new(FIRMWARE_DIR).join("qca");
    fs::create_dir_all(&dst).with_context(|| format!("make {}", dst.display()))?;
    let copied = copy_tree(&at, &dst).with_context(|| format!("copy {} to {}", at.display(), dst.display()))?;
    if copied == 0 {
        bail!("no Bluetooth firmware was found under {}", at.display());
    }
    // The stock init links this too; some of the vendor HAL's paths use it.
    if !Path::new("/bt_firmware").exists() {
        let _ = std::os::unix::fs::symlink(HAL_FIRMWARE, "/bt_firmware");
    }
    let _ = fs::write(FIRMWARE_PATH, FIRMWARE_DIR);
    note(&format!("{copied} Bluetooth firmware files are under {}", at.display()));
    Ok(())
}

fn mount_bluetooth() -> Result<PathBuf> {
    match skyward_block::fstab::mount("bluetooth") {
        Ok(at) => {
            if at == Path::new(HAL_FIRMWARE) {
                return Ok(at);
            }
            // The HAL names /vendor/bt_firmware even where the phone's
            // table mounts it elsewhere.
            fs::create_dir_all(HAL_FIRMWARE).with_context(|| format!("make {HAL_FIRMWARE}"))?;
            if !skyward_block::mount::is_mount_point(Path::new(HAL_FIRMWARE))? {
                skyward_block::mount::bind(&at, Path::new(HAL_FIRMWARE))
                    .with_context(|| format!("show {} at {HAL_FIRMWARE}", at.display()))?;
            }
            Ok(PathBuf::from(HAL_FIRMWARE))
        }
        Err(e) => {
            note(&format!("the Bluetooth firmware partition did not mount through the table: {e:#}"));
            let suffix = skyward_block::slot_suffix()?.unwrap_or_default();
            let device = Path::new(skyward_block::BY_NAME).join(format!("bluetooth{suffix}"));
            if !device.exists() {
                bail!("the phone has no {} partition", device.display());
            }
            let at = Path::new(HAL_FIRMWARE);
            fs::create_dir_all(at).with_context(|| format!("make {}", at.display()))?;
            if !skyward_block::mount::is_mount_point(at)? {
                skyward_block::mount::mount(&device, at, "vfat", &["ro".to_string()])
                    .with_context(|| format!("mount {} at {HAL_FIRMWARE}", device.display()))?;
            }
            Ok(at.to_path_buf())
        }
    }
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

/// The callback object the vendor HAL holds after it initializes the
/// controller. HCI packets from the controller are handed to the bridge
/// that writes them to the virtual HCI device.
struct Callbacks {
    init: Arc<(Mutex<Option<i32>>, Condvar)>,
    packets: Sender<Vec<u8>>,
    active: Arc<AtomicBool>,
}

impl Object<Binder> for Callbacks {
    fn interface(&self) -> &'static str {
        CALLBACK_INTERFACE
    }

    fn version(&self) -> i32 {
        1
    }

    fn hash(&self) -> &'static str {
        "00000000000000000000000000000000"
    }

    fn call(&self, _with: &Binder, code: u32, read: &mut Reader) -> Result<Option<Parcel>, Refusal> {
        match code {
            ACL_RECEIVED | EVENT_RECEIVED | ISO_RECEIVED | SCO_RECEIVED => {
                let data = read.blob().map_err(|e| Refusal::illegal_argument(e.to_string()))?;
                if self.active.load(Ordering::Acquire) {
                    let kind = match code {
                        ACL_RECEIVED => HCI_ACL,
                        EVENT_RECEIVED => HCI_EVENT,
                        ISO_RECEIVED => HCI_ISO,
                        SCO_RECEIVED => HCI_SCO,
                        _ => unreachable!(),
                    };
                    let mut packet = Vec::with_capacity(data.len() + 1);
                    packet.push(kind);
                    packet.extend_from_slice(&data);
                    let _ = self.packets.send(packet);
                }
            }
            INITIALIZATION_COMPLETE => {
                let value = read.i32().map_err(|e| Refusal::illegal_argument(e.to_string()))?;
                let (lock, wake) = &*self.init;
                if let Ok(mut answer) = lock.lock() {
                    *answer = Some(value);
                    wake.notify_all();
                }
            }
            _ => return Ok(None),
        }
        Ok(Some(status::went_through()))
    }
}

/// Start the vendor HAL only when the switch is turned on. Starting it at
/// boot was the change made in r228; keeping it off the boot path leaves
/// the key services and data decryption as they were.
fn start_hal() -> Result<()> {
    start_program(THERMAL_PROGRAM, &[], "vendor thermal HAL", android_libraries())?;
    start_program(HAL_PROGRAM, &[], "vendor Bluetooth HAL", android_libraries())
}

fn android_libraries() -> Vec<String> {
    let mut libraries: Vec<String> = vec!["/system/lib64".into(), "/vendor/lib64".into(), "/vendor/lib64/hw".into()];
    if let Some(bundle) = crate::secure::libraries_or_none() {
        libraries.push(bundle.to_string_lossy().into_owned());
    }
    libraries.push("/mnt/system/system/lib64".into());
    libraries.push("/mnt/system/system/lib64/bootstrap".into());
    libraries
}

/// Start one of the phone's own services for this experiment. The service
/// runs as root with no supplementary groups, so it needs no group the
/// recovery's vendor/odm account files may not carry.
fn start_program(path: &str, args: &[&str], what: &str, libraries: Vec<String>) -> Result<()> {
    start_program_env(path, args, what, libraries, Vec::new())
}

fn start_program_env(
    path: &str,
    args: &[&str],
    what: &str,
    libraries: Vec<String>,
    environment: Vec<(String, String)>,
) -> Result<()> {
    if crate::services::running(path).is_some() {
        note(&format!("the {what} service is already running"));
        return Ok(());
    }
    let service = skyward_config::Service {
        path: path.to_string(),
        args: args.iter().map(|word| word.to_string()).collect(),
        libraries,
        oneshot: false,
        ready_property: None,
        ready_service: None,
        registers: Vec::new(),
        ready_hardware_service: None,
        early: false,
        when: None,
        user: Some("root".into()),
        groups: Vec::new(),
        capabilities: Vec::new(),
    };
    let started = skyward_programs::secure::Started {
        service,
        sockets: Vec::new(),
        environment,
        anew: false,
    };
    note(&format!("starting the {what} service"));
    crate::services::start(&[started], None).with_context(|| format!("start the {what}"))?;
    note(&format!("the {what} service was started"));
    Ok(())
}

/// Start BlueALSA's A2DP source and sink, which registers both A2DP
/// endpoints with BlueZ. The browser audio bridge writes PCM to the source;
/// a phone can stream to the sink.
fn start_bluealsa() -> Result<()> {
    fs::create_dir_all(BLUEALSA_STATE).with_context(|| format!("make {BLUEALSA_STATE}"))?;
    start_program(
        BLUEALSA_PROGRAM,
        &[
            "--loglevel=info",
            "-p",
            "a2dp-source",
            "-p",
            "a2dp-sink",
            "-p",
            "hfp-ag",
            "-c",
            "sbc",
            "-c",
            "cvsd",
            "--xapl-resp-name=iPhone",
        ],
        "BlueALSA daemon",
        vec![BLUEALSA_LIBRARIES.to_string()],
    )?;
    let until = Instant::now() + Duration::from_secs(5);
    let mut last = String::new();
    loop {
        let answer = ProcessCommand::new(DBUS_SEND)
            .args([
                "--system",
                "--print-reply",
                "--dest=org.freedesktop.DBus",
                "/",
                "org.freedesktop.DBus.NameHasOwner",
                "string:org.bluealsa",
            ])
            .env("LD_LIBRARY_PATH", "/usr/lib/aarch64-linux-gnu")
            .output();
        match answer {
            Ok(out) if out.status.success() => {
                if String::from_utf8_lossy(&out.stdout).contains("boolean true") {
                    note("the BlueALSA daemon owns org.bluealsa");
                    return Ok(());
                }
            }
            Ok(out) => last = String::from_utf8_lossy(&out.stderr).trim().to_string(),
            Err(e) => last = e.to_string(),
        }
        if Instant::now() >= until {
            bail!("the BlueALSA daemon did not take org.bluealsa on the system bus: {last}");
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Play A2DP sink PCM on the local ALSA device. Without a sound card the
/// sink endpoint is still registered, but the phone's audio has nowhere to
/// go; the note says so instead of starting a player that can only fail.
fn start_bluealsa_player() -> Result<()> {
    if !Path::new("/dev/snd").exists() {
        note("there is no /dev/snd; A2DP sink audio will not be played locally");
        return Ok(());
    }
    start_program(
        BLUEALSA_APLAY_PROGRAM,
        &["--loglevel=info", "--pcm=default"],
        "BlueALSA A2DP receiver",
        vec![BLUEALSA_LIBRARIES.to_string()],
    )
}

/// Give BlueZ's AVRCP target a local media player. The headset's control
/// buttons then reach the AERA browser through small command files.
fn start_avrcp_player() -> Result<()> {
    start_program(
        AVRCP_PLAYER_PROGRAM,
        &[],
        "AVRCP media player",
        vec!["/usr/lib/aarch64-linux-gnu".to_string()],
    )
}

/// Start the OBEX Object Push server for receiving files. It uses the
/// Alpine musl build, with its own loader and libraries, because that build
/// has no phonebook backend; the stub libicalvcal is enough for OPP. The
/// service itself is kept by the supervisor and survives Bluetooth toggles.
fn start_obexd() -> Result<()> {
    fs::create_dir_all(OBEXD_ROOT).with_context(|| format!("make {OBEXD_ROOT}"))?;
    let root = format!("--root={OBEXD_ROOT}");
    start_program(
        OBEXD_PROGRAM,
        &[
            "--system-bus",
            "--auto-accept",
            "--nodetach",
            &root,
            "--plugin=opp,bluetooth,filesystem",
        ],
        "OBEX daemon",
        vec![OBEXD_LIBRARIES.to_string()],
    )?;
    let until = Instant::now() + Duration::from_secs(5);
    let mut last = String::new();
    loop {
        let answer = ProcessCommand::new(DBUS_SEND)
            .args([
                "--system",
                "--print-reply",
                "--dest=org.freedesktop.DBus",
                "/",
                "org.freedesktop.DBus.NameHasOwner",
                "string:org.bluez.obex",
            ])
            .env("LD_LIBRARY_PATH", "/usr/lib/aarch64-linux-gnu")
            .output();
        match answer {
            Ok(out) if out.status.success() => {
                if String::from_utf8_lossy(&out.stdout).contains("boolean true") {
                    note("the OBEX daemon owns org.bluez.obex");
                    return Ok(());
                }
            }
            Ok(out) => last = String::from_utf8_lossy(&out.stderr).trim().to_string(),
            Err(e) => last = e.to_string(),
        }
        if Instant::now() >= until {
            bail!("the OBEX daemon did not take org.bluez.obex on the system bus: {last}");
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// Point BlueZ's storage at the persist partition when it is there, so a
/// paired headset can be found again after a recovery restart. If persist
/// is missing the old ramdisk folder still works for this boot.
fn prepare_bluez_storage() -> Result<()> {
    let link = Path::new("/var/lib/bluetooth");
    let store = Path::new(BLUEZ_STORAGE);
    if let Err(e) = fs::create_dir_all(store) {
        skyward_sys::kmsg(&format!("Bluetooth pairings cannot be kept on persist: {e:#}")).ok();
        fs::create_dir_all(link).with_context(|| format!("make {}", link.display()))?;
        return Ok(());
    }
    match fs::symlink_metadata(link) {
        Ok(meta) if meta.file_type().is_symlink() => {
            if fs::read_link(link).ok().as_deref() == Some(store) {
                note("Bluetooth pairings are kept on persist");
                return Ok(());
            }
            fs::remove_file(link).with_context(|| format!("replace {}", link.display()))?;
        }
        Ok(meta) if meta.is_dir() => {
            if fs::read_dir(link)?.next().is_some() {
                skyward_sys::kmsg("Bluetooth pairings in the ramdisk are left there for this start").ok();
                return Ok(());
            }
            fs::remove_dir(link).with_context(|| format!("remove {}", link.display()))?;
        }
        Ok(_) => {
            fs::remove_file(link).with_context(|| format!("remove {}", link.display()))?;
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("look at {}", link.display())),
    }
    if let Err(e) = symlink(store, link) {
        skyward_sys::kmsg(&format!("Bluetooth pairings stay in the ramdisk: {e:#}")).ok();
        fs::create_dir_all(link).with_context(|| format!("make {}", link.display()))?;
    } else {
        note("Bluetooth pairings are kept on persist");
    }
    Ok(())
}

/// Whether the remembered target has a pairing key in `adapter`'s store.
fn target_state(root: &Path, adapter: &str, target: &str) -> &'static str {
    let info = root.join(adapter).join(target).join("info");
    if info_has_link_key(&info) {
        "paired"
    } else if info.exists() {
        "remembered, without a link key"
    } else {
        "missing from the store"
    }
}

fn note_target(root: &Path, adapter: &str, target: Option<&str>) {
    if let Some(target) = target.and_then(normalize_mac) {
        note(&format!("Bluetooth remembered target {target} on adapter {adapter}: {}", target_state(root, adapter, &target)));
    }
}

/// The adapter directory BlueZ actually used on the last start.
fn saved_adapter_directory() -> Option<String> {
    let dir = fs::read_to_string(BLUEZ_ADAPTER_FILE).ok()?;
    let dir = dir.trim();
    let base = dir.strip_prefix("static-").unwrap_or(dir);
    normalize_mac(base)?;
    Some(dir.to_string())
}

fn save_adapter_directory(dir: &str) {
    if let Err(e) = fs::write(BLUEZ_ADAPTER_FILE, format!("{dir}\n")) {
        note(&format!("Bluetooth BlueZ adapter directory could not be kept: {e:#}"));
    }
}

/// One string property of BlueZ's hci0 adapter.
fn bluez_property(property: &str) -> Option<String> {
    let interface = "string:org.bluez.Adapter1";
    let property = format!("string:{property}");
    let out = ProcessCommand::new(DBUS_SEND)
        .args([
            "--system",
            "--print-reply",
            "--dest=org.bluez",
            "/org/bluez/hci0",
            "org.freedesktop.DBus.Properties.Get",
            interface,
            &property,
        ])
        .env("LD_LIBRARY_PATH", "/usr/lib/aarch64-linux-gnu")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let start = text.find("string \"")? + "string \"".len();
    let rest = &text[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// The address BlueZ registered for hci0 and its address type. This is
/// the address whose directory BlueZ loads its devices from.
fn bluez_adapter() -> Option<(String, Option<String>)> {
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        if let Some(address) = bluez_property("Address").and_then(|text| normalize_mac(&text)) {
            let kind = bluez_property("AddressType");
            return Some((address, kind));
        }
        if Instant::now() >= until {
            return None;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn adapter_store_dir(root: &Path, address: &str, kind: Option<&str>) -> String {
    let plain = address.to_string();
    let random = format!("static-{address}");
    // The type is authoritative: BlueZ chooses the storage directory name
    // from this type, not from whichever directory happens to exist first.
    match kind {
        Some("random") => random,
        Some("public") => plain,
        _ if root.join(&plain).is_dir() => plain,
        _ if root.join(&random).is_dir() => random,
        _ => plain,
    }
}

/// Whether BlueZ has a device object for `address` already.
fn bluez_has_device(address: &str) -> Option<bool> {
    let path = format!("/org/bluez/hci0/dev_{}", address.replace(':', "_"));
    let out = ProcessCommand::new(DBUS_SEND)
        .args([
            "--system",
            "--print-reply",
            "--dest=org.bluez",
            "/",
            "org.freedesktop.DBus.ObjectManager.GetManagedObjects",
        ])
        .env("LD_LIBRARY_PATH", "/usr/lib/aarch64-linux-gnu")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).contains(&path))
}

fn wait_bluez_target(address: &str, limit: Duration) -> bool {
    let until = Instant::now() + limit;
    loop {
        if bluez_has_device(address) == Some(true) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        thread::sleep(Duration::from_millis(80));
    }
}

fn wait_bluez_owner() -> Result<()> {
    let until = Instant::now() + Duration::from_secs(5);
    let mut last = String::new();
    loop {
        let answer = ProcessCommand::new(DBUS_SEND)
            .args([
                "--system",
                "--print-reply",
                "--dest=org.freedesktop.DBus",
                "/",
                "org.freedesktop.DBus.NameHasOwner",
                "string:org.bluez",
            ])
            .env("LD_LIBRARY_PATH", "/usr/lib/aarch64-linux-gnu")
            .output();
        match answer {
            Ok(out) if out.status.success() => {
                if String::from_utf8_lossy(&out.stdout).contains("boolean true") {
                    return Ok(());
                }
            }
            Ok(out) => {
                last = String::from_utf8_lossy(&out.stderr).trim().to_string();
            }
            Err(e) => last = e.to_string(),
        }
        if Instant::now() >= until {
            bail!("the BlueZ daemon did not take org.bluez on the system bus: {last}");
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// BlueZ reads its device store when the adapter is registered. If a target
/// entry had to be written after that, restart the daemon so it reads it.
fn restart_bluez() -> Result<()> {
    let old = crate::services::running(BLUEZ_PROGRAM);
    if let Some(pid) = old {
        if unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) } != 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() != Some(libc::ESRCH) {
                return Err(e).with_context(|| format!("end the BlueZ daemon, pid {pid}"));
            }
        }
        let until = Instant::now() + Duration::from_secs(3);
        while crate::services::running(BLUEZ_PROGRAM) == Some(pid) && Instant::now() < until {
            thread::sleep(Duration::from_millis(50));
        }
        if crate::services::running(BLUEZ_PROGRAM) == Some(pid) {
            let _ = unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
            let until = Instant::now() + Duration::from_secs(2);
            while crate::services::running(BLUEZ_PROGRAM) == Some(pid) && Instant::now() < until {
                thread::sleep(Duration::from_millis(50));
            }
        }
        note("Bluetooth BlueZ daemon ended to read the remembered target");
        // Do not mistake the old daemon's lingering bus name for the new
        // one: wait until the supervisor has started a different process.
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(pid) = crate::services::running(BLUEZ_PROGRAM)
                && Some(pid) != old
            {
                break;
            }
            if Instant::now() >= until {
                bail!("the BlueZ daemon did not start again after reading the target");
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
    wait_bluez_owner()
}

/// Start the system bus and the BlueZ daemon after hci0 exists. The
/// Debian BlueZ programs run on the bundle's own glibc and libraries, so
/// their services get no library path of the recovery's.
fn start_bluez(target: Option<&str>) -> Result<()> {
    for dir in ["/run/dbus", "/run/udev", "/var/run", "/var/lib"] {
        fs::create_dir_all(dir).with_context(|| format!("make {dir}"))?;
    }
    prepare_bluez_storage()?;
    let controller = local_adapter_address();
    match controller.as_deref() {
        Some(address) => note(&format!("Bluetooth hci0 address {address}")),
        None => note("Bluetooth hci0 address could not be read"),
    }
    let saved = saved_adapter_directory();
    let store_root = Path::new("/var/lib/bluetooth");
    let target_mac = target.and_then(normalize_mac);

    // The controller address read before BlueZ is the usual store; the
    // adapter directory used at the last start is another candidate when
    // the controller reports an address only later. Neither is assumed to
    // be the truth until BlueZ's own adapter says so below.
    let mut adapters: Vec<String> = Vec::new();
    for adapter in [controller.clone(), saved.clone()].into_iter().flatten() {
        if !adapters.contains(&adapter) {
            adapters.push(adapter);
        }
    }
    for adapter in &adapters {
        match restore_pairings(store_root, adapter, target) {
            Ok(restored) if restored > 0 => note(&format!(
                "Bluetooth restored {restored} pairing(s) into adapter {adapter} from the backup or a matching store"
            )),
            Ok(_) => {}
            Err(e) => note(&format!("Bluetooth pairings could not be restored into {adapter}: {e:#}")),
        }
    }
    if let Err(e) = import_android_pairings() {
        note(&format!("Android Bluetooth pairings were not imported: {e:#}"));
    }
    for adapter in &adapters {
        if let Err(e) = ensure_target_entry(store_root, adapter, target) {
            note(&format!("Bluetooth remembered target could not be kept on {adapter}: {e:#}"));
        }
        note_target(store_root, adapter, target);
    }
    match keep_current_pairings() {
        Ok(kept) => note(&format!("Bluetooth backup store has {kept} pairing(s)")),
        Err(e) => note(&format!("Bluetooth pairings could not be copied to the backup store: {e:#}")),
    }

    let bluez_libraries = vec!["/usr/lib/aarch64-linux-gnu".to_string()];
    start_program(
        DBUS_PROGRAM,
        &[&format!("--config-file={DBUS_CONFIG}"), "--nofork", "--nopidfile"],
        "D-Bus daemon",
        bluez_libraries.clone(),
    )?;
    let until = Instant::now() + Duration::from_secs(3);
    while !Path::new(DBUS_SOCKET).exists() {
        if Instant::now() >= until {
            bail!("the D-Bus daemon did not make {DBUS_SOCKET}");
        }
        thread::sleep(Duration::from_millis(50));
    }
    note("the system D-Bus is listening");

    if let Ok(state) = std::env::var("STATE_DIRECTORY") {
        note(&format!("Bluetooth daemon inherited STATE_DIRECTORY={state}; forcing /var/lib/bluetooth"));
    }
    // BlueZ uses STATE_DIRECTORY, when set, as its store root. Make it the
    // persistent store we prepare above rather than an inherited path.
    start_program_env(
        BLUEZ_PROGRAM,
        &["--nodetach"],
        "BlueZ daemon",
        bluez_libraries,
        vec![("STATE_DIRECTORY".into(), "/var/lib/bluetooth".into())],
    )?;
    wait_bluez_owner()?;
    note("the BlueZ daemon owns org.bluez");

    // The sysfs address can be missing while the controller is still
    // initializing. BlueZ's adapter address is what its storage directory
    // is named after, so use that for the target entry when it is known.
    match bluez_adapter() {
        Some((address, kind)) => {
            let dir = adapter_store_dir(store_root, &address, kind.as_deref());
            note(&format!(
                "Bluetooth BlueZ adapter {address} ({}); store {dir}",
                kind.as_deref().unwrap_or("unknown")
            ));
            if let Some(previous) = saved.as_deref()
                && previous != dir
            {
                note(&format!("Bluetooth BlueZ adapter store changed from {previous} to {dir}"));
            }
            if controller.as_deref() != Some(address.as_str()) {
                note(&format!(
                    "Bluetooth hci0 reported {} while BlueZ uses {address}",
                    controller.as_deref().unwrap_or("nothing")
                ));
            }
            save_adapter_directory(&dir);
            if let Some(target) = target_mac.as_deref() {
                let info = store_root.join(&dir).join(target).join("info");
                if !info.exists() {
                    if let Err(e) = restore_pairings(store_root, &dir, Some(target)) {
                        note(&format!("Bluetooth target pairing could not be restored into {dir}: {e:#}"));
                    }
                    if let Err(e) = ensure_target_entry(store_root, &dir, Some(target)) {
                        note(&format!("Bluetooth remembered target could not be kept on {dir}: {e:#}"));
                    }
                    if info.exists() {
                        // BlueZ already read its store before this entry was
                        // written; start it again so it reads this one.
                        restart_bluez()?;
                    } else {
                        note(&format!(
                            "Bluetooth remembered target {target} could not be put in {dir}: {}",
                            target_state(store_root, &dir, target)
                        ));
                    }
                }
                note_target(store_root, &dir, Some(target));
                if wait_bluez_target(target, Duration::from_secs(2)) {
                    note(&format!("Bluetooth BlueZ lists remembered target {target}"));
                } else {
                    note(&format!("Bluetooth BlueZ did not list remembered target {target} after its store was prepared"));
                }
            }
        }
        None => note("Bluetooth BlueZ adapter address could not be read"),
    }
    Ok(())
}
/// A kernel HCI device whose packets are carried by the vendor HAL, and
/// the two directions of that bridge.
struct Bridge {
    hci: u16,
    stop: Arc<AtomicBool>,
    file: Arc<File>,
    slave: File,
    reader: Option<thread::JoinHandle<()>>,
    writer: Option<thread::JoinHandle<()>>,
}

impl Bridge {
    /// Open the virtual HCI driver, create its HCI device, read the id the
    /// driver gives it, and start carrying packets in both directions.
    fn start(packets: Receiver<Vec<u8>>, active: Arc<AtomicBool>) -> Result<Self> {
        let (file, slave) = open_hci_uart()?;
        let file = Arc::new(file);
        let hci = wait_for_hci()?;
        let stop = Arc::new(AtomicBool::new(false));

        let read = {
            let file = file.clone();
            let stop = stop.clone();
            thread::Builder::new().name("bt-vhci-in".into()).spawn(move || read_vhci(&file, &stop))?
        };
        let write = {
            let file = file.clone();
            let stop = stop.clone();
            thread::Builder::new().name("bt-vhci-out".into()).spawn(move || write_vhci(&file, packets, &stop))?
        };
        active.store(true, Ordering::Release);
        note(&format!("the virtual HCI device is hci{hci}"));
        Ok(Self { hci, stop, file, slave, reader: Some(read), writer: Some(write) })
    }

    /// Bring the HCI device up the way a Bluetooth daemon does. This makes
    /// the kernel HCI core send its setup commands through the bridge.
    fn bring_up(&self) -> Result<()> {
        self.change(HCIDEVUP).with_context(|| format!("bring hci{} up", self.hci))
    }

    fn change(&self, request: libc::c_int) -> Result<()> {
        let fd = unsafe { libc::socket(AF_BLUETOOTH, libc::SOCK_RAW, BTPROTO_HCI) };
        if fd < 0 {
            return Err(io::Error::last_os_error()).context("make an HCI socket");
        }
        let outcome = unsafe { libc::ioctl(fd, request, self.hci as libc::c_int) };
        let error = io::Error::last_os_error();
        unsafe { libc::close(fd) };
        match outcome {
            0 => Ok(()),
            _ if error.raw_os_error() == Some(libc::EALREADY) => Ok(()),
            _ => Err(error).context("set the HCI device state"),
        }
    }

    fn stop(mut self) {
        // Let the kernel close the HCI device while the bridge still
        // carries its commands and events.
        let _ = self.change(HCIDEVDOWN);
        self.stop.store(true, Ordering::Release);
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        if let Some(writer) = self.writer.take() {
            let _ = writer.join();
        }
        drop(self.slave);
        drop(self.file);
    }
}

/// Make a pseudo-terminal, put the kernel's HCI UART line discipline on
/// its other end with the plain H4 protocol, and keep both ends open.
fn open_hci_uart() -> Result<(File, File)> {
    let master = unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY | libc::O_NONBLOCK | libc::O_CLOEXEC) };
    if master < 0 {
        return Err(io::Error::last_os_error()).context("open a pseudo-terminal");
    }
    let master = unsafe { File::from_raw_fd(master) };
    if unsafe { libc::grantpt(master.as_raw_fd()) } != 0 {
        return Err(io::Error::last_os_error()).context("grant the pseudo-terminal");
    }
    if unsafe { libc::unlockpt(master.as_raw_fd()) } != 0 {
        return Err(io::Error::last_os_error()).context("unlock the pseudo-terminal");
    }
    let mut name = [0u8; 128];
    if unsafe { libc::ptsname_r(master.as_raw_fd(), name.as_mut_ptr().cast(), name.len()) } != 0 {
        return Err(io::Error::last_os_error()).context("name the pseudo-terminal");
    }
    let name = unsafe { std::ffi::CStr::from_ptr(name.as_ptr().cast()) }
        .to_str()
        .context("the pseudo-terminal's name is not text")?
        .to_string();
    let slave = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY | libc::O_CLOEXEC)
        .open(&name)
        .with_context(|| format!("open {name}"))?;

    let mut termios: libc::termios = unsafe { std::mem::zeroed() };
    if unsafe { libc::tcgetattr(slave.as_raw_fd(), &mut termios) } != 0 {
        return Err(io::Error::last_os_error()).context("read the terminal settings");
    }
    unsafe { libc::cfmakeraw(&mut termios) };
    if unsafe { libc::tcsetattr(slave.as_raw_fd(), libc::TCSANOW, &termios) } != 0 {
        return Err(io::Error::last_os_error()).context("make the terminal raw");
    }
    let discipline = N_HCI;
    if unsafe { libc::ioctl(slave.as_raw_fd(), TIOCSETD, &discipline) } < 0 {
        return Err(io::Error::last_os_error()).context("set the N_HCI line discipline");
    }
    if unsafe { libc::ioctl(slave.as_raw_fd(), HCIUARTSETPROTO, HCI_UART_H4) } < 0 {
        return Err(io::Error::last_os_error()).context("set the H4 HCI protocol");
    }
    note(&format!("{name} carries H4 for the kernel HCI core"));
    Ok((master, slave))
}

fn wait_for_hci() -> Result<u16> {
    let until = Instant::now() + Duration::from_secs(3);
    loop {
        if let Ok(entries) = fs::read_dir("/sys/class/bluetooth") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(name) = name.to_str() else { continue };
                if let Some(number) = name.strip_prefix("hci").and_then(|n| n.parse::<u16>().ok()) {
                    return Ok(number);
                }
            }
        }
        if Instant::now() >= until {
            bail!("the H4 HCI protocol made no HCI device");
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn read_vhci(file: &File, stop: &AtomicBool) {
    let binder = match Binder::open().context("open the binder for the virtual HCI bridge") {
        Ok(binder) => binder,
        Err(e) => {
            note(&format!("the virtual HCI bridge could not open the binder: {e:#}"));
            return;
        }
    };
    let handle = match service::find(&binder, HAL_SERVICE).context("look up the Bluetooth HAL for the bridge") {
        Ok(Some(handle)) => handle,
        Ok(None) => {
            note("the virtual HCI bridge found no Bluetooth HAL");
            return;
        }
        Err(e) => {
            note(&format!("the virtual HCI bridge could not find the Bluetooth HAL: {e:#}"));
            return;
        }
    };
    while !stop.load(Ordering::Acquire) {
        let mut poll = libc::pollfd { fd: file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let ready = unsafe { libc::poll(&mut poll, 1, 100) };
        if ready == 0 {
            continue;
        }
        if ready < 0 {
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                note(&format!("the virtual HCI bridge stopped waiting: {error}"));
                break;
            }
            continue;
        }
        if poll.revents & libc::POLLIN == 0 {
            if poll.revents & (libc::POLLHUP | libc::POLLERR) != 0 {
                break;
            }
            continue;
        }
        let mut buf = [0u8; 8192];
        let mut input: &File = file;
        let count = match input.read(&mut buf) {
            Ok(0) => break,
            Ok(count) => count,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => continue,
            Err(e) => {
                note(&format!("the virtual HCI bridge could not read: {e}"));
                break;
            }
        };
        let code = match buf[0] {
            HCI_COMMAND => SEND_COMMAND,
            HCI_ACL => SEND_ACL,
            HCI_SCO => SEND_SCO,
            HCI_ISO => SEND_ISO,
            _ => continue,
        };
        let mut call = Parcel::call(HAL_INTERFACE);
        call.blob(&buf[1..count]);
        match handle.transact(code, &call) {
            Ok(reply) => {
                if let Err(e) = status::ok(&mut reply.read()) {
                    note(&format!("the Bluetooth HAL refused a host packet (code {code}): {e:#}"));
                }
            }
            Err(e) => note(&format!("the virtual HCI bridge could not send a host packet (code {code}): {e:#}")),
        }
    }
}

fn write_vhci(file: &File, packets: Receiver<Vec<u8>>, stop: &AtomicBool) {
    let mut out: &File = file;
    while !stop.load(Ordering::Acquire) {
        match packets.recv_timeout(Duration::from_millis(100)) {
            Ok(packet) => {
                if let Err(e) = out.write_all(&packet) {
                    note(&format!("the virtual HCI bridge could not write a controller packet: {e}"));
                    break;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
}

/// Initialize the controller through the vendor HAL and wait for the
/// callback that says its firmware and transport are ready.
fn initialize_hal(packets: Sender<Vec<u8>>, active: Arc<AtomicBool>) -> Result<String> {
    let init = Arc::new((Mutex::new(None), Condvar::new()));
    let objects = Arc::new(Objects::<Binder>::default());
    let binder = Arc::new(Binder::serving(objects.clone()).context("open the binder for the Bluetooth HAL")?);
    let number = objects.keep(Arc::new(Callbacks { init: init.clone(), packets, active }));
    let serving = binder.clone();
    thread::Builder::new().name("bt-hal".into()).spawn(move || {
        let error = match serving.serve() {
            Err(e) => e,
            Ok(never) => match never {},
        };
        note(&format!("the Bluetooth HAL callback listener stopped: {error:#}"));
    })?;

    let until = Instant::now() + Duration::from_secs(15);
    let handle = loop {
        if let Some(handle) = service::find(&binder, HAL_SERVICE).context("look up the Bluetooth HAL")? {
            break handle;
        }
        if Instant::now() >= until {
            bail!("the vendor Bluetooth HAL is not registered; check the service's log");
        }
        thread::sleep(Duration::from_millis(200));
    };

    let mut call = Parcel::call(HAL_INTERFACE);
    call.object(number);
    note("calling the vendor Bluetooth HAL initialize");
    let reply = handle.transact(INITIALIZE, &call).context("call the Bluetooth HAL's initialize")?;
    let mut read = reply.read();
    status::ok(&mut read).context("the Bluetooth HAL refused initialize")?;
    note("the vendor Bluetooth HAL initialize returned; waiting for initializationComplete");

    let (lock, wake) = &*init;
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut answer = lock.lock().map_err(|_| anyhow::anyhow!("the Bluetooth callback state is locked"))?;
    while answer.is_none() {
        let now = Instant::now();
        if now >= deadline {
            bail!("the Bluetooth HAL did not report initialization complete");
        }
        let (next, _) = wake
            .wait_timeout(answer, deadline - now)
            .map_err(|_| anyhow::anyhow!("the Bluetooth callback state is locked"))?;
        answer = next;
    }
    let status = answer.expect("the wait only ends with an answer");
    if status != 0 && status != 1 {
        bail!("the Bluetooth HAL failed to initialize the controller (status {status})");
    }
    note("the vendor Bluetooth HAL initialized the controller");
    Ok("vendor HAL".to_string())
}

/// Close the vendor HAL's controller, which is how the switch turns its
/// radio off. Its service stays registered for the next initialization.
fn close_hal() -> Result<()> {
    let binder = Binder::open().context("open the binder to close the Bluetooth HAL")?;
    let handle = service::find(&binder, HAL_SERVICE)
        .context("look up the Bluetooth HAL")?
        .context("the vendor Bluetooth HAL is not registered")?;
    let call = Parcel::call(HAL_INTERFACE);
    let reply = handle.transact(CLOSE, &call).context("call the Bluetooth HAL's close")?;
    status::ok(&mut reply.read()).context("the Bluetooth HAL refused close")?;
    note("the vendor Bluetooth HAL closed the controller");
    Ok(())
}

/// One classic pairing read from Android's Bluetooth configuration.
#[derive(Debug, PartialEq, Eq)]
struct AndroidPairing {
    address: String,
    name: Option<String>,
    class: Option<u32>,
    link_key: String,
    link_key_type: i32,
    pin_length: i32,
    /// When the Android config file was last written.
    modified: u64,
}

/// Hand Android's classic pairings to BlueZ. The phone's Android Bluetooth
/// store keeps the link key under the device address; a headset paired
/// there can then be listed and reconnected from recovery without another
/// pairing. A recovery pairing that is newer than Android's record is kept;
/// Android's record wins when it has been written more recently.
fn import_android_pairings() -> Result<()> {
    let Some((android_adapter, pairings)) = read_android_pairings() else {
        note("Android's Bluetooth pairing config held no readable classic pairing; only recovery pairings are available");
        return Ok(());
    };
    let controller = local_adapter_address();
    if let (Some(android), Some(controller)) = (&android_adapter, &controller)
        && android != controller
    {
        note(&format!(
            "Android Bluetooth pairings not imported: Android adapter {android} differs from hci0 {controller}"
        ));
        return Ok(());
    }
    // A link key belongs to the local address it was paired under; do not
    // copy Android's keys into a controller that currently uses another
    // address.
    let Some(adapter) = android_adapter.clone().or_else(|| controller.clone()) else {
        note("Android Bluetooth pairings not imported: no local adapter address was found");
        return Ok(());
    };
    let root = Path::new("/var/lib/bluetooth").join(&adapter);
    fs::create_dir_all(&root).with_context(|| format!("make {}", root.display()))?;
    let stored = stored_addresses(&root);
    note(&format!(
        "Bluetooth adapter {adapter} (hci0 {}, Android {}); recovery store: {} device(s) [{}]",
        controller.as_deref().unwrap_or("?"),
        android_adapter.as_deref().unwrap_or("?"),
        stored.len(),
        stored.join(",")
    ));
    let (mut created, mut updated, mut kept) = (0usize, 0usize, 0usize);
    let pairings_len = pairings.len();
    for pairing in pairings {
        let directory = root.join(&pairing.address);
        let info = directory.join("info");
        let existing = fs::read_to_string(&info).ok();
        if let Some(existing) = &existing
            && let Some(existing_key) = info_link_key(existing)
        {
            if existing_key.eq_ignore_ascii_case(&pairing.link_key) {
                kept += 1;
                continue;
            }
            if pairing.modified <= modified_seconds(&info) {
                kept += 1;
                continue;
            }
        }
        fs::create_dir_all(&directory).with_context(|| format!("make {}", directory.display()))?;
        let _ = fs::set_permissions(&directory, fs::Permissions::from_mode(0o700));
        let name = pairing.name.as_deref().unwrap_or(&pairing.address);
        let mut text = String::new();
        text.push_str("[General]\n");
        text.push_str(&format!("Name={name}\n"));
        text.push_str(&format!("Alias={name}\n"));
        if let Some(class) = pairing.class {
            text.push_str(&format!("Class=0x{class:06X}\n"));
        }
        text.push_str("SupportedTechnologies=BR/EDR\n");
        text.push_str("Trusted=true\n");
        text.push_str("Blocked=false\n");
        text.push_str("[LinkKey]\n");
        text.push_str(&format!("Key=0x{}\n", pairing.link_key));
        text.push_str(&format!("Type={}\n", pairing.link_key_type));
        text.push_str(&format!("PINLength={}\n", pairing.pin_length));
        let temporary = directory.join("info.import");
        fs::write(&temporary, text).with_context(|| format!("write {}", temporary.display()))?;
        let _ = fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600));
        fs::rename(&temporary, &info).with_context(|| format!("install {}", info.display()))?;
        if existing.is_some() {
            updated += 1;
        } else {
            created += 1;
        }
    }
    if created + updated > 0 {
        note(&format!("Bluetooth imported {created} new and updated {updated} classic pairing(s) from Android"));
    } else if kept > 0 {
        note(&format!("Bluetooth Android pairings: {kept}/{pairings_len} already current in the recovery store"));
    }
    Ok(())
}

/// Read every readable Android Bluetooth config, using the newest record of
/// each address across the current and backup copies. The Android 15/16
/// location is `/data/misc/bluetooth`; older Android versions keep the same
/// file under `/data/misc/bluedroid`.
fn android_config_paths() -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = ANDROID_BT_CONFIGS.iter().map(PathBuf::from).collect();
    for directory in ["/data/misc/bluetooth", "/data/misc/bluedroid"] {
        let Ok(entries) = fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !name.starts_with("bt_config") || name.ends_with(".encrypted") || name.ends_with(".encrypted-checksum") {
                continue;
            }
            let path = entry.path();
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    paths.sort_by_key(|path| std::cmp::Reverse(modified_seconds(path)));
    paths
}

/// The name Android knows the remembered target by, even where its link
/// key is absent or encrypted and cannot be imported.
fn android_target_name(target: &str) -> Option<String> {
    for path in android_config_paths() {
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let mut in_target = false;
        for line in text.lines() {
            let line = line.trim();
            if let Some(section) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
                in_target = normalize_mac(section).as_deref() == Some(target);
                continue;
            }
            if in_target
                && let Some((key, value)) = line.split_once('=')
                && key.trim().eq_ignore_ascii_case("Name")
            {
                let name = clean_config_text(value);
                if !name.is_empty() {
                    return Some(name);
                }
            }
        }
    }
    None
}

fn read_android_pairings() -> Option<(Option<String>, Vec<AndroidPairing>)> {
    let mut adapter: Option<(u64, String)> = None;
    let mut chosen: HashMap<String, AndroidPairing> = HashMap::new();
    for path in android_config_paths() {
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => {
                note(&format!("Android Bluetooth config {} could not be read: {e:#}", path.display()));
                continue;
            }
        };
        let modified = modified_seconds(&path);
        let text = String::from_utf8_lossy(&bytes);
        let (file_adapter, pairings) = parse_android_pairings(&text, modified);
        if let Some(address) = file_adapter
            && adapter.as_ref().is_none_or(|(at, _)| modified > *at)
        {
            adapter = Some((modified, address));
        }
        if !pairings.is_empty() {
            let listed = pairings
                .iter()
                .map(|pairing| format!("{} ({})", pairing.address, pairing.name.as_deref().unwrap_or("")))
                .collect::<Vec<_>>()
                .join(", ");
            note(&format!("Android Bluetooth config {}: {} classic pairing(s): {listed}", path.display(), pairings.len()));
        }
        for pairing in pairings {
            let replace = chosen.get(&pairing.address).is_none_or(|current| pairing.modified > current.modified);
            if replace {
                chosen.insert(pairing.address.clone(), pairing);
            }
        }
    }
    if chosen.is_empty() {
        return None;
    }
    let mut pairings: Vec<_> = chosen.into_values().collect();
    pairings.sort_by(|a, b| a.address.cmp(&b.address));
    Some((adapter.map(|(_, address)| address), pairings))
}

/// Android's adapter address, not tied to there being any pairing records.
fn read_android_adapter() -> Option<String> {
    let mut best: Option<(u64, String)> = None;
    for path in android_config_paths() {
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => continue,
        };
        let modified = modified_seconds(&path);
        let text = String::from_utf8_lossy(&bytes);
        if let Some(address) = parse_android_pairings(&text, modified).0
            && address != "00:00:00:00:00:00"
            && best.as_ref().is_none_or(|(at, _)| modified > *at)
        {
            best = Some((modified, address));
        }
    }
    best.map(|(_, address)| address)
}

fn read_saved_controller_address() -> Option<String> {
    fs::read_to_string(BT_CONTROLLER_ADDRESS_FILE).ok().and_then(|text| normalize_mac(&text))
}

fn save_controller_address(address: &str) {
    let path = Path::new(BT_CONTROLLER_ADDRESS_FILE);
    if let Some(parent) = path.parent()
        && let Err(e) = fs::create_dir_all(parent)
    {
        note(&format!("Bluetooth controller address folder could not be made: {e:#}"));
        return;
    }
    if let Err(e) = fs::write(path, address) {
        note(&format!("Bluetooth controller address could not be kept: {e:#}"));
        return;
    }
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o644));
}

/// Hold the Bluetooth worker while the data partition is still locked. The
/// vendor HAL reads Android's own Bluetooth address when its service starts;
/// if data is not open, it generates a fresh 22:22 address every boot and no
/// link key can match it.
fn wait_for_data_open() {
    let marker = Path::new(crate::cellular::DATA_OPEN_MARKER);
    if marker.exists() {
        return;
    }
    note("Bluetooth waits for the data partition before addressing its controller");
    while !marker.exists() {
        thread::sleep(Duration::from_millis(50));
    }
    note("the data partition is open; Bluetooth continues");
}

/// Give the vendor HAL the phone's real address before it initializes.
/// A generated 22:22 address changes every boot and cannot match any link key.
fn set_controller_address_properties(address: &str) {
    save_controller_address(address);
    set_bt_address_property("ro.bt.bdaddr_path", BT_CONTROLLER_ADDRESS_FILE);
    for name in BT_CONTROLLER_ADDRESS_PROPERTIES {
        set_bt_address_property(name, address);
    }
}

fn set_bt_address_property(name: &str, value: &str) {
    let before = skyward_sys::prop(name);
    match skyward_sys::set_prop(name, value) {
        Ok(()) => note(&format!("Bluetooth controller address property {name}: {before:?} -> {:?}", skyward_sys::prop(name))),
        Err(e) => note(&format!("Bluetooth controller address property {name} could not be set: {e:#}")),
    }
}

/// Parse the ini-like `bt_config.conf` AOSP/ColorOS keep under
/// `/data/misc/{bluedroid,bluetooth}`. Device sections are named by the
/// remote address; classic pairings carry a `LinkKey`. LE-only records are
/// left alone.
fn parse_android_pairings(text: &str, modified: u64) -> (Option<String>, Vec<AndroidPairing>) {
    let mut adapter = None;
    let mut pairings = Vec::new();
    let mut section: Option<String> = None;
    let mut fields: HashMap<String, String> = HashMap::new();
    let finish = |section: &Option<String>, fields: &mut HashMap<String, String>, adapter: &mut Option<String>, pairings: &mut Vec<AndroidPairing>| {
        let Some(name) = section.as_deref() else {
            fields.clear();
            return;
        };
        if name.eq_ignore_ascii_case("Adapter") {
            if let Some(address) = fields.get("Address").and_then(|value| normalize_mac(value)) {
                *adapter = Some(address);
            }
        } else if let Some(address) = normalize_mac(name)
            && let Some(link_key) = fields.get("LinkKey").and_then(|value| normalize_link_key(value))
        {
            pairings.push(AndroidPairing {
                address,
                name: fields.get("Name").map(|value| clean_config_text(value)).filter(|value| !value.is_empty()),
                class: fields.get("DevClass").and_then(|value| parse_config_int(value)),
                link_key,
                link_key_type: fields.get("LinkKeyType").and_then(|value| parse_config_int(value)).unwrap_or(4) as i32,
                pin_length: fields
                    .get("LinkKeyPinLength")
                    .or_else(|| fields.get("PinLength"))
                    .and_then(|value| parse_config_int(value))
                    .unwrap_or(0) as i32,
                modified,
            });
        }
        fields.clear();
    };
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(name) = line.strip_prefix('[').and_then(|line| line.strip_suffix(']')) {
            finish(&section, &mut fields, &mut adapter, &mut pairings);
            section = Some(name.trim().to_string());
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            fields.insert(key.trim().to_string(), value.trim().trim_matches('"').to_string());
        }
    }
    finish(&section, &mut fields, &mut adapter, &mut pairings);
    (adapter, pairings)
}

/// The addresses of the adapter directories under BlueZ's storage root.
fn adapter_directories(root: &Path) -> Vec<String> {
    let mut addresses = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return addresses;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir())
            && let Some(name) = entry.file_name().to_str()
            && normalize_mac(name.strip_prefix("static-").unwrap_or(name)).is_some()
        {
            addresses.push(name.to_string());
        }
    }
    addresses.sort();
    addresses
}

fn base_address(adapter: &str) -> Option<String> {
    normalize_mac(adapter.strip_prefix("static-").unwrap_or(adapter))
}

/// The controller's address while it is up. The HCI core can take a moment
/// after HCIDEVUP to publish it, and the sysfs attribute ends in a newline.
fn local_adapter_address() -> Option<String> {
    let until = Instant::now() + Duration::from_secs(1);
    loop {
        if let Some(address) = fs::read_to_string(HCI0_ADDRESS).ok().and_then(|text| normalize_mac(&text)) {
            return Some(address);
        }
        if Instant::now() >= until {
            return None;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn info_has_link_key(path: &Path) -> bool {
    fs::read_to_string(path).is_ok_and(|text| info_link_key(&text).is_some())
}

/// Copy one device's `info` under a new directory with BlueZ's own modes.
fn copy_device_info(from: &Path, to: &Path) -> Result<()> {
    let directory = to.parent().context("a device info file has no directory")?;
    fs::create_dir_all(directory).with_context(|| format!("make {}", directory.display()))?;
    let _ = fs::set_permissions(directory, fs::Permissions::from_mode(0o700));
    let text = fs::read(from).with_context(|| format!("read {}", from.display()))?;
    fs::write(to, text).with_context(|| format!("write {}", to.display()))?;
    let _ = fs::set_permissions(to, fs::Permissions::from_mode(0o600));
    // Keep the age of the record, so a newer Android record can still
    // replace an old restored key on the next import.
    if let Ok(modified) = fs::metadata(from).and_then(|meta| meta.modified())
        && let Ok(file) = OpenOptions::new().write(true).open(to)
    {
        let _ = file.set_times(FileTimes::new().set_modified(modified));
    }
    Ok(())
}

/// Keep a fixed-address copy of every link key that is in the BlueZ store.
/// The BlueZ store itself normally lives on persist; this second copy can
/// restore the remembered target when the first store did not survive.
pub(crate) fn keep_current_pairings() -> Result<usize> {
    let root = Path::new("/var/lib/bluetooth");
    let backup = Path::new(BLUEZ_BACKUP);
    let mut best: HashMap<String, (u64, PathBuf, String)> = HashMap::new();
    for adapter in adapter_directories(root) {
        let store = root.join(&adapter);
        let Ok(entries) = fs::read_dir(&store) else {
            continue;
        };
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let Some(device) = entry.file_name().to_str().and_then(normalize_mac) else {
                continue;
            };
            let info = entry.path().join("info");
            if !info_has_link_key(&info) {
                continue;
            }
            let modified = modified_seconds(&info);
            if best.get(&device).is_none_or(|(last, _, _)| modified > *last) {
                best.insert(device, (modified, info, adapter.clone()));
            }
        }
    }
    if best.is_empty() {
        return Ok(0);
    }
    fs::create_dir_all(backup).with_context(|| format!("make {}", backup.display()))?;
    let mut kept = 0;
    for (device, (_, from, adapter)) in best {
        let to = backup.join(&device).join("info");
        copy_device_info(&from, &to)?;
        // Remember which local adapter this key belongs to. A link key is
        // useless under another controller address.
        let source = backup.join(&device).join("adapter");
        if let Err(e) = fs::write(&source, format!("{adapter}\n")) {
            note(&format!("Bluetooth backup source could not be written: {e:#}"));
        } else {
            let _ = fs::set_permissions(&source, fs::Permissions::from_mode(0o600));
        }
        kept += 1;
    }
    Ok(kept)
}

/// Restore the remembered target's pairing for `adapter` from the
/// fixed-address backup and from adapter directories left by a different
/// local address. A target that already has a key in the current directory
/// is left alone.
fn restore_pairings(root: &Path, adapter: &str, target: Option<&str>) -> Result<usize> {
    let Some(target) = target.and_then(normalize_mac) else {
        return Ok(0);
    };
    let base = base_address(adapter);
    let backup = Path::new(BLUEZ_BACKUP);
    let mut best: Option<(u64, PathBuf)> = None;
    let mut add = |info: PathBuf| {
        if !info_has_link_key(&info) {
            return;
        }
        let modified = modified_seconds(&info);
        if best.as_ref().is_none_or(|(last, _)| modified > *last) {
            best = Some((modified, info));
        }
    };
    // The fixed backup is only useful under the adapter that made the key.
    // Earlier versions did not record that source, so their backup is not
    // trusted; the Android import and BlueZ's own store provide those keys.
    let backup_device = backup.join(&target);
    let backup_source = fs::read_to_string(backup_device.join("adapter")).ok();
    if let Some(source) = backup_source.as_deref().map(str::trim)
        && base_address(source) == base
    {
        add(backup_device.join("info"));
    }
    for other in adapter_directories(root) {
        // A link key is tied to the local controller address. Only merge
        // stores for the same address (the plain and static- spellings of
        // one adapter), never another adapter's keys.
        if other != adapter && base_address(&other) == base {
            add(root.join(&other).join(&target).join("info"));
        }
    }
    let Some((_, from)) = best else {
        return Ok(0);
    };
    let to = root.join(&adapter).join(&target).join("info");
    if info_has_link_key(&to) {
        return Ok(0);
    }
    copy_device_info(&from, &to)?;
    Ok(1)
}

/// BlueZ only lists devices that exist in its store. If recovery remembers
/// an audio device whose pairing is gone, keep an entry for its address so
/// it is still visible and BlueZ can page it directly; some headsets answer
/// a page while they are no longer discoverable. It stays untrusted so a
/// tap on the row opens the pairing flow if the direct page does not work.
fn ensure_target_entry(root: &Path, adapter: &str, target: Option<&str>) -> Result<bool> {
    let Some(target) = target.and_then(normalize_mac) else {
        return Ok(false);
    };
    if target == "00:00:00:00:00:00" {
        return Ok(false);
    }
    let directory = root.join(adapter).join(&target);
    let info = directory.join("info");
    if info.exists() {
        return Ok(false);
    }
    fs::create_dir_all(&directory).with_context(|| format!("make {}", directory.display()))?;
    let _ = fs::set_permissions(&directory, fs::Permissions::from_mode(0o700));
    let name = android_target_name(&target).unwrap_or_else(|| target.clone());
    let text = format!(
        "[General]\nName={name}\nAlias={name}\nSupportedTechnologies=BR/EDR\nTrusted=false\nBlocked=false\n"
    );
    fs::write(&info, text).with_context(|| format!("write {}", info.display()))?;
    let _ = fs::set_permissions(&info, fs::Permissions::from_mode(0o600));
    note(&format!("Bluetooth remembered target {target} has no stored pairing; keeping it for a direct page reconnect"));
    Ok(true)
}

/// The remote addresses whose storage directories already exist.
fn stored_addresses(root: &Path) -> Vec<String> {
    let mut addresses = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return addresses;
    };
    for entry in entries.flatten() {
        if entry.file_type().is_ok_and(|kind| kind.is_dir())
            && let Some(name) = entry.file_name().to_str()
            && let Some(address) = normalize_mac(name)
        {
            addresses.push(address);
        }
    }
    addresses.sort();
    addresses
}

/// When a file was last written, in whole seconds since the Unix epoch.
fn modified_seconds(path: &Path) -> u64 {
    fs::metadata(path)
        .ok()
        .and_then(|meta| meta.modified().ok())
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|age| age.as_secs())
        .unwrap_or(0)
}

/// The link key in a BlueZ `info` file, if it has one.
fn info_link_key(text: &str) -> Option<String> {
    let mut in_link_key = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_link_key = line.eq_ignore_ascii_case("[LinkKey]");
            continue;
        }
        if in_link_key
            && let Some((key, value)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("Key")
        {
            return normalize_link_key(value);
        }
    }
    None
}

fn clean_config_text(text: &str) -> String {
    text.trim().trim_matches('"').chars().filter(|c| !c.is_control()).collect()
}

fn parse_config_int(text: &str) -> Option<u32> {
    let text = text.trim();
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        text.parse().ok()
    }
}

fn normalize_mac(text: &str) -> Option<String> {
    let hex: String = text.trim().chars().filter(|c| !matches!(c, ':' | '-' | ' ' | '\t')).collect();
    if hex.len() != 12 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let hex = hex.to_ascii_uppercase();
    Some((0..6).map(|i| &hex[i * 2..i * 2 + 2]).collect::<Vec<_>>().join(":"))
}

fn normalize_link_key(text: &str) -> Option<String> {
    let text = text.trim().trim_matches('"');
    let text = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")).unwrap_or(text);
    let hex: String = text.chars().filter(|c| !matches!(c, ':' | '-' | ' ' | '\t')).collect();
    if hex.len() != 32 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(hex.to_ascii_uppercase())
}

fn note(text: &str) {
    let _ = skyward_sys::kmsg(text);
}
