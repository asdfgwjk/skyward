//! The verified boot page: what the phone checks as it starts, and a slide
//! that keeps the current slot's vbmeta before turning both checks off in
//! both slots.

use super::*;

/// One slot's vbmeta image and whether its checks are on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvbSlot {
    pub suffix: String,
    pub verity: bool,
    pub verification: bool,
}

impl App {
    /// What the runtime read: the slots, or why it could not.
    pub fn set_avb(&mut self, slots: Result<Vec<AvbSlot>, String>) {
        self.state.avb = Some(slots);
        self.refresh();
    }

    /// A switch asks for a check to be left on or turned off.
    pub(super) fn toggle_avb(&mut self, which: usize) {
        if let Some(off) = self.state.avb_off.get_mut(which) {
            *off = !*off;
            self.dirty = true;
        }
    }

    /// Where the vbmeta copy goes: the card or the drive.
    pub(super) fn avb_place(&mut self, usb: bool) {
        self.state.avb_usb = usb;
        self.dirty = true;
    }

    /// The slide is done: keep the vbmeta, then turn both checks off in both
    /// slots, as the two switches asked.
    pub(super) fn apply_avb(&mut self) -> Vec<Effect> {
        if self.state.avb.as_ref().is_none_or(|slots| slots.is_err()) {
            return Vec::new();
        }
        vec![Effect::SetAvb {
            verity: !self.state.avb_off[0],
            verification: !self.state.avb_off[1],
            usb: self.state.avb_usb,
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn the_switches_ask_for_checks_to_keep_and_the_slide_asks_to_set_them() {
        let mut app = App::new(Screen::Avb, W, H, PPD);
        app.set_avb(Ok(vec![
            AvbSlot { suffix: "_a".into(), verity: false, verification: false },
            AvbSlot { suffix: "_b".into(), verity: true, verification: true },
        ]));
        assert_eq!(
            app.confirmed(Confirm::Avb, 0),
            vec![Effect::SetAvb { verity: false, verification: false, usb: false }],
            "both off, as the page comes up"
        );
        app.act(Action::ToggleAvb(0), 0);
        assert_eq!(
            app.confirmed(Confirm::Avb, 0),
            vec![Effect::SetAvb { verity: true, verification: false, usb: false }]
        );
        app.act(Action::AvbPlace(true), 0);
        assert!(app.state.avb_usb);
    }
}

#[cfg(test)]
mod advanced_tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn advanced_keeps_only_the_tools_the_tools_group_does_not_hold() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Advanced, W, H, PPD);
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        let acts: Vec<Action> = app.frame.as_ref().unwrap().hits.iter().map(|h| h.action).collect();
        for wanted in [Screen::Terminal, Screen::Relabel] {
            assert!(acts.contains(&Action::Open(wanted)), "advanced opens {wanted:?}");
        }
        // These are in the home page's Tools group, or moved out before.
        for gone in [
            Screen::Tasks,
            Screen::Serve,
            Screen::Fetch,
            Screen::Record,
            Screen::Browser,
            Screen::Files,
            Screen::Root,
            Screen::Partitions,
            Screen::Avb,
            Screen::Usb,
            Screen::Logs,
            Screen::Update,
        ] {
            assert!(!acts.contains(&Action::Open(gone)), "advanced no longer opens {gone:?}");
        }
        assert!(!acts.contains(&Action::Open(Screen::Modules)), "the modules moved into the root manager");
    }
}

#[cfg(test)]
mod decrypt_tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn the_open_data_page_keeps_the_remember_switch() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Decrypt, W, H, PPD);
        app.state.data = Data::Open;
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        let acts: Vec<Action> = app.frame.as_ref().unwrap().hits.iter().map(|h| h.action).collect();
        assert!(acts.contains(&Action::Toggle(Switch::RememberPassword)), "the switch is on the page once the data is open");
    }
}
