//! Going from page to page: one opened over another, gone back from, and
//! what each asks of the runtime as it opens.

use super::*;

impl App {
    /// Open `screen` over the page shown, sliding in over it.
    pub(super) fn open(&mut self, screen: Screen) {
        let screen = if screen == Screen::Decrypt && self.state.data == Data::Open { Screen::DecryptStatus } else { screen };
        self.state.recents.retain(|recent| recent.screen != screen);
        self.state.recents_open = false;
        self.state.recents_from_page = false;
        self.state.resumed_from_recents = false;
        if self.split_active() {
            self.split.as_mut().expect("split active").key_pane = Pane::Detail;
        }
        // A page opens with no keypad up, whatever the page before was
        // typing into.
        self.state.typing = false;
        if !self.split_active() && sheet_screen(screen) {
            if self.sheet_base.is_none() && !self.is_sheet() {
                let dimmed = self.screen() == Screen::Home && self.state.home_group.is_some();
                self.leave(false);
                if let Some(turn) = self.turn.take() {
                    let mut base = turn.left;
                    if !dimmed {
                        base.dim(135.0 / 255.0);
                    }
                    self.sheet_base = Some(base);
                }
            } else {
                self.end_turn();
            }
            self.push(screen);
            return;
        }
        if !self.split_active() && self.is_sheet() {
            self.end_turn();
            self.push(screen);
            return;
        }
        self.leave(false);
        self.push(screen);
    }

    pub(super) fn push(&mut self, screen: Screen) {
        self.state.recents.retain(|recent| recent.screen != screen);
        self.state.recents_open = false;
        self.state.recents_from_page = false;
        self.state.resumed_from_recents = false;
        if screen == Screen::Control {
            self.arm_control();
        }
        self.stack.push((screen, 0.0, Focus::Unset));
        self.settle_page();
        self.refresh();
    }

    /// Snapshot the page as it last showed into a [`Turn`] ready to slide.
    pub(super) fn snapshot_turn(&mut self, back: bool) -> Option<Turn> {
        let view = self.shown.take()?;
        let w = self.pane_w();
        let mut left = self.backdrop.take().filter(|c| c.w == w && c.h == self.page_h()).unwrap_or_else(|| Canvas::new(w, self.page_h()));
        // The `<` comes up with the finger, before its page goes.
        let view = View { pressing: None, ..view };
        let t = self.theme();
        self.paint_page(&mut left, &t, None, &view);
        // A page left within the first frames of sliding in, before it was
        // drawn across, shows its colour where it was not drawn yet.
        if let Some(fr) = self.frame.as_ref().filter(|_| self.cols < w) {
            left.fill_rect(self.cols as f32, 0.0, (w - self.cols) as f32, self.page_h() as f32, fr.bg);
        }
        // A page opened from the home pop-up leaves the pop-up behind it.
        if !back && self.screen() == Screen::Home
            && let Some(menu) = self.frame.as_ref().and_then(|fr| fr.menu.as_ref())
        {
            left.lay(&menu.canvas, menu.at.0, menu.at.1, 1.0);
        }
        Some(Turn { back, left, spring: None, vertical: back && !self.split_active() && sheet_screen(self.screen()) })
    }

    /// The page shown gives way to another, opened over it or, `back`, gone
    /// back to under it: draw it as it last showed, to slide away. Changes
    /// made before the slide's first frame keep the page that showed; a
    /// page rendered anew since it last showed gives way at once.
    pub(super) fn leave(&mut self, back: bool) {
        if let Some(turn) = self.turn.as_mut().filter(|t| t.spring.is_none()) {
            turn.back = back;
            return;
        }
        self.end_turn();
        let Some(turn) = self.snapshot_turn(back) else { return };
        self.turn = Some(turn);
        self.dirty = true;
    }

    /// Set the home page's search bar moving up to the search page's field,
    /// or back down, before the page changes: from where a move not yet
    /// done has it, at the speed it has.
    pub(super) fn start_morph(&mut self, into: bool, now: u64) {
        let (q, speed, title, cancel) = match self.morph.take() {
            Some(m) => {
                let (q, _) = m.at(now);
                let speed = (q - m.at(now.saturating_sub(8)).0) / 0.008;
                (q, speed, m.title, m.cancel)
            }
            None => (if into { 0.0 } else { 1.0 }, 0.0, None, None),
        };
        let target = if into { 1.0 } else { 0.0 };
        // The home page is the page shown, or the one under the search.
        let home = self.stack.len() - if into { 1 } else { 2 };
        // On the way down the keyboard goes with the search page's frame.
        let keyboard = if into { None } else { self.frame.as_ref().map(|fr| keyboard_strip(&self.theme(), fr)) };
        self.morph = Some(Morph {
            into,
            spring: Spring::new(now, (q - target) * 1000.0, speed * 1000.0, MORPH_PERIOD),
            start: now,
            scroll: self.stack[home].1,
            keyboard,
            body: None,
            title,
            cancel,
        });
        self.dirty = true;
    }

    /// Go back a page. Leaving the installing page stops what can be
    /// stopped; while a package is being read or written, the page stays.
    /// In the file manager, back climbs a folder until it reaches the root,
    /// and in a place, until it reaches the place's top.
    /// Return to the home page from a page, leaving the page's workers and
    /// tasks running. The page's menus and keyboard go, and the home pop-up
    /// it came from stays open.
    pub(super) fn background_home(&mut self) {
        self.state.typing = false;
        self.state.recents_open = false;
        self.state.recents_from_page = false;
        self.state.resumed_from_recents = false;
        self.keys_off();
        if self.screen() == Screen::BrowserPage {
            let b = &mut self.state.browser;
            b.menu = false;
            b.editing_url = false;
            b.web_keyboard = false;
        }
        self.go_home();
    }

    /// Put the page shown into the background: its title and last picture
    /// go to the front of the recent-page cards, and its screen is what
    /// the cards open again.
    pub(super) fn remember_recent_page(&mut self) {
        let screen = self.screen();
        if matches!(screen, Screen::Home | Screen::Lock | Screen::LockCredential | Screen::Control) {
            return;
        }
        let title = self.frame.as_ref().map(|fr| fr.title.to_string()).unwrap_or_default();
        let (preview, preview_w, preview_h) = self.recent_preview();
        if let Some(at) = self.state.recents.iter().position(|recent| recent.screen == screen) {
            self.state.recents.remove(at);
        }
        self.state.recents.insert(0, RecentPage { screen, title, preview, preview_w, preview_h });
        self.state.recents.truncate(RECENTS_MAX);
    }

    /// The last picture the page drew, at the page's own shape. The cards
    /// crop it to their shape when they draw it, so it is never stretched.
    fn recent_preview(&self) -> (Vec<u8>, u32, u32) {
        let Some(frame) = self.frame.as_ref() else { return (Vec::new(), 0, 0) };
        let screen_h = self.full_theme().m.h;
        let rows = frame.canvas.held();
        let cols = frame.canvas.cols();
        let (x0, y0) = (cols.start, rows.start);
        let sw = cols.end.saturating_sub(x0);
        let sh = rows.end.min(screen_h).saturating_sub(y0);
        if sw == 0 || sh == 0 {
            return (Vec::new(), 0, 0);
        }
        let shot = frame.canvas.crop(x0, y0, sw, sh);
        let scale = (RECENT_PREVIEW_W as f32 / sw as f32).min(RECENT_PREVIEW_H as f32 / sh as f32);
        let w = ((sw as f32 * scale).round() as u32).clamp(1, RECENT_PREVIEW_W);
        let h = ((sh as f32 * scale).round() as u32).clamp(1, RECENT_PREVIEW_H);
        let pixels = crate::canvas::scaled(&shot.data, sw, sh, w, h);
        // A page's canvas can be transparent (the wallpaper behind it). A
        // preview keeping that transparency would let the page under the
        // cards show through, so lay it over the card colour and keep it
        // opaque.
        let mut out = Canvas::filled(w, h, self.full_theme().pal.card);
        let mut image = Canvas::new(w, h);
        image.data = pixels;
        out.lay(&image, 0, 0, 1.0);
        (out.data.clone(), w, h)
    }

    /// Put the background task cards away. A page that was swiped into the
    /// background comes back to the front; cards opened from the home page
    /// close to the page under them.
    pub(super) fn close_recents(&mut self, now: u64) -> Vec<Effect> {
        if self.state.recents_from_page && !self.state.recents.is_empty() {
            self.state.recents_from_page = false;
            return self.act(Action::RecentPick(0), now);
        }
        self.state.recents_from_page = false;
        self.state.resumed_from_recents = false;
        self.state.recents_open = false;
        self.recents_slide = None;
        self.recents_swipe = None;
        self.refresh();
        Vec::new()
    }

    pub(super) fn back(&mut self, now: u64) -> Vec<Effect> {
        self.back_with(now, true)
    }

    /// Close the page in front without climbing inside a file list: the
    /// card's X uses this for the file manager and a chooser.
    pub(super) fn exit_page(&mut self, now: u64) -> Vec<Effect> {
        self.back_with(now, false)
    }

    fn back_with(&mut self, now: u64, climb: bool) -> Vec<Effect> {
        let mut fx = Vec::new();
        let lifted = 0.0;
        if self.screen() == Screen::Home && self.state.recents_open {
            return self.close_recents(now);
        }
        if self.screen() == Screen::Home && self.state.home_group.take().is_some() {
            self.forget_home_return();
            self.refresh();
            return fx;
        }
        if self.screen() == Screen::BrowserPage && self.state.browser.menu {
            self.state.browser.menu = false;
            self.refresh();
            return fx;
        }
        if self.screen() == Screen::BrowserPage && self.state.browser.keyboard_open() {
            self.state.browser.editing_url = false;
            self.state.browser.web_keyboard = false;
            self.state.typing = false;
            self.refresh();
            return fx;
        }
        if self.screen() == Screen::BrowserPage && self.state.browser.can_back {
            return vec![Effect::BrowserCommand(BrowserCmd::Back)];
        }
        if self.split_active() && self.stack.len() <= 2 {
            if self.screen() == Screen::Search {
                let prev = self.split.as_mut().and_then(|sp| sp.before_search.take()).unwrap_or(Screen::About);
                *self.top_mut() = (prev, 0.0, Focus::Unset);
                if let Some(sp) = &mut self.split {
                    sp.key_pane = Pane::Sidebar;
                }
                self.settle_page();
                self.refresh();
                fx.extend(self.arrive_at(prev));
            } else if self.keys && self.focus_pane() == Pane::Detail {
                self.split.as_mut().expect("split active").key_pane = Pane::Sidebar;
                self.dirty = true;
            }
            return fx;
        }
        if self.stack.len() <= 1 {
            return fx;
        }
        let left = self.screen();
        let keep = climb
            && self.state.resumed_from_recents
            && !self.split_active()
            && left != Screen::Home
            && self.stack.len() >= 2
            && self.stack[self.stack.len() - 2].0 == Screen::Home;
        let morph = !keep
            && !self.split_active()
            && left == Screen::Search
            && self.stack[self.stack.len() - 2].0 == Screen::Home
            && self.morph.is_some();
        if morph {
            self.start_morph(false, now);
        }
        if !self.try_leave(left, climb, now, &mut fx, keep) {
            return fx;
        }
        if keep {
            // A page reopened from the task cards keeps running when it is
            // left for the page (or pop-up) behind it; it goes back into the
            // cards, not out of them.
            self.remember_recent_page();
            self.state.resumed_from_recents = false;
            self.background_home();
            return fx;
        }
        self.state.resumed_from_recents = false;
        let next = if self.stack.len() >= 2 { Some(self.stack[self.stack.len() - 2].0) } else { None };
        let card_transition = !self.split_active()
            && (sheet_screen(left) || next.is_some_and(sheet_screen));
        let returning_home = self.stack.len() >= 2 && self.stack[self.stack.len() - 2].0 == Screen::Home;
        let folding = !morph
            && !card_transition
            && !self.split_active()
            && left != Screen::Home
            && returning_home
            && self.state.home_group.is_some()
            && self.home_return.is_some();
        if card_transition {
            self.end_turn();
        } else if folding {
            self.end_turn();
            let (target, icon) = {
                let origin = self.home_return.as_ref().expect("a page folding home has a tile");
                (origin.target, origin.icon.clone())
            };
            if let Some(turn) = self.snapshot_turn(true) {
                self.shrink = Some(Shrink { page: turn.left, target, icon, start: now, lifted });
                self.dirty = true;
            } else {
                self.leave(true);
            }
        } else if !morph {
            self.leave(true);
        }
        self.stack.pop();
        if left == Screen::Files {
            self.state.wallpaper_picking = false;
        }
        // The OTG page borrows the file manager's folder: going back gives
        // the file manager its own folder again.
        if left == Screen::FilesOtg
            && let Some(path) = self.state.files_before_usb.take()
        {
            self.state.files = Folder::new(&path);
        }
        // A page opened from the control center comes back to it, and the
        // panel is put away then: a page that waits behind a panel is not
        // what going back should leave on the screen.
        if self.screen() == Screen::Control && left != Screen::Control && self.stack.len() > 1 {
            self.clear_control();
            self.stack.pop();
        }
        if !self.stack.iter().skip(1).any(|(screen, ..)| sheet_screen(*screen)) {
            self.sheet_base = None;
        }
        self.state.confirm = 0.0;
        self.settle_page();
        self.refresh();
        // Coming back to the list of backups looks for them again: one may
        // have been made, deleted or opened up to be read since. So does
        // coming back to the partitions after work on one, which may have
        // changed what it holds. And so does coming back to a wipe page,
        // from the decrypt page above all, which opens what is measured
        // and the backups; the reset page has already looked for both.
        match self.screen() {
            Screen::Restore => fx.push(self.find_backups()),
            s @ (Screen::Wipe | Screen::FactoryReset) if left != Screen::FactoryReset => fx.extend(self.arrive_at(s)),
            Screen::Filesystem | Screen::Filesystems if left == Screen::PartWork => fx.push(Effect::ReadFilesystems),
            _ => {}
        }
        fx
    }

    /// Check whether `screen` can be left and clear its transient state.
    /// When `climb` is true, in-page sub-navigation (`Files`, `Choose`,
    /// `WlanAdd`) steps up one level instead of leaving; returns `false` when
    /// leaving is blocked or handled in place. With `keep`, a page leaving
    /// to the background keeps what it is doing instead of being closed.
    pub(super) fn try_leave(&mut self, screen: Screen, climb: bool, now: u64, fx: &mut Vec<Effect>, keep: bool) -> bool {
        let l = self.state.lang;
        match screen {
            Screen::Mount if !keep => self.state.mount_failure = None,
            // Leaving the browser stops it, and what it has under way.
            Screen::BrowserPage => {
                if !keep {
                    self.state.browser.reset_session();
                    fx.push(Effect::StopBrowser);
                }
            }
            // Leaving the library stops the media runtime and its player.
            Screen::Media => {
                if !keep {
                    self.state.media.reset_session();
                    fx.push(Effect::StopMedia);
                }
            }
            // Closing the viewer always pauses what may still be opening or
            // playing and keeps the library's runtime alive; the page under
            // it is the library again.
            Screen::MediaViewer => {
                if !keep {
                    fx.push(Effect::MediaCommand(MediaCmd::Pause));
                    self.state.media.reset_viewer();
                }
            }
            // A slot picked and not switched to is put down.
            Screen::Slot if !keep => self.state.next_slot = None,
            // So is a system; the page stays while the boot partitions are
            // being written, which nothing may cut short.
            Screen::Systems => {
                if !keep {
                    if self.state.systems_work.is_some() {
                        self.say(l.pick(texts::toast::back::WRITING), now);
                        return false;
                    }
                    self.state.system_pick = None;
                    self.state.asking_delete = false;
                }
            }
            Screen::ModuleInfo if !keep => self.state.module_at = None,
            Screen::Files => {
                let folder = &self.state.files;
                if climb && let Some(up) = folder.up().filter(|up| crate::files::climbs(&folder.path, up)) {                    fx.push(Effect::ReadDir(up));
                    return false;
                }
                // Leaving the file manager puts a picked entry down.
                if !keep {
                    self.state.clip = None;
                }
            }
            Screen::Choose(place) => {
                let folder = self.state.folder(Screen::Choose(place));
                if climb && let Some(up) = folder.up().filter(|up| crate::files::climbs(&folder.path, up)) {
                    fx.push(Effect::ReadPlace(place, up));
                    return false;
                }
            }
            Screen::ChooseKo(place) => {
                let folder = self.state.folder(Screen::ChooseKo(place));
                if climb && let Some(up) = folder.up().filter(|up| crate::files::climbs(&folder.path, up)) {
                    fx.push(Effect::ReadKoPlace(place, up));
                    return false;
                }
            }
            Screen::FileInfo if !keep => {
                self.state.file = None;
                self.state.asking_delete = false;
            }
            // Going back from the editor first closes what is open over
            // its text, one thing at a time: the list under its round
            // button, the bar over the keyboard, then the keyboard. A file
            // with changes not saved is left only from the page that asks
            // what to do with them, which opens over the editor.
            Screen::Editor => {
                let ed = self.state.editor.as_ref().expect("the editor page shows a file");
                let (menu, bar, keys, changed) = (ed.menu, ed.bar.is_some(), ed.keys, ed.changed());
                if climb && menu {
                    self.close_menu();
                    return false;
                }
                if climb && bar {
                    self.edit_part(EditPart::Do(EditAct::CloseBar), now);
                    return false;
                }
                if climb && keys {
                    self.edit_part(EditPart::Key(EditKey::HideKeys), now);
                    return false;
                }
                if changed {
                    if self.screen() != Screen::Unsaved {
                        self.close_menu();
                        self.open(Screen::Unsaved);
                    }
                    return false;
                }
                if !keep {
                    self.state.editor = None;
                }
            }
            // Turning the choice down leaves the entry picked, for another
            // folder.
            Screen::Clash if !keep => self.state.clash = None,
            Screen::WlanPassword if !keep => {
                self.state.joining = None;
                self.state.password.clear();
            }
            Screen::WlanNetwork if !keep => self.state.details = None,
            // A list open over the page closes first.
            Screen::WlanAdd => {
                if climb && let Some(a) = self.state.adding.as_mut().filter(|a| a.choosing) {
                    a.choosing = false;
                    self.refresh();
                    return false;
                }
                if !keep {
                    self.state.adding = None;
                    self.state.password.clear();
                }
            }
            // The default-data chooser closes before the page is left.
            Screen::Cellular => {
                if climb && self.state.cellular_choosing {
                    self.state.cellular_choosing = false;
                    self.refresh();
                    return false;
                }
            }
            // The work carries on in its own page, which the tasks page
            // leads back to: leaving it does not stop it.
            Screen::FileJob => {
                if !keep && self.state.job.as_ref().is_some_and(|j| j.outcome.is_some()) {
                    self.state.job = None;
                }
            }
            Screen::Relabel => {
                if !keep && self.state.relabel.as_ref().is_some_and(|j| j.outcome.is_some()) {
                    self.state.relabel = None;
                }
            }
            // Work on a partition cannot be stopped halfway. Done, the
            // partition may hold another filesystem, and what is to be done
            // to it is chosen afresh.
            Screen::PartWork => {
                if !keep && self.state.part_work.as_ref().is_some_and(|w| w.outcome.is_some()) {
                    self.state.part_work = None;
                    self.state.fs_action = FsAction::Repair;
                }
            }
            Screen::RestoreBackup if !keep => {
                self.state.restore = None;
                self.state.asking_delete = false;
            }
            // The page stays while Skyward is updated: once downloaded, the
            // build is written at once, which nothing may cut short.
            // The download carries on in its own page; only the write is
            // the page's own, and it is not cut short by leaving it.
            Screen::SkywardUpdate => {}
            // A restore that has begun writing cannot be stopped.
            Screen::BackupJob => {
                if !keep {
                    let job = self.state.backup_job.as_ref().expect("the backup page shows work");
                    if job.outcome.is_some() {
                        self.state.backup_job = None;
                    }
                }
            }
            _ => {}
        }
        // Nothing has been written while a package is waited for, read or
        // agreed to: leaving the page stops it there, and hands USB back.
        // Work that writes carries on when its page is left, and the tasks
        // page leads back to it; rescue, the computer's session, ends with
        // its page, but for an erase, which runs to its end.
        if screen == Screen::Installing && !keep {
            match self.state.install {
                Install::Starting
                | Install::Opening
                | Install::Locked(_)
                | Install::Waiting
                | Install::Checking { .. }
                | Install::Choosing(_)
                | Install::Confirming { .. }
                | Install::SystemChoosing(_)
                | Install::ConfirmingScript => {
                    self.state.install = Install::Ending;
                    fx.push(Effect::Cancel);
                }
                Install::Wiping if self.state.source == Source::Rescue => {}
                _ if self.state.source == Source::Rescue && !matches!(self.state.install, Install::Idle | Install::Ending) => {
                    self.state.install = Install::Ending;
                    fx.push(Effect::Cancel);
                }
                _ => {}
            }
        }
        true
    }

    /// Whether the page shown follows the work of `page`: that page itself,
    /// or the tasks page that leads to every task.
    pub(super) fn watching(&self, page: Screen) -> bool {
        matches!(self.screen(), shown if shown == page || shown == Screen::Tasks)
    }

    /// What the page shown first asks of the runtime as it shows.
    pub fn arrive(&mut self) -> Vec<Effect> {
        self.arrive_at(self.screen())
    }

    /// What a page asks of the runtime as it opens: what it shows read, or
    /// started. The decrypt page opens the data partition, which is also
    /// how it learns which control a user's screen lock is answered with.
    pub(super) fn arrive_at(&mut self, s: Screen) -> Vec<Effect> {
        match s {
            Screen::Mount => vec![Effect::ReadMounts],
            Screen::BrowserPage => {
                self.state.browser.editing_url = false;
                self.state.browser.web_keyboard = false;
                if matches!(self.state.browser.phase, BrowserPhase::Idle | BrowserPhase::Failed(_)) {
                    self.state.browser.phase = BrowserPhase::Checking;
                    vec![Effect::StartBrowser]
                } else {
                    Vec::new()
                }
            }
            Screen::Media => {
                if self.state.data.storage_open() {
                    if matches!(self.state.media.phase, MediaPhase::Idle | MediaPhase::Locked | MediaPhase::Failed(_)) {
                        self.state.media.reset_session();
                        self.state.media.phase = MediaPhase::Checking;
                        vec![Effect::StartMedia]
                    } else {
                        Vec::new()
                    }
                } else {
                    self.state.media.phase = MediaPhase::Locked;
                    Vec::new()
                }
            }
            Screen::Root | Screen::Advanced => vec![Effect::ReadKernelSu, Effect::ReadModules],
            Screen::Modules => {
                self.state.typing = false;
                vec![Effect::ReadModules]
            }
            Screen::Lsp => vec![Effect::ReadLsp],
            Screen::Filesystems => vec![Effect::ReadFilesystems],
            Screen::Avb => {
                self.state.avb = None;
                self.state.avb_pending = None;
                self.state.avb_confirming = false;
                self.state.avb_notice = None;
                vec![Effect::ReadAvb]
            }
            Screen::Vbmeta => {
                self.state.vbmeta_copies = None;
                self.state.vbmeta_pending = None;
                vec![
                    Effect::FindVbmeta {
                        storage: self.state.data.storage_open(),
                        usb: self.state.usb_drive.is_some(),
                    },
                    Effect::ReadAvb,
                ]
            }
            Screen::Partitions => vec![Effect::ReadPartitions],
            Screen::Wallpaper => {
                self.state.typing = false;
                self.state.wallpaper_picking = false;
                Vec::new()
            }
            Screen::Serve | Screen::Fetch => {
                self.state.typing = false;
                Vec::new()
            }
            Screen::ImageBackup => {
                self.state.image_copies = None;
                vec![Effect::ReadImages]
            }
            Screen::DataApps => {
                self.state.typing = false;
                self.state.data_apps = None;
                vec![Effect::ReadApps { system: false }]
            }
            Screen::SystemApps => {
                self.state.typing = false;
                self.state.system_apps = None;
                vec![Effect::ReadApps { system: true }]
            }
            Screen::Usb => vec![Effect::ScanUsb],
            Screen::Slot | Screen::Reboot => vec![Effect::ReadSlots],
            Screen::Systems => vec![Effect::ReadSystems],
            Screen::Restore => vec![self.find_backups()],
            // The wipe pages tell what wiping takes of the backups kept in
            // internal storage and of a second system, and how much each
            // part holds.
            Screen::Wipe | Screen::FactoryReset => {
                let systems = self.state.dual_boot.then_some(Effect::ReadSystems);
                let measure = self.measure_wipe();
                std::iter::once(self.find_backups()).chain(systems).chain(std::iter::once(measure)).collect()
            }
            Screen::Logs => vec![Effect::ReadLogSources],
            Screen::Files => vec![Effect::ReadDir(self.state.files.path.clone())],
            Screen::FilesOtg => vec![Effect::ReadDir("/mnt/usb".into())],
            Screen::Choose(place) if self.state.place_open(place) => vec![Effect::ReadPlace(place, self.state.folder(s).path.clone())],
            Screen::ChooseKo(place) if self.state.place_open(place) => vec![Effect::ReadKoPlace(place, self.state.folder(s).path.clone())],
            Screen::Search => {
                self.state.search.clear();
                self.state.caret = 0;
                self.state.layer = Layer::Letters;
                Vec::new()
            }
            Screen::Terminal => {
                self.state.layer = Layer::Letters;
                if self.term.is_none() {
                    self.shell_folder = "/".into();
                    vec![Effect::StartShell(self.shell_folder.clone())]
                } else {
                    Vec::new()
                }
            }
            Screen::Decrypt if matches!(self.state.data, Data::Closed | Data::Failed(_)) => self.open_data(),
            // As the stock updater does, the page asks the update server as
            // it opens, once a network is joined and nothing has been heard.
            Screen::Update => {
                let mut fx = vec![Effect::ReadUpdate];
                if self.state.update_server && matches!(self.state.check, Check::Idle | Check::Failed(_)) && self.state.online() {
                    self.state.check = Check::Asking;
                    fx.push(Effect::CheckUpdate);
                }
                fx
            }
            // Skyward's own page asks GitHub the same way.
            Screen::SkywardUpdate if matches!(self.state.skyward_check, SkywardCheck::Idle | SkywardCheck::Failed(_)) && self.state.skyward_online() => {
                self.state.skyward_check = SkywardCheck::Asking;
                vec![Effect::CheckSkyward]
            }
            Screen::Wlan if self.state.wlan.as_ref().is_some_and(|w| w.power == Power::On) => vec![Effect::ScanWlan],
            Screen::Bluetooth => self.bluetooth_scan(),
            _ => Vec::new(),
        }
    }
}


impl App {
    /// The logs the phone has now, which the logs page offers.
    pub fn log_sources_read(&mut self, sources: LogSources) {
        self.state.log_sources = sources;
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn rows_open_pages_and_back_returns() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::Settings));
        assert_eq!(app.screen(), Screen::Settings);
        tap_back(&mut app, &f, &i, 0);
        assert_eq!(app.screen(), Screen::Home);
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::Home, "back on the first page stays there");
    }

    #[test]
    fn going_back_climbs_inside_a_storage_and_leaves_the_page_at_its_root() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::Files));
        app.set_files("/sdcard/Download".into(), Ok(Vec::new()), LISTED);
        assert_eq!(press(&mut app, Key::Back, 0), vec![Effect::ReadDir("/sdcard".into())], "back climbs inside the storage");
        app.set_files("/sdcard".into(), Ok(Vec::new()), LISTED);
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::Home, "back at the storage's own root leaves the page");
    }

    #[test]
    fn going_back_from_a_storage_a_chooser_was_moved_to_leaves_it() {
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        app.act(Action::Open(Screen::Choose(Place::Storage)), 0);
        app.set_place(Place::Storage, "/SD卡".into(), Ok(Vec::new()), LISTED);
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::Home, "back at the card's root leaves the chooser, not into internal storage");
    }

    #[test]
    fn the_card_close_leaves_a_file_page_without_climbing() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::Files));
        app.set_files("/sdcard/Download".into(), Ok(Vec::new()), LISTED);
        assert!(app.card_header_hits().iter().any(|(_, action)| *action == Action::ExitPage), "the file card's X exits");
        assert!(app.act(Action::ExitPage, 0).is_empty());
        assert_eq!(app.screen(), Screen::Home, "X leaves the file manager instead of climbing to /sdcard");

        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        app.act(Action::Open(Screen::Choose(Place::Storage)), 0);
        app.set_place(Place::Storage, "/sdcard/Download".into(), Ok(Vec::new()), LISTED);
        assert!(app.card_header_hits().iter().any(|(_, action)| *action == Action::ExitPage), "the chooser's X exits");
        assert!(app.act(Action::ExitPage, 0).is_empty());
        assert_eq!(app.screen(), Screen::Home, "X cancels the chooser instead of climbing a folder");
    }

    #[test]
    fn the_back_control_stays_put_while_the_page_scrolls() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::Settings));
        app.frame(&f, &i);
        app.touch(Touch::Down(700.0, 2400.0), &f, 0);
        app.touch(Touch::Move(700.0, 2200.0), &f, 0);
        app.touch(Touch::Move(700.0, 2100.0), &f, 0);
        app.touch(Touch::Up, &f, 0);
        assert_eq!(app.top().1, 300.0);
        tap_back(&mut app, &f, &i, 0);
        assert_eq!(app.screen(), Screen::Home);
    }

    #[test]
    fn a_page_opened_slides_in_over_the_page_it_opens_from_and_back_off_it() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let mut c = Canvas::new(W, H);
        app.compose(&mut c, &f, &i, "12:00", 0);
        let home = shot(&c);
        app.open(Screen::BrowserBookmarks);
        assert_eq!(app.screen(), Screen::BrowserBookmarks);
        assert_eq!(app.deadline(1000), Some(0), "it slides frame by frame");
        // The slide sets off with its first frame, the page opened still
        // past the right edge.
        app.compose(&mut c, &f, &i, "12:00", 1000);
        let first = shot(&c);
        app.compose(&mut c, &f, &i, "12:00", 1050);
        let mid = shot(&c);
        app.compose(&mut c, &f, &i, "12:00", 3000);
        assert!(app.turn.is_none(), "come to rest, the page left is let go");
        assert_ne!(app.deadline(3000), Some(0));
        let mount = shot(&c);
        for y in [H / 3, H / 2, H - 200] {
            check_slide(&first, &mount, &home, y, (W, 0, 256));
            check_slide(&mid, &mount, &home, y, slid(false, 50));
        }
        let (front, _, _) = slid(false, 50);
        assert!((front as f32 / W as f32 - 0.728).abs() < 0.01, "about three quarters of the way in after 50 ms: {front}");

        tap_back(&mut app, &f, &i, 4000);
        assert_eq!(app.screen(), Screen::Home);
        app.compose(&mut c, &f, &i, "12:00", 4000);
        let first = shot(&c);
        app.compose(&mut c, &f, &i, "12:00", 4060);
        let mid = shot(&c);
        app.compose(&mut c, &f, &i, "12:00", 6000);
        assert!(app.turn.is_none());
        let home = shot(&c);
        for y in [H / 3, H / 2, H - 200] {
            check_slide(&first, &mount, &home, y, (0, W / 4, ((1.0 - BEHIND_DIM) * 256.0).round() as u32));
            check_slide(&mid, &mount, &home, y, slid(true, 60));
        }
    }

    #[test]
    fn a_page_sliding_has_its_leading_corners_rounded_as_the_screens_are() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.set_screen_corners(140.0);
        let mut c = Canvas::new(W, H);
        app.compose(&mut c, &f, &i, "12:00", 0);
        let home = shot(&c);
        app.open(Screen::BrowserBookmarks);
        app.compose(&mut c, &f, &i, "12:00", 1000);
        app.compose(&mut c, &f, &i, "12:00", 1050);
        let mid = shot(&c);
        app.compose(&mut c, &f, &i, "12:00", 3000);
        let mount = shot(&c);
        let (front, behind, keep) = slid(false, 50);
        let at = |c: &Canvas, x: u32, y: u32| c.data[((y * W + x) * 4) as usize] as u32;
        let y = H - 3;
        assert_eq!(at(&mid, front + 5, y), (at(&home, front + 5 + behind, y) * keep) >> 8, "the corner's tip shows the page behind");
        assert_eq!(at(&mid, front + 140, y), at(&mount, 140, y), "past the corner's curve the page in front is whole");
        assert_eq!(at(&mid, front + 5, H / 2), at(&mount, 5, H / 2), "between the corners its edge is straight");
    }

    #[test]
    fn a_finger_brings_a_sliding_page_to_rest_and_a_page_never_shown_gives_way_at_once() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let mut c = Canvas::new(W, H);
        app.compose(&mut c, &f, &i, "12:00", 0);
        tap_at(&mut app, &f, &i, Action::Open(Screen::Reboot), 1000);
        app.compose(&mut c, &f, &i, "12:00", 1000);
        app.touch(Touch::Down(W as f32 / 2.0, H as f32 / 2.0), &f, 1030);
        assert!(app.turn.is_none(), "a finger brings it to rest");
        app.touch(Touch::Up, &f, 1060);

        // A page rendered anew since it last showed is not drawn as it
        // stands: what replaces it shows at once.
        app.refresh();
        tap_back(&mut app, &f, &i, 2000);
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.turn.is_none());
    }

    #[test]
    fn every_unfinished_entry_now_opens_its_page() {
        let (f, i) = (fonts(), DeviceInfo { slot: Some(Slot::B), ..info() });
        let routes: [(Screen, Screen); 15] = [
            (Screen::Home, Screen::Search),
            (Screen::Home, Screen::Backup),
            (Screen::Home, Screen::Restore),
            (Screen::Home, Screen::Advanced),
            (Screen::Home, Screen::Files),
            (Screen::Home, Screen::Tasks),
            (Screen::Home, Screen::Serve),
            (Screen::Home, Screen::Fetch),
            (Screen::Advanced, Screen::Terminal),
            (Screen::Advanced, Screen::Relabel),
            (Screen::Settings, Screen::Language),
            (Screen::Settings, Screen::TimeZone),
            (Screen::About, Screen::Specs),
            (Screen::About, Screen::License),
            (Screen::Settings, Screen::FontLicense),
        ];
        for (from, to) in routes {
            let mut app = App::new(from, W, H, PPD);
            tap(&mut app, &f, &i, Action::Open(to));
            assert_eq!(app.screen(), to, "from {from:?}");
        }
        let mut app = App::new(Screen::Reboot, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::Slot));
        assert_eq!(app.screen(), Screen::Slot);
    }
}
