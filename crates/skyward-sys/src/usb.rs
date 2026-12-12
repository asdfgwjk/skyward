//! The functions the USB port offers, which init sets up as
//! `sys.usb.config` asks. While the recovery waits the port rests: it
//! offers adb while adb is on, and files over MTP while file transfer is
//! on, each whatever the other does, and nothing with both off.

use crate::{prop, set_prop, wait_prop};
use anyhow::{ensure, Result};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

static ADB: AtomicBool = AtomicBool::new(true);
static MTP: AtomicBool = AtomicBool::new(false);

/// What the port offers while nothing else has it: file transfer where it is
/// turned on and its function has its descriptors, adb otherwise.
///
/// The two do not go together on every phone. This one's port resets when
/// both functions sit in one configuration: the computer sees the device
/// leave and come back, adb drops with it, and no command outlives a second.
/// So the port carries one or the other, never both, and the switch in the
/// settings page chooses which. Where the function has no descriptors yet — a
/// recovery whose own rules never bring it up, as OPLUS's stock recovery does
/// not — the port stays on adb rather than losing itself to a configuration
/// init cannot make.
pub fn resting() -> &'static str {
    let mtp = MTP.load(Ordering::Relaxed) && prop("sys.usb.ffs.mtp.ready").as_deref() == Some("1");
    rest(ADB.load(Ordering::Relaxed), mtp)
}

/// What a port at rest offers on a phone whose port resets when both
/// functions sit in one configuration: file transfer where it is on and its
/// function has its descriptors, else adb where that is on, else nothing.
fn rest(adb: bool, mtp: bool) -> &'static str {
    match (adb, mtp) {
        (_, true) => "mtp",
        (true, false) => "adb",
        (false, false) => "none",
    }
}

/// Whether a port offering `config` offers MTP.
pub fn offers_mtp(config: &str) -> bool {
    config.split(',').any(|function| function == "mtp")
}

/// Whether the port offers adb while it rests.
pub fn set_adb(on: bool) {
    ADB.store(on, Ordering::Relaxed);
}

/// Whether the port offers MTP while it rests: from when its function has
/// its descriptors until it goes.
pub fn set_mtp(on: bool) {
    MTP.store(on, Ordering::Relaxed);
}

/// Ask init for `config` and wait until it is in place. Going to "none"
/// also waits for adbd to be gone, so its function is free.
///
/// A port already carrying `config` is left alone: writing the property it
/// already holds makes init run the action for it again, and that action
/// fails on the function link it finds in place and on a gadget already
/// bound, which takes the port down and up again — the computer sees the
/// phone leave and come back, and adb with it.
pub fn set(config: &str, timeout: Duration) -> Result<()> {
    if config != "none" && prop("sys.usb.config").as_deref() == Some(config) && prop("sys.usb.state").as_deref() == Some(config) {
        return Ok(());
    }
    // The controller the phone's bootloader named, which a stock recovery
    // sets from its own init; a recovery that has not seen that line yet
    // would otherwise ask init to bind a gadget to no controller.
    if config != "none" {
        if prop("sys.usb.controller").is_none() {
            let named = prop("ro.boot.usbcontroller").or_else(|| prop("vendor.usb.controller")).or_else(|| {
                std::fs::read_dir("/sys/class/udc").ok()?.next()?.ok().map(|entry| entry.file_name().to_string_lossy().into_owned())
            });
            if let Some(controller) = named {
                set_prop("sys.usb.controller", &controller)?;
            }
        }
        if let Some(controller) = prop("sys.usb.controller") {
            peripheral(&controller, timeout);
        }
    }
    set_prop("sys.usb.config", config)?;
    wait_prop("sys.usb.state", config, timeout)?;
    if config == "none" {
        let start = Instant::now();
        while !matches!(prop("init.svc.adbd").as_deref(), None | Some("stopped")) {
            ensure!(start.elapsed() < timeout, "adbd still runs {} ms after the port went to none", timeout.as_millis());
            thread::sleep(Duration::from_millis(10));
        }
    }
    Ok(())
}

/// The port in device mode, where a gadget binds. The phone's own USB
/// companion chip turns it when a computer is plugged in; a recovery that
/// has none of that up leaves the controller as the kernel started it, and
/// nothing ever enumerates. The stock init of this phone's builds turns the
/// role by writing the controller's mode, through "idle" first, which drops
/// whatever role it holds before "peripheral" takes.
fn peripheral(controller: &str, timeout: Duration) {
    let udc = Path::new("/sys/class/udc").join(controller);
    let mode = Path::new("/sys/bus/platform/devices").join(platform()).join("mode");
    if std::fs::read_to_string(&mode).map(|m| m.trim() == "peripheral").unwrap_or(false) && udc.exists() {
        return;
    }
    let switched = if std::fs::write(&mode, "idle").is_ok() {
        let start = Instant::now();
        while udc.exists() && start.elapsed() < timeout {
            thread::sleep(Duration::from_millis(10));
        }
        std::fs::write(&mode, "peripheral").is_ok()
    } else if let Ok(roles) = std::fs::read_dir("/sys/class/usb_role") {
        // The role switch's own interface, where the mode attribute is not.
        let mut wrote = false;
        for role in roles.filter_map(|e| e.ok()) {
            wrote |= std::fs::write(role.path().join("role"), "device").is_ok();
        }
        wrote
    } else {
        false
    };
    if switched {
        let start = Instant::now();
        while !udc.exists() && start.elapsed() < timeout {
            thread::sleep(Duration::from_millis(10));
        }
    }
}

/// What the port is as the kernel and init have it, and what is missing
/// where it does not come up: the configuration init was asked for, the one
/// it made, whether adbd has its descriptors, the controller, the device
/// controllers that are there, the policy, the controller's mode, the
/// charge driver's switch and the role switches. A port whose gadget is
/// bound and whose device controllers are there still shows a computer
/// nothing where the switch in front of them was never turned.
pub fn status() -> String {
    let names = |dir: &str| -> Vec<String> {
        std::fs::read_dir(dir)
            .map(|entries| entries.filter_map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned())).collect())
            .unwrap_or_default()
    };
    let trimmed = |path: &str| std::fs::read_to_string(path).map(|v| v.trim().to_string()).ok();
    let roles = std::fs::read_dir("/sys/class/usb_role")
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .map(|e| {
                    let role = trimmed(&e.path().join("role").to_string_lossy()).unwrap_or_default();
                    format!("{}={role}", e.file_name().to_string_lossy())
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    format!(
        "config {:?} state {:?} ffs.ready {:?} controller {:?} udc {:?} enforcing {} mode {:?} otg_switch {:?} roles {:?}",
        prop("sys.usb.config"),
        prop("sys.usb.state"),
        prop("sys.usb.ffs.ready"),
        prop("sys.usb.controller"),
        names("/sys/class/udc"),
        trimmed("/sys/fs/selinux/enforce").unwrap_or_default(),
        trimmed(&format!("/sys/bus/platform/devices/{}/mode", platform())),
        trimmed("/sys/class/oplus_chg/usb/otg_switch"),
        roles
    )
}

/// The platform device the controller's mode is an attribute of: the
/// controller's own folder, as the phone's bootloader names it, which a
/// stock init writes "peripheral" to.
fn platform() -> String {
    prop("ro.boot.usb.dwc3_msm").filter(|named| !named.is_empty()).unwrap_or_else(|| "a600000.ssusb".to_string())
}

/// Hand the port to `config` through "none", which stops the programs
/// serving it and takes every function off; init then sets the port up
/// once the programs behind the new configuration are ready. A port that
/// holds nothing already is not asked for "none" again: init would run its
/// rule for "none" once more, after `config` is asked for, and the rule's
/// last line writes whatever is asked for then as the port's state, before
/// the port is set up.
pub fn switch(config: &str, timeout: Duration) -> Result<()> {
    let holds_nothing = [prop("sys.usb.config"), prop("sys.usb.state")].iter().all(|held| held.as_deref() == Some("none"));
    if !holds_nothing {
        set("none", timeout)?;
    }
    if config == "none" {
        return Ok(());
    }
    set(config, timeout)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_port_at_rest_offers_what_each_switch_says_whatever_the_other_does() {
        assert_eq!(rest(true, false), "adb");
        assert_eq!(rest(true, true), "mtp", "the port carries one function only");
        assert_eq!(rest(false, true), "mtp", "file transfer goes on with adb off");
        assert_eq!(rest(false, false), "none", "and with both off the port offers nothing");
    }

    #[test]
    fn a_configuration_tells_whether_it_offers_mtp() {
        assert!(offers_mtp("mtp,adb") && offers_mtp("mtp"));
        assert!(!offers_mtp("adb") && !offers_mtp("none") && !offers_mtp("sideload") && !offers_mtp("fastboot"));
    }
}
