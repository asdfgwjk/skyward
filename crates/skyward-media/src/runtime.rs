//! Fetching, verifying and unpacking the AERA Media runtime.

use anyhow::{Context, Result};
use skyward_browser::runtime::{self, RuntimeManifest};
use skyward_net::http::Servers;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

pub use skyward_browser::runtime::PrepareStage;

const MANIFEST_UPSTREAM: &str = "https://raw.githubusercontent.com/AERA-Plugins/media/main/plugin.json";
const FALLBACK_UPSTREAM: &str = "https://github.com/AERA-Plugins/media/releases/download/v1.2.2/runtime.xz";
const FALLBACK_COMPRESSED_SIZE: u64 = 7_090_632;
const FALLBACK_COMPRESSED_SHA256: &str =
    "69dadbe457ce91406639b79bc9991dd98e111452e54ce351a8458f9f7f084818";
const FALLBACK_EXPANDED_SIZE: u64 = 26_409_652;
const FALLBACK_EXPANDED_SHA256: &str =
    "6ffaefb16a62e3d891eeb914b9436f2e1d85c087439a557c02aad121d52e70e3";
const FALLBACK_MEMBER_COUNT: u32 = 64;
const MEDIA_BINARY: &str = "usr/bin/aera-media";
/// AERA's payload has no JPEG decoder. These two Alpine 3.23 files, built
/// against the same GStreamer 1.26.9, let Motion JPEG screen recordings play.
const EXTRA_PLUGIN: &[u8] = include_bytes!("../../../resources/aera-media/extra/libgstjpeg.so");
const EXTRA_JPEG: &[u8] = include_bytes!("../../../resources/aera-media/extra/libjpeg.so.8");

fn install_extra_codecs(rootfs: &Path) -> Result<()> {
    for (path, bytes) in [
        ("usr/lib/gstreamer-1.0/libgstjpeg.so", EXTRA_PLUGIN),
        ("usr/lib/libjpeg.so.8", EXTRA_JPEG),
    ] {
        let out = rootfs.join(path);
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).with_context(|| format!("make {}", parent.display()))?;
        }
        fs::write(&out, bytes).with_context(|| format!("write {}", out.display()))?;
        fs::set_permissions(&out, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

fn fallback() -> RuntimeManifest {
    RuntimeManifest {
        version: "1.2.2".into(),
        payload_url: FALLBACK_UPSTREAM.into(),
        payload_size: FALLBACK_COMPRESSED_SIZE,
        payload_sha256: FALLBACK_COMPRESSED_SHA256.into(),
        expanded_size: FALLBACK_EXPANDED_SIZE,
        expanded_sha256: FALLBACK_EXPANDED_SHA256.into(),
        member_count: FALLBACK_MEMBER_COUNT,
    }
}

/// Resolve the latest AERA Media manifest (or a valid offline cached copy)
/// and unpack it into `work_dir/rootfs`. `cache_path`, when data is open,
/// is `/sdcard/Download/Skyward/media/runtime.xz`.
pub fn prepare_runtime(
    cache_path: Option<&Path>,
    work_dir: &Path,
    servers: Servers,
    stop: &AtomicBool,
    on_stage: &mut dyn FnMut(PrepareStage),
) -> Result<PathBuf> {
    let rootfs = runtime::prepare_named(
        cache_path,
        work_dir,
        servers,
        stop,
        on_stage,
        MANIFEST_UPSTREAM,
        fallback(),
        MEDIA_BINARY,
        "media",
    )?;
    install_extra_codecs(&rootfs)?;
    Ok(rootfs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extra_codecs_are_installed_modes_and_bytes() {
        assert!(EXTRA_PLUGIN.starts_with(b"\x7fELF") && EXTRA_PLUGIN.len() > 60_000);
        assert!(EXTRA_JPEG.starts_with(b"\x7fELF") && EXTRA_JPEG.len() > 500_000);
        let dir = tempfile::tempdir().unwrap();
        install_extra_codecs(dir.path()).unwrap();
        let plugin = dir.path().join("usr/lib/gstreamer-1.0/libgstjpeg.so");
        let jpeg = dir.path().join("usr/lib/libjpeg.so.8");
        assert_eq!(std::fs::read(&plugin).unwrap(), EXTRA_PLUGIN);
        assert_eq!(std::fs::read(&jpeg).unwrap(), EXTRA_JPEG);
        assert_eq!(std::fs::metadata(plugin).unwrap().permissions().mode() & 0o777, 0o755);
        assert_eq!(std::fs::metadata(jpeg).unwrap().permissions().mode() & 0o777, 0o755);
    }

    #[test]
    fn fallback_names_the_media_runtime() {
        let f = fallback();
        assert_eq!(f.version, "1.2.2");
        assert_eq!(f.member_count, 64);
        assert!(f.payload_url.ends_with("/v1.2.2/runtime.xz"));
        assert_eq!(f.payload_sha256.len(), 64);
        assert_eq!(f.expanded_sha256.len(), 64);
    }
}
