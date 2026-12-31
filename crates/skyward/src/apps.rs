//! The applications installed in the data partition and the ones the
//! system came with, read for the app pages.

use anyhow::{Context, Result};
use skyward_ui::appicon::{AppIcon, read_apk};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One application, as the pages list it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppEntry {
    pub package: String,
    pub label: String,
    pub dir: String,
    pub size: u64,
    pub installed: i64,
    pub updated: i64,
    pub system: bool,
    pub disabled: bool,
    pub icon: Option<AppIcon>,
}

/// Where the system keeps the applications it came with, under the mounts
/// the recovery gives its partitions.
const SYSTEM_DIRS: [&str; 8] = [
    "/mnt/system/system/app",
    "/mnt/system/system/priv-app",
    "/mnt/product/app",
    "/mnt/product/priv-app",
    "/mnt/system_ext/app",
    "/mnt/system_ext/priv-app",
    "/vendor/app",
    "/odm/app",
];


/// The APK an app's folder points at: `base.apk` where there is one, else
/// the APK with the most bytes in it.
fn apk_file(dir: &Path) -> Option<PathBuf> {
    let base = dir.join("base.apk");
    if base.is_file() {
        return Some(base);
    }
    let mut best = None;
    find_apk(dir, &mut best);
    best.map(|(_, path)| path)
}

/// The package folders the phone's own applications live in, below
/// `/data/app`.  A `~~` folder holds the package folders that are current.
fn data_app_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/data/app") {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            // A folder beginning `~~` holds the package folders the
            // phone runs, rather than being one app itself.
            if name.starts_with("~~") {
                let Ok(inner) = std::fs::read_dir(&path) else { continue };
                for child in inner.flatten() {
                    let child_path = child.path();
                    let child_name = child.file_name().to_string_lossy().to_string();
                    if child_path.is_dir() && !child_name.starts_with('.') {
                        dirs.push(child_path);
                    }
                }
            } else {
                dirs.push(path);
            }
        }
    }
    dirs
}

/// The APK of an application in the data partition, by its package name.
pub fn apk_for_package(package: &str) -> Option<PathBuf> {
    for path in data_app_dirs() {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if name.split('-').next() == Some(package) {
            if let Some(apk) = apk_file(&path) {
                return Some(apk);
            }
        }
    }
    None
}

/// The `package` of the APK's `AndroidManifest.xml`, read from the binary
/// XML the build left in it.
fn manifest_package(apk: &Path) -> Option<String> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(apk).ok()?).ok()?;
    let mut entry = zip.by_name("AndroidManifest.xml").ok()?;
    let mut data = Vec::new();
    std::io::Read::read_to_end(&mut entry, &mut data).ok()?;
    axml_package(&data)
}

fn le16(data: &[u8], at: usize) -> Option<usize> {
    data.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
}

fn le32(data: &[u8], at: usize) -> Option<usize> {
    data.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

/// The `package` attribute of a binary Android XML resource: the string
/// pool, then the start element named `manifest`.
fn axml_package(data: &[u8]) -> Option<String> {
    if le16(data, 0)? != 0x0003 {
        return None;
    }
    // The string pool is the first chunk of the XML's body.
    let (ty, size) = (le16(data, 8)?, le32(data, 12)?);
    if ty != 0x0001 || size < 28 {
        return None;
    }
    let pool = &data[8..8 + size];
    let count = le32(pool, 8)?;
    let utf8 = le32(pool, 16)? & 0x100 != 0;
    let start = le32(pool, 20)?;
    let mut strings = Vec::with_capacity(count);
    for i in 0..count {
        let at = start + le32(pool, 28 + i * 4)?;
        let (len, at) = if utf8 {
            let first = *pool.get(at)? as usize;
            match first & 0x80 {
                0 => (first, at + 1),
                _ => (((first & 0x7f) << 8) | *pool.get(at + 1)? as usize, at + 2),
            }
        } else {
            let first = le16(pool, at)?;
            match first & 0x8000 {
                0 => (first, at + 2),
                _ => (((first & 0x7fff) << 16) | le16(pool, at + 2)?, at + 4),
            }
        };
        let end = if utf8 { at + len } else { at + len * 2 };
        let text = pool.get(at..end)?;
        strings.push(match utf8 {
            true => String::from_utf8_lossy(text).into_owned(),
            false => String::from_utf16_lossy(&text.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect::<Vec<_>>()),
        });
    }
    let mut at = 8 + size;
    while at + 8 <= data.len() {
        let (ty, hs, size) = (le16(data, at)?, le16(data, at + 2)?, le32(data, at + 4)?);
        if size < 8 || at + size > data.len() {
            break;
        }
        if ty == 0x0102 {
            if strings.get(le32(data, at + hs + 4)?)? != "manifest" {
                return None;
            }
            let attr_start = le16(data, at + hs + 8)?;
            let attr_size = le16(data, at + hs + 10)?;
            let attrs = le16(data, at + hs + 12)?;
            for k in 0..attrs {
                let a = at + hs + attr_start + k * attr_size;
                if strings.get(le32(data, a + 4)?)? != "package" {
                    continue;
                }
                let raw = le32(data, a + 8)?;
                let idx = match raw {
                    usize::MAX => le32(data, a + 16)?,
                    _ => raw,
                };
                return strings.get(idx).cloned();
            }
            return None;
        }
        at += size;
    }
    None
}

/// One APK and its folder, before its metadata is read.
struct Job {
    apk: PathBuf,
    dir: PathBuf,
    /// The package to name where the APK does not name itself.
    fallback: String,
    system: bool,
}

/// What reading one APK and its folder found.
struct Scanned {
    apk: PathBuf,
    dir: PathBuf,
    package: String,
    label: String,
    size: u64,
    icon: Option<AppIcon>,
    system: bool,
}

/// Read one application's APK, its icon and the size of its folder. This is
/// the slow part of the list, and it touches nothing but that application's
/// files, so many of these run at once away from the page.
fn scan_job(job: &Job) -> Option<Scanned> {
    let meta = read_apk(&job.apk);
    let package = meta.package.clone().or_else(|| manifest_package(&job.apk)).unwrap_or_else(|| job.fallback.clone());
    if package.is_empty() {
        return None;
    }
    let label = meta.label.unwrap_or_else(|| package.clone());
    let size = size_of(&job.dir);
    Some(Scanned {
        apk: job.apk.clone(),
        dir: job.dir.clone(),
        package,
        label,
        size,
        icon: meta.icon,
        system: job.system,
    })
}

/// The user's own applications, newest installed first, or the system's.
pub fn read(system: bool) -> Result<Vec<AppEntry>> {
    let times = install_times();
    let states = crate::appstate::states();
    let mut jobs = Vec::new();
    if system {
        for base in SYSTEM_DIRS {
            let Ok(entries) = std::fs::read_dir(base) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                // An app sits either in a folder of its own or as a bare APK.
                let (dir, apk) = if path.is_dir() {
                    let apk = apk_file(&path);
                    (path, apk)
                } else if path.extension().is_some_and(|ext| ext == "apk") {
                    (path.clone(), Some(path))
                } else {
                    continue;
                };
                let Some(apk) = apk else { continue };
                let fallback = if dir.is_file() {
                    apk.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                } else {
                    name
                };
                jobs.push(Job { apk, dir, fallback, system: true });
            }
        }
    } else {
        for path in data_app_dirs() {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let Some(apk) = apk_file(&path) else { continue };
            let fallback = name.split('-').next().unwrap_or(&name).to_string();
            jobs.push(Job { apk, dir: path, fallback, system: false });
        }
    }
    // Reading APK manifests, rendering icons and measuring app folders are
    // independent per application. Four threads make the list much quicker
    // without taking every core from the page loop.
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1).min(4).min(jobs.len().max(1));
    let chunk = jobs.len().div_ceil(workers).max(1);
    let scanned: Vec<Scanned> = std::thread::scope(|scope| {
        let handles: Vec<_> = jobs
            .chunks(chunk)
            .map(|part| scope.spawn(move || part.iter().filter_map(scan_job).collect::<Vec<_>>()))
            .collect();
        handles.into_iter().flat_map(|handle| handle.join().unwrap_or_default()).collect()
    });
    let mut times = times;
    let mut out = Vec::with_capacity(scanned.len());
    for found in scanned {
        if !found.system
            && times.get(&found.package).is_none_or(|(installed, _)| *installed == 0)
            && let Some(when) = modified(&found.apk)
        {
            times.insert(found.package.clone(), (when, when));
        }
        out.push(entry_of(found.package, found.label, &found.dir, found.system, &times, &states, found.icon, found.size));
    }
    out.sort_by(|a, b| b.installed.cmp(&a.installed).then_with(|| a.package.cmp(&b.package)));
    Ok(out)
}

/// When the APK was last written, in Unix seconds: what an app installed
/// without a package record is dated by.
fn modified(apk: &Path) -> Option<i64> {
    let when = apk.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(when.as_secs() as i64)
}

fn entry_of(
    package: String,
    label: String,
    path: &Path,
    system: bool,
    times: &BTreeMap<String, (i64, i64)>,
    states: &BTreeMap<String, bool>,
    icon: Option<AppIcon>,
    size: u64,
) -> AppEntry {
    let (installed, updated) = times.get(&package).copied().unwrap_or((0, 0));
    AppEntry {
        disabled: states.get(&package).copied().unwrap_or(false),
        package,
        label,
        dir: path.display().to_string(),
        size,
        installed,
        updated,
        system,
        icon,
    }
}

/// How many bytes the whole of `dir` holds.
fn size_of(dir: &Path) -> u64 {
    if let Ok(meta) = std::fs::metadata(dir)
        && meta.is_file()
    {
        return meta.len();
    }
    let mut total = 0;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            total += match entry.metadata() {
                Ok(meta) if meta.is_dir() => size_of(&path),
                Ok(meta) => meta.len(),
                Err(_) => 0,
            };
        }
    }
    total
}

/// The install and update times the package manager keeps, by package, in
/// Unix seconds.
fn install_times() -> BTreeMap<String, (i64, i64)> {
    let Ok(xml) = std::fs::read_to_string("/data/system/packages.xml") else {
        return BTreeMap::new();
    };
    skyward_ui::app::install_times(&xml)
}

/// Copy the application's largest APK into the folder the pages use, and
/// say where it went.
pub fn export_apk(dir: &str, package: &str) -> Result<PathBuf> {
    let mut best: Option<(u64, PathBuf)> = None;
    find_apk(Path::new(dir), &mut best);
    let (_, apk) = best.with_context(|| format!("no APK under {dir}"))?;
    let out = PathBuf::from(format!("/data/media/0/Skyward/apks/{package}.apk"));
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("make {}", parent.display()))?;
    }
    std::fs::copy(&apk, &out).with_context(|| format!("copy {} to {}", apk.display(), out.display()))?;
    Ok(out)
}

fn find_apk(dir: &Path, best: &mut Option<(u64, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        match entry.metadata() {
            Ok(meta) if meta.is_dir() => find_apk(&path, best),
            Ok(meta)
                if path.extension().is_some_and(|ext| ext == "apk")
                    && best.as_ref().is_none_or(|(size, _)| meta.len() > *size) =>
            {
                *best = Some((meta.len(), path));
            }
            _ => {}
        }
    }
}

/// Remove a user application: what it kept in `/data/data` and its folder
/// under `/data/app`, and nothing outside those places.
pub fn remove_app(package: &str, dir: &str) -> Result<()> {
    let path = Path::new(dir);
    if !dir.starts_with("/data/app/") {
        anyhow::bail!("only applications in /data/app can be removed");
    }
    if package.is_empty() || package == "." || package == ".." || package.contains('/') || package.contains('\\') {
        anyhow::bail!("not a package name: {package}");
    }
    let data = PathBuf::from("/data/data").join(package);
    match std::fs::remove_dir_all(&data) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("remove {}", data.display())),
    }
    std::fs::remove_dir_all(path).with_context(|| format!("remove {dir}"))
}

/// Reading an application list on a thread of its own, so the pages and the
/// touch loop stay live while a phone with many apps is scanned.
pub enum Event {
    Read { system: bool, result: Result<Vec<AppEntry>, String> },
}

pub struct Worker {
    worker: skyward_sys::worker::Worker<Event>,
}

impl Worker {
    pub fn start(system: bool) -> Result<Worker> {
        let worker = skyward_sys::worker::Worker::start("apps", move |tell| {
            let result = read(system).map_err(|e| format!("{e:#}"));
            tell.tell(Event::Read { system, result });
        })?;
        Ok(Worker { worker })
    }

    /// Readable while a list waits.
    pub fn fd(&self) -> std::os::fd::RawFd {
        self.worker.fd()
    }

    /// The lists read since the last call.
    pub fn events(&self) -> Vec<Event> {
        self.worker.events()
    }

    /// Whether the read thread has ended.
    pub fn ended(&self) -> bool {
        self.worker.ended()
    }
}
