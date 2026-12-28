//! The verified boot page: the checks of the slot the phone runs from, the
//! second confirmation before one is turned off, and the copies of vbmeta
//! kept to be written back.

use super::*;

/// A copy of the slot's vbmeta image kept somewhere that outlives a start,
/// as the AVB page lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VbmetaCopy {
    pub place: Place,
    /// The file's own name, which says the slot and when it was taken.
    pub name: String,
    /// The slot the image was read from, empty on a phone with one slot.
    pub suffix: String,
    /// Bytes the image takes.
    pub size: u64,
    /// The index it carries, or why it cannot be read as a vbmeta image.
    pub rollback: Result<Rollback, String>,
    /// When it was taken, in Unix seconds.
    pub made: i64,
}

impl App {
    /// What the AVB page's read found, and what the write before it said.
    pub fn avb_read(&mut self, state: Result<avbctl::State, String>, notice: Option<String>) {
        self.state.avb = Some(state);
        self.state.avb_pending = None;
        self.state.avb_confirming = false;
        self.state.avb_notice = notice;
        self.state.confirm = 0.0;
        self.refresh();
    }

    /// The copies of the slot's vbmeta image kept where the phone's storage
    /// has them, or why they could not be read.
    pub fn set_vbmeta_copies(&mut self, copies: Result<Vec<VbmetaCopy>, String>) {
        self.state.vbmeta_copies = Some(copies);
        self.state.vbmeta_pending = None;
        self.state.confirm = 0.0;
        self.refresh();
    }

    /// Saving a copy of vbmeta, or writing one back, ended.
    pub fn vbmeta_notice(&mut self, said: String) {
        self.state.vbmeta_notice = Some(said);
        self.state.vbmeta_pending = None;
        self.state.avb = None;
        self.state.confirm = 0.0;
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    fn state(flags: u32, unlocked: bool) -> avbctl::State {
        avbctl::State { suffix: "_a".into(), flags, unlocked, digest: [0; 32] }
    }

    #[test]
    fn turning_a_check_off_needs_the_second_confirmation() {
        let mut app = App::new(Screen::Avb, W, H, PPD);
        let expected = state(0, true);
        app.avb_read(Ok(expected.clone()), None);
        app.act(Action::AvbToggle(avbctl::Check::Verification), 0);
        assert_eq!(app.state.avb_pending, Some((expected.clone(), avbctl::Check::Verification, true)));
        assert!(app.confirmed(Confirm::Avb, 0).is_empty(), "turning one off only opens the second step");
        assert!(app.state.avb_confirming);
        assert_eq!(
            app.confirmed(Confirm::AvbDisable, 0),
            vec![Effect::SetAvb { expected, check: avbctl::Check::Verification, disabled: true }]
        );
    }

    #[test]
    fn turning_a_check_on_writes_from_the_single_swipe() {
        let mut app = App::new(Screen::Avb, W, H, PPD);
        let expected = state(3, true);
        app.avb_read(Ok(expected.clone()), None);
        app.act(Action::AvbToggle(avbctl::Check::Verification), 0);
        assert_eq!(
            app.confirmed(Confirm::Avb, 0),
            vec![Effect::SetAvb { expected, check: avbctl::Check::Verification, disabled: false }]
        );
    }

    #[test]
    fn a_locked_or_unreadable_slot_offers_no_write() {
        let mut app = App::new(Screen::Avb, W, H, PPD);
        app.avb_read(Ok(state(0, false)), None);
        app.act(Action::AvbToggle(avbctl::Check::Verity), 0);
        assert!(app.state.avb_pending.is_none(), "a locked bootloader offers no write");
        assert!(app.confirmed(Confirm::Avb, 0).is_empty());
        let mut app = App::new(Screen::Avb, W, H, PPD);
        app.avb_read(Err("unreadable".into()), None);
        app.act(Action::AvbToggle(avbctl::Check::Verity), 0);
        assert!(app.state.avb_pending.is_none());
    }

    #[test]
    fn the_avb_and_vbmeta_pages_draw_their_states() {
        let (f, i) = (fonts(), info());
        let mut canvas = Canvas::new(W, H);
        let mut app = App::new(Screen::Avb, W, H, PPD);
        app.avb_read(Ok(state(0, true)), None);
        app.compose(&mut canvas, &f, &i, "12:00", 0);
        app.act(Action::AvbToggle(avbctl::Check::Verification), 0);
        app.compose(&mut canvas, &f, &i, "12:00", 0);
        app.act(Action::AvbConfirmOpen, 0);
        app.compose(&mut canvas, &f, &i, "12:00", 0);

        let mut vb = App::new(Screen::Vbmeta, W, H, PPD);
        vb.avb_read(Ok(state(0, true)), None);
        vb.set_vbmeta_copies(Ok(vec![VbmetaCopy {
            place: Place::Storage,
            name: "vbmeta_a-1.img".into(),
            suffix: "_a".into(),
            size: 2240,
            rollback: Ok(Rollback { index: 1, location: 1, chained: Vec::new() }),
            made: 1,
        }]));
        vb.compose(&mut canvas, &f, &i, "12:00", 0);
        vb.act(Action::VbmetaRestore(0), 0);
        vb.compose(&mut canvas, &f, &i, "12:00", 0);
    }

    #[test]
    fn a_vbmeta_notice_puts_the_pending_copy_down_and_clears_the_read() {
        let mut app = App::new(Screen::Vbmeta, W, H, PPD);
        app.state.avb = Some(Ok(state(0, true)));
        app.state.vbmeta_pending = Some(VbmetaCopy {
            place: Place::Storage,
            name: "vbmeta_a-1.img".into(),
            suffix: "_a".into(),
            size: 2240,
            rollback: Ok(Rollback { index: 1, location: 1, chained: Vec::new() }),
            made: 1,
        });
        app.vbmeta_notice("done".into());
        assert!(app.state.vbmeta_pending.is_none());
        assert!(app.state.avb.is_none());
        assert_eq!(app.state.vbmeta_notice.as_deref(), Some("done"));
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
