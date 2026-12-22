//! The experimental cellular baseband: the modem, `qcrild` and `nicmd`,
//! started only when the page asks. Nothing here sets up a data call yet.

use crate::services;
use anyhow::{Context, Result};
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::fd::RawFd;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Where the kernel keeps the processors it can start and stop.
const REMOTE_PROC: &str = "/sys/class/remoteproc";

/// The programs that bring the radio up, and the socket and data folders
/// their init scripts make before them.
const NICMD: &str = "/vendor/bin/nicmd";
const QCRILD: &str = "/vendor/bin/hw/qcrilNrd";
const QCRILD_RUN: &str = "/system/bin/qcrilNrd";
/// The installed system's service directory program, which takes the
/// binder device to serve as its argument. The recovery's own is built for
/// Android 15 and numbers its methods as that version does; qcrild is
/// built against the installed Android 17 and cannot register with it.
const SYSTEM_SERVICEMANAGER: &str = "/mnt/system/system/bin/servicemanager";
const VNDSERVICEMANAGER: &str = "/vendor/bin/vndservicemanager";
const PM_SERVICE: &str = "/vendor/bin/pm-service";
const PD_MAPPER: &str = "/vendor/bin/pd-mapper";
/// The modem's remote-storage server. The modem reads its persistent files
/// through this QMI service; without it the modem stack does not finish
/// coming up. The phone's init starts it in class core, before qcrild.
const RMT_STORAGE: &str = "/vendor/bin/rmt_storage";
const VNDBINDER: [&str; 2] = ["/dev/vndbinder", "/dev/binderfs/vndbinder"];
const QCRILD_GROUPS: [&str; 10] = ["radio", "cache", "inet", "misc", "audio", "log", "readproc", "wakelock", "oem_2901", "oem_2912"];
const QCRILD_CAPABILITIES: [&str; 3] = ["BLOCK_SUSPEND", "NET_ADMIN", "NET_RAW"];
/// The first data-call probe, built from the installed Android 17 AIDL V3
/// radio interfaces. It asks each slot to bring up China Mobile's `cmnet`.
const RADIO_PROBE: &str = "/system/bin/skyward-radio";
const QMI_DATA: &str = "/system/bin/skyward-qmi";
const CELLULAR_APN: &str = "cmnet";
const CELLULAR_ACCESS: &str = "ngran";
/// VINTF-stable callbacks, enable the modem and turn its radio on; still no
/// data call.
const RADIO_STAGE: &str = "power";
const DATA_PATHS: [&str; 2] = ["/skyward/run/cellular-data-1.txt", "/skyward/run/cellular-data-2.txt"];
const CAPABILITY_VERSION_3: u32 = 0x2008_0522;
/// qcrild loads its modules and its seccomp filter before it adds its AIDL
/// services; the first start can take more than the few seconds a recovery
/// normally waits.
const RADIO_SERVICES_WAIT: Duration = Duration::from_secs(30);
/// The libraries that must come from the installed system, in one matching
/// set: the system's `liblog` and `libbinder_ndk` were built with the
/// system's `libc++` and expect the rest of the system's binder group.
const SYSTEM_LIBRARIES: [&str; 10] = [
    "libc++.so",
    "liblog.so",
    "libbinder_ndk.so",
    "libbinder.so",
    "libutils.so",
    "libbase.so",
    "libcutils.so",
    "libapexsupport.so",
    "libvndksupport.so",
    "libdl_android.so",
];

/// A process the page started and must stop when the switch goes off.
#[derive(Clone, Debug)]
pub struct Outcome {
    pub ok: bool,
    pub report: String,
    pub pids: Vec<u32>,
    /// The modem processor, and whether this run started it.
    pub modem: Option<PathBuf>,
    pub modem_started: bool,
}

pub enum Event {
    Done(Outcome),
}

pub struct Worker {
    worker: skyward_sys::worker::Worker<Event>,
}

impl Worker {
    pub fn start() -> Result<Worker> {
        let worker = skyward_sys::worker::Worker::start("cellular", |tell| {
            let outcome = run();
            tell.tell(Event::Done(outcome));
        })?;
        Ok(Worker { worker })
    }

    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }

    pub fn events(&self) -> Vec<Event> {
        self.worker.events()
    }

    pub fn ended(&self) -> bool {
        self.worker.ended()
    }
}

/// Stop what the page started, and power the modem down only if this page
/// started it. The modem's own state is a kernel file; nothing stops the
/// installed system from having started it already.
pub fn stop(outcome: &Outcome) {
    for pid in &outcome.pids {
        terminate(*pid);
    }
    if outcome.modem_started
        && let Some(path) = &outcome.modem
    {
        match fs::write(path.join("state"), "stop") {
            Ok(()) => note(&format!("asked {} to stop", path.display())),
            Err(e) => note(&format!("could not stop {}: {e}", path.display())),
        }
    }
}

fn terminate(pid: u32) {
    if !alive(pid) {
        return;
    }
    // Let the program close its sockets first, then make sure it is gone;
    // the switch must be able to stop a program that ignores the signal.
    unsafe {
        libc::kill(pid as libc::pid_t, libc::SIGTERM);
    }
    for _ in 0..20 {
        if !alive(pid) {
            return;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    if alive(pid) {
        unsafe {
            libc::kill(pid as libc::pid_t, libc::SIGKILL);
        }
    }
}

fn alive(pid: u32) -> bool {
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

fn note(text: &str) {
    let _ = skyward_sys::kmsg(&format!("cellular: {text}"));
}

/// qcrild exits with SIGABRT about five seconds after starting when the
/// modem's QMI services are not ready. pm-service starts powering the modem
/// down about half a second after the last QCRIL voter dies, so a restart
/// that waits for those services is already too late. Replace a dead
/// instance at once: its replacement registers a voter before that
/// half-second window closes, and once DMS/NAS/UIM appear a later attempt
/// can stay up.
fn revive_dead_qcrild(qcrild: &str, started: &mut Vec<(&'static str, u32)>, who: &Credentials, libraries: &str, when: &str) {
    for (label, args) in [("qcrild", &[][..]), ("qcrild2", &["-c", "2"][..])] {
        let Some(pos) = started.iter().position(|(name, _)| *name == label) else {
            continue;
        };
        if alive(started[pos].1) {
            continue;
        }
        note(&format!("{label} exited {when}; restarting it at once to keep the modem vote"));
        match spawn(qcrild, args, label, Some(who), libraries, Some("u:r:rild:s0")) {
            Ok(pid) => {
                started[pos].1 = pid;
                note(&format!("{label} restarted as pid {pid} {when}"));
            }
            Err(e) => note(&format!("{label} restart {when}: {e:#}")),
        }
    }
}

/// Start the modem, then the two programs that talk to it. Errors after the
/// modem is running are reported but do not undo it; the switch stays on so
/// the logs can be read and the page can stop it cleanly.
fn run() -> Outcome {
    let known = accounts();
    let mut started: Vec<(&'static str, u32)> = Vec::new();
    let mut parts = Vec::new();

    let baseband = skyward_sys::prop("ro.baseband");
    let multisim = skyward_sys::prop("persist.radio.multisim.config");
    let noril = skyward_sys::prop("ro.vendor.radio.noril");
    note(&format!("ro.baseband={baseband:?} multisim={multisim:?} noril={noril:?}"));
    if baseband.is_none() {
        // The scripts of the phone's own recovery start qcrild only when
        // this says msm; its qcrild does not itself need it, but its
        // libraries may read it for the features they enable.
        match skyward_sys::set_prop("ro.baseband", "msm") {
            Ok(()) => note("set ro.baseband to msm"),
            Err(e) => note(&format!("could not set ro.baseband: {e:#}")),
        }
    }

    if modem_disabled() {
        return Outcome { ok: false, report: "the phone reports its modem disabled".into(), pids: Vec::new(), modem: None, modem_started: false };
    }

    if let Err(e) = prepare(&known) {
        let why = format!("prepare radio folders: {e:#}");
        note(&why);
        // The modem can still be tested without the radio folders; keep the
        // failure in the report and go on.
        parts.push(why);
    }

    // Let the phone's peripheral manager start the modem, as the installed
    // system does: qcrild first votes for it, then pm-service powers it on.
    // Starting the remoteproc by hand first leaves pm-service believing the
    // modem is still off-line and, in the earlier experiments, the radio
    // stopped answering once it was asked to power up.
    let (modem_path, modem_name) = match find_modem() {
        Ok(node) => node,
        Err(e) => {
            let why = format!("modem: {e:#}");
            note(&why);
            parts.push(why);
            return Outcome { ok: false, report: parts.join("; "), pids: Vec::new(), modem: None, modem_started: false };
        }
    };
    let modem_before = fs::read_to_string(modem_path.join("state")).unwrap_or_default();
    let modem_was_offline = modem_before.trim() != "running";
    note(&format!("modem {modem_name} state {modem_before:?}; leaving it to pm-service"));
    parts.push(format!("modem: {}", if modem_was_offline { "left to pm-service" } else { "already running" }));

    // The radio and nicmd load libraries from the installed system and the
    // bundles its processes are built against. A recovery's own /system is
    // not that system, so those paths have to be named here; the vendor's
    // libraries come first, as init names them for its own services.
    let libraries = libraries();
    // qcrild is a vendor process. Giving it the system's libbinder makes
    // ProcessState default to /dev/binder, while its peripheral client
    // initializes /dev/vndbinder and aborts on the way to the modem. Use
    // the vendor binder group (with the system libc++/liblog glue that
    // vendor_libraries already provides) for qcrild, as the phone's init
    // does; vndservicemanager, pd-mapper and the other helpers keep theirs.
    let installed_sdk = installed_sdk();
    ensure_bootstrap_loader();
    add_vnd_service_contexts();
    note(&format!("libraries: {libraries}"));
    note(&format!("installed system SDK: {installed_sdk}"));
    note(&format!("ro.arch={:?}", skyward_sys::prop("ro.arch")));
    let mut nodes = Vec::new();
    if let Ok(entries) = fs::read_dir("/dev") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.contains("remoteproc") || name.contains("subsys") || name.contains("esoc") {
                nodes.push(name);
            }
        }
    }
    nodes.sort();
    note(&format!("/dev remoteproc/subsys nodes: {nodes:?}"));

    // Vendor programs put the services they offer each other on the
    // vendor binder, where vndservicemanager keeps their names. The phone's
    // init makes that directory at boot; a recovery's does not, and qcrild
    // has no directory to add its radio services to without it.
    let vendor_ready = || vendor_services(installed_sdk).is_ok();
    if vendor_ready() {
        parts.push("vndservicemanager: already running".into());
    } else if let Some(node) = VNDBINDER.iter().copied().find(|p| Path::new(p).exists()) {
        let credentials = Credentials::system(&known);
        let mut started_manager = false;
        // The installed system's manager can be given the vendor service
        // names by adding them to the platform list; the vendor build of
        // the manager crashes in this recovery.
        match spawn(SYSTEM_SERVICEMANAGER, &[node], "vndservicemanager", Some(&credentials), &libraries, None) {
            Ok(pid) => {
                note(&format!("vndservicemanager started as pid {pid} on {node} ({SYSTEM_SERVICEMANAGER})"));
                parts.push(format!("vndservicemanager: pid {pid} on {node}"));
                std::thread::sleep(Duration::from_millis(250));
                if alive(pid) {
                    started.push(("vndservicemanager", pid));
                    started_manager = true;
                } else {
                    note(&format!("vndservicemanager pid {pid} did not stay running"));
                }
            }
            Err(e) => {
                let why = format!("vndservicemanager: {e:#}");
                note(&why);
                parts.push(why);
            }
        }
        if !started_manager {
            note("falling back to the vendor vndservicemanager in its own domain");
            let vendor_libs = vendor_libraries();
            match spawn(
                VNDSERVICEMANAGER,
                &[node],
                "vndservicemanager",
                Some(&credentials),
                &vendor_libs,
                Some("u:r:vndservicemanager:s0"),
            ) {
                Ok(pid) => {
                    note(&format!("vndservicemanager started as pid {pid} on {node} ({VNDSERVICEMANAGER})"));
                    parts.push(format!("vndservicemanager: pid {pid} on {node}"));
                    started.push(("vndservicemanager", pid));
                }
                Err(e) => {
                    let why = format!("vndservicemanager: {e:#}");
                    note(&why);
                    parts.push(why);
                }
            }
        }
        let until = Instant::now() + Duration::from_secs(2);
        while Instant::now() < until {
            if vendor_ready() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    } else {
        let why = "vndservicemanager: no /dev/vndbinder node".to_string();
        note(&why);
        parts.push(why);
    }

    // qcrild asks the phone's init to lazy-start the vendor peripheral
    // manager, which a recovery's init cannot do. Start the two programs
    // that serve it before qcrild starts, as the phone's init does.
    let vendor_libs = vendor_libraries();
    let system = Credentials::system(&known);
    if services::running(PD_MAPPER).is_some() {
        parts.push("pd-mapper: already running".into());
    } else {
        match spawn(PD_MAPPER, &[], "pd-mapper", Some(&system), &vendor_libs, Some("u:r:vendor_pd_mapper:s0")) {
            Ok(pid) => {
                note(&format!("pd-mapper started as pid {pid}"));
                parts.push(format!("pd-mapper: pid {pid}"));
                started.push(("pd-mapper", pid));
            }
            Err(e) => {
                let why = format!("pd-mapper: {e:#}");
                note(&why);
                parts.push(why);
            }
        }
    }
    // pd-mapper is a QMI service of its own; the peripheral manager that
    // follows can exit before it is ready, and init would simply start it
    // again. A recovery's init does not know it, so try again here.
    std::thread::sleep(Duration::from_secs(1));

    // The modem's remote-storage service. Stock init starts it in class core
    // before the modem; it registers the QMI service the modem uses for its
    // persistent files. Without it the modem stack did not finish starting
    // QMI services, and qcrild had nothing to connect to.
    if services::running(RMT_STORAGE).is_some() {
        parts.push("rmt_storage: already running".into());
    } else {
        match spawn(RMT_STORAGE, &[], "rmt_storage", None, &libraries, None) {
            Ok(pid) => {
                note(&format!("rmt_storage started as pid {pid}"));
                std::thread::sleep(Duration::from_millis(300));
                if alive(pid) {
                    parts.push(format!("rmt_storage: pid {pid}"));
                    started.push(("rmt_storage", pid));
                } else {
                    let why = "rmt_storage exited after starting".to_string();
                    note(&why);
                    parts.push(why);
                }
            }
            Err(e) => {
                let why = format!("rmt_storage: {e:#}");
                note(&why);
                parts.push(why);
            }
        }
    }

    let pm_service = pm_service_binary();
    let mut pm_running = services::running(pm_service).is_some();
    if pm_running {
        parts.push("pm-service: already running".into());
    }
    for attempt in 1..=4 {
        if pm_running {
            break;
        }
        match spawn(pm_service, &[], "pm-service", Some(&system), &libraries, Some("u:r:vendor_per_mgr:s0")) {
            Ok(pid) => {
                note(&format!("pm-service started as pid {pid} (attempt {attempt})"));
                std::thread::sleep(Duration::from_millis(300));
                if alive(pid) {
                    parts.push(format!("pm-service: pid {pid}"));
                    started.push(("pm-service", pid));
                    pm_running = true;
                } else {
                    note(&format!("pm-service pid {pid} exited; trying again"));
                }
            }
            Err(e) => note(&format!("pm-service: {e:#}")),
        }
        if !pm_running && attempt < 4 {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    if !pm_running {
        parts.push("pm-service: did not stay running".into());
    }

    // nicmd creates the RmNet interfaces but also opens the QMI port the
    // radio library uses; start it before qcrild, as the phone's init does.
    if services::running(NICMD).is_some() {
        parts.push("nicmd: already running".into());
    } else {
        match spawn(NICMD, &[], "nicmd", None, &libraries, None) {
            Ok(pid) => {
                note(&format!("nicmd started as pid {pid}"));
                parts.push(format!("nicmd: pid {pid}"));
                started.push(("nicmd", pid));
                // qcrild asks nicmd for the RmNet interface; give it a
                // moment to make its socket, as the phone's init does.
                wait_for_any("/dev/socket/nicmd", Duration::from_secs(2));
            }
            Err(e) => {
                let why = format!("nicmd: {e:#}");
                note(&why);
                parts.push(why);
            }
        }
    }

    // The radio runs as the radio account, with the groups and the library
    // path its own init service gives it. If no instance is up, start both
    // slots: the installed system is DSDS, and the page does not know which
    // slot the SIM is in.
    let qcrild = qcrild_binary();
    if services::running(qcrild).is_some() {
        parts.push("qcrild: already running".into());
    } else {
        let credentials = Credentials::radio(&known);
        for (args, label) in [(&[][..], "qcrild"), (&["-c", "2"][..], "qcrild2")] {
            match spawn(qcrild, args, label, Some(&credentials), &libraries, Some("u:r:rild:s0")) {
                Ok(pid) => {
                    note(&format!("{label} started as pid {pid}"));
                    parts.push(format!("{label}: pid {pid}"));
                    started.push((label, pid));
                }
                Err(e) => {
                    let why = format!("{label}: {e:#}");
                    note(&why);
                    parts.push(why);
                }
            }
        }
    }

    // Give the programs a moment to fail at their own work, and tell the
    // page whether the ones started are still there. The radio services
    // are what qcrild adds to the phone's service directory once it has
    // talked to the modem; they can take a few seconds to appear.
    std::thread::sleep(Duration::from_millis(500));
    let waiting = Instant::now();
    let until = waiting + RADIO_SERVICES_WAIT;
    let mut next = 5;
    let mut registered = Vec::new();
    loop {
        registered = radio_services(installed_sdk);
        if !registered.is_empty() || Instant::now() >= until {
            break;
        }
        if services::running(qcrild).is_none() {
            note("qcrild is no longer running while waiting for its services");
            break;
        }
        let waited = waiting.elapsed();
        if waited >= Duration::from_secs(next) && next <= RADIO_SERVICES_WAIT.as_secs() {
            note(&format!("still waiting for radio services after {next}s"));
            if services::running(pm_service).is_none() {
                note(&format!("pm-service is not running after {next}s; trying again"));
                match spawn(pm_service, &[], "pm-service", Some(&system), &libraries, Some("u:r:vendor_per_mgr:s0")) {
                    Ok(pid) => {
                        note(&format!("pm-service started as pid {pid} after {next}s"));
                        std::thread::sleep(Duration::from_millis(200));
                        if alive(pid) {
                            parts.push(format!("pm-service: pid {pid}"));
                            started.push(("pm-service", pid));
                        } else {
                            note(&format!("pm-service pid {pid} exited after {next}s"));
                        }
                    }
                    Err(e) => note(&format!("pm-service: {e:#}")),
                }
            }
            if next == 5 {
                for (label, pid) in &started {
                    note(&format!(
                        "{label} pid {pid} selinux: {}; binder files: {}",
                        selinux_context(*pid),
                        binder_files(*pid).join(", ")
                    ));
                }
                match vendor_services(installed_sdk) {
                    Ok(list) => note(&format!("vndbinder services: {list:?}")),
                    Err(e) => note(&format!("vndbinder services could not be read: {e:#}")),
                }
                match vendor_directory_interface() {
                    Ok(interface) => note(&format!("vndbinder directory interface: {interface}")),
                    Err(e) => note(&format!("vndbinder directory interface could not be read: {e:#}")),
                }
                note(&format!("pm-service running now: {:?}", services::running(pm_service)));
            }
            next += 5;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    if registered.is_empty() {
        let waited = waiting.elapsed().as_secs();
        parts.push(format!("registered: none after {waited}s"));
    } else {
        parts.push(format!("registered: {}", registered.join(", ")));
    }
    note(&format!("radio services registered: {registered:?}"));

    // qcrild registers its AIDL services before the modem has finished
    // booting. Wait for the modem processor and then a little longer for its
    // firmware and QMI services, so no radio request reaches qcrild while
    // the modem is still on its way up.
    let mut modem_running = !modem_was_offline;
    if modem_was_offline {
        let wait_started = Instant::now();
        let until_modem = Instant::now() + Duration::from_secs(30);
        loop {
            let state = fs::read_to_string(modem_path.join("state")).unwrap_or_default();
            if state.trim() == "running" {
                modem_running = true;
                note(&format!("pm-service brought {modem_name} online after {:?}", wait_started.elapsed()));
                break;
            }
            if Instant::now() >= until_modem {
                note(&format!("{modem_name} did not come online; state {state:?}"));
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    if modem_running {
        let credentials = Credentials::radio(&known);
        let settle = Instant::now() + Duration::from_secs(5);
        while Instant::now() < settle {
            revive_dead_qcrild(&qcrild, &mut started, &credentials, &libraries, "while the modem settles");
            std::thread::sleep(Duration::from_millis(100));
        }
        log_qrtr_services(&libraries, "modem up");

        // The kernel announces local QRTR services before the modem's HELLO
        // has been answered. Restart pd-mapper after the modem is up so its
        // NEW_SERVER broadcast is delivered. Do not restart rmt_storage: it
        // was already visible and the modem had opened /boot/modem_fs1 and
        // modem_fs2 through it; killing it there removes the modem's file
        // system and RF calibration access (RadioError 71). The old
        // workaround restarted both and made the baseband run, but the modem
        // then reported NO_RF_CALIBRATION_INFO.
        let system = Credentials::system(&known);
        let system_libs = libraries.clone();
        let mut local_services: Vec<(&'static str, &str, Option<Credentials>, Option<&'static str>)> = vec![
            ("pd-mapper", PD_MAPPER, Some(system), Some("u:r:vendor_pd_mapper:s0")),
        ];
        for (label, path, who, domain) in local_services.drain(..) {
            let found = started.iter().position(|(name, _)| *name == label)
                .map(|pos| (pos, started[pos].1))
                .or_else(|| {
                    // A service that was already up from the recovery's own
                    // init is restarted too; it was announced before the
                    // modem and may be invisible to it as well.
                    services::running(path).map(|pid| (usize::MAX, pid))
                });
            let Some((pos, old)) = found else { continue; };
            note(&format!("restarting {label} (pid {old}) after the modem is up"));
            terminate(old);
            match spawn(path, &[], label, who.as_ref(), &system_libs, domain) {
                Ok(pid) => {
                    note(&format!("{label} restarted as pid {pid} after the modem is up"));
                    if pos == usize::MAX {
                        started.push((label, pid));
                    } else {
                        started[pos].1 = pid;
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
                Err(e) => {
                    note(&format!("{label} restart: {e:#}"));
                }
            }
        }
        log_qrtr_services(&libraries, "pd-mapper restored");

        // qcrild started so early that its QMI clients were created before
        // the modem firmware. Stock starts qcrild after the modem is up.
        // Restart each instance now, keeping the other instance's vote so
        // pm-service leaves the modem running.
        let mut restarted_after_network = false;
        for attempt in 0..2 {
            if attempt > 0 {
                restarted_after_network = true;
                // qcrild's QMI clients time out after about five seconds.
                // The modem registers DMS/NAS/UIM a little after its
                // subsystem services, so wait for those before giving
                // qcrild its second chance; otherwise both attempts abort.
                let wait_started = Instant::now();
                let until = wait_started + Duration::from_secs(20);
                let mut ready = false;
                while Instant::now() < until {
                    revive_dead_qcrild(&qcrild, &mut started, &credentials, &libraries, "while the modem's QMI services are awaited");
                    if let Some(text) = qrtr_lookup_output(&libraries)
                        && text.contains("Device Management Service")
                        && text.contains("Network Access Service")
                        && text.contains("User Identity Module service")
                    {
                        ready = true;
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                note(&format!(
                    "modem network QMI services ready={ready} after {:?}",
                    wait_started.elapsed()
                ));
                log_qrtr_services(&libraries, "network qmi ready");
            }
            for (label, args, slot) in [("qcrild", &[][..], 1u32), ("qcrild2", &["-c", "2"][..], 2u32)] {
            let Some(pos) = started.iter().position(|(name, _)| *name == label) else {
                continue;
            };
            let old = started[pos].1;
            note(&format!("restarting {label} (pid {old}) with the modem up"));
            terminate(old);
            let absent_until = Instant::now() + Duration::from_secs(5);
            while Instant::now() < absent_until {
                if !radio_services(installed_sdk).iter().any(|n| n.contains(&format!("IRadioData/slot{slot}"))) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            match spawn(qcrild, args, label, Some(&credentials), &libraries, Some("u:r:rild:s0")) {
                Ok(pid) => {
                    started[pos].1 = pid;
                    note(&format!("{label} restarted as pid {pid} after the modem came up"));
                    let until_services = Instant::now() + Duration::from_secs(20);
                    loop {
                        let present = radio_services(installed_sdk).iter().any(|n| n.contains(&format!("IRadioData/slot{slot}")));
                        if present {
                            note(&format!("{label} re-registered its radio services"));
                            break;
                        }
                        if !alive(pid) || Instant::now() >= until_services {
                            note(&format!("{label} did not re-register its radio services (alive={})", alive(pid)));
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
                Err(e) => {
                    let why = format!("{label} restart: {e:#}");
                    note(&why);
                    parts.push(why);
                }
            }
            }
            if attempt == 0 {
                let both_alive = ["qcrild", "qcrild2"].iter().all(|name| {
                    started.iter().find(|(label, _)| label == name).is_some_and(|(_, pid)| alive(*pid))
                });
                let data1 = radio_services(installed_sdk).iter().any(|name| name.contains("IRadioData/slot1"));
                if both_alive && data1 {
                    note("qcrild and qcrild2 stayed up after the first post-modem start; keeping them instead of restarting again");
                    break;
                }
            }
        }
        if !restarted_after_network {
            // The first post-modem qcrild is alive. Wait for the modem's
            // QMI services without killing it; a second start after those
            // services would discard the qcrild that saw the modem boot.
            let wait_started = Instant::now();
            let until = wait_started + Duration::from_secs(20);
            let mut ready = false;
            while Instant::now() < until {
                revive_dead_qcrild(&qcrild, &mut started, &credentials, &libraries, "while the modem's QMI services are awaited");
                if let Some(text) = qrtr_lookup_output(&libraries)
                    && text.contains("Device Management Service")
                    && text.contains("Network Access Service")
                    && text.contains("User Identity Module service")
                {
                    ready = true;
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            note(&format!("modem network QMI services ready={ready} after {:?}", wait_started.elapsed()));
            log_qrtr_services(&libraries, "network qmi ready");
        }
        std::thread::sleep(Duration::from_secs(5));
        registered = radio_services(installed_sdk);
        note(&format!("radio services after qcrild restart: {registered:?}"));
        note(&format!(
            "radio properties after qcrild: mbn_path={:?} stack_id={:?} global_regionlock={:?}",
            skyward_sys::prop("persist.vendor.radio.mbn_path"),
            skyward_sys::prop("persist.vendor.radio.stack_id"),
            skyward_sys::prop("persist.sys.oplus.radio.globalregionlock"),
        ));
        log_qrtr_services(&libraries, "qcrild restored");
        std::thread::sleep(Duration::from_secs(2));
    } else {
        parts.push("modem: did not come online through pm-service".into());
    }

    // With the radio directory up, ask each slot for a data call. The
    // probe writes the callback's result to its own file; both run in
    // parallel while the second radio slot finishes starting.
    let mut data_pids = Vec::new();
    if RADIO_STAGE == "off" {
        let monitor_start = Instant::now();
        for target in [2u64, 6, 12, 18, 24] {
            let wait = Duration::from_secs(target).saturating_sub(monitor_start.elapsed());
            if !wait.is_zero() {
                std::thread::sleep(wait);
            }
            let when = format!("{target}s after registration");
            for label in ["qcrild", "qcrild2"] {
                if let Some((_, pid)) = started.iter().find(|(name, _)| *name == label) {
                    qcrild_state(*pid, label, &when);
                }
            }
        }
    } else if modem_running && registered.iter().any(|name| name.contains("IRadioData")) {
        // AERA's direct QRTR/QMI data path. It does not call the Oplus
        // setRadioPower request that returns NO_RF_CALIBRATION_INFO (71);
        // it puts the modem's DMS online and starts WDS itself.
        let direct = spawn(
            QMI_DATA,
            &[CELLULAR_APN, "1"],
            "qmi-data",
            None,
            &libraries,
            Some("u:r:rild:s0"),
        );
        let mut direct_started = false;
        match direct {
            Ok(pid) => {
                note(&format!("qmi-data started as pid {pid} with APN {CELLULAR_APN} for slot 1"));
                direct_started = true;
                started.push(("qmi-data", pid));
            }
            Err(e) => {
                let why = format!("qmi-data: {e:#}");
                note(&why);
                parts.push(why);
            }
        }
        if direct_started {
            // Keep the direct-QMI process as the only data path; running the
            // old AIDL setRadioPower probe here would undo the point of it.
        } else {
        for (slot, label, path) in [(1u32, "radio-data-1", DATA_PATHS[0]), (2u32, "radio-data-2", DATA_PATHS[1])] {
            let _ = fs::remove_file(path);
            let slot = slot.to_string();
            match spawn(RADIO_PROBE, &[&slot, CELLULAR_APN, path, CELLULAR_ACCESS, RADIO_STAGE], label, None, &libraries, Some("u:r:rild:s0")) {
                Ok(pid) => {
                    note(&format!("{label} started as pid {pid} for slot {slot} with APN {CELLULAR_APN}"));
                    data_pids.push(pid);
                }
                Err(e) => {
                    let why = format!("{label}: {e:#}");
                    note(&why);
                    parts.push(why);
                }
            }
        }
        let deadline = Instant::now() + Duration::from_secs(75);
        while Instant::now() < deadline && data_pids.iter().any(|pid| alive(*pid)) {
            std::thread::sleep(Duration::from_millis(100));
        }
        for (slot, path) in DATA_PATHS.iter().enumerate() {
            let slot = (slot + 1) as u32;
            match fs::read_to_string(path) {
                Ok(text) => {
                    let summary = data_summary(slot, &text);
                    note(&format!("radio data: {summary}"));
                    parts.push(summary);
                }
                Err(e) => {
                    let why = format!("radio-data-{slot}: no result ({e})");
                    note(&why);
                    parts.push(why);
                }
            }
        }
        }
    }

    for (label, pid) in &started {
        if !alive(*pid) {
            let why = format!("{label}: exited right after starting");
            note(&why);
            parts.push(why);
        }
    }

    let report = parts.join("; ");
    note(&format!("baseband start finished: {report}"));
    let pids = started.iter().map(|(_, pid)| *pid).chain(data_pids.iter().copied()).collect();
    Outcome { ok: true, report, pids, modem: Some(modem_path), modem_started: modem_was_offline && modem_running }
}

/// A program's current SELinux label, for checking that it took the
/// domain the service manager's access rules expect.
fn selinux_context(pid: u32) -> String {
    fs::read_to_string(format!("/proc/{pid}/attr/current")).map(|s| s.trim().to_string()).unwrap_or_default()
}

/// The binder devices a program has open, so the log says which directory
/// it talks to when its services do not appear.
fn binder_files(pid: u32) -> Vec<String> {
    let mut files = Vec::new();
    let Ok(entries) = fs::read_dir(format!("/proc/{pid}/fd")) else { return files };
    for entry in entries.flatten() {
        if let Ok(target) = fs::read_link(entry.path()) {
            let target = target.to_string_lossy().into_owned();
            if target.contains("binder") && !files.contains(&target) {
                files.push(target);
            }
        }
    }
    files.sort();
    files
}

/// A short reading of one data probe's key/value file.
fn data_summary(slot: u32, text: &str) -> String {
    let mut fields = HashMap::new();
    for line in text.lines() {
        if let Some((key, value)) = line.split_once('=') {
            fields.insert(key, value);
        }
    }
    let get = |key: &str| fields.get(key).copied().unwrap_or("");
    format!(
        "slot {slot} data: sim={} registered={} rat={} responded={} error={} cause={} ifname={}",
        get("sim_ready"),
        get("data_registered"),
        get("rat"),
        get("responded"),
        get("error"),
        get("cause"),
        get("ifname")
    )
}

/// One qcrild's process state, file descriptors, and thread wait points, for
/// telling a broken QMI bring-up from a callback that simply was not called.
fn qcrild_state(pid: u32, label: &str, when: &str) {
    let status = match fs::read_to_string(format!("/proc/{pid}/status")) {
        Ok(text) => text,
        Err(e) => {
            note(&format!("{label} state at {when} could not be read: {e}"));
            return;
        }
    };
    let find = |key: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(key))
            .map(|line| line.trim().to_string())
            .unwrap_or_default()
    };
    note(&format!(
        "{label} at {when}: state={} threads={} uid={} gid={}",
        find("State:"),
        find("Threads:"),
        find("Uid:"),
        find("Gid:")
    ));
    let mut fds = Vec::new();
    if let Ok(entries) = fs::read_dir(format!("/proc/{pid}/fd")) {
        for entry in entries.flatten() {
            if let Ok(target) = fs::read_link(entry.path()) {
                fds.push(target.to_string_lossy().into_owned());
            }
        }
    }
    fds.sort();
    fds.dedup();
    note(&format!("{label} at {when} fds: {}", fds.join(", ")));
    let mut tasks = Vec::new();
    if let Ok(entries) = fs::read_dir(format!("/proc/{pid}/task")) {
        for entry in entries.flatten() {
            if let Ok(tid) = entry.file_name().to_string_lossy().parse::<u32>() {
                tasks.push(tid);
            }
        }
    }
    tasks.sort_unstable();
    for tid in tasks {
        let task = format!("/proc/{pid}/task/{tid}");
        let comm = fs::read_to_string(format!("{task}/comm")).unwrap_or_default().trim().to_string();
        let wchan = fs::read_to_string(format!("{task}/wchan")).unwrap_or_default().trim().to_string();
        note(&format!("{label} at {when} thread {tid} {comm} wchan={wchan}"));
        if tid == pid || comm.contains("qmi") || comm.contains("qcril") || comm.contains("main") {
            match fs::read_to_string(format!("{task}/stack")) {
                Ok(stack) => {
                    for line in stack.lines() {
                        note(&format!("{label} at {when} thread {tid} stack: {}", line.trim()));
                    }
                }
                Err(e) => note(&format!("{label} at {when} thread {tid} stack unavailable: {e}")),
            }
        }
    }
}

fn vendor_directory_interface() -> Result<String> {
    let binder = skyward_binder::driver::Binder::vendor()?;
    let directory = binder.directory()?;
    skyward_binder::service::interface(&directory)
}

/// Ask the kernel's QRTR name service what QMI services the modem (and the
/// other remote processors) actually announced. qcrild can only initialise
/// its QMI clients against services that are present here.
fn qrtr_lookup_output(libraries: &str) -> Option<String> {
    let path = "/vendor/bin/qrtr-lookup";
    if !Path::new(path).exists() {
        return None;
    }
    let mut cmd = Command::new(path);
    environment(&mut cmd, libraries);
    // environment() points stdout at the recovery log. output() only
    // captures pipes that were not already redirected, so put the pipes
    // back explicitly; without this the wait loop always reads an empty
    // service list.
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    match cmd.output() {
        Ok(out) if out.status.success() => Some(String::from_utf8_lossy(&out.stdout).into_owned()),
        _ => None,
    }
}

fn log_qrtr_services(libraries: &str, when: &str) {
    let path = "/vendor/bin/qrtr-lookup";
    if !Path::new(path).exists() {
        note(&format!("qrtr-lookup missing at {when}"));
        return;
    }
    let mut cmd = Command::new(path);
    environment(&mut cmd, libraries);
    match cmd.output() {
        Ok(out) => {
            note(&format!("qrtr-lookup at {when}: status {:?}", out.status));
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines().take(200) {
                note(&format!("qrtr-lookup at {when}: {line}"));
            }
            let errors = String::from_utf8_lossy(&out.stderr);
            for line in errors.lines().take(20) {
                note(&format!("qrtr-lookup at {when} stderr: {line}"));
            }
        }
        Err(e) => note(&format!("qrtr-lookup at {when} could not run: {e}")),
    }
}

fn vendor_services(installed_sdk: u32) -> Result<Vec<String>> {
    let binder = skyward_binder::driver::Binder::vendor()?;
    skyward_binder::service::names_with_sdk(&binder, installed_sdk)
}

/// The radio services the phone's service directories now hold. qcrild
/// adds them to the vendor directory, as a vendor AIDL program; the
/// recovery's own directory is checked too for a service that lands there.
fn radio_services(installed_sdk: u32) -> Vec<String> {
    let mut names = Vec::new();
    if let Ok(binder) = skyward_binder::driver::Binder::open()
        && let Ok(list) = skyward_binder::service::names(&binder)
    {
        names.extend(list);
    }
    if let Ok(binder) = skyward_binder::driver::Binder::vendor()
        && let Ok(list) = skyward_binder::service::names_with_sdk(&binder, installed_sdk)
    {
        names.extend(list);
    }
    names.sort();
    names.dedup();
    names.into_iter().filter(|name| name.contains("radio") || name.contains("qcril")).collect()
}

/// Wait until a folder the started program makes an entry in has one, at
/// most for `within`. A program that does not make one still leaves the
/// rest of the start to run.
fn wait_for_any(parent: &str, within: Duration) {
    let until = Instant::now() + within;
    while Instant::now() < until {
        if fs::read_dir(parent).ok().is_some_and(|mut entries| entries.next().is_some()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn modem_disabled() -> bool {
    // The phone's own init checks these before starting qcrild. They are
    // the only sign a recovery has that the modem is not meant to be used.
    if skyward_sys::prop("ro.boot.vendor.qspa").as_deref() == Some("true") {
        return skyward_sys::prop("ro.boot.vendor.qspa.modem").as_deref() == Some("disabled");
    }
    match fs::read_to_string("/sys/devices/soc0/modem") {
        Ok(text) => matches!(text.trim(), "0x1" | "0xff"),
        Err(_) => false,
    }
}

fn find_modem() -> Result<(PathBuf, String)> {
    let entries = fs::read_dir(REMOTE_PROC).with_context(|| format!("read {REMOTE_PROC}"))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = fs::read_to_string(path.join("name")).unwrap_or_default();
        let name = name.trim().to_string();
        if name.contains("mss") || name == "remoteproc-modem" {
            return Ok((path, name));
        }
    }
    anyhow::bail!("no modem processor (remoteproc-mss) is there")
}

/// The accounts the phone's own files give the programs. A recovery has no
/// account list of its own, and a program started as root would leave the
/// radio's files owned by the wrong account.
fn accounts() -> HashMap<String, u32> {
    let files: Vec<&str> = skyward_sys::ueventd::PASSWD_FILES.iter().chain(skyward_sys::ueventd::GROUP_FILES.iter()).copied().collect();
    skyward_sys::ueventd::accounts(&files)
}

fn id(known: &HashMap<String, u32>, name: &str, fallback: u32) -> u32 {
    skyward_sys::ueventd::account(known, name).unwrap_or(fallback)
}

struct Credentials {
    uid: u32,
    groups: Vec<u32>,
    caps: u64,
}

impl Credentials {
    fn system(known: &HashMap<String, u32>) -> Credentials {
        let mut groups = Vec::new();
        for name in ["system", "readproc"] {
            if let Some(id) = skyward_sys::ueventd::account(known, name)
                && !groups.contains(&id)
            {
                groups.push(id);
            }
        }
        Credentials { uid: id(known, "system", 1000), groups, caps: 0 }
    }

    fn radio(known: &HashMap<String, u32>) -> Credentials {
        let mut groups = Vec::new();
        for name in QCRILD_GROUPS {
            if let Some(id) = skyward_sys::ueventd::account(known, name)
                && !groups.contains(&id)
            {
                groups.push(id);
            }
        }
        let caps = QCRILD_CAPABILITIES
            .iter()
            .filter_map(|name| skyward_config::capability(name))
            .fold(0u64, |mask, bit| mask | 1u64 << bit);
        Credentials { uid: id(known, "radio", 1001), groups, caps }
    }
}

fn prctl(option: libc::c_int, a: libc::c_ulong, b: libc::c_ulong) -> io::Result<()> {
    if unsafe { libc::prctl(option, a, b, 0 as libc::c_ulong, 0 as libc::c_ulong) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Make `mask` the capabilities of the child after it changes account, and
/// hand them through the exec as the phone's init does.
fn set_capabilities(mask: u64) -> io::Result<()> {
    #[repr(C)]
    struct Header {
        version: u32,
        pid: libc::c_int,
    }
    #[repr(C)]
    struct Sets {
        effective: u32,
        permitted: u32,
        inheritable: u32,
    }
    let half = |bits: u32| Sets { effective: bits, permitted: bits, inheritable: bits };
    let header = Header { version: CAPABILITY_VERSION_3, pid: 0 };
    let sets = [half(mask as u32), half((mask >> 32) as u32)];
    if unsafe { libc::syscall(libc::SYS_capset, &header, sets.as_ptr()) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Make the folders and the prebuilt qcril databases the phone's own init
/// makes before the radio starts. A file that is already there is left as
/// the installed system last wrote it.
fn is_radio_property(name: &str) -> bool {
    name == "ro.vendor.oplus.market.name"
        || name == "ro.vendor.oplus.radio.project"
        || name == "ro.boot.wificountrycode"
        || name == "ril.subscription.types"
        || name.starts_with("ro.vendor.oplus.radio.")
        || name.starts_with("persist.radio.")
        || name.starts_with("persist.vendor.radio.")
        || name.starts_with("persist.vendor.oplus.radio.")
        || name.starts_with("persist.sys.oplus.radio.")
}

/// The installed ColorOS has radio/region properties in its ODM/VENDOR
/// build.prop files and persistent values in /data/property. Recovery's
/// property service starts before /data is decrypted and before ODM is
/// mounted, so qcrild here sees neither. With r93's /dev/vndbinder fix the
/// qtiPeripheralMgr path no longer aborts on these properties, so adopt the
/// full radio set now; persistent values win over build.prop defaults.
fn adopt_radio_properties() {
    let mut changed = 0usize;
    let mut considered = 0usize;
    let slot = skyward_vab::current_slot().ok().flatten();
    if let Some(slot) = slot {
        match skyward_info::installed_props(slot) {
            Ok(props) => {
                for (name, value) in &props {
                    if !is_radio_property(name) {
                        continue;
                    }
                    considered += 1;
                    if skyward_sys::prop(name).as_deref() == Some(value.as_str()) {
                        continue;
                    }
                    match skyward_sys::set_prop(name, value) {
                        Ok(()) => changed += 1,
                        Err(e) => note(&format!("could not adopt radio property {name}: {e:#}")),
                    }
                }
            }
            Err(e) => note(&format!("could not read the installed radio properties: {e:#}")),
        }
    } else {
        note("no current slot to read the installed radio properties from");
    }
    if let Ok(entries) = fs::read_dir("/data/property") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !is_radio_property(&name) {
                continue;
            }
            let Ok(value) = fs::read_to_string(entry.path()) else { continue };
            let value = value.trim_end_matches(['\n', '\0']);
            considered += 1;
            if skyward_sys::prop(&name).as_deref() == Some(value) {
                continue;
            }
            match skyward_sys::set_prop(&name, value) {
                Ok(()) => changed += 1,
                Err(e) => note(&format!("could not adopt persistent radio property {name}: {e:#}")),
            }
        }
    }
    note(&format!(
        "radio properties: considered={considered} changed={changed} market={:?} project={:?} mbn_path={:?} stack_id={:?} global_regionlock={:?} wificountry={:?}",
        skyward_sys::prop("ro.vendor.oplus.market.name"),
        skyward_sys::prop("ro.vendor.oplus.radio.project"),
        skyward_sys::prop("persist.vendor.radio.mbn_path"),
        skyward_sys::prop("persist.vendor.radio.stack_id"),
        skyward_sys::prop("persist.sys.oplus.radio.globalregionlock"),
        skyward_sys::prop("ro.boot.wificountrycode"),
    ));
}

fn xml_tag<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let start = xml.find(&open)? + open.len();
    let rest = &xml[start..];
    let end = rest.find(&close)?;
    let value = &rest[..end];
    if value.is_empty() || value.contains('<') || value.contains('>') {
        return None;
    }
    Some(value)
}

/// AERA's OnePlus 13 (SM8750) reads the existing feature record from
/// oplusreserve1 and hands it to `/dev/mdmfeature` before the modem starts.
/// The normal system's OEM utility does the same; recovery's own init does
/// not. Without it DMS returns no IMEI, and some Oplus modem features are
/// not initialised. This only copies the record; it never writes the NV
/// partition or runs the stock NV-writing utility.
fn load_oem_modem_features() {
    const PARTITION: &str = "/dev/block/bootdevice/by-name/oplusreserve1";
    const SIZE: usize = 12 * 1024;
    let mut file = match fs::File::open(PARTITION) {
        Ok(file) => file,
        Err(e) => {
            note(&format!("could not open {PARTITION} for the modem feature record: {e}"));
            return;
        }
    };
    let mut chosen: Option<Vec<u8>> = None;
    let mut chosen_offset = 0u64;
    for offset in [0x493000u64, 0x46a000u64] {
        let mut record = vec![0u8; SIZE];
        if file.seek(SeekFrom::Start(offset)).is_ok() && file.read_exact(&mut record).is_ok() {
            let Some(end) = record.iter().position(|&byte| byte == 0) else { continue };
            let Ok(xml) = std::str::from_utf8(&record[..end]) else { continue };
            let Some(feature) = xml_tag(xml, "mdmfeature") else { continue };
            let Some(emmcid) = xml_tag(xml, "emmcid") else { continue };
            let Some(svn) = xml_tag(xml, "imeiSv") else { continue };
            if feature != "true"
                || emmcid.is_empty()
                || emmcid.len() > 32
                || !emmcid.bytes().all(|b| b.is_ascii_digit())
                || svn.is_empty()
                || svn.len() > 2
                || !svn.bytes().all(|b| b.is_ascii_digit())
            {
                continue;
            }
            note(&format!(
                "modem feature record: offset={offset:#x} bytes={} emmcid_len={} imeiSv_len={}",
                end, emmcid.len(), svn.len()
            ));
            chosen = Some(record[..end + 1].to_vec());
            chosen_offset = offset;
            break;
        }
    }
    let Some(record) = chosen else {
        note("no valid modem feature record found in oplusreserve1; leaving /dev/mdmfeature empty");
        return;
    };
    let mut target = match OpenOptions::new().write(true).open("/dev/mdmfeature") {
        Ok(target) => target,
        Err(e) => {
            note(&format!("could not open /dev/mdmfeature (record offset {chosen_offset:#x}): {e}"));
            return;
        }
    };
    use std::io::Write;
    if let Err(e) = target.write_all(&record) {
        note(&format!("could not write the modem feature record: {e}"));
    } else {
        note("wrote the installed modem feature record to /dev/mdmfeature before the modem starts");
    }
}

fn prepare(known: &HashMap<String, u32>) -> Result<()> {
    let radio = id(known, "radio", 1001);
    let system = id(known, "system", 1000);
    adopt_radio_properties();
    // qcrild reads sys.oplus_boot_mode and has an explicit FTM branch. A
    // custom recovery starts this vendor init's normal boot-mode setup
    // before that setup runs, so the property is empty/recovery while the
    // modem is expected to act as a normal system. Tell qcrild the normal
    // mode before any radio process starts; leave a log of the old value.
    let boot_mode = skyward_sys::prop("sys.oplus_boot_mode");
    match skyward_sys::set_prop("sys.oplus_boot_mode", "normal") {
        Ok(()) => note(&format!("set sys.oplus_boot_mode=normal before qcrild (was {boot_mode:?})")),
        Err(e) => note(&format!("could not set sys.oplus_boot_mode=normal (was {boot_mode:?}): {e:#}")),
    }
    // libdsi (loaded into qcrild) needs the installed system's
    // /system/vendor view (dsi_config.xml and the vendor libraries its
    // QMI data path reaches). The installed system has /system/vendor ->
    // /vendor; a recovery's /system is its own ramdisk and has no such link.
    let vendor = Path::new("/vendor");
    let system_vendor = Path::new("/system/vendor");
    if fs::symlink_metadata(system_vendor).is_err() && vendor.is_dir() {
        match std::os::unix::fs::symlink(vendor, system_vendor) {
            Ok(()) => note("linked /system/vendor -> /vendor for libdsi"),
            Err(e) => note(&format!("could not link /system/vendor -> /vendor: {e}")),
        }
    }
    // The stock fstab mounts oplusreserve2 at /mnt/vendor/oplusreserve.
    // /mnt/vendor/oplusreserve/radio holds Oplus radio's operator/eSIM
    // configuration. Recovery's mount table here does not include it, so
    // qcrild sees an empty directory instead of the phone's settings.
    match skyward_block::fstab::mount("oplusreserve2") {
        Ok(at) => note(&format!("oplusreserve2 is mounted on {}", at.display())),
        Err(e) => note(&format!("oplusreserve2 could not be mounted: {e:#}")),
    }
    // RF calibration and other modem files are reached as /persist by
    // vendor programs. The recovery mounts the block at /mnt/vendor/persist
    // but does not give it the stock /persist name.
    let persist = Path::new("/persist");
    let persist_mount = Path::new("/mnt/vendor/persist");
    if fs::symlink_metadata(persist).is_err() && persist_mount.is_dir() {
        match std::os::unix::fs::symlink(persist_mount, persist) {
            Ok(()) => note("linked /persist -> /mnt/vendor/persist"),
            Err(e) => note(&format!("could not link /persist -> /mnt/vendor/persist: {e}")),
        }
    }
    // qcrild sets these two to false when it reaches its QMI-capable init.
    // They are read-only, so its property_set fails; set them once before
    // any qcrild starts, so later readers see the values it wanted.
    for (name, value) in [("ro.vendor.ril.svlte1x", "false"), ("ro.vendor.ril.svdo", "false")] {
        match skyward_sys::prop(name) {
            Some(now) if now == value => note(&format!("{name} is already {now:?}")),
            Some(now) => note(&format!("{name} is already {now:?}; cannot change it to {value:?}")),
            None => match skyward_sys::set_prop(name, value) {
                Ok(()) => note(&format!("set {name}={value} before qcrild")),
                Err(e) => note(&format!("could not set {name}: {e:#}")),
            },
        }
    }
    ensure_dir("/dev/socket/nicmd", 0o750, radio, radio)?;
    ensure_dir("/dev/socket/qcrild", 0o750, radio, radio)?;
    // init.qcom.rc makes this before qcrild. QtiBusSocketTransport's
    // clientLoop connects to /dev/socket/qmux_radio/ril_ipc; without the
    // directory qcrild's QtiBus peer cannot bind and the client aborts.
    ensure_dir("/dev/socket/qmux_radio", 0o2770, radio, radio)?;
    ensure_dir("/data/vendor", 0o771, system, system)?;
    ensure_dir("/data/vendor/radio", 0o770, system, radio)?;
    ensure_dir("/data/vendor/modem_config", 0o570, radio, 0)?;
    ensure_dir("/data/vendor/connectivity", 0o771, radio, radio)?;
    ensure_dir("/data/vendor/nicmd", 0o2750, radio, system)?;
    ensure_dir("/data/vendor/ipa", 0o770, radio, radio)?;

    let _ = fs::remove_file("/data/vendor/radio/shmbus");
    for (from, to) in [
        ("/vendor/radio/qcril_database/qcril.db", "/data/vendor/radio/qcril_prebuilt.db"),
        ("/vendor/radio/qcril_database/qcrilNr.db", "/data/vendor/radio/qcrilNr_prebuilt.db"),
        ("/vendor/etc/qcril_database/qcrilNr.db", "/data/vendor/radio/qcrilNr_prebuilt.db"),
    ] {
        if Path::new(to).exists() || !Path::new(from).exists() {
            continue;
        }
        if let Ok(data) = fs::read(from) {
            write_owned(to, &data, 0o660, radio, radio)?;
        }
    }
    if !Path::new("/data/vendor/radio/prebuilt_db_support").exists() {
        ensure_file("/data/vendor/radio/prebuilt_db_support", b"1", 0o400, radio, radio)?;
    }
    if !Path::new("/data/vendor/radio/db_check_done").exists() {
        ensure_file("/data/vendor/radio/db_check_done", b"0", 0o660, radio, radio)?;
    }
    if !Path::new("/data/vendor/nicmd/nicm_recovery").exists() {
        ensure_file("/data/vendor/nicmd/nicm_recovery", b"", 0o660, radio, radio)?;
    }
    load_oem_modem_features();
    prepare_modem_config(radio)?;
    Ok(())
}

/// Copy the modem's MCFG tree and version file from the modem partition to
/// `/data/vendor/modem_config`, as the phone's init.qcom.sh does, and mark
/// the copy complete. qcrild checks `/data/vendor/radio/copy_complete`
/// before it initialises its QMI clients; leaving the flag at zero stalls
/// that initialisation.
fn count_children(path: &Path) -> usize {
    fs::read_dir(path).map(|entries| entries.flatten().count()).unwrap_or(0)
}

/// A short, bounded description of a directory's first entries and how many
/// entries it holds; enough to tell files, directories and symlinks apart in
/// the recovery log without dumping a firmware tree.
fn describe_tree(path: &Path) -> String {
    let Ok(entries) = fs::read_dir(path) else {
        return format!("{}: missing", path.display());
    };
    let mut all: Vec<_> = entries.flatten().collect();
    all.sort_by_key(|e| e.file_name());
    let total = all.len();
    let mut items = Vec::new();
    for entry in all.iter().take(12) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = match entry.file_type() {
            Ok(t) if t.is_dir() => "dir",
            Ok(t) if t.is_file() => "file",
            Ok(t) if t.is_symlink() => "link",
            _ => "other",
        };
        items.push(format!("{name}({kind})"));
    }
    format!("{}: {} entries [{}]", path.display(), total, items.join(", "))
}

fn prepare_modem_config(radio: u32) -> Result<()> {
    let configs = Path::new("/vendor/firmware_mnt/image/modem_pr/mcfg/configs");
    let ver_src = Path::new("/vendor/firmware_mnt/verinfo/ver_info.txt");
    let ota_src = Path::new("/vendor/firmware_mnt/image/modem_pr/mbn_ota.txt");
    let dest = Path::new("/data/vendor/modem_config");
    if !configs.is_dir() {
        anyhow::bail!("the firmware's MCFG configs are not at {}", configs.display());
    }
    let want = fs::read(ver_src).ok();
    let have = fs::read(dest.join("ver_info.txt")).ok();
    let recopy = match (&want, &have) {
        (Some(want), Some(have)) => want != have,
        (Some(_), None) => true,
        (None, None) => true,
        (None, Some(_)) => false,
    } || !dest.join("mcfg_hw").is_dir()
        || !dest.join("mcfg_sw").is_dir();
    if recopy {
        if let Ok(entries) = fs::read_dir(dest) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    let _ = fs::remove_dir_all(&path);
                } else {
                    let _ = fs::remove_file(&path);
                }
            }
        }
        copy_children(configs, dest, radio)?;
        if let Some(data) = &want {
            write_owned(&dest.join("ver_info.txt").display().to_string(), data, 0o644, radio, 0)?;
        }
        if ota_src.is_file() {
            let data = fs::read(ota_src)?;
            write_owned(&dest.join("mbn_ota.txt").display().to_string(), &data, 0o644, radio, 0)?;
        }
    }
    note(&format!(
        "modem config layout: source={} dest={} mcfg_hw={} mcfg_sw={}",
        describe_tree(&configs),
        describe_tree(&dest),
        count_children(&dest.join("mcfg_hw")),
        count_children(&dest.join("mcfg_sw")),
    ));
    if !dest.join("ver_info.txt").is_file() {
        anyhow::bail!("the modem config has no ver_info.txt after the copy");
    }
    // init.qcom.sh sets this property after the copy and init's property
    // action writes copy_complete=1. A recovery init does not run that
    // action, so write the flag and the property here.
    match skyward_sys::set_prop("ro.vendor.ril.mbn_copy_completed", "1") {
        Ok(()) => note("set ro.vendor.ril.mbn_copy_completed=1"),
        Err(e) => note(&format!("could not set ro.vendor.ril.mbn_copy_completed: {e:#}")),
    }
    ensure_file("/data/vendor/radio/copy_complete", b"1", 0o660, radio, radio)?;
    note(&format!(
        "modem config ready: version={} recopy={recopy}",
        String::from_utf8_lossy(&want.unwrap_or_default()).trim()
    ));
    Ok(())
}

fn copy_children(source: &Path, target: &Path, radio: u32) -> Result<()> {
    for entry in fs::read_dir(source).with_context(|| format!("read {}", source.display()))? {
        let entry = entry?;
        copy_entry(&entry.path(), &target.join(entry.file_name()), radio)?;
    }
    Ok(())
}

fn copy_entry(source: &Path, target: &Path, radio: u32) -> Result<()> {
    let meta = fs::metadata(source).with_context(|| format!("stat {}", source.display()))?;
    let mode = meta.permissions().mode() & 0o7777;
    if meta.is_dir() {
        ensure_dir(&target.display().to_string(), mode, radio, 0)?;
        copy_children(source, target, radio)
    } else if meta.is_file() {
        let data = fs::read(source).with_context(|| format!("read {}", source.display()))?;
        write_owned(&target.display().to_string(), &data, mode, radio, 0)
    } else {
        Ok(())
    }
}

fn ensure_dir(path: &str, mode: u32, uid: u32, gid: u32) -> Result<()> {
    fs::create_dir_all(path).with_context(|| format!("make {path}"))?;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).with_context(|| format!("set the mode of {path}"))?;
    chown(path, uid, gid)
}

fn ensure_file(path: &str, data: &[u8], mode: u32, uid: u32, gid: u32) -> Result<()> {
    write_owned(path, data, mode, uid, gid)
}

fn write_owned(path: &str, data: &[u8], mode: u32, uid: u32, gid: u32) -> Result<()> {
    fs::write(path, data).with_context(|| format!("write {path}"))?;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).with_context(|| format!("set the mode of {path}"))?;
    chown(path, uid, gid)
}

fn chown(path: &str, uid: u32, gid: u32) -> Result<()> {
    let c = CString::new(path)?;
    if unsafe { libc::chown(c.as_ptr(), uid, gid) } != 0 {
        return Err(io::Error::last_os_error()).with_context(|| format!("give {path} to {uid}:{gid}"));
    }
    Ok(())
}

/// A folder with only the installed system's `libc++.so` in it. Vendor
/// programs keep the vendor's `libbinder` and friends, but the system
/// `liblog` beside them was built with the system `libc++`.
fn vendor_library_dir() -> String {
    let dir = format!("{}/vndservicemanager-libs", skyward_sys::RUN);
    if let Err(e) = fs::create_dir_all(&dir) {
        note(&format!("could not make {dir}: {e}"));
        return dir;
    }
    let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o755));
    let from = "/mnt/system/system/lib64/libc++.so";
    let to = format!("{dir}/libc++.so");
    if Path::new(from).is_file() {
        let _ = fs::remove_file(&to);
        if let Err(e) = std::os::unix::fs::symlink(from, &to) {
            note(&format!("could not point {to} at {from}: {e}"));
        }
    } else {
        note(&format!("the installed system has no {from}"));
    }
    dir
}

/// A folder of symlinks to the installed system's matching binder and
/// logging libraries, so the vendor programs do not take the older vendor
/// `libc++.so` and `libbinder.so` beside a system `liblog.so`. The folder
/// is put before every other library folder.
fn system_library_dir() -> String {
    let dir = format!("{}/cellular-libs", skyward_sys::RUN);
    if let Err(e) = fs::create_dir_all(&dir) {
        note(&format!("could not make {dir}: {e}"));
        return dir;
    }
    let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o755));
    for name in SYSTEM_LIBRARIES {
        let from = format!("/mnt/system/system/lib64/{name}");
        let to = format!("{dir}/{name}");
        if !Path::new(&from).is_file() {
            note(&format!("the installed system has no {from}"));
            continue;
        }
        let _ = fs::remove_file(&to);
        if let Err(e) = std::os::unix::fs::symlink(&from, &to) {
            note(&format!("could not point {to} at {from}: {e}"));
        }
    }
    dir
}

/// Mount the installed system's runtime and tethering bundles where the
/// linker expects them, if they are not open already.
fn mount_bundles() {
    for name in ["com.android.runtime", "com.android.tethering"] {
        match crate::secure::bundle(name) {
            Ok(Some(at)) => note(&format!("{name} is mounted at {}", at.display())),
            Ok(None) => note(&format!("the installed system carries no {name}")),
            Err(e) => note(&format!("{name} could not be mounted: {e:#}")),
        }
    }
}

/// The library folders the radio and nicmd need: the matching system group
/// first, then the vendor's own, then the installed system and the bundles
/// qcrild and its libraries were built against. `/system` in a recovery is
/// the recovery's, not the installed system's, so the installed system's
/// libraries are named directly; the packages are mounted where Android
/// mounts them.
fn libraries() -> String {
    mount_bundles();
    let mut paths: Vec<String> = vec![system_library_dir()];
    paths.extend(library_tail());
    paths.join(":")
}

/// Vendor AIDL programs keep the vendor's own binder group, with only the
/// system `libc++` first to match the system `liblog`.
fn vendor_libraries() -> String {
    let mut paths: Vec<String> = vec![vendor_library_dir()];
    paths.extend(library_tail());
    paths.join(":")
}

/// The installed system's service directory, though it runs on the vendor
/// binder, is built as the system directory: it loads the platform service
/// contexts, not `/vendor/etc/selinux/vndservice_contexts`. Add the vendor
/// names to the recovery's platform list so services such as the
/// peripheral manager can be registered and found.
fn add_vnd_service_contexts() {
    let from = "/vendor/etc/selinux/vndservice_contexts";
    let into = "/system/etc/selinux/plat_service_contexts";
    let Ok(source) = fs::read_to_string(from) else {
        note(&format!("could not read {from}"));
        return;
    };
    let Ok(existing) = fs::read_to_string(into) else {
        note(&format!("could not read {into}"));
        return;
    };
    let names: HashSet<&str> = existing.lines().filter_map(|line| line.split_whitespace().next()).collect();
    let extra: Vec<&str> = source
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter(|line| line.split_whitespace().next().is_some_and(|name| !names.contains(name)))
        .collect();
    if extra.is_empty() {
        note(&format!("{into} already held the vendor service names"));
        return;
    }
    let mut merged = existing;
    if !merged.ends_with('\n') {
        merged.push('\n');
    }
    for line in &extra {
        merged.push_str(line);
        merged.push('\n');
    }
    match fs::write(into, merged) {
        Ok(()) => note(&format!("added {} vendor service names to {into}", extra.len())),
        Err(e) => note(&format!("could not write {into}: {e}")),
    }
}

/// The same for qcrild: a copy in /system gives it the installed system's
/// libbinder and libbinder_ndk instead of the recovery's older copies.
fn qcrild_binary() -> &'static str {
    match fs::copy(QCRILD, QCRILD_RUN) {
        Ok(_) => {
            match fs::set_permissions(QCRILD_RUN, fs::Permissions::from_mode(0o755)) {
                Ok(()) => {
                    note(&format!("qcrild copied to {QCRILD_RUN} for its own linker namespace"));
                    QCRILD_RUN
                }
                Err(e) => {
                    note(&format!("could not make {QCRILD_RUN} executable: {e}"));
                    QCRILD
                }
            }
        }
        Err(e) => {
            note(&format!("could not copy qcrild to {QCRILD_RUN}: {e}"));
            QCRILD
        }
    }
}

/// run from /system so the linker gives it the system namespace, where the
/// installed system's libraries can be reached; a vendor binary keeps the
/// vendor namespace and falls back to the recovery's own old libbinder.
fn pm_service_binary() -> &'static str {
    let copy = "/system/bin/pm-service";
    match fs::copy(PM_SERVICE, copy) {
        Ok(_) => {
            match fs::set_permissions(copy, fs::Permissions::from_mode(0o755)) {
                Ok(()) => {
                    note(&format!("pm-service copied to {copy} for its own linker namespace"));
                    copy
                }
                Err(e) => {
                    note(&format!("could not make {copy} executable: {e}"));
                    PM_SERVICE
                }
            }
        }
        Err(e) => {
            note(&format!("could not copy pm-service to {copy}: {e}"));
            PM_SERVICE
        }
    }
}

/// The installed system's programs at the first stage ask for their own
/// loader under /system/bin/bootstrap, which a recovery does not carry.
/// The installed system's manager is one of them; give it the runtime
/// bundle's loader, as the phone's own recovery does for its key programs.
fn ensure_bootstrap_loader() {
    let loader = Path::new("/system/bin/bootstrap/linker64");
    if loader.exists() {
        return;
    }
    let from = Path::new("/apex/com.android.runtime/bin/linker64");
    if !from.is_file() {
        note(&format!("the runtime bundle has no {}", from.display()));
        return;
    }
    let dir = loader.parent().expect("the loader is in a directory");
    if let Err(e) = fs::create_dir_all(dir) {
        note(&format!("could not make {}: {e}", dir.display()));
        return;
    }
    let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o755));
    match std::os::unix::fs::symlink(from, loader) {
        Ok(()) => note(&format!("{} points at {}", loader.display(), from.display())),
        Err(e) => note(&format!("could not point {} at {}: {e}", loader.display(), from.display())),
    }
}

/// The Android version the installed system was built as, read from its
/// own build.prop. The recovery is older; the two service managers number
/// their methods differently.
fn installed_sdk() -> u32 {
    if let Ok(text) = fs::read_to_string("/mnt/system/system/build.prop") {
        for line in text.lines() {
            if let Some(value) = line.strip_prefix("ro.build.version.sdk=")
                && let Ok(sdk) = value.trim().parse()
            {
                return sdk;
            }
        }
    }
    35
}

fn library_tail() -> Vec<String> {
    let mut paths: Vec<String> = Vec::new();
    for dir in [
        "/vendor/lib64",
        "/odm/lib64",
        "/mnt/system/system/lib64",
        "/mnt/system/system_ext/lib64",
        "/mnt/product/lib64",
        // OPLUS keeps parts of its radio stack in these partitions; the
        // installed system's radio finds them where its init mounts them.
        "/my_product/lib64",
        "/my_stock/lib64",
        "/my_heytap/lib64",
        "/my_bigball/lib64",
        "/my_carrier/lib64",
        "/my_company/lib64",
        "/my_engineering/lib64",
        "/my_region/lib64",
        "/my_preload/lib64",
    ] {
        if Path::new(dir).is_dir() {
            paths.push(dir.to_string());
        }
    }
    match crate::secure::libraries() {
        Ok(Some(at)) => paths.push(at.display().to_string()),
        Ok(None) => {}
        Err(e) => note(&format!("the vendor interface's libraries are not open: {e:#}")),
    }
    for extra in [
        "/apex/com.android.runtime/lib64/bionic",
        "/apex/com.android.runtime/lib64",
        "/apex/com.android.tethering/lib64",
        "/system/lib64",
    ] {
        paths.push(extra.to_string());
    }
    paths
}

/// Ask the kernel for this child's SELinux domain at its next exec, the
/// way the phone's init labels the services it starts. Writing the exec
/// attribute here is what `libselinux`'s `setexeccon` does.
fn set_exec_domain(domain: &str) -> io::Result<()> {
    let path = c"/proc/self/attr/exec";
    let fd = unsafe { libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    let mut bytes = domain.as_bytes().to_vec();
    bytes.push(0);
    let wrote = unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) };
    let error = if wrote < 0 { Some(io::Error::last_os_error()) } else { None };
    unsafe { libc::close(fd) };
    match error {
        Some(e) => Err(e),
        None if wrote as usize == bytes.len() => Ok(()),
        None => Err(io::Error::new(io::ErrorKind::WriteZero, "short write to the exec context")),
    }
}

/// The environment the phone's init gives a vendor program. The recovery's
/// own libraries come first only for what the program itself carries; the
/// vendor's folders hold the libraries and HALs qcrild loads by name.
fn environment(cmd: &mut Command, libraries: &str) {
    cmd.current_dir("/")
        .stdin(Stdio::null())
        .env("PATH", "/sbin:/system/bin:/vendor/bin:/odm/bin")
        .env("ANDROID_ROOT", "/system")
        .env("ANDROID_DATA", "/data")
        .env("TMPDIR", "/tmp")
        .env("LD_LIBRARY_PATH", libraries);
    // Keep what the program writes beside the recovery's own lines, so the
    // log page can show it and the next start can export it.
    if let Ok(log) = OpenOptions::new().create(true).append(true).open(skyward_sys::LOG) {
        let errors = log.try_clone().ok();
        cmd.stdout(Stdio::from(log));
        cmd.stderr(errors.map_or_else(Stdio::null, Stdio::from));
    } else {
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
    }
}

fn spawn(path: &str, args: &[&str], label: &str, who: Option<&Credentials>, libraries: &str, domain: Option<&'static str>) -> Result<u32> {
    let mut cmd = Command::new(path);
    cmd.args(args);
    environment(&mut cmd, libraries);
    if label == "pm-service" {
        cmd.env("LD_PRELOAD", "/system/lib64/libpm_log.so");
    } else if label == "qcrild" || label == "qcrild2" {
        cmd.env(
            "LD_PRELOAD",
            "/system/lib64/libqcrild_binder_init.so:/system/lib64/libqcril_trace.so",
        );
    }
    if let Some(who) = who {
        let groups = who.groups.clone();
        let gid = groups.first().copied().unwrap_or(1001);
        let uid = who.uid;
        let caps = who.caps;
        // Run as radio, as the phone's init does, so the files the radio
        // makes in /data stay the radio's, and keep the capabilities its
        // init grants for the wake lock and the RmNet path.
        unsafe {
            cmd.pre_exec(move || {
                if let Some(domain) = domain {
                    set_exec_domain(domain)?;
                }
                if groups.is_empty() {
                    return Err(io::Error::new(io::ErrorKind::InvalidInput, "no radio groups"));
                }
                if caps != 0 {
                    prctl(libc::PR_SET_KEEPCAPS, 1, 0)?;
                }
                if libc::setgroups(groups.len(), groups.as_ptr()) != 0 {
                    return Err(io::Error::last_os_error());
                }
                if libc::setresgid(gid, gid, gid) != 0 {
                    return Err(io::Error::last_os_error());
                }
                if libc::setresuid(uid, uid, uid) != 0 {
                    return Err(io::Error::last_os_error());
                }
                if caps != 0 {
                    set_capabilities(caps)?;
                    for bit in 0..64u32 {
                        if caps & 1u64 << bit != 0 {
                            prctl(libc::PR_CAP_AMBIENT, libc::PR_CAP_AMBIENT_RAISE as libc::c_ulong, bit as libc::c_ulong)?;
                        }
                    }
                }
                Ok(())
            });
        }
    }
    if who.is_none()
        && let Some(domain) = domain
    {
        unsafe {
            cmd.pre_exec(move || set_exec_domain(domain));
        }
    }
    let mut child = cmd.spawn().with_context(|| format!("start {label} ({path})"))?;
    let pid = child.id();
    let name = label.to_string();
    std::thread::Builder::new().name(name.clone()).spawn(move || {
        let result = child.wait();
        let line = match result {
            Ok(status) => format!("{name} exited: {status}"),
            Err(e) => format!("{name} could not be waited for: {e}"),
        };
        note(&line);
    })?;
    Ok(pid)
}
