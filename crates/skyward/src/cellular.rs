//! The experimental cellular baseband: the modem and the direct QRTR/QMI
//! helper, started only when the page asks.  The helper itself carries the
//! data call (WDS + IPA) and the signal reading; unlike the older qcrild/DSI
//! path it needs no AIDL stack and no setRadioPower.  The qcrild code below
//! is kept in the tree for the older diagnostics and a possible fallback, but
//! the startup and data paths no longer start it: its DSI initial attach
//! competes for the single WAN IPA endpoint and made the data call take tens
//! of seconds.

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
const VNDBINDER: [&str; 2] = ["/dev/vndbinder", "/dev/binderfs/vndbinder"];
const QCRILD_GROUPS: [&str; 10] = ["radio", "cache", "inet", "misc", "audio", "log", "readproc", "wakelock", "oem_2901", "oem_2912"];
const QCRILD_CAPABILITIES: [&str; 3] = ["BLOCK_SUSPEND", "NET_ADMIN", "NET_RAW"];
const RADIO_SERVICES_WAIT: Duration = Duration::from_secs(20);
/// Let qcrild's DSI/QMI clients settle once its radio services appear, before
/// the direct helper opens its own QMI clients.
const RIL_INIT_GRACE: Duration = Duration::from_millis(500);
/// Let a fresh RIL/DSI data call settle before checking that it stayed up.
const RIL_DATA_SETTLE: Duration = Duration::from_secs(2);
const RADIO_PROBE: &str = "/system/bin/skyward-radio";
pub const RIL_STATUS: &str = "/skyward/run/ril-status.txt";
pub const RIL_DATA_STATUS: &str = "/skyward/run/ril-data.status";
pub const RIL_SIGNAL_STATUS: &str = "/skyward/run/ril-signal.status";
const RIL_STOP_STATUS: &str = "/skyward/run/ril-stop.txt";
const PD_MAPPER: &str = "/vendor/bin/pd-mapper";
/// The modem's remote-storage server. The modem reads its persistent files
/// through this QMI service; without it the modem stack does not finish
/// coming up. The phone's init starts it in class core, before qcrild.
const RMT_STORAGE: &str = "/vendor/bin/rmt_storage";
const TFTP_SERVER: &str = "/vendor/bin/tftp_server";
/// The direct QMI helper's latest link and signal reading.
pub const QMI_STATUS: &str = "/skyward/run/qmi-data.status";
/// The signal-only QMI helper's last status, kept while it is paused for
/// qcrild/DSI setup, so the icon and 5G label survive the pause.
const QMI_DATA_HOLD: &str = "/skyward/run/qmi-data.hold";
/// The first data-call probe, built from the installed Android 17 AIDL V3
/// radio interfaces. It asks each slot to bring up China Mobile's `cmnet`.
const QMI_DATA: &str = "/system/bin/skyward-qmi";
/// A read-only probe that waits for the modem's RMTFS and TFTP services.
const STORAGE_READY: &str = "/system/bin/skyward-storage-ready";
const CELLULAR_APN: &str = "cmnet";
/// An optional APN override for the recovery: a property first, then a
/// file in the recovery root or the radio's persistent folder. The stock
/// China Mobile APN remains the fallback.
const APN_FILES: [&str; 3] = ["/skyward/apn", "/data/vendor/radio/skyward-apn", "/persist/skyward-apn"];
/// VINTF-stable callbacks, enable the modem and turn its radio on; still no
/// data call.
const CAPABILITY_VERSION_3: u32 = 0x2008_0522;
/// qcrild loads its modules and its seccomp filter before it adds its AIDL
/// services; the first start can take more than the few seconds a recovery
/// normally waits.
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
    /// The signal-only direct QMI helper's pid, replaced on its own for a
    /// signal read after a SIM data switch; the modem stays running.
    pub qmi: Option<u32>,
    /// The radio_probe client that made the successful RIL setupDataCall.
    /// qcrild cleans its data calls when this client dies, so it is kept
    /// alive for as long as RIL/DSI carries data.
    pub ril_holder: Option<u32>,
    /// qcrild processes for slots 1 and 2, retained so a dead one can be
    /// revived while the radio services are awaited.
    pub qcrild: [Option<u32>; 2],
    /// Which SIM slots were enabled when this baseband was started; a
    /// restart fallback must apply the same slot power state.
    pub sim_enabled: [bool; 2],
    /// The modem processor, and whether this run started it.
    pub modem: Option<PathBuf>,
    pub modem_started: bool,
}

/// What `skyward-radio` wrote about one RIL setupDataCall attempt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RilResult {
    pub slot: u8,
    pub apn: String,
    pub ifname: String,
    pub active: bool,
    pub addresses: Vec<String>,
    pub gateways: Vec<String>,
    pub dns: Vec<String>,
    pub mtu: u32,
    pub responded: bool,
    pub error: i32,
    pub cause: i32,
    pub cid: i32,
    pub modem_enabled: bool,
    pub radio_state: i32,
    pub card_state: i32,
    pub sim_ready: bool,
    pub reg_state: i32,
    pub data_registered: bool,
    pub rat: i32,
    /// The LTE registration says NR is available (5G NSA): the RIL data RAT
    /// stays LTE (the anchor) while Android's own icon is 5G.
    pub nr_indicator: bool,
    pub deactivated: bool,
}

pub enum Event {
    Done(Outcome),
}

pub struct Worker {
    worker: skyward_sys::worker::Worker<Event>,
}

impl Worker {
    pub fn start(data_sim: u8, data_on: bool, sim_enabled: [bool; 2]) -> Result<Worker> {
        let worker = skyward_sys::worker::Worker::start("cellular", move |tell| {
            let outcome = run(data_sim, data_on, sim_enabled);
            tell.tell(Event::Done(outcome));
        })?;
        Ok(Worker { worker })
    }

    /// Change the data SIM on a live RIL/DSI baseband without restarting the
    /// modem and qcrild. A worker is used so the page stays responsive; the
    /// function falls back to a full baseband start if the fast handoff fails.
    pub fn start_switch(outcome: Outcome, data_sim: u8) -> Result<Worker> {
        let worker = skyward_sys::worker::Worker::start("cellular-switch", move |tell| {
            let outcome = switch_ril(outcome, data_sim);
            tell.tell(Event::Done(outcome));
        })?;
        Ok(Worker { worker })
    }

    /// Turn mobile data on for a baseband that is already running: qcrild/DSI
    /// owns the WAN IPA endpoint and carries the data call, while the direct
    /// QMI helper stays signal-only. Neither the modem nor qcrild is
    /// restarted.
    pub fn start_data(outcome: Outcome, data_sim: u8) -> Result<Worker> {
        let worker = skyward_sys::worker::Worker::start("cellular-data", move |tell| {
            let outcome = bring_data(outcome, data_sim);
            tell.tell(Event::Done(outcome));
        })?;
        Ok(Worker { worker })
    }

    /// Re-establish a RIL/DSI data call after the network dropped the old
    /// one while the recovery still holds a stale overlay and qcrild is up.
    pub fn start_data_reconnect(outcome: Outcome, data_sim: u8) -> Result<Worker> {
        let worker = skyward_sys::worker::Worker::start("cellular-data", move |tell| {
            let _ = fs::remove_file(RIL_DATA_STATUS);
            let outcome = bring_data(outcome, data_sim);
            tell.tell(Event::Done(outcome));
        })?;
        Ok(Worker { worker })
    }

    /// Turn mobile data off while keeping the baseband, qcrild/DSI and the
    /// signal-only direct helper running. Only the RIL/DSI data call is
    /// deactivated; a failure falls back to a full baseband start.
    pub fn start_stop_data(outcome: Outcome, data_sim: u8) -> Result<Worker> {
        let worker = skyward_sys::worker::Worker::start("cellular-data-off", move |tell| {
            let outcome = stop_data(outcome, data_sim);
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

/// What a per-SIM power worker reports.
#[derive(Debug, Clone)]
pub enum SimEvent {
    Done { sim: u8, on: bool, ok: bool },
}

/// Power one SIM card slot up or down while the baseband stays running.
pub struct SimWorker {
    worker: skyward_sys::worker::Worker<SimEvent>,
}

impl SimWorker {
    pub fn start(sim: u8, on: bool) -> Result<SimWorker> {
        let sim = sim.clamp(1, 2);
        let worker = skyward_sys::worker::Worker::start("cellular-sim", move |tell| {
            let ok = sim_power(sim, on).is_ok();
            tell.tell(SimEvent::Done { sim, on, ok });
        })?;
        Ok(SimWorker { worker })
    }

    pub fn events(&self) -> Vec<SimEvent> {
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
    let _ = fs::remove_file(QMI_STATUS);
    let _ = fs::remove_file(QMI_DATA_HOLD);
    let _ = fs::remove_file(RIL_DATA_STATUS);
    let _ = fs::remove_file(RIL_SIGNAL_STATUS);
    let _ = fs::remove_file(RIL_STATUS);
    if outcome.modem_started
        && let Some(path) = &outcome.modem
    {
        match fs::write(path.join("state"), "stop") {
            Ok(()) => note(&format!("asked {} to stop", path.display())),
            Err(e) => note(&format!("could not stop {}: {e}", path.display())),
        }
    }
}

/// The data SIM of an active RIL/DSI call, when the overlay says one is up.
pub fn active_ril_sim() -> Option<u8> {
    let text = fs::read_to_string(RIL_DATA_STATUS).ok()?;
    let mut active = false;
    let mut sim = None;
    for line in text.lines() {
        let Some((name, value)) = line.split_once('=') else { continue };
        match name.trim() {
            "active" => active = value.trim() == "1",
            "data_sim" => sim = value.trim().parse::<u8>().ok().filter(|sim| (1..=2).contains(sim)),
            _ => {}
        }
    }
    active.then_some(sim).flatten()
}

/// The DNS servers of the active data call, from the RIL/DSI overlay when it
/// carries the call and from the direct QMI status otherwise. The data call's
/// own servers are used when there is no WLAN.
pub fn active_ril_dns() -> Vec<String> {
    let text = fs::read_to_string(RIL_DATA_STATUS).unwrap_or_default();
    let mut active = false;
    let mut dns1 = None;
    let mut dns2 = None;
    for line in text.lines() {
        let Some((name, value)) = line.split_once('=') else { continue };
        match name.trim() {
            "active" => active = value.trim() == "1",
            "dns1" => dns1 = Some(value.trim().to_string()),
            "dns2" => dns2 = Some(value.trim().to_string()),
            _ => {}
        }
    }
    let mut out = Vec::new();
    if active {
        for value in [dns1, dns2].into_iter().flatten() {
            if value.parse::<std::net::Ipv4Addr>().is_ok() && !out.contains(&value) {
                out.push(value);
            }
        }
    }
    if out.is_empty()
        && let Ok(text) = fs::read_to_string(QMI_STATUS)
        && qmi_status_connected(&text)
    {
        for name in ["dns1", "dns2"] {
            if let Some(value) = qmi_status_field(&text, name)
                && value.parse::<std::net::Ipv4Addr>().is_ok()
                && !out.iter().any(|server| server == value)
            {
                out.push(value.to_string());
            }
        }
    }
    out
}

/// Whether the active data call still owns an IPv4 default route.  The RIL/DSI
/// overlay is checked first; the direct QMI path uses `rmnet_aera`.
pub fn active_ril_route_up() -> bool {
    if let Ok(text) = fs::read_to_string(RIL_DATA_STATUS) {
        let mut active = false;
        let mut ifname = None;
        for line in text.lines() {
            let Some((name, value)) = line.split_once('=') else { continue };
            match name.trim() {
                "active" => active = value.trim() == "1",
                "ifname" => ifname = Some(value.trim().to_string()),
                _ => {}
            }
        }
        if active && ifname.as_deref().is_some_and(default_route_on) {
            return true;
        }
    }
    fs::read_to_string(QMI_STATUS).is_ok_and(|text| qmi_status_connected(&text))
        && default_route_on("rmnet_aera")
}

/// The call id of an active RIL/DSI data call, as written by the RIL path.
pub fn active_ril_cid() -> Option<i32> {
    let text = fs::read_to_string(RIL_DATA_STATUS).ok()?;
    let mut active = false;
    let mut cid = None;
    for line in text.lines() {
        let Some((name, value)) = line.split_once('=') else { continue };
        match name.trim() {
            "active" => active = value.trim() == "1",
            "cid" => cid = value.trim().parse::<i32>().ok(),
            _ => {}
        }
    }
    active.then_some(cid).flatten()
}

/// Move an active RIL data call to the other SIM in place. If the call
/// cannot be handed off, stop the old stack and run the normal full startup.
fn switch_ril(mut outcome: Outcome, data_sim: u8) -> Outcome {
    let (Some(old_sim), Some(cid)) = (active_ril_sim(), active_ril_cid()) else {
        note("ril: no active data call id for a fast switch; starting the baseband again");
        stop(&outcome);
        return run(data_sim, true, outcome.sim_enabled);
    };
    if old_sim == data_sim {
        note(&format!("ril: fast data switch already on slot {data_sim}"));
        return outcome;
    }
    note(&format!("ril: fast data switch {old_sim}->{data_sim}, cid={cid}"));
    let known = accounts();
    let deactivated = deactivate_ril_data(old_sim, cid);
    if deactivated {
        let _ = fs::remove_file(RIL_DATA_STATUS);
        let _ = fs::remove_file(RIL_STATUS);
        if try_ril_data(&known, &mut outcome, data_sim) {
            note(&format!("ril: fast data switch to slot {data_sim} finished"));
            return outcome;
        }
        note("ril: fast data switch setup failed; trying a qcrild restart");
    } else {
        note("ril: fast data switch deactivate failed; trying a qcrild restart");
    }
    // The old qcrild owns the live DSI call but its call map may no longer
    // contain it. Restarting both qcrild instances keeps the modem and the
    // loaded modules up and lets the target qcrild build the new RIL call.
    let installed = installed_sdk();
    let _ = fs::remove_file(RIL_DATA_STATUS);
    let _ = fs::remove_file(RIL_STATUS);
    if restart_qcrild(&known, &mut outcome, installed, data_sim) {
        let _ = fs::remove_file(RIL_DATA_STATUS);
        let _ = fs::remove_file(RIL_STATUS);
        if try_ril_data(&known, &mut outcome, data_sim) {
            note(&format!("ril: qcrild-restart data switch to slot {data_sim} finished"));
            return outcome;
        }
        note("ril: qcrild-restart data switch setup failed; starting the baseband again");
    } else {
        note("ril: qcrild restart produced no target radio service; starting the baseband again");
    }
    stop(&outcome);
    run(data_sim, true, outcome.sim_enabled)
}

/// Keep the signal-only QMI helper's last status across a pause. The RIL
/// overlay reads it later so a QMI 5G reading survives even while the helper
/// is stopped.
fn hold_qmi_data_status() {
    match fs::read_to_string(QMI_STATUS) {
        Ok(text) => {
            if let Err(e) = fs::write(QMI_DATA_HOLD, text) {
                note(&format!("could not keep the QMI status: {e}"));
            }
        }
        Err(e) => note(&format!("could not read the QMI status to keep: {e}")),
    }
}

fn qmi_overlay_status() -> String {
    fs::read_to_string(QMI_DATA_HOLD)
        .or_else(|_| fs::read_to_string(QMI_STATUS))
        .unwrap_or_default()
}

/// Replace only the signal-only direct QMI helper, leaving pd-mapper,
/// rmt_storage, tftp-server and the modem running. The old status file stays
/// until the replacement writes, so the signal icon holds its state across
/// the swap. QMI data is never started here while qcrild/DSI owns the WAN
/// IPA endpoint.
pub fn switch_data(outcome: &mut Outcome, data_sim: u8, data_on: bool) -> Result<()> {
    if data_on && Path::new(RIL_DATA_STATUS).is_file() {
        anyhow::bail!("a RIL data call already owns the data path; restart the radio instead of starting a second data helper");
    }
    if let Some(pid) = outcome.qmi.take() {
        terminate(pid);
        outcome.pids.retain(|p| *p != pid);
    }
    let libraries = libraries();
    let apn = cellular_apn();
    let sim = data_sim.clamp(1, 2).to_string();
    let on = if data_on { "1" } else { "0" };
    let pid = spawn(
        QMI_DATA,
        &[&apn, &sim, on],
        "qmi-data",
        None,
        &libraries,
        Some("u:r:rild:s0"),
    )?;
    note(&format!("qmi-data restarted as pid {pid} for slot {sim} data={on} (modem stayed up)"));
    outcome.qmi = Some(pid);
    outcome.pids.push(pid);
    Ok(())
}

/// Turn data on for an already running baseband by replacing the direct QMI
/// helper with its data mode.  The modem, pd-mapper, storage helpers and both
/// SIM slots stay up; no qcrild/DSI process is involved.
fn bring_data(mut outcome: Outcome, data_sim: u8) -> Outcome {
    let _ = fs::remove_file(QMI_STATUS);
    if let Err(e) = switch_data(&mut outcome, data_sim, true) {
        let why = format!("cellular: direct QMI data did not start: {e:#}");
        note(&why);
        outcome.report.push_str(&format!("; {why}"));
        return outcome;
    }
    if wait_for_qmi_ready(data_sim, true, Duration::from_secs(25)) {
        note(&format!("cellular: direct QMI data is up for slot {data_sim}"));
    } else {
        note(&format!("cellular: direct QMI data did not report ready for slot {data_sim}"));
    }
    outcome
}

/// Turn data off on a running direct-QMI baseband.  The helper is replaced
/// by its signal-only mode, so the modem, the SIMs and the signal reading
/// stay up.  There is no separate RIL/DSI call to deactivate.
fn stop_data(mut outcome: Outcome, data_sim: u8) -> Outcome {
    let _ = fs::remove_file(RIL_DATA_STATUS);
    let _ = fs::remove_file(RIL_STATUS);
    let _ = fs::remove_file(QMI_DATA_HOLD);
    release_ril_holder(&mut outcome, "data off");
    if outcome.qmi.is_some() {
        let _ = fs::remove_file(QMI_STATUS);
        if let Err(e) = switch_data(&mut outcome, data_sim, false) {
            let why = format!("cellular: could not switch the direct QMI helper to signal-only: {e:#}");
            note(&why);
            outcome.report.push_str(&format!("; {why}"));
        }
    }
    outcome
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
    for _ in 0..40 {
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

/// Qtrace marker the pages write when the data partition is usable. The
/// cellular worker starts with the boot animation and prewarms the modem
/// while the lock is still up, but qcrild needs /data and waits for this.
pub const DATA_OPEN_MARKER: &str = "/skyward/run/data-open";

/// The stock telephony database's SIM numbers, written once /data opens.
/// qcrild/QMI can also supply them; the database is the fallback for modems
/// whose DMS GetMSISDN has no subscription binding.
pub const SIM_NUMBERS_STATUS: &str = "/skyward/run/sim-numbers.status";

struct BasebandStart {
    started: Vec<(&'static str, u32)>,
    parts: Vec<String>,
    modem_path: PathBuf,
    modem_started: bool,
}

/// Run the storage probe and let it finish, or stop it at the deadline.
/// A missing or failed probe is not fatal: the caller falls back to the old
/// fixed wait.
fn wait_storage_ready(libraries: &str, limit: Duration) -> bool {
    let mut cmd = Command::new(STORAGE_READY);
    environment(&mut cmd, libraries);
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            note(&format!("storage readiness probe could not start: {e}"));
            return false;
        }
    };
    let until = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) => {}
            Err(e) => {
                note(&format!("storage readiness probe could not be watched: {e}"));
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
        if Instant::now() >= until {
            let _ = child.kill();
            let _ = child.wait();
            return false;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Start the storage services and modem, then load the rmnet/TIPC modules
/// and put DMS online with the short-lived init-only helper. This part does
/// not need /data, so it runs during the boot animation while the lock is
/// still up.
fn start_baseband(
    known: &HashMap<String, u32>,
    modem_path: PathBuf,
    modem_name: String,
    data_sim: u8,
    since: Instant,
) -> BasebandStart {
    let libraries = libraries();
    let vendor_libs = vendor_libraries();
    let system = Credentials::system(known);
    let mut started: Vec<(&'static str, u32)> = Vec::new();
    let mut parts = Vec::new();
    for (path, label, who, libs, domain) in [
        (PD_MAPPER, "pd-mapper", Some(&system), &vendor_libs, Some("u:r:vendor_pd_mapper:s0")),
        (RMT_STORAGE, "rmt_storage", None, &libraries, None),
        (TFTP_SERVER, "tftp-server", None, &libraries, None),
    ] {
        if services::running(path).is_some() {
            parts.push(format!("{label}: already running"));
            continue;
        }
        match spawn(path, &[], label, who, libs, domain) {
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
    note(&format!("storage helpers started ({} ms since worker start)", since.elapsed().as_millis()));
    // AERA waits 700 ms, then watches the QRTR directory for RMTFS (14) and
    // TFTP (4096) before powering the modem.  Do the same instead of always
    // waiting the old two seconds; if the probe cannot see them, the total
    // wait still reaches two seconds before the modem is started.
    let wait_started = Instant::now();
    std::thread::sleep(Duration::from_millis(700));
    let ready = {
        let endpoints = wait_storage_ready(&libraries, Duration::from_millis(1300));
        let helpers = [PD_MAPPER, RMT_STORAGE, TFTP_SERVER]
            .iter()
            .all(|path| services::running(path).is_some());
        endpoints && helpers
    };
    if !ready {
        let spent = wait_started.elapsed();
        let total = Duration::from_secs(2);
        if spent < total {
            std::thread::sleep(total - spent);
        }
    }
    note(&format!(
        "modem power-on after the storage wait ({} ms since worker start, ready={ready})",
        since.elapsed().as_millis()
    ));
    let sim = data_sim.clamp(1, 2).to_string();
    let state_before = fs::read_to_string(modem_path.join("state")).unwrap_or_default();
    let modem_was_offline = state_before.trim() != "running";
    let start_result = if modem_was_offline {
        fs::write(modem_path.join("state"), "start")
    } else {
        Ok(())
    };
    match start_result {
        Ok(()) => {
            let until = Instant::now() + Duration::from_secs(20);
            while Instant::now() < until {
                if fs::read_to_string(modem_path.join("state")).unwrap_or_default().trim() == "running" {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            let state = fs::read_to_string(modem_path.join("state")).unwrap_or_default();
            note(&format!(
                "modem {modem_name} state {state:?} after direct start ({} ms since worker start)",
                since.elapsed().as_millis()
            ));
            parts.push(format!("modem: direct start ({})", state.trim()));
        }
        Err(e) => {
            let why = format!("modem direct start: {e}");
            note(&why);
            parts.push(why);
        }
    }
    // Modules (including TIPC for NICM) and DMS online are ready before
    // the data partition opens; qcrild only needs to start its AIDL and
    // DSI/NICM stacks later.  Both stacks are started once /data is open,
    // whether or not mobile data is on.
    match spawn(
        QMI_DATA,
        &["--init-only", &sim],
        "qmi-init",
        None,
        &libraries,
        Some("u:r:rild:s0"),
    ) {
        Ok(pid) => {
            let until = Instant::now() + Duration::from_secs(10);
            while Instant::now() < until && alive(pid) {
                std::thread::sleep(Duration::from_millis(50));
            }
            if alive(pid) {
                terminate(pid);
                note(&format!(
                    "qmi init-only helper timed out; continuing to qcrild ({} ms since worker start)",
                    since.elapsed().as_millis()
                ));
            } else {
                note(&format!(
                    "qmi init-only helper finished before qcrild ({} ms since worker start)",
                    since.elapsed().as_millis()
                ));
            }
        }
        Err(e) => {
            let why = format!("qmi-init: {e:#}");
            note(&why);
            parts.push(why);
        }
    }
    BasebandStart { started, parts, modem_path, modem_started: modem_was_offline }
}

fn clean_telephony_number(raw: &str) -> String {
    let mut out = String::new();
    for (i, ch) in raw.trim().chars().enumerate() {
        if ch.is_ascii_digit() {
            out.push(ch);
        } else if ch == '+' && i == 0 {
            out.push(ch);
        } else if ch == ' ' || ch == '-' || ch == '(' || ch == ')' {
            continue;
        } else {
            return String::new();
        }
    }
    if out.len() < 3 || out.len() > 24 || out == "+" {
        String::new()
    } else {
        out
    }
}

/// Read the stock TelephonyProvider's siminfo table for the two physical
/// SIMs. The provider stores the user's line numbers there; this is the same
/// source the stock mobile-network page displays.
fn stock_sim_numbers() -> [String; 2] {
    const DATABASES: [&str; 5] = [
        "/data/user_de/0/com.android.providers.telephony/databases/telephony.db",
        "/data_mirror/data_de/null/0/com.android.providers.telephony/databases/telephony.db",
        "/data/data/com.android.providers.telephony/databases/telephony.db",
        "/data/user/0/com.android.providers.telephony/databases/telephony.db",
        "/data_mirror/data_ce/null/0/com.android.providers.telephony/databases/telephony.db",
    ];
    let mut numbers = [String::new(), String::new()];
    for path in DATABASES {
        if !Path::new(path).is_file() {
            continue;
        }
        let Ok(db) = rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) else {
            continue;
        };
        let Ok(mut statement) = db.prepare("SELECT sim_id, number FROM siminfo") else {
            continue;
        };
        let Ok(rows) = statement.query_map([], |row| {
            let sim: i64 = row.get(0)?;
            let number: Option<String> = row.get(1)?;
            Ok((sim, number))
        }) else {
            continue;
        };
        let mut found = false;
        for row in rows.flatten() {
            let (sim, number) = row;
            if !(0..=1).contains(&sim) {
                continue;
            }
            let Some(number) = number else { continue };
            let number = clean_telephony_number(&number);
            if number.is_empty() {
                continue;
            }
            numbers[sim as usize] = number;
            found = true;
        }
        if found {
            break;
        }
    }
    numbers
}

fn write_stock_sim_numbers() {
    let numbers = stock_sim_numbers();
    if numbers[0].is_empty() && numbers[1].is_empty() {
        return;
    }
    let body = format!("number1={}\nnumber2={}\n", numbers[0], numbers[1]);
    if let Err(e) = fs::write(SIM_NUMBERS_STATUS, body) {
        note(&format!("could not write the stock SIM numbers: {e}"));
    } else {
        note(&format!(
            "stock telephony numbers: sim1={} sim2={}",
            if numbers[0].is_empty() { "no" } else { "yes" },
            if numbers[1].is_empty() { "no" } else { "yes" }
        ));
    }
}

/// Finish the baseband once /data is open: start the direct QMI helper in
/// data or signal-only mode and wait for its status.  No qcrild/DSI process
/// is started, so the helper owns the WAN IPA endpoint itself.
fn run_direct_qmi(
    baseband: BasebandStart,
    data_sim: u8,
    sim_enabled: [bool; 2],
    data_on: bool,
    since: Instant,
    data_since: Instant,
) -> Outcome {
    let BasebandStart { mut started, mut parts, modem_path, modem_started } = baseband;
    let apn = cellular_apn();
    let sim = data_sim.clamp(1, 2).to_string();
    let libraries = libraries();
    let mut qmi = None;
    let mode = if data_on { "1" } else { "0" };
    let what = if data_on { "data" } else { "signal-only" };
    match spawn(
        QMI_DATA,
        &[&apn, &sim, mode],
        "qmi-data",
        None,
        &libraries,
        Some("u:r:rild:s0"),
    ) {
        Ok(pid) => {
            note(&format!(
                "qmi-data started as pid {pid} with APN {apn} for slot {sim} {what} (direct modem)"
            ));
            started.push(("qmi-data", pid));
            qmi = Some(pid);
        }
        Err(e) => {
            let why = format!("qmi-data: {e:#}");
            note(&why);
            parts.push(why);
        }
    }

    // Wait for the direct helper to finish its QMI work before reporting the
    // baseband started.  This is the time the page shows and the same point
    // AERA's mobile provider calls "connected"; qcrild/DSI is not started.
    let limit = if data_on { Duration::from_secs(25) } else { Duration::from_secs(10) };
    let ready = qmi.is_some() && wait_for_qmi_ready(data_sim, data_on, limit);
    if !ready {
        let why = if qmi.is_some() {
            format!("the direct QMI helper did not report {} in time", if data_on { "data" } else { "signal" })
        } else {
            "the direct QMI helper could not start".to_string()
        };
        note(&why);
        parts.push(why);
    }

    // A slot the caller disabled is powered down through the same UIM QMI
    // service; enabled slots are left as the modem brought them up.  This
    // happens after the data helper is started so it cannot delay the call.
    for (index, enabled) in sim_enabled.into_iter().enumerate() {
        if enabled {
            continue;
        }
        let slot = (index + 1) as u8;
        if let Err(e) = sim_power(slot, false) {
            let why = format!("sim power slot {slot} off: {e:#}");
            note(&why);
            parts.push(why);
        }
    }

    let startup_ms = data_since.elapsed().as_millis();
    let worker_ms = since.elapsed().as_millis();
    let report = parts.join("; ");
    note(&format!(
        "direct baseband start {} after {startup_ms} ms from data open ({worker_ms} ms from worker start): {report}",
        if ready {
            if data_on { "reached data ready" } else { "reached signal ready" }
        } else {
            "timed out"
        }
    ));
    let report = if ready {
        format!("{report}; startup_ms={startup_ms}; worker_ms={worker_ms}")
    } else {
        report
    };
    Outcome {
        ok: qmi.is_some(),
        report,
        pids: started.iter().map(|(_, pid)| *pid).collect(),
        qmi,
        ril_holder: None,
        qcrild: [None, None],
        sim_enabled,
        modem: Some(modem_path),
        modem_started,
    }
}

/// The direct helper needs `/data` for its APN and radio files; wait until
/// the lock has opened the data partition.  The modem and its QMI services
/// are already being brought up during the boot animation.
fn wait_for_data_open() {
    if Path::new(DATA_OPEN_MARKER).exists() {
        return;
    }
    note("cellular: prewarmed modem; waiting for /data before starting the direct QMI data helper");
    loop {
        if Path::new(DATA_OPEN_MARKER).exists() {
            note("cellular: data opened; starting the direct QMI data helper");
            return;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn run(data_sim: u8, data_on: bool, sim_enabled: [bool; 2]) -> Outcome {
    let started = Instant::now();
    note("cellular: worker start");
    let mut data_on = data_on;
    if data_on && !sim_enabled[(data_sim.saturating_sub(1) as usize).min(1)] {
        note(&format!("cellular: slot {data_sim} is disabled; starting the baseband with data off"));
        data_on = false;
    }
    let known = accounts();
    let _ = fs::remove_file(RIL_DATA_STATUS);
    let _ = fs::remove_file(QMI_STATUS);
    let _ = fs::remove_file(QMI_DATA_HOLD);

    let baseband = skyward_sys::prop("ro.baseband");
    let multisim = skyward_sys::prop("persist.radio.multisim.config");
    let noril = skyward_sys::prop("ro.vendor.radio.noril");
    note(&format!("ro.baseband={baseband:?} multisim={multisim:?} noril={noril:?}"));
    if baseband.is_none() {
        match skyward_sys::set_prop("ro.baseband", "msm") {
            Ok(()) => note("set ro.baseband to msm"),
            Err(e) => note(&format!("could not set ro.baseband: {e:#}")),
        }
    }

    if modem_disabled() {
        return Outcome { ok: false, report: "the phone reports its modem disabled".into(), pids: Vec::new(), qmi: None, ril_holder: None, qcrild: [None, None], sim_enabled, modem: None, modem_started: false };
    }

    // Vendor links, /persist, the modem feature record and the NICM tools
    // do not need /data, and the modem needs them before it is powered on.
    if let Err(e) = prepare_vendor(&known) {
        note(&format!("prepare radio vendor files: {e:#}"));
    }

    let (modem_path, modem_name) = match find_modem() {
        Ok(node) => node,
        Err(e) => {
            let why = format!("modem: {e:#}");
            note(&why);
            return Outcome { ok: false, report: why, pids: Vec::new(), qmi: None, ril_holder: None, qcrild: [None, None], sim_enabled, modem: None, modem_started: false };
        }
    };
    note(&format!("modem {modem_name} state {:?}; using the direct QMI data path", fs::read_to_string(modem_path.join("state")).unwrap_or_default()));
    let data_was_open = Path::new(DATA_OPEN_MARKER).exists();
    let baseband = start_baseband(&known, modem_path, modem_name, data_sim, started);
    wait_for_data_open();
    // If the partition was already open when the worker started, its modem
    // bring-up is part of the data time; otherwise the prewarm happened
    // during the boot animation and only the part after the unlock is shown.
    let data_since = if data_was_open { started } else { Instant::now() };
    // The stock database holds the same line numbers its mobile-network
    // page shows; read it off the startup path.
    std::thread::spawn(write_stock_sim_numbers);
    if let Err(e) = prepare(&known) {
        note(&format!("prepare radio data files: {e:#}"));
    }
    let outcome = run_direct_qmi(baseband, data_sim, sim_enabled, data_on, started, data_since);
    note(&format!("cellular: worker done after {} ms", started.elapsed().as_millis()));
    outcome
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
    // qcrild is already running from this path. Copying over a running
    // executable fails with ETXTBSY and would return the vendor path, which
    // does not use the installed system's binder namespace on a revive.
    if Path::new(QCRILD_RUN).exists() && services::running(QCRILD_RUN).is_some() {
        return QCRILD_RUN;
    }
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

/// Start the RIL/DSI side of the modem before the direct QMI helper: qcrild,
/// its vendor binder service, pm-service and nicmd. A background thread waits
/// for the radio AIDL services and runs the AIDL diagnostic in status mode.
/// qcrild/DSI owns the WAN IPA endpoint and carries the data call; the direct
/// QMI helper is started signal-only afterwards.
fn start_ril_stack(
    known: &HashMap<String, u32>,
    started: &mut Vec<(&'static str, u32)>,
    parts: &mut Vec<String>,
) {
    let libraries = libraries();
    let vendor_libs = vendor_libraries();
    let installed = installed_sdk();
    let system = Credentials::system(known);
    let _ = skyward_sys::set_prop("persist.vendor.radio.ril_extra_debug", "1");
    let _ = skyward_sys::set_prop("persist.vendor.radio.adb_log_on", "1");
    ensure_bootstrap_loader();
    add_vnd_service_contexts();

    if vendor_services(installed).is_err() {
        let Some(node) = VNDBINDER.iter().copied().find(|p| Path::new(p).exists()) else {
            let why = "ril: no /dev/vndbinder node".to_string();
            note(&why);
            parts.push(why);
            return;
        };
        let mut manager = false;
        match spawn(SYSTEM_SERVICEMANAGER, &[node], "vndservicemanager", Some(&system), &libraries, None) {
            Ok(pid) => {
                std::thread::sleep(Duration::from_millis(250));
                if alive(pid) {
                    note(&format!("ril: vndservicemanager pid {pid} on {node}"));
                    started.push(("vndservicemanager", pid));
                    manager = true;
                }
            }
            Err(e) => note(&format!("ril: vndservicemanager: {e:#}")),
        }
        if !manager {
            match spawn(
                VNDSERVICEMANAGER,
                &[node],
                "vndservicemanager",
                Some(&system),
                &vendor_libs,
                Some("u:r:vndservicemanager:s0"),
            ) {
                Ok(pid) => {
                    note(&format!("ril: vendor vndservicemanager pid {pid} on {node}"));
                    started.push(("vndservicemanager", pid));
                    manager = true;
                }
                Err(e) => note(&format!("ril: vendor vndservicemanager: {e:#}")),
            }
        }
        if manager {
            let until = Instant::now() + Duration::from_secs(2);
            while Instant::now() < until && vendor_services(installed).is_err() {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        if vendor_services(installed).is_err() {
            let why = "ril: vendor service directory is not readable".to_string();
            note(&why);
            parts.push(why);
        }
    }

    let pm = pm_service_binary();
    let mut pm_running = services::running(pm).is_some();
    for attempt in 1..=3 {
        if pm_running {
            break;
        }
        match spawn(pm, &[], "pm-service", Some(&system), &libraries, Some("u:r:vendor_per_mgr:s0")) {
            Ok(pid) => {
                std::thread::sleep(Duration::from_millis(250));
                if alive(pid) {
                    note(&format!("ril: pm-service pid {pid} (attempt {attempt})"));
                    parts.push(format!("pm-service: pid {pid}"));
                    started.push(("pm-service", pid));
                    pm_running = true;
                }
            }
            Err(e) => note(&format!("ril: pm-service: {e:#}")),
        }
        if !pm_running && attempt < 3 {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    if !pm_running {
        parts.push("ril: pm-service did not stay running".into());
    }

    if services::running(NICMD).is_none() {
        match spawn(NICMD, &[], "nicmd", None, &libraries, None) {
            Ok(pid) => {
                note(&format!("ril: nicmd pid {pid}"));
                parts.push(format!("nicmd: pid {pid}"));
                started.push(("nicmd", pid));
                let until = Instant::now() + Duration::from_secs(5);
                let mut names: Vec<String> = Vec::new();
                loop {
                    names = fs::read_dir("/dev/socket/nicmd")
                        .map(|entries| {
                            entries
                                .flatten()
                                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                                .collect()
                        })
                        .unwrap_or_default();
                    let ready = names.iter().any(|name| name == "nicm_connect" || name == "nicm_interface_socket");
                    if ready || Instant::now() >= until {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                note(&format!("ril: nicmd socket entries={names:?}"));
                // nicmd creates its server sockets asynchronously. Give it
                // a short grace period before qcrild starts querying NICM.
                std::thread::sleep(Duration::from_millis(500));
                match fs::read_to_string("/data/vendor/nicmd/nicmd.log") {
                    Ok(log) => {
                        let start = log.len().saturating_sub(3000);
                        note(&format!("ril: nicmd log tail: {}", String::from_utf8_lossy(&log.as_bytes()[start..])));
                    }
                    Err(e) => note(&format!("ril: nicmd log unavailable: {e}")),
                }
            }
            Err(e) => note(&format!("ril: nicmd: {e:#}")),
        }
    }

    let qcrild = qcrild_binary();
    if services::running(qcrild).is_none() {
        let credentials = Credentials::radio(known);
        for (args, label) in [(&[][..], "qcrild"), (&["-c", "2"][..], "qcrild2")] {
            match spawn(qcrild, args, label, Some(&credentials), &libraries, Some("u:r:rild:s0")) {
                Ok(pid) => {
                    note(&format!("ril: {label} pid {pid}"));
                    parts.push(format!("{label}: pid {pid}"));
                    started.push((label, pid));
                }
                Err(e) => note(&format!("ril: {label}: {e:#}")),
            }
        }
        match skyward_sys::set_prop("persist.radio.oplus.qcrild_start", "1") {
            Ok(()) => note("ril: set persist.radio.oplus.qcrild_start=1"),
            Err(e) => note(&format!("ril: could not set qcrild_start: {e:#}")),
        }
    }


}

/// Parse the key=value file the AIDL probe writes after setupDataCall.
fn parse_ril_result(text: &str) -> RilResult {
    let mut out = RilResult { mtu: 1500, ..Default::default() };
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim();
        match key.trim() {
            "slot" => out.slot = value.parse().unwrap_or(0),
            "apn" => out.apn = value.to_string(),
            "ifname" => out.ifname = value.to_string(),
            "active" => out.active = value.parse::<i32>().map(|v| v != 0).unwrap_or_else(|_| value.eq_ignore_ascii_case("true")),
            "responded" => out.responded = value == "1" || value.eq_ignore_ascii_case("true"),
            "error" => out.error = value.parse().unwrap_or(0),
            "cause" => out.cause = value.parse().unwrap_or(0),
            "cid" => out.cid = value.parse().unwrap_or(0),
            "modem_enabled" => out.modem_enabled = value == "1",
            "radio_state" => out.radio_state = value.parse().unwrap_or(0),
            "card_state" => out.card_state = value.parse().unwrap_or(0),
            "sim_ready" => out.sim_ready = value == "1",
            "reg_state" => out.reg_state = value.parse().unwrap_or(0),
            "data_registered" => out.data_registered = value == "1",
            "rat" => out.rat = value.parse().unwrap_or(0),
            "nr_indicator" => out.nr_indicator = value == "1",
            "deactivated" => out.deactivated = value == "1",
            "mtu4" => out.mtu = value.parse().unwrap_or(1500),
            "address" => out.addresses.push(value.to_string()),
            "gateway" => out.gateways.push(value.to_string()),
            "dns" => out.dns.push(value.to_string()),
            _ => {}
        }
    }
    out
}

/// Split a RIL address (`10.0.0.2/30` or `10.0.0.2`) into the IPv4 address
/// and prefix length. IPv6 and malformed entries are left out.
fn ipv4_with_prefix(value: &str) -> Option<(String, u8)> {
    let (address, prefix) = value.split_once('/').map_or((value, "32"), |(a, p)| (a, p));
    if address.parse::<std::net::Ipv4Addr>().is_err() {
        return None;
    }
    let prefix: u8 = prefix.parse().ok()?;
    (prefix <= 32).then(|| (address.to_string(), prefix))
}

/// The AIDL radio technology of the call that carried the RIL/DSI data
/// setup. qcrild reports 5G here even when its preferred data transport is
/// LTE (5G NSA), which is what the stock status bar shows.
fn ril_technology_for(result: &RilResult) -> Option<&'static str> {
    if result.nr_indicator { Some("5G") } else { rat_technology(result.rat) }
}

fn rat_technology(rat: i32) -> Option<&'static str> {
    match rat {
        20 => Some("5G"),
        14 | 19 => Some("4G"),
        3 | 9 | 10 | 11 | 15 | 17 => Some("3G"),
        1 | 2 | 16 => Some("2G"),
        _ => None,
    }
}

/// Apply a successful RIL SetupDataCallResult to the kernel: link up, IPv4
/// address, default route and DNS. The interface itself and the data call
/// were made by qcrild/DSI.
fn configure_ril_interface(result: &RilResult, data_sim: u8) -> Result<()> {
    if result.ifname.is_empty() {
        anyhow::bail!("RIL setupDataCall returned no interface");
    }
    let Some((address, prefix)) = result.addresses.iter().find_map(|value| ipv4_with_prefix(value)) else {
        anyhow::bail!("RIL setupDataCall returned no IPv4 address");
    };
    let Some(gateway) = result.gateways.iter().find(|value| value.parse::<std::net::Ipv4Addr>().is_ok()) else {
        anyhow::bail!("RIL setupDataCall returned no IPv4 gateway");
    };
    let dns: Vec<&str> = result.dns.iter().map(String::as_str).filter(|value| value.parse::<std::net::Ipv4Addr>().is_ok()).collect();
    let dns1 = dns.first().copied().unwrap_or("8.8.8.8");
    let dns2 = dns.get(1).copied().unwrap_or(dns1);
    let libraries = libraries();
    let mut cmd = Command::new(QMI_DATA);
    cmd.args(["--netcfg", &result.ifname, &address, &prefix.to_string(), gateway, dns1, dns2, &result.mtu.to_string()]);
    environment(&mut cmd, &libraries);
    let status = cmd.status().with_context(|| format!("configure RIL interface {}", result.ifname))?;
    if !status.success() {
        anyhow::bail!("netcfg for {} exited {status}", result.ifname);
    }
    note(&format!(
        "RIL interface configured: {} {address}/{prefix} via {gateway} dns {dns1},{dns2} mtu {}",
        result.ifname, result.mtu
    ));
    // The RIL registration RAT is LTE for a 5G NSA data call; the LTE
    // registration's NR indicator is what Android uses for the 5G icon.
    let technology = ril_technology_for(result);
    let data_tech = technology.unwrap_or("");
    // The QMI signal helper's reading is kept in the overlay so the
    // upper-left label can keep a 5G QMI reading when qcrild's registration
    // RAT says only 4G.
    let qmi = qmi_overlay_status();
    let qmi1 = qmi_status_field(&qmi, "technology1").unwrap_or("");
    let qmi2 = qmi_status_field(&qmi, "technology2").unwrap_or("");
    let overlay = format!(
        "active=1\ndata_sim={data_sim}\napn={}\nifname={}\naddress={address}/{prefix}\ngateway={gateway}\ndns1={dns1}\ndns2={dns2}\nmtu={}\ncid={}\ntechnology{data_sim}={data_tech}\nqmi_technology1={qmi1}\nqmi_technology2={qmi2}\n",
        result.apn, result.ifname, result.mtu, result.cid
    );
    fs::write(RIL_DATA_STATUS, &overlay).with_context(|| format!("write {RIL_DATA_STATUS}"))?;
    Ok(())
}

/// Ask qcrild/DSI to tear down one RIL data call by CID.
fn deactivate_ril_data(data_sim: u8, cid: i32) -> bool {
    if cid < 0 {
        return true;
    }
    let out = RIL_STOP_STATUS;
    let libraries = libraries();
    let mut cmd = Command::new(RADIO_PROBE);
    let slot = data_sim.to_string();
    let apn = cellular_apn();
    let mode = format!("stop:{cid}");
    cmd.args([&slot, &apn, out, "ngran", &mode]);
    environment(&mut cmd, &libraries);
    let result = match cmd.status() {
        Ok(status) => {
            note(&format!("ril: stop probe for cid {cid} finished {status}"));
            status.success()
        }
        Err(e) => {
            note(&format!("ril: stop probe for cid {cid} could not start: {e}"));
            false
        }
    };
    let stop = fs::read_to_string(out).map(|text| parse_ril_result(&text)).unwrap_or_default();
    note(&format!("ril: stop cid={cid} deactivated={} error={}", stop.deactivated, stop.error));
    result && stop.deactivated && stop.error == 0
}

fn stop_qcrild(outcome: &mut Outcome) {
    for index in 0..2 {
        if let Some(pid) = outcome.qcrild[index].take() {
            terminate(pid);
            outcome.pids.retain(|p| *p != pid);
        }
    }
}

/// Run the status-only RIL probe twice at most. `ready` means the qcrild
/// status callbacks actually arrived and the selected SIM is both present
/// and registered for data.
fn preflight_ril(slot: &str, apn: &str) -> (bool, RilResult) {
    let out = RIL_STATUS;
    let libraries = libraries();
    let mut result = RilResult::default();
    let mut ready = false;
    for attempt in 1..=2 {
        let _ = fs::remove_file(out);
        let mut cmd = Command::new(RADIO_PROBE);
        cmd.args([slot, apn, out, "ngran", "status"]);
        environment(&mut cmd, &libraries);
        let status_ok = match cmd.status() {
            Ok(status) => {
                note(&format!("ril: status preflight {attempt} finished {status}"));
                status.success()
            }
            Err(e) => {
                note(&format!("ril: status preflight {attempt} could not start: {e}"));
                false
            }
        };
        result = fs::read_to_string(out).map(|text| parse_ril_result(&text)).unwrap_or_default();
        note(&format!(
            "ril: preflight {attempt} modem={} radio={} card={} sim={} reg={} data_registered={} rat={}",
            result.modem_enabled, result.radio_state, result.card_state, result.sim_ready,
            result.reg_state, result.data_registered, result.rat
        ));
        ready = status_ok && result.sim_ready && result.data_registered;
        if ready {
            break;
        }
        if attempt < 2 {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    (ready, result)
}

/// qcrild registers its AIDL services before its QMI clients are ready. A
/// fresh instance after the modem's DMS/NAS/WDS services exist is needed;
/// otherwise requests are accepted but no callbacks ever arrive.
fn restart_qcrild(
    known: &HashMap<String, u32>,
    outcome: &mut Outcome,
    installed: u32,
    data_sim: u8,
) -> bool {
    stop_qcrild(outcome);
    std::thread::sleep(Duration::from_secs(1));
    let qcrild = qcrild_binary();
    let credentials = Credentials::radio(known);
    let libraries = libraries();
    for (index, (label, args)) in [("qcrild", &[][..]), ("qcrild2", &["-c", "2"][..])].into_iter().enumerate() {
        match spawn(qcrild, args, label, Some(&credentials), &libraries, Some("u:r:rild:s0")) {
            Ok(pid) => {
                note(&format!("ril: {label} restarted as pid {pid} after modem QMI services were up"));
                outcome.qcrild[index] = Some(pid);
                outcome.pids.push(pid);
            }
            Err(e) => note(&format!("ril: {label} restart failed: {e:#}")),
        }
    }
    match skyward_sys::set_prop("persist.radio.oplus.qcrild_start", "1") {
        Ok(()) => note("ril: set persist.radio.oplus.qcrild_start=1 after restart"),
        Err(e) => note(&format!("ril: could not set qcrild_start after restart: {e:#}")),
    }
    let until = Instant::now() + RADIO_SERVICES_WAIT;
    while Instant::now() < until {
        let services = radio_services(installed);
        if services.iter().any(|name| name.contains(&format!("IRadioData/slot{data_sim}"))) {
            note(&format!("ril: restarted qcrild registered IRadioData/slot{data_sim}"));
            return true;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    note(&format!("ril: restarted qcrild did not register IRadioData/slot{data_sim}"));
    false
}

/// Sum the received and sent bytes over every cellular rmnet data link,
/// excluding the IPA parent and the control device. The status bar shows a
/// speed for the total, as the stock bar does for its network.
pub fn rmnet_traffic() -> Option<(u64, u64)> {
    let mut rx_total = 0u64;
    let mut tx_total = 0u64;
    let mut found = false;
    for entry in fs::read_dir("/sys/class/net").ok()?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.starts_with("rmnet_") || name == "rmnet_ipa0" || name == "rmnet_ctl" {
            continue;
        }
        let stats = entry.path().join("statistics");
        let read = |field: &str| -> Option<u64> {
            fs::read_to_string(stats.join(field)).ok()?.trim().parse::<u64>().ok()
        };
        if let (Some(rx), Some(tx)) = (read("rx_bytes"), read("tx_bytes")) {
            rx_total = rx_total.saturating_add(rx);
            tx_total = tx_total.saturating_add(tx);
            found = true;
        }
    }
    found.then_some((rx_total, tx_total))
}

/// Pause the signal-only direct helper while qcrild/DSI builds its data
/// call. Its last status is kept in QMI_DATA_HOLD for the icon and 5G label.
fn pause_qmi_helper(outcome: &mut Outcome) -> bool {
    let Some(pid) = outcome.qmi.take() else { return false };
    hold_qmi_data_status();
    terminate(pid);
    outcome.pids.retain(|p| *p != pid);
    note("ril: paused the signal-only QMI helper while qcrild/DSI sets up the data call");
    std::thread::sleep(Duration::from_millis(250));
    true
}

/// Bring the direct QMI helper back in signal-only mode without disturbing
/// an established RIL/DSI data call.
fn restart_qmi_signal(outcome: &mut Outcome, data_sim: u8) -> bool {
    if outcome.qmi.is_some_and(alive) {
        return true;
    }
    match switch_data(outcome, data_sim, false) {
        Ok(()) => {
            note("ril: signal-only QMI helper restored");
            true
        }
        Err(e) => {
            note(&format!("ril: could not restore the signal-only QMI helper: {e:#}"));
            false
        }
    }
}

/// Remove a failed RIL data call and leave qcrild/DSI plus the signal-only
/// QMI helper running. No QMI data call is tried: it has no WAN IPA endpoint
/// while qcrild/DSI is up.
fn restore_qmi_signal(outcome: &mut Outcome, data_sim: u8, reason: &str) -> bool {
    note(&format!("ril: {reason}; keeping RIL/DSI and restoring the signal-only QMI helper"));
    let _ = fs::remove_file(RIL_DATA_STATUS);
    let _ = fs::remove_file(RIL_STATUS);
    restart_qmi_signal(outcome, data_sim)
}

/// Stop the radio_probe client that owns the current RIL setupDataCall.
/// qcrild cleans its data calls when this client exits.
fn release_ril_holder(outcome: &mut Outcome, why: &str) {
    let Some(pid) = outcome.ril_holder.take() else { return };
    terminate(pid);
    outcome.pids.retain(|p| *p != pid);
    let _ = fs::remove_file(RIL_SIGNAL_STATUS);
    note(&format!("ril: released the setupDataCall client holder ({why})"));
}

/// Whether a `QMI_STATUS` text reports an established direct QMI data call.
fn qmi_status_connected(text: &str) -> bool {
    let (mut up, mut data_on, mut connected) = (false, false, false);
    for line in text.lines() {
        let Some((name, value)) = line.split_once('=') else { continue };
        match name.trim() {
            "state" => up = value.trim() == "up",
            "data_on" => data_on = value.trim() == "1",
            "connected" => connected = value.trim() == "1",
            _ => {}
        }
    }
    up && data_on && connected
}

fn qmi_status_field<'a>(text: &'a str, wanted: &str) -> Option<&'a str> {
    for line in text.lines() {
        let Some((name, value)) = line.split_once('=') else { continue };
        if name.trim() == wanted {
            return Some(value.trim());
        }
    }
    None
}

fn qmi_status_data_sim(text: &str) -> Option<u8> {
    qmi_status_field(text, "data_sim")?.parse::<u8>().ok()
}

fn qmi_data_connected(data_sim: u8) -> bool {
    fs::read_to_string(QMI_STATUS)
        .is_ok_and(|text| qmi_status_connected(&text) && qmi_status_data_sim(&text) == Some(data_sim))
}

/// Whether a direct helper status has reached the state the worker needs:
/// signal-only ready for data off, or an established data call for data on.
fn qmi_status_ready(text: &str, data_on: bool) -> bool {
    if qmi_status_field(text, "state") != Some("up") {
        return false;
    }
    let data_flag = qmi_status_field(text, "data_on") == Some("1");
    let connected = qmi_status_field(text, "connected") == Some("1");
    if data_on {
        data_flag && connected
    } else {
        !data_flag
    }
}

/// Wait for the direct QMI helper to write the requested state.  The helper
/// writes its status only after QMI registration and, for data, after the
/// WDS call and the rmnet link are up.
fn wait_for_qmi_ready(data_sim: u8, data_on: bool, limit: Duration) -> bool {
    let until = Instant::now() + limit;
    loop {
        if fs::read_to_string(QMI_STATUS).is_ok_and(|text| {
            qmi_status_ready(&text, data_on)
                && (!data_on || qmi_status_data_sim(&text) == Some(data_sim))
        }) {
            return true;
        }
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Whether `/proc/net/route` has a default IPv4 route on `ifname`.
fn default_route_on(ifname: &str) -> bool {
    let Ok(text) = fs::read_to_string("/proc/net/route") else { return false };
    text.lines().skip(1).any(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        fields.len() >= 8
            && fields[0] == ifname
            && fields[1] == "00000000"
            && fields[7] == "00000000"
    })
}

/// Wait for qcrild to register IRadioData for the data SIM.  qcrild registers
/// its AIDL services before its DSI/QMI clients are ready, so the caller
/// gives it a short grace after this before opening the direct helper.
fn wait_for_ril_service(data_sim: u8) -> bool {
    if services::running(qcrild_binary()).is_none() {
        return false;
    }
    let installed = installed_sdk();
    let wanted = format!("IRadioData/slot{data_sim}");
    let until = Instant::now() + RADIO_SERVICES_WAIT;
    while Instant::now() < until {
        if radio_services(installed).iter().any(|name| name.contains(&wanted)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    false
}

/// Power one SIM slot through the direct QMI helper's UIM Power Off/On
/// request.  It runs beside the data helper, so the modem and the data call
/// stay up; the data SIM is turned off by the caller before it asks for this.
fn sim_power(sim: u8, on: bool) -> Result<()> {
    let sim = sim.clamp(1, 2);
    let slot = sim.to_string();
    let mode = if on { "1" } else { "0" };
    let libraries = libraries();
    let mut cmd = Command::new(QMI_DATA);
    cmd.args(["--sim-power", slot.as_str(), mode]);
    environment(&mut cmd, &libraries);
    unsafe {
        cmd.pre_exec(move || set_exec_domain("u:r:rild:s0"));
    }
    let mut child = cmd
        .spawn()
        .with_context(|| format!("start the direct SIM power helper for slot {sim}"))?;
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(status) = child.try_wait().context("wait for the SIM power helper")? {
            if status.success() {
                note(&format!("sim {sim}: direct QMI power {} finished", if on { "on" } else { "off" }));
                return Ok(());
            }
            anyhow::bail!("SIM {sim} power {} failed ({status})", if on { "on" } else { "off" });
        }
        if Instant::now() >= until {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("SIM {sim} power {} did not finish in 15s", if on { "on" } else { "off" });
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn run_data_probe(
    slot: &str,
    apn: &str,
    out: &str,
    mode: &str,
    libraries: &str,
) -> Result<(Option<u32>, RilResult)> {
    let _ = fs::remove_file(out);
    let mut cmd = Command::new(RADIO_PROBE);
    cmd.args([slot, apn, out, "ngran", mode, "hold"]);
    environment(&mut cmd, libraries);
    let mut child = cmd.spawn().with_context(|| format!("start the {mode} radio probe"))?;
    let until = Instant::now() + Duration::from_secs(30);
    loop {
        if let Ok(text) = fs::read_to_string(out)
            && text.lines().any(|line| line.trim() == "done=1")
        {
            let result = parse_ril_result(&text);
            if let Some(status) = child.try_wait().context("wait for the radio probe")? {
                note(&format!("ril: {mode} probe finished {status}"));
                return Ok((None, result));
            }
            let pid = child.id();
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            note(&format!("ril: {mode} probe is holding its setupDataCall client (pid {pid})"));
            return Ok((Some(pid), result));
        }
        if let Some(status) = child.try_wait().context("wait for the radio probe")? {
            let text = fs::read_to_string(out).unwrap_or_default();
            note(&format!("ril: {mode} probe finished {status}"));
            return Ok((None, parse_ril_result(&text)));
        }
        if Instant::now() >= until {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!("the {mode} radio probe did not write a result in 30s");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Bring up the RIL/DSI data call. qcrild/DSI owns the WAN IPA endpoint;
/// the direct QMI helper is paused while qcrild builds its call and is
/// restored signal-only afterwards for the status bar. On success RIL/DSI
/// carries data; on failure the baseband and signal helper stay running
/// instead of trying a QMI data call that has no IPA endpoint.
fn try_ril_data(known: &HashMap<String, u32>, outcome: &mut Outcome, data_sim: u8) -> bool {
    release_ril_holder(outcome, "new RIL data setup");
    if !pause_qmi_helper(outcome) {
        note("ril: signal-only QMI helper was not running while qcrild/DSI sets up the data call");
    }
    let installed = installed_sdk();
    let until = Instant::now() + RADIO_SERVICES_WAIT;
    let mut services = Vec::new();
    let qcrild = qcrild_binary();
    let credentials = Credentials::radio(known);
    let libraries = libraries();
    while Instant::now() < until {
        services = radio_services(installed);
        if services.iter().any(|name| name.contains(&format!("IRadioData/slot{data_sim}"))) {
            break;
        }
        for (index, (label, args)) in [("qcrild", &[][..]), ("qcrild2", &["-c", "2"][..])].into_iter().enumerate() {
            if outcome.qcrild[index].is_some_and(alive) {
                continue;
            }
            if let Some(old) = outcome.qcrild[index].take() {
                outcome.pids.retain(|pid| *pid != old);
            }
            match spawn(qcrild, args, label, Some(&credentials), &libraries, Some("u:r:rild:s0")) {
                Ok(pid) => {
                    note(&format!("ril: {label} revived as pid {pid} while waiting for radio services"));
                    outcome.qcrild[index] = Some(pid);
                    outcome.pids.push(pid);
                }
                Err(e) => note(&format!("ril: {label} revive failed: {e:#}")),
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    if !services.iter().any(|name| name.contains(&format!("IRadioData/slot{data_sim}"))) {
        restore_qmi_signal(outcome, data_sim, &format!("no IRadioData/slot{data_sim}"));
        return false;
    }
    note(&format!("ril: trying setupDataCall slot {data_sim}, services={services:?}"));
    let out = RIL_STATUS;
    let slot = data_sim.to_string();
    let apn = cellular_apn();
    let (mut preflight_ready, mut preflight) = preflight_ril(&slot, &apn);
    if preflight.radio_state < 0 && preflight.reg_state < 0 {
        note("ril: status preflight received no callbacks; restarting qcrild now that modem QMI is up");
        if restart_qcrild(known, outcome, installed, data_sim) {
            (preflight_ready, preflight) = preflight_ril(&slot, &apn);
        } else {
            note("ril: restarted qcrild did not provide radio services");
        }
    }
    let mut status_answered = preflight.modem_enabled
        || preflight.radio_state >= 0
        || preflight.card_state >= 0
        || preflight.reg_state >= 0;
    if !status_answered {
        note("ril: preflight still received no callbacks; trying power probe to enable modem/radio");
        let _ = fs::remove_file(out);
        let mut power = Command::new(RADIO_PROBE);
        power.args([&slot, &apn, out, "ngran", "power"]);
        environment(&mut power, &libraries);
        match power.status() {
            Ok(status) => note(&format!("ril: power probe finished {status}")),
            Err(e) => note(&format!("ril: power probe could not start: {e}")),
        }
        let powered = fs::read_to_string(out).map(|text| parse_ril_result(&text)).unwrap_or_default();
        note(&format!(
            "ril: power result modem={} radio={} card={} sim={} reg={} data_registered={} rat={}",
            powered.modem_enabled, powered.radio_state, powered.card_state, powered.sim_ready,
            powered.reg_state, powered.data_registered, powered.rat
        ));
        (preflight_ready, preflight) = preflight_ril(&slot, &apn);
        status_answered = preflight.modem_enabled
            || preflight.radio_state >= 0
            || preflight.card_state >= 0
            || preflight.reg_state >= 0;
    }
    if !status_answered {
        restore_qmi_signal(outcome, data_sim, "preflight received no status callbacks");
        return false;
    }
    if !preflight_ready {
        note("ril: qcrild answered but SIM/data registration is not ready; trying full RIL power path");
    }

    let modes: &[&str] = if preflight.sim_ready && preflight.data_registered {
        &["direct", "full"]
    } else {
        &["full"]
    };
    for mode in modes {
        let (mut holder, result) = match run_data_probe(&slot, &apn, out, mode, &libraries) {
            Ok(value) => value,
            Err(e) => {
                note(&format!("ril: {mode} probe failed: {e:#}"));
                continue;
            }
        };
        let call_ok = holder.is_some()
            && result.responded
            && result.active
            && result.error == 0
            && !result.ifname.is_empty()
            && result.addresses.iter().any(|value| ipv4_with_prefix(value).is_some())
            && result.gateways.iter().any(|value| value.parse::<std::net::Ipv4Addr>().is_ok());
        note(&format!(
            "ril: {mode} result responded={} error={} cause={} cid={} active={} ifname={:?} modem={} radio={} sim={} reg={} data_registered={} rat={} addresses={:?} gateways={:?}",
            result.responded, result.error, result.cause, result.cid, result.active, result.ifname,
            result.modem_enabled, result.radio_state, result.sim_ready, result.reg_state,
            result.data_registered, result.rat, result.addresses, result.gateways
        ));
        if call_ok {
            outcome.ril_holder = holder.take();
            if let Some(pid) = outcome.ril_holder {
                outcome.pids.push(pid);
                note(&format!("ril: keeping the setupDataCall client pid {pid} alive while RIL/DSI carries data"));
            }
            match configure_ril_interface(&result, data_sim) {
                Ok(()) => {
                    note(&format!(
                        "ril: data connected slot {data_sim} via {mode} ifname={} addresses={:?} dns={:?}",
                        result.ifname, result.addresses, result.dns
                    ));
                    std::thread::sleep(RIL_DATA_SETTLE);
                    let route_after = default_route_on(&result.ifname);
                    note(&format!("ril: default IPv4 route on {} after settle: {route_after}", result.ifname));
                    if route_after {
                        if !restart_qmi_signal(outcome, data_sim) {
                            note("ril: RIL/DSI data is up but the signal-only QMI helper could not restart");
                        }
                        outcome.report.push_str(&format!("; RIL slot {data_sim}: {}", result.ifname));
                        return true;
                    }
                    note(&format!(
                        "ril: default route on {} vanished after setup; the RIL/DSI call did not stay up",
                        result.ifname
                    ));
                    release_ril_holder(outcome, "route vanished");
                    restore_qmi_signal(outcome, data_sim, "the RIL/DSI data call was torn down");
                    return false;
                }
                Err(e) => {
                    note(&format!("ril: {mode} setupDataCall succeeded but netcfg failed: {e:#}"));
                    if result.active {
                        deactivate_ril_data(data_sim, result.cid);
                    }
                    release_ril_holder(outcome, "netcfg failed");
                    break;
                }
            }
        }
        if result.active {
            note(&format!("ril: {mode} left an active call without usable IPv4 settings; tearing it down"));
            let stopped = deactivate_ril_data(data_sim, result.cid);
            if !stopped {
                if let Some(pid) = holder.take() {
                    terminate(pid);
                }
                note("ril: could not tear down the active RIL call");
                break;
            }
            if let Some(pid) = holder.take() {
                terminate(pid);
                note(&format!("ril: released the {mode} probe client pid {pid}"));
            }
            if *mode == "direct" && result.responded {
                note("ril: direct setup answered; not asking qcrild to re-power the radio");
                break;
            }
            continue;
        }
        if let Some(pid) = holder.take() {
            terminate(pid);
            note(&format!("ril: released the {mode} probe client pid {pid}"));
        }
        if *mode == "direct" && result.responded {
            // A real setupDataCall response means qcrild was already usable.
            // Calling enableModem/setRadioPower only to retry would make the
            // modem fall from 5G to LTE on this phone and lose the user's
            // network. Keep the current radio and report the failure instead.
            note("ril: direct setup answered; not asking qcrild to re-power the radio");
            break;
        }
    }

    restore_qmi_signal(outcome, data_sim, "RIL data call did not connect");
    false
}

fn cellular_apn() -> String {
    for name in ["persist.sys.skyward.apn", "persist.vendor.skyward.apn"] {
        if let Some(value) = skyward_sys::prop(name) {
            let value = value.trim();
            if !value.is_empty() && value.len() <= 100 && value.bytes().all(|b| !b.is_ascii_control()) {
                return value.to_string();
            }
        }
    }
    for path in APN_FILES {
        if let Ok(value) = fs::read_to_string(path) {
            let value = value.trim();
            if !value.is_empty() && value.len() <= 100 && value.bytes().all(|b| !b.is_ascii_control()) {
                return value.to_string();
            }
        }
    }
    CELLULAR_APN.to_string()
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

fn prepare_vendor(known: &HashMap<String, u32>) -> Result<()> {
    let radio = id(known, "radio", 1001);
    adopt_radio_properties();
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
    // nicmd uses the installed system's netutils wrappers. In recovery
    // /system is the recovery ramdisk, so provide those names as links to
    // the mounted stock system and keep the tools they exec available.
    for (name, target) in [
        ("netutils-wrapper-1.0", "/mnt/system/system/bin/netutils-wrapper-1.0"),
        ("ip-wrapper-1.0", "/mnt/system/system/bin/netutils-wrapper-1.0"),
        ("ip6tables-wrapper-1.0", "/mnt/system/system/bin/netutils-wrapper-1.0"),
        ("iptables-wrapper-1.0", "/mnt/system/system/bin/netutils-wrapper-1.0"),
        ("ip", "/mnt/system/system/bin/ip"),
        ("tc", "/mnt/system/system/bin/tc"),
        ("iptables", "/mnt/system/system/bin/iptables"),
        ("ip6tables", "/mnt/system/system/bin/ip6tables"),
        ("ndc", "/mnt/system/system/bin/ndc"),
    ] {
        let link = format!("/system/bin/{name}");
        if fs::symlink_metadata(&link).is_err() && Path::new(target).exists() {
            match std::os::unix::fs::symlink(target, &link) {
                Ok(()) => note(&format!("linked {link} -> {target} for nicmd")),
                Err(e) => note(&format!("could not link {link} -> {target}: {e}")),
            }
        }
    }
    ensure_dir("/dev/socket/nicmd", 0o750, radio, radio)?;
    ensure_dir("/dev/socket/qcrild", 0o750, radio, radio)?;
    // init.qcom.rc makes this before qcrild. QtiBusSocketTransport's
    // clientLoop connects to /dev/socket/qmux_radio/ril_ipc; without the
    // directory qcrild's QtiBus peer cannot bind and the client aborts.
    ensure_dir("/dev/socket/qmux_radio", 0o2770, radio, radio)?;
    // The modem feature record must be in place before the modem
    // starts, even when /data is still locked behind the screen lock.
    load_oem_modem_features();
    Ok(())
}

fn prepare(known: &HashMap<String, u32>) -> Result<()> {
    prepare_vendor(known)?;
    let radio = id(known, "radio", 1001);
    let system = id(known, "system", 1000);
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
    } else if label == "nicmd" {
        cmd.env("LD_PRELOAD", "/system/lib64/libqcril_trace.so");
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_active_data_connection_status_is_parsed_as_active() {
        // AIDL SetupDataCallResult.active uses DATA_CONNECTION_STATUS_ACTIVE=2
        // and DORMANT=1, not the string "1" the probe used to write.
        let active = parse_ril_result("responded=1\nerror=0\ncause=0\nactive=2\nifname=rmnet_data0\n");
        assert!(active.active);
        assert!(parse_ril_result("active=1\n").active);
        assert!(!parse_ril_result("active=0\n").active);
    }

    #[test]
    fn a_qmi_data_status_is_only_up_when_connected() {
        assert!(qmi_status_connected("state=up\ndata_on=1\nconnected=1\nsim=1\n"));
        assert!(!qmi_status_connected("state=up\ndata_on=0\nconnected=0\n"));
        assert!(!qmi_status_connected("state=up\ndata_on=1\nconnected=0\n"));
        assert!(!qmi_status_connected("state=off\n"));
        assert_eq!(qmi_status_data_sim("state=up\ndata_sim=2\n"), Some(2));
        assert_eq!(qmi_status_data_sim("state=up\n"), None);
    }

    #[test]
    fn ril_registration_technology_maps_to_the_status_label() {
        assert_eq!(rat_technology(20), Some("5G"));
        assert_eq!(rat_technology(14), Some("4G"));
        let mut nsa = RilResult { rat: 14, ..Default::default() };
        assert_eq!(ril_technology_for(&nsa), Some("4G"));
        nsa.nr_indicator = true;
        assert_eq!(ril_technology_for(&nsa), Some("5G"));
        assert_eq!(rat_technology(3), Some("3G"));
        assert_eq!(rat_technology(1), Some("2G"));
        assert_eq!(rat_technology(0), None);
    }

    #[test]
    fn the_ril_result_keeps_slot_addresses_and_dns() {
        let text = "slot=2\napn=cmnet\nresponded=1\nerror=0\ncause=0\nactive=1\nifname=rmnet_data1\nmtu4=1500\naddress=10.1.2.3/30\naddress=fe80::1/64\ndns=211.143.147.120\ndns=112.5.230.54\ngateway=10.1.2.4\n";
        let r = parse_ril_result(text);
        assert_eq!(r.slot, 2);
        assert_eq!(r.ifname, "rmnet_data1");
        assert!(r.active && r.responded);
        assert_eq!(r.addresses, ["10.1.2.3/30", "fe80::1/64"]);
        assert_eq!(r.dns, ["211.143.147.120", "112.5.230.54"]);
        assert_eq!(ipv4_with_prefix("10.1.2.3/30"), Some(("10.1.2.3".into(), 30)));
        assert_eq!(ipv4_with_prefix("10.1.2.3"), Some(("10.1.2.3".into(), 32)));
        assert_eq!(ipv4_with_prefix("fe80::1/64"), None);
    }
}
