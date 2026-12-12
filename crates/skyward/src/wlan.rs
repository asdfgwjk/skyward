//! The phone's WLAN inside the recovery, on a thread of its own: the driver
//! brought up, the phone's own wpa_supplicant joining networks, and an
//! address asked for over DHCP and kept. The screen is told how things
//! stand each time that changes.

use anyhow::{bail, ensure, Context, Result};
use skyward_config::{Firmware, Wlan as Config};
use skyward_net::dhcp::{self, Kept, Lease};
use skyward_net::http::Servers;
use skyward_net::iface;
use skyward_net::reach::{self, Reach};
use skyward_net::supplicant::{self, Bss, Control, Event as Told, Security};
use skyward_net::wlan::{self, Joined, Link, Next, Power, Stage, Traffic, Wlan};
use skyward_sys::worker::{self, Teller};
use std::fs;
use std::net::Ipv4Addr;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Process, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// The first folder the firmware loader looks in that a recovery can
/// write.
const FIRMWARE: &str = "/etc/firmware";

/// Where a partition a firmware file is read from is mounted meanwhile.
const PARTITIONS: &str = "/skyward/wlan";

/// The supplicant's settings, and the folder of its control socket, in the
/// recovery service's own folder.
const HOME: &str = "/skyward/run/supplicant";

/// The user the supplicant takes on as it starts, who has to be able to
/// make its socket.
const WIFI: u32 = 1010;

/// How long the driver may take to make its interface, the chip's firmware
/// loading meanwhile. The handshake with the chip's firmware goes through
/// cnss2, which may connect, fall back and connect again before the
/// firmware is in: on the Ace 5 the interface came after twenty-one
/// seconds, so the wait takes in a second try as well.
const INTERFACE_WAIT: Duration = Duration::from_secs(60);

/// How often the interface is looked for, and asked to be taken up.
const INTERFACE_POLL: Duration = Duration::from_millis(100);

/// How long the supplicant may take to open its control socket.
const SOCKET_WAIT: Duration = Duration::from_secs(10);

/// How long the supplicant gets to end once asked to.
const END_WAIT: Duration = Duration::from_secs(3);

/// How often a network joined is read for its signal.
const POLL: Duration = Duration::from_secs(5);
/// A scan every this often while the WLAN is on: the first one after the
/// chip comes up may not see the 5 GHz access points yet, and a page left
/// open should gain them without another network being joined.
const SCAN: Duration = Duration::from_secs(10);
/// How often a saved hidden network the supplicant could not find is tried
/// again: the access point may come up later, or only answer once the same
/// router's other band has been joined.
const HIDDEN_RETRY: Duration = Duration::from_secs(30);

/// How often what went over the interface is counted, for how fast it
/// goes.
const TRAFFIC: Duration = Duration::from_secs(1);

/// How long after the network gave no address it is asked again.
const RETRY: Duration = Duration::from_secs(10);

/// What the screen asks of the WLAN.
pub enum Command {
    On,
    Off,
    Scan,
    Join { ssid: Vec<u8>, name: String, security: Security, password: String },
    /// Join the saved network with this name.
    JoinSaved(Vec<u8>),
    Leave,
    /// Power the chip up now and leave the WLAN off: the modules, the
    /// firmware and the handshake that makes the interface take the better
    /// part of a minute, done while the pages are still coming up rather
    /// than after the switch is turned.
    Prepare,
    /// How the WLAN joins the saved networks, and whether it keeps the
    /// passwords typed for them.
    Settings { auto_join: bool, remember: bool },
    /// Take this address instead of asking DHCP for one.
    Static(Static),
    /// Ask DHCP for the address again.
    Dhcp,
}

/// A set of addresses given by hand: the address, the mask, the gateway,
/// and the DNS servers to ask.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Static {
    pub address: Ipv4Addr,
    pub mask: Ipv4Addr,
    pub gateway: Ipv4Addr,
    pub dns: Vec<Ipv4Addr>,
}

/// What comes to the thread: a command, how asking for an address went,
/// how far the network joined reaches, or that the screen has let the
/// thread go.
enum Inbox {
    Command(Command),
    Address(u64, Result<Asked>),
    Reach(u64, Reach),
    End,
}

enum Asked {
    Got(Lease),
    Kept(Kept),
}

/// What the thread tells the screen: how the WLAN stands, or how fast data
/// went over it in the last second.
#[allow(clippy::large_enum_variant)]
enum Report {
    Wlan(Wlan),
    Traffic(Traffic),
}

pub struct Worker {
    /// What the thread is asked, each of which wakes it.
    inbox: Teller<Inbox>,
    /// What the screen is told. The thread is waited for once it has been
    /// asked to end.
    worker: worker::Worker<Report>,
}

impl Worker {
    /// Start the thread, with the WLAN off. `modules` are the folders the
    /// driver's modules are found in, `libraries` the bundle of the vendor
    /// interface's libraries, and `servers` where the DNS servers the
    /// network gives are kept for whoever looks names up.
    pub fn start(cfg: Config, modules: Vec<PathBuf>, libraries: Option<PathBuf>, servers: Servers) -> Result<Worker> {
        let (inbox, asked) = worker::telling().context("make the WLAN thread's inbox")?;
        let back = inbox.clone();
        let worker = worker::Worker::start("wlan", move |tell| {
            let mut s = Station {
                cfg,
                modules,
                libraries,
                servers,
                state: Wlan::default(),
                running: None,
                back,
                tell,
                saved: Vec::new(),
                tried_saved: false,
                auto_join: true,
                remember: true,
                remembered: remembered_read(),
                pending: None,
                retry_hidden: None,
                static_ip: None,
            };
            s.run(&asked);
        })?;
        Ok(Worker { inbox, worker })
    }

    pub fn send(&self, c: Command) {
        self.inbox.tell(Inbox::Command(c));
    }

    /// Readable while the screen has something to be told.
    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }

    /// How the WLAN stands now, and how fast data went over it in the last
    /// second, each if told since the last call.
    pub fn told(&self) -> (Option<Wlan>, Option<Traffic>) {
        let (mut wlan, mut traffic) = (None, None);
        for report in self.worker.events() {
            match report {
                Report::Wlan(w) => wlan = Some(w),
                Report::Traffic(t) => traffic = Some(t),
            }
        }
        (wlan, traffic)
    }
}

impl Drop for Worker {
    /// The WLAN goes off with the thread.
    fn drop(&mut self) {
        self.inbox.tell(Inbox::End);
    }
}

/// The supplicant running, and the address the network gave.
struct Running {
    child: Child,
    control: Control,
    monitor: Control,
    mac: [u8; 6],
    found: Vec<Bss>,
    lease: Option<Held>,
    /// The thread asking for an address or to keep one, and its number;
    /// what an earlier one answers is let go.
    asking: Option<(u64, Arc<AtomicBool>)>,
    asked: u64,
    /// The number of the last look at how far the network reaches; what an
    /// earlier one finds is let go.
    probed: u64,
    /// When to ask for an address again after the network gave none.
    retry_at: Option<Instant>,
    polled_at: Instant,
    scanned_at: Instant,
    /// What had gone over the interface when last counted, while it has an
    /// address.
    counted: Option<Counted>,
}

/// The interface's totals in and out, in bytes, and when they were read.
#[derive(Clone, Copy)]
struct Counted {
    at: Instant,
    rx: u64,
    tx: u64,
}

/// A lease, when it was given, and how far keeping it has come: 0 asks its
/// server at the renewal time, 1 any server at the rebinding time, 2 lets
/// it go when it runs out.
struct Held {
    lease: Lease,
    at: Instant,
    phase: u8,
}

impl Held {
    fn due(&self) -> Instant {
        let after = match self.phase {
            0 => self.lease.renew,
            1 => self.lease.rebind,
            _ => self.lease.seconds,
        };
        self.at + Duration::from_secs(after.into())
    }
}

struct Station {
    cfg: Config,
    modules: Vec<PathBuf>,
    libraries: Option<PathBuf>,
    servers: Servers,
    state: Wlan,
    running: Option<Running>,
    /// What a thread asking for an address, or looking how far the
    /// network reaches, answers to: the thread's own inbox.
    back: Teller<Inbox>,
    tell: Teller<Report>,
    /// The networks the phone's own system has saved, the one it used last
    /// first: the WLAN joins one of them as it comes up rather than waiting
    /// to be told which.
    saved: Vec<Saved>,
    /// The saved network has been looked for once since the WLAN was turned
    /// on: a password that no longer works is not tried again every scan.
    tried_saved: bool,
    /// Whether the saved networks in reach are joined by themselves.
    auto_join: bool,
    /// Whether the passwords typed for networks are kept.
    remember: bool,
    /// The passwords kept, by the network's name.
    remembered: Vec<(Vec<u8>, String)>,
    /// What was last asked to join, to be kept once it is connected.
    pending: Option<(Vec<u8>, String)>,
    /// When a saved hidden network that could not be found is tried again.
    retry_hidden: Option<Instant>,
    /// The address given by hand, which is taken instead of DHCP's.
    static_ip: Option<Static>,
}

impl Station {
    fn run(&mut self, asked: &worker::Told<Inbox>) {
        let mut told = self.state.clone();
        loop {
            let mut fds = vec![libc::pollfd { fd: asked.fd(), events: libc::POLLIN, revents: 0 }];
            if let Some(r) = &self.running {
                fds.push(libc::pollfd { fd: r.monitor.fd(), events: libc::POLLIN, revents: 0 });
            }
            let timeout = self.next().map_or(-1, |at| at.saturating_duration_since(Instant::now()).as_millis().min(60_000) as i32);
            if unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, timeout) } < 0 {
                let e = std::io::Error::last_os_error();
                assert_eq!(e.kind(), std::io::ErrorKind::Interrupted, "poll the WLAN thread's inputs: {e}");
            }
            for message in asked.take() {
                match message {
                    Inbox::Command(c) => self.command(c),
                    Inbox::Address(n, answer) => self.addressed(n, answer),
                    Inbox::Reach(n, reach) => self.reached(n, reach),
                    Inbox::End => return self.off(),
                }
            }
            self.listen();
            self.timers();
            if self.state != told {
                told = self.state.clone();
                self.tell.tell(Report::Wlan(told.clone()));
            }
        }
    }

    /// The soonest a timer is due.
    fn next(&self) -> Option<Instant> {
        let r = self.running.as_ref()?;
        let poll = matches!(self.state.joined, Some(Joined { stage: Stage::Connected(_), .. })).then(|| r.polled_at + POLL);
        let count = r.lease.as_ref().map(|_| r.counted.map_or_else(Instant::now, |c| c.at + TRAFFIC));
        let scan = Some(r.scanned_at + SCAN);
        [r.lease.as_ref().filter(|_| r.asking.is_none()).map(Held::due), r.retry_at, poll, count, scan, self.retry_hidden]
            .into_iter()
            .flatten()
            .min()
    }

    fn command(&mut self, c: Command) {
        match c {
            Command::On => self.on(),
            // Nothing is told about it: a chip that does not come up here is
            // reported when the switch is turned, where the page can say why.
            Command::Prepare => {
                let started = Instant::now();
                match bring_up(&self.cfg, &self.modules) {
                    Ok(()) => {
                        let _ = skyward_sys::kmsg(&format!("the WLAN chip is up before the switch, in {:?}", started.elapsed()));
                    }
                    Err(e) => {
                        let _ = skyward_sys::kmsg(&format!("the WLAN chip did not come up before the switch: {e:#}"));
                    }
                }
            }
            Command::Off => self.off(),
            Command::Settings { auto_join, remember } => {
                self.auto_join = auto_join;
                self.remember = remember;
            }
            Command::Scan => {
                if let Some(r) = &mut self.running {
                    r.scanned_at = Instant::now();
                }
                // A WLAN turned on as the recovery starts, before the data
                // partition is open, read none of the system's networks: read
                // them again here, where a scan is asked for once the page
                // shows and the data it keeps them in is open.
                if self.saved.is_empty() {
                    self.saved = saved_networks();
                    self.publish_saved();
                    if !self.saved.is_empty() {
                        let _ = skyward_sys::kmsg(&format!("the system saved {} networks a recovery can join", self.saved.len()));
                        self.tried_saved = false;
                    }
                }
                if let Some(r) = &self.running {
                    // A scan under way answers FAIL-BUSY, and its results
                    // come all the same.
                    if let Err(e) = r.control.ask("SCAN") {
                        self.lost(e);
                    }
                }
            }
            Command::Join { ssid, name, security, password } => {
                self.retry_hidden = None;
                if self.remember && !password.is_empty() {
                    self.pending = Some((ssid.clone(), password.clone()));
                }
                self.unaddress();
                let mut joined = Joined { ssid, name, security, stage: Stage::Joining };
                if let Err(e) = self.join(&joined, &password) {
                    let _ = skyward_sys::kmsg(&format!("joining {} failed: {e:#}", joined.name));
                    joined.stage = Stage::Failed;
                }
                self.state.joined = Some(joined);
            }
            Command::JoinSaved(ssid) => {
                if let Some(saved) = self.saved.iter().find(|s| s.ssid == ssid) {
                    self.command(Command::Join {
                        ssid: saved.ssid.clone(),
                        name: saved.name.clone(),
                        security: saved.security,
                        password: saved.password.clone(),
                    });
                }
            }
            Command::Leave => {
                self.retry_hidden = None;
                self.unaddress();
                if let Some(r) = &self.running
                    && let Err(e) = r.control.order("REMOVE_NETWORK all")
                {
                    self.lost(e);
                }
                self.state.joined = None;
            }
            Command::Static(st) => {
                self.unaddress();
                let _ = skyward_sys::kmsg(&format!("the address {} is taken as set by hand", st.address));
                self.static_ip = Some(st);
                self.settle_static();
            }
            Command::Dhcp => {
                self.static_ip = None;
                self.unaddress();
                if let Some(j) = &mut self.state.joined {
                    j.stage = Stage::Addressing;
                    self.ask_address();
                }
            }
        }
    }

    /// Put the names of the saved networks in what the pages see.
    fn publish_saved(&mut self) {
        self.state.saved = self
            .saved
            .iter()
            .map(|s| wlan::Known { ssid: s.ssid.clone(), name: s.name.clone(), security: s.security })
            .collect();
    }

    fn on(&mut self) {
        if self.running.is_some() {
            return;
        }
        self.state.power = Power::Starting;
        self.tell.tell(Report::Wlan(self.state.clone()));
        match self.start() {
            Ok(r) => {
                self.running = Some(r);
                self.state.power = Power::On;
                // What the phone's own system joined last, read now that the
                // data partition is open, and joined as soon as a scan shows
                // it in reach.
                self.saved = saved_networks();
                self.publish_saved();
                self.tried_saved = false;
                let _ = skyward_sys::kmsg(&format!("the system saved {} networks a recovery can join", self.saved.len()));
                self.command(Command::Scan);
            }
            Err(e) => {
                let _ = skyward_sys::kmsg(&format!("the WLAN did not come up: {e:#}"));
                self.state.power = Power::Failed(format!("{e:#}"));
            }
        }
    }

    fn start(&self) -> Result<Running> {
        bring_up(&self.cfg, &self.modules)?;
        let mut child = start_supplicant(&self.cfg, self.libraries.as_deref())?;
        let socket = Path::new(HOME).join("sockets").join(&self.cfg.interface);
        let connected = (|| -> Result<(Control, Control)> {
            let control = Control::open(&socket)?;
            ensure!(control.ask("PING")?.trim_end() == "PONG", "wpa_supplicant does not answer PING");
            let monitor = Control::open(&socket)?;
            monitor.attach()?;
            Ok((control, monitor))
        })();
        let (control, monitor) = match connected {
            Ok(both) => both,
            Err(e) => {
                end(&mut child, None);
                return Err(e);
            }
        };
        let mac = iface::hardware_address(&self.cfg.interface)?;
        Ok(Running {
            child,
            control,
            monitor,
            mac,
            found: Vec::new(),
            lease: None,
            asking: None,
            asked: 0,
            probed: 0,
            retry_at: None,
            polled_at: Instant::now(),
            scanned_at: Instant::now(),
            counted: None,
        })
    }

    fn off(&mut self) {
        self.unaddress();
        if let Some(mut r) = self.running.take() {
            end(&mut r.child, Some(&r.control));
        }
        if let Err(e) = iface::set_up(&self.cfg.interface, false) {
            let _ = skyward_sys::kmsg(&format!("{e:#}"));
        }
        self.state = Wlan::default();
    }

    /// The supplicant no longer answers: the WLAN is off, and why is said.
    fn lost(&mut self, e: anyhow::Error) {
        let _ = skyward_sys::kmsg(&format!("the WLAN went away: {e:#}"));
        self.off();
        self.state.power = Power::Failed(format!("{e:#}"));
    }

    fn join(&self, joined: &Joined, password: &str) -> Result<()> {
        let r = self.running.as_ref().context("the WLAN is off")?;
        r.control.order("REMOVE_NETWORK all")?;
        let id: u32 = r.control.ask("ADD_NETWORK")?.trim().parse().context("wpa_supplicant numbered the network with no number")?;
        // One the last scan did not see may hide its name, as one added by
        // hand may.
        let hidden = !r.found.iter().any(|b| b.ssid == joined.ssid);
        for c in supplicant::network_commands(id, &joined.ssid, joined.security, password, hidden)? {
            r.control.order(&c)?;
        }
        r.control.order(&format!("SELECT_NETWORK {id}"))
    }

    /// Read what the supplicant has told.
    fn listen(&mut self) {
        let Some(r) = &self.running else { return };
        let messages = match r.monitor.messages() {
            Ok(m) => m,
            Err(e) => return self.lost(e),
        };
        for m in messages {
            let Some(told) = supplicant::event(&m) else { continue };
            match told {
                Told::ScanResults => {
                    if let Err(e) = self.read_scan() {
                        return self.lost(e);
                    }
                }
                Told::ScanFailed => {}
                Told::Terminating => return self.lost(anyhow::anyhow!("wpa_supplicant ended")),
                other => self.joining(&other),
            }
        }
    }

    fn read_scan(&mut self) -> Result<()> {
        let r = self.running.as_mut().expect("scan results come from a supplicant running");
        let mut found = Vec::new();
        let mut first = 0;
        loop {
            let page = supplicant::bss_list(&r.control.ask(&supplicant::bss_command(first))?)?;
            let Some(last) = page.last() else { break };
            first = last.id + 1;
            found.extend(page);
        }
        self.state.networks = wlan::networks(&found);
        r.found = found;
        self.join_saved();
        Ok(())
    }

    /// Join the best of the networks the phone's own system has saved, if a
    /// scan has one in reach: a recovery that has just turned the WLAN on
    /// should not wait to be told which of the phone's own networks to join.
    ///
    /// The one with the strongest signal, not the one used last: the point
    /// is a network that carries, and the phone's own system joins the last
    /// one it used because it is already out of its pocket where that one
    /// was. A network with no password is left alone — this recovery runs as
    /// root, and a network anyone can join is not one to put the phone's own
    /// files on without being asked. Enhanced Open is kept: it has no
    /// password but it is encrypted.
    ///
    /// It is looked for once per turn of the switch. A saved password that
    /// no longer opens the network is not tried again on every scan, which
    /// would keep the page saying it is joining something that refuses it.
    fn join_saved(&mut self) {
        if !self.auto_join || self.tried_saved || self.state.joined.is_some() {
            return;
        }
        let mut best: Option<(&Saved, i32)> = None;
        for saved in &self.saved {
            if matches!(saved.security, Security::Open) {
                continue;
            }
            let Some(network) = self.state.networks.iter().find(|n| n.ssid == saved.ssid) else { continue };
            if best.is_none_or(|(_, signal)| network.signal > signal) {
                best = Some((saved, network.signal));
            }
        }
        let Some((saved, signal)) = best else {
            // A network saved by the phone's own system that the scan does
            // not show may keep its name to itself. The newest one is tried
            // by name, once, before leaving the WLAN unjoined; a hidden
            // access point answers only a scan that names it.
            let hidden = self.running.as_ref().is_some_and(|r| r.found.iter().any(|bss| bss.ssid.is_empty()));
            if hidden
                && let Some(saved) = self.saved.first().filter(|s| !matches!(s.security, Security::Open))
            {
                self.tried_saved = true;
                let _ = skyward_sys::kmsg(&format!(
                    "joining {}, the last saved network, though the scan did not show it",
                    saved.name
                ));
                return self.command(Command::Join {
                    ssid: saved.ssid.clone(),
                    name: saved.name.clone(),
                    security: saved.security,
                    password: saved.password.clone(),
                });
            }
            return self.join_remembered();
        };
        self.tried_saved = true;
        let _ = skyward_sys::kmsg(&format!("joining {}, the strongest saved network in reach at {signal} dBm", saved.name));
        self.command(Command::Join {
            ssid: saved.ssid.clone(),
            name: saved.name.clone(),
            security: saved.security,
            password: saved.password.clone(),
        });
    }

    /// Join a network whose password was kept, where a scan finds it in
    /// reach and the phone's own system has none saved for it.
    fn join_remembered(&mut self) {
        let found = self.remembered.iter().find_map(|(ssid, password)| {
            let network = self.state.networks.iter().find(|network| network.ssid == *ssid)?;
            (!matches!(network.security, Security::Open)).then(|| {
                (ssid.clone(), network.name.clone(), network.security, password.clone(), network.signal)
            })
        });
        let Some((ssid, name, security, password, signal)) = found else { return };
        self.tried_saved = true;
        let _ = skyward_sys::kmsg(&format!("joining {name}, a password kept from an earlier join, in reach at {signal} dBm"));
        self.command(Command::Join { ssid, name, security, password });
    }

    fn joining(&mut self, told: &Told) {
        let Some(j) = &mut self.state.joined else { return };
        let next = j.on(told);
        let (stage, ssid) = (j.stage.clone(), j.ssid.clone());
        let _ = j;
        match next {
            Next::Show => {}
            Next::Address => match self.static_ip.clone() {
                Some(_) => self.settle_static(),
                None => self.ask_address(),
            },
            Next::Unaddress => self.unaddress(),
            Next::Forget => {
                if let Some(r) = &self.running
                    && let Err(e) = r.control.order("REMOVE_NETWORK all")
                {
                    self.lost(e);
                }
            }
        }
        // A saved network a scan does not show is hidden: when the
        // supplicant cannot find it, try it again later, as its access
        // point may come up.
        let hidden = !self.state.networks.iter().any(|n| n.ssid == ssid);
        let saved = self.saved.iter().any(|s| s.ssid == ssid);
        if hidden && saved && matches!(stage, Stage::NotFound | Stage::Failed) {
            self.retry_hidden.get_or_insert_with(|| Instant::now() + HIDDEN_RETRY);
        } else {
            self.retry_hidden = None;
        }
    }

    /// Ask the network for an address, on a thread of its own.
    fn ask_address(&mut self) {
        let interface = self.cfg.interface.clone();
        let back = self.back.clone();
        let Some(r) = &mut self.running else { return };
        r.retry_at = None;
        if let Some((_, stop)) = r.asking.take() {
            stop.store(true, Ordering::Relaxed);
        }
        r.asked += 1;
        let n = r.asked;
        let stop = Arc::new(AtomicBool::new(false));
        r.asking = Some((n, stop.clone()));
        let mac = r.mac;
        let keeping = r.lease.as_ref().map(|h| (h.lease.clone(), h.phase));
        thread::spawn(move || {
            let answer = match keeping {
                None => dhcp::obtain(&interface, mac, &stop).map(Asked::Got),
                Some((lease, phase)) => dhcp::keep(&interface, mac, &lease, phase > 0, &stop).map(Asked::Kept),
            };
            back.tell(Inbox::Address(n, answer));
        });
    }

    /// Take the address given by hand: set the interface's address, mask,
    /// gateway and DNS, and tell the page it is connected. If the kernel
    /// will not take it, say why and go back to DHCP rather than keep
    /// trying an address that cannot work.
    fn settle_static(&mut self) {
        let Some(st) = self.static_ip.clone() else { return };
        let Some(mac) = self.running.as_ref().map(|r| r.mac) else { return };
        let Some(ssid) = self.state.joined.as_ref().map(|j| j.ssid.clone()) else { return };
        let (signal, frequency) = self.state.networks.iter().find(|n| n.ssid == ssid).map_or((0, 0), |n| (n.signal, n.frequency));
        if let Err(e) = iface::configure(&self.cfg.interface, st.address, st.mask, Some(st.gateway)) {
            let _ = skyward_sys::kmsg(&format!(
                "the manual address did not go: {e:#}; an address is asked for over DHCP instead"
            ));
            self.static_ip = None;
            if let Some(j) = &mut self.state.joined {
                j.stage = Stage::Addressing;
            }
            self.ask_address();
            return;
        }
        *self.servers.lock().expect("the DNS servers are not held by a thread that panicked") = st.dns.clone();
        let Some(j) = &mut self.state.joined else { return };
        j.stage = Stage::Connected(Link {
            address: st.address,
            mask: st.mask,
            router: Some(st.gateway),
            dns: st.dns.clone(),
            signal,
            frequency,
            speed: None,
            generation: None,
            mac: mac.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(":"),
            reach: None,
            by_hand: true,
        });
        let _ = skyward_sys::kmsg(&format!(
            "{} has {} ({}) as its own address, through {}, as set by hand",
            self.cfg.interface, st.address, st.mask, st.gateway
        ));
        self.probe(st.dns.clone());
    }

    fn addressed(&mut self, n: u64, answer: Result<Asked>) {
        // The address by hand has taken: a DHCP answer asked for before it
        // is not wanted.
        if self.static_ip.is_some() {
            if let Some(r) = &mut self.running {
                r.asking = None;
                r.retry_at = None;
            }
            return;
        }
        let Some(r) = &mut self.running else { return };
        if r.asking.as_ref().map(|(m, _)| *m) != Some(n) {
            return;
        }
        r.asking = None;
        let lease = match answer {
            Ok(Asked::Got(lease)) | Ok(Asked::Kept(Kept::Kept(lease))) => lease,
            Ok(Asked::Kept(Kept::Unanswered)) => {
                if let Some(h) = &mut r.lease {
                    h.phase += 1;
                }
                return;
            }
            Ok(Asked::Kept(Kept::Refused)) => {
                self.unaddress();
                return self.ask_address();
            }
            Err(e) if e.is::<skyward_net::Stopped>() => return,
            Err(e) => {
                let _ = skyward_sys::kmsg(&format!("no address: {e:#}"));
                r.retry_at = Some(Instant::now() + RETRY);
                if let Some(j) = &mut self.state.joined {
                    j.stage = Stage::NoAddress(format!("{e:#}"));
                }
                return;
            }
        };
        let same = r.lease.as_ref().is_some_and(|h| (h.lease.address, h.lease.mask, h.lease.router) == (lease.address, lease.mask, lease.router));
        if !same
            && let Err(e) = iface::configure(&self.cfg.interface, lease.address, lease.mask, lease.router)
        {
            let _ = skyward_sys::kmsg(&format!("{e:#}"));
            r.retry_at = Some(Instant::now() + RETRY);
            if let Some(j) = &mut self.state.joined {
                j.stage = Stage::NoAddress(format!("{e:#}"));
            }
            return;
        }
        let _ = skyward_sys::kmsg(&format!(
            "{} has {} ({}) through {:?} for {} s, kept again after {} s",
            self.cfg.interface, lease.address, lease.mask, lease.router, lease.seconds, lease.renew
        ));
        *self.servers.lock().expect("the DNS servers are not held by a thread that panicked") = lease.dns.clone();
        let mut link = Link::new(&lease, r.mac);
        // An address kept keeps how far its network was found to reach; a
        // new one has it looked at.
        link.reach = match &self.state.joined {
            Some(Joined { stage: Stage::Connected(had), .. }) if same => had.reach.clone(),
            _ => None,
        };
        let look = link.reach.is_none().then(|| lease.dns.clone());
        r.lease = Some(Held { lease, at: Instant::now(), phase: 0 });
        if let Some(j) = &mut self.state.joined {
            j.stage = Stage::Connected(link);
        }
        // The password that opened the network is kept, where the page says
        // to keep them.
        if let Some((ssid, password)) = self.pending.take()
            && self.remember
            && !self.remembered.iter().any(|(kept, _)| kept == &ssid)
        {
            self.remembered.push((ssid, password));
            remembered_write(&self.remembered);
        }
        if let Some(dns) = look {
            self.probe(dns);
        }
        self.poll_link();
    }

    /// Look how far the network joined reaches, on a thread of its own, the
    /// page's name looked up in the network's own DNS servers, `dns`.
    fn probe(&mut self, dns: Vec<Ipv4Addr>) {
        let (page, back) = (self.cfg.probe.clone(), self.back.clone());
        let Some(r) = &mut self.running else { return };
        r.probed += 1;
        let n = r.probed;
        thread::spawn(move || {
            let reach = reach::probe(&page, &dns);
            back.tell(Inbox::Reach(n, reach));
        });
    }

    fn reached(&mut self, n: u64, reach: Reach) {
        if self.running.as_ref().is_none_or(|r| r.probed != n) {
            return;
        }
        let Some(Joined { stage: Stage::Connected(link), .. }) = &mut self.state.joined else { return };
        let _ = skyward_sys::kmsg(&format!("the network on {} {reach}", self.cfg.interface));
        link.reach = Some(reach);
    }

    /// Give the address back, and stop asking for one or keeping it.
    fn unaddress(&mut self) {
        let Some(r) = &mut self.running else { return };
        r.retry_at = None;
        if let Some((_, stop)) = r.asking.take() {
            stop.store(true, Ordering::Relaxed);
        }
        if r.lease.take().is_some()
            && let Err(e) = iface::unconfigure(&self.cfg.interface)
        {
            let _ = skyward_sys::kmsg(&format!("{e:#}"));
        }
        // Nothing goes over a network left, and counting starts afresh on
        // the next one.
        if r.counted.take().is_some() {
            self.tell.tell(Report::Traffic(Traffic::default()));
        }
        self.servers.lock().expect("the DNS servers are not held by a thread that panicked").clear();
    }

    fn timers(&mut self) {
        let now = Instant::now();
        let scan = self.running.as_mut().is_some_and(|r| {
            if now >= r.scanned_at + SCAN {
                r.scanned_at = now;
                true
            } else {
                false
            }
        });
        if scan {
            self.command(Command::Scan);
        }
        if let Some(at) = self.retry_hidden
            && now >= at
        {
            self.retry_hidden = Some(now + HIDDEN_RETRY);
            let saved = self.state.joined.as_ref().and_then(|j| {
                matches!(j.stage, Stage::NotFound | Stage::Failed).then(|| j.ssid.clone())
            });
            if let Some(ssid) = saved {
                self.command(Command::JoinSaved(ssid));
            }
        }
        let Some(r) = &mut self.running else { return };
        if r.retry_at.is_some_and(|at| now >= at) {
            r.retry_at = None;
            return self.ask_address();
        }
        if r.asking.is_none()
            && let Some(h) = &r.lease
            && now >= h.due()
        {
            if h.phase >= 2 {
                // The lease ran out with no server to keep it.
                self.unaddress();
                if let Some(j) = &mut self.state.joined {
                    j.stage = Stage::Addressing;
                }
            }
            return self.ask_address();
        }
        if now >= r.polled_at + POLL {
            self.poll_link();
        }
        if let Some(r) = &self.running
            && r.lease.is_some()
            && r.counted.is_none_or(|c| now >= c.at + TRAFFIC)
        {
            self.count(now);
        }
    }

    /// Read what has gone over the interface, and tell how fast it went
    /// since the last reading.
    fn count(&mut self, now: Instant) {
        let stats = Path::new("/sys/class/net").join(&self.cfg.interface).join("statistics");
        let read = |name: &str| -> Result<u64> {
            let path = stats.join(name);
            let text = fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
            text.trim().parse().with_context(|| format!("{} holds no count", path.display()))
        };
        let (rx, tx) = match (read("rx_bytes"), read("tx_bytes")) {
            (Ok(rx), Ok(tx)) => (rx, tx),
            (Err(e), _) | (_, Err(e)) => return self.lost(e),
        };
        let Some(r) = &mut self.running else { return };
        if let Some(c) = r.counted {
            let secs = now.duration_since(c.at).as_secs_f64();
            let rate = |total: u64, before: u64| (total.saturating_sub(before) as f64 / secs).round() as u64;
            self.tell.tell(Report::Traffic(Traffic { rx: rate(rx, c.rx), tx: rate(tx, c.tx) }));
        }
        r.counted = Some(Counted { at: now, rx, tx });
    }

    /// Read the network joined for its signal and speed.
    fn poll_link(&mut self) {
        let Some(r) = &mut self.running else { return };
        r.polled_at = Instant::now();
        let Some(Joined { stage: Stage::Connected(link), .. }) = &mut self.state.joined else { return };
        // A plain STATUS has Android's supplicant tell every listener again
        // that the network is connected; this one leaves that out.
        let (signal, status) = match (r.control.ask("SIGNAL_POLL"), r.control.ask("STATUS-NO_EVENTS")) {
            (Ok(signal), Ok(status)) => (signal, status),
            (Err(e), _) | (_, Err(e)) => return self.lost(e),
        };
        let fields = supplicant::fields(&signal);
        if let Some(rssi) = fields.get("RSSI").and_then(|v| v.parse().ok()) {
            link.signal = rssi;
        }
        if let Some(f) = fields.get("FREQUENCY").and_then(|v| v.parse().ok()) {
            link.frequency = f;
        }
        link.speed = fields.get("LINKSPEED").and_then(|v| v.parse().ok());
        link.generation = supplicant::fields(&status).get("wifi_generation").and_then(|v| v.parse().ok());
    }
}

/// Load the driver where its interface is not there yet, and bring the
/// interface up.
/// Held while the chip is being brought up, so that the page turning the
/// switch on while the start is still preparing waits for it rather than
/// loading the modules a second time.
static BRINGING_UP: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn bring_up(cfg: &Config, modules: &[PathBuf]) -> Result<()> {
    let _held = BRINGING_UP.lock().unwrap_or_else(|e| e.into_inner());
    let net = Path::new("/sys/class/net").join(&cfg.interface);
    if !net.exists() {
        for file in &cfg.firmware {
            place(file)?;
        }
        for path in skyward_modules::load(modules, &cfg.modules)? {
            skyward_sys::kmsg(&format!("loaded {}", path.display()))?;
        }
        for w in &cfg.writes {
            fs::write(&w.path, &w.value).with_context(|| format!("write {} to {}", w.value, w.path))?;
        }
    }
    let until = Instant::now() + INTERFACE_WAIT;
    while !net.exists() {
        ensure!(Instant::now() < until, "the driver made no {} in {} seconds", cfg.interface, INTERFACE_WAIT.as_secs());
        thread::sleep(INTERFACE_POLL);
    }
    // The address the phone keeps for its WLAN, where the configuration names
    // where: the stock system asks the modem for it, and a recovery has none.
    if let Some(mac) = address_for_phone(cfg) {
        match set_mac(&cfg.interface, &mac) {
            Ok(()) => skyward_sys::kmsg(&format!("the WLAN takes the address {}: {}", if cfg.mac.is_some() { "the phone keeps" } else { "it is given" }, show_mac(&mac)))?,
            Err(e) => skyward_sys::kmsg(&format!("the WLAN keeps the address it made up: {e:#}"))?,
        }
    }
    // The driver makes its interface before it will take it up: on a cold
    // start it is still handing the chip its firmware, and the open answers
    // busy until that ends, seconds after the interface appears. Waiting
    // for the interface alone left the first try to fail, and the screen to
    // say so until the WLAN was asked for a second time. The chip also goes
    // away and comes back once as its firmware settles, so an error is
    // waited out while the interface is gone and until the deadline.
    loop {
        match iface::set_up(&cfg.interface, true) {
            Ok(()) => return Ok(()),
            Err(e) if !still_coming_up(&e) && net.exists() => return Err(e),
            Err(e) if Instant::now() >= until => return Err(e),
            Err(_) => thread::sleep(INTERFACE_POLL),
        }
    }
}

/// Whether what the driver answered says it has the interface but is not
/// ready to have it taken up yet.
fn still_coming_up(e: &anyhow::Error) -> bool {
    e.chain().filter_map(|c| c.downcast_ref::<std::io::Error>()).any(|io| io.raw_os_error() == Some(libc::EBUSY))
}

/// Where the phone's own system keeps the networks it has joined, and what
/// it joined them with. Android 11 keeps them in the Wi-Fi module's own
/// folder; older systems keep the same file under /data/misc/wifi.
const SAVED: [&str; 2] = [
    "/data/misc/apexdata/com.android.wifi/WifiConfigStore.xml",
    "/data/misc/wifi/WifiConfigStore.xml",
];

/// One network the system has joined: its name, the password it used, and
/// how it is secured.
struct Saved {
    ssid: Vec<u8>,
    name: String,
    password: String,
    security: Security,
}

/// The networks the system has saved, the one it used last first, as far as
/// a recovery can join them: a login of each user's own and WEP are left
/// out, since a recovery has no account to log in with and does not do WEP.
/// Where the passwords typed for networks are kept.
const REMEMBERED: &str = "/metadata/skyward/wlan.json";

/// The passwords kept, by the network's name.
fn remembered_read() -> Vec<(Vec<u8>, String)> {
    let Ok(text) = fs::read_to_string(REMEMBERED) else { return Vec::new() };
    text.lines()
        .filter_map(|line| {
            let (ssid, password) = line.split_once(':')?;
            let password = String::from_utf8(hex_decode(password)?).ok()?;
            Some((hex_decode(ssid)?, password))
        })
        .collect()
}

fn remembered_write(list: &[(Vec<u8>, String)]) {
    let _ = crate::settings::with_metadata(|| {
        let text: Vec<String> = list.iter().map(|(ssid, password)| format!("{}:{}", hex(ssid), hex(password.as_bytes()))).collect();
        fs::create_dir_all("/metadata/skyward")?;
        fs::write(REMEMBERED, text.join("\n"))?;
        Ok(())
    });
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hex_decode(text: &str) -> Option<Vec<u8>> {
    let digits = text.as_bytes();
    if !digits.len().is_multiple_of(2) {
        return None;
    }
    (0..digits.len() / 2)
        .map(|at| u8::from_str_radix(std::str::from_utf8(&digits[at * 2..at * 2 + 2]).ok()?, 16).ok())
        .collect()
}

fn saved_networks() -> Vec<Saved> {
    let Some(text) = SAVED.iter().find_map(|path| fs::read_to_string(path).ok()) else { return Vec::new() };
    let mut out: Vec<(u32, Saved)> = Vec::new();
    for block in text.split("<Network>").skip(1) {
        let Some(block) = block.split("</Network>").next() else { continue };
        let (Some(key), Some(ssid)) = (field(block, "ConfigKey"), field(block, "SSID")) else { continue };
        // The key ends with how the network is secured: "Act.0"WPA_PSK.
        let security = match key.rsplit('"').next().unwrap_or_default() {
            "NONE" => Security::Open,
            "OWE" => Security::Owe,
            "SAE" => Security::Sae,
            "WPA_PSK" | "WPA2_PSK" => Security::Psk,
            _ => continue,
        };
        let password = field(block, "PreSharedKey").unwrap_or_default();
        // How many starts ago it was last used: the smallest is the latest.
        let used = integer(block, "NumRebootsSinceLastUse").unwrap_or(u32::MAX);
        out.push((used, Saved { ssid: ssid.clone().into_bytes(), name: ssid, password, security }));
    }
    out.sort_by_key(|(used, _)| *used);
    out.into_iter().map(|(_, saved)| saved).collect()
}

/// What the string named `name` in a network's block says, unescaped and
/// without the quotes the store wraps it in.
fn field(block: &str, name: &str) -> Option<String> {
    let open = format!("<string name=\"{name}\">");
    let at = block.find(&open)? + open.len();
    let end = block[at..].find("</string>")? + at;
    let raw = unescape(&block[at..end]);
    Some(raw.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(&raw).to_string())
}

/// The number the integer named `name` in a network's block holds.
fn integer(block: &str, name: &str) -> Option<u32> {
    let open = format!("<int name=\"{name}\" value=\"");
    let at = block.find(&open)? + open.len();
    let end = block[at..].find('"')? + at;
    block[at..end].parse().ok()
}

/// The five characters XML writes as entities, back as themselves.
fn unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let after = &rest[at..];
        let (text, skip) = if after.starts_with("&quot;") {
            ("\"", 6)
        } else if after.starts_with("&apos;") {
            ("'", 6)
        } else if after.starts_with("&lt;") {
            ("<", 4)
        } else if after.starts_with("&gt;") {
            (">", 4)
        } else if after.starts_with("&amp;") {
            ("&", 5)
        } else {
            ("&", 1)
        };
        out.push_str(text);
        rest = &after[skip..];
    }
    out.push_str(rest);
    out
}

/// The address the WLAN takes: the one the configuration names, else one put
/// by hand in /metadata/skyward/wlan_mac, else one found beside the factory
/// data on persist, else one made from the serial. The addresses found on
/// persist are written to the log, so where a phone keeps its own is seen.
fn address_for_phone(cfg: &Config) -> Option<Vec<u8>> {
    match mac_of_phone(cfg) {
        Ok(Some(mac)) => return Some(mac),
        Ok(None) => {}
        Err(e) => {
            let _ = skyward_sys::kmsg(&format!("the phone's WLAN address could not be read: {e:#}"));
        }
    }
    if let Ok(bytes) = fs::read("/metadata/skyward/wlan_mac")
        && let Ok(mac) = parse_mac(&bytes)
    {
        let _ = skyward_sys::kmsg(&format!("the WLAN address is the one kept by hand: {}", show_mac(&mac)));
        return Some(mac);
    }
    if !cfg.mac_from_serial {
        return None;
    }
    // One the user saved from the system's own reading of it, in the
    // folder the recovery keeps its own in.
    if let Ok(bytes) = fs::read("/sdcard/Skyward/wlan_mac.txt")
        && let Ok(mac) = parse_mac(&bytes)
    {
        let _ = skyward_sys::kmsg(&format!("the WLAN address is the one saved in Skyward/wlan_mac.txt: {}", show_mac(&mac)));
        return Some(mac);
    }
    let found = macs_in_persist();
    for (mac, at) in &found {
        let _ = skyward_sys::kmsg(&format!("a WLAN address on persist, {}: {}", at.display(), show_mac(mac)));
    }
    let mut distinct: Vec<Vec<u8>> = Vec::new();
    for (mac, _) in &found {
        if !distinct.contains(mac) {
            distinct.push(mac.clone());
        }
    }
    if distinct.len() == 1 {
        return distinct.into_iter().next();
    }
    made_mac()
}

/// The addresses that files named after a MAC on the factory's partitions
/// hold, and where they are.
fn macs_in_persist() -> Vec<(Vec<u8>, PathBuf)> {
    let mut out = Vec::new();
    for root in ["/mnt/vendor/persist", "/persist"] {
        walk_for_macs(Path::new(root), 0, &mut out);
    }
    out
}

fn walk_for_macs(dir: &Path, depth: u32, out: &mut Vec<(Vec<u8>, PathBuf)>) {
    if depth > 4 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        match entry.file_type() {
            Ok(kind) if kind.is_dir() => walk_for_macs(&path, depth + 1, out),
            Ok(_) if path.file_name().is_some_and(|name| name.to_string_lossy().to_lowercase().contains("mac")) => {
                if let Ok(bytes) = fs::read(&path)
                    && let Ok(mac) = parse_mac(&bytes)
                {
                    out.push((mac, path));
                }
            }
            _ => {}
        }
    }
}

/// An address made from the phone's serial, for a phone that keeps none a
/// recovery can read: the same at every start, marked as a made one.
fn made_mac() -> Option<Vec<u8>> {
    let serial = skyward_sys::prop("ro.serialno")
        .filter(|serial| !serial.is_empty())
        .or_else(|| {
            let cmdline = fs::read_to_string("/proc/cmdline").ok()?;
            cmdline.split_whitespace().find_map(|word| {
                word.strip_prefix("oplusboot.serialno=")
                    .or_else(|| word.strip_prefix("androidboot.serialno="))
                    .map(str::to_string)
            })
        })?;
    // FNV-1a, enough to spread a serial over five bytes.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in serial.bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let mut mac = vec![0x02u8];
    for k in 0..5 {
        mac.push((hash >> (k * 8)) as u8);
    }
    Some(mac)
}

/// The WLAN address the phone keeps, where the configuration names where it
/// keeps it, and none where it names nowhere.
fn mac_of_phone(cfg: &Config) -> Result<Option<Vec<u8>>> {
    let Some(mac) = &cfg.mac else { return Ok(None) };
    // The partition may be mounted already, where the phone's own table
    // mounts it at a start, as persist is: read it there.
    if let Some(at) = mounted_by_name(&mac.partition) {
        let bytes = fs::read(at.join(&mac.path)).with_context(|| format!("read {} on the {} partition", mac.path, mac.partition))?;
        return parse_mac(&bytes).map(Some);
    }
    let at = Path::new(PARTITIONS).join(&mac.partition);
    fs::create_dir_all(&at).with_context(|| format!("make {}", at.display()))?;
    skyward_block::mount::mount_ro(&Path::new(skyward_block::BY_NAME).join(&mac.partition), &at)?;
    let read = fs::read(at.join(&mac.path));
    skyward_block::mount::umount(&at)?;
    let bytes = read.with_context(|| format!("read {} on the {} partition", mac.path, mac.partition))?;
    parse_mac(&bytes).map(Some)
}

/// Where the partition `name` is mounted, as the kernel lists the mounts.
fn mounted_by_name(name: &str) -> Option<PathBuf> {
    // The mount's source need not be the by-name link: the kernel may list
    // the dm device or the disk partition it resolves to.
    let device = fs::canonicalize(Path::new(skyward_block::BY_NAME).join(name)).ok()?;
    let mounts = fs::read_to_string("/proc/self/mounts").ok()?;
    mounts.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        let (dev, at) = (words.next()?, words.next()?);
        (fs::canonicalize(dev).ok()? == device).then(|| PathBuf::from(at.replace("\\040", " ")))
    })
}

/// Six bytes from the file the phone keeps its address in: as hex with
/// colons, dashes or spaces between, as plain hex, or as the bytes
/// themselves, some phones keeping two more of a checksum after them.
fn parse_mac(bytes: &[u8]) -> Result<Vec<u8>> {
    let text = std::str::from_utf8(bytes).ok().map(str::trim);
    if let Some(text) = text {
        let separators = text.chars().all(|c| c.is_ascii_hexdigit() || matches!(c, ':' | '-' | ' '));
        let hex: String = text.chars().filter(char::is_ascii_hexdigit).collect();
        if separators && hex.len() == 12 {
            let mut out = Vec::with_capacity(6);
            for pair in 0..6 {
                out.push(u8::from_str_radix(&hex[pair * 2..pair * 2 + 2], 16).context("read a pair of the address")?);
            }
            return Ok(out);
        }
    }
    ensure!(bytes.len() == 6 || bytes.len() == 8, "the file is {} bytes, not an address of six", bytes.len());
    Ok(bytes[..6].to_vec())
}

/// The address as the pages write it, `aa:bb:cc:dd:ee:ff`.
fn show_mac(mac: &[u8]) -> String {
    mac.iter().map(|byte| format!("{byte:02x}")).collect::<Vec<_>>().join(":")
}

/// Give the interface `mac` as its hardware address, before it is taken up.
fn set_mac(interface: &str, mac: &[u8]) -> Result<()> {
    #[repr(C)]
    struct IfRequest {
        name: [libc::c_char; libc::IFNAMSIZ],
        address: libc::sockaddr,
    }
    ensure!(mac.len() == 6, "an address is six bytes");
    ensure!(interface.len() < libc::IFNAMSIZ, "{interface} is too long for an interface's name");
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").context("open a socket to set the address")?;
    let mut request = IfRequest { name: [0; libc::IFNAMSIZ], address: unsafe { std::mem::zeroed() } };
    for (at, byte) in interface.bytes().enumerate() {
        request.name[at] = byte as libc::c_char;
    }
    request.address.sa_family = libc::ARPHRD_ETHER as libc::sa_family_t;
    for (at, byte) in mac.iter().enumerate() {
        request.address.sa_data[at] = *byte as libc::c_char;
    }
    let asked = unsafe { libc::ioctl(socket.as_raw_fd(), libc::SIOCSIFHWADDR as _, &request) };
    ensure!(asked == 0, "the interface refused the address: {}", std::io::Error::last_os_error());
    Ok(())
}

/// Put a file the driver asks for where the firmware loader looks. One the
/// phone may be without is passed over where the phone has none, and the
/// loader then tells the driver so, as it does in the phone's own system.
fn place(file: &Firmware) -> Result<()> {
    let to = Path::new(FIRMWARE).join(&file.name);
    let dir = to.parent().expect("a firmware file is in a folder");
    fs::create_dir_all(dir).with_context(|| format!("make {}", dir.display()))?;
    let held = |path: &Path| match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if file.optional && e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    };
    let bytes = match &file.partition {
        None => held(Path::new(&file.path)).with_context(|| format!("read {}", file.path))?,
        Some(partition) => {
            let at = Path::new(PARTITIONS).join(partition);
            fs::create_dir_all(&at).with_context(|| format!("make {}", at.display()))?;
            skyward_block::mount::mount_ro(&Path::new(skyward_block::BY_NAME).join(partition), &at)?;
            let read = held(&at.join(&file.path)).with_context(|| format!("read {} on {partition}", file.path));
            skyward_block::mount::umount(&at)?;
            read?
        }
    };
    match bytes {
        Some(bytes) => fs::write(&to, bytes).with_context(|| format!("write {}", to.display())),
        None => skyward_sys::kmsg(&format!("the phone has no {}, and the driver starts without it", file.path)),
    }
}

/// Start the supplicant on the interface, and wait for its control socket.
fn start_supplicant(cfg: &Config, libraries: Option<&Path>) -> Result<Child> {
    let home = Path::new(HOME);
    let sockets = home.join("sockets");
    fs::create_dir_all(&sockets).with_context(|| format!("make {}", sockets.display()))?;
    fs::set_permissions(home, fs::Permissions::from_mode(0o755)).with_context(|| format!("open {} to the supplicant", home.display()))?;
    std::os::unix::fs::chown(&sockets, Some(WIFI), Some(WIFI)).with_context(|| format!("give {} to the supplicant", sockets.display()))?;
    fs::set_permissions(&sockets, fs::Permissions::from_mode(0o770)).with_context(|| format!("keep {} to the supplicant", sockets.display()))?;
    let settings = home.join("wpa_supplicant.conf");
    let mut contents =
        format!("ctrl_interface={}\nupdate_config=0\np2p_disabled=1\npmf=1\nsae_pwe=2\n", sockets.display());
    if let Some(country) = &cfg.country {
        contents.push_str(&format!("country={country}\n"));
    }
    fs::write(&settings, contents).with_context(|| format!("write {}", settings.display()))?;
    fs::set_permissions(&settings, fs::Permissions::from_mode(0o644)).with_context(|| format!("open {} to the supplicant", settings.display()))?;
    let socket = sockets.join(&cfg.interface);
    // One an earlier run left would answer nothing.
    if socket.exists() {
        fs::remove_file(&socket).with_context(|| format!("take away {}", socket.display()))?;
    }
    let mut path: Vec<String> = cfg.libraries.clone();
    if let Some(dir) = libraries {
        path.push(dir.to_string_lossy().into_owned());
    }
    let mut child = Process::new(&cfg.supplicant)
        .args(["-i", &cfg.interface, "-D", "nl80211", "-c"])
        .arg(&settings)
        .env("LD_LIBRARY_PATH", path.join(":"))
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("start {}", cfg.supplicant))?;
    let until = Instant::now() + SOCKET_WAIT;
    while !socket.exists() {
        if let Some(status) = child.try_wait().context("look at wpa_supplicant")? {
            bail!("wpa_supplicant ended as it started: {status}");
        }
        if Instant::now() >= until {
            end(&mut child, None);
            bail!("wpa_supplicant opened no control socket in {} seconds", SOCKET_WAIT.as_secs());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Ok(child)
}

/// End the supplicant: asked to, where it can be, and killed after a while.
fn end(child: &mut Child, control: Option<&Control>) {
    if let Some(c) = control {
        let _ = c.ask("TERMINATE");
        let until = Instant::now() + END_WAIT;
        while Instant::now() < until {
            if let Ok(Some(_)) = child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What Android 11 writes for one network, cut to the parts read here.
    const BLOCK: &str = r#"<Network>
<WifiConfiguration>
<string name="ConfigKey">&quot;Act.0&quot;WPA_PSK</string>
<string name="SSID">&quot;Act.0&quot;</string>
<string name="PreSharedKey">&quot;12345678&quot;</string>
<int name="NumRebootsSinceLastUse" value="59" />
</WifiConfiguration>
</Network>"#;

    fn block(text: &str) -> &str {
        text.split("<Network>").nth(1).expect("a network").split("</Network>").next().expect("its end")
    }

    #[test]
    fn a_saved_network_is_read_as_the_system_wrote_it() {
        let block = block(BLOCK);
        assert_eq!(field(block, "SSID").as_deref(), Some("Act.0"), "the quotes the store wraps it in are not part of the name");
        assert_eq!(field(block, "PreSharedKey").as_deref(), Some("12345678"));
        assert_eq!(integer(block, "NumRebootsSinceLastUse"), Some(59));
        let key = field(block, "ConfigKey").expect("a key");
        assert_eq!(key.rsplit('"').next(), Some("WPA_PSK"), "the key ends with how the network is secured");
    }

    #[test]
    fn the_entities_xml_writes_are_read_back_as_themselves() {
        assert_eq!(unescape("&quot;caf&amp;bar&quot;"), "\"caf&bar\"");
        assert_eq!(unescape("a &lt;b&gt; c &apos;d&apos;"), "a <b> c 'd'");
        assert_eq!(unescape("nothing to unescape"), "nothing to unescape");
        assert_eq!(unescape("a & b"), "a & b", "an ampersand on its own stays one");
    }

    #[test]
    fn a_name_the_store_does_not_hold_is_none() {
        let block = block(BLOCK);
        assert_eq!(field(block, "NoSuchField"), None);
        assert_eq!(integer(block, "NoSuchField"), None);
    }
}
