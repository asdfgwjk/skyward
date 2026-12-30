//! Writing KernelSU into the current slot: the KMI the page picked, the
//! phone's own `ksud`, and the boot image it came with.

use anyhow::{bail, ensure, Context, Result};
use sha2::{Digest, Sha256};
use skyward_install::{ImageKind, Ramdisk};
use serde_json::Value;
use skyward_ui::app::{BootKind, KernelSuEnd, KernelSuStage, KernelSuStatus, KmiRow, MagiskStatus, SlotRow};
use skyward_net::http::{self, Servers};
use skyward_vab::Slot;
use std::fs::{self, File};
use std::io::{Cursor, Read, Seek, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const ROOT_DIR: &str = "/data/media/0/Skyward/root";
const KERNELSU_MANIFEST: &str = "kernelsu.conf";
const MAGISK_MANIFEST: &str = "magisk.conf";
const KERNELSU_WORK: &str = "/tmp/skyward-kernelsu";
const MAGISK_WORK: &str = "/tmp/skyward-magisk";

/// The ramdisk entries KernelSU and Magisk add to a boot image.
const KERNELSU_ENTRIES: [&str; 2] = ["kernelsu.ko", "ksu_config"];
const MAGISK_ENTRIES: [&str; 2] = [".backup/.magisk", "overlay.d/sbin/magisk.xz"];

/// Whether the boot image of the current slot has any of `entries` in its
/// ramdisk; none when neither boot nor init_boot could be read. A system
/// update can bring a stock boot image while the record and /data/adb of
/// the old root stay behind, so what the image carries is the truth.
fn root_in_image(entries: &[&str], slot: Option<Slot>) -> Option<bool> {
    let suffix = match slot {
        Some(slot) => slot.suffix(),
        None => suffix_of(None).ok()?,
    };
    let mut checked = false;
    for name in ["boot", "init_boot"] {
        let path = Path::new(skyward_block::BY_NAME).join(format!("{name}{suffix}"));
        let Ok(mut file) = File::open(&path) else { continue };
        let Ok(found) = skyward_install::image::ramdisk_holds(&mut file, |entry| entries.contains(&entry)) else {
            continue;
        };
        checked = true;
        if found {
            return Some(true);
        }
    }
    checked.then_some(false)
}

/// Whether a manager is installed as its record says, with the folder it
/// keeps in /data/adb standing in where there is no record. Only for a boot
/// image that could not be read.
fn recorded_or_in_data(manifest: &str, folder: &str) -> bool {
    match fs::read_to_string(Path::new(ROOT_DIR).join(manifest)) {
        Ok(text) => field(&text, "restored").as_deref() != Some("1"),
        Err(_) => Path::new(folder).exists(),
    }
}

pub enum Task {
    InstallKernelSu { kmi: String, slot: Option<Slot>, module: Option<String> },
    InstallKernelSuLatest { kmi: String, slot: Option<Slot>, servers: Servers, module: Option<String>, channel: usize },
    RestoreKernelSu,
    InstallMagisk { slot: Option<Slot> },
    RestoreMagisk,
}

pub enum Event {
    Stage(KernelSuStage),
    Fetched(String),
    Fallback(String),
    Ended(KernelSuEnd),
}

pub struct Worker {
    worker: skyward_sys::worker::Worker<Event>,
}

impl Worker {
    pub fn start(task: Task) -> Result<Worker> {
        let worker = skyward_sys::worker::Worker::start("root", move |tell| {
            let stage = |stage| {
                tell.tell(Event::Stage(stage));
            };
            let end = match task {
                Task::InstallKernelSu { kmi, slot, module } => install(&kmi, slot, module.as_deref(), &stage),
                Task::InstallKernelSuLatest { kmi, slot, servers, module, channel } => {
                    install_latest(
                        &kmi,
                        slot,
                        servers,
                        channel,
                        module.as_deref(),
                        &stage,
                        &|version| {
                            tell.tell(Event::Fetched(version));
                        },
                        &|why| {
                            tell.tell(Event::Fallback(why));
                        },
                    )
                }
                Task::RestoreKernelSu => restore(&stage),
                Task::InstallMagisk { slot } => install_magisk(slot, &stage),
                Task::RestoreMagisk => restore_magisk(&stage),
            };
            tell.tell(Event::Ended(end));
        })?;
        Ok(Worker { worker })
    }

    pub fn fd(&self) -> std::os::fd::RawFd {
        self.worker.fd()
    }

    pub fn events(&self) -> Vec<Event> {
        self.worker.events()
    }
}

/// What asking a provider's GitHub release said.
pub enum CheckEvent {
    Ended(Result<String, String>),
}

/// Asking GitHub for a provider's newest tag runs off the drawing thread.
pub struct Checker {
    worker: skyward_sys::worker::Worker<CheckEvent>,
}

impl Checker {
    pub fn start(servers: Servers, channel: usize) -> Result<Checker> {
        let worker = skyward_sys::worker::Worker::start("root-check", move |tell| {
            let end = check_latest(servers, channel).map_err(|e| format!("{e:#}").chars().take(300).collect::<String>());
            tell.tell(CheckEvent::Ended(end));
        })?;
        Ok(Checker { worker })
    }

    pub fn fd(&self) -> std::os::fd::RawFd {
        self.worker.fd()
    }

    pub fn events(&self) -> Vec<CheckEvent> {
        self.worker.events()
    }
}

/// The newest tag a provider publishes, read from its GitHub release.
fn check_latest(servers: Servers, channel: usize) -> Result<String> {
    let provider = Provider::for_channel(channel);
    let latest = provider.api();
    let agent = http::agent(servers);
    let mut response = agent
        .get(latest)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header("User-Agent", format!("Skyward/{}", skyward_info::VERSION))
        .call()
        .with_context(|| format!("ask {latest}"))?;
    let status = response.status();
    let body = response.body_mut().read_to_string().with_context(|| format!("read the answer of {latest}"))?;
    ensure!(status.is_success(), "GitHub answered {status}: {}", clip(&body));
    let release: Value = serde_json::from_str(&body).context("read the root provider's GitHub release")?;
    release
        .get("tag_name")
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .context("the root provider's release names no tag")
}

/// What the phone and KernelSU's payloads say, read as the page opens.
pub fn status(info: &skyward_info::DeviceInfo) -> Result<KernelSuStatus, String> {
    let suffix = info.slot.map(Slot::suffix).unwrap_or("");
    let targets = ShownTargets::read(suffix);
    let kmis: Vec<KmiRow> = skyward_root::KMIS
        .iter()
        .map(|k| KmiRow {
            id: k.id.into(),
            android: k.android,
            kernel: k.kernel.into(),
            target: targets.of(k.target.name()).into(),
        })
        .collect();
    let default = skyward_root::default(info.android.as_deref(), info.kernel.as_deref().unwrap_or_default())
        .and_then(|k| kmis.iter().position(|row| row.id == k.id));
    let record = fs::read_to_string(Path::new(ROOT_DIR).join(KERNELSU_MANIFEST)).ok();
    let built_in = kernel_kernelsu();
    let installed = built_in
        || root_in_image(&KERNELSU_ENTRIES, info.slot)
            .unwrap_or_else(|| recorded_or_in_data(KERNELSU_MANIFEST, "/data/adb/ksu"));
    let has_backup = record.as_deref().is_some_and(backup_present);
    let backup_target = record.as_deref().and_then(recorded_target);
    let version = installed.then(read_version).flatten();
    let target = kmis.get(default.unwrap_or(0)).map(|k| k.target.as_str()).unwrap_or("boot").to_string();
    let boot = boot_kind(&target, suffix);
    let slots = if info.slot.is_some() {
        [Slot::A, Slot::B]
            .into_iter()
            .map(|slot| SlotRow {
                slot: slot.letter().to_string(),
                target: target.clone(),
                boot: boot_kind(&target, slot.suffix()),
            })
            .collect()
    } else {
        Vec::new()
    };
    let provider = installed_provider();
    let manager = record.as_ref().and_then(|text| field(text, "manager")).filter(|path| !path.is_empty());
    Ok(KernelSuStatus {
        installed,
        built_in,
        has_backup,
        boot,
        backup_target,
        version,
        unlocked: info.boot.unlocked.unwrap_or(false),
        slot: info.slot.map(|s| s.letter().to_string()),
        default,
        kmis,
        provider,
        manager,
        slots,
    })
}

/// What the boot image the phone starts from holds, as the image itself
/// says: KernelSU's LKM in its ramdisk, Magisk's, or neither.
fn boot_kind(target: &str, suffix: &str) -> Option<BootKind> {
    let path = Path::new(skyward_block::BY_NAME).join(format!("{target}{suffix}"));
    let bytes = fs::read(&path).ok()?;
    let state = skyward_ksu::inspect_image(&bytes).ok()?;
    Some(match state {
        skyward_ksu::BootState::Stock => BootKind::Stock,
        skyward_ksu::BootState::KernelSu { .. } => BootKind::KernelSu,
        skyward_ksu::BootState::Magisk => BootKind::Magisk,
    })
}

fn read_version() -> Option<String> {
    let direct = fs::read_to_string("/data/adb/ksu/version").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let semver = direct
        .or_else(|| program_version("/data/adb/ksud", "ksud "))
        .or_else(|| program_version("/data/adb/ksu/bin/ksud", "ksud "))
        .or_else(|| fs::read_to_string(Path::new(ROOT_DIR).join(KERNELSU_MANIFEST)).ok().and_then(|text| field(&text, "version")));
    let code = [
        "me.weishu.kernelsu",
        "me.yuki.fina",
        "com.sukisu.ultra",
        "com.resukisu.resukisu",
        "org.bakasu.bakasu",
    ]
    .iter()
    .find_map(|package| package_version_code(package));
    detailed(semver, code)
}

/// The known root manager installed in Android, by the package its manager
/// declares.
fn installed_provider() -> Option<String> {
    for provider in [Provider::KernelSu, Provider::FinaSu, Provider::SukiSu, Provider::BakaSu] {
        if provider.manager_packages().iter().any(|package| package_listed(package)) {
            return Some(provider.name().to_string());
        }
    }
    None
}

/// Whether Android's own package list names `package`.
fn package_listed(package: &str) -> bool {
    let Ok(text) = fs::read_to_string("/data/system/packages.list") else { return false };
    text.lines().any(|line| line.split_whitespace().next() == Some(package))
}

/// The manager's version code, as Android keeps it in `packages.list`, is
/// the five or six digit number the KernelSU and Magisk releases are known
/// by beside their dotted version.
fn package_version_code(package: &str) -> Option<String> {
    let text = fs::read_to_string("/data/system/packages.list").ok()?;
    let line = text.lines().find(|line| line.split_whitespace().next() == Some(package))?;
    let fields: Vec<&str> = line.split_whitespace().collect();
    fields.get(7).filter(|code| (5..=6).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_digit())).map(|code| (*code).to_string())
}

fn detailed(semver: Option<String>, code: Option<String>) -> Option<String> {
    match (semver, code) {
        (Some(semver), Some(code)) => Some(format!("{semver} ({code})")),
        (Some(semver), None) => Some(semver),
        (None, code) => code,
    }
}

fn program_version(path: &str, prefix: &str) -> Option<String> {
    let out = Command::new(path).arg("--version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text.lines().next()?.trim();
    Some(line.strip_prefix(prefix).unwrap_or(line).to_string())
}

/// What the phone and Magisk's APK say, read as the page opens.
pub fn magisk_status(info: &skyward_info::DeviceInfo) -> Result<MagiskStatus, String> {
    let suffix = info.slot.map(Slot::suffix).unwrap_or("");
    let target = magisk_target_name(suffix).to_string();
    let record = fs::read_to_string(Path::new(ROOT_DIR).join(MAGISK_MANIFEST)).ok();
    let installed = root_in_image(&MAGISK_ENTRIES, info.slot)
        .unwrap_or_else(|| recorded_or_in_data(MAGISK_MANIFEST, "/data/adb/magisk"));
    let has_backup = record.as_deref().is_some_and(backup_present);
    let backup_target = record.as_deref().and_then(recorded_target);
    let version = if installed {
        read_magisk_version().or_else(|| record.as_ref().and_then(|text| field(text, "version")))
    } else {
        None
    };
    Ok(MagiskStatus {
        installed,
        has_backup,
        backup_target,
        version,
        unlocked: info.boot.unlocked.unwrap_or(false),
        slot: info.slot.map(|s| s.letter().to_string()),
        target: target.to_string(),
    })
}

/// Which root manager is on the phone, as an install that writes boot has
/// to know it before patching the new slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstalledRoot {
    KernelSu,
    Magisk,
    APatch,
}

/// Whether APatch left its daemon and package state on the phone.
fn apatch_installed() -> bool {
    ["/data/adb/apd", "/data/adb/ap/bin/apd", "/data/adb/ap/package_config"]
        .iter()
        .any(|path| Path::new(path).is_file())
}

pub fn installed_root() -> Option<InstalledRoot> {
    let kernel_su = kernel_kernelsu()
        || root_in_image(&KERNELSU_ENTRIES, None)
            .unwrap_or_else(|| recorded_or_in_data(KERNELSU_MANIFEST, "/data/adb/ksu"));
    let magisk = root_in_image(&MAGISK_ENTRIES, None)
        .unwrap_or_else(|| recorded_or_in_data(MAGISK_MANIFEST, "/data/adb/magisk"));
    let apatch = apatch_installed();
    match (kernel_su, magisk, apatch) {
        (true, ..) => Some(InstalledRoot::KernelSu),
        (false, true, _) => Some(InstalledRoot::Magisk),
        (false, false, true) => Some(InstalledRoot::APatch),
        (false, false, false) => None,
    }
}

fn read_magisk_version() -> Option<String> {
    let semver = fs::read_to_string("/data/adb/magisk/util_functions.sh")
        .ok()
        .and_then(|text| field(&text, "MAGISK_VER"))
        .map(|version| version.trim_matches(|c| c == '\'' || c == '"').to_string())
        .or_else(|| program_version("/data/adb/magisk/magisk", ""))
        .or_else(|| program_version("/data/adb/magisk/magisk64", ""));
    detailed(semver, package_version_code("com.topjohnwu.magisk"))
}

/// The KernelSU KMI to patch with when the page has not chosen one: the
/// last one written, or the kernel's own default.
pub fn auto_kmi(info: &skyward_info::DeviceInfo) -> Option<String> {
    fs::read_to_string(Path::new(ROOT_DIR).join(KERNELSU_MANIFEST))
        .ok()
        .and_then(|text| field(&text, "kmi"))
        .filter(|id| skyward_root::find(id).is_some())
        .or_else(|| skyward_root::default(info.android.as_deref(), info.kernel.as_deref().unwrap_or_default()).map(|k| k.id.to_string()))
}

/// The module the last install wrote, when it was one the user chose:
/// auto-patching the same kernel needs the same module, and one that has
/// gone missing is a reason not to patch, not to fall back to another.
pub fn auto_module() -> Result<Option<String>, String> {
    let Ok(text) = fs::read_to_string(Path::new(ROOT_DIR).join(KERNELSU_MANIFEST)) else { return Ok(None) };
    match field(&text, "module").as_deref() {
        None | Some("builtin") => Ok(None),
        Some(path) if Path::new(path).is_file() => Ok(Some(path.to_string())),
        Some(path) => Err(format!("the KernelSU module {path} is gone")),
    }
}

fn field(text: &str, name: &str) -> Option<String> {
    let key = format!("{name}=");
    text.lines().find_map(|line| line.trim().strip_prefix(&key).map(|v| v.trim().to_string()))
}

/// The start of a server's answer, for a sentence that says what went
/// wrong without filling the page with it.
fn clip(text: &str) -> String {
    let start: String = text.chars().take(200).collect();
    match start.len() == text.len() {
        true => start,
        false => format!("{start}…"),
    }
}

/// Whether the record's backup is still where it was written, and was
/// taken from a stock image.
fn backup_present(text: &str) -> bool {
    field(text, "stock").as_deref() != Some("0") && field(text, "backup").is_some_and(|path| Path::new(&path).is_file())
}

/// The backup a record for this target and slot still holds, whole.
fn usable_backup(record: Option<&str>, target: &str, suffix: &str) -> Option<(PathBuf, String)> {
    let text = record?;
    if field(text, "target").as_deref() != Some(target) || field(text, "slot").as_deref() != Some(suffix) {
        return None;
    }
    if field(text, "stock").as_deref() == Some("0") {
        return None;
    }
    let backup = PathBuf::from(field(text, "backup")?);
    if !backup.is_file() {
        return None;
    }
    let sum = sha256(&backup).ok()?;
    if let Some(want) = field(text, "sha256")
        && want != sum
    {
        return None;
    }
    Some((backup, sum))
}

/// The partition a record's backup came from, as the restore row names it.
fn recorded_target(text: &str) -> Option<String> {
    let target = field(text, "target")?;
    Some(format!("{target}{}", field(text, "slot").unwrap_or_default()))
}

struct Payload {
    module: Vec<u8>,
    /// KernelSU's bootstrapper: `ksud`, or the standalone `ksuinit` that a
    /// release such as FinaSU ships in its place.
    ksud: Vec<u8>,
    /// Whether the bytes in `ksud` are `ksuinit` rather than `ksud`.
    ksuinit: bool,
    /// The manager's APK, where one was fetched; the built-in payloads do
    /// not carry it, so it is taken from storage instead.
    manager: Option<Vec<u8>>,
    /// The APK's own name, as the release wrote it: FinaSU's manager is
    /// `FinaSU_..._release.apk`, not KernelSU's.
    manager_name: Option<String>,
    version: String,
}

impl Payload {
    fn embedded_for(kmi: &skyward_root::Kmi) -> Payload {
        Payload {
            module: kmi.module.to_vec(),
            ksud: skyward_root::ksud().to_vec(),
            ksuinit: false,
            manager: None,
            manager_name: None,
            version: skyward_root::VERSION.to_string(),
        }
    }
}

/// What a root provider is, as the channel its KMI is taken from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Provider {
    KernelSu,
    FinaSu,
    SukiSu,
    BakaSu,
}

impl Provider {
    fn for_channel(channel: usize) -> Provider {
        match channel {
            1 => Provider::FinaSu,
            2 => Provider::SukiSu,
            3 => Provider::BakaSu,
            _ => Provider::KernelSu,
        }
    }

    fn api(self) -> &'static str {
        match self {
            Provider::KernelSu => "https://api.github.com/repos/tiann/KernelSU/releases/latest",
            Provider::FinaSu => "https://api.github.com/repos/LyraVoid/FinaSU/releases/latest",
            Provider::SukiSu => "https://api.github.com/repos/SukiSU-Ultra/SukiSU-Ultra/releases/latest",
            Provider::BakaSu => "https://api.github.com/repos/Baka-SU/BakaSU/releases/latest",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Provider::KernelSu => "KernelSU",
            Provider::FinaSu => "FinaSU",
            Provider::SukiSu => "SukiSU Ultra",
            Provider::BakaSu => "BakaSU",
        }
    }

    fn manager_packages(self) -> &'static [&'static str] {
        match self {
            Provider::KernelSu => &["me.weishu.kernelsu"],
            Provider::FinaSu => &["me.yuki.fina"],
            Provider::SukiSu => &["com.sukisu.ultra"],
            Provider::BakaSu => &["com.resukisu.resukisu", "org.bakasu.bakasu"],
        }
    }

    fn manager_asset(self, name: &str) -> bool {
        let n = name.to_ascii_lowercase();
        n.ends_with(".apk")
            && !n.contains("spoof")
            && match self {
                Provider::KernelSu => n.contains("kernelsu") && n.ends_with("-release.apk"),
                Provider::FinaSu => n.contains("finasu") && n.ends_with("-release.apk") && !n.contains("bundle"),
                Provider::SukiSu => n.contains("sukisu") && n.contains("arm64-v8a") && n.ends_with("-release.apk"),
                Provider::BakaSu => n.contains("bakasu") && n.contains("arm64-v8a") && n.ends_with("-release.apk") && !n.contains("wear"),
            }
    }

    fn module_asset(self, name: &str, kmi_id: &str) -> bool {
        let n = name.to_ascii_lowercase();
        if n.contains("susfs") || n.contains("guard") {
            return false;
        }
        match self {
            Provider::KernelSu | Provider::SukiSu => n == format!("lkm-aarch64-{kmi_id}_kernelsu.ko"),
            Provider::FinaSu => n == format!("aarch64_{kmi_id}_kernelsu.ko") || n == format!("finasu-aarch64_{kmi_id}_kernelsu.ko"),
            Provider::BakaSu => false,
        }
    }
}

/// The LKM and bootstrapper BakaSU's release does not ship; AERA carries
/// them in its own tree. Their SHA-256 is pinned here.
const BAKASU_KSUD: &str = "https://raw.githubusercontent.com/yjysy2004/Ace6-AERA/a4e6355/assets/bakasu/ksud-baka";
const BAKASU_KSUD_SHA: &str = "88ffcabbc2528570300c3eda258910d29c55e2e1f940760be119105c602695a9";
const BAKASU_LKM: &str = "https://raw.githubusercontent.com/yjysy2004/Ace6-AERA/a4e6355/assets/bakasu/android15-6.6_kernelsu.ko";
const BAKASU_LKM_SHA: &str = "f38a6d67bb11b3edfdde6dd98c3f76f2d872a6bcaf7d453be8336069c4a2c408";

fn download_latest(kmi_id: &str, servers: Servers, channel: usize, stage: &dyn Fn(KernelSuStage)) -> Result<Payload> {
    stage(KernelSuStage::Preparing);
    let provider = Provider::for_channel(channel);
    let latest = provider.api();
    let agent = http::agent(servers);
    let mut response = agent
        .get(latest)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .header("User-Agent", format!("Skyward/{}", skyward_info::VERSION))
        .call()
        .with_context(|| format!("ask {latest}"))?;
    let status = response.status();
    let body = response.body_mut().read_to_string().with_context(|| format!("read the answer of {latest}"))?;
    ensure!(status.is_success(), "GitHub answered {status}: {}", clip(&body));
    let release: Value = serde_json::from_str(&body).context("read the root provider's GitHub release")?;
    let tag = release.get("tag_name").and_then(Value::as_str).context("the root provider's release names no tag")?.to_string();
    let assets = release.get("assets").and_then(Value::as_array).context("the root provider's release names no assets")?;
    let manager = assets
        .iter()
        .find(|a| a.get("name").and_then(Value::as_str).is_some_and(|name| provider.manager_asset(name)))
        .with_context(|| format!("the {} release names no manager APK for this phone", provider.name()))?;
    let manager_name = manager.get("name").and_then(Value::as_str).map(ToOwned::to_owned);
    let manager = fetch(&agent, manager, stage).with_context(|| format!("download {}'s manager", provider.name()))?;
    if provider == Provider::BakaSu {
        ensure!(kmi_id == "android15-6.6", "BakaSU has no module for KMI {kmi_id}");
        let ksud = fetch_url(&agent, BAKASU_KSUD, "BakaSU's ksud", Some(BAKASU_KSUD_SHA), stage)?;
        let module = fetch_url(&agent, BAKASU_LKM, "BakaSU's module", Some(BAKASU_LKM_SHA), stage)?;
        return Ok(Payload { module, ksud, ksuinit: false, manager: Some(manager), manager_name, version: tag });
    }
    let named = |name: &str| assets.iter().find(|a| a.get("name").and_then(Value::as_str) == Some(name));
    let (patcher, ksuinit) = match provider {
        Provider::FinaSu => (
            named("ksuinit-aarch64")
                .or_else(|| named("aarch64_ksuinit"))
                .context("the FinaSU release names no aarch64 ksuinit")?,
            true,
        ),
        Provider::KernelSu | Provider::SukiSu => match named("ksud-aarch64-linux-android")
            .or_else(|| named("ksud-aarch64-unknown-linux-musl"))
        {
            Some(asset) => (asset, false),
            None => (
                named("ksuinit-aarch64")
                    .or_else(|| named("aarch64_ksuinit"))
                    .with_context(|| format!("the {} release names no aarch64 ksud or ksuinit", provider.name()))?,
                true,
            ),
        },
        Provider::BakaSu => unreachable!(),
    };
    let ko = assets
        .iter()
        .find(|a| a.get("name").and_then(Value::as_str).is_some_and(|name| provider.module_asset(name, kmi_id)))
        .with_context(|| format!("the {} release has no {kmi_id} LKM", provider.name()))?;
    let ksud = fetch(&agent, patcher, stage).with_context(|| format!("download {}'s bootstrapper", provider.name()))?;
    let module = fetch(&agent, ko, stage).with_context(|| format!("download {}'s module", provider.name()))?;
    Ok(Payload { module, ksud, ksuinit, manager: Some(manager), manager_name, version: tag })
}

/// Fetch one file from a fixed address, checking it against a SHA-256 when
/// one is known.
fn fetch_url(agent: &ureq::Agent, url: &str, name: &str, want_sha: Option<&str>, stage: &dyn Fn(KernelSuStage)) -> Result<Vec<u8>> {
    stage(KernelSuStage::Preparing);
    let mut response = agent
        .get(url)
        .header("Accept", "application/octet-stream")
        .header("User-Agent", format!("Skyward/{}", skyward_info::VERSION))
        .call()
        .with_context(|| format!("download {name}"))?;
    let status = response.status();
    ensure!(status.is_success(), "downloading {name} answered {status}");
    let mut bytes = Vec::new();
    response.body_mut().with_config().limit(u64::MAX).reader().read_to_end(&mut bytes).with_context(|| format!("read {name}"))?;
    if let Some(want) = want_sha {
        let got = hex::encode(Sha256::digest(&bytes));
        ensure!(got == want, "{name} does not match its SHA-256");
    }
    Ok(bytes)
}

fn fetch(agent: &ureq::Agent, asset: &Value, stage: &dyn Fn(KernelSuStage)) -> Result<Vec<u8>> {
    let url = asset.get("browser_download_url").and_then(Value::as_str).context("the asset names no address")?;
    let name = asset.get("name").and_then(Value::as_str).unwrap_or(url);
    stage(KernelSuStage::Preparing);
    let mut response = agent
        .get(url)
        .header("Accept", "application/octet-stream")
        .header("User-Agent", format!("Skyward/{}", skyward_info::VERSION))
        .call()
        .with_context(|| format!("download {name}"))?;
    let status = response.status();
    ensure!(status.is_success(), "downloading {name} answered {status}");
    let mut bytes = Vec::new();
    response.body_mut().with_config().limit(u64::MAX).reader().read_to_end(&mut bytes).with_context(|| format!("read {name}"))?;
    if let Some(digest) = asset.get("digest").and_then(Value::as_str)
        && let Some(want) = digest.strip_prefix("sha256:")
    {
        let got = hex::encode(Sha256::digest(&bytes));
        ensure!(got == want, "{name} does not match its SHA-256");
    }
    Ok(bytes)
}

/// The manager APK the user put in storage, beside the record or in the
/// downloads folder: the release does not carry it.
fn manager_apk(name: &str) -> Option<Vec<u8>> {
    let root = Path::new(skyward_crypto::data::SDCARD);
    for path in [root.join("Skyward").join(name), root.join("Download/Skyward").join(name), root.join("Download").join(name)] {
        if let Ok(bytes) = fs::read(&path)
            && bytes.starts_with(b"PK")
        {
            return Some(bytes);
        }
    }
    None
}

fn install(kmi_id: &str, slot: Option<Slot>, module: Option<&str>, stage: &dyn Fn(KernelSuStage)) -> KernelSuEnd {
    install_inner(kmi_id, slot, module, stage).unwrap_or_else(|e| KernelSuEnd::Failed(format!("{e:#}")))
}

fn install_inner(kmi_id: &str, slot: Option<Slot>, module: Option<&str>, stage: &dyn Fn(KernelSuStage)) -> Result<KernelSuEnd> {
    ensure!(
        !(writes_current_slot(slot)? && kernel_kernelsu()),
        "this kernel already carries KernelSU built in; writing another into its boot image would put two of them on it. Only the manager APK is needed."
    );
    let kmi = skyward_root::find(kmi_id).with_context(|| format!("KernelSU has no KMI {kmi_id}"))?;
    let payload = Payload::embedded_for(kmi);
    install_with_payload(kmi, payload, slot, module, stage)
}

/// Whether the kernel running the recovery carries KernelSU itself, as a
/// phone whose kernel was built with it does. Patching a boot image beside
/// one would leave two KernelSUs to patch the same calls at the next start.
fn kernel_kernelsu() -> bool {
    if Path::new("/sys/module/kernelsu").exists() || Path::new("/sys/kernel/ksu").exists() {
        return true;
    }
    fs::read_to_string("/proc/kallsyms").is_ok_and(|symbols| symbols.contains("kernelsu"))
}

/// Whether writing `slot` would write the boot image the kernel running
/// the recovery came from, the one whose built-in KernelSU is known. A
/// slot the install wrote for the next start carries a kernel this
/// recovery has not run, so what it holds is not known here.
fn writes_current_slot(slot: Option<Slot>) -> Result<bool> {
    let Some(current) = skyward_vab::current_slot()? else { return Ok(true) };
    Ok(slot.is_none_or(|slot| slot == current))
}

#[allow(clippy::too_many_arguments)]
fn install_latest(
    kmi_id: &str,
    slot: Option<Slot>,
    servers: Servers,
    channel: usize,
    module: Option<&str>,
    stage: &dyn Fn(KernelSuStage),
    fetched: &dyn Fn(String),
    fallback: &dyn Fn(String),
) -> KernelSuEnd {
    let run = || -> Result<KernelSuEnd> {
        let kmi = skyward_root::find(kmi_id).with_context(|| format!("KernelSU has no KMI {kmi_id}"))?;
        let payload = match download_latest(kmi_id, servers, channel, stage) {
            Ok(payload) => {
                fetched(payload.version.clone());
                payload
            }
            Err(e) => {
                let why = format!("{e:#}");
                if channel != 0 {
                    return Err(e.context(format!("fetch the {} release", Provider::for_channel(channel).name())));
                }
                let _ = skyward_sys::kmsg(&format!("the latest KernelSU was not fetched, using the built-in one: {why}"));
                fallback(why);
                Payload { version: skyward_root::VERSION.to_string(), ..Payload::embedded_for(kmi) }
            }
        };
        install_with_payload(kmi, payload, slot, module, stage)
    };
    run().unwrap_or_else(|e| KernelSuEnd::Failed(format!("{e:#}")))
}

fn install_with_payload(
    kmi: &skyward_root::Kmi,
    mut payload: Payload,
    slot: Option<Slot>,
    module: Option<&str>,
    stage: &dyn Fn(KernelSuStage),
) -> Result<KernelSuEnd> {
    ensure!(
        !matches!(installed_root(), Some(InstalledRoot::Magisk | InstalledRoot::APatch)),
        "Magisk or APatch is installed; restore its boot image before installing KernelSU"
    );
    ensure!(Path::new(skyward_crypto::data::SDCARD).is_dir(), "internal storage is not open");
    if let Some(path) = module {
        let bytes = fs::read(path).with_context(|| format!("read the KernelSU module {path}"))?;
        ensure!(
            bytes.len() > 20
                && bytes.starts_with(b"\x7fELF")
                && bytes[4] == 2
                && bytes[5] == 1
                && u16::from_le_bytes([bytes[18], bytes[19]]) == 183,
            "{path} is not an aarch64 kernel module"
        );
        payload.module = bytes;
    }
    stage(KernelSuStage::Preparing);
    let suffix = suffix_of(slot)?;
    let (target, partition) = target_partition(kmi, suffix)?;
    let partition_size = skyward_block::size_bytes(&partition)?;
    fs::create_dir_all(ROOT_DIR).context("make the KernelSU backup folder")?;
    fs::remove_dir_all(KERNELSU_WORK).ok();
    fs::create_dir_all(KERNELSU_WORK).context("make the temporary KernelSU folder")?;
    stage(KernelSuStage::BackingUp);
    let (backup, sum, stock) = stock_backup(&Path::new(ROOT_DIR).join(KERNELSU_MANIFEST), &partition, target, suffix, "stock", kernelsu_patched)?;
    let patched = Path::new(KERNELSU_WORK).join("patched.img");
    stage(KernelSuStage::Patching);
    if payload.ksuinit {
        // A release with no `ksud` (FinaSU) gives `ksuinit` itself: the LKM
        // and it go into the stock ramdisk here, and the image is written
        // the same way.
        let stock = fs::read(&backup).with_context(|| format!("read {}", backup.display()))?;
        let sha1 = skyward_ksu::sha1_hex(&stock);
        let image = skyward_ksu::patch_lkm(&stock, &payload.ksud, &payload.module, Some(&sha1))
            .context("patch the boot image with KernelSU's LKM")?;
        // The LKM travels inside the boot image: say so, as FinaSU's own
        // boot image patcher does.
        let image = with_ksu_config(&image, b"bundled=1")?;
        fs::write(&patched, &image).context("write the patched boot image")?;
    } else {
        let ksud = Path::new(KERNELSU_WORK).join("ksud");
        write_asset(&ksud, &payload.ksud)?;
        let ko = Path::new(KERNELSU_WORK).join(format!("{}.ko", kmi.id));
        write_asset(&ko, &payload.module)?;
        let out = Command::new(&ksud)
            .arg("boot-patch")
            .arg("-b")
            .arg(&partition)
            .arg("-m")
            .arg(&ko)
            .arg("-o")
            .arg(KERNELSU_WORK)
            .arg("--out-name")
            .arg("patched.img")
            .arg("--kmi")
            .arg(kmi.id)
            .output()
            .context("run KernelSU's ksud")?;
        ensure!(
            out.status.success(),
            "ksud failed: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }
    stage(KernelSuStage::Checking);
    let len = fs::metadata(&patched).with_context(|| format!("read {}", patched.display()))?.len();
    ensure!(len <= partition_size, "the patched image is {len} bytes; {partition:?} holds {partition_size}");
    let mut file = File::open(&patched).with_context(|| format!("open {}", patched.display()))?;
    let image = skyward_install::image::open(&mut file, len).context("read the patched boot image")?;
    ensure!(matches!(image.kind, ImageKind::Boot { .. }), "the patch did not make a boot image");
    let manager_name = payload.manager_name.take().unwrap_or_else(|| skyward_root::MANAGER_NAME.to_string());
    let manager_bytes = payload.manager.take().or_else(|| manager_apk(skyward_root::MANAGER_NAME));
    let manager = match manager_bytes {
        Some(bytes) => {
            let manager_dir = Path::new(skyward_crypto::data::SDCARD).join("Download/Skyward");
            fs::create_dir_all(&manager_dir).context("make the folder for the KernelSU manager")?;
            let path = manager_dir.join(&manager_name);
            write_file(&path, &bytes, 0o644)?;
            path.display().to_string()
        }
        None => String::new(),
    };
    stage(KernelSuStage::Writing);
    let start = Instant::now();
    let mut last = Instant::now();
    skyward_install::image::flash(&mut file, len, std::slice::from_ref(&partition), &mut |_, _| {
        if last.elapsed() >= Duration::from_millis(200) {
            last = Instant::now();
            stage(KernelSuStage::Writing);
        }
    })
    .with_context(|| format!("write {}", partition.display()))?;
    let manifest = format!(
        "version={}\nmodule={}\nkmi={}\ntarget={}\nslot={}\nbackup={}\nmanager={}\nsha256={}\nstock={}\nwritten={}\n",
        payload.version,
        module.unwrap_or("builtin"),
        kmi.id,
        target,
        suffix,
        backup.display(),
        manager,
        sum,
        u8::from(stock),
        start.elapsed().as_secs()
    );
    fs::write(Path::new(ROOT_DIR).join(KERNELSU_MANIFEST), manifest).context("write the KernelSU record")?;
    fs::remove_dir_all(KERNELSU_WORK).ok();
    Ok(KernelSuEnd::Installed { target: format!("{target}{suffix}"), backup: backup.display().to_string(), manager })
}

/// Add `ksu_config` to a freshly patched image, its flags space-separated
/// as KernelSU's boot patcher writes them.
fn with_ksu_config(image_bytes: &[u8], flags: &[u8]) -> Result<Vec<u8>> {
    let mut image = skyward_bootimg::BootImage::parse(image_bytes).context("parse the patched boot image")?;
    let (mut rd, fmt) = skyward_bootimg::Ramdisk::decode_with_format(&image.ramdisk).context("decode the patched ramdisk")?;
    let data = match rd.find("ksu_config") {
        Some(entry) => {
            let mut data = entry.data.clone();
            if !data.is_empty() {
                data.push(b' ');
            }
            data.extend_from_slice(flags);
            data
        }
        None => flags.to_vec(),
    };
    rd.put("ksu_config", 0o644, data).context("write ksu_config")?;
    image.ramdisk = rd.encode_in_process(fmt).context("repack the patched ramdisk")?;
    image.to_bytes()
}

/// Take KernelSU's LKM out of the boot image the phone starts from, and
/// nothing else: the stock image the manager kept stays untouched.
fn unpatch_image(stage: &dyn Fn(KernelSuStage)) -> Result<KernelSuEnd> {
    let suffix = skyward_vab::current_slot()?.map(|slot| slot.suffix().to_string()).unwrap_or_default();
    for name in ["init_boot", "boot"] {
        let partition = Path::new(skyward_block::BY_NAME).join(format!("{name}{suffix}"));
        let Ok(raw) = fs::read(&partition) else { continue };
        if !matches!(skyward_ksu::inspect_image(&raw)?, skyward_ksu::BootState::KernelSu { .. }) {
            continue;
        }
        stage(KernelSuStage::Patching);
        let unpatch = skyward_ksu::unpatch_lkm(&raw)?;
        stage(KernelSuStage::Writing);
        let tmp = Path::new(MAGISK_WORK).join("unpatched.img");
        fs::create_dir_all(MAGISK_WORK).context("make the temporary KernelSU folder")?;
        fs::write(&tmp, &unpatch).context("write the unpatched boot image")?;
        let len = unpatch.len() as u64;
        let mut file = File::open(&tmp)?;
        skyward_install::image::flash(&mut file, len, std::slice::from_ref(&partition), &mut |_, _| {})
            .with_context(|| format!("write {}", partition.display()))?;
        stage(KernelSuStage::Checking);
        return Ok(KernelSuEnd::Restored { target: format!("{name}{suffix}") });
    }
    bail!("no boot image with KernelSU's LKM was found to unpatch")
}

fn restore(stage: &dyn Fn(KernelSuStage)) -> KernelSuEnd {
    restore_inner(stage).unwrap_or_else(|e| KernelSuEnd::Failed(format!("{e:#}")))
}

fn restore_inner(stage: &dyn Fn(KernelSuStage)) -> Result<KernelSuEnd> {
    // A KernelSU the manager installed leaves no stock image of ours beside
    // it: the LKM is taken out of the boot image itself then.
    let record = fs::read_to_string(Path::new(ROOT_DIR).join(KERNELSU_MANIFEST)).ok();
    let kept = record.as_deref().and_then(|text| field(text, "backup")).map(PathBuf::from).filter(|path| path.is_file());
    if kept.is_none() {
        return unpatch_image(stage);
    }
    let text = record.context("no KernelSU backup record")?;
    ensure!(field(&text, "stock").as_deref() != Some("0"), "the KernelSU record's backup is not a stock image");
    let target = field(&text, "target").context("the KernelSU record names no target")?;
    let slot = field(&text, "slot").unwrap_or_default();
    let backup = PathBuf::from(field(&text, "backup").context("the KernelSU record names no backup")?);
    ensure!(backup.is_file(), "the KernelSU backup {} is gone", backup.display());
    if let Some(want) = field(&text, "sha256") {
        let got = sha256(&backup)?;
        ensure!(got == want, "the KernelSU backup does not read back as it was written");
    }
    stage(KernelSuStage::Writing);
    let partition = Path::new(skyward_block::BY_NAME).join(format!("{target}{slot}"));
    let len = fs::metadata(&backup)?.len();
    let mut file = File::open(&backup)?;
    skyward_install::image::flash(&mut file, len, std::slice::from_ref(&partition), &mut |_, _| {})
        .with_context(|| format!("write {}", partition.display()))?;
    let mut text = text;
    if field(&text, "restored").is_none() {
        text.push_str("restored=1\n");
    }
    fs::write(Path::new(ROOT_DIR).join(KERNELSU_MANIFEST), text).context("record the restored boot image")?;
    Ok(KernelSuEnd::Restored { target: format!("{target}{slot}") })
}

fn install_magisk(slot: Option<Slot>, stage: &dyn Fn(KernelSuStage)) -> KernelSuEnd {
    install_magisk_inner(slot, stage).unwrap_or_else(|e| KernelSuEnd::Failed(format!("{e:#}")))
}

fn install_magisk_inner(slot: Option<Slot>, stage: &dyn Fn(KernelSuStage)) -> Result<KernelSuEnd> {
    ensure!(
        !(writes_current_slot(slot)? && kernel_kernelsu()),
        "this kernel already carries KernelSU built in; Magisk beside it would put two roots on the same calls."
    );
    ensure!(
        !matches!(installed_root(), Some(InstalledRoot::KernelSu | InstalledRoot::APatch)),
        "KernelSU or APatch is installed; restore its boot image before installing Magisk"
    );
    ensure!(Path::new(skyward_crypto::data::SDCARD).is_dir(), "internal storage is not open");
    stage(KernelSuStage::Preparing);
    let suffix = suffix_of(slot)?;
    let (target, partition) = magisk_target(suffix)?;
    let partition_size = skyward_block::size_bytes(&partition)?;
    fs::create_dir_all(ROOT_DIR).context("make the Magisk backup folder")?;
    fs::remove_dir_all(MAGISK_WORK).ok();
    fs::create_dir_all(MAGISK_WORK).context("make the temporary Magisk folder")?;
    stage(KernelSuStage::BackingUp);
    let (backup, sum, stock) = stock_backup(&Path::new(ROOT_DIR).join(MAGISK_MANIFEST), &partition, target, suffix, "magisk-stock", magisk_patched)?;
    let apk_bytes = manager_apk(skyward_root::MAGISK_MANAGER_NAME)
        .context("Magisk's APK is not in storage; put it at /sdcard/Skyward/Magisk.apk")?;
    let mut zip = zip::ZipArchive::new(Cursor::new(&apk_bytes)).context("read Magisk's APK")?;
    for (entry, name, mode) in [
        ("lib/arm64-v8a/libmagiskboot.so", "magiskboot", 0o755),
        ("lib/arm64-v8a/libmagisk.so", "magisk", 0o755),
        ("lib/arm64-v8a/libmagiskinit.so", "magiskinit", 0o755),
        ("lib/arm64-v8a/libinit-ld.so", "init-ld", 0o755),
        ("assets/boot_patch.sh", "boot_patch.sh", 0o755),
        ("assets/util_functions.sh", "util_functions.sh", 0o755),
    ] {
        extract(&mut zip, entry, &Path::new(MAGISK_WORK).join(name), mode)
            .with_context(|| format!("take {entry} out of Magisk's APK"))?;
    }
    let magisk = Path::new(MAGISK_WORK).join("magisk");
    let preinit = Command::new(&magisk)
        .arg("--preinit-device")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    let patched = Path::new(MAGISK_WORK).join("new-boot.img");
    stage(KernelSuStage::Patching);
    let out = Command::new("/system/bin/sh")
        .arg("boot_patch.sh")
        .arg(&partition)
        .current_dir(MAGISK_WORK)
        .env("BOOTMODE", "true")
        .env("OUTFD", "1")
        .env("PATH", format!("{}:/system/bin:/system/xbin", MAGISK_WORK))
        .env("PREINITDEVICE", &preinit)
        .output()
        .context("run Magisk's boot_patch.sh")?;
    ensure!(
        out.status.success(),
        "Magisk's boot patch failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    stage(KernelSuStage::Checking);
    let len = fs::metadata(&patched).with_context(|| format!("read {}", patched.display()))?.len();
    ensure!(len <= partition_size, "the patched image is {len} bytes; {partition:?} holds {partition_size}");
    let mut file = File::open(&patched).with_context(|| format!("open {}", patched.display()))?;
    let image = skyward_install::image::open(&mut file, len).context("read the patched boot image")?;
    ensure!(matches!(image.kind, ImageKind::Boot { .. }), "the patch did not make a boot image");
    let manager_dir = Path::new(skyward_crypto::data::SDCARD).join("Download/Skyward");
    fs::create_dir_all(&manager_dir).context("make the folder for the Magisk manager")?;
    let manager = manager_dir.join(skyward_root::MAGISK_MANAGER_NAME);
    write_file(&manager, &apk_bytes, 0o644)?;
    stage(KernelSuStage::Writing);
    let start = Instant::now();
    let mut last = Instant::now();
    skyward_install::image::flash(&mut file, len, std::slice::from_ref(&partition), &mut |_, _| {
        if last.elapsed() >= Duration::from_millis(200) {
            last = Instant::now();
            stage(KernelSuStage::Writing);
        }
    })
    .with_context(|| format!("write {}", partition.display()))?;
    let manifest = format!(
        "version={}\ntarget={}\nslot={}\nbackup={}\nmanager={}\nsha256={}\nstock={}\nwritten={}\n",
        skyward_root::MAGISK_VERSION,
        target,
        suffix,
        backup.display(),
        manager.display(),
        sum,
        u8::from(stock),
        start.elapsed().as_secs()
    );
    fs::write(Path::new(ROOT_DIR).join(MAGISK_MANIFEST), manifest).context("write the Magisk record")?;
    fs::remove_dir_all(MAGISK_WORK).ok();
    Ok(KernelSuEnd::Installed {
        target: format!("{target}{suffix}"),
        backup: backup.display().to_string(),
        manager: manager.display().to_string(),
    })
}

fn restore_magisk(stage: &dyn Fn(KernelSuStage)) -> KernelSuEnd {
    restore_magisk_inner(stage).unwrap_or_else(|e| KernelSuEnd::Failed(format!("{e:#}")))
}

fn restore_magisk_inner(stage: &dyn Fn(KernelSuStage)) -> Result<KernelSuEnd> {
    let text = fs::read_to_string(Path::new(ROOT_DIR).join(MAGISK_MANIFEST)).context("no Magisk backup record")?;
    ensure!(field(&text, "stock").as_deref() != Some("0"), "the Magisk record's backup is not a stock image");
    let target = field(&text, "target").context("the Magisk record names no target")?;
    let slot = field(&text, "slot").unwrap_or_default();
    let backup = PathBuf::from(field(&text, "backup").context("the Magisk record names no backup")?);
    ensure!(backup.is_file(), "the Magisk backup {} is gone", backup.display());
    if let Some(want) = field(&text, "sha256") {
        let got = sha256(&backup)?;
        ensure!(got == want, "the Magisk backup does not read back as it was written");
    }
    stage(KernelSuStage::Writing);
    let partition = Path::new(skyward_block::BY_NAME).join(format!("{target}{slot}"));
    let len = fs::metadata(&backup)?.len();
    let mut file = File::open(&backup)?;
    skyward_install::image::flash(&mut file, len, std::slice::from_ref(&partition), &mut |_, _| {})
        .with_context(|| format!("write {}", partition.display()))?;
    let mut text = text;
    if field(&text, "restored").is_none() {
        text.push_str("restored=1\n");
    }
    fs::write(Path::new(ROOT_DIR).join(MAGISK_MANIFEST), text).context("record the restored boot image")?;
    Ok(KernelSuEnd::Restored { target: format!("{target}{slot}") })
}

fn magisk_target(suffix: &str) -> Result<(&'static str, PathBuf)> {
    magisk_partition(suffix).with_context(|| format!("neither init_boot nor boot is here for slot {suffix:?}"))
}

fn magisk_target_name(suffix: &str) -> &'static str {
    magisk_partition(suffix).map_or("boot", |(name, _)| name)
}

/// Magisk patches the ramdisk, so it goes where this build put one:
/// init_boot on the phones that moved it there, boot on the ones that did
/// not.
fn magisk_partition(suffix: &str) -> Option<(&'static str, PathBuf)> {
    let init_boot = Path::new(skyward_block::BY_NAME).join(format!("init_boot{suffix}"));
    let boot = Path::new(skyward_block::BY_NAME).join(format!("boot{suffix}"));
    if init_boot.exists() && (has_ramdisk(&init_boot).unwrap_or(false) || !boot.exists()) {
        return Some(("init_boot", init_boot));
    }
    if boot.exists() {
        return Some(("boot", boot));
    }
    init_boot.exists().then_some(("init_boot", init_boot))
}

fn suffix_of(slot: Option<Slot>) -> Result<&'static str> {
    match slot {
        Some(slot) => Ok(slot.suffix()),
        None => Ok(skyward_vab::current_slot()?.map(Slot::suffix).unwrap_or("")),
    }
}

fn target_partition(kmi: &skyward_root::Kmi, suffix: &str) -> Result<(&'static str, PathBuf)> {
    let preferred = target_for(kmi, suffix);
    let first = Path::new(skyward_block::BY_NAME).join(format!("{preferred}{suffix}"));
    let other = match preferred {
        "boot" => "init_boot",
        _ => "boot",
    };
    let second = Path::new(skyward_block::BY_NAME).join(format!("{other}{suffix}"));
    if first.exists() {
        // The kernel version picks the partition to offer, but a build that
        // put its ramdisk in the other one is the phone's own layout to say.
        if second.exists() && !has_ramdisk(&first)? && has_ramdisk(&second)? {
            return Ok((other, second));
        }
        return Ok((preferred, first));
    }
    ensure!(second.exists(), "neither {preferred} nor {other} is here for slot {suffix:?}");
    Ok((other, second))
}

/// The partition a KMI's module goes into on this phone: the one its kernel
/// version asks for, or the other where this build has only that.
fn target_for(kmi: &skyward_root::Kmi, suffix: &str) -> &'static str {
    let preferred = kmi.target.name();
    if Path::new(skyward_block::BY_NAME).join(format!("{preferred}{suffix}")).exists() {
        return preferred;
    }
    match preferred {
        "boot" => "init_boot",
        _ => "boot",
    }
}

/// What the KMI page and install write: the partition each KMI's module
/// goes into, read once for the slot, as [`target_partition`] chooses it.
struct ShownTargets {
    boot: &'static str,
    init_boot: &'static str,
}

impl ShownTargets {
    fn read(suffix: &str) -> ShownTargets {
        let boot = Path::new(skyward_block::BY_NAME).join(format!("boot{suffix}"));
        let init_boot = Path::new(skyward_block::BY_NAME).join(format!("init_boot{suffix}"));
        let ramdisk = |path: &Path| path.exists() && has_ramdisk(path).unwrap_or(false);
        let pick = |preferred: &'static str| -> &'static str {
            let (first, first_path, second, second_path) = match preferred {
                "boot" => ("boot", &boot, "init_boot", &init_boot),
                _ => ("init_boot", &init_boot, "boot", &boot),
            };
            if first_path.exists() {
                if second_path.exists() && !ramdisk(first_path) && ramdisk(second_path) {
                    return second;
                }
                return first;
            }
            if second_path.exists() { second } else { first }
        };
        ShownTargets { boot: pick("boot"), init_boot: pick("init_boot") }
    }

    fn of(&self, preferred: &str) -> &'static str {
        match preferred {
            "boot" => self.boot,
            _ => self.init_boot,
        }
    }
}

/// Whether a boot image carries the ramdisk KernelSU has to patch. A 5.10
/// phone built with init_boot keeps only the kernel in boot.
fn has_ramdisk(path: &Path) -> Result<bool> {
    let mut file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut head = vec![0u8; 4096];
    let n = file.read(&mut head).with_context(|| format!("read {}", path.display()))?;
    head.truncate(n);
    if !head.starts_with(b"ANDROID!") {
        return Ok(false);
    }
    Ok(matches!(skyward_install::image::detect(&mut file, &head)?, ImageKind::Boot { ramdisk, .. } if ramdisk != Ramdisk::None))
}

/// The stock image a restore writes back: the record's own backup where the
/// partition already carries the manager, as that backup is the stock image
/// the patched one was made from; otherwise a copy of the partition, which
/// is stock. A copy taken while the partition was patched is marked not
/// stock, so the page does not offer to restore it.
fn stock_backup(
    manifest: &Path,
    partition: &Path,
    target: &str,
    suffix: &str,
    stem: &str,
    patched: fn(&Path) -> Result<bool>,
) -> Result<(PathBuf, String, bool)> {
    let record = fs::read_to_string(manifest).ok();
    let patched = patched(partition).unwrap_or(false);
    if patched
        && let Some((backup, sum)) = usable_backup(record.as_deref(), target, suffix)
    {
        return Ok((backup, sum, true));
    }
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let backup = Path::new(ROOT_DIR).join(format!("{stem}-{}-{target}-{stamp}.img", suffix.trim_start_matches('_')));
    let sum = copy_partition(partition, &backup)?;
    Ok((backup, sum, !patched))
}

/// Whether the partition already carries KernelSU's module in its ramdisk.
fn kernelsu_patched(partition: &Path) -> Result<bool> {
    let mut file = File::open(partition).with_context(|| format!("open {}", partition.display()))?;
    skyward_install::image::ramdisk_holds(&mut file, |name| name == "kernelsu.ko")
}

/// Whether the partition already carries Magisk's patched ramdisk.
fn magisk_patched(partition: &Path) -> Result<bool> {
    let mut file = File::open(partition).with_context(|| format!("open {}", partition.display()))?;
    skyward_install::image::ramdisk_holds(&mut file, |name| name == ".backup/.magisk" || name == "overlay.d/sbin/magisk.xz")
}

fn copy_partition(partition: &Path, backup: &Path) -> Result<String> {    let size = skyward_block::size_bytes(partition)?;
    let mut input = File::open(partition).with_context(|| format!("open {}", partition.display()))?;
    let mut output = File::create(backup).with_context(|| format!("make {}", backup.display()))?;
    let mut buf = vec![0u8; 1 << 20];
    let mut sum = Sha256::new();
    let mut left = size;
    while left > 0 {
        let n = left.min(buf.len() as u64) as usize;
        input.read_exact(&mut buf[..n]).with_context(|| format!("read {}", partition.display()))?;
        output.write_all(&buf[..n]).with_context(|| format!("write {}", backup.display()))?;
        sum.update(&buf[..n]);
        left -= n as u64;
    }
    output.sync_all().context("flush the backup")?;
    Ok(hex::encode(sum.finalize()))
}

fn sha256(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    let mut sum = Sha256::new();
    let mut buf = [0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sum.update(&buf[..n]);
    }
    Ok(hex::encode(sum.finalize()))
}

fn write_asset(path: &Path, bytes: &[u8]) -> Result<()> {
    write_file(path, bytes, 0o755)
}

fn extract<R: Read + Seek>(zip: &mut zip::ZipArchive<R>, entry: &str, path: &Path, mode: u32) -> Result<()> {
    let mut file = zip.by_name(entry)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    write_file(path, &bytes, mode)
}

fn write_file(path: &Path, bytes: &[u8], mode: u32) -> Result<()> {
    let mut file = File::create(path).with_context(|| format!("make {}", path.display()))?;
    file.write_all(bytes).with_context(|| format!("write {}", path.display()))?;
    file.sync_all()?;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).with_context(|| format!("set the permissions of {}", path.display()))?;
    Ok(())
}
