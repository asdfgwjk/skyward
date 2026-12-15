//! The fast charge switch: the charger's current limit raised while the
//! recovery runs, and put back as the maker set it once it is switched off.

use anyhow::{ensure, Context, Result};
use std::fs;
use std::path::Path;
use std::sync::Mutex;

/// The power supplies that carry the charger's limits: the charger's own
/// on the phones that name it, then the port's and the battery's.
const SUPPLIES: [&str; 3] = ["mtk-master-charger", "usb", "battery"];
/// The limit nodes, and what is written into them while the switch is on:
/// three amperes drawn from the port, five put into the battery.
const LIMITS: [(&str, &str); 2] = [("input_current_limit", "3000000"), ("constant_charge_current_max", "5000000")];

/// What each node held before the switch raised it, so that switching it
/// off writes that back.
static SAVED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// Raise the charger's current limits, or write back what they held.
pub fn apply(on: bool) -> Result<()> {
    let mut saved = SAVED.lock().expect("the fast charge record is not held broken");
    if !on {
        for (path, value) in saved.drain(..) {
            let _ = fs::write(&path, value);
        }
        return Ok(());
    }
    let mut raised = 0;
    for supply in SUPPLIES {
        for (node, target) in LIMITS {
            let path = format!("/sys/class/power_supply/{supply}/{node}");
            if !Path::new(&path).exists() {
                continue;
            }
            let was = fs::read_to_string(&path).unwrap_or_default();
            if !saved.iter().any(|(held, _)| held == &path) {
                saved.push((path.clone(), was));
            }
            fs::write(&path, target).with_context(|| format!("write {target} into {path}"))?;
            raised += 1;
        }
    }
    ensure!(raised > 0, "no charger limit node answered");
    Ok(())
}
