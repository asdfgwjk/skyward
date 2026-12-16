//! The modules LSPosed loads, as its own configuration holds them: the
//! package each one is installed from, what its own APK calls itself, and
//! whether the next start loads it.
//!
//! LSPosed keeps that in a database under `/data/adb/lspd/config`, which its
//! daemon reads at each start. A recovery is where a module that keeps the
//! system from starting is dealt with, so this reads the database, and turns a
//! module over by writing its row in the table of the modules' state: SQLite
//! writes that row, the index over its key, and the log beside the database,
//! so a module the daemon recorded no state for is given one rather than shown
//! with a switch that does nothing.

mod apk;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Where LSPosed keeps what it knows of its modules, under the data
/// partition it keeps everything in.
pub const DB: &str = "/data/adb/lspd/config/modules_config.db";

/// A copy of a database as it was before a write, named after it, to undo
/// the write with.
const BACKUP: &str = ".skyward-bak";

/// How long a statement waits for the daemon's own hold on a database to be
/// let go of.
const BUSY: Duration = Duration::from_secs(5);

/// One module, as LSPosed's configuration names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    /// The package the module is installed from, which is the name LSPosed
    /// knows it by.
    pub package: String,
    /// The APK of that package the configuration names, where it names one.
    pub apk: Option<String>,
    /// What that APK calls itself in its own manifest, where it could be
    /// read: the name a phone shows in place of the package's.
    pub label: Option<String>,
    /// Whether the next start loads it, where the configuration records a
    /// state for it at all: a module it records none for is left out of that
    /// start, and turning it over is what gives it a row.
    pub enabled: Option<bool>,
}

/// The modules the configuration at `path` holds, those that can be turned
/// over first.
pub fn read(path: &Path) -> Result<Vec<Module>> {
    let db = open(path)?;
    let tables = tables(&db).with_context(|| format!("read {}", path.display()))?;
    let mut out = match (has(&tables, "modules"), has(&tables, "modules_state")) {
        (true, true) => split(&db),
        _ => single(&db, &tables),
    }
    .with_context(|| format!("read {}", path.display()))?;
    labels(&mut out);
    Ok(out)
}

/// Turn the module `package` on or off in the configuration at `path`.
///
/// Its state is its row in the table of them for this user, which the daemon
/// reads at each start, so turning a module over is writing that row: one
/// statement, which gives a module the daemon recorded no state for the row it
/// never had, and turns an existing one over. The whole of it is one
/// transaction, and SQLite writes the index over the row's key and the log
/// beside the database as it commits.
///
/// What the write replaces is kept beside the database as `<name>.skyward-bak`
/// with the log it was made with, so a write that goes wrong can be undone by
/// putting both back. A configuration that cannot be opened is refused, and
/// nothing is written.
pub fn set_enabled(path: &Path, package: &str, on: bool) -> Result<()> {
    let mut db = open(path)?;
    let tables = tables(&db).with_context(|| format!("read {}", path.display()))?;
    let older = match (has(&tables, "modules"), has(&tables, "modules_state")) {
        (true, true) => None,
        _ => Some(older(&db, &tables).with_context(|| format!("read {}", path.display()))?),
    };
    let tx = db
        .transaction()
        .with_context(|| format!("write {}", path.display()))?;
    let now = match &older {
        None => state(&tx, package)?.flatten(),
        Some(older) => match state_in(&tx, older, package)? {
            Some(now) => now,
            None => bail!("the configuration names no module {package}"),
        },
    };
    if now == Some(on) {
        return Ok(());
    }
    copy(path)?;
    match &older {
        None => {
            tx.execute(
                "INSERT INTO modules_state(module_pkg_name, user_id, enabled) VALUES (?1, 0, ?2)
                 ON CONFLICT(module_pkg_name, user_id) DO UPDATE SET enabled = excluded.enabled",
                params![package, on],
            )
            .with_context(|| format!("turn {package} over in {}", path.display()))?;
        }
        Some(older) => {
            let sql = format!(
                "UPDATE {table} SET {enabled} = ?1 WHERE {package} = ?2",
                table = quote(&older.table),
                enabled = quote(&older.enabled),
                package = quote(&older.package),
            );
            tx.execute(&sql, params![on, package])
                .with_context(|| format!("turn {package} over in {}", path.display()))?;
        }
    }
    tx.commit()
        .with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

/// The label each module's own APK gives it, read once the list is: one
/// whose APK is gone, or gives no label that can be read, keeps its package
/// name alone.
fn labels(modules: &mut [Module]) {
    for module in modules.iter_mut() {
        let Some(apk) = &module.apk else { continue };
        module.label = apk::label(Path::new(apk));
    }
}

/// The list the two tables hold: every module the first names, and whether
/// this user's row in the second loads it. A module the second names no row
/// for is one the next start leaves out, and one turning over gives a row.
fn split(db: &Connection) -> Result<Vec<Module>> {
    let apk = match column(&columns(db, "modules")?, "apk_path") {
        Some(apk) => format!("m.{}", quote(&apk)),
        None => "NULL".into(),
    };
    let sql = format!(
        "SELECT m.module_pkg_name, {apk}, s.enabled
         FROM modules AS m
         LEFT JOIN modules_state AS s
           ON s.module_pkg_name = m.module_pkg_name AND s.user_id = 0"
    );
    let mut stmt = db
        .prepare(&sql)
        .context("the list of modules names no package")?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<bool>>(2)?,
            ))
        })
        .context("the list of modules names no package")?;
    let mut out = Vec::new();
    for row in rows {
        let (package, apk, enabled) = row?;
        let Some(package) = package else { continue };
        if package.is_empty() {
            continue;
        }
        let apk = apk.filter(|apk| !apk.is_empty());
        out.push(Module {
            package,
            apk,
            label: None,
            enabled,
        });
    }
    Ok(sorted(out))
}

/// The list an older configuration holds in one table, for when the table of
/// modules and the table of their state are not both there.
fn single(db: &Connection, tables: &[String]) -> Result<Vec<Module>> {
    let older = older(db, tables)?;
    let apk = match &older.apk {
        Some(apk) => quote(apk),
        None => "NULL".into(),
    };
    let sql = format!(
        "SELECT {package}, {apk}, {enabled} FROM {table}",
        package = quote(&older.package),
        enabled = quote(&older.enabled),
        table = quote(&older.table),
    );
    let mut stmt = db
        .prepare(&sql)
        .context("the list of modules names no state")?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, Option<String>>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<bool>>(2)?,
            ))
        })
        .context("the list of modules names no state")?;
    let mut out = Vec::new();
    for row in rows {
        let (package, apk, enabled) = row?;
        let Some(package) = package else { continue };
        if package.is_empty() {
            continue;
        }
        let apk = apk.filter(|apk| !apk.is_empty());
        out.push(Module {
            package,
            apk,
            label: None,
            enabled: Some(enabled.unwrap_or(false)),
        });
    }
    Ok(sorted(out))
}

/// The one table an older configuration keeps both the name and the state of
/// a module in, and the columns it keeps them in.
struct Older {
    table: String,
    package: String,
    enabled: String,
    apk: Option<String>,
}

/// Where a configuration that keeps the name and the state of a module in one
/// table keeps them: the table named `modules` where there is one, and
/// otherwise the shortest of those that name both.
fn older(db: &Connection, tables: &[String]) -> Result<Older> {
    let mut found = Vec::new();
    for table in tables {
        let columns = columns(db, table)?;
        let (Some(enabled), Some(package)) =
            (column(&columns, "enabled"), package_column(&columns))
        else {
            continue;
        };
        found.push(Older {
            table: table.clone(),
            package,
            enabled,
            apk: column(&columns, "apk_path"),
        });
    }
    found.sort_by_key(|older| (older.table != "modules", older.table.len()));
    found
        .into_iter()
        .next()
        .context("the configuration holds no list of modules")
}

/// Whether this user's row for `package` loads it, where the configuration
/// records one at all.
fn state(db: &Connection, package: &str) -> Result<Option<Option<bool>>> {
    db.query_row(
        "SELECT enabled FROM modules_state WHERE module_pkg_name = ?1 AND user_id = 0",
        [package],
        |row| row.get::<_, Option<bool>>(0),
    )
    .optional()
    .with_context(|| format!("read the state of {package}"))
}

/// Whether the row an older configuration keeps for `package` loads it, where
/// it keeps one at all.
fn state_in(db: &Connection, older: &Older, package: &str) -> Result<Option<Option<bool>>> {
    let sql = format!(
        "SELECT {enabled} FROM {table} WHERE {package} = ?1",
        table = quote(&older.table),
        enabled = quote(&older.enabled),
        package = quote(&older.package),
    );
    db.query_row(&sql, [package], |row| row.get::<_, Option<bool>>(0))
        .optional()
        .with_context(|| format!("read the state of {package}"))
}

/// Those that can be turned over first, the ones the next start loads before
/// the ones it does not, then by name.
fn sorted(mut modules: Vec<Module>) -> Vec<Module> {
    modules.sort_by_key(|m| {
        (
            m.enabled.is_none(),
            m.enabled == Some(false),
            m.package.to_lowercase(),
        )
    });
    modules
}

/// The database at `path`, open for the write turning a module over is, and
/// waiting for the daemon's own hold on it to be let go of. A database that is
/// not there is refused rather than made.
fn open(path: &Path) -> Result<Connection> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .with_context(|| format!("open {}", path.display()))?;
    db.busy_timeout(BUSY)
        .with_context(|| format!("open {}", path.display()))?;
    Ok(db)
}

/// The names of the tables the configuration holds.
fn tables(db: &Connection) -> Result<Vec<String>> {
    let mut stmt = db.prepare("SELECT name FROM sqlite_master WHERE type = 'table'")?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    let mut out = Vec::new();
    for name in rows {
        out.push(name?);
    }
    Ok(out)
}

/// The columns a table of the configuration holds, in the order it holds
/// them.
fn columns(db: &Connection, table: &str) -> Result<Vec<String>> {
    let mut stmt = db.prepare("SELECT name FROM pragma_table_info(?1)")?;
    let rows = stmt.query_map([table], |row| row.get::<_, String>(0))?;
    let mut out = Vec::new();
    for name in rows {
        out.push(name?);
    }
    Ok(out)
}

/// Whether the configuration holds a table of this name.
fn has(tables: &[String], name: &str) -> bool {
    tables.iter().any(|table| table.eq_ignore_ascii_case(name))
}

/// Which of a table's columns goes by this name, if one does.
fn column(columns: &[String], name: &str) -> Option<String> {
    columns
        .iter()
        .find(|c| c.eq_ignore_ascii_case(name))
        .cloned()
}

/// Which of a table's columns keeps the package a module is installed from.
fn package_column(columns: &[String]) -> Option<String> {
    columns
        .iter()
        .find(|c| {
            let c = c.to_ascii_lowercase();
            (c.contains("pkg") || c.contains("package")) && !c.contains("scope")
        })
        .cloned()
}

/// A name the schema gives, quoted for a statement of this module's own.
fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// Copy the database, and the log beside it where the last change is still
/// there rather than in the file, to the names a copy beside it is read
/// through: the copy with its log is the configuration as it was before the
/// write.
fn copy(path: &Path) -> Result<()> {
    let backup = beside(path, BACKUP);
    std::fs::copy(path, &backup)
        .with_context(|| format!("copy {} to {}", path.display(), backup.display()))?;
    let log = beside(&backup, "-wal");
    match std::fs::copy(log_path(path), &log) {
        Ok(_) => Ok(()),
        // A log an earlier write left beside the copy is not this copy's.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => remove(&log),
        Err(e) => Err(e).with_context(|| format!("copy the log of {}", path.display())),
    }
}

/// A file beside a database, named after it: SQLite's log and the copy this
/// writes.
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// The log a database is written beside, which SQLite names after it.
fn log_path(path: &Path) -> PathBuf {
    beside(path, "-wal")
}

/// Take `path` away, where it is there at all.
fn remove(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("remove {}", path.display())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fixture, and the log beside it where it has one, in a folder of
    /// their own, as the daemon leaves them.
    fn copied(name: &str) -> (tempfile::TempDir, PathBuf) {
        let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("modules_config.db");
        std::fs::copy(tests.join(name), &path).expect("the fixture");
        if let Ok(log) = std::fs::read(tests.join(format!("{name}-wal"))) {
            std::fs::write(log_path(&path), log).unwrap();
        }
        (dir, path)
    }

    fn named(modules: &[Module]) -> Vec<(&str, Option<bool>)> {
        modules
            .iter()
            .map(|m| (m.package.as_str(), m.enabled))
            .collect()
    }

    fn enabled(modules: &[Module], package: &str) -> Option<bool> {
        modules
            .iter()
            .find(|m| m.package == package)
            .expect("the module")
            .enabled
    }

    /// The row the configuration keeps for `package` for this user, read
    /// straight from the table of states: `None` where it keeps none.
    fn row(path: &Path, package: &str) -> Option<bool> {
        state(&open(path).unwrap(), package).unwrap().flatten()
    }

    /// The rows of the scope table, which say what each module is shown in.
    fn scope(path: &Path) -> Vec<(String, String, i64)> {
        let db = open(path).unwrap();
        let mut stmt = db
            .prepare("SELECT module_pkg_name, app_pkg_name, user_id FROM scope")
            .unwrap();
        let mut out: Vec<(String, String, i64)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .map(|row| row.unwrap())
            .collect();
        out.sort();
        out
    }

    #[test]
    fn the_modules_the_log_holds_come_back_too() {
        let (_d, path) = copied("modules_config.db");
        assert_eq!(
            named(&read(&path).unwrap()),
            [
                ("com.example.alpha", Some(true)),
                ("com.example.walonly", Some(true)),
                ("com.example.beta", Some(false)),
                ("com.example.gamma", Some(false)),
                ("com.example.walon", Some(false)),
                ("com.example.nostate", None),
                ("com.example.otheruser", None),
            ],
            "those the log committed and those the file holds, loaded first"
        );
        // The file alone, copied without the log the daemon left beside it,
        // says less: that is what SQLite reads the log for.
        let (_e, alone) = copied("modules_config.db");
        std::fs::remove_file(log_path(&alone)).unwrap();
        let without = read(&alone).unwrap();
        assert_eq!(
            without.len(),
            5,
            "the two rows only the log holds are gone with it"
        );
        assert!(
            !without.iter().any(|m| m.package == "com.example.walonly"),
            "{without:?}"
        );
        assert_eq!(enabled(&without, "com.example.gamma"), Some(true));
    }

    #[test]
    fn a_module_with_no_state_of_its_own_is_left_out() {
        let (_d, path) = copied("modules_config.db");
        let modules = read(&path).unwrap();
        assert_eq!(
            enabled(&modules, "com.example.alpha"),
            Some(true),
            "a module this user loads"
        );
        assert_eq!(
            enabled(&modules, "com.example.nostate"),
            None,
            "a module no row names is not loaded"
        );
        assert_eq!(
            enabled(&modules, "com.example.otheruser"),
            None,
            "and neither is one another user's row names"
        );
    }

    #[test]
    fn an_older_configuration_of_one_table_still_reads() {
        let (_d, path) = copied("legacy.db");
        assert_eq!(
            named(&read(&path).unwrap()),
            [
                ("com.example.delta", Some(true)),
                ("com.example.zeta", Some(true)),
                ("com.example.epsilon", Some(false)),
            ],
            "a table carrying both a name and a state"
        );
    }

    #[test]
    fn a_module_carries_its_apk_and_no_label_where_the_apk_is_gone() {
        let (_d, path) = copied("modules_config.db");
        let modules = read(&path).unwrap();
        let alpha = modules
            .iter()
            .find(|m| m.package == "com.example.alpha")
            .expect("the module");
        assert_eq!(
            alpha.apk.as_deref(),
            Some("/data/app/alpha/base.apk"),
            "the APK the configuration names"
        );
        assert_eq!(
            alpha.label, None,
            "and no label for an APK that is not on this machine"
        );
        assert!(
            modules.iter().all(|m| m.label.is_none()),
            "nor one for any of the others"
        );
    }

    #[test]
    fn a_file_that_is_no_database_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("notes.db");
        std::fs::write(&path, vec![b'x'; 1024]).unwrap();
        let e = format!("{:#}", read(&path).unwrap_err());
        assert!(e.contains("not a database"), "{e}");
    }

    #[test]
    fn a_configuration_that_is_not_there_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("modules_config.db");
        let e = format!(
            "{:#}",
            set_enabled(&path, "com.example.alpha", true).unwrap_err()
        );
        assert!(e.contains("open"), "{e}");
        assert!(read(&path).is_err(), "and there is nothing to read");
        assert!(!path.exists(), "a database is not made where there is none");
    }

    #[test]
    fn a_list_longer_than_a_page_reads() {
        let (_d, path) = copied("many.db");
        let modules = read(&path).unwrap();
        assert_eq!(
            modules.len(),
            400,
            "every module the table holds, over however many pages"
        );
        assert_eq!(
            modules.iter().filter(|m| m.enabled == Some(true)).count(),
            200,
            "and the state of each"
        );
        assert_eq!(
            modules[0].enabled,
            Some(true),
            "those the next start loads first"
        );
    }

    #[test]
    fn a_row_too_long_for_its_page_reads() {
        let (_d, path) = copied("long.db");
        let modules = read(&path).unwrap();
        assert_eq!(modules.len(), 2);
        let huge = modules
            .iter()
            .find(|m| m.package == "com.example.huge")
            .expect("the long row");
        assert_eq!(huge.enabled, Some(false));
        assert_eq!(enabled(&modules, "com.example.small"), Some(true));
    }

    #[test]
    fn a_module_is_turned_over_with_the_logs_pages_in_the_file() {
        let (_d, path) = copied("modules_config.db");
        let first = read(&path).unwrap();
        let before = named(&first);
        let scoped = scope(&path);
        assert!(
            !scoped.is_empty(),
            "the fixture names apps the modules are shown in"
        );

        set_enabled(&path, "com.example.gamma", true).unwrap();
        assert_eq!(
            named(&read(&path).unwrap()),
            [
                ("com.example.alpha", Some(true)),
                ("com.example.gamma", Some(true)),
                ("com.example.walonly", Some(true)),
                ("com.example.beta", Some(false)),
                ("com.example.walon", Some(false)),
                ("com.example.nostate", None),
                ("com.example.otheruser", None),
            ],
            "the one turned over, and no other row with it"
        );
        assert_eq!(
            scope(&path),
            scoped,
            "the apps a module is shown in are not turned with it"
        );

        set_enabled(&path, "com.example.gamma", false).unwrap();
        assert_eq!(
            named(&read(&path).unwrap()),
            before,
            "and turning it back leaves the list as it was"
        );
        assert_eq!(scope(&path), scoped);
    }

    #[test]
    fn a_module_with_no_state_of_its_own_is_turned_over() {
        let (_d, path) = copied("modules_config.db");
        assert_eq!(
            enabled(&read(&path).unwrap(), "com.example.nostate"),
            None,
            "no row to begin with"
        );
        set_enabled(&path, "com.example.nostate", true).unwrap();
        assert_eq!(
            row(&path, "com.example.nostate"),
            Some(true),
            "the row the write made, read back"
        );
        assert_eq!(
            named(&read(&path).unwrap()),
            [
                ("com.example.alpha", Some(true)),
                ("com.example.nostate", Some(true)),
                ("com.example.walonly", Some(true)),
                ("com.example.beta", Some(false)),
                ("com.example.gamma", Some(false)),
                ("com.example.walon", Some(false)),
                ("com.example.otheruser", None),
            ],
            "the module among those the next start loads, and the rest as they were"
        );
        set_enabled(&path, "com.example.nostate", false).unwrap();
        assert_eq!(
            row(&path, "com.example.nostate"),
            Some(false),
            "and the row turned back over"
        );
    }

    #[test]
    fn the_log_goes_into_the_file_with_the_write() {
        let (_d, path) = copied("modules_config.db");
        assert!(
            log_path(&path).exists(),
            "the daemon left its last change in the log beside the file"
        );
        set_enabled(&path, "com.example.alpha", false).unwrap();
        assert!(
            !log_path(&path).exists(),
            "the log is checkpointed into the file as SQLite closes it"
        );
        assert!(
            !beside(&path, "-shm").exists(),
            "and the memory it shared goes with it"
        );
        assert_eq!(
            enabled(&read(&path).unwrap(), "com.example.alpha"),
            Some(false),
            "and the turn is in the file alone"
        );
    }

    #[test]
    fn the_copy_beside_a_turned_database_is_the_one_before_it() {
        let (_d, path) = copied("modules_config.db");
        let first = read(&path).unwrap();
        set_enabled(&path, "com.example.alpha", false).unwrap();
        let kept = read(&beside(&path, BACKUP)).expect("the copy the write left");
        assert_eq!(
            named(&kept),
            named(&first),
            "the state every module had before the write"
        );
    }

    #[test]
    fn turning_a_module_to_what_it_already_is_writes_nothing() {
        let (_d, path) = copied("modules_config.db");
        let first = read(&path).unwrap();
        let file = std::fs::read(&path).unwrap();
        set_enabled(&path, "com.example.alpha", true).unwrap();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            file,
            "the database as it was, byte for byte"
        );
        assert_eq!(
            named(&read(&path).unwrap()),
            named(&first),
            "the list it holds"
        );
        assert!(
            !beside(&path, BACKUP).exists(),
            "with nothing to undo, since nothing was written"
        );
    }

    #[test]
    fn a_list_longer_than_a_page_is_turned_over_too() {
        let (_d, path) = copied("many.db");
        set_enabled(&path, "com.example.m001", true).unwrap();
        let modules = read(&path).unwrap();
        assert_eq!(enabled(&modules, "com.example.m001"), Some(true));
        assert_eq!(
            modules.iter().filter(|m| m.enabled == Some(true)).count(),
            201,
            "and no other row turned"
        );
    }

    #[test]
    fn an_older_configuration_of_one_table_is_turned_over_too() {
        let (_d, path) = copied("legacy.db");
        set_enabled(&path, "com.example.epsilon", true).unwrap();
        assert_eq!(
            named(&read(&path).unwrap()),
            [
                ("com.example.delta", Some(true)),
                ("com.example.epsilon", Some(true)),
                ("com.example.zeta", Some(true)),
            ],
            "the row carries both the name and the state"
        );
    }
}
