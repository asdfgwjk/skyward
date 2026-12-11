//! The modules LSPosed loads, as its own configuration holds them: the
//! package each one is installed from, and whether the next start loads it.
//!
//! LSPosed keeps that in a database under `/data/adb/lspd/config`, which its
//! daemon reads at each start. A recovery is where a module that keeps the
//! system from starting is dealt with, so this reads the list and turns one
//! over, writing the byte the daemon reads and nothing else.

mod sqlite;

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::io::Write;

/// Where LSPosed keeps what it knows of its modules, under the data
/// partition it keeps everything in.
pub const DB: &str = "/data/adb/lspd/config/modules_config.db";

/// One module, as LSPosed's configuration names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    /// The package the module is installed from, which is the name LSPosed
    /// knows it by.
    pub package: String,
    /// The next start loads it.
    pub enabled: bool,
}

/// The modules the configuration at `path` holds, those the next start
/// loads first.
pub fn read(path: &Path) -> Result<Vec<Module>> {
    let db = open(path)?;
    let table = table(&db)?;
    let mut out = Vec::new();
    for (row, _) in db.rows(table.root)? {
        let package = row.get(table.named).and_then(|v| v.text()).unwrap_or_default().to_string();
        if package.is_empty() {
            continue;
        }
        let enabled = row.get(table.state).and_then(|v| v.boolean()).unwrap_or(false);
        out.push(Module { package, enabled });
    }
    out.sort_by_key(|m| (!m.enabled, m.package.to_lowercase()));
    Ok(out)
}

/// Have the next start load the module `package`, or leave it out, by the
/// byte the daemon reads.
pub fn set_enabled(path: &Path, package: &str, on: bool) -> Result<()> {
    let mut db = open(path)?;
    let table = table(&db)?;
    let mut at = None;
    for (row, places) in db.rows(table.root)? {
        if row.get(table.named).and_then(|v| v.text()) == Some(package) {
            at = places.get(table.state).copied();
            break;
        }
    }
    let place = at.with_context(|| format!("the configuration names no module {package}"))?;
    db.flip(place, on)?;
    save(path, db.bytes())
}

/// The database at `path`, once it is the only thing touching it: a log
/// beside it means a transaction the daemon never finished, and a change
/// written under it would be undone or lost.
fn open(path: &Path) -> Result<sqlite::Db> {
    for suffix in ["-wal", "-journal"] {
        let mut log = path.as_os_str().to_owned();
        log.push(suffix);
        let log = PathBuf::from(log);
        if let Ok(meta) = std::fs::metadata(&log)
            && meta.len() > 0
        {
            bail!(
                "{} is not empty: the system did not put its configuration away cleanly, so this cannot change it",
                log.display()
            );
        }
    }
    let bytes = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    sqlite::Db::open(bytes).with_context(|| format!("read {}", path.display()))
}

/// The table holding the modules: the one named for them where there is
/// one, and whichever carries both a name and a state where there is not.
fn table(db: &sqlite::Db) -> Result<sqlite::Table> {
    db.tables()?
        .into_iter()
        .min_by_key(|t| (t.name != "modules", t.name.len()))
        .context("the configuration holds no list of modules")
}

/// Write `bytes` over the database at `path`, whole: what is written is a
/// file beside it, moved into place once it is all there.
fn save(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut work = path.as_os_str().to_owned();
    work.push(".skyward");
    let work = PathBuf::from(work);
    let mode = std::fs::metadata(path).ok().map(|m| m.permissions());
    let done = (|| -> Result<()> {
        let mut file = std::fs::File::create(&work).with_context(|| format!("make {}", work.display()))?;
        file.write_all(bytes).with_context(|| format!("write {}", work.display()))?;
        file.sync_all().with_context(|| format!("write {}", work.display()))?;
        if let Some(mode) = mode {
            std::fs::set_permissions(&work, mode).with_context(|| format!("set the mode of {}", work.display()))?;
        }
        std::fs::rename(&work, path).with_context(|| format!("move {} over {}", work.display(), path.display()))
    })();
    if done.is_err() {
        let _ = std::fs::remove_file(&work);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Vec<u8> {
        std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/modules_config.db")).expect("the fixture")
    }

    fn working() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("modules_config.db");
        std::fs::write(&path, fixture()).unwrap();
        (dir, path)
    }

    #[test]
    fn the_modules_come_back_as_the_configuration_names_them() {
        let (_d, path) = working();
        let modules = read(&path).unwrap();
        let named: Vec<(&str, bool)> = modules.iter().map(|m| (m.package.as_str(), m.enabled)).collect();
        assert_eq!(
            named,
            [("com.example.alpha", true), ("org.example.gamma", true), ("com.example.beta", false)],
            "those the next start loads first, then by name"
        );
    }

    #[test]
    fn a_module_turns_over_and_nothing_else_of_the_file_does() {
        let (_d, path) = working();
        let before = std::fs::read(&path).unwrap();
        set_enabled(&path, "com.example.beta", true).unwrap();
        let after = std::fs::read(&path).unwrap();
        assert_eq!(before.len(), after.len(), "the file keeps its shape");
        let changed: Vec<usize> = (0..before.len()).filter(|&i| before[i] != after[i]).collect();
        assert_eq!(changed.len(), 1, "one byte, where the state is");
        assert_eq!(read(&path).unwrap()[2].enabled, true, "and the module reads as loaded now");
        set_enabled(&path, "com.example.alpha", false).unwrap();
        let modules = read(&path).unwrap();
        assert_eq!(modules[2].package, "com.example.alpha");
        assert!(!modules[2].enabled, "what was loaded is left out now");
    }

    #[test]
    fn a_module_that_is_not_there_is_refused() {
        let (_d, path) = working();
        let e = set_enabled(&path, "com.example.missing", true).unwrap_err().to_string();
        assert!(e.contains("names no module com.example.missing"), "{e}");
        assert_eq!(std::fs::read(&path).unwrap(), fixture(), "and nothing was written");
    }

    #[test]
    fn a_log_beside_the_database_stops_a_change() {
        let (_d, path) = working();
        let mut log = path.as_os_str().to_owned();
        log.push("-wal");
        std::fs::write(PathBuf::from(log), b"x").unwrap();
        let e = set_enabled(&path, "com.example.beta", true).unwrap_err().to_string();
        assert!(e.contains("not empty"), "{e}");
        assert_eq!(std::fs::read(&path).unwrap(), fixture(), "and nothing was written");
    }

    #[test]
    fn a_file_that_is_no_database_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.db");
        std::fs::write(&path, b"not a database at all").unwrap();
        assert!(read(&path).is_err());
        assert!(set_enabled(&path, "com.example.beta", true).is_err());
    }

    fn copied(name: &str) -> (tempfile::TempDir, PathBuf, Vec<u8>) {
        let bytes = std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(name)).expect("the fixture");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("modules_config.db");
        std::fs::write(&path, &bytes).unwrap();
        (dir, path, bytes)
    }

    #[test]
    fn a_list_longer_than_a_page_reads_and_turns_a_module_over() {
        let (_d, path, before) = copied("many.db");
        let modules = read(&path).unwrap();
        assert_eq!(modules.len(), 400, "every module the table holds, over however many pages");
        let target = modules.iter().find(|m| !m.enabled).expect("a module left out").package.clone();
        set_enabled(&path, &target, true).unwrap();
        assert!(read(&path).unwrap().iter().find(|m| m.package == target).expect("the module").enabled);
        let after = std::fs::read(&path).unwrap();
        assert_eq!((before.len(), after.len()), (after.len(), after.len()), "the file keeps its shape");
        assert_eq!((0..before.len()).filter(|&i| before[i] != after[i]).count(), 1, "one byte");
    }

    #[test]
    fn a_row_too_long_for_its_page_reads_and_turns_over() {
        let (_d, path, _) = copied("long.db");
        let modules = read(&path).unwrap();
        assert_eq!(modules.len(), 2);
        let huge = modules.iter().find(|m| m.package == "com.example.huge").expect("the long row");
        assert!(!huge.enabled);
        set_enabled(&path, "com.example.huge", true).unwrap();
        assert!(read(&path).unwrap().iter().find(|m| m.package == "com.example.huge").expect("the long row").enabled);
    }
}
