//! The lock screen's password, kept for the starts that follow where the
//! user asks it to be. It is kept plainly: /metadata is not encrypted, and
//! a recovery has nothing to wrap it with. Readable by root only.

use anyhow::{Context, Result};
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const FILE: &str = "/metadata/skyward/credential";

/// The password kept, where one is.
pub fn read() -> Result<Option<Vec<u8>>> {
    crate::settings::with_metadata(|| match fs::read(FILE) {
        Ok(code) => Ok(Some(code)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("read {FILE}")),
    })
}

/// Keep `code` for the starts that follow, readable by root only.
pub fn write(code: &[u8]) -> Result<()> {
    crate::settings::with_metadata(|| {
        skyward_vab::metadata_writable(true)?;
        let wrote = write_file(code);
        let back = skyward_vab::metadata_writable(false);
        wrote?;
        back
    })
}

fn write_file(code: &[u8]) -> Result<()> {
    fs::create_dir_all(Path::new(FILE).parent().expect("the file has a folder")).context("make the credential's folder")?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(FILE)
        .with_context(|| format!("make {FILE}"))?;
    std::io::Write::write_all(&mut file, code).with_context(|| format!("write {FILE}"))?;
    file.sync_all().with_context(|| format!("flush {FILE}"))
}

/// Take the kept password away.
pub fn clear() -> Result<()> {
    crate::settings::with_metadata(|| {
        skyward_vab::metadata_writable(true)?;
        let removed = match fs::remove_file(FILE) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e).with_context(|| format!("remove {FILE}")),
        };
        let back = skyward_vab::metadata_writable(false);
        removed?;
        back
    })
}
