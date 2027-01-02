use anyhow::{anyhow, Context, Result};
use clap::{Parser, Subcommand};
use skyward_config::{ramdisk, DeviceConfig};
#[cfg(target_os = "android")]
use skyward_programs::secure::Started;
use skyward_sys::{bcb, Power};
use skyward_vab::SnapshotState;
use std::path::{Path, PathBuf};

#[cfg(target_os = "android")]
mod backup;
mod bt;
mod btpair;
#[allow(dead_code, clippy::all)]
#[cfg(target_os = "android")]
mod decrypt;
#[cfg(target_os = "android")]
mod apps;
#[cfg(target_os = "android")]
mod audio_bridge;
#[cfg(target_os = "android")]
mod browser;
mod media;
#[cfg(target_os = "android")]
mod cellular;
mod appstate;
mod fast_charge;
mod fetch;
mod fingerprint;
mod fileserve;
mod filework;
#[cfg(target_os = "android")]
mod haptics;
#[cfg(target_os = "android")]
mod input;
#[cfg(target_os = "android")]
mod keys;
#[cfg(target_os = "android")]
mod merge;
#[cfg(any(target_os = "android", test))]
mod modules;
#[cfg(target_os = "android")]
mod partition;
#[cfg(target_os = "android")]
mod partwork;
#[cfg(target_os = "android")]
mod pty;
#[cfg(target_os = "android")]
mod readings;
#[cfg(target_os = "android")]
mod relabel;
#[cfg(any(target_os = "android", test))]
mod reset;
#[cfg(target_os = "android")]
mod root;
#[cfg(target_os = "android")]
mod secure;
#[cfg(target_os = "android")]
mod services;
#[cfg(target_os = "android")]
mod settings;
#[cfg(target_os = "android")]
mod credential;
#[cfg(target_os = "android")]
mod systems;
#[cfg(target_os = "android")]
mod ui;
mod vbmeta;
#[cfg(target_os = "android")]
mod updates;
#[cfg(any(target_os = "android", test))]
mod waveform;
#[cfg(target_os = "android")]
mod wipe;
#[cfg(target_os = "android")]
mod wlan;

#[derive(Parser)]
#[command(name = "skyward", version, about = "Skyward recovery")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Print what the About page shows, plus a partition summary.
    Info {
        /// Device configuration, e.g. devices/nezha.toml.
        #[arg(long)]
        config: String,
    },
    /// Print the suffix of the slot the phone runs from and, where the
    /// phone's boot control runs, what it holds of each slot.
    Slot,
    /// List modules in dependency load order from a source directory.
    Modules {
        #[arg(long, default_value = "/vendor/lib/modules")]
        source: String,
    },
    /// Load kernel modules and their dependencies from the configured
    /// sources; with no names, the configuration's own list.
    Load {
        #[arg(long, default_value = "/skyward/device.toml")]
        config: String,
        names: Vec<String>,
    },
    /// Run as the recovery service (what init starts as /system/bin/recovery).
    Recovery,
    /// Reboot through init: system, recovery, fastboot, bootloader, edl, or
    /// off.
    Reboot { target: String },
    /// Print the bootloader control block in misc.
    Bcb,
    /// Print the logical partition metadata in super.
    Lp {
        /// The super partition, or an image of its start.
        #[arg(long = "super", default_value = "/dev/block/by-name/super")]
        super_dev: PathBuf,
        /// Metadata slot: 0 for _a, 1 for _b. Defaults to the booted slot.
        #[arg(long)]
        slot: Option<u32>,
    },
    /// Tell what a package or image is, the way the installer reads it.
    Identify { file: PathBuf },
    /// Discard all a block device holds and write zeros over its start, as
    /// a factory reset erases the data partition.
    #[cfg(target_os = "android")]
    Discard { device: PathBuf },
    /// Make a filesystem on a block device, f2fs or ext4, as a factory
    /// reset makes /metadata afresh.
    #[cfg(target_os = "android")]
    Mkfs { device: PathBuf, filesystem: String },
    /// Map the booted slot's partitions from super and mount them read-only.
    Mount,
    /// Unmount what `mount` mounted and remove its device-mapper devices.
    Umount,
    /// Print where an update stands: its state, the slot it came from, each
    /// snapshot as libsnapshot keeps it and as the kernel maps it, and the
    /// kernel's snapshot targets.
    Update,
    /// Merge the update into the slot the phone runs from, starting the
    /// merge where it has not begun, and follow it to its end.
    #[cfg(target_os = "android")]
    Merge,
    /// Keep the configuration's programs that this phone runs, and those
    /// its partitions name for its keys, going until stopped.
    #[cfg(target_os = "android")]
    Services {
        #[arg(long, default_value = "/skyward/device.toml")]
        config: String,
    },
    /// Print what the installed system's partitions say to do to use the
    /// phone's keys, in order, and do none of it. A build of the hardware
    /// the phone's init names as the phone starts is named first where it
    /// has no name yet.
    #[cfg(target_os = "android")]
    Keys,
    /// List the display connectors, their modes, CRTCs and planes.
    #[cfg(target_os = "android")]
    Kms {
        #[arg(long, default_value = "/dev/dri/card0")]
        card: String,
    },
    /// Play the vibration motor's click once, or the ticks of the screen
    /// going off by the power key, saying how strongly and for how long.
    #[cfg(target_os = "android")]
    Haptic {
        #[arg(long, default_value = "/skyward/device.toml")]
        config: String,
        /// Where on the strength slider, from 0 at its left end to 1 at its
        /// right.
        #[arg(long, default_value_t = skyward_ui::app::SLIDER_START)]
        position: f32,
        /// Play the ticks of the screen going off instead of the click.
        #[arg(long)]
        ticks: bool,
    },
    /// Save what the panel shows, as raw RGBA files cap-000.rgba onwards.
    #[cfg(target_os = "android")]
    Capture {
        out: PathBuf,
        #[arg(long, default_value_t = 1)]
        count: u32,
        /// Pause between captures, in milliseconds.
        #[arg(long, default_value_t = 100)]
        interval: u64,
        #[arg(long, default_value = "/dev/dri/card0")]
        card: String,
    },
    /// Set the system clock from the RTC and the offset Android keeps on
    /// persist, as the recovery does when it starts, and print the time in
    /// China, whose zone the clock keeps until the installed system's is
    /// known or another is chosen.
    #[cfg(target_os = "android")]
    Clock,
    /// Say whether a service has registered with the phone's service
    /// directory, such as android.hardware.security.keymint.IKeyMintDevice/default.
    #[cfg(target_os = "android")]
    Service { name: String },
    /// Report the phone's key service and, given a key directory Android
    /// wrote, unwrap the key it holds and say how long it is.
    #[cfg(target_os = "android")]
    Keymint {
        #[arg(long, default_value = "/metadata/vold/metadata_encryption/key")]
        key: PathBuf,
        /// Report instead what the key service keeps under this name, such
        /// as profile_key_name_decrypt_999.
        #[arg(long)]
        alias: Option<String>,
    },
    /// Say what the phone's credential service answers, which takes no
    /// credential and changes nothing.
    #[cfg(target_os = "android")]
    Gatekeeper,
    /// Say what the phone's weaver says of itself, which reads no slot and
    /// changes nothing.
    #[cfg(target_os = "android")]
    Weaver,
    /// Open the data partition with the key the phone keeps for it, check
    /// it and mount it writable as the phone does, and open each user's
    /// files that open; the owner's shared storage then shows at /sdcard.
    #[cfg(target_os = "android")]
    Data {
        /// What a user would type at their screen lock, where one is set.
        /// A wrong one is counted against that user by the phone's secure
        /// world, the same as a wrong try on the screen itself.
        #[arg(long)]
        credential: Option<String>,
        /// Close the data partition instead, as a factory reset does before
        /// it erases it: every other program holding it ends first.
        #[arg(long, conflicts_with = "credential")]
        close: bool,
    },
    /// Drive the panel and touchscreen with the recovery UI.
    #[cfg(target_os = "android")]
    Ui {
        #[arg(long, default_value = "/skyward/device.toml")]
        config: std::path::PathBuf,
        #[arg(long, default_value = "/skyward/MiSansVF.ttf")]
        font: std::path::PathBuf,
        /// The terminal's monospaced typeface.
        #[arg(long, default_value = "/skyward/KirkMono-Regular.ttf")]
        mono: std::path::PathBuf,
        /// Open on the unlock page instead of the home page.
        #[arg(long)]
        unlock: bool,
        /// After each frame, also write it as raw RGBA to this file.
        #[arg(long)]
        dump: Option<std::path::PathBuf>,
    },
}

/// Whether the binary was started by init as the recovery service rather
/// than as a CLI invocation (such as `/system/bin/recovery weaver` or
/// `/system/bin/recovery --help`). Stock init scripts invoke `recovery`
/// either with no arguments or with a recovery flag such as
/// `--wipe_data_skip_preinstall`.
fn starts_as_recovery(name: &std::ffi::OsStr, args: &[std::ffi::OsString]) -> bool {
    if name != "recovery" {
        return false;
    }
    match args.first().and_then(|arg| arg.to_str()) {
        None => true,
        Some("-h" | "--help" | "-V" | "--version") => false,
        Some(arg) => arg.starts_with("--"),
    }
}

fn main() -> Result<()> {
    // init starts the recovery service by path with no arguments (or a stock
    // recovery flag); subcommands such as `/system/bin/recovery weaver` run
    // through the CLI instead of starting a second recovery service.
    let started_as = std::env::args_os().next().unwrap_or_default();
    let name = Path::new(&started_as).file_name().unwrap_or_default();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if starts_as_recovery(name, &args) {
        return recovery();
    }
    // Install scripts run the commands linked to this binary by their names.
    // The commands install scripts run are timed into the kernel log: what
    // an install spends its minutes on shows there, and what the command
    // was running in, the pipeline it is a part of among it.
    let pipeline = pipeline();
    let started = std::time::Instant::now();
    if let Some(code) = skyward_install::commands::run(name, &args) {
        let said: Vec<String> = args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        let (reading, writing, copied) = skyward_install::commands::spent();
        let raw = if skyward_install::commands::direct() { " raw" } else { "" };
        let _ = skyward_sys::kmsg(&format!(
            "{} {} for {:.1}s (read {:.1}s, write {:.1}s, {} MB{raw}), exit {code} in [{pipeline}]",
            name.to_string_lossy(),
            said.join(" "),
            started.elapsed().as_secs_f64(),
            reading,
            writing,
            copied / 1_000_000u64
        ));
        std::process::exit(code);
    }
    match Cli::parse().cmd {
        Cmd::Info { config } => info(&config),
        Cmd::Slot => slot(),
        Cmd::Modules { source } => modules(&source),
        Cmd::Load { config, names } => {
            let cfg = DeviceConfig::load(&config)?;
            let names = if names.is_empty() { cfg.modules.load.clone() } else { names };
            for path in load_modules(&cfg, &names)? {
                println!("{}", path.display());
            }
            Ok(())
        }
        Cmd::Recovery => recovery(),
        Cmd::Reboot { target } => {
            let p = Power::parse(&target).ok_or_else(|| anyhow!("unknown target {target:?}"))?;
            skyward_sys::power(p)
        }
        Cmd::Bcb => {
            let b = bcb::read(&bcb::misc())?;
            println!("command = {:?}", b.command);
            println!("args    = {:?}", b.args);
            println!("request = {:?}", b.request());
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Discard { device } => skyward_block::erase::discard(&device),
        #[cfg(target_os = "android")]
        Cmd::Mkfs { device, filesystem } => skyward_block::erase::make(&device, &filesystem, &[], false),
        Cmd::Lp { super_dev, slot } => lp(&super_dev, slot),
        Cmd::Update => update(),
        #[cfg(target_os = "android")]
        Cmd::Merge => {
            let slot = booted_slot()?;
            let start = skyward_vab::standing(slot)? == skyward_vab::Standing::Waiting;
            let end = merge::run(slot, start, &mut |m| println!("{m:?}"))?;
            println!("ended {end:?}");
            Ok(())
        }
        Cmd::Identify { file } => identify(&file),
        Cmd::Mount => {
            let mounts = skyward_vab::mount_partitions(booted_slot()?)?;
            for d in &mounts.damaged {
                println!("damaged: {d}");
            }
            for m in &mounts.partitions {
                println!("{:<14} {:<16} {:<18} {}", m.partition, m.device.display(), m.mount_point.display(), m.filesystem);
            }
            Ok(())
        }
        Cmd::Umount => skyward_vab::unmount_partitions(booted_slot()?),
        #[cfg(target_os = "android")]
        Cmd::Services { config } => {
            let slot = booted_slot()?;
            let props = skyward_info::installed_props(slot)?;
            let cfg = DeviceConfig::load(&config)?;
            let services: Vec<Started> = cfg.services.iter().filter(|s| s.runs_on(&props)).cloned().map(Started::from).collect();
            let libraries = secure::libraries()?;
            services::start(&services, libraries.as_deref())?;
            keys::start(&keys::found(slot, libraries.as_deref(), &cfg.keys.leave_out)?.steps?, &module_folders(&cfg)?)?;
            loop {
                std::thread::park();
            }
        }
        #[cfg(target_os = "android")]
        Cmd::Keys => {
            for line in keys::describe(&keys::found(booted_slot()?, secure::libraries_or_none().as_deref(), &[])?.steps?) {
                println!("{line}");
            }
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Kms { card } => {
            print!("{}", skyward_ui::surface::kms::report(&card)?);
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Haptic { config, position, ticks } => {
            let haptics = DeviceConfig::load(&config)?.haptics.context("the configuration describes no vibration motor")?;
            haptics::probe(&haptics, position, ticks)
        }
        #[cfg(target_os = "android")]
        Cmd::Capture { out, count, interval, card } => {
            std::fs::create_dir_all(&out).with_context(|| format!("create {}", out.display()))?;
            for i in 0..count {
                let t0 = std::time::Instant::now();
                let c = skyward_ui::surface::kms::capture(&card)?;
                let path = out.join(format!("cap-{i:03}.rgba"));
                std::fs::write(&path, &c.data).with_context(|| format!("write {}", path.display()))?;
                println!("{} {}x{} in {} ms", path.display(), c.w, c.h, t0.elapsed().as_millis());
                std::thread::sleep(std::time::Duration::from_millis(interval));
            }
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Clock => {
            let ms = skyward_sys::clock::set_from_rtc()?;
            let china = skyward_ui::app::listed(skyward_ui::app::FIRST_ZONE).context("the first zone is one listed")?;
            println!("{}", skyward_ui::fmt::datetime(skyward_ui::Lang::En, (ms / 1000) as i64, skyward_ui::fmt::rules(china)));
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Service { name } => {
            let binder = skyward_binder::driver::Binder::open()?;
            let described = if skyward_binder::service::declared(&binder, &name)? { "described" } else { "not described" };
            let running = match skyward_binder::service::find(&binder, &name)? {
                Some(_) => "registered",
                None => "not registered",
            };
            println!("{name} is {described} and {running}");
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Keymint { key, alias } => {
            let binder = skyward_binder::driver::Binder::open()?;
            let service = skyward_crypto::keymint::KeyMint::open(&binder)?;
            let hw = service.hardware()?;
            println!("keymint {} version {} at security level {} by {}", hw.name, hw.version, hw.security_level, hw.author);
            if let Some(alias) = alias {
                let held = skyward_crypto::keystore2::key_blob(Path::new(skyward_crypto::keystore2::DATABASE), &alias)?;
                println!("{alias} is a key of {} bytes", held.len());
                for (tag, value) in service.authorizations(&held, &[])? {
                    println!("  tag {tag} = {value} ({value:#x})");
                }
                match service.usable(&held, &[]) {
                    Ok(()) => println!("the key service unwraps it and will use it"),
                    Err(e) => println!("the key service will not use it: {e:#}"),
                }
                return Ok(());
            }
            let stored = skyward_crypto::keystore::StoredKey::load(&key)?;
            for (tag, value) in stored.authorizations(&service)? {
                println!("  tag {tag} = {value}");
            }
            let raw = stored.unwrap(skyward_crypto::keystore::Unwrap::Hardware(&service))?;
            println!("{} holds a key of {} bytes", key.display(), raw.len());
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Gatekeeper => {
            let (binder, hardware) = (skyward_binder::driver::Binder::open()?, skyward_binder::driver::Binder::hardware()?);
            let gatekeeper = skyward_crypto::gatekeeper::Gatekeeper::open(&binder, &hardware)?;
            println!("the credential service answers for {}", gatekeeper.serves()?);
            match gatekeeper.version() {
                Ok(Some(version)) => println!("it serves version {version} of that interface"),
                Ok(None) => println!("it numbers its version in its own name"),
                Err(e) => println!("it will not say which version it serves: {e:#}"),
            }
            // A credential belonging to no one, which the secure world
            // cannot recognise and counts against nobody. What comes back
            // says whether the service takes a check at all, apart from
            // whether it recognises what it is given.
            match gatekeeper.verify(NOBODY, &[], &[]) {
                Ok(_) => println!("it took a credential belonging to no one"),
                Err(e) => println!("asked about a credential belonging to no one it says: {e:#}"),
            }
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Weaver => {
            let binder = skyward_binder::driver::Binder::open()?;
            let c = skyward_crypto::weaver::Weaver::open(&binder)?.config()?;
            println!("the weaver has {} slots, keeps keys of {} bytes and values of {} bytes", c.slots, c.key_bytes, c.value_bytes);
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Data { close: true, .. } => {
            wipe::release_data()?;
            println!("the data partition is closed");
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Data { credential, close: false } => {
            use skyward_crypto::data;
            let binder = skyward_binder::driver::Binder::open()?;
            // A partition the phone's table has encrypted in no way opens
            // with no key service.
            let service = match data::keyed()? {
                true => Some(skyward_crypto::keymint::KeyMint::open(&binder)?),
                false => None,
            };
            let opening = data::open_without_credential(service.as_ref())?;
            match &opening.mounted {
                Some(mounted) => {
                    if let Some(checked) = &mounted.checked {
                        print!("{}", checked.said);
                        println!("the check of {} ended with {}", mounted.mapped.display(), checked.status);
                    }
                    println!("{} holds {} at {}", mounted.mapped.display(), mounted.filesystem, data::MOUNT);
                }
                None => println!("{} is mounted already", data::MOUNT),
            }
            let mut closed = opening.closed;
            let asked = closed.iter().find(|c| !c.made_up).map(|c| c.user);
            if let (Some(credential), Some(user), Some(service)) = (&credential, asked, &service) {
                closed = data::unlock(service, &closed, user, credential.as_bytes())?;
            }
            for c in &closed {
                match &c.why {
                    Some(why) => println!("user {}'s own files stay closed: {why}", c.user),
                    None => println!("user {}'s own files stay closed", c.user),
                }
            }
            if closed.is_empty() {
                println!("every user's own files can be read");
            }
            Ok(())
        }
        #[cfg(target_os = "android")]
        Cmd::Ui { config, font, mono, unlock, dump } => {
            let cfg = DeviceConfig::load(&config)?;
            let start = if unlock { skyward_ui::app::Screen::Decrypt } else { skyward_ui::app::Screen::Home };
            // The programs the recovery service started for the phone's
            // keys are read from the partitions again, as it read them;
            // where they do not show, it started none.
            let mut programs = cfg.services.clone();
            match booted_slot().and_then(|slot| keys::found(slot, secure::libraries_or_none().as_deref(), &cfg.keys.leave_out)?.steps) {
                Ok(steps) => programs.extend(keys::programs(&steps)),
                Err(e) => eprintln!("the programs of the phone's keys are not known: {e:#}"),
            }
            // The programs Skyward starts itself are not in the configuration,
            // and `services::pin()` has to know them, or a partition they run
            // from stays busy while an install writes it.
            programs.extend(ourselves(&cfg));
            let kept = settings::read()?;
            skyward_sys::usb::set_adb(kept.adb());
            ui::run(&cfg, &programs, &font, &mono, kept, bcb::Request::default(), start, dump.as_deref())
        }
    }
}

/// The programs Skyward starts on its own, which no configuration lists: the
/// phone's `wpa_supplicant`, and its `logd` where the recovery starts that
/// one from the installed system.
#[cfg(target_os = "android")]
fn ourselves(cfg: &DeviceConfig) -> Vec<skyward_config::Service> {
    let mut out = Vec::new();
    if let Some(wlan) = cfg.wlan.as_ref() {
        out.push(skyward_config::Service::at(wlan.supplicant.clone()));
    }
    if cfg.logd.is_some() && Path::new("/system/bin/logd").exists() {
        out.push(skyward_config::Service::at("/system/bin/logd"));
    }
    out
}

fn booted_slot() -> Result<skyward_vab::Slot> {
    skyward_vab::current_slot()?.context("not an A/B device")
}

fn lp(super_dev: &Path, slot: Option<u32>) -> Result<()> {
    let slot = match slot {
        Some(n) => n,
        None => booted_slot()?.number(),
    };
    let md = skyward_lp::read(super_dev, slot)?;
    let g = md.geometry;
    println!("slot {slot}: version {}.{}, flags {:#x}", md.major_version, md.minor_version, md.header_flags);
    println!(
        "geometry: {} metadata slots of {} bytes, logical block {} bytes",
        g.metadata_slot_count, g.metadata_max_size, g.logical_block_size
    );
    for d in &md.damaged {
        println!("damaged: {d}");
    }
    for d in &md.block_devices {
        println!(
            "device {}: first sector {}, {} bytes, alignment {} offset {}",
            d.partition_name, d.first_logical_sector, d.size, d.alignment, d.alignment_offset
        );
    }
    for gr in &md.groups {
        println!("group {}: max {} bytes", gr.name, gr.maximum_size);
    }
    for p in &md.partitions {
        println!(
            "partition {} group {} attributes {:#x}, {} bytes",
            p.name, md.groups[p.group].name, p.attributes, p.bytes()
        );
        let mut start = 0;
        for e in &p.extents {
            let end = start + e.sectors() - 1;
            match *e {
                skyward_lp::Extent::Linear { device, sector, .. } => {
                    println!("  {start} .. {end} linear {} {sector}", md.block_devices[device].partition_name)
                }
                skyward_lp::Extent::Zero { .. } => println!("  {start} .. {end} zero"),
            }
            start = end + 1;
        }
    }
    Ok(())
}

/// Where the kernel registers the phone's own processors.
#[cfg(target_os = "android")]
const REMOTEPROC: &str = "/sys/class/remoteproc";
/// Where the kernel's firmware loader looks first, and which a recovery's
/// root has no such folder in: pointed at the firmware the phone keeps, so
/// that a processor boots without the request going through ueventd.
#[cfg(target_os = "android")]
const LIB_FIRMWARE: &str = "/lib/firmware";

/// Start the processor whose remoteproc name ends in `-{name}`, and wait for
/// it to say it is running: it boots from its firmware in the background, and
/// the modules loaded after this talk to it as soon as they load.
#[cfg(target_os = "android")]
/// Run the charger's gauge authentication, as the phone's own init would
/// have, now that the partitions it lives on are mounted and the charger's
/// driver is loaded; and switch the charge path on where the driver names
/// a node for it. Without this the OPLUS fuel gauge keeps timing out and
/// the battery's capacity reads zero.
#[cfg(target_os = "android")]
fn authenticate_gauge() -> Result<()> {
    const PROGRAMS: [&str; 3] = ["/vendor/bin/gauge_authenticate", "/odm/bin/gauge_authenticate", "/my_product/bin/gauge_authenticate"];
    let mut ran = false;
    for path in PROGRAMS {
        if !Path::new(path).is_file() {
            continue;
        }
        skyward_sys::kmsg(&format!("the fuel gauge is authenticated by {path}"))?;
        match std::process::Command::new(path).status() {
            Ok(status) => skyward_sys::kmsg(&format!("{path} ended: {status}"))?,
            Err(e) => skyward_sys::kmsg(&format!("{path} did not run: {e:#}"))?,
        }
        ran = true;
        break;
    }
    if !ran {
        skyward_sys::kmsg("no gauge_authenticate on the phone's partitions; the battery level will come from its voltage")?;
    }
    for node in [
        "/sys/class/oplus_chg/battery/charging_enabled",
        "/sys/class/oplus_chg/usb/charger_enable",
        "/sys/class/power_supply/battery/charging_enabled",
    ] {
        if Path::new(node).exists() {
            match std::fs::write(node, "1\n") {
                Ok(()) => skyward_sys::kmsg(&format!("the charge path is on: wrote 1 to {node}"))?,
                Err(e) => skyward_sys::kmsg(&format!("{node} did not take 1: {e}"))?,
            }
        }
    }
    Ok(())
}

fn start_subsystem(name: &str) -> Result<()> {
    // The processor's firmware is asked for by name as it starts, and the
    // loader looks in /lib/firmware before anywhere else.
    if !Path::new(LIB_FIRMWARE).exists() {
        std::fs::create_dir_all("/lib").with_context(|| "make /lib".to_string())?;
        std::os::unix::fs::symlink(FIRMWARE_SHOWN, LIB_FIRMWARE).with_context(|| format!("link {LIB_FIRMWARE}"))?;
    }
    let entries = std::fs::read_dir(REMOTEPROC).with_context(|| format!("read {REMOTEPROC}"))?;
    for entry in entries.flatten() {
        let at = entry.path();
        let said = std::fs::read_to_string(at.join("name")).unwrap_or_default();
        let said = said.trim().to_string();
        if !said.ends_with(&format!("-{name}")) {
            continue;
        }
        let state = at.join("state");
        if std::fs::read_to_string(&state).unwrap_or_default().trim() == "running" {
            skyward_sys::kmsg(&format!("{said} is running already"))?;
            return Ok(());
        }
        std::fs::write(&state, "start").with_context(|| format!("start {said}"))?;
        // Ten seconds is far more than a firmware boot takes, and less than
        // the recovery would spend waiting for something that is not coming.
        for _ in 0..200 {
            if std::fs::read_to_string(&state).unwrap_or_default().trim() == "running" {
                skyward_sys::kmsg(&format!("{said} is running"))?;
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        anyhow::bail!("{said} did not come up");
    }
    anyhow::bail!("no remoteproc is named {name}")
}

/// The folders of the module sources the configuration lists, in the
/// order a module is looked for in them.
#[cfg(target_os = "android")]
fn module_folders(cfg: &DeviceConfig) -> Result<Vec<PathBuf>> {
    cfg.modules.sources.iter().map(|s| skyward_modules::source_dir(s)).collect()
}

/// Load `names` from the module sources the configuration lists.
fn load_modules(cfg: &DeviceConfig, names: &[String]) -> Result<Vec<PathBuf>> {    // A source may keep its modules in more than one layout, as system_dlkm
    // does; every one of them is searched, in the order the source names.
    let dirs = cfg
        .modules
        .sources
        .iter()
        .map(|s| skyward_modules::source_dirs(s))
        .collect::<Result<Vec<_>>>()?
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
    skyward_modules::load(&dirs, names)
}

/// Start the recovery's own logd where it needs libraries of the installed
/// system, make the phone's firmware reachable to its drivers, mount the
/// partitions its own programs and drivers use where it mounts them, load
/// the configured kernel modules, hand the files the phone's init hands
/// over as it boots to their accounts, and start the phone's own programs,
/// read from the partitions just mounted: on the 13 Ultra, the touchscreen
/// driver and the touch processing. Of the programs the configuration
/// names, only those this phone's build of the hardware runs are started.
/// The programs that use the phone's keys come after them, as `found`
/// among the phone's partitions: where what the partitions say could not
/// be made out, the phone's devices are up before that is said.
#[cfg(target_os = "android")]
fn bring_up(cfg: &DeviceConfig, slot: skyward_vab::Slot, found: Result<keys::Found>) -> Result<()> {
    let nodes = skyward_sys::ueventd::apply()?;
    skyward_sys::kmsg(&format!("{nodes} device nodes given the owner their phone describes"))?;
    let props = skyward_info::installed_props(slot)?;
    adopt_installed_version(&props)?;
    // Without logd the phone's own programs still run, and only what they
    // log is lost, so why it did not start goes to the kernel log.
    if let Some(logd) = &cfg.logd
        && let Err(e) = start_logd(logd)
    {
        skyward_sys::kmsg(&format!("logd not started: {e:#}"))?;
    }
    let services: Vec<Started> = cfg.services.iter().filter(|s| s.runs_on(&props)).cloned().map(Started::from).collect();
    // The drivers ask for their firmware by name, and the kernel looks only
    // in folders of its own unless told to pass on what it does not find
    // there to ueventd, which looks in the recovery's firmware folders.
    std::fs::write(FIRMWARE_FALLBACK, "1").with_context(|| format!("write 1 to {FIRMWARE_FALLBACK}"))?;
    if let Some(firmware) = &cfg.firmware {
        mount_firmware(&firmware.partition)?;
    }
    for name in &cfg.partitions.mounted {
        let at = skyward_block::fstab::mount(name)?;
        skyward_sys::kmsg(&format!("{name} is mounted on {}", at.display()))?;
    }
    // The phone's own processors, started before the modules load: a driver
    // that talks to one of them gives up on it after a second, and the
    // charger's fuel gauge answers nothing while the ADSP is off.
    for name in &cfg.subsystems {
        start_subsystem(name)?;
    }
    for path in load_modules(cfg, &cfg.modules.load)? {
        skyward_sys::kmsg(&format!("loaded {}", path.display()))?;
    }
    // The phone's own init runs the charger's gauge authentication from
    // its `on init`, before /vendor is mounted, and the run fails: the fuel
    // gauge then never comes up and every capacity reads zero. Run it here
    // instead, once the partitions and the modules are in, and turn the
    // charge path on where the driver exposes it.
    authenticate_gauge()?;
    // Optional hardware may ride on modules the boot does not require. A
    // missing one is logged and the recovery carries on; the AERA speaker
    // stack is the first user of this.
    for name in &cfg.modules.optional {
        match load_modules(cfg, std::slice::from_ref(name)) {
            Ok(paths) => {
                for path in paths {
                    let _ = skyward_sys::kmsg(&format!("loaded {name} from {}", path.display()));
                }
            }
            Err(e) => {
                let _ = skyward_sys::kmsg(&format!("{name} was not loaded: {e:#}"));
            }
        }
    }
    if !cfg.owners.is_empty() {
        let handed = hand_over(&cfg.owners)?;
        skyward_sys::kmsg(&format!("{handed} of the phone's own files handed to the accounts its init gives them"))?;
    }
    // The programs that use the phone's keys are linked against libraries
    // the recovery's own folder does not hold, so these are in place before
    // any of them starts.
    if let Some(libraries) = &cfg.libraries {
        place_libraries(libraries)?;
    }
    // What the phone describes is known wherever its partitions could be
    // read at all; what they say of its keys may still not be.
    let (described, found) = match found {
        Ok(found) => (found.described, found.steps),
        Err(e) => (Vec::new(), Err(e)),
    };
    // What either service directory has to know of, it has to know before
    // anything registers with it, so both are told of the configuration's
    // programs and of those that use the phone's keys together.
    let key_programs = found.as_deref().map(keys::programs).unwrap_or_default();
    let programs = || services.iter().map(|p| &p.service).chain(&key_programs);
    let hardware: Vec<String> = programs().filter_map(|s| s.ready_hardware_service.clone()).collect();
    if !hardware.is_empty() {
        secure::prepare_hardware_directory(&hardware)?;
        skyward_sys::kmsg("the directory for the phone's hardware services can run")?;
    }
    // A program that registers with the service directory needs the
    // directory to know the phone describes what it registers, and so does
    // the secure element service where the recovery serves it. The WLAN's
    // supplicant registers whenever the WLAN is turned on, and the
    // directory can no longer start again by then: the key service
    // registers with it below, and nothing would register that again.
    let mut registering: Vec<String> = programs().flat_map(|s| s.ready_service.iter().chain(&s.registers).cloned()).collect();
    if found.as_deref().is_ok_and(keys::serves_elements) {
        registering.push(skyward_omapi::SERVICE.to_string());
    }
    registering.extend(cfg.wlan.iter().map(|w| w.service.clone()));
    // A program may register more than the recovery waits for, as the
    // WLAN's supplicant registers its maker's own service beside
    // Android's, and ends where the directory turns one of them away. So
    // the directory is told of all the phone describes, as the phone's
    // own is.
    let mut told = registering.clone();
    told.extend(described.into_iter().filter(|name| !registering.contains(name)));
    if !told.is_empty() {
        secure::publish_descriptions(&told)?;
        skyward_sys::kmsg(&format!("the service directory is told of {} of the phone's own services", told.len()))?;
    }
    let libraries = secure::libraries_or_none();
    if let Some(dir) = &libraries {
        skyward_sys::kmsg(&format!("the phone's own libraries are at {}", dir.display()))?;
    }
    services::start(&services, libraries.as_deref())?;
    let steps = found.context("make out from the phone's partitions how its keys are used")?;
    for line in keys::describe(&steps) {
        skyward_sys::kmsg(&format!("for the phone's keys: {}", line.replace("\n  ", ", ")))?;
    }
    keys::start(&steps, &module_folders(cfg)?)?;
    agree_on_the_notes_key(&registering)
}

/// How long a file handed over may take to be there once the modules are
/// loaded: a driver makes its files as it takes its device up, and ueventd
/// makes the device's node once the kernel has told it of the device,
/// either of which may come after the load of the module returns.
#[cfg(target_os = "android")]
const FILES_MADE: std::time::Duration = std::time::Duration::from_secs(5);

/// Give each file the phone's own init hands over as it boots to the
/// account it names, with the mode it gives, as its chown and chmod lines
/// do. The files are the ones the modules just loaded make, which the
/// phone's own programs open as those accounts; one not there yet is
/// waited for.
#[cfg(target_os = "android")]
fn hand_over(owners: &[skyward_config::Owners]) -> Result<usize> {
    use skyward_sys::ueventd;
    use std::os::unix::fs::PermissionsExt;
    let known = ueventd::accounts(&ueventd::PASSWD_FILES.iter().chain(&ueventd::GROUP_FILES).copied().collect::<Vec<_>>());
    let id = |name: &str| ueventd::account(&known, name).with_context(|| format!("the phone has no account named {name}"));
    let mut handed = 0;
    for run in owners {
        let (uid, gid) = (id(&run.user)?, id(&run.group)?);
        for path in &run.paths {
            skyward_sys::wait_file(Path::new(path), FILES_MADE).context("wait for a file the modules just loaded make")?;
            std::os::unix::fs::chown(path, Some(uid), Some(gid)).with_context(|| format!("give {path} to {}:{}", run.user, run.group))?;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(run.mode))
                .with_context(|| format!("give {path} the mode {:o}", run.mode))?;
            handed += 1;
        }
    }
    Ok(handed)
}

/// The folder the recovery's own programs load their libraries from.
#[cfg(target_os = "android")]
const RECOVERY_LIBRARIES: &str = "/system/lib64";

/// How long logd may take to say it is ready once started.
#[cfg(target_os = "android")]
const LOGD_READY: std::time::Duration = std::time::Duration::from_secs(5);

/// Give the recovery's own logd the libraries of the installed system it
/// loads, and start it at once rather than on init's next try, so that it
/// keeps what the phone's own programs log from their start. Each library
/// is copied beside the recovery's own under a name of its own and then
/// renamed into place, so a logd an earlier run of the recovery service
/// started keeps the copy it has open.
#[cfg(target_os = "android")]
fn start_logd(logd: &skyward_config::Logd) -> Result<()> {
    for library in &logd.libraries {
        services::place(Path::new(library), Path::new(RECOVERY_LIBRARIES))?;
    }
    skyward_sys::set_prop("ctl.start", "logd")?;
    skyward_sys::wait_prop("logd.ready", "true", LOGD_READY)?;
    skyward_sys::kmsg(&format!("logd runs with {} libraries of the installed system", logd.libraries.len()))
}

/// Put the libraries the phone keeps where a recovery's loader does not
/// look beside the recovery's own, and say how many are there: the programs
/// that use the phone's keys are linked against them, and on a phone whose
/// partitions were built against no bundle of libraries that the recovery
/// carries, nothing else puts them within reach.
#[cfg(target_os = "android")]
fn place_libraries(libraries: &skyward_config::Libraries) -> Result<()> {
    for library in &libraries.paths {
        services::place(Path::new(library), Path::new(RECOVERY_LIBRARIES))?;
    }
    skyward_sys::kmsg(&format!("{} of the phone's own libraries put beside the recovery's", libraries.paths.len()))
}

/// Have the parts of the secure world that keep keys agree on the key they
/// sign their notes with, where the phone has any that do. Android's key
/// service has them agree as the phone starts; until they have, the
/// credential service cannot write a note the key service will take, and
/// the keys the phone guards behind a screen lock stay unusable.
#[cfg(target_os = "android")]
fn agree_on_the_notes_key(registered: &[String]) -> Result<()> {
    let interface = format!("{}/", skyward_crypto::sharedsecret::INTERFACE);
    let names: Vec<String> = registered.iter().filter(|n| n.starts_with(&interface)).cloned().collect();
    if names.is_empty() {
        return Ok(());
    }
    let binder = skyward_binder::driver::Binder::open()?;
    let agreed = skyward_crypto::sharedsecret::agree(&binder, &names)?;
    skyward_sys::kmsg(&format!("{agreed} of the secure world agreed on the key it signs its notes with"))
}

/// A slot of the credential service that belongs to no user, which the
/// phone numbers its own from nothing upwards.
#[cfg(target_os = "android")]
const NOBODY: u32 = u32::MAX;

/// The switch that has the kernel pass the firmware requests it cannot
/// answer itself on to ueventd.
#[cfg(target_os = "android")]
const FIRMWARE_FALLBACK: &str = "/proc/sys/kernel/firmware_config/force_sysfs_fallback";

/// Where the firmware partition is shown as well: the recovery's own
/// ueventd looks in the image folder inside it.
#[cfg(target_os = "android")]
const FIRMWARE_SHOWN: &str = "/firmware";

/// Mount the partition holding the firmware images where and as the
/// phone's own table mounts it, which is where the loaders of the secure
/// world's apps look for theirs, and show it where the recovery's ueventd
/// looks for the rest. Both stay when the recovery service starts again.
#[cfg(target_os = "android")]
fn mount_firmware(partition: &str) -> Result<()> {
    let shown = Path::new(FIRMWARE_SHOWN);
    if skyward_block::mount::is_mount_point(shown)? {
        return Ok(());
    }
    let at = skyward_block::fstab::mount(partition)?;
    std::fs::create_dir_all(shown).with_context(|| format!("make {}", shown.display()))?;
    skyward_block::mount::bind(&at, shown)?;
    skyward_sys::kmsg(&format!("{partition} is mounted on {}, shown at {}", at.display(), shown.display()))
}

/// What the phone's own secure services read to tell the secure world which
/// build is running: the system's version and patch level, and the vendor
/// partition's patch level. A recovery image carries its own, older build's
/// values; the secure world then sees keys the installed system made as
/// made under a build it does not know, and refuses them. The recovery's
/// property files leave these out so that they can be set here instead.
#[cfg(target_os = "android")]
const BUILD_VERSION: [&str; 3] = ["ro.build.version.release", "ro.build.version.security_patch", "ro.vendor.build.security_patch"];

/// Set each of [`BUILD_VERSION`] to the installed system's value. An earlier
/// run of the recovery service may have set it already, and init sets such
/// a property only once.
#[cfg(target_os = "android")]
fn adopt_installed_version(props: &std::collections::HashMap<String, String>) -> Result<()> {
    for name in BUILD_VERSION {
        let value = props.get(name).with_context(|| format!("the installed system says no {name}"))?;
        if skyward_sys::prop(name).as_ref() != Some(value) {
            skyward_sys::set_prop(name, value)?;
        }
        skyward_sys::kmsg(&format!("{name} is the installed system's {value}"))?;
    }
    Ok(())
}

/// The pipeline a command runs in: what its output goes to, and the other
/// commands the script gave with it at the same time.
fn pipeline() -> String {
    let mut said = Vec::new();
    if let Ok(to) = std::fs::read_link("/proc/self/fd/1") {
        said.push(format!("out {}", to.display()));
    }
    let me = std::process::id() as i32;
    let group = unsafe { libc::getpgid(0) };
    for entry in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|n| n.parse::<i32>().ok()) else { continue };
        if pid == me || unsafe { libc::getpgid(pid) } != group {
            continue;
        }
        let Ok(cmd) = std::fs::read(format!("/proc/{pid}/cmdline")) else { continue };
        let cmd = String::from_utf8_lossy(&cmd).replace('\0', " ");
        let cmd = cmd.trim().chars().take(100).collect::<String>();
        if !cmd.is_empty() {
            said.push(cmd);
        }
    }
    let mut all = said.join(" | ");
    if all.len() > 400 {
        all.truncate(397);
        all.push_str("...");
    }
    all
}

/// The recovery service. Its own folder is made and its log kept there from
/// the start. The settings kept are read next, for whether adb is on, and
/// where it is adb comes up before anything else, so a failure later on
/// can be inspected; file transfer joins the port once the screen starts.
/// Then the boot request in misc is read. A request whose work
/// goes on stays in misc until the work is done; any other is cleared at
/// once, so that any reboot from here boots the system. Failures go to the
/// kernel log and still end the process, which init then starts again.
fn recovery() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let run = || -> Result<()> {
        // A marker written before anything else: it tells, after a reset,
        // whether the recovery service itself started and whether cache or
        // persist could take a file at that moment.
        let _ = std::fs::write("/cache/skyward-started", b"1");
        let _ = std::fs::write("/persist/skyward-started", b"1");
        // Open to the programs the recovery runs as other users, the
        // supplicant among them, whatever the umask.
        std::fs::create_dir_all(skyward_sys::RUN).with_context(|| format!("make {}", skyward_sys::RUN))?;
        std::fs::set_permissions(skyward_sys::RUN, std::fs::Permissions::from_mode(0o755))
            .with_context(|| format!("open {} to the recovery's other users", skyward_sys::RUN))?;
        skyward_sys::keep_log(Path::new(skyward_sys::LOG))?;
        // The ADB switch is kept between starts, so read it before the port
        // is brought up: with adb off adbd must not be started at all.
        let kept = settings::read()?;
        skyward_sys::usb::set_adb(kept.adb());
        if kept.adb() {
            // Ask for adb without taking the port down first: this phone's
            // USB setup does not come back from "none" inside a recovery, and
            // the rules that take the second function off the gadget when the
            // port is "none" leave adbd's link gone, so the computer sees the
            // phone enumerate again every time the recovery touches the port.
            // A port that does not take adb at once is left as init set it
            // up, and the recovery still runs.
            // adb is what a failure later on is inspected through; a port
            // that will not come up as adb still leaves the screen and the
            // keys.
            if let Err(e) = skyward_sys::usb::set("adb", std::time::Duration::from_secs(5)) {
                let _ = skyward_sys::kmsg(&format!("the port did not take adb at once: {e:#}"));
            }
        } else {
            // adb is off: withdraw it from the port before anything else,
            // so init does not start adbd. File transfer and sideload take
            // the port later as their pages ask.
            if let Err(e) = skyward_sys::usb::switch("none", std::time::Duration::from_secs(5)) {
                let _ = skyward_sys::kmsg(&format!("the port did not take adb turned off: {e:#}"));
            }
        }
        // What the port came to, and what is missing where it did not, so
        // the log read from the phone's own system shows where the chain
        // stopped.
        let _ = skyward_sys::kmsg(&format!("usb: {}", skyward_sys::usb::status()));
        let misc = bcb::misc();
        // The by-name links are made as the block devices come up, which can
        // be after init starts this service: the first start on some boots
        // finds misc missing and would have to be started again, five
        // seconds of a black screen later. Wait for it here instead.
        let message = {
            let start = std::time::Instant::now();
            loop {
                match bcb::read(&misc) {
                    Ok(message) => break message,
                    Err(_) if start.elapsed() < std::time::Duration::from_secs(10) => {
                        std::thread::sleep(std::time::Duration::from_millis(50));
                    }
                    Err(e) => return Err(e),
                }
            }
        };
        let request = message.request();
        if !request.work.lasts() {
            bcb::clear(&misc)?;
        }
        let cfg = DeviceConfig::load(Path::new("/").join(ramdisk::CONFIG))?;
        if cfg.device.selinux_permissive
            && let Err(e) = std::fs::write("/sys/fs/selinux/enforce", "0")
        {
            let _ = skyward_sys::kmsg(&format!("SELinux stays enforcing: {e:#}"));
        }
        let build = skyward_info::build_number().map(|build| format!(" r{build}")).unwrap_or_default();
        skyward_sys::kmsg(&format!(
            "{} {}{} recovery up, misc command {:?} args {:?}, asking for {:?}",
            cfg.device.codename,
            skyward_info::VERSION,
            build,
            message.command,
            message.args,
            request.work
        ))?;
        if !request.unknown.is_empty() {
            skyward_sys::kmsg(&format!("misc arguments this recovery does not know: {:?}", request.unknown))?;
        }
        if request.work == bcb::Work::Exit {
            return skyward_sys::power(if request.shutdown_after { Power::Off } else { Power::System });
        }
        // An update the system asked for starts counting its starts in misc,
        // as Android's own recovery counts them, so that one a restart cuts
        // off is taken up again as a retry; one that follows the kernel
        // stopping is not started at all.
        #[cfg(target_os = "android")]
        if let bcb::Work::Update(update) = &request.work
            && update.retry == 0
            && !ui::panicked()
        {
            bcb::write(&misc, &message.with_retry(1))?;
        }
        // The kernel starts the clock from the RTC, days after 1970 on these
        // phones; the screen and the files written still work without the
        // real time, so a failure goes to the kernel log.
        #[cfg(target_os = "android")]
        match skyward_sys::clock::set_from_rtc() {
            Ok(ms) => skyward_sys::kmsg(&format!("clock set to {} ms from the RTC and persist", ms))?,
            Err(e) => skyward_sys::kmsg(&format!("clock not set: {e:#}"))?,
        }
        // The kernel starts every core at its top frequency, and keeps idle
        // ones from powering down, until the phone's own system boots and
        // changes that; left so, the phone drains its battery with the
        // screen off. The recovery works either way, so a failure goes to
        // the kernel log.
        #[cfg(target_os = "android")]
        match skyward_sys::cpu::run_as_system() {
            Ok(done) => skyward_sys::kmsg(&format!("the CPUs run as the system runs them: {}", done.join(", ")))?,
            Err(e) => skyward_sys::kmsg(&format!("the CPUs run as the kernel started them: {e:#}"))?,
        }
        #[cfg(target_os = "android")]
        {
            use skyward_ui::app::Screen;
            // fastbootd rewrites super, which it cannot do while the slot's
            // partitions are mapped and mounted, so fastboot runs without
            // them and without what runs from them. So does work on whole
            // partitions the system asks for, as in Android's own recovery:
            // erasing them, which may take super with them, and undoing
            // shared blocks, which writes to the slot's own.
            let mut programs = cfg.services.clone();
            if !matches!(request.work, bcb::Work::Fastboot | bcb::Work::WipeAb { .. } | bcb::Work::UnshareBlocks) {
                programs.extend(prepare(&cfg, booted_slot()?)?);
                // The port's switch, redriver and repeater are among the
                // modules prepare loads, and a gadget bound before them has
                // no wires behind it: the port's configuration stands, the
                // device controllers are there, and no computer sees a
                // thing. Bind again now that they are up.
                if let Err(e) = skyward_sys::usb::switch(skyward_sys::usb::resting(), std::time::Duration::from_secs(10)) {
                    let _ = skyward_sys::kmsg(&format!("adb is not up with the port's own modules loaded: {e:#}"));
                }
                let _ = skyward_sys::kmsg(&format!("usb after the modules: {}", skyward_sys::usb::status()));
            }
            let root = Path::new("/");
            // A silent bridge for AERA's browser audio sink: without it the
            // sink cannot start and videos never play in the browser.
            audio_bridge::start();
            ui::run(&cfg, &programs, &root.join(ramdisk::FONT), &root.join(ramdisk::MONO), kept, request, Screen::Home, None)
        }
        #[cfg(not(target_os = "android"))]
        {
            anyhow::bail!("the recovery service runs only on Android")
        }
    };
    run().inspect_err(|e| {
        let _ = skyward_sys::kmsg(&format!("recovery failed: {e:#}"));
    })
}

/// Map and mount the slot's partitions from super, then bring up what runs
/// from them, and give the programs the partitions name for the phone's
/// keys, which the recovery keeps running from then on. Recovery has to
/// stay usable when super cannot be mounted, as after it is wiped, so the
/// reason goes to the kernel log instead.
#[cfg(target_os = "android")]
fn prepare(cfg: &DeviceConfig, slot: skyward_vab::Slot) -> Result<Vec<skyward_config::Service>> {
    // The installer reads the phone's names from properties; keep the ones
    // its packages may use, which a ColorOS manifest partition carries but
    // this recovery does not mount.
    if !cfg.device.aliases.is_empty() {
        let aliases = cfg.device.aliases.join(",");
        let _ = skyward_sys::set_prop("persist.skyward.aliases", &aliases);
        let _ = std::fs::write("/tmp/skyward-aliases", aliases);
    }
    // The by-name links are made by ueventd once the kernel has named every
    // partition. A recovery started early enough finds none of them, and
    // every partition then reads as missing, the table among them: it waits
    // for them, then mounts once.
    let by_name = std::path::Path::new("/dev/block/by-name");
    for _ in 0..40 {
        if by_name.read_dir().map(|mut entries| entries.next().is_some()).unwrap_or(false) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(125));
    }
    // What the phone can show without its own partitions: the SD card is
    // mounted here so data not being decrypted, or super not mounting,
    // cannot keep it from the file manager. One that fails is tried again
    // with the rest after the partitions are mounted.
    for service in cfg.services.iter().filter(|s| s.early) {
        let started = Started::from(service.clone());
        if let Err(e) = services::start(std::slice::from_ref(&started), None) {
            let _ = skyward_sys::kmsg(&format!("{} did not start before the phone's partitions: {e:#}", service.path));
        }
    }
    // A slot may have no logical partitions of its own, as a B slot that
    // never received an update does. The recovery's own system can then
    // come from the other slot, which gives it an fstab, the touchscreen
    // and the phone's details. Its vendor/keymint is not taken from that
    // slot: the recovery carries OrangeFox's key programs and libraries for
    // the data partition both slots share. The booted slot itself does not
    // change, so installs and slot switches still name the active slot.
    let mut system = slot;
    let mut active_empty = false;
    let mounts = match skyward_vab::mount_partitions(slot) {
        Ok(mounts) if !mounts.partitions.is_empty() => mounts,
        Ok(empty) => {
            active_empty = true;
            let other = slot.other();
            match skyward_vab::mount_partitions(other) {
                Ok(their) if !their.partitions.is_empty() => {
                    skyward_sys::kmsg(&format!(
                        "slot {} has no logical partitions; the recovery's system is slot {}",
                        slot.letter(),
                        other.letter()
                    ))?;
                    system = other;
                    their
                }
                Ok(_) => {
                    let _ = skyward_sys::kmsg(&format!("neither slot {} nor slot {} has logical partitions", slot.letter(), other.letter()));
                    empty
                }
                Err(e) => {
                    let _ = skyward_sys::kmsg(&format!("slot {} has no logical partitions, and slot {} could not be mounted: {e:#}", slot.letter(), other.letter()));
                    empty
                }
            }
        }
        Err(e) => {
            skyward_sys::kmsg(&format!("partitions not mounted: {e:#}"))?;
            return Ok(Vec::new());
        }
    };
    for d in &mounts.damaged {
        skyward_sys::kmsg(&format!("super: {d}"))?;
    }
    for m in &mounts.partitions {
        skyward_sys::kmsg(&format!("mounted {} on {} ({})", m.partition, m.mount_point.display(), m.filesystem))?;
    }
    // hwservicemanager and vndservicemanager need the installed vendor/odm
    // VINTF and SELinux contexts.  The init rc starts our copies once this
    // property says those partitions are in place.
    let _ = skyward_sys::set_prop("vendor.skyward.partitions.mounted", "1");
    let libraries = secure::libraries_or_none();
    // A slot with no logical partitions has no vendor/keymint of its own.
    // The recovery carries OrangeFox's key programs for that case; the
    // other slot's system, where it has one, still supplies the fstab, the
    // touchscreen and the phone's details. If the embedded tree cannot be
    // used, the other slot's key services remain the fallback.
    let found = if active_empty && system != slot {
        let embedded = keys::extract_embedded().and_then(|root| {
            let _ = skyward_sys::set_prop("vendor.gatekeeper.is_security_level_spu", "0");
            let properties = skyward_sys::props("").into_iter().collect();
            keys::found_embedded(&root, properties, &cfg.keys.leave_out)
        });
        match embedded {
            Ok(found) => {
                skyward_sys::kmsg(&format!("slot {} uses the embedded vendor/keymint for its keys", slot.letter()))?;
                Ok(found)
            }
            Err(e) => {
                skyward_sys::kmsg(&format!(
                    "the embedded vendor/keymint could not be used: {e:#}; using slot {}'s key services",
                    system.letter()
                ))?;
                keys::found(system, libraries.as_deref(), &cfg.keys.leave_out)
            }
        }
    } else {
        keys::found(system, libraries.as_deref(), &cfg.keys.leave_out)
    };
    let steps = found.as_ref().ok().and_then(|found| found.steps.as_deref().ok());
    let programs = steps.map(keys::programs).unwrap_or_default();
    // Without them the screen still shows and the keys still work, so this
    // reason goes to the kernel log as well.
    if let Err(e) = bring_up(cfg, system, found) {
        skyward_sys::kmsg(&format!("devices not brought up: {e:#}"))?;
    }
    Ok(programs)
}

fn info(config: &str) -> Result<()> {
    let cfg = DeviceConfig::load(config)?;
    let i = skyward_info::collect(&cfg)?;
    println!("model         = {} ({})", i.model, i.codename);
    println!("soc           = {:?}", i.soc);
    println!("cpu           = {:?}", i.cpu);
    println!("ram           = {:?} KiB", i.ram_kib);
    println!("panel         = {:?}", i.panel);
    println!("screen        = {:?} in", i.screen);
    println!("os_version    = {:?}", i.os_version);
    println!("build         = {:?}", i.build);
    println!("android       = {:?}", i.android);
    println!("patch         = {:?}", i.security_patch);
    println!("kernel        = {:?}", i.kernel);
    println!("storage       = {:?}", i.storage);
    println!("battery       = {:?}", i.battery);
    println!("boot          = {:?}", i.boot);
    println!("recovery      = {}", skyward_info::VERSION);
    match i.slot {
        Some(s) => println!("current_slot  = {}", s.suffix()),
        None => println!("current_slot  = (not A/B)"),
    }
    let snap = i.snapshot;
    println!("snapshot      = {snap:?}");
    match snap {
        SnapshotState::None => {}
        SnapshotState::Unknown => println!("  -> /metadata is not mounted; dynamic-partition writes stay refused"),
        _ => println!("  -> dynamic-partition writes are refused while a snapshot is outstanding"),
    }
    let parts = skyward_block::list_by_name(skyward_block::BY_NAME)?;
    println!("partitions    = {} under {}", parts.len(), skyward_block::BY_NAME);
    Ok(())
}

fn identify(path: &Path) -> Result<()> {
    use skyward_install::package::{self, Package};
    let file = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    match package::identify(std::io::BufReader::new(file))? {
        Package::Update(u) => {
            println!("an A/B update to {}", u.version().unwrap_or("an unnamed version"));
            println!("payload.bin at byte {}, {} bytes", u.payload_offset, u.payload_size);
            for key in ["ota-type", "pre-device", "post-build", "post-timestamp", "post-security-patch-level", "pre-build"] {
                if let Some(v) = u.metadata.get(key) {
                    println!("{key:<26} {v}");
                }
            }
            if u.wipes() {
                println!("all user data is erased once it is in, after the user agrees");
            }
        }
        Package::Image(image) => {
            let how = if image.layout.sparse { ", in the sparse format" } else { "" };
            println!("an image of {:?}, {} bytes in its partition{how}", image.kind, image.layout.size);
            #[cfg(target_os = "android")]
            {
                use skyward_install::image::{named, targets};
                let name = path.file_name().and_then(|name| name.to_str()).map(named);
                let logical = skyward_vab::slot_names(booted_slot()?)?;
                for target in targets(image.kind, name, Path::new(skyward_block::BY_NAME), &logical)? {
                    println!("for {}, {:?}", target.name, target.place);
                }
            }
        }
        Package::Script => println!("a zip that installs itself with a script"),
        Package::System(c) => {
            println!("the system {} {} ({}), to install beside the installed one", c.manifest.name, c.manifest.version, c.manifest.id);
            println!("a boot image of {} bytes, a root image of {} bytes ({}), starting {}", c.boot, c.root, c.manifest.filesystem, c.manifest.init);
            println!("its root takes at least {} bytes", c.least());
            if c.init_boot {
                println!("it brings its own init_boot image");
            }
        }
        Package::Unknown => println!("nothing this recovery installs"),
    }
    Ok(())
}

fn slot() -> Result<()> {
    match skyward_vab::current_slot()? {
        Some(s) => println!("{}", s.suffix()),
        None => println!("(not A/B)"),
    }
    #[cfg(target_os = "android")]
    {
        use skyward_vab::boot::BootControl;
        let (binder, hardware) = (skyward_binder::driver::Binder::open()?, skyward_binder::driver::Binder::hardware()?);
        let opened = BootControl::open(&binder, &hardware);
        match opened {
            Ok(control) => {
                let slots = control.slots()?;
                println!("next {}", slots.active.suffix());
                for slot in [skyward_vab::Slot::A, skyward_vab::Slot::B] {
                    let k = slot.number() as usize;
                    println!("{} bootable {} successful {}", slot.suffix(), slots.bootable[k], slots.successful[k]);
                }
                println!("update {:?}", control.merge_status()?);
            }
            Err(e) => println!("{e:#}"),
        }
    }
    Ok(())
}

fn update() -> Result<()> {
    let slot = booted_slot()?;
    println!("standing {:?}", skyward_vab::standing(slot)?);
    for kind in ["snapshot", "snapshot-merge", "user"] {
        println!("target {kind} {:?}", skyward_block::dm::target_version(kind)?);
    }
    let Some(snaps) = skyward_vab::snapshots::Snapshots::lock(false)? else {
        println!("no update was ever applied");
        return Ok(());
    };
    let u = snaps.update()?;
    println!("state {:?} phase {:?} failure {:?}", snaps.state()?, u.merge_phase, u.merge_failure_code);
    println!("snapuserd {} userspace {} allocated {} total {} metadata {}", u.using_snapuserd, u.userspace_snapshots, u.sectors_allocated, u.total_sectors, u.metadata_sectors);
    println!("from {:?}, {:?} for {}, built {:?}", snaps.source()?, snaps.side(slot)?, slot.suffix(), u.source_build_fingerprint);
    println!("needed {}", snaps.needed(slot)?);
    for name in snaps.list()? {
        let s = snaps.status(&name)?;
        println!(
            "{name}: {:?} device {} snapshot {} cow {} + {} allocated {} metadata {} snapuserd {} old {}",
            s.part_state()?,
            s.device_size,
            s.snapshot_size,
            s.cow_partition_size,
            s.cow_file_size,
            s.sectors_allocated,
            s.metadata_sectors,
            s.using_snapuserd,
            s.old_partition_size
        );
        for dev in [name.clone(), format!("{name}-base"), format!("{name}-cow"), format!("{name}-cow-img")] {
            if skyward_block::dm::status(&dev)?.is_some() {
                for line in skyward_block::dm::table_status(&dev)? {
                    println!("  {dev}: {} {}+{} {}", line.kind, line.start, line.sectors, line.text);
                }
            }
        }
    }
    Ok(())
}

fn modules(source: &str) -> Result<()> {
    let graph = skyward_modules::parse_dep(source)?;
    let order = graph.load_order(&[]);
    println!("{} modules in dependency order", order.len());
    for m in &order {
        println!("  {m}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::starts_as_recovery;
    use std::ffi::{OsStr, OsString};

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn recovery_runs_as_service_only_for_init_invocations() {
        assert!(starts_as_recovery(OsStr::new("recovery"), &os(&[])));
        assert!(starts_as_recovery(OsStr::new("recovery"), &os(&["--wipe_data_skip_preinstall"])));
        assert!(!starts_as_recovery(OsStr::new("recovery"), &os(&["weaver"])));
        assert!(!starts_as_recovery(OsStr::new("recovery"), &os(&["info", "--config", "/skyward/device.toml"])));
        assert!(!starts_as_recovery(OsStr::new("recovery"), &os(&["--help"])));
        assert!(!starts_as_recovery(OsStr::new("recovery"), &os(&["-h"])));
        assert!(!starts_as_recovery(OsStr::new("recovery"), &os(&["--version"])));
        assert!(!starts_as_recovery(OsStr::new("recovery"), &os(&["-V"])));
        assert!(!starts_as_recovery(OsStr::new("skyward"), &os(&[])));
        assert!(!starts_as_recovery(OsStr::new("7za"), &os(&[])));
    }
}
