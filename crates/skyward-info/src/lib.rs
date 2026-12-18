use anyhow::{anyhow, bail, Context, Result};
use skyward_config::DeviceConfig;
use skyward_sys::{prop, ToldOnce};
use skyward_vab::{Slot, SnapshotState};
use std::collections::HashMap;
use std::ffi::CStr;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::Mutex;

/// Version of this build, shown on the About page.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// The release tag this build was made from, when it was built from a tag:
/// a port's same-version releases are ordered by the `rNN` in it.
pub const BUILD_TAG: Option<&str> = option_env!("SKYWARD_BUILD_TAG");

/// The build number of this image, from `SKYWARD_BUILD_NUMBER` or the `rNN`
/// in [`BUILD_TAG`]. A port's same-version releases are ordered by it.
pub fn build_number() -> Option<u64> {
    if let Some(number) = option_env!("SKYWARD_BUILD_NUMBER").and_then(|text| text.parse().ok()) {
        return Some(number);
    }
    BUILD_TAG.and_then(revision_in_tag)
}

/// The `rNN` part of a release tag, such as 29 in
/// `theme-home-0.6.2-r29-online-update`.
fn revision_in_tag(tag: &str) -> Option<u64> {
    tag.split(|c: char| !c.is_ascii_alphanumeric()).find_map(|part| {
        let digits = part.strip_prefix('r')?;
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        digits.parse().ok()
    })
}

/// The version as the pages write it: upstream's number, and after it the
/// phone this build was made for, so that a port is told apart from the
/// build it came from. Cargo's own version stays a plain number, which the
/// package format and the update check both read.
pub const DISPLAY_VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), "-OnePlus-Ace6");

const CPU: &str = "/sys/devices/system/cpu";
const POWER_SUPPLY: &str = "/sys/class/power_supply";
const SYS_BLOCK: &str = "/sys/class/block";

/// What the recovery shows about the device. A source that may legitimately
/// be absent (no battery driver loaded, build properties missing from the
/// recovery ramdisk) is an `Option`; a source that exists but cannot be read
/// or parsed is an error. The installed system's partitions are the one
/// source the recovery has to do without: where their build properties
/// cannot be read, the details are as where nothing is mounted, and the
/// log says why. The processor, the memory, the kernel and the storage are
/// read from the running phone, and are absent only in the details the
/// pages come up with where the phone's could not be read.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceInfo {
    pub model: String,
    pub codename: String,
    pub soc: Option<skyward_config::Names>,
    pub cpu: Option<Cpu>,
    /// `MemTotal` in KiB.
    pub ram_kib: Option<u64>,
    /// Panel resolution as width × height in pixels.
    pub panel: Option<(u32, u32)>,
    /// Marketed screen diagonal in inches.
    pub screen: Option<f32>,
    pub os_version: Option<String>,
    /// The version the phone's system names itself in full, such as
    /// `PLQ110_17.0.1.200(CN01)`: OPPO keeps it in the my_manifest
    /// partition's own file, which is the last one read and so the one whose
    /// `ro.build.display.id` stands. The system partition's file carries
    /// AOSP's build id instead, and odm's an older OPPO one.
    pub build: Option<String>,
    pub android: Option<String>,
    /// The locale the installed system is built to start in, such as
    /// `zh-CN`.
    pub locale: Option<String>,
    /// The time zone the installed system is built to start in, by its
    /// name in the tz database, such as `Asia/Shanghai`.
    pub time_zone: Option<String>,
    pub security_patch: Option<PatchLevel>,
    pub kernel: Option<String>,
    pub storage: Option<Storage>,
    pub battery: Option<Battery>,
    pub slot: Option<Slot>,
    pub snapshot: SnapshotState,
    pub boot: Boot,
}

impl DeviceInfo {
    /// What the phone's configuration alone tells of it, with `battery`
    /// for the battery: the details the pages come up with where the
    /// phone's could not be read, until a later reading brings them.
    pub fn of_config(cfg: &DeviceConfig, battery: Option<Battery>) -> DeviceInfo {
        let d = &cfg.display;
        DeviceInfo {
            model: cfg.device.model.clone(),
            codename: cfg.device.codename.clone(),
            soc: cfg.device.soc.clone(),
            cpu: None,
            ram_kib: None,
            panel: (d.width > 0 && d.height > 0).then_some((d.width, d.height)),
            screen: d.diagonal,
            os_version: None,
            build: None,
            android: None,
            locale: None,
            time_zone: None,
            security_patch: None,
            kernel: None,
            storage: None,
            battery,
            slot: None,
            snapshot: SnapshotState::None,
            boot: Boot { unlocked: None, verified: None },
        }
    }
}

/// `ro.build.version.security_patch`, a calendar date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatchLevel {
    pub year: u16,
    pub month: u8,
    pub day: u8,
}

impl FromStr for PatchLevel {
    type Err = anyhow::Error;

    fn from_str(s: &str) -> Result<Self> {
        let parts: Vec<&str> = s.split('-').collect();
        let [y, m, d] = parts.as_slice() else { bail!("security patch {s:?} is not YYYY-MM-DD") };
        let level = PatchLevel { year: parse(y, "patch year")?, month: parse(m, "patch month")?, day: parse(d, "patch day")? };
        if !(1..=12).contains(&level.month) || !(1..=31).contains(&level.day) {
            bail!("security patch {s:?} is not a date");
        }
        Ok(level)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cpu {
    pub cores: u32,
    /// Highest `cpuinfo_max_freq` across cores in kHz; absent until the
    /// cpufreq driver is loaded.
    pub max_khz: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Storage {
    /// Size of the userdata partition in bytes.
    pub total: u64,
    /// Free bytes on /data, counted like `File.getFreeSpace()`, while /data
    /// is mounted.
    pub free: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Charge {
    Charging,
    Discharging,
    NotCharging,
    Full,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Battery {
    pub level: u8,
    pub charge: Charge,
    /// Tenths of a degree Celsius.
    pub temp: Option<i32>,
    /// Kernel `POWER_SUPPLY_HEALTH` text such as `Good`.
    pub health: Option<String>,
    pub cycles: Option<u32>,
    /// Design capacity in µAh.
    pub design: Option<u64>,
    /// Present full-charge capacity in µAh.
    pub full: Option<u64>,
    /// Voltage in µV.
    pub voltage: Option<u64>,
    /// A charger charging it quickly, as Xiaomi's Qualcomm phones tell
    /// beside their power supplies.
    pub quick: bool,
    /// A charger or a computer powers the phone, by cable or wirelessly: a
    /// power supply besides the battery is online.
    pub plugged: bool,
}

impl Battery {
    /// Whether it charges, or is full and topped up.
    pub fn charging(&self) -> bool {
        matches!(self.charge, Charge::Charging | Charge::Full)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Boot {
    /// From `androidboot.vbmeta.device_state`.
    pub unlocked: Option<bool>,
    /// `androidboot.verifiedbootstate`: green, yellow, orange or red.
    pub verified: Option<String>,
}

/// The properties exported with the logs, of all the phone sets: how it
/// started, what it is and what is installed on it. None tells one phone
/// from the others of its model, as a serial number does.
pub const REPORTED_PROPS: [&str; 31] = [
    "ro.board.platform",
    "ro.boot.bootdevice",
    "ro.boot.bootreason",
    "ro.boot.dynamic_partitions",
    "ro.boot.flash.locked",
    "ro.boot.hardware.sku",
    "ro.boot.hwc",
    "ro.boot.hwlevel",
    "ro.boot.hwversion",
    "ro.boot.product.hardware.sku",
    "ro.boot.secureboot",
    "ro.boot.slot_suffix",
    "ro.boot.vbmeta.device_state",
    "ro.boot.verifiedbootstate",
    "ro.boot.veritymode",
    "ro.bootloader",
    "ro.bootmode",
    "ro.build.ab_update",
    "ro.build.fingerprint",
    "ro.build.type",
    "ro.build.version.incremental",
    "ro.build.version.release",
    "ro.build.version.sdk",
    "ro.build.version.security_patch",
    "ro.hardware",
    "ro.product.device",
    "ro.product.mod_device",
    "ro.product.model",
    "ro.product.name",
    "sys.usb.config",
    "sys.usb.state",
];

/// The properties init keeps the state of each service it runs in, which
/// are exported besides.
const SERVICES: &str = "init.svc.";

/// The properties exported with the logs as the phone has them set, in the
/// order of their names.
pub fn reported_props() -> Vec<(String, String)> {
    let mut set: Vec<(String, String)> = REPORTED_PROPS.iter().filter_map(|name| Some((name.to_string(), prop(name)?))).collect();
    set.extend(skyward_sys::props(SERVICES));
    set.sort();
    set
}

impl DeviceInfo {
    /// What a report of a fault is read with, as the text exported with the
    /// logs: the recovery's version and what is known of the phone, one to
    /// a line, then `props` as `getprop` prints them.
    pub fn report(&self, props: &[(String, String)]) -> String {
        let cpu = |c: Cpu| match c.max_khz {
            Some(khz) => format!("{} cores, up to {khz} kHz", c.cores),
            None => format!("{} cores", c.cores),
        };
        let storage = |s: Storage| match s.free {
            Some(free) => format!("{} bytes, {free} free", s.total),
            None => format!("{} bytes", s.total),
        };
        let facts = [
            ("model", Some(self.model.clone())),
            ("codename", Some(self.codename.clone())),
            ("soc", self.soc.as_ref().map(|soc| soc.en.clone())),
            ("cpu", self.cpu.map(cpu)),
            ("ram", self.ram_kib.map(|kib| format!("{kib} KiB"))),
            ("panel", self.panel.map(|(w, h)| format!("{w}x{h}"))),
            ("system", self.os_version.clone()),
            ("android", self.android.clone()),
            ("security patch", self.security_patch.map(|p| format!("{:04}-{:02}-{:02}", p.year, p.month, p.day))),
            ("kernel", self.kernel.clone()),
            ("storage", self.storage.map(storage)),
            ("battery", self.battery.as_ref().map(|b| format!("{}%, {:?}", b.level, b.charge))),
            ("slot", self.slot.map(|slot| slot.letter().to_string())),
            ("update", Some(format!("{:?}", self.snapshot))),
            ("bootloader", self.boot.unlocked.map(|unlocked| if unlocked { "unlocked" } else { "locked" }.to_string())),
            ("verified boot", self.boot.verified.clone()),
        ];
        let mut text = format!("Skyward {VERSION}\n");
        for (name, value) in facts {
            if let Some(value) = value {
                text.push_str(&format!("{name}: {value}\n"));
            }
        }
        if !props.is_empty() {
            text.push('\n');
        }
        for (name, value) in props {
            text.push_str(&format!("[{name}]: [{value}]\n"));
        }
        text
    }
}

/// Where the kernel shows what it kept in memory across the last restart,
/// once pstore is mounted there: its messages up to the restart, and what
/// it wrote as it stopped.
pub const PSTORE: &str = "/sys/fs/pstore";

/// The records the kernel kept across the last restart, as `folder` shows
/// them, in the order of their names; none where the kernel keeps none.
pub fn kept_records(folder: &Path) -> Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("list {}", folder.display())),
    };
    let mut records = Vec::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("list {}", folder.display()))?;
        let kind = entry.file_type().with_context(|| format!("look at {}", entry.path().display()))?;
        if kind.is_file() {
            records.push(entry.path());
        }
    }
    records.sort();
    Ok(records)
}

pub fn collect(cfg: &DeviceConfig) -> Result<DeviceInfo> {
    collect_with(cfg, battery_now()?)
}

/// The phone's details with `battery` for the battery, read apart: by one
/// who reads it oftener than the rest, or who goes on without it where it
/// cannot be read, as the pages do when they come up.
pub fn collect_with(cfg: &DeviceConfig, battery: Option<Battery>) -> Result<DeviceInfo> {
    let d = &cfg.display;
    let unlocked = match skyward_block::boot_param("androidboot.vbmeta.device_state")?.as_deref() {
        None => None,
        Some("locked") => Some(false),
        Some("unlocked") => Some(true),
        Some(other) => bail!("androidboot.vbmeta.device_state {other:?}"),
    };
    let system = SystemProps::current()?;
    Ok(DeviceInfo {
        // The system names the exact edition; the configured model covers a
        // system whose partitions are not mounted.
        model: system.get("ro.product.marketname").unwrap_or_else(|| cfg.device.model.clone()),
        codename: cfg.device.codename.clone(),
        soc: cfg.device.soc.clone(),
        cpu: Some(cpu(Path::new(CPU))?),
        ram_kib: Some(mem_total(&read("/proc/meminfo")?)?),
        panel: (d.width > 0 && d.height > 0).then_some((d.width, d.height)),
        screen: d.diagonal,
        os_version: system.get(&cfg.device.os_version_prop),
        build: system.get("ro.build.display.id"),
        android: system.get("ro.build.version.release"),
        locale: system.get("ro.product.locale"),
        time_zone: system.get(TIME_ZONE).filter(|zone| !zone.is_empty()),
        security_patch: system.get("ro.build.version.security_patch").map(|s| s.parse()).transpose()?,
        kernel: Some(kernel_release()?),
        storage: Some(storage()?),
        battery,
        slot: skyward_vab::current_slot()?,
        snapshot: skyward_vab::snapshot_state()?,
        boot: Boot { unlocked, verified: skyward_block::boot_param("androidboot.verifiedbootstate")? },
    })
}

/// The property Android keeps its time zone under, by the zone's name in
/// the tz database: the one a build starts in among its build properties,
/// and the one set since among the properties init keeps.
const TIME_ZONE: &str = "persist.sys.timezone";

/// Where init keeps the properties that last from one start to the next,
/// from the top of the data partition.
const KEPT_PROPS: &str = "property/persistent_properties";

/// Where Android keeps the settings of its first user, and the key that says
/// whether the dark mode is on: 2 is on, 1 is off, 0 follows the clock.
const SETTINGS_FILES: [&str; 2] = [
    "system/users/0/settings_secure.xml",
    "system/users/0/settings_system.xml",
];
const NIGHT_MODE: &str = "ui_night_mode";

/// init's `PersistentProperties` from persistent_properties.proto.
#[derive(Clone, PartialEq, prost::Message)]
struct KeptProps {
    #[prost(message, repeated, tag = "1")]
    properties: Vec<KeptProp>,
}

/// Its `PersistentPropertyRecord`.
#[derive(Clone, PartialEq, prost::Message)]
struct KeptProp {
    #[prost(string, optional, tag = "1")]
    name: Option<String>,
    #[prost(string, optional, tag = "2")]
    value: Option<String>,
}

/// The time zone the installed system is set to, by its name in the tz
/// database, as init keeps it in the data partition mounted at `data`. A
/// data partition made afresh keeps none until the system has started from
/// it.
pub fn kept_time_zone(data: &Path) -> Result<Option<String>> {
    use prost::Message;
    let path = data.join(KEPT_PROPS);
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
    };
    let kept = KeptProps::decode(bytes.as_slice()).with_context(|| format!("read {} as init's kept properties", path.display()))?;
    let zone = kept.properties.into_iter().find(|p| p.name.as_deref() == Some(TIME_ZONE)).and_then(|p| p.value);
    Ok(zone.filter(|zone| !zone.is_empty()))
}

/// The installed system's dark mode, from the settings it keeps in the
/// data partition mounted at `data`: `Some(true)` where `ui_night_mode` is
/// 2, `Some(false)` where it is 0 or 1, and none where no settings file
/// names it. The telephone's own choice is in the secure file; a system
/// that keeps it in the other is read too.
pub fn kept_night_mode(data: &Path) -> Result<Option<bool>> {
    for name in SETTINGS_FILES {
        let path = data.join(name);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
        };
        let xml = String::from_utf8_lossy(&bytes);
        if let Some(value) = setting_value(&xml, NIGHT_MODE) {
            return Ok(Some(value == "2"));
        }
    }
    Ok(None)
}

/// The `value` of the `<setting>` whose `name` is `name`, from Android's
/// settings XML, which is plain text on the builds Skyward reads.
fn setting_value(xml: &str, name: &str) -> Option<String> {
    for block in xml.split("<setting").skip(1) {
        let tag = block.split('>').next()?;
        if attr(tag, "name") == Some(name) {
            return attr(tag, "value").map(str::to_string);
        }
    }
    None
}

/// One attribute of a start tag, single or double quoted.
fn attr<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    for quote in ['"', '\''] {
        let pat = format!("{name}={quote}");
        if let Some(at) = tag.find(&pat) {
            let rest = &tag[at + pat.len()..];
            if let Some(end) = rest.find(quote) {
                return Some(&rest[..end]);
            }
        }
    }
    None
}

/// Build properties of the system the About page describes.
enum SystemProps {
    /// Android is running and keeps them in its property area.
    Running,
    /// Recovery is running; they come from the build.prop files of the
    /// installed system's mounted partitions, none when nothing is mounted.
    Installed(HashMap<String, String>),
}

/// Why the installed system's properties could last not be read, as the
/// log was told: the details are collected again and again.
static PROPS_UNREAD: Mutex<ToldOnce> = Mutex::new(ToldOnce::new());

impl SystemProps {
    /// A recovery has to come up whatever state the installed system's
    /// partitions are in, so properties that cannot be read are none, as
    /// where nothing is mounted, and the log is told why.
    fn current() -> Result<SystemProps> {
        if !skyward_config::ramdisk::in_recovery() {
            return Ok(SystemProps::Running);
        }
        let read = match skyward_vab::current_slot()? {
            Some(slot) => installed_props(slot),
            None => Ok(HashMap::new()),
        };
        let why = read.as_ref().err().map(|e| format!("{e:#}"));
        if PROPS_UNREAD.lock().expect("nothing panics while it is held").untold(why.as_deref()) {
            skyward_sys::kmsg(&format!("the installed system's properties could not be read, and the phone's details go without them: {}", why.unwrap_or_default()))?;
        }
        Ok(SystemProps::Installed(read.unwrap_or_default()))
    }

    fn get(&self, name: &str) -> Option<String> {
        match self {
            SystemProps::Running => prop(name),
            SystemProps::Installed(props) => props.get(name).cloned(),
        }
    }
}

/// The order init reads build.prop files in at boot; later files override
/// earlier ones.
const PROP_ORDER: [&str; 8] = ["system", "system_ext", "system_dlkm", "vendor", "vendor_dlkm", "odm_dlkm", "odm", "product"];

/// What init names the properties the bootloader passes.
const BOOT_PROPS: &str = "ro.boot.";

/// The installed system's build properties from its mounted partitions, in
/// init's order. Partitions init does not list, such as Xiaomi's mi_ext,
/// come after the ones it does. Init has the properties the bootloader
/// passes before it reads any of these, and a file may import another named
/// after them, as Xiaomi's odm imports what each hardware version sets; so
/// they come first here too, the same in a recovery as in the system.
pub fn installed_props(slot: Slot) -> Result<HashMap<String, String>> {
    let base = |m: &skyward_vab::Mounted| -> String {
        m.partition.strip_suffix(slot.suffix()).expect("mounted partitions carry the slot suffix").to_string()
    };
    let mut parts = skyward_vab::mounted_partitions(slot)?;
    parts.sort_by_key(|m| PROP_ORDER.iter().position(|b| *b == base(m)).unwrap_or(PROP_ORDER.len()));
    let mut props: HashMap<String, String> = skyward_sys::props(BOOT_PROPS).into_iter().collect();
    for m in &parts {
        // AOSP keeps each partition's properties under etc/ or, for system,
        // under system/; OPLUS keeps the ones for its own my_* partitions in
        // the partition's root, which is where this phone's ColorOS version
        // sits: /my_product/build.prop carries ro.build.version.oplusrom.
        let files: &[&str] = match base(m).as_str() {
            "system" => &["system/build.prop", "build.prop"],
            "vendor" => &["default.prop", "build.prop"],
            _ => &["etc/build.prop", "build.prop"],
        };
        for f in files {
            let path = m.mount_point.join(f);
            match fs::metadata(&path) {
                Err(e) if e.kind() == ErrorKind::NotFound => continue,
                Err(e) => return Err(e).with_context(|| format!("stat {}", path.display())),
                Ok(_) => {}
            }
            rsproperties::load_properties_from_file(&path, None, "u:r:init:s0", &mut props)
                .with_context(|| format!("read {}", path.display()))?;
        }
    }
    Ok(props)
}

fn read(path: impl AsRef<Path>) -> Result<String> {
    let p = path.as_ref();
    Ok(fs::read_to_string(p).with_context(|| format!("read {}", p.display()))?.trim().to_string())
}

/// `None` when the file does not exist; any other failure is an error.
fn read_opt(path: impl AsRef<Path>) -> Result<Option<String>> {
    let p = path.as_ref();
    match fs::read_to_string(p) {
        Ok(s) => Ok(Some(s.trim().to_string())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("read {}", p.display())),
    }
}

fn parse<T: FromStr>(s: &str, what: &str) -> Result<T>
where
    T::Err: std::fmt::Display,
{
    s.parse().map_err(|e| anyhow!("{what}: {s:?}: {e}"))
}

fn parse_opt<T: FromStr>(path: impl AsRef<Path>, what: &str) -> Result<Option<T>>
where
    T::Err: std::fmt::Display,
{
    read_opt(path)?.map(|s| parse(&s, what)).transpose()
}

/// A reading only shown, not relied on: one that does not read (a negative
/// charge_full, a driver's placeholder) is no reading, not a battery that
/// cannot be read.
fn number_opt<T: FromStr>(path: impl AsRef<Path>) -> Result<Option<T>> {
    Ok(read_opt(path)?.and_then(|s| s.trim().parse().ok()))
}

fn cpu(root: &Path) -> Result<Cpu> {
    let ids = cpulist(&read(root.join("possible"))?)?;
    let mut max_khz: Option<u32> = None;
    for id in &ids {
        let path = root.join(format!("cpu{id}/cpufreq/cpuinfo_max_freq"));
        if let Some(khz) = parse_opt::<u32>(&path, "cpuinfo_max_freq")? {
            max_khz = Some(max_khz.map_or(khz, |m| m.max(khz)));
        }
    }
    Ok(Cpu { cores: ids.len() as u32, max_khz })
}

/// Kernel cpulist syntax: comma-separated ids and inclusive ranges (`0-3,6`).
fn cpulist(s: &str) -> Result<Vec<u32>> {
    let mut ids = Vec::new();
    for part in s.split(',') {
        match part.split_once('-') {
            Some((a, b)) => {
                let (a, b): (u32, u32) = (parse(a, "cpulist")?, parse(b, "cpulist")?);
                if a > b {
                    bail!("cpulist range {part:?} runs backwards");
                }
                ids.extend(a..=b);
            }
            None => ids.push(parse(part, "cpulist")?),
        }
    }
    Ok(ids)
}

fn mem_total(meminfo: &str) -> Result<u64> {
    let line = meminfo
        .lines()
        .find(|l| l.starts_with("MemTotal:"))
        .ok_or_else(|| anyhow!("MemTotal missing from /proc/meminfo"))?;
    let kib = line["MemTotal:".len()..]
        .trim()
        .strip_suffix("kB")
        .ok_or_else(|| anyhow!("MemTotal is not in kB: {line:?}"))?;
    parse(kib.trim(), "MemTotal")
}

fn kernel_release() -> Result<String> {
    let mut u: libc::utsname = unsafe { std::mem::zeroed() };
    if unsafe { libc::uname(&mut u) } != 0 {
        return Err(std::io::Error::last_os_error()).context("uname");
    }
    let release = unsafe { CStr::from_ptr(u.release.as_ptr()) };
    Ok(release.to_str().context("kernel release is not UTF-8")?.to_string())
}

fn storage() -> Result<Storage> {
    let link = Path::new(skyward_block::BY_NAME).join("userdata");
    let dev = fs::canonicalize(&link).with_context(|| format!("resolve {}", link.display()))?;
    let name = dev.file_name().ok_or_else(|| anyhow!("{} has no device name", dev.display()))?;
    let sectors: u64 = parse(&read(Path::new(SYS_BLOCK).join(name).join("size"))?, "block size")?;
    let data = Path::new("/data");
    let free = if is_mountpoint(data)? { Some(skyward_block::mount::space(data).context("read the room in /data")?.free) } else { None };
    Ok(Storage { total: sectors * 512, free })
}

/// A directory is a mountpoint when it lives on a different filesystem from
/// its parent.
fn is_mountpoint(path: &Path) -> Result<bool> {
    let parent = path.parent().ok_or_else(|| anyhow!("{} has no parent", path.display()))?;
    let here = fs::metadata(path).with_context(|| format!("stat {}", path.display()))?;
    let up = fs::metadata(parent).with_context(|| format!("stat {}", parent.display()))?;
    Ok(here.dev() != up.dev())
}

/// The battery as it is now.
/// The fuel gauge's last real answer, so that a tick that cannot read it
/// keeps showing what it last said instead of another source's estimate.
static LAST_GAUGE: Mutex<Option<Battery>> = Mutex::new(None);

pub fn battery_now() -> Result<Option<Battery>> {
    // The fuel gauge's own answer first, then the converter's. The gauge is
    // asked a few times before it is given up on, as the phone's own health
    // service does while the charger's fuel gauge is still coming up. A
    // gauge that answers with an error is treated as no gauge at all, so
    // that a phone whose charge driver half-came-up still gets a level to
    // show. A gauge that answers zero although the phone has been running
    // is one whose authentication did not happen, and its zero is not
    // believed either.
    let mut gauge = battery(Path::new(POWER_SUPPLY)).ok().flatten();
    for _ in 0..3 {
        if gauge.as_ref().is_some_and(|b| b.level > 0) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(60));
        if let Ok(Some(b)) = battery(Path::new(POWER_SUPPLY)) {
            gauge = Some(b);
        }
    }
    if let Some(b) = &gauge
        && b.level > 0
    {
        if let Ok(mut last) = LAST_GAUGE.lock() {
            *last = Some(b.clone());
        }
        return Ok(Some(b.clone()));
    }
    // The gauge answered before and does not now: its last answer stands, so
    // the level does not swing to another source's idea of it and back.
    if let Ok(last) = LAST_GAUGE.lock()
        && let Some(b) = last.as_ref()
    {
        return Ok(Some(b.clone()));
    }
    // A phone whose gauge answers through its ADSP puts nothing in the class
    // above: OPLUS keeps what it knows in a folder of its own instead.
    if let Ok(Some(b)) = oplus_battery()
        && b.level > 0
    {
        return Ok(Some(b));
    }
    match from_the_converter()? {
        Some(b) => Ok(Some(with_charging(b))),
        None => Ok(gauge.map(with_charging)),
    }
}

/// Fill in whether a charger is in and what the battery is doing, from the
/// supplies and the OPLUS driver, where the gauge itself cannot say: a gauge
/// that never authenticated answers `Unknown` whatever the cable does.
fn with_charging(mut b: Battery) -> Battery {
    if !matches!(b.charge, Charge::Unknown) {
        return b;
    }
    let Some(plugged) = charger_plugged() else { return b };
    b.plugged = plugged;
    b.charge = match (plugged, b.level) {
        (true, 100) => Charge::Full,
        (true, _) => Charge::Charging,
        (false, _) => Charge::Discharging,
    };
    b
}

/// Whether a charger is attached, from the power supplies' `online` files,
/// or OPLUS's `wired_online` where the class has no supply for it.
fn charger_plugged() -> Option<bool> {
    let mut any = false;
    if let Ok(entries) = fs::read_dir(POWER_SUPPLY) {
        for dir in entries.flatten() {
            let dir = dir.path();
            if read_opt(dir.join("type")).ok().flatten().as_deref() == Some("Battery") {
                continue;
            }
            any = true;
            if read_opt(dir.join("online")).ok().flatten().as_deref() == Some("1") {
                return Some(true);
            }
        }
    }
    if any {
        return Some(false);
    }
    let (head, log) = (fs::read_to_string(OPLUS_HEAD).ok()?, fs::read_to_string(OPLUS_LOG).ok()?);
    let names: Vec<&str> = head.trim().split(',').collect();
    let values: Vec<&str> = log.trim().split(',').collect();
    let at = names.iter().position(|n| n.trim() == "wired_online")?;
    Some(values.get(at).map(|v| v.trim()) == Some("1"))
}

/// Where OPLUS's charger driver keeps what it knows of the battery.
const OPLUS_CHG: &str = "/sys/class/oplus_chg/battery";
/// One line naming the values the driver reports, and one line of them.
const OPLUS_HEAD: &str = "/sys/class/oplus_chg/battery/battery_log_head";
const OPLUS_LOG: &str = "/sys/class/oplus_chg/battery/battery_log_content";

/// The battery as OPLUS's charger driver reports it, or `None` where that
/// driver is not there.
///
/// The values come as two lines of comma-separated text, the first naming
/// them, so each is found by its name and a driver that adds or reorders one
/// does not put the level where the current was. `ui_soc` is what the phone's
/// own system shows; `batt_soc` is the gauge's own count, which trails it.
fn oplus_battery() -> Result<Option<Battery>> {
    let read = |path: &str| -> Result<Option<String>> {
        match fs::read_to_string(path) {
            Ok(text) => Ok(Some(text)),
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::WouldBlock) => Ok(None),
            Err(e) => Err(e).with_context(|| format!("read {path}")),
        }
    };
    let (Some(head), Some(log)) = (read(OPLUS_HEAD)?, read(OPLUS_LOG)?) else { return Ok(None) };
    let names: Vec<&str> = head.trim().split(',').collect();
    let values: Vec<&str> = log.trim().split(',').collect();
    let field = |name: &str| -> Option<&str> {
        let at = names.iter().position(|n| n.trim() == name)?;
        values.get(at).map(|v| v.trim()).filter(|v| !v.is_empty())
    };
    let number = |name: &str| -> Option<i64> { field(name).and_then(|v| v.parse().ok()) };
    // Nothing that reads as a level means the driver is up but its gauge is
    // not, which is what an ADSP that stayed off leaves behind; the cell's
    // voltage still says roughly how full it is.
    let voltage = number("vbat_mv").map(|v| (v * 1000) as u64);
    let level = number("ui_soc")
        .filter(|v| *v > 0)
        .or_else(|| number("batt_soc"))
        .or_else(|| voltage.map(|v| i64::from(level_of(v as i64))));
    let Some(level) = level else { return Ok(None) };
    let plugged = number("wired_online").is_some_and(|v| v == 1);
    let full = number("batt_full").is_some_and(|v| v == 1);
    let current = number("ibat_ma").unwrap_or(0);
    let charge = match (plugged, full) {
        (_, true) => Charge::Full,
        (false, _) => Charge::Discharging,
        // A charger that carries less than the phone draws leaves the battery
        // going down while plugged, which the system calls not charging.
        (true, _) if current > 0 => Charge::Charging,
        (true, _) => Charge::NotCharging,
    };
    // The capacities are the driver's own, in mAh; Android counts them in
    // µAh.
    let capacity = |name: &str| -> Option<u64> {
        fs::read_to_string(format!("{OPLUS_CHG}/{name}")).ok().and_then(|t| t.trim().parse::<u64>().ok()).map(|v| v * 1000)
    };
    Ok(Some(Battery {
        level: level.clamp(0, 100) as u8,
        charge,
        temp: number("batt_temp").map(|t| t as i32),
        health: None,
        cycles: number("chg_cycle").map(|c| c as u32),
        design: capacity("design_capacity"),
        full: capacity("battery_fcc"),
        voltage,
        quick: number("vooc_charging").is_some_and(|v| v == 1) || number("pd_svooc").is_some_and(|v| v == 1),
        plugged,
    }))
}

/// The battery, worked out from the voltage the PMIC measures across it.
///
/// The channel is Qualcomm's `vbat_sns`, on the PMIC's housekeeping
/// converter: on this phone `/sys/…/pmk8550@0:vadc@9000/iio:device0/
/// in_voltage_pmih010x_vbat_sns_qbg_input`, in microvolts. Its path is
/// searched for rather than written out, because the address in it belongs to
/// the SoC and to the PMIC, and both differ between phones.
///
/// A voltage is a coarse way to say how full a battery is: the cell's voltage
/// sags under load and rises while charging, so the answer is only good to
/// about ten percent. That is enough for the one thing it is for — refusing
/// to write a system on a battery that will not last the write.
fn from_the_converter() -> Result<Option<Battery>> {
    // A reading that cannot be taken is not an error to report: the caller
    // draws the pages without a battery either way, and a phone whose
    // converter has no such channel is not broken.
    let Some(volts) = converter_volts().unwrap_or(None) else { return Ok(None) };
    Ok(Some(Battery {
        level: level_of(volts),
        // Whether a charger is in cannot be told from the voltage alone, and
        // a reading taken while charging sits above the resting one anyway.
        charge: Charge::Unknown,
        temp: None,
        health: None,
        cycles: None,
        design: None,
        full: None,
        voltage: Some(volts.max(0) as u64),
        quick: false,
        plugged: false,
    }))
}

/// The battery's voltage in microvolts, as the PMIC's converter measures it.
///
/// The channel is looked for by the one name it always has, with everything
/// around it matched loosely: the addresses in the path belong to the SoC and
/// to the PMIC, and differ between phones. Only the converter's own directory
/// is taken, which is the one holding an `in_voltage_…_input` file — the
/// device tree's nodes under `of_node` carry the same names without being
/// readable, and walking into them is what an earlier attempt did.
fn converter_volts() -> Result<Option<i64>> {
    const SOC: &str = "/sys/devices/platform/soc";
    const CHANNEL: &str = "in_voltage_pmih010x_vbat_sns_qbg_input";
    let Ok(devices) = fs::read_dir(SOC) else { return Ok(None) };
    for device in devices.flatten() {
        let name = device.file_name();
        let name = name.to_string_lossy();
        // The bus node's address belongs to the SoC, so it is matched by its
        // name rather than written out.
        if !name.contains("qcom,spmi") || is_link(&device.path()) {
            continue;
        }
        // The converter sits below the bus: the bus's own device, the address
        // on it, the PMIC's node there, and the converter's device. Asking for
        // the channel at each level rather than counting them keeps this
        // working when a phone's tree puts one fewer in between.
        if let Some(v) = channel_under(&device.path(), CHANNEL, 6)? {
            return Ok(Some(v));
        }
    }
    Ok(None)
}

/// The value of `channel`, looked for at most `depth` directories below `at`.
///
/// Symlinks are not followed and the device tree's `of_node` is not entered:
/// sysfs fills the first with the device model's other ends, and the second
/// with nodes that carry the channel's name without the file behind it.
fn channel_under(at: &Path, channel: &str, depth: u8) -> Result<Option<i64>> {
    if depth == 0 {
        return Ok(None);
    }
    let here = at.join(channel);
    if here.is_file() {
        return parse_opt::<i64>(here, "battery voltage");
    }
    let Ok(entries) = fs::read_dir(at) else { return Ok(None) };
    for entry in entries.flatten() {
        let path = entry.path();
        if is_link(&path) || !path.is_dir() {
            continue;
        }
        if path.file_name().is_some_and(|n| n == "of_node") {
            continue;
        }
        if let Some(v) = channel_under(&path, channel, depth - 1)? {
            return Ok(Some(v));
        }
    }
    Ok(None)
}

/// Whether `path` is a symbolic link, which sysfs fills with to point at the
/// device model's other ends.
fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink())
}

/// How full a cell is at `microvolts`, as a percentage.
///
/// The curve is the usual one for a lithium-ion cell: nearly flat through the
/// middle, steep at both ends. Between the points the answer is interpolated,
/// so that a reading that moves by a millivolt does not move the number by a
/// percent.
fn level_of(microvolts: i64) -> u8 {
    const CURVE: [(i64, u8); 19] = [
        (3_400_000, 0),
        (3_450_000, 2),
        (3_500_000, 5),
        (3_550_000, 8),
        (3_600_000, 12),
        (3_650_000, 18),
        (3_700_000, 25),
        (3_750_000, 35),
        (3_800_000, 45),
        (3_850_000, 55),
        (3_900_000, 65),
        (3_950_000, 72),
        (4_000_000, 78),
        (4_050_000, 84),
        (4_100_000, 90),
        (4_150_000, 95),
        (4_200_000, 100),
        (4_250_000, 100),
        (4_300_000, 100),
    ];
    if microvolts <= CURVE[0].0 {
        return 0;
    }
    if microvolts >= CURVE[CURVE.len() - 1].0 {
        return 100;
    }
    for pair in CURVE.windows(2) {
        let [(low_v, low_p), (high_v, high_p)] = [pair[0], pair[1]];
        if microvolts < high_v {
            let across = high_v - low_v;
            let into = microvolts - low_v;
            let span = i64::from(high_p) - i64::from(low_p);
            return (i64::from(low_p) + into * span / across) as u8;
        }
    }
    100
}

/// The first power supply whose type is `Battery`; `None` while no fuel-gauge
/// driver is loaded.
fn battery(root: &Path) -> Result<Option<Battery>> {
    let entries = match fs::read_dir(root) {
        Ok(e) => e,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("read {}", root.display())),
    };
    let mut dirs: Vec<_> = entries.map(|e| e.map(|e| e.path())).collect::<Result<_, _>>()?;
    dirs.sort();
    let mut first = None;
    let mut plugged = false;
    for dir in dirs {
        match read_opt(dir.join("type"))?.as_deref() {
            Some("Battery") => {
                first.get_or_insert(dir);
            }
            // A supply whose cable state cannot be read yet does not take
            // the battery's own reading with it: it says nothing of a
            // charger it cannot tell about.
            Some(_) => plugged |= online(&dir).unwrap_or(false),
            None => {}
        }
    }
    let Some(dir) = first else { return Ok(None) };
    // A status this recovery does not name is left as unknown and filled in
    // from the cable below; the gauge's level is still worth showing.
    let charge = match read_opt(dir.join("status"))?.as_deref() {
        Some("Charging") => Charge::Charging,
        Some("Discharging") => Charge::Discharging,
        Some("Not charging") => Charge::NotCharging,
        Some("Full") => Charge::Full,
        _ => Charge::Unknown,
    };
    Ok(Some(Battery {
        // Only the level and what the battery is doing must read: one odd
        // reading among those for showing (a kernel that reports a negative
        // charge_full, say) leaves that reading out rather than the battery.
        level: parse(&read(dir.join("capacity"))?, "capacity")?,
        charge,
        temp: number_opt(dir.join("temp"))?,
        health: read_opt(dir.join("health"))?,
        cycles: number_opt(dir.join("cycle_count"))?,
        design: number_opt(dir.join("charge_full_design"))?,
        full: number_opt(dir.join("charge_full"))?,
        voltage: number_opt(dir.join("voltage_now"))?,
        // How quickly the charger charges: 0 normally, then fast, flash,
        // turbo and super, which the stock SystemUI all counts quick.
        quick: number_opt::<u8>(root.with_file_name("qcom-battery").join("quick_charge_type"))?.is_some_and(|k| (1..=4).contains(&k)),
        plugged,
    }))
}

/// Whether the power supply in `dir` says a charger or a computer is
/// attached to it.
fn online(dir: &Path) -> Result<bool> {
    let path = dir.join("online");
    said_online(fs::read_to_string(&path)).with_context(|| format!("read {}", path.display()))
}

/// What a power supply's `online` file says, as reading it went. A supply
/// without one has no say, and one whose driver cannot tell yet, as
/// Qualcomm's USB-C connector cannot early in a boot, answers "try again":
/// either is taken as offline, and the next reading asks again.
fn said_online(read: std::io::Result<String>) -> std::io::Result<bool> {
    match read {
        Ok(s) => Ok(s.trim() == "1"),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::WouldBlock) => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_build_number_is_the_release_tags_revision() {
        assert_eq!(revision_in_tag("theme-home-0.6.2-r29-online-update"), Some(29));
        assert_eq!(revision_in_tag("v0.6.2-ossi"), None);
        assert_eq!(revision_in_tag("theme-home-0.6.2-r0-x"), Some(0));
    }

    #[test]
    fn cpulist_ranges_and_singles() {
        assert_eq!(cpulist("0-7").unwrap(), (0..8).collect::<Vec<_>>());
        assert_eq!(cpulist("0-3,6,8-9").unwrap(), vec![0, 1, 2, 3, 6, 8, 9]);
        assert_eq!(cpulist("0").unwrap(), vec![0]);
        assert!(cpulist("3-1").is_err());
        assert!(cpulist("").is_err());
    }

    #[test]
    fn a_voltage_says_roughly_how_full_the_cell_is() {
        // The ends are pinned, and the middle rises with the voltage.
        assert_eq!(level_of(3_200_000), 0);
        assert_eq!(level_of(3_400_000), 0);
        assert_eq!(level_of(4_200_000), 100);
        assert_eq!(level_of(4_400_000), 100);
        let mut last = 0;
        for v in (3_400_000..=4_200_000).step_by(10_000) {
            let now = level_of(v);
            assert!(now >= last, "{v} gave {now} after {last}");
            last = now;
        }
        // Between two points of the curve the answer is between theirs.
        let (low, high) = (level_of(3_800_000), level_of(3_850_000));
        let middle = level_of(3_825_000);
        assert!(low < middle && middle < high, "{low} {middle} {high}");
    }

    #[test]
    fn mem_total_from_meminfo() {
        // Values reported by a Xiaomi 17 Ultra.
        let text = "MemTotal:       15472464 kB\nMemFree:         2381608 kB\n";
        assert_eq!(mem_total(text).unwrap(), 15_472_464);
        assert!(mem_total("MemFree: 1 kB\n").is_err());
    }

    #[test]
    fn the_dark_mode_the_system_is_set_to_is_read_from_its_settings() {
        let data = tempfile::tempdir().unwrap();
        assert_eq!(
            kept_night_mode(data.path()).unwrap(),
            None,
            "a data partition made afresh"
        );
        let secure = data.path().join(SETTINGS_FILES[0]);
        fs::create_dir_all(secure.parent().unwrap()).unwrap();
        let settings = |value: u8| {
            format!(
                "<?xml version='1.0' encoding='utf-8' standalone='yes' ?>\n<settings version=\"1\">\n<setting id=\"1\" name=\"ui_night_mode\" value=\"{value}\" package=\"android\" />\n</settings>\n"
            )
        };
        fs::write(&secure, settings(2)).unwrap();
        assert_eq!(kept_night_mode(data.path()).unwrap(), Some(true));
        fs::write(&secure, settings(1)).unwrap();
        assert_eq!(kept_night_mode(data.path()).unwrap(), Some(false));
        fs::write(&secure, settings(0)).unwrap();
        assert_eq!(kept_night_mode(data.path()).unwrap(), Some(false));
        fs::write(
            &secure,
            "<settings><setting name=\"other\" value=\"2\" /></settings>",
        )
        .unwrap();
        let system = data.path().join(SETTINGS_FILES[1]);
        fs::write(&system, settings(2)).unwrap();
        assert_eq!(
            kept_night_mode(data.path()).unwrap(),
            Some(true),
            "the other file is read when the secure one has none"
        );
        fs::remove_file(&secure).unwrap();
        assert_eq!(kept_night_mode(data.path()).unwrap(), Some(true));
    }

    #[test]
    fn the_time_zone_the_system_is_set_to_is_read_from_what_init_keeps() {
        use prost::Message;
        let record = |name: &str, value: &str| KeptProp { name: Some(name.into()), value: Some(value.into()) };
        let data = tempfile::tempdir().unwrap();
        assert_eq!(kept_time_zone(data.path()).unwrap(), None, "a data partition made afresh");
        let file = data.path().join(KEPT_PROPS);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let kept = KeptProps { properties: vec![record("persist.sys.locale", "tr-TR"), record(TIME_ZONE, "Europe/Istanbul"), record("persist.sys.timezone_confidence", "100")] };
        fs::write(&file, kept.encode_to_vec()).unwrap();
        assert_eq!(kept_time_zone(data.path()).unwrap().as_deref(), Some("Europe/Istanbul"));
        fs::write(&file, KeptProps { properties: vec![record("persist.sys.locale", "tr-TR"), record(TIME_ZONE, "")] }.encode_to_vec()).unwrap();
        assert_eq!(kept_time_zone(data.path()).unwrap(), None, "a system that has set none");
        fs::write(&file, [0xff, 0xff, 0xff]).unwrap();
        assert!(kept_time_zone(data.path()).is_err(), "a file that is not init's");
    }

    #[test]
    fn patch_level_parses_dates_only() {
        let p: PatchLevel = "2026-10-01".parse().unwrap();
        assert_eq!(p, PatchLevel { year: 2026, month: 10, day: 1 });
        assert!("2026-13-01".parse::<PatchLevel>().is_err());
        assert!("2026-10".parse::<PatchLevel>().is_err());
        assert!("October 2026".parse::<PatchLevel>().is_err());
    }

    #[test]
    fn kernel_release_is_readable() {
        assert!(!kernel_release().unwrap().is_empty());
    }

    #[test]
    fn a_battery_charged_quickly_says_so_beside_the_power_supplies() {
        // The 17 Ultra's in the recovery, on a charger it charges slowly on.
        let class = tempfile::tempdir().unwrap();
        let supplies = class.path().join("power_supply");
        let bat = supplies.join("battery");
        fs::create_dir_all(&bat).unwrap();
        for (name, value) in [("type", "Battery"), ("status", "Charging"), ("capacity", "96"), ("temp", "377")] {
            fs::write(bat.join(name), format!("{value}\n")).unwrap();
        }
        let b = battery(&supplies).unwrap().expect("a battery");
        assert_eq!((b.level, b.temp, b.quick), (96, Some(377), false), "a phone that does not tell charges as it may");
        let qcom = class.path().join("qcom-battery");
        fs::create_dir_all(&qcom).unwrap();
        fs::write(qcom.join("quick_charge_type"), "0\n").unwrap();
        assert!(!battery(&supplies).unwrap().expect("a battery").quick);
        fs::write(qcom.join("quick_charge_type"), "3\n").unwrap();
        assert!(battery(&supplies).unwrap().expect("a battery").quick, "turbo charging is quick");
    }

    #[test]
    fn the_phone_is_plugged_in_while_a_power_supply_besides_the_battery_is_online() {
        // The 13 Ultra's power supplies in the recovery.
        let class = tempfile::tempdir().unwrap();
        let supplies = class.path().join("power_supply");
        let supply = |name: &str, files: &[(&str, &str)]| {
            let dir = supplies.join(name);
            fs::create_dir_all(&dir).unwrap();
            for (file, value) in files {
                fs::write(dir.join(file), format!("{value}\n")).unwrap();
            }
        };
        supply("battery", &[("type", "Battery"), ("status", "Discharging"), ("capacity", "80")]);
        supply("usb", &[("type", "USB"), ("online", "0")]);
        supply("wireless", &[("type", "Wireless"), ("online", "0")]);
        supply("ucsi-source-psy-soc:qcom,pmic_glink:qcom,ucsi1", &[("type", "USB"), ("online", "0")]);
        assert!(!battery(&supplies).unwrap().expect("a battery").plugged, "on its battery alone");
        supply("usb", &[("type", "USB_PD"), ("online", "1")]);
        supply("ucsi-source-psy-soc:qcom,pmic_glink:qcom,ucsi1", &[("online", "1")]);
        assert!(battery(&supplies).unwrap().expect("a battery").plugged, "on a charger's cable");
        supply("usb", &[("type", "USB"), ("online", "0")]);
        supply("ucsi-source-psy-soc:qcom,pmic_glink:qcom,ucsi1", &[("online", "0")]);
        supply("wireless", &[("online", "1")]);
        assert!(battery(&supplies).unwrap().expect("a battery").plugged, "on a wireless charger");
    }

    #[test]
    fn a_supply_that_cannot_say_online_does_not_lose_the_gauge() {
        let class = tempfile::tempdir().unwrap();
        let supplies = class.path().join("power_supply");
        let bat = supplies.join("battery");
        fs::create_dir_all(&bat).unwrap();
        for (name, value) in [("type", "Battery"), ("status", "Charging"), ("capacity", "77")] {
            fs::write(bat.join(name), format!("{value}\n")).unwrap();
        }
        // A supply whose online file answers with an error (here it is a
        // directory, so reading it fails the way the driver's would).
        let odd = supplies.join("bms");
        fs::create_dir_all(odd.join("online")).unwrap();
        fs::write(odd.join("type"), "BMS\n").unwrap();
        let b = battery(&supplies).unwrap().expect("the gauge is still read");
        assert_eq!(b.level, 77, "the level is the gauge's own");
        assert_eq!(b.charge, Charge::Charging);
    }

    #[test]
    fn a_status_the_recovery_does_not_name_leaves_the_gauge_read() {
        let class = tempfile::tempdir().unwrap();
        let supplies = class.path().join("power_supply");
        let bat = supplies.join("battery");
        fs::create_dir_all(&bat).unwrap();
        for (name, value) in [("type", "Battery"), ("status", "Trickle"), ("capacity", "64")] {
            fs::write(bat.join(name), format!("{value}\n")).unwrap();
        }
        let b = battery(&supplies).unwrap().expect("the gauge is still read");
        assert_eq!((b.level, b.charge), (64, Charge::Unknown), "its level shows, its state is not invented");
    }

    #[test]
    fn a_power_supply_that_cannot_tell_yet_is_taken_as_offline() {
        use std::io::Error;
        assert!(said_online(Ok("1\n".into())).unwrap());
        assert!(!said_online(Ok("0\n".into())).unwrap());
        assert!(!said_online(Err(Error::from(ErrorKind::WouldBlock))).unwrap(), "Qualcomm's USB-C connector early in a boot");
        assert!(!said_online(Err(Error::from(ErrorKind::NotFound))).unwrap(), "a supply without the file");
        assert!(said_online(Err(Error::from(ErrorKind::PermissionDenied))).is_err(), "anything else is an error");
    }
}
