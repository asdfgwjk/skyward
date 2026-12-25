//! The experimental Bluetooth controller, through the vendor Bluetooth HAL.
//! This is the first step only; no Bluetooth stack, pairing, audio or file
//! transfer is here yet.

use anyhow::{Context, Result, bail};
use skyward_binder::driver::Binder;
use skyward_binder::parcel::{Parcel, Reader};
use skyward_binder::serve::{Object, Objects};
use skyward_binder::service;
use skyward_binder::status::{self, Refusal};
use skyward_config::DeviceConfig;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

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

/// The methods of IBluetoothHci, in the order it declares them, and of
/// IBluetoothHciCallbacks.
const CLOSE: u32 = 1;
const INITIALIZE: u32 = 2;
const INITIALIZATION_COMPLETE: u32 = 3;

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
                let result = if on { controller.enable() } else { controller.disable() }.map_err(|e| format!("{e:#}"));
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
}

impl Controller {
    fn enable(&self) -> Result<String> {
        install_firmware()?;
        self.load_modules()?;
        start_hal()?;
        initialize_hal()
    }

    fn disable(&self) -> Result<String> {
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
        for name in ["btpower", "btfmcodec", "btfm_slim_codec", "radio-i2c-rtc6226-qca"] {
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

/// The callback object the vendor HAL holds while it initializes the
/// controller. Only the initialization answer is used here; HCI packets
/// will be carried by a later stage.
struct Callbacks {
    init: Arc<(Mutex<Option<i32>>, Condvar)>,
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
            1 | 2 | 4 | 5 => {
                let _ = read.blob();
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
    start_program(THERMAL_PROGRAM, "vendor thermal HAL")?;
    start_program(HAL_PROGRAM, "vendor Bluetooth HAL")
}

/// Start one of the phone's own services for this experiment. The service
/// runs as root with no supplementary groups, so it needs no group the
/// recovery's vendor/odm account files may not carry.
fn start_program(path: &str, what: &str) -> Result<()> {
    if crate::services::running(path).is_some() {
        note(&format!("the {what} service is already running"));
        return Ok(());
    }
    let mut libraries: Vec<String> = vec!["/system/lib64".into(), "/vendor/lib64".into(), "/vendor/lib64/hw".into()];
    if let Some(bundle) = crate::secure::libraries_or_none() {
        libraries.push(bundle.to_string_lossy().into_owned());
    }
    libraries.push("/mnt/system/system/lib64".into());
    libraries.push("/mnt/system/system/lib64/bootstrap".into());
    let service = skyward_config::Service {
        path: path.to_string(),
        args: Vec::new(),
        libraries,
        oneshot: false,
        ready_property: None,
        ready_service: None,
        registers: Vec::new(),
        ready_hardware_service: None,
        when: None,
        user: Some("root".into()),
        groups: Vec::new(),
        capabilities: Vec::new(),
    };
    note(&format!("starting the {what} service"));
    crate::services::start(&[skyward_programs::secure::Started::from(service)], None).with_context(|| format!("start the {what}"))?;
    note(&format!("the {what} service was started"));
    Ok(())
}

/// Initialize the controller through the vendor HAL and wait for the
/// callback that says its firmware and transport are ready.
fn initialize_hal() -> Result<String> {
    let init = Arc::new((Mutex::new(None), Condvar::new()));
    let objects = Arc::new(Objects::<Binder>::default());
    let binder = Arc::new(Binder::serving(objects.clone()).context("open the binder for the Bluetooth HAL")?);
    let number = objects.keep(Arc::new(Callbacks { init: init.clone() }));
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

fn note(text: &str) {
    let _ = skyward_sys::kmsg(text);
}
