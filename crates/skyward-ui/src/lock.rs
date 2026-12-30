//! The lock screen's look: its clock and date, the words under them, and
//! how the always-on clock behaves. The AERA theme engine's four tabs are
//! these fields plus the lock wallpaper the wallpaper page already keeps.

use serde::{Deserialize, Serialize};

/// The lock screen's look. Every field has a range the page enforces, so a
/// file written by a later version is brought back to one this version can
/// draw.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LockSkin {
    /// The clock: classic text, an analogue dial, or the two lines.
    pub clock: usize,
    /// Top, centre or bottom of the lock.
    pub clock_placement: usize,
    /// How large the clock is, in percent of its ordinary size.
    pub clock_size: usize,
    /// Follow the accent, white, or the colour chosen by hand.
    pub clock_colour: usize,
    /// The colour chosen by hand.
    pub clock_rgb: [u8; 3],
    /// Full, short, numeric, stacked or hidden.
    pub date_style: usize,
    /// How large the date is, in percent of its ordinary size.
    pub date_size: usize,
    /// White, the clock's colour, or the accent.
    pub date_colour: usize,
    /// Below the clock, above it, or at the bottom.
    pub date_placement: usize,
    /// The words the lock screen keeps under the time.
    pub owner: String,
    /// None or fade when the lock is put away.
    pub animation: usize,
    /// Keep a dim clock on black while the screen is off.
    pub aod: bool,
    /// How bright that clock is, in percent of the panel's range.
    pub aod_brightness: usize,
}

impl Default for LockSkin {
    fn default() -> Self {
        LockSkin {
            clock: 0,
            clock_placement: 0,
            clock_size: 100,
            clock_colour: 1,
            clock_rgb: [0xff, 0xff, 0xff],
            date_style: 0,
            date_size: 100,
            date_colour: 0,
            date_placement: 0,
            owner: String::new(),
            animation: 1,
            aod: false,
            aod_brightness: 2,
        }
    }
}

impl LockSkin {
    /// The look with every value inside the range its page offers, and the
    /// owner's words clear of controls and no longer than a lock screen
    /// keeps.
    pub fn sanitized(mut self) -> LockSkin {
        self.clock = self.clock.min(2);
        self.clock_placement = self.clock_placement.min(2);
        self.clock_size = self.clock_size.clamp(60, 180);
        self.clock_colour = self.clock_colour.min(2);
        self.date_style = self.date_style.min(4);
        self.date_size = self.date_size.clamp(60, 200);
        self.date_colour = self.date_colour.min(2);
        self.date_placement = self.date_placement.min(2);
        self.owner = self
            .owner
            .chars()
            .filter(|c| !c.is_control())
            .take(160)
            .collect();
        self.animation = self.animation.min(1);
        self.aod_brightness = self.aod_brightness.clamp(1, 100);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_lock_skin_is_brought_into_the_ranges_the_page_offers() {
        let skin = LockSkin {
            clock: 9,
            clock_placement: 9,
            clock_size: 400,
            clock_colour: 9,
            date_style: 9,
            date_size: 1,
            date_colour: 9,
            date_placement: 9,
            animation: 9,
            aod_brightness: 900,
            owner: "a\u{7}b\u{1b}c".to_string(),
            ..LockSkin::default()
        }
        .sanitized();
        assert_eq!((skin.clock, skin.clock_placement, skin.clock_size), (2, 2, 180));
        assert_eq!((skin.clock_colour, skin.date_style, skin.date_size), (2, 4, 60));
        assert_eq!((skin.date_colour, skin.date_placement, skin.animation), (2, 2, 1));
        assert_eq!(skin.aod_brightness, 100);
        assert_eq!(skin.owner, "abc");
    }
}
