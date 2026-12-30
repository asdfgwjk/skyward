use crate::backup;
use crate::browser;
use crate::media;
use crate::cellular;
use crate::credential;
use crate::decrypt::{self, Decryptor};
use crate::filework;
use crate::haptics::Haptics;
use crate::relabel;
use crate::input::{monotonic_ms, Event, Inputs};
use crate::merge;
use crate::bt;
use crate::btpair;
use crate::modules;
use crate::partwork;
use crate::pty;
use crate::readings::{Reading, Readings};
use crate::root;
use crate::secure;
use crate::services;
use crate::settings;
use crate::systems;
use crate::updates;
use crate::wipe::{self, Eraser, Measurer, Step};
use crate::wlan;
use anyhow::{anyhow, ensure, Context, Result};
use skyward_block::fsck::Fixed;
use skyward_block::{fstab, mount, probe};
use skyward_config::{DeviceConfig, Service};
use skyward_crypto::data::{Closed, Opened};
use skyward_crypto::refused::Refused;
use skyward_install::asked::{self, Needs};
use skyward_install::{Detach, Installer, Options};
use skyward_sys::bcb::{self, Keeps, Work, REFORMATS};
use skyward_sys::control::{Control, Request};
use skyward_sys::Power;
use skyward_files::Ownership;
use skyward_block::usb::{self, Drive};
use crate::partition;
use skyward_net::download::{self, Failure};
use skyward_net::http::Servers;
use skyward_net::release::{Installed, Release, Unanswered};
use skyward_net::wlan::{Power as WlanPower, Stage as Joining, Traffic, Wlan};
use crate::apps;
use crate::fetch;
use crate::fast_charge;
use crate::fileserve;
use skyward_sys::sleep::{Sleeper, Slept};
use skyward_sys::uevent;
use skyward_systems::Who;
use skyward_ui::app::{
    App, Asked, BackupAt, BackupEnd, BackupEntry, BackupRefusal, BluetoothDevice, BluetoothFile, BluetoothJob, BluetoothMediaAction, BluetoothPrompt, BrowserCmd, ClashChoice, Cellular, CellularLink, Data, DownloadEnd, Effect, EraseStop, FileKind, FileOp, MediaCmd,
    FileRow, FileTask, FolderRefused, FsAction, FsRow, HapticScene, Have,
    Held, Keep, LeftOut, LeftOutWhy, LogSources,
    ItemEnd, ItemState, JobEnd, KernelSuEnd, Keys,
    Missing, MountFailure, Part, PartKind, PartStop,
    Place, Key, RenameRefused, Screen, Shot,
    SkywardEnd, SkywardStage, Target, Touch, UsbDrive,
    UsbLink, Wipe, DATA_OPENING,
    DATA_PARTITION, DOWNLOADS, INSTALL_UNFINISHED, USB_DRIVE, NotUnlocked,
};
use skyward_ui::fmt::TimeZone;
use skyward_ui::slots::Touch as FingerTouch;
use skyward_ui::settings::{Kept, Keeper};
use skyward_ui::surface::kms::KmsSurface;
use skyward_ui::{Canvas, Fonts, Lang, Surface};
use skyward_vab::{Merge, Standing};
use std::collections::{BTreeSet, VecDeque};
use std::fs;
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// The pairing page's devices, as the pages hold them.
/// The files OBEX Object Push put into `/sdcard/Bluetooth`.
fn received_bluetooth_files() -> Result<Vec<BluetoothFile>> {
    let folder = "/sdcard/Bluetooth";
    let mut files = Vec::new();
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(files),
        Err(e) => return Err(e).with_context(|| format!("read {folder}")),
    };
    for entry in entries {
        let entry = entry.with_context(|| format!("read {folder}"))?;
        let file_type = entry.file_type().with_context(|| format!("look at {}", entry.path().display()))?;
        if !file_type.is_file() {
            continue;
        }
        let size = entry.metadata().with_context(|| format!("stat {}", entry.path().display()))?.len();
        files.push(BluetoothFile { name: entry.file_name().to_string_lossy().into_owned(), size });
    }
    files.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    Ok(files)
}

fn ui_devices(devices: Vec<btpair::Device>) -> Vec<BluetoothDevice> {
    devices
        .into_iter()
        .map(|d| BluetoothDevice {
            name: d.name,
            address: d.address,
            paired: d.paired,
            trusted: d.trusted,
            connected: d.connected,
            contacts: d.contacts,
            messages: d.messages,
        })
        .collect()
}

/// How long init may take to hand the USB port to another function: the
/// program behind the new one has to start and get ready first.
const USB_TIMEOUT: Duration = Duration::from_secs(5);

/// How long the page shows that the work the system asked for is done
/// before the phone starts the system or powers off.
const LEAVE_AFTER_MS: u64 = 1500;

/// How long after the screen starts a touch panel may still come up; with
/// none by then, the pages are worked with the keys, their light shown.
const TOUCH_WAIT: Duration = Duration::from_secs(5);

/// Where logs saved to the temporary folder go, in the recovery service's
/// own folder, and where in internal storage the others do.
const TMP_LOGS: &str = "/skyward/run/logs";
const STORAGE_LOGS: &str = "Skyward/logs";

/// The folder of internal storage the system saves its own screenshots in,
/// which the gallery shows as its screenshots, and where in the recovery
/// service's own folder a screenshot waits for internal storage to open.
const SCREENSHOTS: &str = "DCIM/Screenshots";
const HELD_SCREENSHOTS: &str = "/skyward/run/screenshots";

/// The panel backlight under /sys/class/backlight.
struct Backlight {
    path: PathBuf,
    /// The raw level at the top of the slider: the panel's normal maximum.
    top: u32,
    /// The raw level last written; at first the one the bootloader left.
    level: u32,
}

impl Backlight {
    fn open() -> Result<Self> {
        let mut dirs: Vec<PathBuf> = fs::read_dir("/sys/class/backlight")
            .context("read /sys/class/backlight")?
            .map(|e| e.map(|e| e.path()))
            .collect::<std::io::Result<_>>()?;
        dirs.sort();
        // Qualcomm panels expose panel0-backlight; take it when present.
        let dir = dirs
            .iter()
            .find(|d| d.file_name().is_some_and(|n| n == "panel0-backlight"))
            .or(dirs.first())
            .ok_or_else(|| anyhow!("no backlight device"))?
            .clone();
        let read = |name: &str| -> Result<u32> {
            fs::read_to_string(dir.join(name))
                .with_context(|| format!("read {}/{name}", dir.display()))?
                .trim()
                .parse()
                .with_context(|| format!("parse {name}"))
        };
        let top = normal_max(read("max_brightness")?)?;
        let level = read("brightness")?;
        Ok(Backlight { path: dir.join("brightness"), top, level })
    }

    /// Light the panel at `level` of its normal maximum, or turn it off
    /// with `None`. The file is written only when the raw level changes.
    fn show(&mut self, level: Option<f32>) -> Result<()> {
        let raw = level.map_or(0, |v| ((v.clamp(0.0, 1.0) * self.top as f32).round() as u32).max(1));
        if raw != self.level {
            fs::write(&self.path, raw.to_string()).with_context(|| format!("write {}", self.path.display()))?;
            eprintln!("backlight {raw}");
            self.level = raw;
        }
        Ok(())
    }
}

/// How a panel's node in the device tree may give its normal maximum: the
/// property holding it, and the one holding the whole range on the same
/// scale. The 13 Ultra's panel gives both on a finer scale of its own that
/// spans the same light as the backlight's range; the 17 Ultra's gives them
/// on the backlight's own scale. The panels of the Xiaomi 13 and 15, of the
/// 14 and the K80 series and one of the K90's give it only as the level
/// their factory tests drive the panel to, on the backlight's own scale:
/// the 13 Ultra's panels give that level as well, and it comes to the same
/// half of their range as the normal maximum they give.
const NORMAL_MAX: [(&str, &str); 4] = [
    ("mi,normal-max-brightness-clone", "mi,max-brightness-clone"),
    ("mi,max-brightness-normal", "qcom,mdss-dsi-bl-max-level"),
    // OPLUS's panels give the level their stock slider stops at, below the
    // high brightness mode, and the whole of the backlight's range beside
    // it: the Ace 6 stops at 3515 of 4094.
    ("oplus,dsi-brightness-normal-max-level", "qcom,mdss-brightness-max-level"),
    ("mi,mdss-dsi-fac-bl-max-level", "qcom,mdss-dsi-bl-max-level"),
];

/// The raw backlight level, out of `max`, at the panel's normal maximum.
/// Above it the panel runs in high brightness mode, which the stock system
/// keeps for strong sunlight and its slider does not reach. The panel the
/// display driver booted with gives that maximum in the device tree.
fn normal_max(max: u32) -> Result<u32> {
    let param = "/sys/module/msm_drm/parameters/dsi_display0";
    let boot = fs::read_to_string(param).with_context(|| format!("read {param}"))?;
    // The panel's node, then its configuration after a colon, as in
    // "qcom,mdss_dsi_m1_42_02_0a_dsc_cmd:"; the driver takes no name
    // without the colon either.
    let (name, _) = boot.trim().split_once(':').with_context(|| format!("{param} names no panel: {boot:?}"))?;
    let soc = Path::new("/proc/device-tree/soc");
    let node = fs::read_dir(soc)
        .with_context(|| format!("read {}", soc.display()))?
        .map(|e| e.map(|e| e.path().join(name)))
        .collect::<std::io::Result<Vec<_>>>()?
        .into_iter()
        .find(|p| p.is_dir())
        .ok_or_else(|| anyhow!("panel {name} is not in the device tree"))?;
    let cell = |prop: &str| -> Result<u32> {
        let path = node.join(prop);
        let bytes = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
        let cell: [u8; 4] = bytes.as_slice().try_into().map_err(|_| anyhow!("{} is not one cell", path.display()))?;
        Ok(u32::from_be_bytes(cell))
    };
    let (normal, full) = NORMAL_MAX
        .iter()
        .find(|(normal, _)| node.join(normal).exists())
        .with_context(|| format!("panel {name} gives its normal maximum as none of {NORMAL_MAX:?}"))?;
    let (normal, full) = (cell(normal)?, cell(full)?);
    ensure!(normal > 0 && normal <= full, "panel {name}: normal maximum {normal} out of {full}");
    Ok((f64::from(max) * f64::from(normal) / f64::from(full)).round() as u32)
}

/// Leave recovery for the chosen target.
fn power(target: Target) -> Result<()> {
    skyward_sys::power(match target {
        Target::System => Power::System,
        Target::Recovery => Power::Recovery,
        Target::Fastboot => Power::Fastboot,
        Target::Bootloader => Power::Bootloader,
        Target::Edl => Power::Edl,
        Target::PowerOff => Power::Off,
    })
}

/// File transfer: the service offering internal storage to a computer over
/// USB, whether it offers the storage now, and the zone it tells the times
/// of files in.
struct Transfer {
    service: skyward_mtp::Service,
    offered: bool,
    zone: TimeZone,
}

impl Transfer {
    /// Serve file transfer; the port offers it from when it next rests.
    fn start(cfg: &DeviceConfig, info: &skyward_info::DeviceInfo, zone: &TimeZone) -> Result<Transfer> {
        let device = skyward_mtp::Device {
            manufacturer: cfg.device.brand.clone(),
            model: info.model.clone(),
            version: format!("Skyward {}", skyward_info::VERSION),
            serial: skyward_sys::prop("ro.serialno").unwrap_or_default(),
            name: info.model.clone(),
            battery: Box::new(|| skyward_info::battery_now().ok().flatten().map(|b| b.level)),
        };
        let service = skyward_mtp::Service::start(device, zone.clone())?;
        // A phone whose port resets when file transfer and adb share it keeps
        // adb alone: the configuration's `mtp` says which its stock recovery
        // does, and the switch on the page then does nothing.
        skyward_sys::usb::set_mtp(cfg.device.mtp);
        Ok(Transfer { service, offered: false, zone: zone.clone() })
    }

    /// Offer internal storage, named for the computer in `lang`, or take it
    /// back. Once this returns, nothing the computer had under way in it
    /// goes on.
    fn offer(&mut self, offer: bool, lang: Lang) -> Result<()> {
        if offer != self.offered {
            let description = skyward_ui::fmt::storage_name(lang).into();
            let storage = offer.then(|| skyward_mtp::Storage { top: PathBuf::from(skyward_crypto::data::SDCARD), description });
            self.service.offer(storage)?;
            self.offered = offer;
        }
        Ok(())
    }

    /// Stop serving: a port at rest goes to what it offers without file
    /// transfer first.
    fn stop(self, rests: bool) -> Result<()> {
        skyward_sys::usb::set_mtp(false);
        let switched = if rests { skyward_sys::usb::switch(skyward_sys::usb::resting(), USB_TIMEOUT) } else { Ok(()) };
        let stopped = self.service.stop();
        switched.and(stopped)
    }
}

/// Take internal storage back from file transfer, if it is on, before work
/// that erases or rewrites the data partition, or installs; whether that
/// work can start, which the page is told otherwise.
fn withhold(transfer: &mut Option<Transfer>, app: &mut App, now: u64) -> Result<bool> {
    let Some(t) = transfer else { return Ok(true) };
    match t.offer(false, app.state.lang) {
        Ok(()) => Ok(true),
        Err(e) => {
            skyward_sys::kmsg(&format!("file transfer kept internal storage: {e:#}"))?;
            app.report(&skyward_ui::fmt::transfer_kept(app.state.lang, &format!("{e:#}")), now);
            Ok(false)
        }
    }
}

/// Whether the phone's fastbootd runs, as init tells it, and how far a
/// computer has the port, as the USB controller tells it.
fn fastboot_status() -> Result<(bool, UsbLink)> {
    let running = skyward_sys::prop("init.svc.fastbootd").as_deref() == Some("running");
    Ok((running, usb_link()?))
}

/// Light the panel, as on a cable going in or out, when the battery as it
/// `was` and as it `is` disagree on whether a charger or a computer powers
/// the phone.
fn plug(app: &mut App, was: &Option<skyward_info::Battery>, is: &Option<skyward_info::Battery>, now: u64) -> Result<()> {
    let plugged = |b: &Option<skyward_info::Battery>| b.as_ref().is_some_and(|b| b.plugged);
    if plugged(was) != plugged(is) {
        skyward_sys::kmsg(if plugged(is) { "a charger or a computer powers the phone" } else { "the phone runs on its battery" })?;
        app.plugged(now, plugged(is));
    }
    Ok(())
}

/// The phone's readings that could not be taken, and why the log was last
/// told each could not: the battery's, read each second, and all the
/// phone's details, read less often and after what changes them.
#[derive(Default)]
struct Untaken {
    battery: skyward_sys::ToldOnce,
    details: skyward_sys::ToldOnce,
}

/// Take in how reading `what` went, `why` it failed where it did. A reading
/// that cannot be taken leaves the pages with the one they have, and what
/// is under way goes on; the log is told why, once for as long as the
/// reason stays the same.
fn untaken(told: &mut skyward_sys::ToldOnce, what: &str, why: Option<&anyhow::Error>) -> Result<()> {
    let why = why.map(|e| format!("{e:#}"));
    if told.untold(why.as_deref()) {
        skyward_sys::kmsg(&format!("{what} could not be read, and the pages keep what they have: {}", why.unwrap_or_default()))?;
    }
    Ok(())
}

/// Read all the phone's details anew into `info`, which keeps what it has
/// where they cannot be read.
fn read_details(cfg: &DeviceConfig, info: &mut skyward_info::DeviceInfo, told: &mut skyward_sys::ToldOnce, app: &mut App) -> Result<()> {
    let read = skyward_info::collect(cfg);
    untaken(told, "the phone's details", read.as_ref().err())?;
    if let Ok(read) = read {
        *info = read;
        app.came(Missing::Details);
    }
    Ok(())
}

/// How far a computer has the USB port, as the port's controller tells.
fn usb_link() -> Result<UsbLink> {
    let controller = skyward_sys::prop("sys.usb.controller").context("init names no USB controller")?;
    let path = Path::new("/sys/class/udc").join(controller).join("state");
    // A controller switched to host, as fastbootd and a USB drive switch it,
    // takes its device directory away; the port then carries no gadget, and
    // that is not a reason to stop the pages.
    let state = match fs::read_to_string(&path) {
        Ok(state) => state,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(UsbLink::Unplugged),
        Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
    };
    Ok(match state.trim() {
        "configured" => UsbLink::Connected,
        "not attached" => UsbLink::Unplugged,
        _ => UsbLink::Connecting,
    })
}

/// What a request from misc shows on the pages that answer it.
fn asked(request: &bcb::Request) -> Asked {
    Asked {
        reason: request.reason.clone(),
        shutdown_after: request.shutdown_after,
        unhandled: match &request.work {
            Work::Unsupported(what) => Some(what.clone()),
            _ => None,
        },
    }
}

/// Read a folder for the file manager, as it is now.
fn list(app: &mut App, folder: String) -> Result<()> {
    let files = read_folder(Path::new(&folder)).map_err(|e| format!("{e:#}"));
    let free = mount::space(Path::new(&folder)).ok().map(|space| space.available);
    app.set_files(folder, files, unix_now()?);
    app.set_file_space(free);
    Ok(())
}

/// Read a folder of `place` to choose a file to install in, as it is now;
/// `folder` is its path from the place's top.
fn list_place(app: &mut App, place: Place, folder: String) -> Result<()> {
    let at = in_place(place, &folder);
    let files = read_folder(&at).map_err(|e| format!("{e:#}"));
    // The folder is kept by its full path: the chips move a chooser to a
    // storage outside the place it started in, and every step under it
    // stays on the same storage.
    app.set_place(place, at.to_string_lossy().into_owned(), files, unix_now()?);
    Ok(())
}

/// List a folder of `place` for choosing a kernel module, as [`list_place`]
/// lists one for choosing a package.
fn list_ko_place(app: &mut App, place: Place, folder: String) -> Result<()> {
    let at = in_place(place, &folder);
    let files = read_folder(&at).map_err(|e| format!("{e:#}"));
    app.set_ko_place(place, at.to_string_lossy().into_owned(), files, unix_now()?);
    Ok(())
}

/// Where `path`, from the top of `place`, is: internal storage is the
/// owner's shared storage, where the data partition shows it.
fn in_place(place: Place, path: &str) -> PathBuf {
    // A path from the top of the phone is taken as it is: a chooser that
    // moved to another storage keeps the full path of the folder shown.
    if path.starts_with('/') {
        return PathBuf::from(path);
    }
    let top = match place {
        Place::Storage => Path::new(skyward_crypto::data::SDCARD),
        Place::UsbDrive => Path::new(USB_DRIVE),
    };
    if path.is_empty() {
        top.to_path_buf()
    } else {
        top.join(path)
    }
}



/// Save the logs chosen into a folder of their own in `into`, named by when
/// they were saved in the zone the settings chose: the recovery's own, with
/// what update_engine wrote while it last installed an update and what the
/// last install script wrote, and the kernel's. Each file is owned as a
/// copy into the folder would be. Gives the folder.
fn export_logs(recovery: bool, kernel: bool, system: bool, last_start: bool, into: &Path, zone: &TimeZone) -> Result<PathBuf> {
    let there = into.ancestors().find(|p| p.exists()).context("the root is always there")?;
    let ownership = ownership(there)?;
    let folder = into.join(skyward_ui::fmt::stamp(unix_now()?, zone));
    skyward_files::make_folders(&folder, ownership)?;
    let save = |name: &str, contents: &[u8]| -> Result<()> {
        let path = folder.join(name);
        let mut file = skyward_files::make_file(&path, ownership)?;
        file.write_all(contents).with_context(|| format!("write {}", path.display()))?;
        file.sync_all().with_context(|| format!("write {}", path.display()))
    };
    if recovery {
        save("recovery.log", &fs::read(skyward_sys::LOG).with_context(|| format!("read {}", skyward_sys::LOG))?)?;
        for (name, path) in [("update_engine.log", skyward_install::ENGINE_LOG), ("install-script.log", skyward_install::SCRIPT_LOG)] {
            match fs::read(path) {
                Ok(log) => save(name, &log)?,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e).with_context(|| format!("read {path}")),
            }
        }
    }
    if kernel {
        save("kernel.log", skyward_sys::kernel_log()?.as_bytes())?;
    }
    if system {
        let out = std::process::Command::new("logcat").arg("-d").output().context("run logcat")?;
        if !out.status.success() {
            return Err(anyhow::anyhow!("logcat said {}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        save("system.log", &out.stdout)?;
    }
    if last_start {
        let mut kept = Vec::new();
        let mut names: Vec<PathBuf> = fs::read_dir("/sys/fs/pstore")
            .context("read /sys/fs/pstore")?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("dmesg")))
            .collect();
        names.sort();
        for path in names {
            kept.extend_from_slice(&fs::read(&path).with_context(|| format!("read {}", path.display()))?);
            if !kept.ends_with(b"\n") {
                kept.push(b'\n');
            }
        }
        if kept.is_empty() {
            return Err(anyhow::anyhow!("no records were kept across the last start"));
        }
        save("last-start.log", &kept)?;
    }
    Ok(folder)
}

/// Save `frame`, what the panel shows, as a picture named for when it was
/// taken: into the gallery's screenshots where internal storage is open, as
/// `storage` says, and otherwise into the recovery's own memory until it
/// opens. Each is made as the system makes what it saves there.
fn save_screenshot(frame: &Canvas, storage: bool, zone: &TimeZone) -> Result<Shot> {
    let (folder, shot) = match storage {
        true => (Path::new(skyward_crypto::data::SDCARD).join(SCREENSHOTS), Shot::Album),
        false => (PathBuf::from(HELD_SCREENSHOTS), Shot::Held),
    };
    let there = folder.ancestors().find(|p| p.exists()).context("the root is always there")?;
    let ownership = ownership(there)?;
    skyward_files::make_folders(&folder, ownership)?;
    let path = folder.join(skyward_ui::fmt::screenshot_name(unix_ms_now()?, zone));
    let file = skyward_files::make_file(&path, ownership)?;
    let mut out = std::io::BufWriter::new(&file);
    frame.write_png(&mut out).with_context(|| format!("write {}", path.display()))?;
    out.flush().with_context(|| format!("write {}", path.display()))?;
    drop(out);
    file.sync_all().with_context(|| format!("write {}", path.display()))?;
    skyward_sys::kmsg(&format!("screenshot saved as {}", path.display()))?;
    Ok(shot)
}

/// Move the screenshots held while internal storage was closed into the
/// gallery's, now that it is open: each keeps its name, and is made there
/// as the system makes what it saves.
fn keep_held_screenshots() -> Result<()> {
    let held = Path::new(HELD_SCREENSHOTS);
    let shots = match fs::read_dir(held) {
        Ok(entries) => entries.map(|e| e.map(|e| e.path())).collect::<std::io::Result<Vec<_>>>().with_context(|| format!("read {}", held.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e).with_context(|| format!("read {}", held.display())),
    };
    if shots.is_empty() {
        return Ok(());
    }
    let album = Path::new(skyward_crypto::data::SDCARD).join(SCREENSHOTS);
    let there = album.ancestors().find(|p| p.exists()).context("the root is always there")?;
    let ownership = ownership(there)?;
    skyward_files::make_folders(&album, ownership)?;
    let stop = std::sync::atomic::AtomicBool::new(false);
    skyward_files::move_into(&shots, &album, skyward_files::Clash::KeepBoth, ownership, &stop, &mut |_| {})?;
    skyward_sys::kmsg(&format!("{} screenshots held in {} moved into {}", shots.len(), held.display(), album.display()))
}

/// The folder backups go in and are found in, in `place`.
fn backups_in(place: Place) -> PathBuf {
    in_place(place, skyward_backup::FOLDER)
}

/// The backups in `place`: each folder in its backups folder, with what its
/// manifest records or why that cannot be read. A place with no backups
/// folder has none.
fn backups_at(place: Place) -> Result<Vec<BackupEntry>> {
    let folder = backups_in(place);
    let entries = match fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("read {}", folder.display())),
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("read {}", folder.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || !entry.file_type().with_context(|| format!("look at {}", entry.path().display()))?.is_dir() {
            continue;
        }
        let held = skyward_backup::Manifest::read(&entry.path()).map(|m| held(&m)).map_err(|e| format!("{e:#}"));
        found.push(BackupEntry { place, name, held });
    }
    Ok(found)
}

/// What a backup's manifest records, as the pages show it.
fn held(m: &skyward_backup::Manifest) -> Held {
    Held {
        made: m.made,
        name: m.name.clone(),
        note: m.note.clone(),
        size: m.size(),
        parts: m.parts(),
        device: m.device.clone(),
        system: m.system.clone(),
        slot: skyward_vab::Slot::from_suffix(&m.slot),
        left_out: m
            .items
            .iter()
            .flat_map(|it| {
                it.unread.iter().map(|u| LeftOut {
                    path: u.path.clone(),
                    why: match u.why {
                        skyward_backup::archive::Why::NoKey => LeftOutWhy::NoKey,
                        skyward_backup::archive::Why::Changed => LeftOutWhy::Changed,
                        skyward_backup::archive::Why::Failed => LeftOutWhy::Failed(u.said.clone().unwrap_or_default()),
                    },
                })
            })
            .collect(),
    }
}

/// Look for backups in the places asked, the restore page showing what is
/// found and saying why a place could not be looked in.
fn find_backups(app: &mut App, storage: bool, usb: bool, now: u64) {
    let mut found = Vec::new();
    for (place, look) in [(Place::Storage, storage), (Place::UsbDrive, usb)] {
        if look {
            match backups_at(place) {
                Ok(mut there) => found.append(&mut there),
                Err(e) => app.report(&format!("{e:#}"), now),
            }
        }
    }
    app.set_backups(found);
}

/// Delete the backup in `folder` of `place`; a USB drive, shown read-only,
/// is made writable for it and read-only again after.
fn delete_backup(place: Place, folder: &Path) -> Result<()> {
    let drive = Path::new(USB_DRIVE);
    if place == Place::UsbDrive {
        skyward_block::mount::remount_writable(drive, true)?;
    }
    let deleted = fs::remove_dir_all(folder).with_context(|| format!("delete {}", folder.display()));
    if place == Place::UsbDrive {
        let read_only = skyward_block::mount::remount_writable(drive, false);
        deleted?;
        return read_only;
    }
    deleted
}

/// How backing up or restoring ended, as its page tells it.
fn backup_end(end: backup::End) -> BackupEnd {
    match end {
        backup::End::Saved(folder) => {
            BackupEnd::Saved(folder.file_name().expect("a backup's folder has a name").to_string_lossy().into_owned())
        }
        backup::End::Restored { unmade } => BackupEnd::Restored { unmade: unmade.iter().map(|p| p.display().to_string()).collect() },
        backup::End::Stopped => BackupEnd::Stopped,
        backup::End::Refused(refusal) => BackupEnd::Refused(match refusal {
            backup::Refusal::Room { needed, free } => BackupRefusal::Room { needed, free },
            backup::Refusal::Update(state) => BackupRefusal::Update(state),
            backup::Refusal::OtherPhone(device) => BackupRefusal::OtherPhone(device),
            backup::Refusal::Resized(name) => BackupRefusal::Resized(name),
            backup::Refusal::OlderAndroid { was, now } => BackupRefusal::OlderAndroid { was, now },
        }),
        backup::End::Failed(why) => BackupEnd::Failed(why),
    }
}

/// Now, in Unix seconds.
fn unix_now() -> Result<i64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH).context("the clock is before 1970")?.as_secs() as i64)
}

/// Now, in Unix milliseconds.
fn unix_ms_now() -> Result<i64> {
    Ok(SystemTime::now().duration_since(UNIX_EPOCH).context("the clock is before 1970")?.as_millis() as i64)
}

/// The USB drive plugged in, and whether it is shown at [`USB_DRIVE`] or
/// why it could not be.
struct Plugged {
    drive: Drive,
    shown: Result<(), String>,
}

/// Look for the USB drive plugged in: one gone is taken away from where it
/// was shown, even with files on it still open, and one found in two looks
/// running is shown, the kernel having listed its partitions by then.
/// `seen` is a drive found by the look before that is not shown yet. What
/// the pages are told comes back when it changed.
fn look_for_drive(plugged: &mut Option<Plugged>, seen: &mut Option<String>) -> Result<Option<Option<UsbDrive>>> {
    let found = usb::drives()?.into_iter().find(Drive::ready);
    if let Some(p) = plugged {
        if found.is_some_and(|d| d.disk == p.drive.disk) {
            return Ok(None);
        }
        if p.shown.is_ok() {
            // The drive may have gone with its mount, as one taken out
            // after the eject row was used has: nothing is left to detach.
            if let Err(e) = skyward_block::mount::umount_detach(Path::new(USB_DRIVE)) {
                skyward_sys::kmsg(&format!("the USB drive's mount could not be detached: {e:#}"))?;
            }
        }
        skyward_sys::kmsg(&format!("USB drive {} is gone", p.drive.disk))?;
        *plugged = None;
        *seen = None;
        return Ok(Some(None));
    }
    let Some(drive) = found else {
        *seen = None;
        return Ok(None);
    };
    if seen.as_deref() != Some(drive.disk.as_str()) {
        *seen = Some(drive.disk.clone());
        return Ok(None);
    }
    let shown = match usb::mount(&drive, Path::new(USB_DRIVE)) {
        Ok((part, filesystem)) => {
            skyward_sys::kmsg(&format!("USB drive {part} shown at {USB_DRIVE} as {filesystem}"))?;
            Ok(())
        }
        Err(e) => {
            skyward_sys::kmsg(&format!("USB drive {} not shown: {e:#}", drive.disk))?;
            Err(format!("{e:#}"))
        }
    };
    let told = match &shown {
        Ok(()) => UsbDrive::Shown,
        Err(why) => UsbDrive::Unreadable(why.clone()),
    };
    *plugged = Some(Plugged { drive, shown });
    *seen = None;
    Ok(Some(Some(told)))
}

/// What a choice on the clash page asks of the work on files.
fn clash_rule(choice: ClashChoice) -> skyward_files::Clash {
    match choice {
        ClashChoice::Replace => skyward_files::Clash::Replace,
        ClashChoice::Skip => skyward_files::Clash::Skip,
        ClashChoice::KeepBoth => skyward_files::Clash::KeepBoth,
    }
}

/// What a copy or move into the folder `into` gives the entries it makes.
/// On the data partition each takes the owner, group and label the folder
/// gives its own, as the system makes them there; in shared storage, the
/// folder's permissions as well. Elsewhere each keeps what it had.
fn ownership(into: &Path) -> Result<Ownership> {
    use skyward_crypto::data;
    let at = Path::new(data::MOUNT);
    if !skyward_block::mount::is_mount_point(at)? {
        return Ok(Ownership::Kept);
    }
    let here = fs::metadata(into).with_context(|| format!("look at {}", into.display()))?;
    if here.dev() != fs::metadata(at).with_context(|| format!("look at {}", at.display()))?.dev() {
        return Ok(Ownership::Kept);
    }
    let real = fs::canonicalize(into).with_context(|| format!("find {}", into.display()))?;
    let shared = [data::SHARED_STORAGE, data::SDCARD].iter().any(|s| real.starts_with(s));
    Ok(if shared { Ownership::Shared } else { Ownership::Folder })
}

/// Why a folder or a file was not made, as its page tells it: its name is
/// taken, the filesystem it goes on is shown read only, or what the system
/// says.
fn folder_refused(e: &anyhow::Error) -> FolderRefused {
    if e.is::<skyward_files::Taken>() {
        FolderRefused::Taken
    } else if skyward_files::read_only(e) {
        FolderRefused::ReadOnly
    } else {
        FolderRefused::Failed(format!("{e:#}"))
    }
}

/// The page's name for a part erasing goes through.
fn part(step: Step) -> Part {
    match step {
        Step::Data => Part::Data,
        Step::Cache => Part::Cache,
        Step::Metadata => Part::Metadata,
        Step::AppData => Part::AppData,
        Step::Media => Part::Media,
        Step::AppCaches => Part::AppCaches,
        Step::SystemCaches => Part::SystemCaches,
        Step::Art => Part::Art,
        Step::Logs => Part::Logs,
        Step::Updates => Part::Updates,
        Step::Modules => Part::Modules,
        Step::Systems => Part::Systems,
        Step::Apps => Part::Apps,
        Step::Settings => Part::Settings,
        Step::Storage => Part::Storage,
    }
}

/// The part of the phone a choice of the wipe page erases.
fn step(choice: Wipe) -> Step {
    match choice {
        Wipe::AppData => Step::AppData,
        Wipe::Media => Step::Media,
        Wipe::Modules => Step::Modules,
        Wipe::AppCaches => Step::AppCaches,
        Wipe::SystemCaches => Step::SystemCaches,
        Wipe::Art => Step::Art,
        Wipe::Cache => Step::Cache,
        Wipe::Logs => Step::Logs,
        Wipe::Updates => Step::Updates,
    }
}

/// What a factory reset that keeps files leaves of internal storage, as
/// misc and the eraser name what its page chose.
fn keeps(keep: Keep) -> Keeps {
    match keep {
        Keep::Storage => Keeps::Storage,
        Keep::Backups => Keeps::Backups,
        Keep::Nothing => unreachable!("a reset that keeps nothing erases the data partition whole"),
    }
}

/// Start a factory reset that keeps files, its page following it; why it
/// cannot start ends it at once, on the same page. `asked` when it answers
/// the system, which could not start.
fn keeping_reset(app: &mut App, keep: Keep, systems: bool, asked: bool) -> Result<Eraser> {
    match wipe::reset(keeps(keep), systems) {
        Ok(reset) => {
            app.reset_started(keep, systems, asked, reset.steps().into_iter().map(part).collect());
            Eraser::start(move |tell| reset.carry_out(tell))
        }
        Err(stop) => {
            app.reset_started(keep, systems, asked, Vec::new());
            Eraser::stopped(stop)
        }
    }
}

/// How erasing stopped, as its page tells it.
fn erase_stop(stop: wipe::Stop) -> EraseStop {
    match stop {
        wipe::Stop::Refused(wipe::Refusal::Update(hold)) => EraseStop::Update(hold),
        wipe::Stop::Refused(wipe::Refusal::NotRebuilt) => EraseStop::NotRebuilt,
        wipe::Stop::Refused(wipe::Refusal::NoCache) => EraseStop::NoCache,
        wipe::Stop::Closed(why) => EraseStop::Closed(why),
        wipe::Stop::Locked(users) => EraseStop::Locked(users),
        wipe::Stop::Failed(step, e) => EraseStop::Failed(part(step), format!("{e:#}")),
    }
}

/// Start erasing all user data, its page following it; why it cannot
/// start ends it at once, on the same page. `asked` when the system asked
/// for it; `reformat` the filesystem every part is made afresh as, where
/// one was asked for.
fn factory_reset(app: &mut App, keep_memtag_mode: bool, asked: bool, reformat: Option<String>) -> Result<Eraser> {
    match wipe::factory_reset(reformat) {
        Ok(plan) => {
            app.erase_started(true, asked, plan.steps().into_iter().map(part).collect());
            Eraser::start(move |tell| plan.carry_out(keep_memtag_mode, tell))
        }
        Err(stop) => {
            app.erase_started(true, asked, Vec::new());
            Eraser::stopped(stop)
        }
    }
}

/// The argument that says a reset started and did not end.
/// Start erasing all user data for rescue, the installing page saying so
/// meanwhile: as a factory reset erases it, the memory tagging asked of the
/// bootloader forgotten too.
fn rescue_wipe(app: &mut App) -> Result<Eraser> {
    app.rescue_wiping();
    match wipe::factory_reset(None) {
        Ok(plan) => Eraser::start(move |tell| plan.carry_out(false, tell)),
        Err(stop) => Eraser::stopped(stop),
    }
}

/// Start erasing parts on their own, its page following it: parts of the
/// data partition, and the cache partition, made afresh as `reformat`
/// where the system asked for that filesystem; `logs` are the phone's own
/// log folders. `asked` when the system asked for it.
fn parts_wipe(app: &mut App, steps: Vec<Step>, logs: &[String], asked: bool, reformat: Option<String>) -> Result<Eraser> {
    parts_wipe_with(app, steps, logs, asked, reformat, app.state.keep_backups)
}

/// As [`parts_wipe`], keeping the backups or not as `keep_backups` says.
fn parts_wipe_with(
    app: &mut App,
    steps: Vec<Step>,
    logs: &[String],
    asked: bool,
    reformat: Option<String>,
    keep_backups: bool,
) -> Result<Eraser> {
    match wipe::parts(steps, logs, reformat, keep_backups) {
        Ok(parts) => {
            app.erase_started(false, asked, parts.steps().into_iter().map(part).collect());
            Eraser::start(move |tell| parts.carry_out(tell))
        }
        Err(stop) => {
            app.erase_started(false, asked, Vec::new());
            Eraser::stopped(stop)
        }
    }
}

/// The reasons the bootloader gives for a start that followed the kernel
/// stopping, as Android's own recovery lists them; it does not start an
/// install the system asked for before such a start.
const PANICS: [&str; 2] = ["kernel_panic", "Panic"];

/// Whether the phone came to the recovery after its kernel stopped.
pub fn panicked() -> bool {
    skyward_sys::prop("ro.boot.bootreason").is_some_and(|reason| PANICS.iter().any(|p| p.eq_ignore_ascii_case(&reason)))
}

/// An install the system asked for that waits for the data partition to
/// open, or for the user whose own files hold the package to unlock them.
struct Pending {
    package: asked::Asked,
    needs: Needs,
    retry: bool,
}

/// Start installing the package the system asked for.
fn install_asked(programs: &[Service], app: &App, pending: Pending) -> Result<Installer> {
    if pending.needs == Needs::Cache {
        let cache = wipe::cache()?.context("the phone has no cache partition")?;
        let at = Path::new(&cache.mount_point);
        if !mount::is_mount_point(at)? {
            fs::create_dir_all(at).with_context(|| format!("make {}", at.display()))?;
            mount::mount_ro(Path::new(&fstab::device(&cache)?), at)?;
        }
    }
    Installer::asked(pending.package, pending.retry, detach(programs.to_vec()), install_options(app))
}

/// Where a reboot rescue asked for goes: the target, and whether it is
/// rescue again, which the recovery is told in misc.
fn rescue_target(target: &str) -> (Target, bool) {
    match target {
        "bootloader" => (Target::Bootloader, false),
        "fastboot" => (Target::Fastboot, false),
        "recovery" => (Target::Recovery, false),
        "rescue" => (Target::Recovery, true),
        // As minadbd has it, anything else starts the system.
        _ => (Target::System, false),
    }
}

/// How a partition's work ended, as its page tells it.
fn item_end(item: partwork::Item) -> ItemEnd {
    match item {
        partwork::Item::Erased => ItemEnd::Erased,
        partwork::Item::Unshared => ItemEnd::Unshared,
        partwork::Item::NotShared(filesystem) => ItemEnd::NotShared(filesystem),
        partwork::Item::Fixed(Fixed::Clean) => ItemEnd::Clean,
        partwork::Item::Fixed(Fixed::Fixed) => ItemEnd::Fixed,
        partwork::Item::Made => ItemEnd::Made,
        // What the program said shows below.
        partwork::Item::Fixed(Fixed::Failed) => ItemEnd::Failed(None),
        partwork::Item::Failed(why) => ItemEnd::Failed(Some(why)),
    }
}

/// Why work on whole partitions stopped, as its page tells it.
fn part_stop(stop: partwork::Stop) -> PartStop {
    match stop {
        partwork::Stop::Refused(refusal) => PartStop::Refused(refusal),
        partwork::Stop::Unmounted(base) => PartStop::Unmounted(base),
        partwork::Stop::Failed(why) => PartStop::Failed(why),
    }
}

/// The partitions the filesystem page lists, in this order, where the
/// phone's table has them: the data partition, /metadata and the cache
/// partition. Each comes with what it holds now, its size, and the other
/// filesystems the table lists for it that the recovery makes. The data
/// partition reads only through its decryption, so what it holds is known
/// only once it is open; until then, any of the table's filesystems may be
/// it, and where the table lists one, it is that. /metadata keeps the key
/// the data partition opens with, which making it afresh would lose, so it
/// is offered no other.
impl Pages<'_> {
    /// Look again for the drive, twice so a drive whose partitions the
    /// kernel has just listed is mounted on the second look, as the page
    /// opening and its scan row ask.
    fn scan_usb(&mut self) -> Result<()> {
        self.seen = None;
        let mut told = look_for_drive(&mut self.plugged, &mut self.seen)?;
        if told.is_none() {
            told = look_for_drive(&mut self.plugged, &mut self.seen)?;
        }
        if let Some(told) = told {
            self.app.set_usb_drive(told);
        }
        Ok(())
    }

    /// What the partition copy has to say: how far it has come, and how it
    /// ended.
    /// How the download stands, and how it ended.
    fn fetch_told(&mut self) {
        let Some(worker) = &self.fetcher else { return };
        let (done, total) = worker.progress();
        self.app.fetch_progress(done, total);
        let Some(ended) = worker.ended() else { return };
        self.fetcher = None;
        match ended {
            fetch::Ended::Done { path, bytes } => self.app.fetch_ended(Ok((path.display().to_string(), bytes))),
            fetch::Ended::Failed(why) => self.app.fetch_ended(Err(why)),
            fetch::Ended::Stopped => self.app.fetch_stopped(),
        }
    }

    /// How writing an image back stands, and how it ended.
    fn restore_told(&mut self) {
        let Some(restorer) = &self.restorer else { return };
        let mut last = None;
        while let Some(event) = restorer.poll() {
            last = Some(event);
        }
        match last {
            Some(partition::Event::Progress { done, total }) => self.app.image_restore_progress(done, total),
            Some(partition::Event::Done { bytes }) => {
                self.app.image_restore_ended(Ok(bytes));
                self.restorer = None;
            }
            Some(partition::Event::Stopped) => {
                self.app.image_restore_ended(Err("stopped".into()));
                self.restorer = None;
            }
            Some(partition::Event::Failed(why)) => {
                self.app.image_restore_ended(Err(why));
                self.restorer = None;
            }
            None => {}
        }
    }

    /// Begin a take: the folder made, the file opened, the encoders and the
    /// writer started.
    fn start_recording(&mut self) -> Result<(skyward_ui::record::Recorder, String, String)> {
        let (w, h) = self.surface.size();
        ensure!(w > 0 && h > 0, "the panel has no size");
        let folder = std::path::Path::new(skyward_crypto::data::SDCARD).join("DCIM/Screenrecords");
        let there = folder.ancestors().find(|p| p.exists()).context("the root is always there")?;
        let own = ownership(there)?;
        skyward_files::make_folders(&folder, own)?;
        let r = &self.app.state.record;
        let format = if r.format == 0 { skyward_ui::record::Format::Avi } else { skyward_ui::record::Format::Mp4 };
        let name = skyward_ui::fmt::record_name(unix_ms_now()?, self.app.state.zone(), format.ext());
        let path = folder.join(&name);
        let file = skyward_files::make_file(&path, own)?;
        let settings = skyward_ui::record::Settings::of((w, h), r.scale, r.quality, r.fps).with_format(format);
        let rec = skyward_ui::record::Recorder::start(file, path, (w, h), settings)?;
        let spec = format!(
            "{}×{} · q{} · {} fps · {}",
            settings.width,
            settings.height,
            settings.quality,
            settings.fps,
            match format {
                skyward_ui::record::Format::Avi => "AVI/MJPEG",
                skyward_ui::record::Format::Mp4 => "MP4/MJPEG",
            }
        );
        Ok((rec, name, spec))
    }

    fn export_told(&mut self) {
        let Some(exporter) = &self.exporter else { return };
        let mut last = None;
        while let Some(event) = exporter.poll() {
            last = Some(event);
        }
        match last {
            Some(partition::Event::Progress { done, total }) => self.app.part_export_progress(done, total),
            Some(partition::Event::Done { bytes }) => {
                self.app.part_export_ended(Ok(bytes));
                self.exporter = None;
            }
            Some(partition::Event::Stopped) => {
                self.app.part_export_ended(Err("stopped".into()));
                self.exporter = None;
            }
            Some(partition::Event::Failed(why)) => {
                self.app.part_export_ended(Err(why));
                self.exporter = None;
            }
            None => {}
        }
    }
}

/// Every partition the phone names, with its block device's size and, for
/// the ones the recovery knows without reading them, its filesystem.
fn read_partitions() -> Result<Vec<skyward_ui::app::PartRow>> {
    use std::collections::BTreeMap;
    let mut rows: BTreeMap<String, skyward_ui::app::PartRow> = BTreeMap::new();
    // The recovery's own table and the installed system's between them name
    // the logical partitions that have no by-name link, as my_bigball does.
    for file in ["/etc/recovery.fstab", "/vendor/etc/fstab.qcom", "/odm/etc/fstab.qcom"] {
        let Ok(text) = std::fs::read_to_string(file) else { continue };
        for entry in fstab::entries(&text) {
            let Some(name) = Path::new(&entry.device).file_name().and_then(|n| n.to_str()) else { continue };
            if name == "by-name" || name.is_empty() {
                continue;
            }
            let filesystem = (!matches!(entry.filesystem.as_str(), "auto" | "emmc")).then(|| entry.filesystem.clone());
            rows.entry(name.to_string()).or_insert(skyward_ui::app::PartRow { name: name.to_string(), size: 0, filesystem });
        }
    }
    for entry in std::fs::read_dir(skyward_block::BY_NAME).with_context(|| format!("read {}", skyward_block::BY_NAME))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let size = skyward_block::size_bytes(entry.path()).unwrap_or(0);
        let filesystem = match name.as_str() {
            DATA_PARTITION => mount::visible(Path::new("/data"))?.map(|v| v.filesystem),
            "metadata" => probe::filesystem(&entry.path())?,
            _ => None,
        };
        // A by-name link carries the slot suffix the table leaves off.
        let base = name.strip_suffix("_a").or_else(|| name.strip_suffix("_b")).unwrap_or(&name);
        let row = rows.entry(base.to_string()).or_insert(skyward_ui::app::PartRow { name: base.to_string(), size: 0, filesystem: None });
        row.size = row.size.max(size);
        if row.filesystem.is_none() {
            row.filesystem = filesystem;
        }
    }
    Ok(rows.into_values().collect())
}

fn read_filesystems() -> Result<Vec<FsRow>> {
    let mut rows = Vec::new();
    for (name, point) in [(DATA_PARTITION, "/data"), ("metadata", "/metadata"), ("cache", "/cache")] {
        let entries = fstab::read(point)?;
        let Some(entry) = entries.first() else { continue };
        let device = fstab::device(entry)?;
        let size = skyward_block::size_bytes(&device)?;
        let mut listed: Vec<String> = Vec::new();
        for e in &entries {
            if REFORMATS.contains(&e.filesystem.as_str()) && !listed.contains(&e.filesystem) {
                listed.push(e.filesystem.clone());
            }
        }
        let filesystem = match name {
            DATA_PARTITION => mount::visible(Path::new(point))?.map(|v| v.filesystem),
            _ => probe::filesystem(Path::new(&device))?,
        };
        let others = match (name, &filesystem) {
            ("metadata", _) => Vec::new(),
            (_, Some(held)) => listed.into_iter().filter(|fs| fs != held).collect(),
            (_, None) if listed.len() > 1 => listed,
            (_, None) => Vec::new(),
        };
        rows.push(FsRow { name: name.to_string(), mount_point: point.to_string(), filesystem, size, others });
    }
    Ok(rows)
}

/// The filesystem page's partition `name` for its work: the data partition,
/// or the table's first entry for another.
fn fs_part(name: &str) -> Result<partwork::Part> {
    if name == DATA_PARTITION {
        return Ok(partwork::Part::Data);
    }
    let point = format!("/{name}");
    let entry = fstab::read(&point)?.into_iter().next().with_context(|| format!("the phone's table has no {point}"))?;
    Ok(partwork::Part::Entry(entry))
}

/// What the pages act on: a touch or a key, what a program asked on the
/// recovery socket, or a USB drive plugged in or pulled out.
enum Incoming {
    /// The page shown first, which may ask for work as it shows.
    Arrived,
    Input(Event),
    Asked(Request),
    Drive(Option<UsbDrive>),
}

/// What a request on the recovery socket comes to. adbd asks for fastboot
/// while the slot's partitions are up, which fastbootd cannot work with, so
/// the phone restarts into fastboot as from the reboot page; fastbootd asks
/// for the recovery it runs in. A request that finds the recovery already
/// where it asks to be, as when the keys left fastboot first, needs nothing.
fn answer(request: Request, fastboot: bool) -> Vec<Effect> {
    match (request, fastboot) {
        (Request::Fastboot, false) => vec![Effect::Reboot(Target::Fastboot)],
        (Request::Recovery, true) => vec![Effect::EnterRecovery],
        _ => Vec::new(),
    }
}

/// Tell the pages which time zone the installed system is set to, where
/// one is named: `kept`, the one init keeps in the data partition, and
/// else the one the system is built to start in. A name the recovery
/// carries no rules for goes to the kernel log, and the clock stays in the
/// zone it keeps.
fn follow_system_zone(app: &mut App, kept: Option<&str>, info: &skyward_info::DeviceInfo) -> Result<()> {
    let Some(name) = kept.or(info.time_zone.as_deref()) else { return Ok(()) };
    match app.set_system_zone(name) {
        Ok(()) => skyward_sys::kmsg(&format!("the installed system keeps the time zone {name}")),
        Err(e) => skyward_sys::kmsg(&format!("the installed system's time zone is not followed: {e:#}")),
    }
}

/// Tell the pages whether the installed system's dark mode is on. The
/// setting is read once the data partition is open, where it is kept.
fn follow_system_dark(app: &mut App) -> Result<()> {
    match skyward_info::kept_night_mode(Path::new(skyward_crypto::data::MOUNT)) {
        Ok(dark) => app.set_system_dark(dark),
        Err(e) => skyward_sys::kmsg(&format!(
            "the installed system's dark mode was not read: {e:#}"
        ))?,
    }
    Ok(())
}

/// The time zone init keeps in the data partition, once that is mounted.
/// One that cannot be read goes to the kernel log, and counts as none.
fn kept_time_zone() -> Result<Option<String>> {
    match skyward_info::kept_time_zone(Path::new(skyward_crypto::data::MOUNT)) {
        Ok(zone) => Ok(zone),
        Err(e) => {
            skyward_sys::kmsg(&format!("the time zone the installed system keeps was not read: {e:#}"))?;
            Ok(None)
        }
    }
}

/// Tell the kernel log how the data partition was mounted, where opening
/// it mounted it: the check made first, in full where it found something,
/// and the device it is read through.
fn log_mounted(mounted: &Opened) -> Result<()> {
    if let Some(checked) = &mounted.checked {
        skyward_sys::kmsg(&format!("the check of {} ended with {}", mounted.mapped.display(), checked.status))?;
        if checked.status != 0 {
            for line in checked.said.lines() {
                skyward_sys::kmsg(line)?;
            }
        }
    }
    skyward_sys::kmsg(&format!("{} holds {} at {}", mounted.mapped.display(), mounted.filesystem, skyward_crypto::data::MOUNT))
}

/// Show what the data partition still keeps closed: the first user whose
/// own files wait on a screen lock they set themselves, with the control
/// that lock is answered with, or nothing. Users whose credential the phone
/// made up open behind the owner and are never asked; one that did not
/// open goes to the kernel log with why. Where the phone's secure hardware
/// still holds off tries at the screen lock asked for, as an earlier try
/// was told, the page counts the rest of the wait down.
fn show_closed(app: &mut App, closed: &[Closed], now: u64) -> Result<()> {
    use skyward_crypto::user::Lock;
    skyward_sys::kmsg(&format!("the users whose own files are still closed: {:?}", closed.iter().map(|c| c.user).collect::<Vec<_>>()))?;
    for c in closed {
        if let Some(why) = &c.why {
            skyward_sys::kmsg(&format!("the files of user {} stay closed: {why}", c.user))?;
        }
    }
    let waiting = closed.iter().find(|c| !c.made_up).map(|c| {
        let keys = match c.lock {
            Lock::PATTERN => Keys::Pattern,
            Lock::PIN => Keys::Digits,
            _ => Keys::Letters,
        };
        (c.user, keys)
    });
    app.data_waiting(waiting);
    if let Some((user, _)) = waiting
        && let Some(left) = decrypt::held_off(user)?
    {
        app.held_off(left, now);
    }
    Ok(())
}

/// What the file manager lists for a folder: its entries, folders and
/// links to folders first, then by name ignoring case, each folder with how
/// many entries it holds. An entry gone by the time it is looked at, as
/// processes in /proc go, is left out.
fn read_folder(path: &Path) -> Result<Vec<FileRow>> {
    let gone = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    let mut rows = Vec::new();
    for entry in fs::read_dir(path).with_context(|| format!("read {}", path.display()))? {
        let full = entry.with_context(|| format!("read {}", path.display()))?.path();
        let meta = match fs::symlink_metadata(&full) {
            Ok(meta) => meta,
            Err(e) if gone(&e) => continue,
            Err(e) => return Err(e).with_context(|| format!("stat {}", full.display())),
        };
        let kind = if meta.file_type().is_symlink() {
            let target = fs::read_link(&full).with_context(|| format!("read the link {}", full.display()))?;
            // A link to nothing leads to no folder.
            let folder = match fs::metadata(&full) {
                Ok(to) => to.is_dir(),
                Err(e) if gone(&e) => false,
                Err(e) => return Err(e).with_context(|| format!("follow {}", full.display())),
            };
            FileKind::Link { target: target.to_string_lossy().into_owned(), folder }
        } else if meta.is_dir() {
            // A folder that may not be read shows that in place of a count.
            let items = match fs::read_dir(&full) {
                Ok(inside) => Some(inside.count()),
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => None,
                Err(e) if gone(&e) => continue,
                Err(e) => return Err(e).with_context(|| format!("read {}", full.display())),
            };
            FileKind::Folder { items }
        } else if meta.is_file() {
            FileKind::File
        } else {
            FileKind::Special
        };
        let name = full.file_name().with_context(|| format!("{} has no name", full.display()))?.to_string_lossy().into_owned();
        rows.push(FileRow { name, kind, size: meta.len(), modified: meta.mtime(), mode: meta.mode(), uid: meta.uid(), gid: meta.gid() });
    }
    rows.sort_by_key(|r| (!matches!(r.kind, FileKind::Folder { .. } | FileKind::Link { folder: true, .. }), r.name.to_lowercase()));
    Ok(rows)
}

/// The slot's logical partitions and how each shows now, for the mount page.
/// A mounted partition is in use when a program holds it, or when one of
/// `services` this phone's build of the hardware runs is run from it: those
/// are started again from there whenever they end.
fn read_mounts(services: &[Service]) -> Result<Vec<skyward_ui::app::MountRow>> {
    use skyward_ui::app::MountRow;
    let slot = skyward_vab::current_slot()?.context("not an A/B phone")?;
    let shown = skyward_vab::mounted_partitions(slot)?;
    let holders = skyward_block::mount::holders()?;
    let props = skyward_info::installed_props(slot)?;
    let services: Vec<&Service> = services.iter().filter(|s| s.runs_on(&props)).collect();
    let mut rows = Vec::new();
    for base in skyward_vab::slot_bases(slot)? {
        let point = skyward_vab::mount_point(&base);
        let name = format!("{base}{}", slot.suffix());
        let mounted = shown.iter().find(|m| m.partition == name);
        let mut using = BTreeSet::new();
        if let Some(m) = mounted {
            using.extend(holders.get(&skyward_block::devnum(&m.device)?).into_iter().flatten().cloned());
            for s in services.iter().filter(|s| !s.oneshot && s.uses(&point)) {
                let program = Path::new(&s.path).file_name().with_context(|| format!("{} names no program", s.path))?;
                using.insert(program.to_string_lossy().into_owned());
            }
        }
        rows.push(MountRow {
            base,
            point: point.display().to_string(),
            mounted: mounted.is_some(),
            holders: using.into_iter().collect(),
        });
    }
    Ok(rows)
}

/// What the phone's boot control holds of the slots, or why it cannot be
/// asked.
fn read_slots() -> Result<skyward_vab::BootSlots, String> {
    let read = || -> Result<skyward_vab::BootSlots> {
        let (binder, hardware) = (skyward_binder::driver::Binder::open()?, skyward_binder::driver::Binder::hardware()?);
        let control = skyward_vab::boot::BootControl::open(&binder, &hardware)?;
        control.slots()
    };
    read().map_err(|e| format!("{e:#}"))
}

/// Have the bootloader start `slot` next and give what the boot control
/// holds of the slots then, unless an update is in flight: it set the
/// slot it needs itself.
fn set_slot(slot: skyward_vab::Slot) -> Result<skyward_vab::BootSlots, String> {
    let set = || -> Result<skyward_vab::BootSlots> {
        let state = skyward_vab::snapshot_state()?;
        ensure!(state == skyward_vab::SnapshotState::None, "an update is in flight ({state:?}), and it set the slot it needs");
        // The second system starts only from the slot its boot set was put
        // in, and the installed system's goes back there first.
        skyward_systems::install::ensure_installed()?;
        let (binder, hardware) = (skyward_binder::driver::Binder::open()?, skyward_binder::driver::Binder::hardware()?);
        let control = skyward_vab::boot::BootControl::open(&binder, &hardware)?;
        // Never leave the bootloader choosing a slot its boot control has
        // marked unbootable: the next start would not find a system there.
        let before = control.slots()?;
        ensure!(before.active != slot, "slot {} already starts next", slot.letter());
        ensure!(before.bootable[slot.number() as usize], "slot {} is marked unbootable, so it was not set active", slot.letter());
        control.set_active(slot)?;
        skyward_sys::kmsg(&format!("slot {} starts next", slot.letter()))?;
        control.slots()
    };
    set().map_err(|e| format!("{e:#}"))
}

/// What has to happen before an update writes over the installed system's
/// partitions: the files the phone's own programs run from stay in memory,
/// and the booted slot's partitions come off.
fn detach(services: Vec<Service>) -> Detach {
    Box::new(move || {
        let slot = skyward_vab::current_slot()?.context("not an A/B phone")?;
        let mounted = skyward_vab::mounted_partitions(slot)?;
        let busy = services::pin(&services, &mounted)?;
        skyward_vab::release_partitions(slot, &busy)
    })
}

/// What an install does besides installing, as the install page's switches
/// are set: puts Skyward back into the recovery partitions it writes over,
/// on a phone that has them, and checks a zip's signature before its
/// install script runs.
fn install_options(app: &App) -> Options {
    Options {
        keep: app.state.keep_recovery && app.state.recovery_partitions,
        signed: app.state.check_signature,
        disable_avb: app.state.disable_avb,
    }
}

/// The pictures a wallpaper folder holds, in name order: the kinds the
/// decoder reads.
fn wallpaper_folder(dir: &str) -> (Vec<String>, Option<String>) {
    if dir.is_empty() {
        return (Vec::new(), None);
    }
    let mut files: Vec<String> = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => return (files, Some(format!("the folder does not read: {e}"))),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
        if [".jpg", ".jpeg", ".png"].iter().any(|ext| name.ends_with(ext)) {
            files.push(path.to_string_lossy().into_owned());
        }
    }
    files.sort();
    (files, None)
}

/// How often the WLAN page scans while it shows.
const SCAN_EVERY: Duration = Duration::from_secs(10);

fn wlan_worker(w: &Option<wlan::Worker>) -> Result<&wlan::Worker> {
    w.as_ref().context("the phone's WLAN is not brought up")
}

/// The installed system, as the update server is told of it.
fn installed(cfg: &DeviceConfig, info: &skyward_info::DeviceInfo) -> Result<Installed> {
    let slot = info.slot.context("only an A/B phone is updated")?;
    let props = skyward_info::installed_props(slot)?;
    let prop = |name: &str| props.get(name).cloned().with_context(|| format!("the installed system says no {name}"));
    Ok(Installed {
        device: prop("ro.product.mod_device")?,
        version: prop(&cfg.device.os_version_prop)?,
        android: prop("ro.build.version.release")?,
        unlocked: skyward_block::boot_param("androidboot.flash.locked")?.as_deref() == Some("0"),
    })
}

/// Where `release`'s full package is downloaded to.
fn downloaded(release: &Release) -> PathBuf {
    Path::new(skyward_crypto::data::SDCARD).join(DOWNLOADS).join(&release.name)
}

/// What internal storage holds of `release`'s full package; nothing while it
/// cannot be read.
fn have(app: &App, release: &Release) -> Have {
    if !app.state.data.storage_open() {
        return Have::Nothing;
    }
    let path = downloaded(release);
    let size = |p: &Path| match fs::metadata(p) {
        Ok(m) => Some(m.len()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            let _ = skyward_sys::kmsg(&format!("read {}: {e}", p.display()));
            None
        }
    };
    match (size(&path), size(&download::partial(&path))) {
        (Some(whole), _) => Have::Whole(whole),
        (None, Some(part)) => Have::Part(part),
        (None, None) => Have::Nothing,
    }
}

/// Wait until a device, the installer or the recovery socket has something,
/// or `timeout_ms` passes.
fn wait(fds: &[i32], timeout_ms: i32) -> Result<()> {
    let mut polls: Vec<libc::pollfd> = fds.iter().map(|&fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 }).collect();
    let n = unsafe { libc::poll(polls.as_mut_ptr(), polls.len() as libc::nfds_t, timeout_ms) };
    if n < 0 {
        let err = std::io::Error::last_os_error();
        if err.kind() != std::io::ErrorKind::Interrupted {
            return Err(err).context("poll input devices");
        }
    }
    Ok(())
}

/// How work on files ended, as its page tells it.
fn job_end(end: filework::End) -> JobEnd {
    match end {
        filework::End::Done => JobEnd::Done,
        filework::End::Stopped => JobEnd::Stopped,
        filework::End::Failed(why) => JobEnd::Failed(why),
    }
}

/// Run the pages. What `request`, read from misc, asks for decides the
/// first of them; asking for nothing, they start at `start`. `programs`
/// are the phone's own that the recovery keeps running: the
/// configuration's, and those the phone's partitions name for its keys.
/// `kept` is what the settings file held as the recovery started.
#[allow(clippy::too_many_arguments)]
pub fn run(cfg: &DeviceConfig, programs: &[Service], font: &Path, mono: &Path, kept: Kept, request: bcb::Request, start: Screen, dump: Option<&Path>) -> Result<()> {
    let mut pages = Pages::open(cfg, programs, font, mono, kept, request, start, dump)?;
    pages.begin()?;
    // The phone sleeps while its screen is off and nothing needs it awake.
    let sleeper = Sleeper::start()?;
    // A uevent may be a charger or a computer attached or taken away: the
    // battery is read at once, and the phone stays awake until it is.
    let uevents = uevent::Listener::open()?;
    loop {
        pages.turn(&sleeper, &uevents)?;
    }
}

/// The pages, and all the loop that runs them holds from one turn to the
/// next: the panel and what is drawn on it, what the phone tells of
/// itself, the request from misc, and the work under way, each on a thread
/// of its own.
/// How long after a tap a second one is the double tap that lights the dark
/// panel: the phone's own system takes two inside 300 ms, with the second
/// allowed a little after that.
const DOUBLE_TAP_MS: u64 = 350;

/// Light or put out the torch. The Ace 6's single flash LED is
/// `led:torch_0`, gated by `led:switch_0`; other OnePlus phones bring up
/// different labels, so the flash node is the fallback.
fn torch(on: bool) -> Result<()> {
    torch_at(Path::new("/sys/class/leds"), on)
}

/// The LED work behind [`torch`], with the LED folder given so a test can
/// stand one up.
fn torch_at(leds: &Path, on: bool) -> Result<()> {
    let ace = leds.join("led:torch_0");
    let ace6 = ace.join("brightness").exists();
    let chosen = if ace6 {
        ace
    } else {
        let named = leds.join("white:flash-1");
        if named.join("brightness").exists() {
            named
        } else {
            fs::read_dir(leds)
                .ok()
                .and_then(|entries| {
                    entries.flatten().map(|entry| entry.path()).find(|path| {
                        let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
                        (name.contains("flash") || name.contains("torch")) && path.join("brightness").exists()
                    })
                })
                .context("this phone's torch LED is not there")?
        }
    };
    let max = fs::read_to_string(chosen.join("max_brightness"))
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(255);
    // The 300 some shortcuts write gets the flash very hot. 100 is bright
    // and stays below that; the LED's own maximum still caps it.
    let level = if on { if ace6 { 100.min(max) } else { max } } else { 0 };
    fs::write(chosen.join("brightness"), level.to_string())
        .with_context(|| format!("set the torch LED {}", chosen.display()))?;
    let switch = leds.join("led:switch_0");
    if switch.join("brightness").exists() {
        let value = if on { 1 } else { 0 };
        fs::write(switch.join("brightness"), value.to_string())
            .with_context(|| format!("set the torch switch {}", switch.display()))?;
    }
    let _ = skyward_sys::kmsg(&format!(
        "torch {}: {} at {}{}",
        if on { "on" } else { "off" },
        chosen.display(),
        level,
        if switch.join("brightness").exists() { format!(", switch {}", if on { 1 } else { 0 }) } else { String::new() }
    ));
    Ok(())
}

/// The control center pulled down from the status bar under a finger: where
/// the finger came down, and how far the panel has come with it.
struct Sheet {
    start_y: f32,
    offset: f32,
    /// Whether the panel is being pushed back up, over the page it opened
    /// from.
    closing: bool,
}

struct Pages<'a> {
    cfg: &'a DeviceConfig,
    /// The phone's own programs that the recovery keeps running.
    programs: &'a [Service],
    /// What misc asked for as the recovery started.
    request: bcb::Request,
    /// Where each frame shown is written as well.
    dump: Option<&'a Path>,
    app: App,
    info: skyward_info::DeviceInfo,
    unread: Untaken,
    fonts: Fonts,
    surface: KmsSurface,
    /// The frame last drawn.
    screen: Canvas,
    inputs: Inputs,
    touch_resume: Option<Instant>,
    started: Instant,
    /// Whether the wait for a touch panel to come up is over.
    touch_known: bool,
    /// adbd and fastbootd ask over it to go over to fastboot and back.
    control: Option<Control>,
    haptics: Option<Haptics>,
    backlight: Option<Backlight>,
    keeper: Keeper,
    exporter: Option<partition::Exporter>,
    /// The thread offering a folder to the network, while it runs.
    files: Option<fileserve::Server>,
    /// The thread fetching a file from an address, while it runs.
    fetcher: Option<fetch::Worker>,
    /// The thread writing an image back into its partition, while it runs.
    restorer: Option<partition::Restorer>,
    /// The recorder, while a take runs.
    recorder: Option<skyward_ui::record::Recorder>,
    shown_clock: String,
    /// The page shown first, until it has been told it shows.
    arriving: Option<Incoming>,
    /// The readings are taken again on a thread of their own; those taken
    /// here as work ends say how it left the phone, and readings started
    /// before them are out of date.
    readings: Readings,
    read_at: Instant,
    /// When the battery was asked for at once, after a uevent; the phone
    /// stays awake until it is read.
    asked: Option<Instant>,
    /// Whether the panel's frame memory has been blacked out for an off
    /// panel; cleared once a real frame is shown again.
    blanked: bool,
    /// When the panel gone dark began to rest.
    /// When the dark panel was last tapped, for the second tap that lights
    /// it again.
    last_tap: Option<u64>,
    /// The control center pulled down from the status bar, while the finger
    /// holds it.
    sheet: Option<Sheet>,
    /// The frames the screen is being written out as, while it records.
    /// The password typed on the unlock page, to be kept once it opens what
    /// it was typed for, where the user asked it to be.
    pending_code: Option<Vec<u8>>,
    /// Whether the kept password has been tried at this start.
    remember_tried: bool,
    /// Started for fastboot, the port goes to the phone's own fastbootd. The
    /// page says whether it came up and how far a computer has the port;
    /// why it did not come up goes to the kernel log and on screen.
    fastboot: bool,
    port_at: Instant,
    /// File transfer runs while its switch is on, and offers internal
    /// storage while that is open; one that does not start says why on
    /// screen, and the recovery carries on.
    transfer: Option<Transfer>,
    /// A sideload has the port, which goes back to rest once it ends.
    sideloading: bool,
    misc: PathBuf,
    /// Work the request asks for that goes on keeps the request in misc,
    /// so a restart halfway comes back to it, until it is done or the user
    /// leaves it for somewhere else.
    kept: bool,
    /// Once the work the system asked for is done, the page shows it for a
    /// moment; then the phone starts the system, or powers off where the
    /// request says to.
    leave: Target,
    leave_at: Option<u64>,
    installer: Option<Installer>,
    /// The install the system asked for, until the data partition it is in
    /// opens, or the user whose own files hold it unlocks them.
    pending: Option<Pending>,
    /// Where rescue asked the phone to leave for, once it lets USB go.
    rescue_leaves: Option<(Target, bool)>,
    eraser: Option<Eraser>,
    /// Measuring the data partition for the wipe pages, while they show.
    measurer: Option<Measurer>,
    /// Erasing the system asked for leaves on its own once it is done, as
    /// does erasing an update asked for, sideloaded with a restart after it;
    /// what the user chose waits for them.
    erase_leaves: bool,
    /// Erasing all user data rescue asked for, whose end goes back to rescue
    /// rather than to a page of its own.
    rescue_erasing: bool,
    /// Opening the data partition, or a user's own files in it, under way,
    /// and the users whose own files are still closed once it is open.
    decryptor: Option<Decryptor>,
    closed: Vec<Closed>,
    /// Work on whole partitions under way.
    part_worker: Option<partwork::Worker>,
    /// Copying, moving or deleting under way.
    worker: Option<filework::Worker>,
    /// Giving the data partition's files their SELinux labels under way.
    relabeler: Option<filework::Worker>,
    /// Backing up or restoring under way.
    backuper: Option<backup::Worker>,
    /// An update's merge followed: one the recovery found under way, which
    /// the kernel took up again as the snapshots were mapped, or one started
    /// on the update page.
    merger: Option<merge::Merger>,
    /// The second system's work, on a phone that can hold one.
    systems_worker: Option<systems::Worker>,
    /// A switch the system asked for, under way; then the phone starts the
    /// system switched to.
    switch_asked: bool,
    /// A switch went through and the phone is restarting into the system.
    switched: bool,
    /// The DNS servers the network joined gave, for looking names up.
    servers: Servers,
    /// The WLAN, on a phone whose driver the recovery brings up.
    wlan: Option<wlan::Worker>,
    /// The experimental Bluetooth controller's worker.
    bluetooth: Option<bt::Worker>,
    /// The pairing page's bluetoothctl worker.
    btpair: Option<btpair::Worker>,
    /// When the Bluetooth battery query next runs; none means at once.
    bt_status_at: Option<Instant>,
    scanned_at: Instant,
    /// Asking the update server, and downloading the full package.
    checker: Option<updates::Worker>,
    downloader: Option<updates::Worker>,
    /// Asking GitHub for Skyward's newest release, and updating to it.
    skyward_checker: Option<updates::Worker>,
    skyward_updater: Option<updates::Worker>,
    /// Writing KernelSU into the current slot.
    root_worker: Option<root::Worker>,
    /// Asking the chosen root provider's release page for its newest tag.
    root_checker: Option<root::Checker>,
    /// Writing Magisk into the current slot.
    magisk_worker: Option<root::Worker>,
    /// Installing a module's zip through the phone's root manager.
    modules_worker: Option<modules::Worker>,
    /// Asking the modules' update feeds whether newer versions exist.
    module_checker: Option<modules::Checker>,
    /// Reading the application lists away from the page loop, and the
    /// lists waiting to be read.
    app_reader: Option<apps::Worker>,
    app_reads: VecDeque<bool>,
    /// Starting the experimental cellular baseband, and what it started.
    cellular_worker: Option<cellular::Worker>,
    cellular_outcome: Option<cellular::Outcome>,
    /// A data SIM switch changed while the baseband was still starting.
    cellular_restart: bool,
    /// Powering one SIM slot while the baseband stays up.
    sim_worker: Option<cellular::SimWorker>,
    sim_pending: VecDeque<(u8, bool)>,
    /// Cellular has been started once by default, during the boot animation.
    cellular_auto_started: bool,
    /// Whether the worker has been told that /data is open.
    data_open_marked: bool,
    /// When the helper's link status file was last read.
    cellular_status_at: Option<Instant>,
    /// When the last attempt was made to put back a dropped data route.
    cellular_reconnect_at: Option<Instant>,
    /// When the cellular traffic counters were last sampled.
    cellular_traffic_at: Option<Instant>,
    /// The last cellular byte counters, for the speed between samples.
    cellular_traffic_last: Option<(u64, u64)>,
    /// The sandboxed AERA browser, while its page is open.
    browser: Option<browser::Worker>,
    /// The guarded AERA Media runtime, while its library is open.
    media: Option<media::Worker>,
    /// Where the second finger of a browser pinch last was, in page coordinates.
    browser_finger1: Option<(i32, i32)>,
    /// The install that asked for the new slot to be patched would have
    /// left once it finished; it waits for the patch.
    auto_root_leaves: bool,
    /// Slots after the first that the same install wrote and the patch is
    /// still to write root into.
    auto_root_slots: Vec<skyward_vab::Slot>,
    /// The root patches and erasures of an install are done, but a merge it
    /// asked for is still writing: the phone leaves once that is done.
    merge_leaves: bool,
    /// The terminal page's shell, from when the page first asks for one.
    shell: Option<pty::Shell>,
    /// The USB drive plugged in, looked for each second.
    plugged: Option<Plugged>,
    seen: Option<String>,
    drive_at: Instant,
}

/// How strong a compact radio technology is, for choosing between the QMI
/// data path's label and the RIL/DSI call's label.
fn radio_rank(value: &str) -> u8 {
    match value.trim() {
        "5G" | "5GA" | "5G+" | "NR" => 5,
        "4G+" | "LTE+" => 4,
        "4G" | "LTE" => 3,
        "3G+" | "HSPA+" => 2,
        "3G" | "UMTS" | "HSPA" => 1,
        _ => 0,
    }
}

/// Fold the RIL/DSI data overlay into the direct QMI signal reading. Bars,
/// presence, roaming and the SIM numbers stay the direct helper's; the live
/// RIL interface supplies the data call and address, and the upper-left
/// technology label takes the higher of the live QMI signal reading and the
/// RIL call's RAT, so a 5G QMI mark survives an LTE data call.
fn merge_ril_link(link: &mut CellularLink, text: &str) {
    let mut overlay = std::collections::HashMap::new();
    for line in text.lines() {
        if let Some((name, value)) = line.split_once('=') {
            overlay.insert(name.trim(), value.trim());
        }
    }
    if overlay.get("active") != Some(&"1") {
        return;
    }
    if let Some(sim) = overlay.get("data_sim").and_then(|v| v.parse::<u8>().ok()).filter(|s| (1..=2).contains(s)) {
        link.data_sim = sim;
    }
    link.connected = true;
    link.data_on = true;
    link.ril = true;
    if let Some(value) = overlay.get("address") {
        link.address = (*value).to_string();
    }
    if let Some(value) = overlay.get("gateway") {
        link.gateway = (*value).to_string();
    }
    for (key, index) in [("technology1", 0usize), ("technology2", 1usize)] {
        if let Some(value) = overlay.get(key).filter(|value| !value.is_empty())
            && radio_rank(value) >= radio_rank(&link.technology[index])
        {
            link.technology[index] = (*value).to_string();
        }
    }
    // Keep a 5G label from the QMI signal helper even if qcrild's
    // registration RAT reports only LTE after the handover.
    for (key, index) in [("qmi_technology1", 0usize), ("qmi_technology2", 1usize)] {
        if let Some(value) = overlay.get(key).filter(|value| !value.is_empty())
            && radio_rank(value) > radio_rank(&link.technology[index])
        {
            link.technology[index] = (*value).to_string();
        }
    }
    let dns1 = overlay.get("dns1").copied().unwrap_or("");
    let dns2 = overlay.get("dns2").copied().unwrap_or("");
    link.dns = match (dns1, dns2) {
        (a, b) if !a.is_empty() && !b.is_empty() && a != b => format!("{a}, {b}"),
        (a, _) if !a.is_empty() => a.to_string(),
        _ => String::new(),
    };
}

impl<'a> Pages<'a> {
    /// Bring up the panel, the touchscreen and the pages, as the settings
    /// `kept` from the starts before leave them, with none of the work the
    /// request asks for started yet.
    #[allow(clippy::too_many_arguments)]
    fn open(cfg: &'a DeviceConfig, programs: &'a [Service], font: &Path, mono: &Path, kept: Kept, request: bcb::Request, start: Screen, dump: Option<&'a Path>) -> Result<Pages<'a>> {
        if cfg.display.density == 0 {
            return Err(anyhow!("{}: [display] density is required to lay out the UI", cfg.device.codename));
        }
        // The pages come up without a battery that cannot be read, as while no
        // driver for it is loaded; the readings taken each second bring it in
        // once it can.
        let mut unread = Untaken::default();
        let battery = skyward_info::battery_now();
        untaken(&mut unread.battery, "the battery", battery.as_ref().err())?;
        let battery = battery.unwrap_or_default();
        // So do they without the phone's details, with what its
        // configuration tells of it until a later reading brings them; and
        // without the vibration motor or the backlight where either does
        // not open. The home page tells what they came up without.
        let mut missing = Vec::new();
        let details = skyward_info::collect_with(cfg, battery.clone());
        untaken(&mut unread.details, "the phone's details", details.as_ref().err())?;
        let info = details.unwrap_or_else(|_| {
            missing.push(Missing::Details);
            skyward_info::DeviceInfo::of_config(cfg, battery)
        });
        let fonts = Fonts::load(font, 0, mono)?;
        let mut surface = KmsSurface::open("/dev/dri/card0")?;
        let (w, h) = surface.size();
        // A touch controller that follows the panel wakes as the panel goes
        // from rest to running, and at no other time. The recovery service
        // running again finds it as the earlier run left it, at rest where the
        // panel rested then, so the panel is put to rest and woken with a dark
        // frame, as every later wake wakes it, before the touchscreen is taken
        // in and told its settings: a controller at rest answers none of them.
        if skyward_sys::runs_again() {
            surface.rest()?;
            surface.present(&Canvas::new(w, h))?;
            surface.settle()?;
        }
        eprintln!("display {}", surface.describe());
        let inputs = Inputs::open(w, h, cfg.touch.writes.clone())?;
        let started = Instant::now();
        let control = Control::open()?;
        let haptics = match cfg.haptics.as_ref().map(Haptics::open).transpose() {
            Ok(haptics) => haptics,
            Err(e) => {
                skyward_sys::kmsg(&format!("the vibration motor did not open, and the pages come up without it: {e:#}"))?;
                missing.push(Missing::Vibration);
                None
            }
        };
        let backlight = match Backlight::open() {
            Ok(backlight) => Some(backlight),
            Err(e) => {
                skyward_sys::kmsg(&format!("the backlight did not open, and the panel stays as bright as it is: {e:#}"))?;
                missing.push(Missing::Brightness);
                None
            }
        };
        let first = match &request.work {
            Work::Fastboot => Screen::Fastboot,
            Work::PromptWipeData => Screen::CantStart,
            Work::Unsupported(_) => Screen::Unhandled,
            // The reset page opens over the home page, and leads on to
            // the decrypt page itself.
            Work::Reset { .. } => Screen::Home,
            Work::Menu
            | Work::Exit
            | Work::Update(_)
            | Work::WipeData { .. }
            | Work::WipeCache { .. }
            | Work::WipeAb { .. }
            | Work::Sideload { .. }
            | Work::Rescue
            | Work::UnshareBlocks
            | Work::SwitchSystem { .. }
            | Work::SystemStopped => start,
        };
        // The recovery opens on its lock screen, as the phone opens on its
        // own: the page that opens the data partition lies under it, so the
        // swipe up shows it at once.
        let first = if matches!(request.work, Work::Menu) && first == Screen::Home { Screen::Decrypt } else { first };
        let mut app = App::new(first, w, h, cfg.display.density as f32 / 160.0);
        if matches!(request.work, Work::Menu) {
            app.show_lock();
        }
        if cfg.haptics.as_ref().is_some_and(|haptics| haptics.cirrus.is_some()) {
            app.enable_detailed_haptics();
        }
        app.set_screen_corners(cfg.display.corner_radius as f32);
        // The settings kept from the starts before, read before the port came
        // up, are back before the first frame, and before file transfer
        // starts with its switch and the time zone. The pages speak the
        // language chosen then, or else the one the system named with the
        // work it asks for, or the one the installed system is built to
        // start in, or else the one they last spoke.
        if kept == Kept::Unreadable {
            missing.push(Missing::Settings);
        }
        // A locale that does not read as one names no language.
        let locale = request.locale.as_deref().or(info.locale.as_deref());
        let named = match locale.map(Lang::for_locale).transpose() {
            Ok(named) => named,
            Err(e) => {
                skyward_sys::kmsg(&format!("the locale named tells no language: {e:#}"))?;
                None
            }
        };
        app.take_settings(kept.settings(), named);
        for what in missing {
            app.started_without(what);
        }
        let keeper = Keeper::new(&kept);
        skyward_sys::kmsg(&format!(
            "the pages speak {:?}, {}, and the locale named is {}",
            app.state.lang,
            if app.state.language_chosen { "the language chosen" } else { "with none chosen" },
            locale.unwrap_or("none")
        ))?;
        // The clock follows the time zone the installed system was last
        // seen set to, or else the one it is built to start in, until the
        // data partition opens and tells which it is set to now. A phone
        // with no system names none, and keeps the zone chosen.
        if app.state.system_zone.is_none() {
            follow_system_zone(&mut app, None, &info)?;
            follow_system_dark(&mut app)?;
        }
        app.set_now(unix_now()?);
        // The home page tells of a restart into the slot the system does not
        // run from now: an update or a switch left for the next boot.
        if info.slot.is_some() {
            app.set_boot_slots(read_slots());
        }
        app.set_asked(asked(&request));
        let screen = Canvas::new(w, h);
        // A page sliding over another draws on three screens' worth of canvas
        // besides the panel's: made ready now, the first slide finds them so.
        Canvas::keep_ready(w, h, 3);
        let readings = Readings::start(cfg)?;
        let read_at = Instant::now();
        let fastboot = first == Screen::Fastboot;
        let port_at = Instant::now();
        let mut transfer: Option<Transfer> = None;
        if app.state.file_transfer {
            match Transfer::start(cfg, &info, app.state.zone()) {
                Ok(t) => transfer = Some(t),
                Err(e) => {
                    skyward_sys::kmsg(&format!("file transfer did not start: {e:#}"))?;
                    app.file_transfer_failed(false, &skyward_ui::fmt::transfer_failed(app.state.lang, &format!("{e:#}")), monotonic_ms());
                }
            }
        }
        if app.state.fast_charge
            && let Err(e) = fast_charge::apply(true)
        {
            skyward_sys::kmsg(&format!("charging stayed as the maker set it: {e:#}"))?;
        }
        if fastboot {
            if let Err(e) = skyward_sys::usb::switch("fastboot", USB_TIMEOUT) {
                skyward_sys::kmsg(&format!("fastbootd has not taken the port: {e:#}"))?;
                app.report(&format!("{e:#}"), monotonic_ms());
            }
            let (running, link) = fastboot_status()?;
            app.set_fastboot(running, link);
        }
        // The wipe page offers the cache partition where the phone's table has
        // one; a table that does not read leaves it out, and the page still
        // works.
        app.state.cache_partition = match wipe::cache() {
            Ok(cache) => cache.is_some(),
            Err(e) => {
                skyward_sys::kmsg(&format!("whether the phone has a cache partition is not known: {e:#}"))?;
                false
            }
        };
        app.state.phone_logs = cfg.wipe.logs.len();
        // Skyward lives in a recovery partition of each slot where the phone
        // has them, and the install page then offers to keep it there. Such a
        // phone holds a second system where it also has boot and init_boot
        // partitions in both slots, which a switch writes.
        let by_name = Path::new(skyward_block::BY_NAME);
        let both = |base: &str| -> Result<bool> { Ok(by_name.join(format!("{base}_a")).try_exists()? && by_name.join(format!("{base}_b")).try_exists()?) };
        app.state.recovery_partitions = both("recovery")?;
        app.state.dual_boot = app.state.recovery_partitions && both("boot")? && both("init_boot")?;
        // The second system's work; the systems are read at once, for the home
        // page to name the one that starts, once a switch cut off before is
        // finished.
        let systems_worker = match app.state.dual_boot {
            true => Some(systems::Worker::start(cfg.device.os_version_prop.clone())?),
            false => None,
        };
        // fastbootd may write the boot partitions, which the installed system's
        // boot set goes back into first, and finds /metadata as it was; why the
        // boot set could not go back is shown, and fastboot goes on, as the way
        // left to repair the phone.
        if fastboot && app.state.dual_boot {
            let metadata = Path::new("/metadata");
            let mounted = mount::is_mount_point(metadata)?;
            let put_back = skyward_systems::install::ensure_installed();
            if !mounted && mount::is_mount_point(metadata)? {
                mount::umount(metadata)?;
            }
            if let Err(e) = put_back {
                skyward_sys::kmsg(&format!("the installed system's boot set did not go back before fastboot: {e:#}"))?;
                app.report(&format!("{e:#}"), monotonic_ms());
            }
        }
        Ok(Pages {
            cfg,
            programs,
            dump,
            app,
            info,
            unread,
            fonts,
            surface,
            screen,
            inputs,
            touch_resume: None,
            started,
            touch_known: false,
            control,
            haptics,
            backlight,
            keeper,
            exporter: None,
            files: None,
            fetcher: None,
            restorer: None,
            recorder: None,
            shown_clock: String::new(),
            arriving: Some(Incoming::Arrived),
            readings,
            read_at,
            asked: None,
            blanked: false,
            last_tap: None,
            sheet: None,
            pending_code: None,
            remember_tried: false,
            fastboot,
            port_at,
            transfer,
            sideloading: false,
            misc: bcb::misc(),
            kept: request.work.lasts(),
            leave: if request.shutdown_after { Target::PowerOff } else { Target::System },
            leave_at: None,
            request,
            installer: None,
            pending: None,
            rescue_leaves: None,
            eraser: None,
            measurer: None,
            erase_leaves: false,
            rescue_erasing: false,
            decryptor: None,
            closed: Vec::new(),
            part_worker: None,
            worker: None,
            relabeler: None,
            backuper: None,
            merger: None,
            systems_worker,
            switch_asked: false,
            switched: false,
            servers: Arc::new(Mutex::new(Vec::new())),
            wlan: None,
            bluetooth: None,
            btpair: None,
            bt_status_at: None,
            scanned_at: Instant::now(),
            checker: None,
            downloader: None,
            skyward_checker: None,
            skyward_updater: None,
            root_worker: None,
            root_checker: None,
            magisk_worker: None,
            modules_worker: None,
            module_checker: None,
            app_reader: None,
            app_reads: VecDeque::new(),
            cellular_worker: None,
            cellular_outcome: None,
            cellular_restart: false,
            sim_worker: None,
            sim_pending: VecDeque::new(),
            cellular_auto_started: false,
            data_open_marked: false,
            cellular_status_at: None,
            cellular_reconnect_at: None,
            cellular_traffic_at: None,
            cellular_traffic_last: None,
            browser: None,
            media: None,
            browser_finger1: None,
            auto_root_leaves: false,
            auto_root_slots: Vec::new(),
            merge_leaves: false,
            shell: None,
            plugged: None,
            seen: None,
            drive_at: Instant::now(),
        })
    }

    /// Start the work the request in misc asks for, take up what an earlier
    /// start left under way, and bring the port and the WLAN to where the
    /// pages start from.


    fn begin(&mut self) -> Result<()> {
        // Bring mobile data up with the boot animation. The worker prewarms
        // the modem and its QMI services immediately and waits for the data
        // marker before the direct QMI data helper touches an encrypted /data.
        let _ = fs::create_dir_all("/skyward/run");
        let _ = fs::remove_file(cellular::DATA_OPEN_MARKER);
        self.data_open_marked = matches!(self.app.state.data, Data::Open);
        if self.data_open_marked {
            let _ = fs::write(cellular::DATA_OPEN_MARKER, b"1");
        }
        if !self.cellular_auto_started
            && matches!(self.request.work, Work::Menu)
            && !matches!(self.app.state.data, Data::Erased | Data::Failed(_))
        {
            self.cellular_auto_started = true;
            if self.cellular_worker.is_none() && self.cellular_outcome.is_none() {
                self.start_cellular_worker()?;
            }
        }
        self.boot_animation()?;
        let cfg = self.cfg;
        match &self.request.work {
            Work::WipeData { reformat } => {
                self.eraser = Some(factory_reset(&mut self.app, self.request.keep_memtag_mode, true, reformat.clone())?);
                self.erase_leaves = true;
            }
            Work::WipeCache { reformat } => {
                self.eraser = Some(parts_wipe(&mut self.app, vec![Step::Cache], &cfg.wipe.logs, true, reformat.clone())?);
                self.erase_leaves = true;
            }
            // The lock screen lies over the page that opens the data partition:
            // what it reads is started before the first frame, so the swipe up
            // shows the lock that waits, or nothing to ask for.
            Work::Menu if self.app.screen() == Screen::Lock => {
                self.decryptor = Some(Decryptor::start(decrypt::Job::Open)?);
            }
            Work::Sideload { .. } => {
                self.app.start_sideload();
                self.installer = Some(Installer::start(detach(self.programs.to_vec()), install_options(&self.app))?);
                self.sideloading = true;
            }
            Work::Rescue => {
                self.app.start_rescue();
                self.installer = Some(Installer::rescue(detach(self.programs.to_vec()), install_options(&self.app))?);
                self.sideloading = true;
            }
            Work::Update(update) => {
                self.app.start_asked(update.security, update.package.clone());
                let retry = update.retry > 0;
                if !retry && panicked() {
                    skyward_sys::kmsg("the phone came here after its kernel stopped, so the update asked for is not installed")?;
                    self.app.install(skyward_install::Event::Finished(skyward_install::Outcome::Refused(skyward_install::Refusal::Panicked)), monotonic_ms());
                    bcb::clear(&self.misc)?;
                    self.kept = false;
                } else {
                    let (package, needs) = asked::locate(&update.package, self.app.state.cache_partition);
                    skyward_sys::kmsg(&format!("the update asked for is {package:?}, which needs {needs:?}"))?;
                    let wanted = Pending { package, needs, retry };
                    match needs {
                        Needs::Data | Needs::User(_) => {
                            self.app.asked_opening();
                            self.decryptor = Some(Decryptor::start(decrypt::Job::Open)?);
                            self.pending = Some(wanted);
                        }
                        Needs::Nothing | Needs::Cache => self.installer = Some(install_asked(self.programs, &self.app, wanted)?),
                    }
                }
            }
            Work::WipeAb { package_size } => {
                self.app.part_work_started(PartKind::Disable, true);
                self.part_worker = Some(partwork::Worker::start(partwork::Task::Disable { package_size: *package_size })?);
            }
            Work::UnshareBlocks => {
                let slot = skyward_vab::current_slot()?.context("not an A/B phone")?;
                self.app.part_work_started(PartKind::Unshare, true);
                self.part_worker = Some(partwork::Worker::start(partwork::Task::Unshare { slot })?);
            }
            // The installed system is asked for by a word, and the second by
            // its id.
            Work::SwitchSystem { to } => match self.systems_worker.as_mut() {
                Some(worker) => {
                    self.app.switch_asked(if to == "installed" { Who::Installed } else { Who::Other });
                    worker.send(systems::Task::SwitchNamed(to.clone()));
                    self.switch_asked = true;
                }
                // A phone that cannot hold a second system has none to switch
                // to, and the request is done with.
                None => {
                    skyward_sys::kmsg(&format!("asked to switch to the system {to:?}, which this phone cannot hold"))?;
                    bcb::clear(&self.misc)?;
                    self.kept = false;
                }
            },
            // The second system's start stopped and brought the recovery up to
            // say why; it still starts next, unless the user switches.
            Work::SystemStopped => {
                let why = self.request.reason.clone().unwrap_or_default();
                skyward_sys::kmsg(&format!("the second system's start stopped: {why}"))?;
                if self.app.state.dual_boot {
                    self.app.system_stopped(why);
                }
            }
            // A reset that keeps files, cut off part way, is gone on with
            // on its page once the user's screen lock has opened their
            // files: it shows as it was set.
            Work::Reset { keeps, systems } => {
                let keep = match keeps {
                    Keeps::Storage => Keep::Storage,
                    Keeps::Backups => Keep::Backups,
                };
                let systems = *systems;
                skyward_sys::kmsg(&format!("a factory reset keeping {keeps:?} was cut off, and its page shows to go on with it"))?;
                let asked = self.app.reset_cut_off(keep, systems);
                self.carry_out(asked, monotonic_ms())?;
            }
            Work::Menu | Work::Exit | Work::Fastboot | Work::PromptWipeData | Work::Unsupported(_) => {}
        }
        // A switch asked for finishes one cut off before itself; fastboot leaves
        // /metadata to fastbootd until the recovery's pages come up.
        if let (Some(worker), false, false) = (self.systems_worker.as_mut(), self.switch_asked, self.fastboot) {
            worker.send(systems::Task::Resume);
        }
        // The port came up without file transfer, which it offers at rest.
        if self.transfer.is_some()
            && !self.fastboot
            && !self.sideloading
            && let Err(e) = skyward_sys::usb::switch(skyward_sys::usb::resting(), USB_TIMEOUT)
        {
            skyward_sys::kmsg(&format!("the port did not take file transfer: {e:#}"))?;
            self.app.report(&format!("{e:#}"), monotonic_ms());
        }
        if let Some(slot) = self.info.slot {
            let standing = skyward_vab::standing(slot)?;
            if matches!(standing, Standing::Merging(_)) && skyward_vab::snapshots_mapped(slot)? {
                skyward_sys::kmsg("the update's merge goes on")?;
                self.merger = Some(merge::Merger::start(slot, false)?);
            }
            self.app.set_update(standing);
        }
        // The WLAN starts off. Without the bundle of the vendor interface's
        // libraries the supplicant does not start, and the WLAN page says why.
        if let Some(w) = &cfg.wlan {
            self.app.state.wlan = Some(Wlan::default());
            let modules = cfg.modules.sources.iter().map(|s| skyward_modules::source_dir(s)).collect::<Result<Vec<_>>>()?;
            let libraries = secure::libraries().unwrap_or_else(|e| {
                let _ = skyward_sys::kmsg(&format!("the vendor interface's libraries are not open: {e:#}"));
                None
            });
            self.wlan = Some(wlan::Worker::start(w.clone(), modules, libraries, self.servers.clone())?);
            if let Some(worker) = &self.wlan {
                worker.send(wlan::Command::Settings { auto_join: self.app.state.wlan_auto, remember: self.app.state.wlan_remember });
            }
            // The switch finds the chip ready where the configuration asks
            // for it, rather than waiting out the firmware load after it is
            // turned.
            if w.warm_at_startup
                && let Some(worker) = &self.wlan
            {
                worker.send(wlan::Command::Prepare);
            }
            // The switch was on at the last start: turn the WLAN on again,
            // rather than waiting for a tap on it.
            if self.app.state.wlan_on
                && let Some(worker) = &self.wlan
            {
                self.app.state.wlan = Some(Wlan { power: WlanPower::Starting, ..Wlan::default() });
                worker.send(wlan::Command::On);
                // The address kept by hand goes with the turning on, or the
                // start would fall back to DHCP every time.
                if self.app.state.static_on
                    && let Ok((address, mask, gateway, dns)) = self.app.state.static_ip.parsed()
                {
                    worker.send(wlan::Command::Static(wlan::Static { address, mask, gateway, dns }));
                }
            }
        }
        // The experimental Bluetooth controller stands by on its own
        // thread; it does nothing until the control center's switch asks.
        self.bluetooth = Some(bt::Worker::start(cfg.clone())?);
        self.btpair = Some(btpair::Worker::start()?);
        // The controller was on at the last start: bring it up again,
        // rather than waiting for a tap on its switch.
        if !self.fastboot && self.app.state.bluetooth_on {
            self.app.state.bluetooth_busy = true;
            self.bluetooth
                .as_ref()
                .context("the Bluetooth controller worker is not running")?
                .send(bt::Command::On { target: self.app.state.bluetooth_last.clone() })?;
        }
        self.scanned_at = Instant::now();
        self.app.state.update_server = cfg.update.is_some();
        self.drive_at = Instant::now();
        Ok(())
    }

    /// One turn of the loop: the page is shown as it stands, the loop waits
    /// for something to happen, and what happened is taken in. What the work
    /// under way told comes first, so a touch acts on the page as it now
    /// stands.
    /// Turn the media buttons a headset sent into the active player: the
    /// media player while its page is open, else the browser's keyboard.
    /// The AVRCP player writes one small file per button press so a burst of
    /// presses is not lost while the player is busy.
    fn forward_avrcp(&mut self) -> Result<()> {
        let folder = "/skyward/run/avrcp-media";
        let Ok(entries) = fs::read_dir(folder) else { return Ok(()) };
        let mut files: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok())
            .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
            .map(|entry| entry.path())
            .collect();
        files.sort();
        for file in files {
            let command = fs::read_to_string(&file).unwrap_or_default();
            let _ = fs::remove_file(&file);
            let media_active = matches!(self.app.screen(), Screen::Media | Screen::MediaViewer) && self.media.is_some();
            for line in command.lines() {
                let command = line.trim();
                if media_active {
                    let playing = self.app.state.media.playing;
                    let ended = self.app.state.media.duration_ms > 0
                        && self.app.state.media.position_ms >= self.app.state.media.duration_ms;
                    let cmd = match command {
                        "play" if ended => {
                            let Some(item) = self.app.state.media.current.and_then(|i| self.app.state.media.items.get(i)) else {
                                continue;
                            };
                            MediaCmd::Open(item.path.clone())
                        }
                        "play" => MediaCmd::Play,
                        "pause" | "stop" => MediaCmd::Pause,
                        "toggle" if playing => MediaCmd::Pause,
                        "toggle" if ended => {
                            let Some(item) = self.app.state.media.current.and_then(|i| self.app.state.media.items.get(i)) else {
                                continue;
                            };
                            MediaCmd::Open(item.path.clone())
                        }
                        "toggle" => MediaCmd::Play,
                        "next" => MediaCmd::SeekRelative(10),
                        "previous" => MediaCmd::SeekRelative(-10),
                        _ => continue,
                    };
                    if let Some(worker) = &self.media {
                        worker.send(cmd);
                        skyward_sys::kmsg(&format!("the headset sent {command}; the media player got it")).ok();
                    }
                    continue;
                }
                let key = match command {
                    "play" | "pause" | "stop" | "toggle" => 32,
                    "next" => 'N' as u32,
                    "previous" => 'P' as u32,
                    _ => continue,
                };
                if let Some(browser) = &self.browser {
                    browser.send(BrowserCmd::Key(key));
                    skyward_sys::kmsg(&format!("the headset sent {command}; the browser got key {key}")).ok();
                }
            }
        }
        Ok(())
    }

    fn turn(&mut self, sleeper: &Sleeper, uevents: &uevent::Listener) -> Result<()> {
        let now = monotonic_ms();
        self.app.set_local_audio(crate::audio_bridge::local_output_active());
        if self.leave_at.is_some_and(|at| now >= at) {
            self.leave_at = None;
            power(self.leave)?;
        }
        if !self.touch_known && self.started.elapsed() >= TOUCH_WAIT {
            self.touch_known = true;
            if !self.inputs.has_panel() {
                skyward_sys::kmsg("no touch panel came up; the pages are worked with the keys")?;
                self.app.touchscreen_missing();
            }
        }
        self.tick(now)?;
        if let Some(worker) = &self.bluetooth {
            while let Some(outcome) = worker.poll() {
                let on = outcome.on;
                let powered = outcome.result.is_ok();
                self.app.bluetooth_done(outcome.on, outcome.result, now);
                let reconnect = if on && powered { self.app.state.bluetooth_last.clone() } else { None };
                if let Some(pairing) = &self.btpair {
                    pairing.send(btpair::Command::Reset).ok();
                    if let Some(address) = reconnect {
                        skyward_sys::kmsg(&format!("Bluetooth reconnecting {address}")).ok();
                        pairing.send(btpair::Command::Reconnect { address }).ok();
                    }
                }
                self.bt_status_at = None;
            }
        }
        if !self.app.state.bluetooth_on {
            self.bt_status_at = None;
        }
        if let Some(worker) = &self.btpair {
            while let Some(outcome) = worker.poll() {
                match outcome {
                    btpair::Outcome::Devices(devices) => {
                        self.app.set_bluetooth_devices(ui_devices(devices), now);
                    }
                    btpair::Outcome::ScanFailed(why) => {
                        skyward_sys::kmsg(&format!("Bluetooth scan failed: {why}")).ok();
                        self.app.bluetooth_scan_failed(why, now);
                    }
                    btpair::Outcome::PairDone { name, result, devices } => {
                        skyward_sys::kmsg(&format!("Bluetooth pair {name}: {result:?}")).ok();
                        if result.is_ok() {
                            match bt::keep_current_pairings() {
                                Ok(kept) => skyward_sys::kmsg(&format!("Bluetooth kept {kept} pairing(s) after pairing")).ok(),
                                Err(e) => skyward_sys::kmsg(&format!("Bluetooth pairings could not be kept: {e:#}")).ok(),
                            };
                        }
                        self.app.bluetooth_pair_done(name, result, ui_devices(devices), now);
                        self.bt_status_at = None;
                    }
                    btpair::Outcome::PairPrompt { name, prompt } => {
                        let prompt = match prompt {
                            btpair::Prompt::Pin => BluetoothPrompt::Pin,
                            btpair::Prompt::Passkey => BluetoothPrompt::Passkey,
                            btpair::Prompt::Confirm(passkey) => BluetoothPrompt::Confirm(passkey),
                            btpair::Prompt::Authorize => BluetoothPrompt::Authorize,
                        };
                        self.app.bluetooth_pair_prompt(name, prompt);
                    }
                    btpair::Outcome::Status { connected, battery, audio, audio_address, volume, muted, media } => {
                        if battery != self.app.state.bluetooth_battery {
                            skyward_sys::kmsg(&format!("Bluetooth battery: {battery:?}")).ok();
                        }
                        self.app.set_bluetooth_last(audio_address);
                        self.app.set_bluetooth_status(ui_devices(connected), battery, audio, volume, muted, media);
                    }
                    btpair::Outcome::MediaDone { result, media } => {
                        if let Err(why) = &result {
                            skyward_sys::kmsg(&format!("Bluetooth media control failed: {why}")).ok();
                        }
                        self.app.bluetooth_media_done(result, media, now);
                    }
                    btpair::Outcome::SendDone { result } => {
                        if let Err(why) = &result {
                            skyward_sys::kmsg(&format!("Bluetooth OBEX send failed: {why}")).ok();
                        }
                        self.app.bluetooth_send_done(result, now);
                    }
                    btpair::Outcome::ContactsDone { result } => {
                        if let Err(why) = &result {
                            skyward_sys::kmsg(&format!("Bluetooth PBAP read failed: {why}")).ok();
                        }
                        self.app.set_bluetooth_contacts(result);
                    }
                    btpair::Outcome::MessagesDone { result } => {
                        if let Err(why) = &result {
                            skyward_sys::kmsg(&format!("Bluetooth MAP read failed: {why}")).ok();
                        }
                        self.app.set_bluetooth_messages(result);
                    }
                    btpair::Outcome::AudioDone { result } => {
                        if let Err(why) = &result {
                            skyward_sys::kmsg(&format!("Bluetooth audio operation failed: {why}")).ok();
                        }
                        self.app.bluetooth_audio_done(result, now);
                    }
                    btpair::Outcome::ReconnectDone { address, result } => {
                        match &result {
                            Ok(()) => {
                                skyward_sys::kmsg(&format!("Bluetooth reconnected {address}")).ok();
                                match bt::keep_current_pairings() {
                                    Ok(kept) => skyward_sys::kmsg(&format!("Bluetooth kept {kept} pairing(s) after reconnect")).ok(),
                                    Err(e) => skyward_sys::kmsg(&format!("Bluetooth pairings could not be kept: {e:#}")).ok(),
                                };
                            }
                            Err(why) => {
                                skyward_sys::kmsg(&format!("Bluetooth reconnect failed for {address}: {why}")).ok();
                            }
                        };
                        self.bt_status_at = None;
                    }
                    btpair::Outcome::DeviceDone { address, name, action, result, devices } => {
                        let job = match action {
                            btpair::DeviceAction::Connect => BluetoothJob::Connect,
                            btpair::DeviceAction::Disconnect => BluetoothJob::Disconnect,
                            btpair::DeviceAction::Forget => BluetoothJob::Forget,
                            btpair::DeviceAction::Rename => BluetoothJob::Rename,
                        };
                        skyward_sys::kmsg(&format!("Bluetooth device {name}: {result:?}")).ok();
                        if result.is_ok()
                            && matches!(job, BluetoothJob::Connect)
                        {
                            match bt::keep_current_pairings() {
                                Ok(kept) => skyward_sys::kmsg(&format!("Bluetooth kept {kept} pairing(s) after device connect")).ok(),
                                Err(e) => skyward_sys::kmsg(&format!("Bluetooth pairings could not be kept: {e:#}")).ok(),
                            };
                        }
                        self.app.bluetooth_device_done(address, name, job, result, ui_devices(devices), now);
                        self.bt_status_at = None;
                    }
                }
            }
        }
        if self.app.state.bluetooth_on
            && !self.app.state.bluetooth_busy
            && !self.app.state.bluetooth_scanning
            && !self.app.state.bluetooth_pairing
            && !self.app.state.bluetooth_acting
            && self.bt_status_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(10))
            && let Some(worker) = &self.btpair
            && worker.send(btpair::Command::Status).is_ok()
        {
            self.bt_status_at = Some(Instant::now());
        }
        self.take_readings(now)?;
        self.forward_avrcp()?;
        // The boot animation starts the cellular worker before /data opens.
        // Tell it when that happens, and cover requests that do not start
        // the worker during the animation.
        if matches!(self.app.state.data, Data::Open) && !self.data_open_marked {
            if fs::write(cellular::DATA_OPEN_MARKER, b"1").is_ok() {
                self.data_open_marked = true;
            }
        }
        // AERA's stock AGM/PAL speaker stack waits for the data partition,
        // as it does after FBE in AERA; the browser's Bluetooth path does
        // not depend on it.
        if matches!(self.app.state.data, Data::Open) {
            crate::audio_bridge::start_local();
        }
        if !self.cellular_auto_started && matches!(self.app.state.data, Data::Open) {
            self.cellular_auto_started = true;
            if self.cellular_worker.is_none() && self.cellular_outcome.is_none() {
                self.start_cellular_worker()?;
            }
        }
        // In fastboot the page follows fastbootd and the cable each second.
        if self.fastboot && self.port_at.elapsed().as_secs() >= 1 {
            let (running, link) = fastboot_status()?;
            self.app.set_fastboot(running, link);
            self.port_at = Instant::now();
        }
        self.aera_browser_told(now);
        self.media_told(now);
        let (lit, shown) = self.show(now)?;
        self.wait(sleeper, uevents, now, lit, shown)?;
        let now = monotonic_ms();
        for slept in sleeper.slept() {
            match slept {
                // The clock the pages count on stood still meanwhile, and
                // the phone's secure hardware went on counting its wait.
                Slept::Woke => {
                    skyward_sys::kmsg("the phone slept and woke")?;
                    if let Data::Locked { user, .. } = self.app.state.data {
                        self.app.held_off(decrypt::held_off(user)?.unwrap_or(0), now);
                    }
                }
                Slept::Refused(why) => skyward_sys::kmsg(&format!("the phone did not sleep: {why}"))?,
            }
        }
        if uevents.heard()? {
            self.readings.ask();
            self.asked = Some(Instant::now());
        }
        let mut drive_told = None;
        if self.drive_at.elapsed().as_secs() >= 1 {
            drive_told = look_for_drive(&mut self.plugged, &mut self.seen)?;
            self.drive_at = Instant::now();
        }
        self.installer_told(now)?;
        self.eraser_told(now)?;
        self.measurer_told();
        self.files_told(now)?;
        self.relabel_told(now);
        self.parts_told(now)?;
        self.backup_told(now);
        self.merge_told(now)?;
        self.systems_told(now)?;
        self.wlan_told()?;
        self.keep_settings(now)?;
        self.updates_told(now)?;
        self.skyward_told(now)?;
        self.root_told(now)?;
        self.root_checked(now);
        self.magisk_told(now)?;
        self.modules_told(now);
        self.modules_checked(now);
        self.app_told()?;
        self.cellular_told(now)?;
        self.decrypt_told(now)?;
        self.shell_told()?;
        self.take_in(drive_told, now)?;
        self.export_told();
        self.restore_told();
        self.fetch_told();
        self.app.data_opened();
        self.offer_storage(now)
    }

    /// What time passing asks for: a held tile's page and what it reads, the
    /// motor's clicks and ticks, the power menu, and the status bar's clock
    /// drawn again as its minute turns.
    /// Map a second finger on the browser page to the page's own
    /// coordinates, leaving the menu and the keyboard to the first finger.
    fn browser_page_point(&self, x: f32, y: f32) -> Option<(i32, i32)> {
        if self.app.state.browser.menu || self.app.state.browser.keyboard_open() {
            return None;
        }
        skyward_ui::app::browser_viewport_point(&self.app.theme(), x, y)
    }

    /// The AERA browser takes the second finger of a pinch directly, while
    /// the first finger keeps taking the page's taps, drags and screen
    /// controls through the pages. The worker's touch protocol numbers the
    /// fingers 0 and 1.
    fn browser_finger(&mut self, t: FingerTouch) {
        if !self.app.state.browser_pinch {
            if let Some((x, y)) = self.browser_finger1.take()
                && let Some(b) = &self.browser
            {
                b.send(BrowserCmd::FingerUp(1, x, y));
            }
            return;
        }
        if t.finger() != 1 {
            return;
        }
        match t {
            FingerTouch::Down(_, x, y) => {
                if let Some(pt) = self.browser_page_point(x, y) {
                    self.browser_finger1 = Some(pt);
                    if let Some(b) = &self.browser {
                        b.send(BrowserCmd::FingerDown(1, pt.0, pt.1));
                    }
                } else {
                    self.browser_finger1 = None;
                }
            }
            FingerTouch::Move(_, x, y) => {
                if self.browser_finger1.is_some()
                    && let Some(pt) = self.browser_page_point(x, y)
                {
                    self.browser_finger1 = Some(pt);
                    if let Some(b) = &self.browser {
                        b.send(BrowserCmd::FingerMove(1, pt.0, pt.1));
                    }
                }
            }
            FingerTouch::Up(_) => {
                if let Some((x, y)) = self.browser_finger1.take()
                    && let Some(b) = &self.browser
                {
                    b.send(BrowserCmd::FingerUp(1, x, y));
                }
            }
        }
    }

    /// What the AERA browser tells: how far its runtime has come, the page
    /// it draws, where it went, and what it downloaded.
    fn aera_browser_told(&mut self, now: u64) {
        let Some(b) = &self.browser else { return };
        let mut stop_worker = false;
        let mut latest_frame = None;
        for ev in b.events() {
            match ev {
                browser::Event::Phase(phase) => self.app.browser_phase(phase),
                browser::Event::Status { progress, can_back, can_forward, uri, error } => {
                    if let Some(msg) = &error {
                        let _ = skyward_sys::kmsg(&format!("browser load error: {msg}"));
                    }
                    self.app.browser_status(progress, can_back, can_forward, uri, error, now);
                }
                browser::Event::Frame(rgba) => {
                    if let Some(skipped) = latest_frame.replace(rgba) {
                        b.recycle(skipped);
                    }
                }
                browser::Event::Keyboard(show) => self.app.browser_keyboard(show),
                browser::Event::DownloadStarted { id, name } => self.app.browser_download_started(id, &name, now),
                browser::Event::DownloadProgress { id, name, percent, received_kib, total_kib } => {
                    self.app.browser_download_progress(id, &name, percent, received_kib, total_kib);
                }
                browser::Event::DownloadFinished { id, name } => self.app.browser_download_finished(id, &name, now),
                browser::Event::DownloadFailed { id, error } => {
                    let _ = skyward_sys::kmsg(&format!("browser download failed: {error}"));
                    self.app.browser_download_failed(id, &error, now);
                }
                browser::Event::DownloadCancelled { id, name } => self.app.browser_download_cancelled(id, &name, now),
                browser::Event::Failed(why) => {
                    let _ = skyward_sys::kmsg(&format!("browser stopped: {why}"));
                    self.app.browser_failed(why);
                    stop_worker = true;
                }
            }
        }
        if let Some(rgba) = latest_frame
            && let Some(old) = self.app.browser_frame(rgba)
        {
            b.recycle(old);
        }
        if stop_worker {
            self.browser = None;
        }
    }

    /// What the AERA Media worker tells: the library scan, runtime
    /// preparation, playback status, previews and video frames.
    fn media_told(&mut self, _now: u64) {
        let Some(worker) = &self.media else { return };
        let mut stop_worker = false;
        let mut latest_frame = None;
        for ev in worker.events() {
            match ev {
                media::Event::Phase(phase) => self.app.media_phase(phase),
                media::Event::Library(files) => self.app.media_library(files),
                media::Event::Frame { width, height, bgra } => latest_frame = Some((width, height, bgra)),
                media::Event::Thumbnail { token, width, height, bgra } => {
                    self.app.media_thumbnail(token, bgra, width, height);
                }
                media::Event::Status { playing, position_ms, duration_ms } => {
                    self.app.media_status(playing, position_ms, duration_ms);
                }
                media::Event::Error(why) => {
                    let _ = skyward_sys::kmsg(&format!("media player error: {why}"));
                    self.app.media_error(why);
                }
                media::Event::Failed(why) => {
                    let _ = skyward_sys::kmsg(&format!("media player stopped: {why}"));
                    self.app.media_failed(why);
                    stop_worker = true;
                }
            }
        }
        if let Some((width, height, bgra)) = latest_frame {
            self.app.media_frame(bgra, width, height);
        }
        if stop_worker {
            self.media = None;
        }
    }

    fn tick(&mut self, now: u64) -> Result<()> {
        // Time passing normally asks only for the motor, but a long press
        // on a control-center tile also opens its page and can ask for that
        // page's readings (mounts, partitions, a Bluetooth scan, and so on).
        // Carry every effect out the same way an input does; treating only
        // the motor as possible here used to abort the recovery on such a
        // long press.
        let effects = self.app.tick(now);
        self.carry_out(effects, now)?;
        let unix = unix_now()?;
        self.app.set_now(unix);
        let time = skyward_ui::fmt::clock(unix, self.app.state.zone());
        if time != self.shown_clock {
            self.shown_clock = time;
            self.app.redraw();
        }
        Ok(())
    }

    fn motor_effect(&mut self, scene: HapticScene) -> Result<()> {
        if let Some(h) = &mut self.haptics
            && let Err(e) = h.play(scene, self.app.state.vibration)
        {
            self.haptics = None;
            skyward_sys::kmsg(&format!("the vibration motor stopped: {e:#}"))?;
        }
        Ok(())
    }

    /// Take in the readings taken since the last turn.
    fn take_readings(&mut self, now: u64) -> Result<()> {
        for reading in self.readings.taken() {
            match reading {
                Reading::Battery(battery, at) => {
                    if self.asked.is_some_and(|asked| at >= asked) {
                        self.asked = None;
                    }
                    untaken(&mut self.unread.battery, "the battery", battery.as_ref().err())?;
                    if let Ok(battery) = battery
                        && battery != self.info.battery
                    {
                        plug(&mut self.app, &self.info.battery, &battery, now)?;
                        self.info.battery = battery;
                        self.app.refresh();
                    }
                }
                Reading::All(all, at) => {
                    if self.asked.is_some_and(|asked| at >= asked) {
                        self.asked = None;
                    }
                    untaken(&mut self.unread.details, "the phone's details", all.as_ref().as_ref().err())?;
                    if let Ok(all) = *all
                        && at >= self.read_at
                        && all != self.info
                    {
                        plug(&mut self.app, &self.info.battery, &all.battery, now)?;
                        self.info = all;
                        self.app.refresh();
                    }
                }
            }
        }
        Ok(())
    }

    /// Put the page on the panel where it changed, and light the panel,
    /// rest it or turn it off as the page asks. Gives whether the panel is
    /// lit, and whether a frame was shown.
    /// The wordmark and its turning dots, shown while the recovery comes up,
    /// before the page the request asks for.
    fn boot_animation(&mut self) -> Result<()> {
        let t = self.app.theme();
        let (w, h) = (t.m.w, t.m.h);
        let mut c = Canvas::new(w, h);
        if let Some(backlight) = &mut self.backlight {
            backlight.show(Some(0.55))?;
        }
        for frame in 0..24u64 {
            c.clear(t.pal.bg);
            c.text_center(&self.fonts.title, "Skyward", w as f32 / 2.0, h as f32 / 2.0 - t.m.dp(12.0), t.m.title_px * 1.9, t.pal.text);
            let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0 + t.m.dp(64.0));
            for dot in 0..8u64 {
                let angle = dot as f32 * std::f32::consts::TAU / 8.0;
                let lit = (frame + 8 - dot) % 8 < 2;
                let color = if lit { t.pal.accent } else { t.pal.chevron };
                c.fill_circle(cx + t.m.dp(16.0) * angle.cos(), cy + t.m.dp(16.0) * angle.sin(), t.m.dp(4.0), color);
            }
            self.surface.present(&c)?;
            self.surface.settle()?;
            std::thread::sleep(Duration::from_millis(30));
        }
        Ok(())
    }

    fn show(&mut self, now: u64) -> Result<(bool, bool)> {
        let panel = self.app.panel(now);
        let mut shown = false;
        if panel.is_some() {
            // A display turned off comes on again with a frame drawn for it.
            let app_dirty = self.app.take_dirty();
            if app_dirty || !self.surface.is_on() {
                let t0 = Instant::now();
                if self.recorder.is_some() {
                    // The take gets the page without the pill; the panel gets
                    // the pill over that same frame afterwards.
                    self.app.compose_for_recording(&mut self.screen, &self.fonts, &self.info, &self.shown_clock, now);
                    if let Some(rec) = &self.recorder {
                        rec.push(&self.screen);
                    }
                    self.app.paint_record_pill(&mut self.screen, &self.fonts);
                } else {
                    self.app.compose(&mut self.screen, &self.fonts, &self.info, &self.shown_clock, now);
                }
                self.surface.present(&self.screen)?;
                eprintln!("frame {:?} in {} ms", self.app.screen(), t0.elapsed().as_millis());
                if let Some(path) = self.dump {
                    fs::write(path, &self.screen.data).with_context(|| format!("write {}", path.display()))?;
                }
                shown = true;
            }
            if self.blanked {
                self.touch_resume = self.cfg.touch.resume_delay_ms.map(|ms| Instant::now() + Duration::from_millis(ms.into()));
            }
            self.blanked = false;
            if self.touch_resume.is_some_and(|at| Instant::now() >= at) {
                self.touch_resume = None;
                if self.inputs.has_panel() && let Err(e) = self.inputs.configure_touch() {
                    let _ = skyward_sys::kmsg(&format!("restore touchscreen after wake: {e:#}"));
                }
            }
        } else if !self.blanked {
            self.touch_resume = None;
            // Black out the panel's frame memory before the backlight goes
            // to 0 and the display off, so an OLED that floors the backlight
            // above zero rather than cutting it shows nothing as it goes off.
            self.screen.data.fill(0);
            self.surface.present(&self.screen)?;
            self.surface.settle()?;
            self.blanked = true;
        }
        // After the frame is on the panel, so a panel coming back on lights
        // with what it should show now, never with what it showed when it
        // went off.
        if let Some(backlight) = &mut self.backlight {
            if backlight.level == 0 && panel.is_some() {
                self.surface.settle()?;
            }
            backlight.show(panel)?;
        }
        if panel.is_some() {
            // Lit, a panel that came on again switches to its fastest
            // refresh.
            self.surface.speed_up()?;
        }
        // With the backlight off the display stays on, a black frame in its
        // memory: the touch controller follows the panel, and resting the
        // display puts the controller to sleep with it, taking the double tap
        // on the dark panel with it. A recovery is short-lived; it can afford
        // to keep the panel awake for the next touch.
        Ok((panel.is_some(), shown))
    }

    /// Wait until something the loop listens to has something, or the page
    /// is due to change; the phone is let sleep meanwhile where nothing
    /// needs it awake. `lit` and `shown` are as [`Pages::show`] gave them.
    fn wait(&mut self, sleeper: &Sleeper, uevents: &uevent::Listener, now: u64, lit: bool, shown: bool) -> Result<()> {
        // A page at rest draws the rows it has yet to while nothing else
        // is to be done, a band at a time, looking for input between bands.
        let ahead = lit && !shown && self.app.draw_ahead(&self.fonts, &self.info);
        // A frame shown has waited for the one before it to reach the
        // panel, which keeps the loop to the panel's pace; otherwise the CPU
        // gets at least a millisecond.
        let floor = if shown { 0 } else { 1 };
        let until_due = self.app.deadline(now).map(|d| d.saturating_sub(now) as i32);
        let touch_left = self.touch_resume.map(|at| at.saturating_duration_since(Instant::now()).as_millis() as i32);
        let timeout = if ahead { 0 } else { until_due.into_iter().chain(touch_left).min().map_or(1000, |t| t.clamp(floor, 1000)) };
        sleeper.allow(self.may_sleep()?);
        let mut fds = vec![self.inputs.fd(), uevents.fd(), sleeper.fd()];
        if let Some(i) = &self.installer {
            fds.push(i.fd());
        }
        if let Some(c) = &self.control {
            fds.push(c.fd());
        }
        if let Some(e) = &self.eraser {
            fds.push(e.fd());
        }
        if let Some(m) = &self.measurer {
            fds.push(m.fd());
        }
        if let Some(sh) = &self.shell {
            fds.extend(sh.fds());
        }
        if let Some(w) = &self.worker {
            fds.push(w.fd());
        }
        if let Some(r) = &self.relabeler {
            fds.push(r.fd());
        }
        if let Some(b) = &self.backuper {
            fds.push(b.fd());
        }
        if let Some(m) = &self.merger {
            fds.push(m.fd());
        }
        if let Some(d) = &self.decryptor {
            fds.push(d.fd());
        }
        if let Some(p) = &self.part_worker {
            fds.push(p.fd());
        }
        if let Some(w) = &self.wlan {
            fds.push(w.fd());
        }
        if let Some(c) = &self.checker {
            fds.push(c.fd());
        }
        if let Some(d) = &self.downloader {
            fds.push(d.fd());
        }
        if let Some(c) = &self.skyward_checker {
            fds.push(c.fd());
        }
        if let Some(u) = &self.skyward_updater {
            fds.push(u.fd());
        }
        if let Some(w) = &self.root_worker {
            fds.push(w.fd());
        }
        if let Some(w) = &self.root_checker {
            fds.push(w.fd());
        }
        if let Some(w) = &self.magisk_worker {
            fds.push(w.fd());
        }
        if let Some(w) = &self.modules_worker {
            fds.push(w.fd());
        }
        if let Some(w) = &self.module_checker {
            fds.push(w.fd());
        }
        if let Some(w) = &self.app_reader {
            fds.push(w.fd());
        }
        if let Some(w) = &self.cellular_worker {
            fds.push(w.fd());
        }
        if let Some(b) = &self.browser {
            fds.push(b.fd());
        }
        if let Some(m) = &self.media {
            fds.push(m.fd());
        }
        if let Some(s) = &self.systems_worker {
            fds.push(s.fd());
        }
        fds.push(self.readings.fd());
        wait(&fds, timeout)
    }

    /// Whether the phone may sleep. With the display off, it sleeps unless
    /// something needs it awake: work under way, fastboot or sideload, a
    /// restart on its way, a command running in the terminal, a network
    /// being joined, the battery read after a uevent, or a computer on the
    /// USB port, whose adb and file transfer stay up.
    fn may_sleep(&self) -> Result<bool> {
        let systems_busy = self.systems_worker.as_ref().is_some_and(systems::Worker::busy);
        let busy = self.app.ambient()
            || self.installer.is_some()
            || self.eraser.is_some()
            || self.worker.is_some()
            || self.relabeler.is_some()
            || self.backuper.is_some()
            || self.merger.is_some()
            || self.decryptor.is_some()
            || self.part_worker.is_some()
            || self.checker.is_some()
            || self.downloader.is_some()
            || self.skyward_checker.is_some()
            || self.skyward_updater.is_some()
            || self.root_worker.is_some()
            || self.root_checker.is_some()
            || self.magisk_worker.is_some()
            || self.modules_worker.is_some()
            || self.module_checker.is_some()
            || self.app_reader.is_some()
            || !self.app_reads.is_empty()
            || self.cellular_worker.is_some()
            || self.browser.is_some()
            || self.media.is_some()
            || systems_busy;
        let joining = self.app.state.wlan.as_ref().and_then(|w| w.joined.as_ref()).is_some_and(|j| matches!(j.stage, Joining::Joining | Joining::Addressing));
        let running = match &self.shell {
            Some(sh) => !sh.waiting()?,
            None => false,
        };
        Ok(self.surface.is_off()
            && !busy
            && !self.fastboot
            && !self.sideloading
            && self.leave_at.is_none()
            && !joining
            && !running
            && self.asked.is_none()
            && usb_link()? != UsbLink::Connected)
    }

    /// The request in misc is done with: a restart from here on starts the
    /// system rather than coming back to what it asked.
    fn done_with_request(&mut self) -> Result<()> {
        // A reset that keeps files and is not through has its own request
        // in misc, which stays: the phone comes back to it until it is.
        if self.kept && !self.app.state.reset_unfinished {
            bcb::clear(&self.misc)?;
            self.kept = false;
        }
        Ok(())
    }

    /// The mount page shows the partitions as they are when it opens and
    /// after each change; why they cannot be read is the page's to say.
    fn mounts(&self) -> Result<Vec<skyward_ui::app::MountRow>, String> {
        read_mounts(self.programs).map_err(|e| format!("{e:#}"))
    }
}

/// What the work under way told since the last turn, each kind of work
/// taken in by a method of its own.
impl Pages<'_> {
    /// Whether work that writes or rewrites a partition is under way: an
    /// install, an erase, a filesystem job, a backup, an image write, or a
    /// root or system update. A vbmeta write is not made beside them.
    fn partition_busy(&self) -> bool {
        self.installer.is_some()
            || self.eraser.is_some()
            || self.decryptor.is_some()
            || self.part_worker.is_some()
            || self.backuper.is_some()
            || self.merger.is_some()
            || self.skyward_updater.is_some()
            || self.root_worker.is_some()
            || self.root_checker.is_some()
            || self.magisk_worker.is_some()
            || self.modules_worker.is_some()
            || self.module_checker.is_some()
            || self.systems_worker.as_ref().is_some_and(systems::Worker::busy)
            || self.relabeler.is_some()
            || self.worker.is_some()
            || self.exporter.is_some()
            || self.restorer.is_some()
    }

    /// What the installer told: its page follows it, and its end starts
    /// what the package, the request or rescue asked for after it.
    fn installer_told(&mut self, now: u64) -> Result<()> {
        use skyward_install::{Event as Told, Outcome};
        let told = self.installer.as_ref().map(Installer::events).unwrap_or_default();
        for ev in told {
            let finished = matches!(ev, Told::Finished(_));
            let installed = matches!(ev, Told::Finished(Outcome::Installed { .. } | Outcome::Ran { .. }));
            let wipe_after = matches!(ev, Told::Finished(Outcome::Installed { wipe: true, .. }));
            let script_cache = matches!(ev, Told::Finished(Outcome::Ran { wipe_cache: true, .. }));
            let merge_slot = match &ev {
                Told::Finished(Outcome::Installed { slot, .. }) => Some(*slot),
                _ => None,
            };
            let auto_slots = match &ev {
                Told::Finished(Outcome::Installed { slot, wipe: false, .. }) => vec![*slot],
                Told::Finished(Outcome::Flashed { partition, slots }) if matches!(partition.as_str(), "boot" | "init_boot") => {
                    if slots.is_empty() { skyward_vab::current_slot()?.into_iter().collect() } else { slots.clone() }
                }
                _ => Vec::new(),
            };
            // A second system installed is read for the pages to show.
            if matches!(ev, Told::Done(Outcome::SystemInstalled { .. }) | Told::Finished(Outcome::SystemInstalled { .. })) {
                self.systems_worker.as_mut().context("a second system went in on a phone that cannot hold one")?.send(systems::Task::Read);
            }
            eprintln!("install {ev:?}");
            match &ev {
                // Rescue's own erasing tells rescue how it went once it
                // ends; file transfer that will not let internal
                // storage go keeps it from starting.
                Told::Wipe => {
                    ensure!(self.eraser.is_none(), "erasing is under way already");
                    if withhold(&mut self.transfer, &mut self.app, now)? {
                        self.eraser = Some(rescue_wipe(&mut self.app)?);
                        self.rescue_erasing = true;
                    } else {
                        self.installer.as_ref().context("rescue asked for erasing")?.wiped(false);
                    }
                }
                Told::Reboot(target) => self.rescue_leaves = Some(rescue_target(target)),
                _ => {}
            }
            self.app.install(ev, now);
            if finished {
                self.installer = None;
                self.sideloading = false;
                // A sideload or an update the system asked for is done
                // with however it went, and so is rescue, once its page
                // is left or the computer asks the phone to leave. A
                // sideload asked to leaves on its own after it, and an
                // update that went in does, once what the package or the
                // request asked to be erased is.
                if matches!(self.request.work, Work::Sideload { .. } | Work::Update(_) | Work::Rescue) {
                    self.done_with_request()?;
                }
                let (mut leaves, cache_after) = match &self.request.work {
                    Work::Sideload { auto_reboot } => (*auto_reboot, script_cache),
                    Work::Update(update) => (installed, script_cache || (installed && update.wipe_cache)),
                    _ => (false, script_cache),
                };
                let leave_wanted = leaves;
                let auto_root = match auto_slots.split_first() {
                    Some((first, rest)) => {
                        let started = self.start_auto_root(*first, now)?;
                        if started {
                            self.auto_root_slots = rest.to_vec();
                        }
                        started
                    }
                    None => false,
                };
                if auto_root {
                    // The root write goes on before the phone leaves; the
                    // patch's end asks to leave again.
                    self.auto_root_leaves = leaves;
                    leaves = false;
                } else if self.root_worker.is_some() || self.magisk_worker.is_some() {
                    // A boot image is being written: nothing may leave
                    // until it is whole.
                    leaves = false;
                }
                if cache_after && !self.app.state.cache_partition {
                    skyward_sys::kmsg("the install asked for the cache partition to be erased, and the phone has none")?;
                }
                // An update whose snapshots are not merged cannot start:
                // merge it here and now when the install page asks, before
                // the phone is let go, whether the request would have left
                // at once or not.
                if let Some(slot) = merge_slot
                    && self.app.state.merge_after
                    && !wipe_after
                    && self.merger.is_none()
                {
                    skyward_sys::kmsg(&format!("merging the update in slot {} after the install", slot.letter()))?;
                    match merge::Merger::start(slot, true) {
                        Ok(merger) => {
                            self.merger = Some(merger);
                            self.app.set_update(Standing::Merging(0.0));
                            self.merge_leaves = leave_wanted;
                            leaves = false;
                        }
                        Err(e) => {
                            // Leaving now would leave the new slot
                            // unmerged, which is a phone that cannot start.
                            self.app.report(&skyward_ui::fmt::merge_failed(self.app.state.lang, &format!("{e:#}")), now);
                            self.auto_root_leaves = false;
                            self.erase_leaves = false;
                            leaves = false;
                        }
                    }
                }
                if wipe_after {
                    ensure!(self.eraser.is_none(), "erasing is under way already");
                    self.eraser = Some(factory_reset(&mut self.app, false, false, None)?);
                    self.erase_leaves = leaves;
                } else if cache_after && self.app.state.cache_partition {
                    ensure!(self.eraser.is_none(), "erasing is under way already");
                    self.eraser = Some(parts_wipe(&mut self.app, vec![Step::Cache], &self.cfg.wipe.logs, false, None)?);
                    self.erase_leaves = leaves;
                } else if leaves {
                    self.leave_at = Some(now + LEAVE_AFTER_MS);
                }
                // Rescue asked to come back is told so in misc, as
                // Android's own recovery tells it.
                if let Some((target, again)) = self.rescue_leaves.take() {
                    if again {
                        bcb::write(&self.misc, &bcb::Bcb { command: "boot-rescue".into(), args: Vec::new() })?;
                    }
                    power(target)?;
                }
            }
        }
        Ok(())
    }

    /// An install finished and the Root setting asks for the new slot to
    /// be patched: write the root already on the phone into that slot.
    fn start_auto_root(&mut self, slot: skyward_vab::Slot, now: u64) -> Result<bool> {
        if self.app.state.data != Data::Open {
            return self.auto_root_skipped("the data partition is not open", now);
        }
        if self.installer.is_some() {
            return self.auto_root_skipped("an installer is still running", now);
        }
        if self.root_worker.is_some() || self.magisk_worker.is_some() {
            return self.auto_root_skipped("a root image is being written already", now);
        }
        match self.app.state.auto_root {
            0 => Ok(false),
            1 => {
                if root::installed_root() != Some(root::InstalledRoot::KernelSu) {
                    return self.auto_root_skipped("KernelSU is not the installed root", now);
                }
                let Some(kmi) = root::auto_kmi(&self.info) else {
                    return self.auto_root_skipped("no KernelSU KMI is known", now);
                };
                let module = match root::auto_module() {
                    Ok(module) => module,
                    Err(why) => return self.auto_root_skipped(&why, now),
                };
                skyward_sys::kmsg(&format!("patching KernelSU {kmi} into slot {} after the install", slot.letter()))?;
                self.app.kernel_su_started();
                self.root_worker = Some(root::Worker::start(root::Task::InstallKernelSu { kmi, slot: Some(slot), module })?);
                Ok(true)
            }
            2 => {
                if root::installed_root() != Some(root::InstalledRoot::Magisk) {
                    return self.auto_root_skipped("Magisk is not the installed root", now);
                }
                skyward_sys::kmsg(&format!("patching Magisk into slot {} after the install", slot.letter()))?;
                self.app.magisk_started();
                self.magisk_worker = Some(root::Worker::start(root::Task::InstallMagisk { slot: Some(slot) })?);
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// The install asked for the new slot to be patched, but this phone
    /// cannot: say why, where the user is looking.
    fn auto_root_skipped(&mut self, why: &str, now: u64) -> Result<bool> {
        skyward_sys::kmsg(&format!("the new slot was not patched: {why}"))?;
        self.app.root_failed(why, now);
        Ok(false)
    }

    /// A slot's root image was written; patch the next slot the same
    /// install wrote, or let the phone leave once neither is left.
    fn auto_root_ended(&mut self, succeeded: bool, failure: Option<String>, now: u64) -> Result<()> {
        if !std::mem::take(&mut self.auto_root_leaves) {
            return Ok(());
        }
        if !succeeded {
            self.auto_root_slots.clear();
            self.merge_leaves = false;
            if let Some(why) = failure {
                self.app.root_failed(&why, now);
            }
            return Ok(());
        }
        if let Some(next) = self.auto_root_slots.first().copied() {
            self.auto_root_slots.remove(0);
            if self.start_auto_root(next, now)? {
                self.auto_root_leaves = true;
            } else {
                self.auto_root_slots.clear();
                self.leave_when_ready(now);
            }
        } else {
            self.leave_when_ready(now);
        }
        Ok(())
    }

    /// The phone may leave once nothing else is writing.
    fn leave_when_ready(&mut self, now: u64) {
        if self.root_worker.is_some() || self.magisk_worker.is_some() {
            self.auto_root_leaves = true;
        } else if self.merger.is_some() {
            self.merge_leaves = true;
        } else if self.eraser.is_some() {
            self.erase_leaves = true;
        } else {
            self.leave_at = Some(now + LEAVE_AFTER_MS);
        }
    }

    /// What writing KernelSU told: its page follows the stages, and its
    /// end is read again so the page shows what is now on the phone.
    fn root_told(&mut self, now: u64) -> Result<()> {
        let told = self.root_worker.as_ref().map(root::Worker::events).unwrap_or_default();
        let mut ended = false;
        let mut succeeded = false;
        let mut failure = None;
        for ev in told {
            match ev {
                root::Event::Stage(stage) => self.app.kernel_su_progress(stage),
                root::Event::Fetched(version) => self.app.kernel_su_fetched(version, now),
                root::Event::Fallback(why) => self.app.kernel_su_fallback(why, now),
                root::Event::Ended(end) => {
                    succeeded = !matches!(end, KernelSuEnd::Failed(_));
                    if let KernelSuEnd::Failed(why) = &end {
                        failure = Some(why.clone());
                    }
                    skyward_sys::kmsg(&format!("writing KernelSU ended: {end:?}"))?;
                    self.app.kernel_su_ended(end, now);
                    ended = true;
                }
            }
        }
        if ended {
            self.root_worker = None;
            self.app.set_kernel_su(root::status(&self.info));
            self.auto_root_ended(succeeded, failure, now)?;
        }
        Ok(())
    }

    /// What the provider's release page said about its newest tag.
    fn root_checked(&mut self, now: u64) {
        let told = self.root_checker.as_ref().map(root::Checker::events).unwrap_or_default();
        let mut ended = false;
        for ev in told {
            match ev {
                root::CheckEvent::Ended(result) => {
                    self.app.root_checked(result, now);
                    ended = true;
                }
            }
        }
        if ended {
            self.root_checker = None;
        }
    }

    /// What writing Magisk told: its page follows the stages, and its end is
    /// read again so the page shows what is now on the phone.
    fn magisk_told(&mut self, now: u64) -> Result<()> {
        let told = self.magisk_worker.as_ref().map(root::Worker::events).unwrap_or_default();
        let mut ended = false;
        let mut succeeded = false;
        let mut failure = None;
        for ev in told {
            match ev {
                root::Event::Stage(stage) => self.app.magisk_progress(stage),
                root::Event::Fetched(_) | root::Event::Fallback(_) => {}
                root::Event::Ended(end) => {
                    succeeded = !matches!(end, KernelSuEnd::Failed(_));
                    if let KernelSuEnd::Failed(why) = &end {
                        failure = Some(why.clone());
                    }
                    skyward_sys::kmsg(&format!("writing Magisk ended: {end:?}"))?;
                    self.app.magisk_ended(end, now);
                    ended = true;
                }
            }
        }
        if ended {
            self.magisk_worker = None;
            self.app.set_magisk(root::magisk_status(&self.info));
            self.auto_root_ended(succeeded, failure, now)?;
        }
        Ok(())
    }

/// The modules LSPosed loads, as its own configuration names them.
fn read_lsp() -> Result<Vec<skyward_ui::app::LspModule>> {
    let modules = skyward_lsp::read(Path::new(skyward_lsp::DB))?;
    Ok(modules
        .into_iter()
        .map(|m| skyward_ui::app::LspModule { package: m.package, label: m.label, enabled: m.enabled.unwrap_or(false) })
        .collect())
}

/// Turn a module on or off in LSPosed's own configuration.
fn write_lsp(package: &str, enabled: bool) -> Result<()> {
    skyward_lsp::set_enabled(Path::new(skyward_lsp::DB), package, enabled)
}

    /// A module zip installed through the phone's root manager; the page is
    /// read again so it shows where the module waits.
    /// Take the application list read on its thread, and start the next
    /// list waiting to be read. The page stays live meanwhile.
    fn app_told(&mut self) -> Result<()> {
        let told = self.app_reader.as_ref().map(apps::Worker::events).unwrap_or_default();
        let mut ended = false;
        for event in told {
            match event {
                apps::Event::Read { system, result } => {
                    let rows = result.map(|list| {
                        list.into_iter()
                            .map(|app| skyward_ui::app::AppRow {
                                package: app.package,
                                label: app.label,
                                dir: app.dir,
                                size: app.size,
                                installed: app.installed,
                                updated: app.updated,
                                system: app.system,
                                disabled: app.disabled,
                                icon: app.icon,
                            })
                            .collect()
                    });
                    self.app.set_apps(system, rows);
                    ended = true;
                }
            }
        }
        // A thread that went away without telling is not allowed to leave
        // the queue stuck.
        if !ended && self.app_reader.as_ref().is_some_and(apps::Worker::ended) {
            ended = true;
        }
        if ended {
            self.app_reader = None;
            self.start_app_read()?;
        }
        Ok(())
    }

    /// Start the next application list read if none is running.
    fn start_app_read(&mut self) -> Result<()> {
        if self.app_reader.is_some() {
            return Ok(());
        }
        let Some(system) = self.app_reads.pop_front() else { return Ok(()) };
        self.app_reader = Some(apps::Worker::start(system)?);
        Ok(())
    }

    /// Which SIM is the default data SIM and whether mobile data is on.
    fn cellular_settings(&self) -> (u8, bool) {
        let data = self.app.state.cellular_data;
        let sim = if data[1] { 2 } else { 1 };
        (sim, self.app.state.cellular_data_on)
    }

    /// Start the baseband worker with the SIM data switches' current state.
    fn start_cellular_worker(&mut self) -> Result<()> {
        let (sim, on) = self.cellular_settings();
        self.app.cellular_starting();
        self.cellular_restart = false;
        self.cellular_status_at = None;
        self.cellular_worker = Some(cellular::Worker::start(sim, on, self.app.state.sim_enabled)?);
        Ok(())
    }

    /// A data switch changed. Turning data on replaces the direct QMI helper
    /// with its data mode; turning it off replaces it with the signal-only
    /// mode. The modem and both SIM slots stay up. The work runs in workers so
    /// the page stays responsive. If the baseband is still starting, the
    /// outcome handler applies the choice when it arrives.
    fn cellular_data(&mut self, _now: u64) -> Result<()> {
        let (sim, on) = self.cellular_settings();
        if fs::metadata(cellular::RIL_DATA_STATUS).is_ok() {
            if let Some(outcome) = self.cellular_outcome.take() {
                if on {
                    let backup = outcome.clone();
                    self.cellular_restart = false;
                    self.cellular_status_at = None;
                    // A live RIL call can move to the other SIM in place.  When
                    // data is off (RIL status exists but no active call), bring
                    // a fresh data call up on the already-running baseband
                    // instead: start_switch would find no call and restart the
                    // whole modem, turning both SIMs off.
                    let switching = cellular::active_ril_sim().is_some();
                    let worker = if switching {
                        cellular::Worker::start_switch(outcome, sim)
                    } else {
                        cellular::Worker::start_data(outcome, sim)
                    };
                    match worker {
                        Ok(worker) => {
                            self.cellular_worker = Some(worker);
                            let what = if switching { "starting fast RIL data switch to slot" } else { "turning data on for slot" };
                            skyward_sys::kmsg(&format!("cellular: {what} {sim}; keeping the SIMs and baseband up"))?;
                        }
                        Err(e) => {
                            skyward_sys::kmsg(&format!("cellular: data worker could not start: {e:#}"))?;
                            self.app.cellular_data_done();
                            cellular::stop(&backup);
                            self.start_cellular_worker()?;
                        }
                    }
                } else {
                    let backup = outcome.clone();
                    self.cellular_restart = false;
                    self.cellular_status_at = None;
                    match cellular::Worker::start_stop_data(outcome, sim) {
                        Ok(worker) => {
                            self.cellular_worker = Some(worker);
                            skyward_sys::kmsg(&format!("cellular: turning data off for slot {sim}; keeping the direct QMI signal helper running"))?;
                        }
                        Err(e) => {
                            self.cellular_outcome = Some(backup);
                            self.app.cellular_data_done();
                            skyward_sys::kmsg(&format!("cellular: data-off worker could not start: {e:#}"))?;
                        }
                    }
                }
            } else if self.cellular_worker.is_some() {
                self.cellular_restart = true;
            }
            return Ok(());
        }
        if on {
            if let Some(outcome) = self.cellular_outcome.take() {
                let backup = outcome.clone();
                self.cellular_restart = false;
                self.cellular_status_at = None;
                match cellular::Worker::start_data(outcome, sim) {
                    Ok(worker) => {
                        self.cellular_worker = Some(worker);
                        skyward_sys::kmsg(&format!("cellular: turning data on for slot {sim}; the direct QMI helper carries data"))?;
                    }
                    Err(e) => {
                        self.cellular_outcome = Some(backup);
                        self.app.cellular_data_done();
                        skyward_sys::kmsg(&format!("cellular: data worker could not start: {e:#}"))?;
                    }
                }
            } else if self.cellular_worker.is_some() {
                self.cellular_restart = true;
            }
        } else if let Some(outcome) = self.cellular_outcome.as_mut() {
            let result = cellular::switch_data(outcome, sim, false);
            self.app.cellular_data_done();
            match result {
                Ok(()) => {
                    self.cellular_status_at = None;
                    skyward_sys::kmsg(&format!("cellular: data switch -> slot {sim} data=off"))?;
                }
                Err(e) => skyward_sys::kmsg(&format!("cellular: data switch failed: {e:#}"))?,
            }
        } else if self.cellular_worker.is_some() {
            self.cellular_restart = true;
        }
        Ok(())
    }

    /// Read the direct QMI helper's status file and fold in the RIL/DSI data
    /// call overlay. The helper writes it after the data call and refreshes
    /// it every three seconds.
    fn read_cellular_link() -> Option<CellularLink> {
        static SEEN_CONTENT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        static SEEN_MISSING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        static SEEN_ERROR: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let text = match fs::read(cellular::QMI_STATUS) {
            Ok(bytes) => {
                // The modem's operator name may arrive as non-UTF-8 bytes;
                // decode lossily but keep the ASCII fields intact.
                let text = String::from_utf8_lossy(&bytes).into_owned();
                if !SEEN_CONTENT.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    let _ = skyward_sys::kmsg(&format!("cellular status file: {text:?}"));
                }
                text
            }
            Err(e) => {
                if !SEEN_MISSING.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    let _ = skyward_sys::kmsg(&format!("cellular status file unreadable: {e}"));
                } else if !SEEN_ERROR.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    let _ = skyward_sys::kmsg(&format!("cellular status file later error: {e}"));
                }
                return None;
            }
        };
        let mut fields = std::collections::HashMap::new();
        for line in text.lines() {
            if let Some((name, value)) = line.split_once('=') {
                fields.insert(name.trim(), value.trim());
            }
        }
        if fields.get("state") != Some(&"up") {
            return None;
        }
        let flag = |name: &str| fields.get(name) == Some(&"1");
        let parse_bars = |name: &str| {
            fields
                .get(name)
                .and_then(|value| value.parse::<i32>().ok())
                .filter(|level| (0..=4).contains(level))
                .map(|level| level as u8)
        };
        let parse_dbm = |name: &str, valid: &str| {
            fields
                .get(name)
                .and_then(|value| value.parse::<i32>().ok())
                .filter(|_| fields.get(valid) == Some(&"1"))
        };
        let data_sim = fields
            .get("data_sim")
            .and_then(|value| value.parse::<u8>().ok())
            .filter(|sim| (1..=2).contains(sim))
            .unwrap_or(1);
        let dns = match (fields.get("dns1"), fields.get("dns2")) {
            (Some(a), Some(b)) if a != b => format!("{a}, {b}"),
            (Some(a), _) => (*a).to_string(),
            _ => String::new(),
        };
        let mut link = CellularLink {
            connected: flag("connected"),
            data_sim,
            data_on: flag("data_on"),
            present: [flag("present1"), flag("present2")],
            bars: [parse_bars("bars1"), parse_bars("bars2")],
            signal_dbm: [parse_dbm("signal1_dbm", "signal1_valid"), parse_dbm("signal2_dbm", "signal2_valid")],
            technology: [
                fields.get("technology1").copied().unwrap_or("").to_string(),
                fields.get("technology2").copied().unwrap_or("").to_string(),
            ],
            operator: [
                fields.get("operator1").copied().unwrap_or("").to_string(),
                fields.get("operator2").copied().unwrap_or("").to_string(),
            ],
            number: [
                fields.get("number1").copied().unwrap_or("").to_string(),
                fields.get("number2").copied().unwrap_or("").to_string(),
            ],
            roaming: [flag("roaming1"), flag("roaming2")],
            address: fields.get("address").copied().unwrap_or("").to_string(),
            gateway: fields.get("gateway").copied().unwrap_or("").to_string(),
            dns,
            ril: false,
        };
        // RIL/DSI data calls do not use the direct QMI helper's connected
        // fields. The helper still supplies the two SIMs' signal, while this
        // overlay carries the RIL interface's address, gateway and DNS.
        if let Ok(text) = fs::read_to_string(cellular::RIL_DATA_STATUS) {
            merge_ril_link(&mut link, &text);
        }
        // The RIL data holder queries getSignalStrength for the data SIM while
        // it keeps the setupDataCall client alive.  The direct QMI helper can
        // lose the data subscription's signal after a SIM data switch; this
        // reading keeps the data SIM's bars filled.
        if link.ril && let Ok(text) = fs::read_to_string(cellular::RIL_SIGNAL_STATUS) {
            let mut fields = std::collections::HashMap::new();
            for line in text.lines() {
                if let Some((name, value)) = line.split_once('=') {
                    fields.insert(name.trim(), value.trim());
                }
            }
            // The data holder queries both qcrild network slots, so the
            // non-data SIM's stacked dots also have a signal source when the
            // QMI helper cannot read that subscription.
            for (index, slot) in [0usize, 1].into_iter().enumerate() {
                let name = (slot + 1).to_string();
                let valid = fields.get(format!("valid{name}").as_str()) == Some(&"1");
                let bars = fields.get(format!("bars{name}").as_str()).and_then(|v| v.parse::<u8>().ok());
                if valid && let Some(bars) = bars.filter(|b| *b <= 4) {
                    link.present[index] = true;
                    link.bars[index] = Some(bars);
                    if let Some(dbm) = fields.get(format!("dbm{name}").as_str()).and_then(|v| v.parse::<i32>().ok()) {
                        link.signal_dbm[index] = Some(dbm);
                    }
                }
            }
        }
        if link.number.iter().any(String::is_empty)
            && let Ok(text) = fs::read_to_string(cellular::SIM_NUMBERS_STATUS)
        {
            for line in text.lines() {
                if let Some((name, value)) = line.split_once('=') {
                    let index = match name.trim() {
                        "number1" => 0usize,
                        "number2" => 1usize,
                        _ => continue,
                    };
                    let value = value.trim();
                    if link.number[index].is_empty() && !value.is_empty() {
                        link.number[index] = value.to_string();
                    }
                }
            }
        }
        Some(link)
    }

    /// Start or stop the experimental baseband switch. Starting runs on a
    /// thread; stopping only signals the programs it started.
    fn cellular_switch(&mut self, on: bool, now: u64) -> Result<()> {
        if on {
            if self.cellular_worker.is_none() && self.cellular_outcome.is_none() {
                let _ = fs::remove_file(cellular::QMI_STATUS);
                self.cellular_status_at = None;
                self.app.cellular_link(None);
                self.start_cellular_worker()?;
            }
        } else if self.cellular_worker.is_none() {
            if let Some(outcome) = self.cellular_outcome.take() {
                cellular::stop(&outcome);
            }
            self.cellular_restart = false;
            self.app.cellular_stopped(now);
        } else {
            self.cellular_restart = false;
            self.app.cellular_stopped(now);
        }
        Ok(())
    }

    /// Power one SIM slot on or off without stopping the baseband.  If the
    /// baseband is starting or another cellular worker is busy, the request
    /// waits and is applied when the worker is free.
    fn cellular_sim(&mut self, sim: u8, on: bool) -> Result<()> {
        // Keep the running outcome's slot state current so a later baseband
        // restart fallback (inside a data worker) applies this state too.
        if let Some(outcome) = self.cellular_outcome.as_mut() {
            outcome.sim_enabled[(sim.saturating_sub(1) as usize).min(1)] = on;
        }
        let live = matches!(self.app.state.cellular, Cellular::On(_) | Cellular::Starting | Cellular::Stopping);
        if !live {
            return Ok(());
        }
        if self.cellular_worker.is_some() || self.cellular_outcome.is_none() {
            self.sim_pending.push_back((sim, on));
            return Ok(());
        }
        match cellular::SimWorker::start(sim, on) {
            Ok(worker) => self.sim_worker = Some(worker),
            Err(e) => skyward_sys::kmsg(&format!("cellular: SIM {sim} power {} worker could not start: {e:#}", if on { "on" } else { "off" }))?,
        }
        Ok(())
    }

    /// Drain per-SIM power workers and start the next queued request.
    fn cellular_sim_told(&mut self) -> Result<()> {
        if let Some(worker) = &self.sim_worker {
            for event in worker.events() {
                let cellular::SimEvent::Done { sim, on, ok } = event;
                skyward_sys::kmsg(&format!("cellular: SIM {sim} power {} finished ok={ok}", if on { "on" } else { "off" }))?;
            }
            if worker.ended() {
                self.sim_worker = None;
            }
        }
        if self.sim_worker.is_none() && self.cellular_worker.is_none() && self.cellular_outcome.is_some() {
            if let Some((sim, on)) = self.sim_pending.pop_front() {
                match cellular::SimWorker::start(sim, on) {
                    Ok(worker) => self.sim_worker = Some(worker),
                    Err(e) => skyward_sys::kmsg(&format!("cellular: SIM {sim} power {} worker could not start: {e:#}", if on { "on" } else { "off" }))?,
                }
            }
        }
        Ok(())
    }

    /// Take what the cellular worker found, and keep what it started so
    /// the switch can stop it again.
    /// Whether the WLAN is connected and can carry the recovery's network.
    fn wlan_connected(&self) -> bool {
        self.app
            .state
            .wlan
            .as_ref()
            .and_then(|w| w.joined.as_ref())
            .is_some_and(|j| matches!(j.stage, Joining::Connected(_)))
    }

    /// Whether the active data call still owns an IPv4 default route, and
    /// the baseband may put the call back when the network dropped it.
    fn cellular_reconnect_if_needed(&mut self) -> Result<()> {
        if !self.app.state.cellular_data_on || self.cellular_restart {
            return Ok(());
        }
        if !matches!(self.app.state.cellular, Cellular::On(_)) {
            return Ok(());
        }
        if self.cellular_worker.is_some() || self.cellular_outcome.is_none() || self.wlan_connected() {
            return Ok(());
        }
        if cellular::active_ril_route_up() {
            self.cellular_reconnect_at = None;
            return Ok(());
        }
        if self.cellular_reconnect_at.is_some_and(|at| at.elapsed() < Duration::from_secs(10)) {
            return Ok(());
        }
        let (sim, _) = self.cellular_settings();
        let Some(outcome) = self.cellular_outcome.take() else { return Ok(()) };
        let backup = outcome.clone();
        self.cellular_reconnect_at = Some(Instant::now());
        match cellular::Worker::start_data_reconnect(outcome, sim) {
            Ok(worker) => {
                self.cellular_worker = Some(worker);
                skyward_sys::kmsg(&format!(
                    "cellular: the data call's IPv4 route is gone; reconnecting slot {sim}'s direct QMI data call"
                ))?;
            }
            Err(e) => {
                self.cellular_outcome = Some(backup);
                skyward_sys::kmsg(&format!("cellular: data reconnect worker could not start: {e:#}"))?;
            }
        }
        Ok(())
    }

    /// With no WLAN, the RIL data call's DNS servers are the ones the
    /// browser and the updaters ask; put them where those workers read them.
    fn sync_cellular_dns(&self) -> Result<()> {
        if self.wlan_connected() || !self.app.state.cellular_link.connected {
            return Ok(());
        }
        let dns: Vec<std::net::Ipv4Addr> = cellular::active_ril_dns()
            .into_iter()
            .filter_map(|value| value.parse().ok())
            .collect();
        if dns.is_empty() {
            return Ok(());
        }
        let mut servers = self.servers.lock().expect("the DNS servers are not held by a thread that panicked");
        if *servers != dns {
            skyward_sys::kmsg(&format!("cellular: using the data call's DNS servers {dns:?}"))?;
            *servers = dns;
        }
        Ok(())
    }

    fn cellular_told(&mut self, now: u64) -> Result<()> {
        let told = self.cellular_worker.as_ref().map(cellular::Worker::events).unwrap_or_default();
        let mut done = None;
        for event in told {
            let cellular::Event::Done(outcome) = event;
            done = Some(outcome);
        }
        if let Some(mut outcome) = done {
            self.cellular_worker = None;
            skyward_sys::kmsg(&format!("cellular outcome: ok={}", outcome.ok))?;
            if self.cellular_restart && outcome.ok {
                // A data switch changed while the baseband was starting.
                self.cellular_restart = false;
                let (sim, on) = self.cellular_settings();
                let ril_sim = cellular::active_ril_sim();
                if let Some(ril_slot) = ril_sim {
                    if on && ril_slot == sim {
                        // The pending knob was pressed during startup but
                        // the RIL call already uses this slot. Do not replace
                        // the signal helper with a second data helper.
                        skyward_sys::kmsg(&format!("cellular: pending data switch already on RIL slot {ril_slot}"))?;
                    } else if !on {
                        let backup = outcome.clone();
                        match cellular::Worker::start_stop_data(outcome, sim) {
                            Ok(worker) => {
                                self.cellular_worker = Some(worker);
                                self.cellular_outcome = None;
                                self.cellular_status_at = None;
                                skyward_sys::kmsg(&format!("cellular: pending data off for slot {sim}; keeping the direct QMI signal helper running"))?;
                                return Ok(());
                            }
                            Err(e) => {
                                outcome = backup;
                                skyward_sys::kmsg(&format!("cellular: pending data-off worker could not start: {e:#}"))?;
                            }
                        }
                    } else {
                        // qcrild's DSI call belongs to the old slot: a helper
                        // swap cannot change it, so start the baseband again.
                        skyward_sys::kmsg(&format!("cellular: pending RIL data switch -> restarting baseband for slot {sim} data={on}"))?;
                        cellular::stop(&outcome);
                        self.cellular_outcome = None;
                        self.cellular_status_at = None;
                        self.start_cellular_worker()?;
                        return Ok(());
                    }
                } else if on {
                    let backup = outcome.clone();
                    match cellular::Worker::start_data(outcome, sim) {
                        Ok(worker) => {
                            self.cellular_worker = Some(worker);
                            self.cellular_outcome = None;
                            self.cellular_status_at = None;
                            skyward_sys::kmsg(&format!("cellular: pending data on for slot {sim}; starting the direct QMI data helper"))?;
                            return Ok(());
                        }
                        Err(e) => {
                            outcome = backup;
                            skyward_sys::kmsg(&format!("cellular: pending data worker could not start: {e:#}"))?;
                        }
                    }
                } else if let Err(e) = cellular::switch_data(&mut outcome, sim, false) {
                    skyward_sys::kmsg(&format!("cellular: pending data switch failed: {e:#}"))?;
                } else {
                    self.cellular_status_at = None;
                }
            }
            if outcome.ok {
                self.cellular_outcome = Some(outcome.clone());
                self.app.cellular_done(Ok(outcome.report), now);
            } else {
                // Nothing useful is running; kill what was partly started
                // and let the page report the reason.
                cellular::stop(&outcome);
                self.app.cellular_done(Err(outcome.report), now);
            }
        } else if self.cellular_worker.as_ref().is_some_and(cellular::Worker::ended) {
            self.cellular_worker = None;
            self.app.cellular_done(Err("the cellular worker ended without a report".into()), now);
        }
        if self.cellular_outcome.is_some() || self.cellular_worker.is_some() {
            let due = self.cellular_status_at.is_none_or(|at| at.elapsed() >= Duration::from_millis(500));
            if due {
                let first = self.cellular_status_at.is_none();
                self.cellular_status_at = Some(Instant::now());
                let link = Self::read_cellular_link();
                let before = self.app.state.cellular_link.clone();
                self.app.cellular_link(link);
                self.sync_cellular_dns()?;
                self.cellular_reconnect_if_needed()?;
                if self.app.state.cellular_link != before || first {
                    let link = &self.app.state.cellular_link;
                    skyward_sys::kmsg(&format!(
                        "cellular status: connected={} data_on={} data_sim={} bars1={:?} bars2={:?}",
                        link.connected, link.data_on, link.data_sim, link.bars[0], link.bars[1]
                    ))?;
                }
            }
        } else {
            self.cellular_status_at = None;
            self.app.cellular_link(None);
        }
        self.cellular_traffic_told();
        self.cellular_sim_told()?;
        Ok(())
    }

    /// Measure cellular throughput once a second from the rmnet interfaces.
    fn cellular_traffic_told(&mut self) {
        if self.cellular_outcome.is_none() && self.cellular_worker.is_none() {
            self.cellular_traffic_at = None;
            self.cellular_traffic_last = None;
            self.app.set_cellular_traffic(Traffic::default());
            return;
        }
        let now = Instant::now();
        if self.cellular_traffic_at.is_some_and(|at| now.duration_since(at) < Duration::from_secs(1)) {
            return;
        }
        let Some((rx, tx)) = cellular::rmnet_traffic() else { return };
        if let (Some((last_rx, last_tx)), Some(at)) = (self.cellular_traffic_last, self.cellular_traffic_at) {
            let secs = now.duration_since(at).as_secs_f64();
            if secs > 0.0 {
                let rate = |now: u64, before: u64| (now.saturating_sub(before) as f64 / secs).round() as u64;
                self.app.set_cellular_traffic(Traffic { rx: rate(rx, last_rx), tx: rate(tx, last_tx) });
            }
        }
        self.cellular_traffic_at = Some(now);
        self.cellular_traffic_last = Some((rx, tx));
    }

    fn modules_told(&mut self, now: u64) {
        let told = self.modules_worker.as_ref().map(modules::Worker::events).unwrap_or_default();
        let mut ended = false;
        for ev in told {
            match ev {
                modules::Event::Ended(Ok(manager)) => {
                    self.app.module_installed(&manager, now);
                    ended = true;
                }
                modules::Event::Ended(Err(why)) => {
                    self.app.report(&why, now);
                    ended = true;
                }
            }
        }
        if ended {
            self.modules_worker = None;
            self.app.set_modules(modules::read());
        }
    }

    /// What the modules' update feeds said: checked and newer counts.
    fn modules_checked(&mut self, now: u64) {
        let told = self.module_checker.as_ref().map(modules::Checker::events).unwrap_or_default();
        let mut ended = false;
        for ev in told {
            match ev {
                modules::CheckEvent::Ended(result) => {
                    self.app.modules_checked(result, now);
                    ended = true;
                }
            }
        }
        if ended {
            self.module_checker = None;
        }
    }

    /// What the eraser told: its page follows it, or rescue's does, and
    /// its end is the end of what asked for it.
    fn eraser_told(&mut self, now: u64) -> Result<()> {
        let told = self.eraser.as_ref().map(Eraser::events).unwrap_or_default();
        let mut erased = false;
        for ev in told {
            match ev {
                // Rescue's page says only that erasing is under way.
                wipe::Event::At(_) | wipe::Event::Progress(..) if self.rescue_erasing => {}
                wipe::Event::Size(_) if self.rescue_erasing => {}
                wipe::Event::At(step) => self.app.erase_at(part(step)),
                wipe::Event::Size(bytes) => self.app.erase_size(bytes),
                wipe::Event::Progress(done, total) => self.app.erase_progress(done, total),
                // Rescue stays on: its request stays in misc, and the
                // computer hears how erasing went.
                wipe::Event::Ended(outcome) if self.rescue_erasing => {
                    let said = outcome.as_ref().map_or_else(wipe::said, |_| "done".to_string());
                    skyward_sys::kmsg(&format!("erasing for rescue ended: {said}"))?;
                    self.installer.as_ref().context("rescue waits for erasing to end")?.wiped(outcome.is_ok());
                    self.app.rescue_wiped(outcome.map_err(erase_stop), now);
                    if self.app.state.data == Data::Erased {
                        self.closed.clear();
                    }
                    self.rescue_erasing = false;
                    erased = true;
                }
                wipe::Event::Opened(opening) => {
                    if let Some(mounted) = &opening.mounted {
                        log_mounted(mounted)?;
                    }
                    self.closed = opening.closed;
                    show_closed(&mut self.app, &self.closed, now)?;
                    follow_system_zone(&mut self.app, kept_time_zone()?.as_deref(), &self.info)?;
                    follow_system_dark(&mut self.app)?;
                    follow_system_dark(&mut self.app)?;
                }
                wipe::Event::Ended(outcome) => {
                    let said = outcome
                        .as_ref()
                        .map_or_else(wipe::said, |_| "done".to_string());
                    skyward_sys::kmsg(&format!("erasing ended: {said}"))?;
                    // As with the phone's own recovery, the request is
                    // done with either way, so a restart starts the
                    // system rather than erasing again. A factory
                    // reset done is what an update that asked for one
                    // asked, too. The page hears of the end first: a
                    // reset that keeps files and stopped part way keeps
                    // its own request in misc.
                    let done = outcome.is_ok();
                    self.app.erase_ended(outcome.map_err(erase_stop), now);
                    self.done_with_request()?;
                    if done && self.app.state.erase.reset {
                        bcb::clear(&self.misc)?;
                    }
                    if done && self.erase_leaves {
                        self.leave_at = Some(now + LEAVE_AFTER_MS);
                    }
                    // Users of a data partition erased whole have no
                    // files left to open.
                    if self.app.state.data == Data::Erased {
                        self.closed.clear();
                    }
                    erased = true;
                }
            }
        }
        // Erasing all data makes /metadata afresh, and the settings with it
        // are written there again.
        if erased {
            self.eraser = None;
            self.keeper.remade();
        }
        Ok(())
    }

    /// What copying, moving or deleting told; once it has ended, the
    /// folder shown is read again for what the work changed.
    fn files_told(&mut self, now: u64) -> Result<()> {
        let told = self.worker.as_ref().map(filework::Worker::events).unwrap_or_default();
        let mut worked = false;
        for ev in told {
            match ev {
                filework::Event::Progress(p) => self.app.file_progress((p.bytes, p.total_bytes), (p.entries, p.total_entries)),
                filework::Event::Relabeling(_) => unreachable!("work on files gives no labels"),
                filework::Event::Ended(end) => {
                    self.app.file_job_ended(job_end(end), now);
                    worked = true;
                }
            }
        }
        if worked {
            self.worker = None;
            let folder = self.app.state.files.path.clone();
            list(&mut self.app, folder)?;
        }
        Ok(())
    }

    /// What giving the data partition's files their labels told.
    fn relabel_told(&mut self, now: u64) {
        let told = self.relabeler.as_ref().map(filework::Worker::events).unwrap_or_default();
        let mut relabeled = false;
        for ev in told {
            match ev {
                filework::Event::Relabeling(p) => self.app.relabel_progress(p.checked, p.total, p.changed),
                filework::Event::Progress(_) => unreachable!("relabeling moves no bytes"),
                filework::Event::Ended(end) => {
                    self.app.relabel_ended(job_end(end), now);
                    relabeled = true;
                }
            }
        }
        if relabeled {
            self.relabeler = None;
        }
    }

    /// What the work on whole partitions told.
    fn parts_told(&mut self, now: u64) -> Result<()> {
        let told = self.part_worker.as_ref().map(partwork::Worker::events).unwrap_or_default();
        let mut parted = false;
        for ev in told {
            match ev {
                partwork::Event::Listed(names) => self.app.part_listed(names),
                partwork::Event::At(index) => self.app.part_at(index),
                partwork::Event::Ended(index, item, said) => {
                    skyward_sys::kmsg(&format!("partition work: item {index} ended as {item:?}"))?;
                    self.app.part_ended(index, item_end(item), &said);
                }
                partwork::Event::Done(done) => {
                    skyward_sys::kmsg(&format!("partition work ended: {done:?}"))?;
                    let work = self.app.state.part_work.as_ref().context("partition work shows on its page")?;
                    let whole = done.is_ok() && !work.items.iter().any(|(_, s)| matches!(s, ItemState::Ended(ItemEnd::Failed(_))));
                    let data = work.items.iter().any(|(name, _)| name == DATA_PARTITION);
                    let asked = work.asked;
                    // What the system asked for is done with either way,
                    // and the phone leaves on its own once it went
                    // through every partition.
                    if asked {
                        self.done_with_request()?;
                        if whole {
                            self.leave_at = Some(now + LEAVE_AFTER_MS);
                        }
                    }
                    // Work on the data partition leaves it closed.
                    if data {
                        self.closed.clear();
                    }
                    self.app.part_work_ended(done.map_err(part_stop), now);
                    parted = true;
                }
            }
        }
        // Work on whole partitions may have erased or made afresh the one
        // the settings are kept on.
        if parted {
            self.part_worker = None;
            self.keeper.remade();
        }
        Ok(())
    }

    /// What backing up or restoring told.
    fn backup_told(&mut self, now: u64) {
        let told = self.backuper.as_ref().map(backup::Worker::events).unwrap_or_default();
        let mut backed = false;
        for ev in told {
            match ev {
                backup::Event::Plan(plan) => self.app.backup_plan(plan),
                backup::Event::At { item, done, of, checking } => self.app.backup_at(BackupAt { item, done, of, checking }),
                backup::Event::Ended(end) => {
                    self.app.backup_ended(backup_end(end), now);
                    backed = true;
                }
            }
        }
        if backed {
            self.backuper = None;
        }
    }

    /// What the merge followed told.
    fn merge_told(&mut self, now: u64) -> Result<()> {
        let Some(m) = &self.merger else { return Ok(()) };
        let slot = self.info.slot.context("only an A/B phone merges an update")?;
        let mut merged = false;
        for ev in m.events() {
            match ev {
                merge::Event::Looked(look) => {
                    eprintln!("merge {look:?}");
                    if matches!(look, Merge::Done | Merge::NeedsReboot) {
                        merged = true;
                    }
                    self.app.set_update(match look {
                        Merge::Going(done) => Standing::Merging(done),
                        Merge::Done | Merge::NeedsReboot => Standing::Merged,
                        Merge::Failed(code) => Standing::Failed(code),
                        Merge::Cancelled | Merge::Idle(_) => skyward_vab::standing(slot)?,
                    });
                }
                merge::Event::Failed(why) => {
                    skyward_sys::kmsg(&format!("the update did not merge: {why}"))?;
                    self.app.report(&skyward_ui::fmt::merge_failed(self.app.state.lang, &why), now);
                    self.app.set_update(skyward_vab::standing(slot)?);
                }
            }
        }
        // Merged or not, the phone's readings say where the update
        // stands now.
        if m.ended() {
            self.merger = None;
            self.read_at = Instant::now();
            read_details(self.cfg, &mut self.info, &mut self.unread.details, &mut self.app)?;
            self.app.refresh();
            if std::mem::take(&mut self.merge_leaves) {
                // A merge that did not finish leaves the new slot unable to
                // start; the phone stays here rather than restart into it,
                // even where a root write of the same install is still to
                // end.
                if merged {
                    self.leave_when_ready(now);
                } else {
                    self.auto_root_leaves = false;
                    self.erase_leaves = false;
                    skyward_sys::kmsg("the update is not merged, so the phone stays in the recovery")?;
                }
            }
        }
        Ok(())
    }

    /// What the work on the two systems told.
    fn systems_told(&mut self, now: u64) -> Result<()> {
        let Some(worker) = &mut self.systems_worker else { return Ok(()) };
        for ev in worker.events() {
            let lang = self.app.state.lang;
            match ev {
                systems::Event::Resumed(to) => {
                    skyward_sys::kmsg(&format!("a switch cut off before is finished, and the {to:?} system starts next"))?;
                    self.app.report(skyward_ui::fmt::switch_resumed(lang), now);
                }
                systems::Event::NotResumed(why) => {
                    skyward_sys::kmsg(&format!("a switch cut off before is not finished: {why}"))?;
                    self.app.report(&skyward_ui::fmt::switch_unfinished(lang, &why), now);
                }
                systems::Event::Switched(to) => {
                    skyward_sys::kmsg(&format!("the {to:?} system starts next"))?;
                    // A switch the system asked for is done with.
                    if self.switch_asked {
                        self.done_with_request()?;
                    }
                    self.switch_asked = false;
                    self.switched = true;
                    power(Target::System)?;
                }
                systems::Event::Failed(why) => {
                    skyward_sys::kmsg(&format!("work on the systems failed: {why}"))?;
                    if self.switch_asked {
                        self.done_with_request()?;
                    }
                    self.switch_asked = false;
                    self.app.systems_work_failed(&why, now);
                }
                // The page stays as it is while the phone restarts.
                systems::Event::Read(read) => {
                    if !self.switched {
                        self.app.set_systems(read);
                    }
                }
            }
        }
        Ok(())
    }

    /// What the WLAN told; its page scans again now and then while it
    /// shows, as the stock settings do.
    fn wlan_told(&mut self) -> Result<()> {
        if let Some((told, traffic)) = self.wlan.as_ref().map(wlan::Worker::told) {
            if let Some(w) = told {
                self.app.set_wlan(w);
            }
            if let Some(t) = traffic {
                self.app.set_traffic(t);
            }
        }
        let wlan_on = self.app.state.wlan.as_ref().is_some_and(|w| w.power == WlanPower::On);
        if self.app.screen() == Screen::Wlan && wlan_on && self.scanned_at.elapsed() >= SCAN_EVERY {
            self.scanned_at = Instant::now();
            wlan_worker(&self.wlan)?.send(wlan::Command::Scan);
        }
        Ok(())
    }

    /// Settings changed go into their file a moment after the last change,
    /// while nothing else has /metadata: not in fastboot, whose fastbootd
    /// may, nor while an install, a merge, erasing, a backup or work on
    /// whole partitions is under way.
    fn keep_settings(&mut self, now: u64) -> Result<()> {
        let metadata_busy = self.fastboot
            || self.installer.is_some()
            || self.merger.is_some()
            || self.eraser.is_some()
            || self.backuper.is_some()
            || self.part_worker.is_some()
            || self.systems_worker.as_ref().is_some_and(systems::Worker::busy);
        if !metadata_busy
            && let Some(due) = self.keeper.due(self.app.settings(), now)
        {
            match settings::write(&due) {
                Ok(()) => {
                    skyward_sys::kmsg("the settings are kept")?;
                    self.keeper.written(due);
                }
                Err(e) => {
                    skyward_sys::kmsg(&format!("the settings were not kept: {e:#}"))?;
                    self.keeper.failed();
                }
            }
        }
        Ok(())
    }

    /// What asking the update server, and downloading the system's full
    /// package, told.
    fn updates_told(&mut self, now: u64) -> Result<()> {
        let told = self.checker.as_ref().map(updates::Worker::events).unwrap_or_default();
        let mut checked = false;
        for ev in told {
            let updates::Event::Checked(answer) = ev else { unreachable!("asking the server downloads nothing") };
            let have = match &answer {
                Ok(Some(release)) => have(&self.app, release),
                _ => Have::Nothing,
            };
            self.app.update_checked(answer, have);
            checked = true;
        }
        if checked {
            self.checker = None;
        }
        let told = self.downloader.as_ref().map(updates::Worker::events).unwrap_or_default();
        let mut fetched = false;
        for ev in told {
            match ev {
                updates::Event::Progress(progress, rate, _from) => self.app.download_progress(progress, rate),
                updates::Event::Ended(end) => {
                    let release = self.app.state.newest().context("a download is of the newest system")?.clone();
                    let end = match end {
                        updates::End::Downloaded => DownloadEnd::Downloaded,
                        updates::End::Stopped => DownloadEnd::Stopped,
                        updates::End::Failed(why) => DownloadEnd::Failed(why),
                        updates::End::Updated(_) | updates::End::NotWritten(_) | updates::End::WriteFailed(..) => {
                            unreachable!("a system's full package is only downloaded")
                        }
                    };
                    skyward_sys::kmsg(&format!("downloading {} ended: {end:?}", release.name))?;
                    let have = have(&self.app, &release);
                    self.app.download_ended(end, have, now);
                    fetched = true;
                }
                updates::Event::Checked(_) | updates::Event::SkywardChecked(_) | updates::Event::Writing { .. } => {
                    unreachable!("a download asks nothing of its own, and writes nothing")
                }
            }
        }
        if fetched {
            self.downloader = None;
        }
        Ok(())
    }

    /// What asking GitHub for Skyward's newest release, and updating to it,
    /// told.
    fn skyward_told(&mut self, now: u64) -> Result<()> {
        let told = self.skyward_checker.as_ref().map(updates::Worker::events).unwrap_or_default();
        let mut asked = false;
        for ev in told {
            let updates::Event::SkywardChecked(answer) = ev else { unreachable!("asking GitHub downloads nothing") };
            skyward_sys::kmsg(&format!("GitHub told of Skyward's newest release: {answer:?}"))?;
            self.app.skyward_checked(answer);
            asked = true;
        }
        if asked {
            self.skyward_checker = None;
        }
        let told = self.skyward_updater.as_ref().map(updates::Worker::events).unwrap_or_default();
        let mut updated = false;
        for ev in told {
            match ev {
                updates::Event::Progress(progress, rate, from) => self.app.skyward_progress(SkywardStage::Download(progress), rate, &from),
                updates::Event::Writing { done, total } => self.app.skyward_progress(SkywardStage::Write { done, total }, 0, ""),
                updates::Event::Ended(end) => {
                    let end = match end {
                        updates::End::Updated(slots) => SkywardEnd::Updated(slots),
                        updates::End::Stopped => SkywardEnd::Stopped,
                        updates::End::Failed(why) => SkywardEnd::Download(why),
                        updates::End::NotWritten(why) => SkywardEnd::NotWritten(why),
                        updates::End::WriteFailed(slots, why) => SkywardEnd::WriteFailed(slots, why),
                        updates::End::Downloaded => unreachable!("Skyward's build is written once it is downloaded"),
                    };
                    skyward_sys::kmsg(&format!("updating Skyward ended: {end:?}"))?;
                    self.app.skyward_ended(end, now);
                    updated = true;
                }
                updates::Event::Checked(_) | updates::Event::SkywardChecked(_) => unreachable!("an update asks nothing of its own"),
            }
        }
        if updated {
            self.skyward_updater = None;
        }
        Ok(())
    }

    /// The password the lock screen keeps, once it has opened what it was
    /// typed for; and the kept one tried on the users a start still finds
    /// closed, so the starts that follow ask for nothing.
    fn remember_told(&mut self) -> Result<()> {
        if self.app.state.remember_password
            && let Some(code) = self.pending_code.take()
        {
            credential::write(&code)?;
            skyward_sys::kmsg("the lock screen's password is kept for the starts that follow")?;
        }
        let Data::Locked { user, .. } = self.app.state.data else { return Ok(()) };
        if !self.app.state.remember_password || self.remember_tried {
            return Ok(());
        }
        self.remember_tried = true;
        let Some(code) = credential::read()? else { return Ok(()) };
        skyward_sys::kmsg("the password the lock screen kept is used to open the data partition")?;
        self.decryptor = Some(Decryptor::start(decrypt::Job::Unlock { closed: self.closed.clone(), user, credential: code })?);
        Ok(())
    }

    /// How opening the data partition, or a user's own files in it, ended.
    fn decrypt_told(&mut self, now: u64) -> Result<()> {
        let Some(ended) = self.decryptor.as_ref().and_then(Decryptor::ended) else { return Ok(()) };
        self.decryptor = None;
        match ended {
            decrypt::Ended::Opened(Ok(opening)) => {
                if let Some(mounted) = &opening.mounted {
                    log_mounted(mounted)?;
                }
                self.closed = opening.closed;
                show_closed(&mut self.app, &self.closed, now)?;
                follow_system_zone(&mut self.app, kept_time_zone()?.as_deref(), &self.info)?;
                follow_system_dark(&mut self.app)?;
            }
            decrypt::Ended::Opened(Err(why)) => {
                skyward_sys::kmsg(&format!("the data partition stays closed: {why}"))?;
                // The update the system asked for cannot be read, and
                // is done with.
                if self.pending.take().is_some() {
                    let failed = skyward_install::Outcome::Failed(skyward_install::Failure::Unreadable(why.clone()));
                    self.app.install(skyward_install::Event::Finished(failed), now);
                    self.done_with_request()?;
                }
                self.app.data_failed(why);
            }
            decrypt::Ended::Unlocked { still: Ok(still), .. } => {
                self.closed = still;
                show_closed(&mut self.app, &self.closed, now)?;
            }
            decrypt::Ended::Unlocked { user, still: Err(decrypt::NotOpened::Refused { how, at }) } => {
                skyward_sys::kmsg(&format!("what was entered did not open the files of user {user}: {how}"))?;
                let why = match how {
                    Refused::Wrong => NotUnlocked::Wrong,
                    Refused::HoldingOff(None) => NotUnlocked::HeldOff(None),
                    // The wait runs from the hardware's answer, and is kept
                    // for a recovery service started again to find.
                    Refused::HoldingOff(Some(wait)) => {
                        let until = at + wait.as_millis() as u64;
                        decrypt::hold_off(user, until)?;
                        NotUnlocked::HeldOff(Some(until.saturating_sub(decrypt::boottime_ms())))
                    }
                };
                // A password that did not open the files is not kept.
                if self.pending_code.is_none() && self.app.state.remember_password {
                    credential::clear()?;
                }
                self.pending_code = None;
                self.app.unlock_failed(why, now);
            }
            decrypt::Ended::Unlocked { user, still: Err(decrypt::NotOpened::Failed(why)) } => {
                skyward_sys::kmsg(&format!("what was entered did not open the files of user {user}: {why}"))?;
                self.app.unlock_failed(NotUnlocked::Failed(why), now);
            }
        }
        self.remember_told()?;
        // Screenshots taken while internal storage was closed go into
        // the gallery's once it opens.
        if self.app.state.place_open(Place::Storage)
            && let Err(e) = keep_held_screenshots()
        {
            let why = format!("{e:#}");
            skyward_sys::kmsg(&format!("the screenshots held did not go into the gallery's: {why}"))?;
            self.app.screenshots_not_kept(&why, now);
        }
        // The update the system asked for starts once what holds it is
        // open; until the user whose own files hold it unlocks them,
        // its page says to.
        if let Some(wanted) = self.pending.take() {
            match wanted.needs {
                Needs::User(user) if self.closed.iter().any(|c| c.user == user) => {
                    self.app.asked_locked(user, now);
                    self.pending = Some(wanted);
                }
                _ => self.installer = Some(install_asked(self.programs, &self.app, wanted)?),
            }
        }
        Ok(())
    }

    /// What the terminal's shell wrote, and its end.
    fn shell_told(&mut self) -> Result<()> {
        let Some(sh) = &mut self.shell else { return Ok(()) };
        let wrote = sh.read()?;
        if !wrote.is_empty() {
            self.app.term_output(&wrote);
        }
        if let Some(status) = sh.ended()? {
            // What it wrote last shows before its end does.
            let last = sh.read()?;
            if !last.is_empty() {
                self.app.term_output(&last);
            }
            self.app.term_ended(pty::how(status));
            self.shell = None;
        }
        Ok(())
    }

    /// Internal storage goes to the computer while it is open, and no
    /// erasing or installing could take it away. File transfer that does
    /// not follow, or whose service ended, stops, and the page says why.
    fn offer_storage(&mut self, now: u64) -> Result<()> {
        let kept = match &mut self.transfer {
            Some(t) if !t.service.running() => Err(anyhow!("the file transfer service ended")),
            Some(t) => {
                let offer = self.app.state.data.storage_open() && self.eraser.is_none() && self.installer.is_none();
                t.offer(offer, self.app.state.lang).and_then(|()| {
                    if &t.zone != self.app.state.zone() {
                        t.zone = self.app.state.zone().clone();
                        t.service.set_zone(t.zone.clone())?;
                    }
                    Ok(())
                })
            }
            None => Ok(()),
        };
        if let Err(e) = kept {
            // An ended service's own error says more than its ending does.
            let why = match self.transfer.take().expect("only file transfer that runs fails").stop(!self.fastboot && !self.sideloading) {
                Err(cause) => cause,
                Ok(()) => e,
            };
            skyward_sys::kmsg(&format!("file transfer stops: {why:#}"))?;
            self.app.file_transfer_failed(false, &skyward_ui::fmt::transfer_stopped(self.app.state.lang, &format!("{why:#}")), now);
        }
        Ok(())
    }
}

/// What comes in to the pages, and what they ask for in answer.
impl Pages<'_> {
    /// Hand the pages what came in since the last turn: the first page
    /// showing, a USB drive plugged in or pulled out, what programs asked on
    /// the recovery socket, each answered as the recovery stands when its
    /// Two taps on the dark panel light it again, where the configuration
    /// asks for it: the first is kept, and the second, inside the window a
    /// double tap is made in, wakes the screen as the power key does. Every
    /// touch while it is dark is taken here, so none reaches a page the
    /// panel is not showing.
    fn double_tap(&mut self, touch: Touch, now: u64) -> Option<Vec<Effect>> {
        if !self.app.state.double_tap || self.app.display_on() {
            // While the panel is lit, or coming back, a touch is the page's.
            if self.app.display_on() {
                self.last_tap = None;
            }
            return None;
        }
        Some(match touch {
            Touch::Down(_, _) => match self.last_tap {
                Some(previous) if now.saturating_sub(previous) <= DOUBLE_TAP_MS => {
                    self.last_tap = None;
                    self.app.key(Key::Power, now)
                }
                _ => {
                    self.last_tap = Some(now);
                    Vec::new()
                }
            },
            Touch::Move(_, _) | Touch::Up => Vec::new(),
        })
    }

    /// Start the sheet from the status bar pull. Gives whether this touch
    /// was the pull's.
    fn sheet_down(&mut self, y: f32, now: u64) -> bool {
        let m = self.app.theme().m;
        if self.sheet.is_some() || y >= m.dp(48.0) {
            return false;
        }
        self.app.activity(now);
        let closing = self.app.screen() == Screen::Control;
        self.sheet = Some(Sheet { start_y: y, offset: 0.0, closing });
        if !closing {
            // The panel comes down with the finger, the app's own
            // compose drawing it; the app is on the control center
            // from the first frame, over the page it hides.
            self.app.open_over(Screen::Control);
            self.app.reveal_control(0.0);
        }
        self.app.refresh();
        true
    }

    fn sheet_move(&mut self, y: f32, now: u64) -> bool {
        let m = self.app.theme().m;
        let Some(sheet) = self.sheet.as_mut() else { return false };
        let closing = sheet.closing;
        let travel = if closing { sheet.start_y - y } else { y - sheet.start_y };
        sheet.offset = travel.clamp(0.0, m.h as f32);
        // The panel's foot is at the finger, not a touch's travel
        // into the status bar: the page shows below the finger
        // and not a row higher.
        self.app.reveal_control(y);
        self.app.activity(now);
        true
    }

    fn sheet_up(&mut self, now: u64) -> bool {
        let m = self.app.theme().m;
        let Some(sheet) = self.sheet.take() else { return false };
        let offset = sheet.offset;
        if sheet.closing {
            if offset > m.h as f32 * 0.2 {
                self.app.close_over();
            } else {
                self.app.reveal_control(m.h as f32);
            }
        } else if offset > m.h as f32 * 0.15 {
            self.app.reveal_control(m.h as f32);
        } else {
            self.app.close_over();
        }
        self.app.refresh();
        self.app.activity(now);
        true
    }

    /// A touch on the status bar pulls the control center down with the
    /// finger, and lets it go up again where it was let go: the page drawn
    /// under it is the one the pull reveals. Gives whether the touch was the
    /// pull's.
    fn sheet_holds(&mut self, ev: &Event) -> bool {
        // The lock screen is dragged by the sheet's own finger, not this one.
        if self.app.screen() == Screen::Lock {
            return false;
        }
        match ev {
            Event::Touch(Touch::Down(_, y), at) => self.sheet_down(*y, *at),
            Event::Touch(Touch::Move(_, y), at) => self.sheet_move(*y, *at),
            Event::Touch(Touch::Up, at) => self.sheet_up(*at),
            _ => false,
        }
    }

    /// turn comes, and touches and keys. What the pages ask for is done in
    /// the order they ask.
    fn take_in(&mut self, drive_told: Option<Option<UsbDrive>>, now: u64) -> Result<()> {
        let requests = match &self.control {
            Some(c) => c.requests()?,
            None => Vec::new(),
        };
        let incoming = self
            .arriving
            .take()
            .into_iter()
            .chain(drive_told.map(Incoming::Drive))
            .chain(requests.into_iter().map(Incoming::Asked))
            .chain(self.inputs.read()?.into_iter().map(Incoming::Input));
        for came in incoming {
            if let Incoming::Input(ev) = &came
                && self.sheet_holds(ev)
            {
                continue;
            }
            let effects = match came {
                Incoming::Arrived => self.app.arrive(),
                Incoming::Drive(drive) => self.app.set_usb_drive(drive),
                Incoming::Asked(asked) => {
                    skyward_sys::kmsg(&format!("asked on the recovery socket: {asked:?}"))?;
                    answer(asked, self.fastboot)
                }
                Incoming::Input(Event::Wake) => {
                    self.app.gesture_wake(now);
                    Vec::new()
                }
                Incoming::Input(Event::Finger(t, at)) => {
                    // The AERA browser takes the second finger of a pinch
                    // directly while its page and no overlay cover the panel.
                    if self.app.display_on()
                        && self.app.screen() == Screen::BrowserPage
                        && self.browser.is_some()
                        && !self.app.overlay_open(now)
                    {
                        self.app.activity(now);
                        self.browser_finger(t);
                    }
                    Vec::new()
                }
                Incoming::Input(Event::Touch(t, at)) => match self.double_tap(t, now) {
                    Some(effects) => effects,
                    None => self.app.touch(t, &self.fonts, at),
                },
                Incoming::Input(Event::Key(k, true)) => self.app.key(k, now),
                Incoming::Input(Event::Key(k, false)) => self.app.key_up(k, now),
            };
            // What the pages ask for in answer to the work done goes on
            // after it.
            let mut queue = VecDeque::from(effects);
            while let Some(fx) = queue.pop_front() {
                eprintln!("effect {fx:?}");
                queue.extend(self.effect(fx, now)?);
            }
        }
        Ok(())
    }

    /// Do what a page asks for, and give what the pages ask for in answer
    /// to it.
    /// Do what a page asks for, and give what the pages ask for in answer
    /// to it.
    fn carry_out(&mut self, effects: Vec<Effect>, now: u64) -> Result<()> {
        let mut queue = VecDeque::from(effects);
        while let Some(fx) = queue.pop_front() {
            eprintln!("effect {fx:?}");
            queue.extend(self.effect(fx, now)?);
        }
        Ok(())
    }

    fn effect(&mut self, fx: Effect, now: u64) -> Result<Vec<Effect>> {
        let cfg = self.cfg;
        match fx {
            // Leaving is the user's answer to whatever the request
            // still kept in misc asked.
            Effect::Reboot(target) => {
                self.done_with_request()?;
                power(target)?
            }
            Effect::Dismiss => self.done_with_request()?,
            Effect::FactoryReset { keep, systems } => self.reset(keep, systems, now)?,
            Effect::Wipe(chosen) => self.wipe(chosen, now)?,
            Effect::MeasureWipe => self.measure_wipe()?,
            Effect::Install => self.installer.as_ref().context("no installer holds an update")?.install(),
            Effect::StartShell(folder) => self.start_shell(&folder, now)?,
            // A shell that will not take keys is the page's to report; the
            // recovery carries on.
            Effect::TermInput(bytes) => {
                let sh = self.shell.as_mut().context("keys went to a shell that has ended")?;
                if let Err(e) = sh.write(&bytes) {
                    self.app.report(&format!("{e:#}"), now);
                }
            }
            Effect::ShellTo(folder) => self.shell_to(&folder, now)?,
            Effect::Haptic => self.motor_effect(HapticScene::Click)?,
            Effect::Ticks => self.motor_effect(HapticScene::ScreenOff)?,
            Effect::HapticScene(scene) => self.motor_effect(scene)?,
            // The panel shows the last frame drawn, which is what is
            // saved; one that cannot be is the page's to report.
            Effect::Screenshot { storage } => {
                let t0 = Instant::now();
                // A page that changed for the picture, such as the control
                // center going away as its tile took it, is drawn before it
                // is saved; otherwise the picture would be of the page that
                // was on the panel a moment ago.
                if self.app.take_dirty() {
                    self.app.compose(&mut self.screen, &self.fonts, &self.info, &self.shown_clock, now);
                }
                let saved = save_screenshot(&self.screen, storage, self.app.state.zone()).map_err(|e| format!("{e:#}"));
                eprintln!("screenshot {saved:?} in {} ms", t0.elapsed().as_millis());
                self.app.screenshot_saved(saved, now);
            }
            Effect::Sideload => {
                if self.may_install(now)? {
                    self.installer = Some(Installer::start(detach(self.programs.to_vec()), install_options(&self.app))?);
                    self.sideloading = true;
                }
            }
            Effect::InstallFile(place, path) => {
                if self.may_install(now)? {
                    self.installer = Some(Installer::open(in_place(place, &path), detach(self.programs.to_vec()), install_options(&self.app))?);
                }
            }
            Effect::InstallPath(path) => {
                if self.may_install(now)? {
                    self.installer = Some(Installer::open(PathBuf::from(path), detach(self.programs.to_vec()), install_options(&self.app))?);
                }
            }
            Effect::Flash { partition, place, pick } => {
                let slot = skyward_vab::current_slot()?.context("not an A/B phone")?;
                self.installer.as_ref().context("no installer holds an image")?.flash(partition, pick.slots(place, slot));
            }
            Effect::Cancel => self.cancel_install(now)?,
            Effect::ReadMounts => self.app.set_mounts(self.mounts()),
            Effect::ReadSlots => self.app.set_boot_slots(read_slots()),
            Effect::SetSlot(slot) => self.app.slot_switched(set_slot(slot), now),
            Effect::ReadSystems => self.systems()?.send(systems::Task::Read),
            Effect::ReadLogSources => {
                let system = std::path::Path::new("/dev/socket/logdw").exists();
                let kept = std::fs::read_dir("/sys/fs/pstore")
                    .map(|d| {
                        d.filter_map(|e| e.ok())
                            .filter(|e| e.file_name().to_string_lossy().starts_with("dmesg"))
                            .count()
                    })
                    .unwrap_or(0);
                self.app.log_sources_read(LogSources { system, kept });
            }
            // An install still under way may yet write the boot
            // partitions; a switch waits for it.
            Effect::SwitchSystem(to) => {
                if self.installer.is_some() {
                    self.app.systems_work_failed(self.app.state.lang.pick(INSTALL_UNFINISHED), now);
                } else {
                    skyward_sys::kmsg(&format!("switching to the {to:?} system, as the systems page asked"))?;
                    self.systems()?.send(systems::Task::Switch(to));
                }
            }
            Effect::RemoveSystem => {
                if self.installer.is_some() {
                    self.app.systems_work_failed(self.app.state.lang.pick(INSTALL_UNFINISHED), now);
                } else {
                    skyward_sys::kmsg("removing the second system, as the systems page asked")?;
                    self.systems()?.send(systems::Task::Remove);
                }
            }
            Effect::InstallSystem { size } => self.installer.as_ref().context("no installer holds a system")?.install_system(size),
            // The decrypt page shows meanwhile that the work is
            // under way, and takes nothing more until it is done.
            Effect::OpenData => {
                ensure!(self.decryptor.is_none(), "the data partition is being opened already");
                self.decryptor = Some(Decryptor::start(decrypt::Job::Open)?);
            }
            Effect::Unlock { user, code } => {
                ensure!(self.decryptor.is_none(), "the data partition is being opened already");
                self.pending_code = Some(code.as_bytes().to_vec());
                let job = decrypt::Job::Unlock { closed: self.closed.clone(), user, credential: code.into_bytes() };
                self.decryptor = Some(Decryptor::start(job)?);
            }
            Effect::ReadApps { system } => {
                self.app_reads.push_back(system);
                self.start_app_read()?;
            }
            Effect::ExportApk { dir, package } => {
                let result = apps::export_apk(&dir, &package).map(|path| path.display().to_string()).map_err(|e| format!("{e:#}"));
                self.app.app_exported(result, now);
            }
            Effect::RemoveApp { dir, package } => {
                let result = apps::remove_app(&package, &dir).map_err(|e| format!("{e:#}"));
                let removed = result.is_ok();
                self.app.app_removed(result, now);
                if removed {
                    self.app_reads.push_back(false);
                    self.start_app_read()?;
                }
            }
            Effect::ToggleApp { package, disable } => {
                let result = crate::appstate::queue(&package, disable).map_err(|e| format!("{e:#}"));
                self.app.app_toggled(result, now);
            }
            Effect::RecordStart => match self.start_recording() {
                Ok((rec, name, spec)) => {
                    self.recorder = Some(rec);
                    self.app.record_started(name, spec, now);
                    skyward_sys::kmsg("record: started")?;
                }
                Err(e) => self.app.record_failed(&format!("{e:#}"), now),
            },
            Effect::RecordPause(paused) => {
                if let Some(rec) = &self.recorder {
                    rec.set_paused(paused);
                }
                skyward_sys::kmsg(match paused {
                    true => "record: paused",
                    false => "record: carried on",
                })?;
            }
            Effect::RecordStop => {
                if let Some(rec) = self.recorder.take() {
                    match rec.finish() {
                        Ok(done) => {
                            let name = done.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                            let secs = (done.millis + 500) / 1000;
                            skyward_sys::kmsg(&format!("record: stopped after {} frames, {} bytes in {}", done.frames, done.bytes, done.path.display()))?;
                            self.app.record_stopped(name, secs, now);
                        }
                        Err(e) => self.app.record_failed(&format!("{e:#}"), now),
                    }
                }
            }
            Effect::ReadImages => {
                let copies = partition::images()
                    .into_iter()
                    .map(|copy| skyward_ui::app::ImageCopy { partition: copy.partition, path: copy.path, bytes: copy.bytes })
                    .collect();
                self.app.set_images(Ok(copies));
            }
            Effect::RestoreImage { image, partition } => {
                ensure!(self.restorer.is_none(), "an image is being written back already");
                let total = std::fs::metadata(&image).map(|meta| meta.len()).unwrap_or(0);
                self.app.image_restore_began(partition.clone(), image.clone(), total);
                match partition::Restorer::start(std::path::PathBuf::from(&image), partition) {
                    Ok(restorer) => self.restorer = Some(restorer),
                    Err(e) => self.app.image_restore_ended(Err(format!("{e:#}"))),
                }
            }
            Effect::DeleteImage { path } => {
                let result = std::fs::remove_file(&path).map_err(|e| format!("{e:#}"));
                self.app.image_deleted(result, now);
            }
            Effect::StopRestore => {
                if let Some(restorer) = self.restorer.as_ref() {
                    restorer.stop();
                }
            }
            Effect::FetchUrl(url) => {
                ensure!(self.fetcher.is_none(), "a file is being downloaded already");
                let path = std::path::PathBuf::from(format!("/data/media/0/Download/{}", fetch::name_of(&url)));
                match fetch::Worker::start(url, path, self.servers.clone()) {
                    Ok(worker) => {
                        self.fetcher = Some(worker);
                        self.app.fetch_started();
                    }
                    Err(e) => self.app.fetch_ended(Err(format!("{e:#}"))),
                }
            }
            Effect::StopFetch => {
                if let Some(worker) = self.fetcher.as_ref() {
                    worker.stop();
                }
            }
            Effect::ServeFiles { on, root } => {
                // Letting the old server go closes its port before another
                // is opened on it.
                self.files = None;
                if on {
                    let root = if root.trim().is_empty() { "/data/media/0".to_string() } else { root };
                    match fileserve::Server::start(std::path::PathBuf::from(&root)) {
                        Ok(server) => {
                            let at = match self.app.state.wlan.as_ref().and_then(|w| w.joined.as_ref()).map(|j| &j.stage) {
                                Some(Joining::Connected(link)) => format!("http://{}:{}", link.address, fileserve::PORT),
                                _ => format!("http://<phone>:{}", fileserve::PORT),
                            };
                            self.files = Some(server);
                            self.app.serve_started(root, at);
                        }
                        Err(e) => self.app.serve_failed(format!("{e:#}")),
                    }
                } else {
                    self.app.serve_stopped();
                }
            }
            Effect::ReadWallpaper => {
                let dir = self.app.state.wallpaper_dir.trim().to_string();
                let (files, note) = wallpaper_folder(&dir);
                self.app.set_wallpaper_files(files, note);
            }
            Effect::Cellular(on) => self.cellular_switch(on, now)?,
            Effect::CellularData => self.cellular_data(now)?,
            Effect::CellularSim { sim, on } => self.cellular_sim(sim, on)?,
            Effect::WlanSettings { auto_join, remember } => {
                wlan_worker(&self.wlan)?.send(wlan::Command::Settings { auto_join, remember });
            }
            Effect::WlanStatic { address, mask, gateway, dns } => {
                wlan_worker(&self.wlan)?.send(wlan::Command::Static(wlan::Static { address, mask, gateway, dns }));
            }
            Effect::WlanDhcp => {
                wlan_worker(&self.wlan)?.send(wlan::Command::Dhcp);
            }
            Effect::ForgetPassword => {
                credential::clear()?;
                skyward_sys::kmsg("the password the lock screen kept is taken away")?;
            }
            Effect::ReadDir(folder) => list(&mut self.app, folder)?,
            Effect::ReadPlace(place, folder) => list_place(&mut self.app, place, folder)?,
            Effect::ReadKoPlace(place, folder) => list_ko_place(&mut self.app, place, folder)?,
            Effect::ReadKernelSu => self.app.set_kernel_su(root::status(&self.info)),
            Effect::InstallKernelSu { kmi, module } => {
                ensure!(self.root_worker.is_none(), "KernelSU is being written already");
                ensure!(self.magisk_worker.is_none(), "Magisk is being written already");
                ensure!(self.installer.is_none(), "an installer is running already");
                ensure!(self.systems_worker.as_ref().is_none_or(|w| !systems::Worker::busy(w)), "the second system is being written");
                skyward_sys::kmsg(&format!("writing KernelSU {kmi} into the current slot"))?;
                self.root_worker = Some(root::Worker::start(root::Task::InstallKernelSu { kmi, slot: None, module })?);
            }
            Effect::InstallKernelSuLatest { kmi, module, channel } => {
                ensure!(self.root_worker.is_none(), "KernelSU is being written already");
                ensure!(self.magisk_worker.is_none(), "Magisk is being written already");
                ensure!(self.installer.is_none(), "an installer is running already");
                ensure!(self.systems_worker.as_ref().is_none_or(|w| !systems::Worker::busy(w)), "the second system is being written");
                skyward_sys::kmsg(&format!("fetching and writing the latest KernelSU {kmi} into the current slot"))?;
                let servers = self.servers.clone();
                self.root_worker = Some(root::Worker::start(root::Task::InstallKernelSuLatest { kmi, slot: None, servers, module, channel })?);
            }
            Effect::InstallKernelSuLatestOn { kmi, module, channel, slot } => {
                ensure!(self.root_worker.is_none(), "KernelSU is being written already");
                ensure!(self.magisk_worker.is_none(), "Magisk is being written already");
                ensure!(self.installer.is_none(), "an installer is running already");
                ensure!(self.systems_worker.as_ref().is_none_or(|w| !systems::Worker::busy(w)), "the second system is being written");
                skyward_sys::kmsg(&format!("fetching and writing the latest root provider {kmi} into slot {:?}", slot))?;
                let servers = self.servers.clone();
                self.root_worker = Some(root::Worker::start(root::Task::InstallKernelSuLatest { kmi, slot, servers, module, channel })?);
            }
            Effect::CheckRootUpdates { channel } => {
                self.root_checker = Some(root::Checker::start(self.servers.clone(), channel)?);
            }
            Effect::RestoreKernelSu => {
                ensure!(self.root_worker.is_none(), "KernelSU is being written already");
                ensure!(self.magisk_worker.is_none(), "Magisk is being written already");
                ensure!(self.installer.is_none(), "an installer is running already");
                ensure!(self.systems_worker.as_ref().is_none_or(|w| !systems::Worker::busy(w)), "the second system is being written");
                skyward_sys::kmsg("restoring the stock boot image KernelSU replaced")?;
                self.root_worker = Some(root::Worker::start(root::Task::RestoreKernelSu)?);
            }
            Effect::ReadMagisk => self.app.set_magisk(root::magisk_status(&self.info)),
            Effect::InstallMagisk => {
                ensure!(self.magisk_worker.is_none(), "Magisk is being written already");
                ensure!(self.root_worker.is_none(), "KernelSU is being written already");
                ensure!(self.installer.is_none(), "an installer is running already");
                ensure!(self.systems_worker.as_ref().is_none_or(|w| !systems::Worker::busy(w)), "the second system is being written");
                skyward_sys::kmsg("writing Magisk into the current slot")?;
                self.magisk_worker = Some(root::Worker::start(root::Task::InstallMagisk { slot: None })?);
            }
            Effect::RestoreMagisk => {
                ensure!(self.magisk_worker.is_none(), "Magisk is being written already");
                ensure!(self.root_worker.is_none(), "KernelSU is being written already");
                ensure!(self.installer.is_none(), "an installer is running already");
                ensure!(self.systems_worker.as_ref().is_none_or(|w| !systems::Worker::busy(w)), "the second system is being written");
                skyward_sys::kmsg("restoring the stock boot image Magisk replaced")?;
                self.magisk_worker = Some(root::Worker::start(root::Task::RestoreMagisk)?);
            }
            Effect::ReadLsp => match Self::read_lsp() {
                Ok(modules) => self.app.lsp_read(modules),
                Err(e) => {
                    skyward_sys::kmsg(&format!("the modules LSPosed loads were not read: {e:#}"))?;
                    self.app.lsp_failed(format!("{e:#}"));
                }
            },
            Effect::LspEnable { package, enabled } => match Self::write_lsp(&package, enabled) {
                Ok(()) => {
                    skyward_sys::kmsg(&format!("the LSPosed module {package} was turned over"))?;
                    self.app.lsp_turned(package, enabled);
                }
                Err(e) => {
                    skyward_sys::kmsg(&format!("the LSPosed module {package} was not turned over: {e:#}"))?;
                    self.app.lsp_toggle_failed(format!("{e:#}"));
                }
            },
            Effect::StartMedia => {
                self.media = None;
                let data_open = self.app.state.data.storage_open();
                match media::Worker::start(data_open, self.servers.clone()) {
                    Ok(worker) => self.media = Some(worker),
                    Err(e) => {
                        let _ = skyward_sys::kmsg(&format!("media player did not start: {e:#}"));
                        self.app.media_failed(format!("{e:#}"));
                    }
                }
            }
            Effect::StopMedia => {
                self.media = None;
            }
            Effect::MediaCommand(cmd) => {
                if let Some(worker) = &self.media {
                    worker.send(cmd);
                }
            }
            Effect::StartBrowser => {
                self.sync_cellular_dns()?;
                self.browser = None;
                self.browser_finger1 = None;
                let data_open = self.app.state.data.storage_open();
                let zoom = self.app.state.browser_zoom_percent;
                match browser::Worker::start(data_open, self.servers.clone(), zoom) {
                    Ok(w) => self.browser = Some(w),
                    Err(e) => {
                        let _ = skyward_sys::kmsg(&format!("browser did not start: {e:#}"));
                        self.app.browser_failed(format!("{e:#}"));
                    }
                }
            }
            Effect::StopBrowser => {
                self.browser = None;
                self.browser_finger1 = None;
            }
            Effect::BrowserCommand(cmd) => {
                if let Some(b) = &self.browser {
                    b.send(cmd);
                }
            }
            Effect::ReadModules => self.app.set_modules(modules::read()),
            Effect::ModuleSwitch { id, on } => {
                ensure!(self.modules_worker.is_none(), "a module is being installed already");
                if let Err(e) = modules::switch(&id, on) {
                    skyward_sys::kmsg(&format!("module {id} is not switched: {e:#}"))?;
                    self.app.report(&format!("{e:#}"), now);
                }
                self.app.set_modules(modules::read());
            }
            Effect::ModuleRemove { id, on } => {
                ensure!(self.modules_worker.is_none(), "a module is being installed already");
                if let Err(e) = modules::remove(&id, on) {
                    skyward_sys::kmsg(&format!("module {id} is not marked: {e:#}"))?;
                    self.app.report(&format!("{e:#}"), now);
                }
                self.app.set_modules(modules::read());
            }
            Effect::ModuleInstall { path } => {
                ensure!(self.modules_worker.is_none(), "a module is being installed already");
                ensure!(self.app.state.data != Data::Closed, "the data partition is not open");
                skyward_sys::kmsg(&format!("installing {path} as a module"))?;
                self.modules_worker = Some(modules::Worker::start(path)?);
            }
            Effect::CheckModuleUpdates => {
                ensure!(self.app.state.data != Data::Closed, "the data partition is not open");
                self.module_checker = Some(modules::Checker::start(self.servers.clone())?);
            }
            Effect::Paste { op, paths, into, clash } => self.paste(op, paths, into, clash, now)?,
            Effect::Delete(paths) => {
                ensure!(self.worker.is_none(), "work on files is under way already");
                let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
                self.worker = Some(filework::Worker::start(filework::Task::Delete { paths: paths.clone() })?);
                self.app.file_job_started(FileTask::Delete { paths: paths.iter().map(|p| p.to_string_lossy().into_owned()).collect() });
            }
            Effect::Compress { paths, into } => {
                ensure!(self.worker.is_none(), "work on files is under way already");
                let paths: Vec<String> = paths;
                let into_path = PathBuf::from(&into);
                self.worker = Some(filework::Worker::start(filework::Task::Compress {
                    paths: paths.iter().map(PathBuf::from).collect(),
                    into: into_path,
                })?);
                self.app.file_job_started(FileTask::Compress { paths, into });
            }
            Effect::StopJob => self.worker.as_ref().context("there is no work on files to stop")?.stop(),
            Effect::Relabel => self.relabel(now)?,
            Effect::StopRelabel => self.relabeler.as_ref().context("there is no relabeling to stop")?.stop(),
            // Partitions that cannot be read are the page's to say.
            Effect::ReadFilesystems => self.app.set_filesystems(read_filesystems().map_err(|e| format!("{e:#}"))),
            Effect::ReadAvb => {
                self.app
                    .avb_read(skyward_install::commands::avbctl::current().map_err(|e| e.to_string()), None);
            }
            Effect::ReadPartitions => self.app.set_partitions(read_partitions().map_err(|e| format!("{e:#}"))),
            Effect::SetAvb { expected, check, disabled } => {
                use skyward_install::commands::avbctl;
                let l = self.app.state.lang;
                let busy = self.installer.is_some() || self.partition_busy();
                if busy {
                    let said = l.among(
                        "其他分区操作尚未结束，暂不能修改 AVB。",
                        "其他分割區操作尚未結束，暫不能變更 AVB。",
                        "Another partition operation is active; AVB cannot be changed yet.",
                    );
                    self.app.avb_read(avbctl::current().map_err(|e| e.to_string()), Some(said.into()));
                    return Ok(Vec::new());
                }
                let (state, notice) = match avbctl::change(&expected, check, disabled) {
                    Ok((state, backup)) => {
                        let said = match backup.to_str() {
                            Some(path) => format!(
                                "{} {path}",
                                l.among(
                                    "已写入并校验，重启后生效。原镜像：",
                                    "已寫入並驗證，重新啟動後生效。原映像檔：",
                                    "Written and verified; effective after the next start. The image as it was:",
                                )
                            ),
                            None => l.among(
                                "已写入并校验，重启后生效。",
                                "已寫入並驗證，重新啟動後生效。",
                                "Written and verified; effective after the next start.",
                            ).to_string(),
                        };
                        (Ok(state), said)
                    }
                    Err(e) => {
                        let said = format!(
                            "{}: {e}",
                            l.among(
                                "修改失败，请核对当前状态",
                                "修改失敗，請核對目前狀態",
                                "The change failed; check the state it is in now",
                            )
                        );
                        (avbctl::current().map_err(|e| e.to_string()), said)
                    }
                };
                self.app.avb_read(state, Some(notice));
            }
            Effect::VbmetaBackup { place } => {
                let said = crate::vbmeta::keep(place, self.app.state.lang);
                self.app.vbmeta_notice(said);
            }
            Effect::VbmetaRestore { place, name } => {
                let l = self.app.state.lang;
                let busy = self.installer.is_some() || self.partition_busy();
                if busy {
                    let said = l.among(
                        "其他分区操作尚未结束，暂不能写回 vbmeta。",
                        "其他分割區操作尚未結束，暫不能寫回 vbmeta。",
                        "Another partition operation is active; vbmeta cannot be written back yet.",
                    );
                    self.app.vbmeta_notice(said.to_string());
                } else {
                    let said = crate::vbmeta::write_back(place, &name, l);
                    self.app.vbmeta_notice(said);
                }
            }
            Effect::FindVbmeta { storage, usb } => {
                self.app.set_vbmeta_copies(crate::vbmeta::find(storage, usb));
            }
            Effect::ExportPartition(name) => {
                ensure!(self.exporter.is_none(), "a partition is being copied out already");
                let path = std::path::PathBuf::from(format!("/sdcard/Skyward/partitions/{name}.img"));
                match partition::Exporter::start(name.clone(), path) {
                    Ok(exporter) => self.exporter = Some(exporter),
                    Err(e) => self.app.part_export_ended(Err(format!("{e:#}"))),
                }
            }
            Effect::StopExport => {
                if let Some(exporter) = &self.exporter {
                    exporter.stop();
                }
            }
            Effect::ScanUsb => self.scan_usb()?,
            Effect::EjectUsb => {
                let at = std::path::Path::new("/mnt/usb");
                match mount::umount(at) {
                    Ok(()) => {
                        self.app.set_usb_drive(None);
                        self.app.say("已弹出 U 盘，可以拔出", now);
                    }
                    Err(e) => self.app.say(&format!("无法弹出 U 盘：{e:#}"), now),
                }
            }
            Effect::Filesystem { name, action } => self.filesystem(&name, action, now)?,
            Effect::Backup { parts, place, compress, verify } => self.back_up(parts, place, compress, verify, now)?,
            Effect::Restore { place, name, parts } => self.restore(place, &name, parts, now)?,
            Effect::FindBackups { storage, usb } => find_backups(&mut self.app, storage, usb, now),
            Effect::NameBackup { folder, name, note } => {
                let done = skyward_backup::Manifest::call(std::path::Path::new(&folder), name.as_deref(), note.as_deref())
                    .map(|_| ())
                    .map_err(|e| format!("{e:#}"));
                return Ok(self.app.backup_named(done, now));
            }
            Effect::DeleteBackup { place, name } => {
                let deleted = delete_backup(place, &backups_in(place).join(&name)).map_err(|e| format!("{e:#}"));
                return Ok(self.app.backup_deleted(deleted, now));
            }
            Effect::StopBackup => self.backuper.as_ref().context("there is no backup or restore to stop")?.stop(),
            Effect::ReadUpdate => {
                let slot = self.info.slot.context("only an A/B phone has an update to merge")?;
                // A merge followed tells where it stands itself.
                if self.merger.is_none() {
                    self.app.set_update(skyward_vab::standing(slot)?);
                }
                // An update in the other slot starts with that slot,
                // which a system's updater may not have set yet.
                self.app.set_boot_slots(read_slots());
            }
            Effect::Merge => {
                ensure!(self.merger.is_none(), "the update is being merged already");
                let slot = self.info.slot.context("only an A/B phone merges an update")?;
                skyward_sys::kmsg("merging the update, as the update page asked")?;
                self.merger = Some(merge::Merger::start(slot, true)?);
            }
            Effect::Torch(on) => torch(on)?,
            Effect::Bluetooth(on) => {
                let worker = self.bluetooth.as_ref().context("the Bluetooth controller worker is not running")?;
                let command = if on {
                    bt::Command::On { target: self.app.state.bluetooth_last.clone() }
                } else {
                    bt::Command::Off
                };
                worker.send(command)?;
            }
            Effect::BluetoothScan => {
                let worker = self.btpair.as_ref().context("the Bluetooth pairing worker is not running")?;
                worker.send(btpair::Command::Scan { target: self.app.state.bluetooth_last.clone() })?;
            }
            Effect::BluetoothRefresh => {
                let worker = self.btpair.as_ref().context("the Bluetooth pairing worker is not running")?;
                worker.send(btpair::Command::Devices)?;
                worker.send(btpair::Command::Status)?;
                self.bt_status_at = Some(Instant::now());
            }
            Effect::BluetoothVolume { percent } => {
                let worker = self.btpair.as_ref().context("the Bluetooth pairing worker is not running")?;
                worker.send(btpair::Command::Volume { percent })?;
            }
            Effect::LocalVolume { percent } => {
                if let Err(e) = std::fs::write(crate::audio_bridge::LOCAL_VOLUME, format!("{percent}\n")) {
                    let _ = skyward_sys::kmsg(&format!("could not write the speaker volume: {e}"));
                }
            }
            Effect::BluetoothMute { muted } => {
                let worker = self.btpair.as_ref().context("the Bluetooth pairing worker is not running")?;
                worker.send(btpair::Command::Mute { muted })?;
            }
            Effect::BluetoothMedia { action } => {
                let worker = self.btpair.as_ref().context("the Bluetooth pairing worker is not running")?;
                let action = match action {
                    BluetoothMediaAction::Play => btpair::MediaAction::Play,
                    BluetoothMediaAction::Pause => btpair::MediaAction::Pause,
                    BluetoothMediaAction::Next => btpair::MediaAction::Next,
                    BluetoothMediaAction::Previous => btpair::MediaAction::Previous,
                };
                worker.send(btpair::Command::Media { action })?;
            }
            Effect::BluetoothPair { address, name } => {
                let worker = self.btpair.as_ref().context("the Bluetooth pairing worker is not running")?;
                worker.send(btpair::Command::Pair { address, name })?;
            }
            Effect::BluetoothPairAnswer { answer } => {
                let worker = self.btpair.as_ref().context("the Bluetooth pairing worker is not running")?;
                worker.send(btpair::Command::PairAnswer { answer })?;
            }
            Effect::ReadBluetoothFiles => {
                let files = received_bluetooth_files().map_err(|e| format!("{e:#}"));
                self.app.set_bluetooth_files(files);
            }
            Effect::BluetoothSend { address, path } => {
                let worker = self.btpair.as_ref().context("the Bluetooth pairing worker is not running")?;
                worker.send(btpair::Command::SendFile { address, path })?;
            }
            Effect::ReadBluetoothContacts { address } => {
                let worker = self.btpair.as_ref().context("the Bluetooth pairing worker is not running")?;
                worker.send(btpair::Command::Contacts { address })?;
            }
            Effect::ReadBluetoothMessages { address } => {
                let worker = self.btpair.as_ref().context("the Bluetooth pairing worker is not running")?;
                worker.send(btpair::Command::Messages { address })?;
            }
            Effect::BluetoothConnect { address, name } => {
                let worker = self.btpair.as_ref().context("the Bluetooth pairing worker is not running")?;
                worker.send(btpair::Command::Device { address, name, action: btpair::DeviceAction::Connect, alias: None })?;
            }
            Effect::BluetoothDisconnect { address, name } => {
                let worker = self.btpair.as_ref().context("the Bluetooth pairing worker is not running")?;
                worker.send(btpair::Command::Device { address, name, action: btpair::DeviceAction::Disconnect, alias: None })?;
            }
            Effect::BluetoothForget { address, name } => {
                let worker = self.btpair.as_ref().context("the Bluetooth pairing worker is not running")?;
                worker.send(btpair::Command::Device { address, name, action: btpair::DeviceAction::Forget, alias: None })?;
            }
            Effect::BluetoothRename { address, name, alias } => {
                let worker = self.btpair.as_ref().context("the Bluetooth pairing worker is not running")?;
                worker.send(btpair::Command::Device { address, name, action: btpair::DeviceAction::Rename, alias: Some(alias) })?;
            }
            Effect::Wlan(on) => wlan_worker(&self.wlan)?.send(if on { wlan::Command::On } else { wlan::Command::Off }),
            Effect::ScanWlan => {
                self.scanned_at = Instant::now();
                wlan_worker(&self.wlan)?.send(wlan::Command::Scan);
            }
            Effect::JoinWlan { ssid, name, security, password } => {
                wlan_worker(&self.wlan)?.send(wlan::Command::Join { ssid, name, security, password: password.0 })
            }
            Effect::JoinSaved(ssid) => wlan_worker(&self.wlan)?.send(wlan::Command::JoinSaved(ssid)),
            Effect::LeaveWlan => wlan_worker(&self.wlan)?.send(wlan::Command::Leave),
            Effect::CheckUpdate => self.check_update()?,
            Effect::Download(release) => self.download(release, now)?,
            Effect::StopDownload => self.downloader.as_ref().context("there is no download to stop")?.stop(),
            Effect::CheckSkyward => {
                ensure!(self.skyward_checker.is_none(), "GitHub is being asked already");
                // Without WLAN, the cellular data call's DNS is the one
                // GitHub has to be asked through.
                self.sync_cellular_dns()?;
                let probe = cfg.wlan.as_ref().context("the phone's WLAN is not brought up")?.probe.clone();
                let repo = cfg
                    .update
                    .as_ref()
                    .and_then(|u| u.skyward.clone())
                    .unwrap_or_else(|| skyward_net::github::DEFAULT_REPO.to_string());
                // A release asset can be named for the phone's product rather
                // than the codename its image is packed for; the Ace 6's are
                // named for ossi.
                let release_name = cfg
                    .device
                    .skyward_name
                    .clone()
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| cfg.device.codename.clone());
                let task = updates::Task::CheckSkyward { probe, codename: release_name, repo };
                self.skyward_checker = Some(updates::Worker::start(task, self.servers.clone())?);
            }
            // The zip goes into the recovery's own folder, which is
            // in memory, before its image goes into the recovery
            // partitions.
            Effect::UpdateSkyward(build) => {
                ensure!(self.skyward_updater.is_none(), "Skyward is being updated already");
                ensure!(self.installer.is_none(), "an installer is running already");
                self.sync_cellular_dns()?;
                skyward_sys::kmsg(&format!("updating Skyward to {}", build.name))?;
                let path = Path::new(skyward_sys::RUN).join(&build.name);
                let task = updates::Task::UpdateSkyward { build, codename: cfg.device.codename.clone(), path };
                self.skyward_updater = Some(updates::Worker::start(task, self.servers.clone())?);
            }
            Effect::StopSkywardUpdate => self.skyward_updater.as_ref().context("Skyward is not being updated")?.stop(),
            // Logs that cannot be saved are the page's to report;
            // the recovery carries on.
            Effect::ExportLogs { recovery, kernel, system, last_start, storage } => {
                let into = match storage {
                    true => Path::new(skyward_crypto::data::SDCARD).join(STORAGE_LOGS),
                    false => PathBuf::from(TMP_LOGS),
                };
                match export_logs(recovery, kernel, system, last_start, &into, self.app.state.zone()) {
                    Ok(folder) => self.app.report(&skyward_ui::fmt::exported(self.app.state.lang, &folder.display().to_string()), now),
                    Err(e) => self.app.report(&skyward_ui::fmt::export_failed(self.app.state.lang, &format!("{e:#}")), now),
                }
            }
            Effect::SetMode { path, mode } => {
                let outcome = skyward_files::set_mode(Path::new(&path), mode).map_err(|e| format!("{e:#}"));
                self.app.mode_set(mode, outcome, now);
            }
            Effect::OpenText(path) => {
                let read = skyward_files::read_up_to(Path::new(&path), skyward_ui::editor::MAX_BYTES).map_err(|e| format!("{e:#}"));
                self.app.text_opened(&self.fonts, path, read, now);
            }
            // The folder is listed again, for the file's new size
            // and time.
            Effect::SaveText { path, bytes } => match skyward_files::replace(Path::new(&path), &bytes) {
                Ok(()) => {
                    self.app.text_saved(Ok(()), now);
                    let folder = self.app.state.files.path.clone();
                    list(&mut self.app, folder)?;
                }
                Err(e) => self.app.text_saved(Err(format!("{e:#}")), now),
            },
            Effect::Rename { path, name } => match skyward_files::rename(Path::new(&path), &name) {
                Ok(_) => {
                    self.app.renamed(Ok(()), now);
                    let folder = self.app.state.files.path.clone();
                    list(&mut self.app, folder)?;
                }
                Err(e) if e.is::<skyward_files::Taken>() => self.app.renamed(Err(RenameRefused::Taken), now),
                Err(e) => self.app.renamed(Err(RenameRefused::Failed(format!("{e:#}"))), now),
            },
            // The new folder is given what the folder it is made in gives
            // its own, and that folder is listed again before the page is
            // told, which finds the new one in the list.
            Effect::MakeFolder { into, name } => {
                let at = Path::new(&into);
                match ownership(at).and_then(|ownership| skyward_files::make_folder(at, &name, ownership)) {
                    Ok(_) => {
                        list(&mut self.app, into)?;
                        self.app.folder_made(Ok(name), now);
                    }
                    Err(e) => self.app.folder_made(Err(folder_refused(&e)), now),
                }
            }
            // So is a new file, which then opens in the editor.
            Effect::MakeFile { into, name } => {
                let at = Path::new(&into);
                match ownership(at).and_then(|ownership| skyward_files::new_file(at, &name, ownership)) {
                    Ok(_) => {
                        list(&mut self.app, into)?;
                        self.app.file_made(&self.fonts, Ok(name), now);
                    }
                    Err(e) => self.app.file_made(&self.fonts, Err(folder_refused(&e)), now),
                }
            }
            // A partition that will not mount, or is in use, is the
            // page's to report; the recovery carries on.
            Effect::Mount(base) => {
                let slot = skyward_vab::current_slot()?.context("not an A/B phone")?;
                if let Err(e) = skyward_vab::mount_one(slot, &base) {
                    self.app.mount_failed(MountFailure { mounting: true, base, detail: format!("{e:#}") });
                }
                self.app.set_mounts(self.mounts());
            }
            Effect::Unmount(base) => {
                let slot = skyward_vab::current_slot()?.context("not an A/B phone")?;
                if let Err(e) = skyward_vab::unmount_one(slot, &base) {
                    self.app.mount_failed(MountFailure { mounting: false, base, detail: format!("{e:#}") });
                }
                self.app.set_mounts(self.mounts());
            }
            Effect::EnterRecovery => self.enter_recovery()?,
            Effect::FileTransfer(on) => self.file_transfer(on, now)?,
            Effect::FastCharge(on) => {
                if let Err(e) = fast_charge::apply(on) {
                    skyward_sys::kmsg(&format!("charging stayed as the maker set it: {e:#}"))?;
                    let said = self.app.state.lang.among("充电电流没有提高：", "充電電流沒有提高：", "Could not raise the charge current: ");
                    self.app.report(&format!("{said}{e:#}"), now);
                }
            }
            Effect::Adb(on) => self.adb(on, now)?,
        }
        Ok(Vec::new())
    }

    /// The second system's work, which only a phone that can hold a second
    /// system has.
    fn systems(&mut self) -> Result<&mut systems::Worker> {
        self.systems_worker.as_mut().context("this phone holds no second system")
    }

    /// Whether an install may start: none runs, and file transfer has let
    /// internal storage go, which the page is told otherwise.
    fn may_install(&mut self, now: u64) -> Result<bool> {
        ensure!(self.installer.is_none(), "an installer is running already");
        withhold(&mut self.transfer, &mut self.app, now)
    }

    /// Carry out the factory reset its page set: with nothing kept, the
    /// data partition is erased whole; with files kept, all else in it is
    /// deleted. A reset that answers the system, which could not start and
    /// still waits in misc, leaves on its own once it is done. Opening the
    /// data partition and erasing it are not to cross; the page says to
    /// wait for the one under way.
    fn reset(&mut self, keep: Keep, systems: bool, now: u64) -> Result<()> {
        ensure!(self.eraser.is_none(), "erasing is under way already");
        if self.decryptor.is_some() {
            self.app.report(self.app.state.lang.pick(DATA_OPENING), now);
            return Ok(());
        }
        if !withhold(&mut self.transfer, &mut self.app, now)? {
            return Ok(());
        }
        self.stop_measuring();
        let asked = self.kept && self.request.work == Work::PromptWipeData;
        self.eraser = Some(match keep {
            Keep::Nothing => factory_reset(&mut self.app, asked && self.request.keep_memtag_mode, asked, None)?,
            Keep::Storage | Keep::Backups => keeping_reset(&mut self.app, keep, systems, asked)?,
        });
        self.erase_leaves = asked;
        Ok(())
    }

    /// Measure the data partition for the wipe pages, from the start, and
    /// tell which update holds a factory reset back. A partition that is
    /// not open, or is being erased or opened, is not measured.
    fn measure_wipe(&mut self) -> Result<()> {
        self.stop_measuring();
        self.app.reset_held(wipe::update_hold()?);
        if self.eraser.is_none() && self.decryptor.is_none() && self.app.state.data != Data::Erased {
            self.measurer = Some(Measurer::start(&self.cfg.wipe.logs)?);
        }
        Ok(())
    }

    /// Stop measuring the data partition, so that nothing of this program
    /// holds it.
    fn stop_measuring(&mut self) {
        if let Some(measurer) = self.measurer.take() {
            measurer.stop();
        }
    }

    /// What measuring found since the last turn. The wipe pages are the
    /// only ones that show it, and it stops once neither shows.
    fn measurer_told(&mut self) {
        let Some(measurer) = &self.measurer else { return };
        for found in measurer.events() {
            match found {
                wipe::Found::Size(step, bytes) => self.app.wipe_measured(part(step), bytes),
                wipe::Found::Others(users) => self.app.wipe_others(users),
                wipe::Found::Modules(there) => self.app.wipe_modules(there),
            }
        }
        if measurer.ended() || !matches!(self.app.screen(), Screen::Wipe | Screen::FactoryReset) {
            self.stop_measuring();
        }
    }

    /// Erase what the wipe page chose. Opening the data partition and
    /// erasing it are not to cross; the page says to wait for the one under
    /// way.
    fn wipe(&mut self, chosen: Vec<Wipe>, now: u64) -> Result<()> {
        ensure!(self.eraser.is_none(), "erasing is under way already");
        if self.decryptor.is_some() {
            self.app.report(self.app.state.lang.pick(DATA_OPENING), now);
            return Ok(());
        }
        if !withhold(&mut self.transfer, &mut self.app, now)? {
            return Ok(());
        }
        self.stop_measuring();
        self.erase_leaves = false;
        if chosen.iter().any(|&w| w != Wipe::Cache) && self.app.state.data == Data::Erased {
            self.app.erase_started(false, false, Vec::new());
            self.app.erase_ended(Err(EraseStop::Erased), now);
        } else {
            let steps = chosen.into_iter().map(step).collect();
            self.eraser = Some(parts_wipe(&mut self.app, steps, &self.cfg.wipe.logs, false, None)?);
        }
        Ok(())
    }

    /// Start the terminal's shell in `folder`. A shell that will not start
    /// is the page's to report; the recovery carries on.
    fn start_shell(&mut self, folder: &str, now: u64) -> Result<()> {
        ensure!(self.shell.is_none(), "a shell runs already");
        let (rows, cols) = self.app.term_size(&self.fonts);
        match pty::Shell::start(rows, cols, &self.cfg.device.codename, Path::new(folder)) {
            Ok(sh) => {
                self.shell = Some(sh);
                self.app.term_started(rows, cols);
            }
            Err(e) => {
                skyward_sys::kmsg(&format!("no shell for the terminal: {e:#}"))?;
                self.app.report(&format!("{e:#}"), now);
            }
        }
        Ok(())
    }

    /// Have the terminal's shell go to `folder`, while it waits for a
    /// command; one that will not is the page's to report.
    fn shell_to(&mut self, folder: &str, now: u64) -> Result<()> {
        let sh = self.shell.as_mut().context("a folder went to a shell that has ended")?;
        let went = match sh.waiting() {
            Ok(true) => sh.change_to(folder),
            Ok(false) => {
                self.app.report(self.app.state.lang.pick(skyward_ui::fmt::TERMINAL_BUSY), now);
                Ok(())
            }
            Err(e) => Err(e),
        };
        if let Err(e) = went {
            self.app.report(&format!("{e:#}"), now);
        }
        Ok(())
    }

    /// Stop waiting for the computer, for where an image goes, or for an
    /// update to be agreed to.
    fn cancel_install(&mut self, now: u64) -> Result<()> {
        match &self.installer {
            Some(i) => i.cancel()?,
            // The update the system asked for, waiting on the
            // lock of the user whose files hold it, is given up
            // as its page is left, and is done with.
            None => {
                ensure!(self.pending.take().is_some(), "no installer to cancel");
                skyward_sys::kmsg("the update asked for is given up, its page left")?;
                self.done_with_request()?;
                let cancelled = skyward_install::Event::Finished(skyward_install::Outcome::Cancelled);
                self.app.install(cancelled, now);
            }
        }
        Ok(())
    }

    /// Copy or move `path` into the folder `into`. A name taken where an
    /// entry goes is the user's to decide on before anything is written.
    fn paste(&mut self, op: FileOp, paths: Vec<String>, into: String, clash: Option<ClashChoice>, now: u64) -> Result<()> {
        ensure!(self.worker.is_none(), "work on files is under way already");
        let clash = match clash {
            Some(choice) => clash_rule(choice),
            None => match skyward_files::clashes(&paths.iter().map(PathBuf::from).collect::<Vec<_>>(), Path::new(&into)) {
                Ok(taken) if taken.is_empty() => skyward_files::Clash::Refuse,
                Ok(taken) => {
                    let names = taken.iter().map(|t| t.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned())).collect();
                    self.app.file_clash(op, paths, into, names);
                    return Ok(());
                }
                Err(e) => {
                    self.app.report(&format!("{e:#}"), now);
                    return Ok(());
                }
            },
        };
        let ownership = match ownership(Path::new(&into)) {
            Ok(ownership) => ownership,
            Err(e) => {
                self.app.report(&format!("{e:#}"), now);
                return Ok(());
            }
        };
        let (from, to) = (paths.iter().map(PathBuf::from).collect::<Vec<_>>(), PathBuf::from(&into));
        let (task, shown) = match op {
            FileOp::Copy => (filework::Task::Copy { from, into: to, clash, ownership }, FileTask::Copy { paths, into }),
            FileOp::Move => (filework::Task::Move { from, into: to, clash, ownership }, FileTask::Move { paths, into }),
        };
        self.worker = Some(filework::Worker::start(task)?);
        self.app.file_job_started(shown);
        Ok(())
    }

    /// Give the data partition's files the labels the installed system's
    /// rules give them. Rules kept on a partition that is not mounted are
    /// the page's to report, with what to do first.
    fn relabel(&mut self, now: u64) -> Result<()> {
        ensure!(self.relabeler.is_none(), "relabeling is under way already");
        let slot = skyward_vab::current_slot()?.context("not an A/B phone")?;
        match relabel::rule_files(slot) {
            Ok(rules) => {
                self.relabeler = Some(filework::Worker::start(filework::Task::Relabel { rules })?);
                self.app.relabel_started();
            }
            Err(e) => match e.downcast_ref::<relabel::Unmounted>() {
                Some(relabel::Unmounted(base)) => self.app.report(&skyward_ui::fmt::mount_first(self.app.state.lang, base), now),
                None => self.app.report(&skyward_ui::fmt::rules_unread(self.app.state.lang, &format!("{e:#}")), now),
            },
        }
        Ok(())
    }

    /// Repair the filesystem of the partition `name`, or make it afresh.
    /// The data partition made afresh as another filesystem is a factory
    /// reset, as the system asks for one; the rest is work on one
    /// partition. Opening the data partition and working on it are not to
    /// cross, and file transfer lets internal storage go first.

    fn filesystem(&mut self, name: &str, action: FsAction, now: u64) -> Result<()> {
        ensure!(self.eraser.is_none() && self.part_worker.is_none(), "work on partitions is under way already");
        if name == DATA_PARTITION && self.decryptor.is_some() {
            self.app.report(self.app.state.lang.pick(DATA_OPENING), now);
            return Ok(());
        }
        if name == DATA_PARTITION && !withhold(&mut self.transfer, &mut self.app, now)? {
            return Ok(());
        }
        let part = fs_part(name)?;
        let (kind, task) = match action {
            FsAction::Remake(filesystem) if name == DATA_PARTITION => {
                self.erase_leaves = false;
                self.eraser = Some(factory_reset(&mut self.app, false, false, Some(filesystem))?);
                return Ok(());
            }
            FsAction::Repair => (PartKind::Repair, partwork::Task::Repair(part)),
            FsAction::Remake(filesystem) => (PartKind::Remake(filesystem.clone()), partwork::Task::Remake(part, filesystem)),
        };
        skyward_sys::kmsg(&format!("{kind:?} the filesystem of {name}, as the filesystem page asked"))?;
        self.app.part_work_started(kind, false);
        self.part_worker = Some(partwork::Worker::start(task)?);
        Ok(())
    }

    /// Back the parts chosen up into `place`. An install still stopping may
    /// yet write; a backup waits for it.
    fn back_up(&mut self, parts: [bool; 5], place: Place, compress: bool, verify: bool, now: u64) -> Result<()> {
        ensure!(self.backuper.is_none(), "a backup or restore is under way already");
        if self.installer.is_some() {
            self.app.report(self.app.state.lang.pick(INSTALL_UNFINISHED), now);
            return Ok(());
        }
        let into = backups_in(place);
        let there = into.ancestors().find(|p| p.exists()).context("the root is always there")?;
        let ownership = match ownership(there) {
            Ok(ownership) => ownership,
            Err(e) => {
                self.app.report(&format!("{e:#}"), now);
                return Ok(());
            }
        };
        let made = unix_now()?;
        let task = backup::BackupTask {
            parts,
            stamp: skyward_ui::fmt::stamp(made, self.app.state.zone()),
            into,
            ownership,
            compress,
            verify,
            remount: (place == Place::UsbDrive).then(|| PathBuf::from(USB_DRIVE)),
            made,
            device: self.cfg.device.codename.clone(),
            system: self.info.os_version.clone(),
            android: self.info.android.clone(),
            efs: self.cfg.backup.efs.clone(),
            skipped: self.cfg.backup.data_skipped.clone(),
        };
        self.backuper = Some(backup::Worker::start(backup::Task::Backup(task))?);
        self.app.backup_started(false, place, verify);
        Ok(())
    }

    /// Restore the parts chosen of the backup `name` in `place`. An install
    /// still stopping may yet write; a restore waits for it.
    fn restore(&mut self, place: Place, name: &str, parts: [bool; 5], now: u64) -> Result<()> {
        ensure!(self.backuper.is_none(), "a backup or restore is under way already");
        if self.installer.is_some() {
            self.app.report(self.app.state.lang.pick(INSTALL_UNFINISHED), now);
            return Ok(());
        }
        let task = backup::RestoreTask {
            folder: backups_in(place).join(name),
            parts,
            device: self.cfg.device.codename.clone(),
            android: self.info.android.clone(),
            skipped: self.cfg.backup.data_skipped.clone(),
            detach: detach(self.programs.to_vec()),
        };
        self.backuper = Some(backup::Worker::start(backup::Task::Restore(task))?);
        self.app.backup_started(true, place, true);
        Ok(())
    }

    /// Ask the update server for the newest system. What the installed
    /// system is called is the page's to report when it cannot be read.
    fn check_update(&mut self) -> Result<()> {
        ensure!(self.checker.is_none(), "the update server is being asked already");
        let server = self.cfg.update.as_ref().context("the phone's update server is not known")?.server.clone();
        let probe = self.cfg.wlan.as_ref().context("the phone's WLAN is not brought up")?.probe.clone();
        match installed(self.cfg, &self.info) {
            Ok(installed) => {
                self.checker = Some(updates::Worker::start(updates::Task::Check { server, probe, installed }, self.servers.clone())?)
            }
            Err(e) => self.app.update_checked(Err(Unanswered::Failed(format!("{e:#}"))), Have::Nothing),
        }
        Ok(())
    }

    /// Download `release`'s full package into internal storage.
    fn download(&mut self, release: Release, now: u64) -> Result<()> {
        ensure!(self.downloader.is_none(), "the full package is being downloaded already");
        let server = self.cfg.update.as_ref().context("the phone's update server is not known")?.server.clone();
        let path = downloaded(&release);
        match installed(self.cfg, &self.info) {
            Ok(installed) => {
                let task = updates::Task::Download { server, installed, release, path };
                self.downloader = Some(updates::Worker::start(task, self.servers.clone())?);
            }
            Err(e) => {
                let have = have(&self.app, &release);
                self.app.download_ended(DownloadEnd::Failed(Failure::Other(format!("{e:#}"))), have, now);
            }
        }
        Ok(())
    }

    /// Leave fastboot for the recovery's pages. init stops fastbootd as the
    /// port goes through "none"; then the slot's partitions come up as at
    /// boot.
    fn enter_recovery(&mut self) -> Result<()> {
        skyward_sys::usb::switch(skyward_sys::usb::resting(), USB_TIMEOUT)?;
        let slot = skyward_vab::current_slot()?.context("not an A/B phone")?;
        crate::prepare(self.cfg, slot)?;
        self.read_at = Instant::now();
        read_details(self.cfg, &mut self.info, &mut self.unread.details, &mut self.app)?;
        self.fastboot = false;
        self.app.enter_recovery();
        if let Some(w) = self.systems_worker.as_mut() {
            w.send(systems::Task::Resume);
        }
        Ok(())
    }

    /// Turn file transfer on or off. A port that something else has takes
    /// file transfer on, or leaves it, when it comes back to rest.
    fn file_transfer(&mut self, on: bool, now: u64) -> Result<()> {
        if !self.cfg.device.mtp {
            return Ok(());
        }
        let rests = !self.fastboot && !self.sideloading;
        match (on, self.transfer.take()) {
            (true, None) => match Transfer::start(self.cfg, &self.info, self.app.state.zone()) {
                Ok(t) => {
                    self.transfer = Some(t);
                    if rests
                        && let Err(e) = skyward_sys::usb::switch(skyward_sys::usb::resting(), USB_TIMEOUT)
                    {
                        skyward_sys::kmsg(&format!("the port did not take file transfer: {e:#}"))?;
                        self.app.report(&format!("{e:#}"), now);
                    }
                }
                Err(e) => {
                    skyward_sys::kmsg(&format!("file transfer did not start: {e:#}"))?;
                    self.app.file_transfer_failed(false, &skyward_ui::fmt::transfer_failed(self.app.state.lang, &format!("{e:#}")), now);
                }
            },
            (false, Some(t)) => {
                if let Err(e) = t.stop(rests) {
                    skyward_sys::kmsg(&format!("file transfer did not stop cleanly: {e:#}"))?;
                    self.app.report(&skyward_ui::fmt::transfer_left_on(self.app.state.lang, &format!("{e:#}")), now);
                }
            }
            (on, t) => unreachable!("the switch turned file transfer {on} while it was {}", t.is_some()),
        }
        Ok(())
    }

    /// Turn adb on or off. A port at rest goes over at once, through
    /// "none", which ends adbd and every program a computer started through
    /// it; file transfer comes back by itself where it is on. A port that
    /// something else has takes adb on, or leaves it, when it comes back
    /// to rest.
    fn adb(&mut self, on: bool, now: u64) -> Result<()> {
        skyward_sys::usb::set_adb(on);
        skyward_sys::kmsg(if on { "adb is turned on" } else { "adb is turned off" })?;
        if !self.fastboot
            && !self.sideloading
            && let Err(e) = skyward_sys::usb::switch(skyward_sys::usb::resting(), USB_TIMEOUT)
        {
            skyward_sys::kmsg(&format!("the port did not go over to adb turned {}: {e:#}", if on { "on" } else { "off" }))?;
            self.app.report(&format!("{e:#}"), now);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ace6_torch_drives_its_switch_and_uses_a_safe_level() {
        let base = std::env::temp_dir().join(format!("skyward-torch-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let torch = base.join("led:torch_0");
        let switch = base.join("led:switch_0");
        fs::create_dir_all(&torch).unwrap();
        fs::create_dir_all(&switch).unwrap();
        fs::write(torch.join("brightness"), "0").unwrap();
        fs::write(torch.join("max_brightness"), "255").unwrap();
        fs::write(switch.join("brightness"), "0").unwrap();

        torch_at(&base, true).unwrap();
        assert_eq!(fs::read_to_string(torch.join("brightness")).unwrap().trim(), "100");
        assert_eq!(fs::read_to_string(switch.join("brightness")).unwrap().trim(), "1");
        torch_at(&base, false).unwrap();
        assert_eq!(fs::read_to_string(torch.join("brightness")).unwrap().trim(), "0");
        assert_eq!(fs::read_to_string(switch.join("brightness")).unwrap().trim(), "0");
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn the_ril_overlay_keeps_the_qmi_signal_and_shows_the_ril_5g_label() {
        let mut link = CellularLink {
            connected: false,
            data_on: false,
            data_sim: 1,
            present: [true, true],
            bars: [Some(4), Some(3)],
            technology: ["4G".into(), "4G".into()],
            ..Default::default()
        };
        merge_ril_link(
            &mut link,
            "active=1\ndata_sim=1\nifname=rmnet_data0\naddress=10.0.0.2/28\ngateway=10.0.0.1\ndns1=1.1.1.1\ndns2=8.8.8.8\nmtu=1500\ncid=1\ntechnology1=5G\n",
        );
        assert_eq!(link.bars, [Some(4), Some(3)], "the QMI bars stay");
        assert_eq!(link.technology[0], "5G", "the label follows the RIL/DSI call");
        assert!(link.connected && link.data_on && link.ril);
        let mut unchanged = link.clone();
        merge_ril_link(&mut unchanged, "active=0\ntechnology1=4G\n");
        assert_eq!(unchanged.technology[0], "5G");

        let mut qmi_five = CellularLink { technology: ["4G".into(), "4G".into()], ..Default::default() };
        merge_ril_link(
            &mut qmi_five,
            "active=1\ndata_sim=1\ntechnology1=4G\nqmi_technology1=5G\nqmi_technology2=4G\n",
        );
        assert_eq!(qmi_five.technology[0], "5G", "the QMI signal helper keeps its 5G label over the RIL 4G reading");
        let mut live_qmi_five = CellularLink { technology: ["5G".into(), "5G".into()], ..Default::default() };
        merge_ril_link(
            &mut live_qmi_five,
            "active=1\ndata_sim=1\ntechnology1=4G\n",
        );
        assert_eq!(live_qmi_five.technology[0], "5G", "the live QMI 5G reading survives an LTE RIL overlay");
        let mut ril_five = CellularLink { technology: ["4G".into(), "4G".into()], ..Default::default() };
        merge_ril_link(
            &mut ril_five,
            "active=1\ndata_sim=1\ntechnology1=5G\nqmi_technology1=4G\n",
        );
        assert_eq!(ril_five.technology[0], "5G", "a 5G RIL reading is not lost to a 4G QMI label");
    }
}
