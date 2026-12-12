//! The applications installed in the data partition and the ones the
//! system came with, read for the app pages.

use anyhow::{Context, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// One application, as the pages list it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppEntry {
    pub package: String,
    pub dir: String,
    pub size: u64,
    pub installed: i64,
    pub updated: i64,
    pub system: bool,
    pub disabled: bool,
}

/// Where the system keeps the applications it came with.
const SYSTEM_DIRS: [&str; 6] = ["/system/app", "/system/priv-app", "/product/app", "/product/priv-app", "/system_ext/app", "/vendor/app"];

/// The user's own applications, newest installed first, or the system's.
pub fn read(system: bool) -> Result<Vec<AppEntry>> {
    let times = install_times();
    let states = crate::appstate::states();
    let mut out = Vec::new();
    if system {
        for base in SYSTEM_DIRS {
            let Ok(entries) = std::fs::read_dir(base) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with('.') {
                    continue;
                }
                let package = name.split('.').next().unwrap_or(&name).to_string();
                out.push(entry_of(package, &path, true, &times, &states));
            }
        }
    } else {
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
                let package = name.split('-').next().unwrap_or(&name).to_string();
                out.push(entry_of(package, &path, false, &times, &states));
            }
        }
    }
    out.sort_by(|a, b| b.installed.cmp(&a.installed).then_with(|| a.package.cmp(&b.package)));
    Ok(out)
}

fn entry_of(package: String, path: &Path, system: bool, times: &BTreeMap<String, (i64, i64)>, states: &BTreeMap<String, bool>) -> AppEntry {
    let (installed, updated) = times.get(&package).copied().unwrap_or((0, 0));
    AppEntry {
        disabled: states.get(&package).copied().unwrap_or(false),
        package,
        dir: path.display().to_string(),
        size: size_of(path),
        installed,
        updated,
        system,
    }
}

/// How many bytes the whole of `dir` holds.
fn size_of(dir: &Path) -> u64 {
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

/// The install and update times the package manager keeps, by package:
/// `first-install-time` and `last-update-time`, in seconds.
fn install_times() -> BTreeMap<String, (i64, i64)> {
    let mut out = BTreeMap::new();
    let Ok(xml) = std::fs::read_to_string("/data/system/packages.xml") else {
        return out;
    };
    for chunk in xml.split("<package ").skip(1) {
        let Some(end) = chunk.find('>') else { continue };
        let head = &chunk[..end];
        let field = |name: &str| -> Option<&str> {
            let at = head.find(&format!("{name}=\""))?;
            let rest = &head[at + name.len() + 2..];
            let close = rest.find('"')?;
            Some(&rest[..close])
        };
        let Some(name) = field("name") else { continue };
        let first = field("first-install-time").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
        let last = field("last-update-time").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
        out.insert(name.to_string(), (first, last));
    }
    out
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

/// Remove a user application's folder, and only under `/data/app`.
pub fn remove_app(dir: &str) -> Result<()> {
    let path = Path::new(dir);
    if !dir.starts_with("/data/app/") {
        anyhow::bail!("only applications in /data/app can be removed");
    }
    std::fs::remove_dir_all(path).with_context(|| format!("remove {dir}"))
}
