//! AERA plugin packages: their manifest, their Ed25519 signature, and the
//! catalogue of `.aerap` files a recovery can see.
//!
//! The package format is the one AERA plugins ship in: a ZIP holding
//! `plugin.json`, one payload named by the manifest, and optionally the
//! manifest's signature in `plugin.json.sig`. Only the package and signature
//! checks live here; running a plugin belongs to a later layer.

use anyhow::{Context, Result, bail, ensure};
use ring::{digest, signature};
use serde_json::Value;
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::fd::AsRawFd,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

/// The directory under shared storage that holds plugin packages.
pub const DIRECTORY: &str = "Skyward/plugin";

const LIMIT: u64 = 512 << 20;
const RUNTIME_EXPANDED_LIMIT: u64 = 512 << 20;
const MANIFEST_LIMIT: u64 = 64 << 10;
const FONT_LIMIT: u64 = 32 << 20;
const MAX_COMMANDS: usize = 8;
const DIRECTORY_LIMIT: usize = 512;
const PACKAGE_LIMIT: usize = 32;
const KEY: &str = "16ee367dd2d7ae19a0d162fb7166e0f7692de0ed28794d445eedad086e4873e9";
const EXEC: &str = "usr/bin/aera-plugin";
const BROWSER_EXEC: &str = "usr/bin/aera-browser-worker";
const RETROARCH_EXEC: &str = "usr/bin/retroarch";

/// What an AERA package is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Ui,
    Browser,
    RetroArch,
    Gallery,
    Telegram,
    Font,
    Unsupported,
}

impl Kind {
    fn executable(self) -> Option<&'static str> {
        match self {
            Self::Ui => Some(EXEC),
            Self::Browser => Some(BROWSER_EXEC),
            Self::RetroArch => Some(RETROARCH_EXEC),
            Self::Gallery | Self::Telegram | Self::Font | Self::Unsupported => None,
        }
    }

    pub fn launchable(self) -> bool {
        !matches!(self, Self::Telegram | Self::Unsupported)
    }

    fn isolated(self) -> bool {
        matches!(self, Self::Browser | Self::RetroArch)
    }
}

/// A console command a Host API 2 plugin offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsoleCommand {
    pub name: String,
    pub executable: String,
}

/// What a package's manifest says about the plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plugin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub kind: Kind,
    pub official: bool,
    pub permissions: Vec<String>,
    pub commands: Vec<ConsoleCommand>,
    pub font_family: Option<String>,
    pub executable: Option<String>,
    pub payload: &'static str,
    pub download_storage: bool,
    pub audio_output: bool,
    pub read_only_storage: bool,
    pub manifest_hash: [u8; 32],
    pub payload_hash: [u8; 32],
    pub expanded_hash: [u8; 32],
    pub packed: u64,
    pub expanded: u64,
    pub members: u64,
}

impl Plugin {
    pub fn has_permission(&self, name: &str) -> bool {
        self.permissions.iter().any(|item| item == name)
    }

    pub fn executable_path(&self) -> Option<&str> {
        self.executable.as_deref().or_else(|| self.kind.executable())
    }
}

fn hex<const SIZE: usize>(text: &str) -> Result<[u8; SIZE]> {
    ensure!(
        text.len() == SIZE * 2 && text.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "invalid hex field"
    );
    let mut out = [0; SIZE];
    for (index, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16)?;
    }
    Ok(out)
}

fn hash(bytes: &[u8]) -> [u8; 32] {
    digest::digest(&digest::SHA256, bytes).as_ref().try_into().unwrap()
}

fn verify(manifest: &[u8], signed: &[u8], key: &[u8]) -> Result<bool> {
    let signed = hex::<64>(std::str::from_utf8(signed)?.trim())?;
    Ok(signature::UnparsedPublicKey::new(&signature::ED25519, key)
        .verify(manifest, &signed)
        .is_ok())
}

fn valid_console_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name.as_bytes()[0].is_ascii_lowercase()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

fn valid_console_executable(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 200
        && !path.starts_with('/')
        && !path.ends_with('/')
        && path.split('/').all(|part| {
            !matches!(part, "" | "." | "..")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        })
}

fn sanitize_description(raw: &str) -> String {
    let cleaned: String = raw.chars().filter(|c| !c.is_control() || *c == '\n').collect();
    if cleaned.len() <= 512 {
        return cleaned;
    }
    let mut end = 512;
    while end > 0 && !cleaned.is_char_boundary(end) {
        end -= 1;
    }
    cleaned[..end].to_owned()
}

fn localized_metadata(value: &Value, locale: &str, name: &mut String, description: &mut String) {
    let Some(localizations) = value.get("localizations").and_then(Value::as_object) else {
        return;
    };
    let hyphen = locale.replace('_', "-");
    let under = locale.replace('-', "_");
    let short = locale.split(['_', '-']).next().unwrap_or(locale);
    for candidate in [locale, hyphen.as_str(), under.as_str(), short] {
        if let Some(entry) = localizations.get(candidate).and_then(Value::as_object) {
            if let Some(localized_name) = entry
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty() && s.len() <= 192 && !s.chars().any(char::is_control))
            {
                *name = localized_name.to_owned();
            }
            if let Some(localized_desc) = entry.get("description").and_then(Value::as_str) {
                *description = sanitize_description(localized_desc);
            }
            return;
        }
    }
}

fn parse(manifest: &[u8], locale: Option<&str>) -> Result<Plugin> {
    let value: Value = serde_json::from_slice(manifest)?;
    let text = |key| {
        value[key]
            .as_str()
            .filter(|value| !value.is_empty())
            .with_context(|| format!("missing {key}"))
    };
    let number = |key| value[key].as_u64().with_context(|| format!("missing {key}"));
    let mut permissions = Vec::new();
    if let Some(raw_perms) = value.get("permissions").filter(|v| !v.is_null()) {
        let permissions_arr = raw_perms.as_array().context("invalid AERA permissions")?;
        ensure!(permissions_arr.len() <= 16, "too many AERA permissions");
        for item in permissions_arr {
            let perm = item.as_str().context("invalid AERA permission")?;
            ensure!(
                !perm.is_empty()
                    && perm.len() <= 40
                    && perm
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
                "invalid AERA permission name"
            );
            permissions.push(perm.to_owned());
        }
    }
    let permits = |permission: &str| permissions.iter().any(|item| item == permission);

    let (id, raw_name, version) = (text("id")?, text("name")?, text("version")?);
    let mut name = raw_name.to_owned();
    let mut description = sanitize_description(value.get("description").and_then(Value::as_str).unwrap_or(""));
    if let Some(locale) = locale {
        localized_metadata(&value, locale, &mut name, &mut description);
    }

    let mut commands = Vec::new();
    if let Some(raw_commands) = value.get("commands") {
        let array = raw_commands.as_array().context("invalid AERA commands")?;
        ensure!(array.len() <= MAX_COMMANDS, "too many AERA console commands");
        let mut seen = HashSet::new();
        for item in array {
            let cmd_name = item["name"].as_str().context("missing console command name")?;
            let cmd_exec = item["executable"]
                .as_str()
                .context("missing console command executable")?;
            ensure!(
                valid_console_name(cmd_name) && valid_console_executable(cmd_exec) && seen.insert(cmd_name.to_owned()),
                "invalid AERA console command"
            );
            commands.push(ConsoleCommand {
                name: cmd_name.to_owned(),
                executable: cmd_exec.to_owned(),
            });
        }
    }

    ensure!(number("schema")? == 1, "unsupported AERA package schema");
    let payload = match text("payload")? {
        "runtime.xz" => "runtime.xz",
        "font.ttf" => "font.ttf",
        "font.otf" => "font.otf",
        _ => bail!("unknown AERA package payload"),
    };

    let protocol_version = value.get("protocol_version").and_then(Value::as_u64).unwrap_or(1);
    let raw_exec = value.get("executable").and_then(Value::as_str).unwrap_or("");
    let ui_exec = if raw_exec.is_empty() {
        Some(EXEC)
    } else if valid_console_executable(raw_exec) {
        Some(raw_exec)
    } else {
        None
    };

    let (kind, executable) = match (text("type")?, text("entry")?, number("min_host_api")?, payload) {
        ("ui-runtime", "main", 1..=2, "runtime.xz")
            if protocol_version == 2 && ui_exec.is_some() && permits("display") && permits("touch-input") =>
        {
            (Kind::Ui, ui_exec.map(str::to_owned))
        }
        ("browser-runtime", "browser", 1..=2, "runtime.xz") if permits("network") && permits("display") => {
            (Kind::Browser, None)
        }
        ("app-runtime", "retroarch", 1..=2, "runtime.xz") if permits("display") && permits("touch-input") => {
            (Kind::RetroArch, None)
        }
        ("app-runtime", "gallery", 1..=2, "runtime.xz") if permits("display") && permits("touch-input") => {
            (Kind::Gallery, None)
        }
        ("app-runtime", "telegram", 1..=2, "runtime.xz")
            if permits("network") && permits("encrypted-private-storage") =>
        {
            (Kind::Telegram, None)
        }
        ("theme-extension", "font", 1..=2, "font.ttf" | "font.otf")
            if permissions.is_empty() && protocol_version == 1 && raw_exec.is_empty() =>
        {
            (Kind::Font, None)
        }
        _ => (Kind::Unsupported, None),
    };

    let font_family = value
        .get("font_family")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= 64 && !s.chars().any(char::is_control))
        .map(str::to_owned);

    ensure!(
        (2..=64).contains(&id.len())
            && id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
            && id.as_bytes().last().is_some_and(u8::is_ascii_alphanumeric)
            && id
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'-')),
        "invalid plugin ID"
    );
    ensure!(
        name.len() <= 192
            && version.len() <= 64
            && [name.as_str(), version]
                .into_iter()
                .all(|label| !label.chars().any(char::is_control)),
        "invalid plugin label"
    );
    let packed = number("payload_size")?;
    let limit = if payload == "runtime.xz" { LIMIT } else { FONT_LIMIT };
    ensure!((1..=limit).contains(&packed), "AERA payload exceeds host limits");
    let (expanded, members, expanded_hash) = if payload == "runtime.xz" {
        let (expanded, members) = (number("expanded_size")?, number("member_count")?);
        ensure!(
            (12..=RUNTIME_EXPANDED_LIMIT).contains(&expanded) && (1..=4096).contains(&members),
            "AERA runtime exceeds host limits"
        );
        (expanded, members, hex(text("expanded_sha256")?)?)
    } else {
        (0, 0, [0; 32])
    };

    let download_storage = kind == Kind::Browser && permits("download-storage");
    let audio_output = kind.isolated() && permits("audio-output");
    let read_only_storage = kind == Kind::RetroArch && permits("read-only-storage");

    Ok(Plugin {
        id: id.into(),
        name,
        version: version.into(),
        description,
        kind,
        official: false,
        permissions,
        commands,
        font_family,
        executable,
        payload,
        download_storage,
        audio_output,
        read_only_storage,
        manifest_hash: hash(manifest),
        payload_hash: hex(text("payload_sha256")?)?,
        expanded_hash,
        packed,
        expanded,
        members,
    })
}

fn read_member(zip: &mut zip::ZipArchive<File>, name: &str, limit: u64) -> Result<Vec<u8>> {
    let member = zip.by_name(name)?;
    ensure!(
        member.is_file() && !member.is_symlink() && member.size() <= limit,
        "invalid package member {name}"
    );
    let mut bytes = Vec::new();
    member.take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "oversized package member {name}");
    Ok(bytes)
}

/// One validated plugin package.
pub struct Package {
    pub plugin: Plugin,
}

impl Package {
    pub fn open(path: &Path, allow_unofficial: bool) -> Result<Self> {
        Self::open_localized(path, allow_unofficial, None)
    }

    pub fn open_localized(path: &Path, allow_unofficial: bool, locale: Option<&str>) -> Result<Self> {
        let key = hex::<32>(KEY).expect("the official AERA key is valid");
        Self::open_with_key(path, allow_unofficial, locale, &key)
    }

    /// Open a package against `key`. The production key is the official one;
    /// tests use a key they generate themselves.
    fn open_with_key(path: &Path, allow_unofficial: bool, locale: Option<&str>, key: &[u8]) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let meta = file.metadata()?;
        ensure!(meta.is_file() && meta.len() <= LIMIT + (1 << 20), "invalid AERA package file");
        let mut zip = zip::ZipArchive::new(file)?;
        ensure!(zip.len() <= 16, "unexpected AERA package members");
        let mut names = HashSet::new();
        for name in zip.file_names() {
            if name.ends_with('/') {
                continue;
            }
            ensure!(names.insert(name.to_owned()), "duplicate AERA package member");
        }
        let has_signature = names.contains("plugin.json.sig");
        ensure!(
            names.len() == 2 + usize::from(has_signature),
            "unexpected AERA package members"
        );
        let manifest = read_member(&mut zip, "plugin.json", MANIFEST_LIMIT)?;
        let official = if has_signature {
            read_member(&mut zip, "plugin.json.sig", 4096)
                .ok()
                .and_then(|signed| verify(&manifest, &signed, key).ok())
                .unwrap_or(false)
        } else {
            false
        };
        ensure!(official || allow_unofficial, "AERA manifest signature is not trusted");
        let mut plugin = parse(&manifest, locale)?;
        plugin.official = official;
        if !official && plugin.kind == Kind::Telegram {
            plugin.kind = Kind::Unsupported;
        }
        {
            let payload = zip.by_name(plugin.payload)?;
            ensure!(
                payload.is_file() && !payload.is_symlink() && payload.size() == plugin.packed,
                "invalid AERA payload member"
            );
        }
        Ok(Self { plugin })
    }
}

fn directory(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW)
        .open(path)
}

fn fd_path(file: &File) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

fn plugin_dir(shared: &Path) -> io::Result<File> {
    let mut parent = directory(shared)?;
    for name in DIRECTORY.split('/') {
        parent = directory(&fd_path(&parent).join(name))?;
    }
    Ok(parent)
}

struct Entry {
    filename: std::ffi::OsString,
    plugin: Plugin,
}

/// The packages a scan found, and how many files it skipped.
#[derive(Default)]
pub struct Catalog {
    entries: Vec<Entry>,
    pub rejected: usize,
    pub rejected_unsigned: usize,
    pub truncated: bool,
}

impl Catalog {
    pub fn scan(shared: &Path, allow_unofficial: bool) -> Result<Self> {
        Self::scan_localized(shared, allow_unofficial, None)
    }

    pub fn scan_localized(shared: &Path, allow_unofficial: bool, locale: Option<&str>) -> Result<Self> {
        let mut catalog = Self::default();
        let dir = match plugin_dir(shared) {
            Ok(dir) => dir,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(catalog),
            Err(error) => return Err(error).context("open Skyward plugin directory"),
        };
        let path = fd_path(&dir);
        let mut candidates = Vec::new();
        for (index, entry) in fs::read_dir(&path)?.enumerate() {
            if index == DIRECTORY_LIMIT {
                catalog.truncated = true;
                break;
            }
            let entry = entry?;
            let filename = entry.file_name();
            if !Path::new(&filename).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("aerap")) {
                continue;
            }
            if entry.file_type()?.is_file() {
                candidates.push(filename);
            } else {
                catalog.rejected += 1;
            }
        }
        candidates.sort_unstable();
        catalog.truncated |= candidates.len() > PACKAGE_LIMIT;
        for filename in candidates.into_iter().take(PACKAGE_LIMIT) {
            match Package::open_localized(&path.join(&filename), allow_unofficial, locale) {
                Ok(package) => catalog.entries.push(Entry { filename, plugin: package.plugin }),
                Err(error) => {
                    catalog.rejected += 1;
                    if error.to_string().contains("signature is not trusted") {
                        catalog.rejected_unsigned += 1;
                    }
                }
            }
        }
        catalog.entries.sort_by(|left, right| {
            (&left.plugin.name, &left.plugin.id, &left.plugin.version, &left.filename)
                .cmp(&(&right.plugin.name, &right.plugin.id, &right.plugin.version, &right.filename))
        });
        Ok(catalog)
    }

    pub fn plugins(&self) -> impl Iterator<Item = &Plugin> {
        self.entries.iter().map(|entry| &entry.plugin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::{
        rand::SystemRandom,
        signature::{Ed25519KeyPair, KeyPair},
    };
    use std::io::Write;
    use std::os::unix::fs::symlink;

    fn manifest() -> Value {
        serde_json::json!({
            "schema": 1, "type": "ui-runtime", "entry": "main", "min_host_api": 2, "protocol_version": 2,
            "executable": EXEC, "id": "example", "name": "Example", "version": "1.0",
            "permissions": ["display", "touch-input"], "payload": "runtime.xz", "payload_size": 3,
            "expanded_size": 12, "member_count": 1, "payload_sha256": "0".repeat(64), "expanded_sha256": "0".repeat(64)
        })
    }

    fn write_package(path: &Path, bytes: &[u8], payload: &[u8], signature: Option<&[u8]>) -> Result<()> {
        let mut zip = zip::ZipWriter::new(File::create(path)?);
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        zip.start_file("plugin.json", options)?;
        zip.write_all(bytes)?;
        zip.start_file("runtime.xz", options)?;
        zip.write_all(payload)?;
        if let Some(signature) = signature {
            zip.start_file("plugin.json.sig", options)?;
            zip.write_all(signature)?;
        }
        zip.finish()?;
        Ok(())
    }

    fn key() -> (Ed25519KeyPair, Vec<u8>) {
        let der = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let signer = Ed25519KeyPair::from_pkcs8(der.as_ref()).unwrap();
        let public = signer.public_key().as_ref().to_vec();
        (signer, public)
    }

    #[test]
    fn signature_checks_exact_bytes() -> Result<()> {
        let (signer, public) = key();
        let text = b"{\"schema\":1}";
        let signed = ::hex::encode(signer.sign(text));
        assert!(verify(text, signed.as_bytes(), &public)?);
        assert!(!verify(b"{}", signed.as_bytes(), &public)?);
        assert!(!verify(text, signed.as_bytes(), &hex::<32>(KEY)?)?);
        assert!(verify(text, b"not a signature", &public).is_err());
        Ok(())
    }

    #[test]
    fn manifest_parses_permissions_localization_and_commands() -> Result<()> {
        let manifest = serde_json::json!({
            "schema": 1, "type": "ui-runtime", "entry": "main", "min_host_api": 2, "protocol_version": 2,
            "executable": EXEC, "id": "settings-backup", "name": "Settings Backup", "description": "English",
            "version": "0.2.1",
            "permissions": ["display", "touch-input", "settings-backup", "settings-restore"],
            "commands": [{"name": "aera-settings", "executable": "usr/bin/aera-settings"}],
            "localizations": {"zh_CN": {"name": "设置备份", "description": "备份或恢复设置"}},
            "payload": "runtime.xz", "payload_size": 3, "expanded_size": 12, "member_count": 1,
            "payload_sha256": "0".repeat(64), "expanded_sha256": "0".repeat(64)
        });
        let plugin = parse(&manifest.to_string().into_bytes(), Some("zh-CN"))?;
        assert_eq!(plugin.kind, Kind::Ui);
        assert_eq!(plugin.name, "设置备份");
        assert_eq!(plugin.description, "备份或恢复设置");
        assert!(plugin.has_permission("settings-backup"));
        assert!(!plugin.has_permission("screen-mirror"));
        assert_eq!(plugin.commands.len(), 1);
        assert_eq!(plugin.commands[0].name, "aera-settings");

        let mut custom = manifest.clone();
        custom["permissions"] = serde_json::json!(["display", "touch-input", "network"]);
        custom["description"] = Value::String("x".repeat(400));
        assert_eq!(parse(&custom.to_string().into_bytes(), None)?.kind, Kind::Ui);

        let gallery = serde_json::json!({
            "schema": 1, "type": "app-runtime", "entry": "gallery", "min_host_api": 1,
            "id": "gallery", "name": "AERA Gallery", "version": "1.1.1",
            "permissions": ["display", "touch-input", "read-only-storage"],
            "payload": "runtime.xz", "payload_size": 144, "expanded_size": 99, "member_count": 1,
            "payload_sha256": "0".repeat(64), "expanded_sha256": "0".repeat(64)
        });
        assert_eq!(parse(&gallery.to_string().into_bytes(), None)?.kind, Kind::Gallery);
        Ok(())
    }

    #[test]
    fn packages_need_a_trusted_signature_unless_unofficial_is_allowed() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("example.aerap");
        let (signer, public) = key();
        let bytes = serde_json::to_vec(&manifest())?;
        let signature = ::hex::encode(signer.sign(&bytes));
        write_package(&path, &bytes, b"bad", Some(signature.as_bytes()))?;
        assert!(Package::open_with_key(&path, false, None, &public)?.plugin.official);
        assert!(Package::open_with_key(&path, false, None, &hex::<32>(KEY)?).is_err());
        let unofficial = Package::open_with_key(&path, true, None, &hex::<32>(KEY)?)?;
        assert!(!unofficial.plugin.official);
        write_package(&path, &bytes, b"bad", None)?;
        assert!(Package::open_with_key(&path, false, None, &public).is_err());
        assert!(!Package::open_with_key(&path, true, None, &public)?.plugin.official);
        let mut changed = manifest();
        changed["version"] = "2.0".into();
        let changed = serde_json::to_vec(&changed)?;
        write_package(&path, &changed, b"bad", Some(signature.as_bytes()))?;
        assert!(Package::open_with_key(&path, false, None, &public).is_err());
        Ok(())
    }

    #[test]
    fn a_scan_finds_only_regular_aerap_files_and_respects_the_unofficial_policy() -> Result<()> {
        let root = tempfile::tempdir()?;
        let directory = root.path().join(DIRECTORY);
        fs::create_dir_all(&directory)?;
        let bytes = serde_json::to_vec(&manifest())?;
        write_package(&directory.join("Example.aerap"), &bytes, b"bad", None)?;
        fs::write(directory.join("legacy.toml"), b"legacy")?;
        fs::create_dir(directory.join("folder.aerap"))?;
        symlink(directory.join("Example.aerap"), directory.join("alias.aerap"))?;
        let denied = Catalog::scan(root.path(), false)?;
        assert_eq!(denied.rejected, 3);
        assert_eq!(denied.plugins().count(), 0);
        let allowed = Catalog::scan(root.path(), true)?;
        assert_eq!(allowed.rejected, 2, "the folder and the symlink are not packages");
        assert_eq!(allowed.plugins().count(), 1);
        assert!(!allowed.plugins().next().unwrap().official);
        fs::rename(&directory, root.path().join("moved"))?;
        symlink(root.path().join("moved"), &directory)?;
        assert!(Catalog::scan(root.path(), true).is_err(), "the plugin directory itself is not followed");
        Ok(())
    }

    #[test]
    #[ignore = "set SKYWARD_AERA_FIXTURE to a signed official .aerap package"]
    fn official_package_fixture() -> Result<()> {
        let fixture = std::env::var_os("SKYWARD_AERA_FIXTURE").context("missing official package fixture")?;
        let root = tempfile::tempdir()?;
        let directory = root.path().join(DIRECTORY);
        fs::create_dir_all(&directory)?;
        fs::copy(fixture, directory.join("Official.aerap"))?;
        let catalog = Catalog::scan(root.path(), false)?;
        assert_eq!(catalog.plugins().count(), 1);
        assert!(catalog.plugins().next().unwrap().official);
        Ok(())
    }
}
