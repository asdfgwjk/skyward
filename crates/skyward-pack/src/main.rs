use anyhow::{ensure, Context, Result};
use clap::{Parser, Subcommand};
use sha2::{Digest, Sha256};
use skyward_config::ramdisk as paths;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

mod avb;
mod described;

use skyward_bootimg::{BootImage, Ramdisk};

/// Builds Skyward recovery images from a device's own stock images.
#[derive(Parser)]
#[command(name = "skyward-pack")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Print an image's header and the files in its ramdisk.
    List { image: PathBuf },
    /// Write one ramdisk file to stdout.
    Cat { image: PathBuf, path: String },
    /// Unpack and pack an image's ramdisk unchanged, to check that a rebuilt
    /// archive keeps every entry.
    Repack { image: PathBuf, out: PathBuf },
    /// Join a kernel and another image's ramdisk into one boot image.
    Boot {
        /// Image holding the kernel (the device's boot partition).
        #[arg(long)]
        kernel: PathBuf,
        /// Image holding the ramdisk.
        #[arg(long)]
        ramdisk: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Build a Skyward recovery image on top of the device's stock recovery:
    /// its init, adbd, SELinux policy and libraries stay, the recovery
    /// service becomes Skyward. The image fills the whole partition and ends
    /// in an unsigned AVB footer of its own.
    Recovery {
        /// The device's stock recovery image: the whole partition, as the
        /// phone or a full update package holds it, ending in its AVB footer.
        #[arg(long)]
        stock: PathBuf,
        /// Skyward built for the device (aarch64-linux-android).
        #[arg(long)]
        binary: PathBuf,
        /// The first program of a system installed beside the installed
        /// one, skyward-system-init built for the device and linked
        /// statically.
        #[arg(long)]
        system_init: PathBuf,
        /// The device configuration, devices/<codename>.toml.
        #[arg(long)]
        config: PathBuf,
        /// The UI typeface.
        #[arg(long)]
        font: PathBuf,
        /// The terminal's monospaced typeface.
        #[arg(long)]
        mono: PathBuf,
        /// The monospaced typeface's licence, which goes with it.
        #[arg(long)]
        mono_license: PathBuf,
        /// A file to put in the ramdisk beside the ones the recovery always
        /// adds: `host-path:ramdisk-path:mode`, the mode in octal, as
        /// `./7zz:system/bin/7zz:0755`.
        #[arg(long = "also", value_name = "HOST:RAMDISK:MODE")]
        also: Vec<String>,
        /// A link to add in the ramdisk: `ramdisk-path:target`, as
        /// `system/bin/7z:7zz`.
        #[arg(long = "also-link", value_name = "RAMDISK:TARGET")]
        also_link: Vec<String>,
        /// A host directory to put under a ramdisk folder, keeping each
        /// file's mode: `host-dir:ramdisk-folder`. The folder may be empty
        /// to put the tree at the root. Links are followed and written as
        /// the files they point to.
        #[arg(long = "also-tree", value_name = "HOST:RAMDISK")]
        also_tree: Vec<String>,
        /// A file to leave as the base image has it, whatever this build
        /// would write there: building on another recovery, its own init
        /// rules or MTP rules stay. `--keep prop.default`, for instance.
        #[arg(long = "keep", value_name = "RAMDISK")]
        keep: Vec<String>,
        /// A file to remove from the base image's ramdisk, such as a
        /// component this build no longer carries: `--without
        /// skyward/libskyward_wpe_download.so`.
        #[arg(long = "without", value_name = "RAMDISK")]
        without: Vec<String>,
        /// A folder to remove from the base image's ramdisk, with
        /// everything under it: `--without-tree system/lib`.
        #[arg(long = "without-tree", value_name = "RAMDISK")]
        without_tree: Vec<String>,
        #[arg(long)]
        out: PathBuf,
    },
    /// Print the stock build a device's recovery is made on, as lines of
    /// name=value: its version, where its full update package is, and the
    /// SHA-256 of the recovery partition in that package. Given somewhere
    /// to write it, also take that partition out of the package on its
    /// server, reading only what the partition takes, and write it there
    /// once its SHA-256 is that one.
    Stock {
        /// The device configuration, devices/<codename>.toml.
        #[arg(long)]
        config: PathBuf,
        /// Where to write the stock recovery image.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Take what a device's own partitions say of the programs they carry
    /// out of its stock build's full update package on its server: the
    /// init scripts, the service descriptions, the accounts and the build
    /// properties of each partition that carries such programs, written
    /// under `out` as the partition and then the path in it. Only the
    /// parts of the package that hold these files are downloaded, each
    /// checked against the package's own sum of it.
    Described {
        /// The device configuration, devices/<codename>.toml.
        #[arg(long)]
        config: PathBuf,
        /// A partition to take them out of; vendor, odm and system_ext
        /// when none is named.
        #[arg(long = "partition")]
        partitions: Vec<String>,
        /// The folder to write the files under, which is not there yet.
        #[arg(long)]
        out: PathBuf,
    },
}

fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::List { image } => list(&image),
        Cmd::Cat { image, path } => {
            let rd = Ramdisk::decode(&BootImage::read(&image)?.ramdisk)?;
            let e = rd.find(&path).with_context(|| format!("{path} is not in the ramdisk"))?;
            std::io::stdout().write_all(&e.data)?;
            Ok(())
        }
        Cmd::Repack { image, out } => {
            let mut img = BootImage::read(&image)?;
            img.ramdisk = Ramdisk::decode(&img.ramdisk)?.encode()?;
            write(&out, &img, &img.to_bytes()?)
        }
        Cmd::Boot { kernel, ramdisk, out } => {
            let mut img = BootImage::read(&ramdisk)?;
            img.kernel = BootImage::read(&kernel)?.kernel;
            write(&out, &img, &img.to_bytes()?)
        }
        Cmd::Recovery { stock, binary, system_init, config, font, mono, mono_license, also, also_link, also_tree, keep, without: removed, without_tree, out } => {
            let size = partition_size(&stock)?;
            let mut img = BootImage::read(&stock)?;
            let mut rd = Ramdisk::decode(&img.ramdisk)?;
            // A stock recovery ramdisk has no third-party tree; refuse to build
            // on top of another custom recovery.
            if let Some(e) = rd.entries.iter().find(|e| e.name == "FFiles" || e.name.starts_with("twres")) {
                anyhow::bail!("{} holds {}, which is not a stock recovery", stock.display(), e.name);
            }
            let read = |p: &PathBuf| std::fs::read(p).with_context(|| format!("read {}", p.display()));
            skyward_config::DeviceConfig::load(&config)?;
            // What is left as the base has it: a build on another recovery
            // keeps that recovery's own init rules where it says to.
            let kept = |path: &str| keep.iter().any(|k| k == path);
            for path in &removed {
                if path.is_empty() || path.starts_with('/') || path.split('/').any(|part| part.is_empty() || part == "..") {
                    anyhow::bail!("--without names a path inside the ramdisk, not {path:?}");
                }
                if rd.remove(path) {
                    println!("without {path}");
                }
            }
            for prefix in &without_tree {
                let prefix = prefix.trim_matches('/');
                if prefix.is_empty() || prefix.split('/').any(|part| part.is_empty() || part == "..") {
                    anyhow::bail!("--without-tree names a folder inside the ramdisk, not {prefix:?}");
                }
                let before = rd.entries.len();
                let under = format!("{prefix}/");
                rd.entries.retain(|entry| entry.name != prefix && !entry.name.starts_with(&under));
                println!("without tree {prefix} ({} entries)", before - rd.entries.len());
            }
            let put = |rd: &mut Ramdisk, name: &str, mode: u32, data: Vec<u8>| {
                if kept(name) {
                    println!("kept {name}, as the base image has it");
                    Ok(())
                } else {
                    rd.put(name, mode, data)
                }
            };
            rd.replace(paths::RECOVERY, read(&binary)?)?;
            // Install scripts look for the commands a stock recovery lacks
            // among its programs, and its unzip there too, a link to ziptool
            // until it points here; the recovery binary is each of them.
            let (_, recovery) = paths::RECOVERY.rsplit_once('/').expect("the recovery binary is in a folder");
            for command in paths::COMMANDS {
                rd.link(command, recovery)?;
            }
            put(&mut rd, paths::SYSTEM_INIT, 0o755, read(&system_init)?)?;
            put(&mut rd, paths::CONFIG, 0o644, read(&config)?)?;
            put(&mut rd, paths::FONT, 0o644, read(&font)?)?;
            put(&mut rd, paths::MONO, 0o644, read(&mono)?)?;
            put(&mut rd, paths::MONO_LICENSE, 0o644, read(&mono_license)?)?;
            // A stock ramdisk may run logd without any scheduling profiles,
            // and logd stops as soon as it cannot find the one it asks for.
            if rd.find(paths::TASK_PROFILES).is_none() {
                rd.add(paths::TASK_PROFILES, 0o644, TASK_PROFILES.to_vec())?;
            }
            // libprocessgroup asks for /etc/task_profiles.json, not the
            // system partition's copy.  In a recovery ramdisk where /etc is a
            // real directory, put the same profiles there too.
            add_root_task_profiles(&mut rd)?;
            put(&mut rd, paths::MTP_RC, 0o644, MTP_RC.to_vec())?;
            // What the device's configuration asks to be carried besides,
            // such as a real 7-Zip an install script calls.
            for spec in &also {
                let (host, path, mode) = parse_also(spec)?;
                let data = std::fs::read(&host).with_context(|| format!("read {}", host.display()))?;
                println!("also {} ({} bytes) at {path} {mode:o}", host.display(), data.len());
                put(&mut rd, &path, mode, data)?;
            }
            for spec in &also_tree {
                let (host, folder) = spec.split_once(':').with_context(|| format!("{spec} is not HOST:RAMDISK"))?;
                let host = Path::new(host);
                let folder = folder.trim_matches('/');
                if folder.split('/').any(|part| part == "..") {
                    anyhow::bail!("{spec}: the ramdisk folder must stay inside the ramdisk");
                }
                let mut pending = vec![(host.to_path_buf(), folder.to_string())];
                while let Some((dir, prefix)) = pending.pop() {
                    for entry in fs::read_dir(&dir).with_context(|| format!("read {}", dir.display()))? {
                        let entry = entry?;
                        let path = entry.path();
                        let meta = fs::metadata(&path).with_context(|| format!("stat {}", path.display()))?;
                        let name = entry.file_name().to_string_lossy().into_owned();
                        let target = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
                        if meta.is_dir() {
                            pending.push((path, target));
                        } else {
                            let mode = (meta.permissions().mode() & 0o777) as u32;
                            let data = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
                            println!("also tree {} ({} bytes) at {target} {mode:o}", path.display(), data.len());
                            put(&mut rd, &target, mode, data)?;
                        }
                    }
                }
            }
            for spec in &also_link {
                let (path, target) = parse_also_link(spec)?;
                println!("also link {path} -> {target}");
                rd.link(&path, &target)?;
            }
            // OPLUS's stock recovery counts five minutes from its start and
            // then reboots the phone, so that a recovery left waiting does
            // not stay: the stock init starts phoenix_recovery, which runs
            // that clock and the reboot. A recovery someone uses has no such
            // clock. The line that starts the service is left out, and the
            // service is marked disabled as well, since it is of the default
            // class the rules start.
            let rules = rd.find(paths::INIT_RC).map(|entry| entry.data.clone()).filter(|_| !kept(paths::INIT_RC));
            if let Some(rules) = rules {
                let without = without_service(&rules, "phoenix_recovery");
                if without != rules {
                    rd.replace(paths::INIT_RC, without)?;
                }
            }
            // On an unlocked device adbd keeps root when ro.secure is 0 and
            // lets any computer in without authorization when ro.adb.secure is
            // 0; the stock file's own lines for these are left out below, so
            // only what is set here is read for them. update_engine refuses a
            // package built before the recovery itself unless both of the last
            // two are set; the recovery checks packages against the installed
            // system instead.
            if kept(paths::PROP_DEFAULT) {
                println!("kept {}, as the base image has it", paths::PROP_DEFAULT);
            } else {
                let stock_props = &rd
                    .find(paths::PROP_DEFAULT)
                    .with_context(|| format!("{} is not in the ramdisk", paths::PROP_DEFAULT))?
                    .data;
                let drop: Vec<&str> = BUILD_VERSION.iter().chain(REPLACED.iter()).copied().collect();
                let mut props = without(stock_props, &drop);
                props.extend_from_slice(b"\nro.secure=0\nro.adb.secure=0\nro.debuggable=1\nro.ota.allow_downgrade=true\n");
                rd.replace(paths::PROP_DEFAULT, props)?;
            }
            // The stock recovery kernel unpacks this LZ4 legacy stream.  Its
            // gzip path was absent on this phone: an earlier build whose
            // ramdisk was gzip-compressed rebooted at the bootloader/initramfs
            // stage.  Keep the stock framing and the compressed-ratio setting
            // in `encode`.
            img.ramdisk = rd.encode()?;
            let bytes = img.to_bytes()?;
            // The bootloader holds the rollback index of each partition
            // against the one stored on the phone: the stock recovery set
            // the bar the built recovery has to keep up with, as an index
            // below it is refused as a rollback even unlocked.
            let rollback_index = avb::stock_rollback_index(&std::fs::read(&stock).with_context(|| format!("read {}", stock.display()))?)
                .with_context(|| format!("{} has no vbmeta image the rollback index is read of", stock.display()))?;
            write(&out, &img, &avb::footed(&bytes, "recovery", size, &Sha256::digest(&bytes), rollback_index)?)
        }
        Cmd::Stock { config, out } => {
            let stock = skyward_config::DeviceConfig::load(&config)?.stock.with_context(|| format!("{} names no stock build", config.display()))?;
            println!("version={}\npackage={}\nrecovery={}", stock.version, stock.package, stock.recovery);
            match out {
                Some(out) => take_stock_recovery(&stock, &out),
                None => Ok(()),
            }
        }
        Cmd::Described { config, partitions, out } => {
            let stock = skyward_config::DeviceConfig::load(&config)?.stock.with_context(|| format!("{} names no stock build", config.display()))?;
            let partitions = if partitions.is_empty() { skyward_programs::phone::PARTITIONS.map(str::to_string).to_vec() } else { partitions };
            described::take(&stock.package, &partitions, &out)
        }
    }
}

/// The partition a recovery is made on, as a full update package names it.
const RECOVERY: &str = "recovery";

/// Take the recovery partition out of the stock build's full update package
/// on its server, reading only what that partition takes of it, and write it
/// to `out` once its SHA-256 is the one the configuration names.
fn take_stock_recovery(stock: &skyward_config::Stock, out: &Path) -> Result<()> {
    let parent = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent).with_context(|| format!("make {}", parent.display()))?;
    // Taken out beside where it goes, so it is moved there whole.
    let work = tempfile::Builder::new().prefix(".stock").tempdir_in(parent).with_context(|| format!("make a folder in {}", parent.display()))?;
    let payload = unpayload::Payload::open_url(&stock.package).with_context(|| format!("open {}", stock.package))?;
    let options = unpayload::ExtractOptions { output_dir: work.path().to_path_buf(), partitions: vec![RECOVERY.into()], ..Default::default() };
    let report = |event: unpayload::Event<'_>| match event {
        unpayload::Event::Started { partitions } => {
            for (name, bytes) in partitions {
                println!("taking {name} out of the package: {bytes} bytes");
            }
        }
        unpayload::Event::Extracted(image) => println!("took {} out: {} bytes", image.partition, image.size),
        unpayload::Event::Progress { .. } => {}
    };
    let taken = payload.extract(&options, &report).with_context(|| format!("take {RECOVERY} out of {}", stock.package))?;
    let image = taken.iter().find(|i| i.partition == RECOVERY).with_context(|| format!("{} holds no {RECOVERY} partition", stock.package))?;
    let sum = hex::encode(image.sha256.as_deref().context("the package's own sum of the image was not checked")?);
    ensure!(sum == stock.recovery, "the {RECOVERY} partition in {} has the SHA-256 {sum}, where the configuration names {}", stock.package, stock.recovery);
    std::fs::rename(&image.path, out).with_context(|| format!("move {} to {}", image.path.display(), out.display()))?;
    println!("wrote {} ({} bytes), its SHA-256 the one the configuration names", out.display(), image.size);
    Ok(())
}

/// `HOST:RAMDISK:MODE`, as `--also` takes it: the file to read, where in the
/// ramdisk it goes and with what mode, in octal.
fn parse_also(spec: &str) -> Result<(PathBuf, String, u32)> {
    let (rest, mode) = spec.rsplit_once(':').with_context(|| format!("{spec} is not host:ramdisk:mode"))?;
    let (host, path) = rest.rsplit_once(':').with_context(|| format!("{spec} is not host:ramdisk:mode"))?;
    ensure!(!host.is_empty(), "{spec} names no file to read");
    ensure!(!path.starts_with('/') && !path.split('/').any(|part| part == ".."), "{path} is not a path from the top of the ramdisk");
    let mode = u32::from_str_radix(mode, 8).with_context(|| format!("{mode} is not a mode in octal"))?;
    ensure!(mode <= 0o7777, "{mode:o} is not a file's mode");
    Ok((PathBuf::from(host), path.to_string(), mode))
}

/// `RAMDISK:TARGET`, as `--also-link` takes it: the link to make and what it
/// points at, by a name in the folder it is in.
fn parse_also_link(spec: &str) -> Result<(String, String)> {
    let (path, target) = spec.split_once(':').with_context(|| format!("{spec} is not ramdisk:target"))?;
    ensure!(!path.starts_with('/') && !path.split('/').any(|part| part == ".."), "{path} is not a path from the top of the ramdisk");
    ensure!(!target.is_empty() && !target.contains('/'), "{target} is not a name in the link's folder");
    Ok((path.to_string(), target.to_string()))
}

/// The size of the partition `stock` fills: all of it, as the phone and a
/// full update package hold it, which its AVB footer ends.
fn partition_size(stock: &Path) -> Result<usize> {
    let mut file = File::open(stock).with_context(|| format!("open {}", stock.display()))?;
    let size = file.metadata().with_context(|| format!("stat {}", stock.display()))?.len();
    let mut magic = [0u8; 4];
    if size >= 64 {
        file.seek(SeekFrom::Start(size - 64)).with_context(|| format!("seek in {}", stock.display()))?;
        file.read_exact(&mut magic).with_context(|| format!("read {}", stock.display()))?;
    }
    ensure!(
        &magic == b"AVBf",
        "{} does not end in an AVB footer; give the whole recovery partition, as the phone or a full update package holds it",
        stock.display()
    );
    Ok(usize::try_from(size)?)
}

/// What a recovery image says about the build it is: the version and patch
/// levels of its own ramdisk's system and vendor partition, which are older
/// than those installed beside it whenever the phone has taken an update.
/// The phone's secure services read these to tell the secure world which
/// build is running, and keys the installed system made are refused when
/// they say the wrong one, so they are left out here for the recovery to
/// fill in from the installed system once it has that mounted.
const BUILD_VERSION: [&str; 3] = ["ro.build.version.release", "ro.build.version.security_patch", "ro.vendor.build.security_patch"];

/// What the recovery then sets itself, which a stock file has lines for
/// too; those are left out beside the names above, so nothing of the
/// stock's value is read for them whatever order init takes.
const REPLACED: [&str; 4] = ["ro.secure", "ro.adb.secure", "ro.debuggable", "ro.ota.allow_downgrade"];

/// The scheduling profiles a recovery's programs look up by name. A
/// recovery's cgroup setup mounts no controllers, so of all a system's
/// profiles do, only the timer slack applies here.
const TASK_PROFILES: &[u8] = include_bytes!("task_profiles.json");

/// libprocessgroup reads its profiles from `/etc`, which is a symlink to
/// `/system/etc` on a booted system but a real folder in a recovery ramdisk.
/// When it is a folder, give it the same profiles the system partition copy
/// has.  A symlink already reaches that copy, so leave it alone.
fn add_root_task_profiles(rd: &mut Ramdisk) -> Result<()> {
    const ROOT_TASK_PROFILES: &str = "etc/task_profiles.json";
    if rd.find("etc").is_none_or(|entry| entry.is_dir()) && rd.find(ROOT_TASK_PROFILES).is_none() {
        rd.add(ROOT_TASK_PROFILES, 0o644, TASK_PROFILES.to_vec())?;
    }
    Ok(())
}

/// The init rules that give the USB port file transfer, beside adb or
/// alone, which a stock recovery does not offer.
const MTP_RC: &[u8] = include_bytes!("mtp.rc");

/// A property file without the lines that set any of `names`.
fn without(props: &[u8], names: &[&str]) -> Vec<u8> {
    let mut out = Vec::with_capacity(props.len());
    for line in props.split_inclusive(|b| *b == b'\n') {
        let key = line.split(|b| *b == b'=').next().unwrap_or_default();
        if !names.iter().any(|n| n.as_bytes() == key) {
            out.extend_from_slice(line);
        }
    }
    out
}

/// An init rules file that never starts `service`: the lines that start it
/// are left out, and its definition is marked `disabled`, so that a class
/// the rules start does not take it either.
fn without_service(rules: &[u8], service: &str) -> Vec<u8> {
    let lines: Vec<&[u8]> = rules.split_inclusive(|b| *b == b'\n').collect();
    let mut out = Vec::with_capacity(rules.len() + 16);
    for (i, line) in lines.iter().enumerate() {
        let text = line_without_newline(line);
        let mut words = words_of(text);
        let first = words.next();
        let second = words.next();
        if first == Some(&b"start"[..]) && second == Some(service.as_bytes()) {
            continue;
        }
        out.extend_from_slice(line);
        if first == Some(&b"service"[..]) && second == Some(service.as_bytes()) && !says_disabled(&lines[i + 1..]) {
            if !line.ends_with(b"\n") {
                out.push(b'\n');
            }
            out.extend_from_slice(b"    disabled\n");
        }
    }
    out
}

/// Whether the service definition the lines belong to says it is disabled:
/// its option lines are the indented ones, up to the first that is not.
fn says_disabled(lines: &[&[u8]]) -> bool {
    for line in lines {
        let text = line_without_newline(line);
        if text.is_empty() || text.starts_with(b"#") {
            continue;
        }
        if !text.starts_with(b" ") && !text.starts_with(b"\t") {
            return false;
        }
        if words_of(text).next() == Some(&b"disabled"[..]) {
            return true;
        }
    }
    false
}

/// A line without the newline that ends it, and the carriage return before
/// it if there is one.
fn line_without_newline(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\n").map(|line| line.strip_suffix(b"\r").unwrap_or(line)).unwrap_or(line)
}

/// The words of a line, its blanks taken as separators.
fn words_of(text: &[u8]) -> impl Iterator<Item = &[u8]> {
    text.split(|b| *b == b' ' || *b == b'\t').filter(|word| !word.is_empty())
}

/// Write `bytes`, the image `img` makes, to `out`.
fn write(out: &Path, img: &BootImage, bytes: &[u8]) -> Result<()> {
    std::fs::write(out, bytes).with_context(|| format!("write {}", out.display()))?;
    println!(
        "wrote {} ({} bytes kernel, {} bytes ramdisk, {} bytes in all)",
        out.display(),
        img.kernel.len(),
        img.ramdisk.len(),
        bytes.len()
    );
    Ok(())
}

fn list(image: &Path) -> Result<()> {
    let img = BootImage::read(image)?;
    let h = &img.header;
    println!(
        "header v{}  kernel {} bytes  ramdisk {} bytes  {:?}",
        h.header_version(),
        img.kernel.len(),
        img.ramdisk.len(),
        h.osversionpatch
    );
    if img.ramdisk.is_empty() {
        return Ok(());
    }
    let rd = Ramdisk::decode(&img.ramdisk)?;
    for e in &rd.entries {
        println!("{:06o} {:>5}:{:<5} {:>10}  {}", e.mode, e.uid, e.gid, e.data.len(), e.name);
    }
    println!("{} entries", rd.entries.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use skyward_bootimg::Entry;

    #[test]
    fn the_lines_that_set_a_name_are_the_only_ones_left_out() {
        let props = b"ro.build.id=TQ\nro.build.version.release=13\nro.build.version.release_or_codename=13\nro.product.name=ishtar\n\
ro.vendor.build.security_patch=2026-10-01\nro.vendor.build.security_patch_level=1\n";
        let out = without(props, &BUILD_VERSION);
        let text = String::from_utf8(out).expect("property files are text");
        assert!(!text.contains("ro.build.version.release=13"));
        assert!(!text.contains("ro.vendor.build.security_patch=2026-10-01"), "the vendor partition's patch level is left out too");
        assert!(text.contains("ro.build.version.release_or_codename=13"), "a longer name is left alone");
        assert!(text.contains("ro.vendor.build.security_patch_level=1"), "a longer name is left alone");
        assert!(text.contains("ro.build.id=TQ") && text.contains("ro.product.name=ishtar"));
    }

    #[test]
    fn a_real_etc_folder_gets_the_task_profiles_at_the_root() {
        let entry = |name: &str, mode: u32, data: &[u8]| Entry {
            name: name.to_string(),
            mode,
            uid: 0,
            gid: 0,
            mtime: 0,
            nlink: if mode & 0o170000 == 0o040000 { 2 } else { 1 },
            dev: (0, 0),
            rdev: (0, 0),
            data: data.to_vec(),
        };
        let mut folder = Ramdisk { entries: vec![entry("etc", 0o040755, b"")] };
        add_root_task_profiles(&mut folder).unwrap();
        assert!(folder.find("etc/task_profiles.json").is_some(), "a real /etc folder gets the profiles libprocessgroup reads");

        let mut link = Ramdisk { entries: vec![entry("etc", 0o120755, b"/system/etc")] };
        add_root_task_profiles(&mut link).unwrap();
        assert!(link.find("etc/task_profiles.json").is_none(), "a symlink already reaches the system partition copy");

        let mut absent = Ramdisk { entries: Vec::new() };
        add_root_task_profiles(&mut absent).unwrap();
        assert!(absent.find("etc/task_profiles.json").is_some(), "a ramdisk without /etc gets one with the profiles");
    }

    #[test]
    fn the_profiles_name_all_the_recovery_asks_for() {
        let profiles: serde_json::Value = serde_json::from_slice(TASK_PROFILES).expect("the profiles are JSON");
        let names = |key: &str| -> Vec<String> {
            profiles[key].as_array().expect("a list").iter().map(|p| p["Name"].as_str().expect("a name").to_string()).collect()
        };
        let (plain, aggregate) = (names("Profiles"), names("AggregateProfiles"));
        // What libprocessgroup asks for when a program sets its scheduling
        // policy, and what the recovery's own init scripts give logd.
        let asked = [
            "SCHED_SP_DEFAULT",
            "SCHED_SP_BACKGROUND",
            "SCHED_SP_FOREGROUND",
            "SCHED_SP_TOP_APP",
            "SCHED_SP_SYSTEM",
            "SCHED_SP_RT_APP",
            "CPUSET_SP_DEFAULT",
            "CPUSET_SP_BACKGROUND",
            "CPUSET_SP_FOREGROUND",
            "CPUSET_SP_TOP_APP",
            "CPUSET_SP_SYSTEM",
            "CPUSET_SP_RESTRICTED",
            "BlkIOBackground",
            "BlkIOForeground",
            "ServiceCapacityLow",
        ];
        for name in asked {
            assert!(plain.iter().chain(&aggregate).any(|n| n == name), "{name} is missing");
        }
        for a in profiles["AggregateProfiles"].as_array().expect("a list") {
            for part in a["Profiles"].as_array().expect("a list") {
                let part = part.as_str().expect("a name");
                assert!(plain.iter().any(|n| n == part), "{} is made of {part}, which is not a profile", a["Name"]);
            }
        }
    }

    #[test]
    fn an_extra_file_is_read_as_host_ramdisk_and_mode() {
        assert_eq!(parse_also("./7zz:system/bin/7zz:0755").unwrap(), (PathBuf::from("./7zz"), "system/bin/7zz".to_string(), 0o755));
        assert!(parse_also("/etc/passwd:etc/passwd:0644").is_ok(), "an absolute host path is fine");
        assert!(parse_also("7zz:/system/bin/7zz:0755").is_err(), "an absolute ramdisk path is not");
        assert!(parse_also("7zz:../7zz:0755").is_err(), "a path out of the ramdisk is not");
        assert!(parse_also("7zz:system/bin/7zz:999").is_err(), "a mode that is not octal is not");
        assert!(parse_also("7zz").is_err(), "a file with no place is not");
    }

    #[test]
    fn an_extra_link_points_at_a_name_beside_it() {
        assert_eq!(parse_also_link("system/bin/7z:7zz").unwrap(), ("system/bin/7z".to_string(), "7zz".to_string()));
        assert!(parse_also_link("system/bin/7z:../recovery").is_err(), "a target in another folder is not");
        assert!(parse_also_link("/7z:7zz").is_err());
    }

    #[test]
    fn the_partition_is_as_large_as_a_stock_image_ending_in_its_footer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("recovery.img");
        let mut whole = vec![0u8; 8192];
        whole[8192 - 64..8192 - 60].copy_from_slice(b"AVBf");
        std::fs::write(&path, &whole).unwrap();
        assert_eq!(partition_size(&path).unwrap(), 8192);
        std::fs::write(&path, &whole[..8000]).unwrap();
        assert!(partition_size(&path).is_err(), "an image cut short of its partition's end");
        std::fs::write(&path, b"AVBf").unwrap();
        assert!(partition_size(&path).is_err(), "too short to end in a footer");
    }

    #[test]
    fn a_service_the_stock_init_started_is_never_started() {
        let rules = b"on init\n    start servicemanager\n    start phoenix_recovery\n    # start phoenix_recovery\n    class_start default\n\nservice servicemanager /system/bin/servicemanager\n    class core\n\nservice phoenix_recovery /system/bin/phoenix_recovery\n    critical\n    seclabel u:r:recovery:s0\n";
        let out = without_service(rules, "phoenix_recovery");
        let out = String::from_utf8(out).unwrap();
        assert_eq!(
            out,
            "on init\n    start servicemanager\n    # start phoenix_recovery\n    class_start default\n\nservice servicemanager /system/bin/servicemanager\n    class core\n\nservice phoenix_recovery /system/bin/phoenix_recovery\n    disabled\n    critical\n    seclabel u:r:recovery:s0\n"
        );
    }

    #[test]
    fn a_service_already_disabled_is_not_disabled_twice() {
        let rules = b"service x /system/bin/x\n    disabled\n    critical\n";
        assert_eq!(without_service(rules, "x"), rules.to_vec());
    }

    #[test]
    fn a_file_without_a_last_newline_keeps_its_last_line() {
        let out = without(b"a=1\nro.build.version.release=13", &BUILD_VERSION);
        assert_eq!(out, b"a=1\n");
        let kept = without(b"a=1\nb=2", &BUILD_VERSION);
        assert_eq!(kept, b"a=1\nb=2");
    }
}
