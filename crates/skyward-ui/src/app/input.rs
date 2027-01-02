//! Fingers and keys: what a touch on the glass and a key going down or
//! coming up do.

use super::*;

impl App {
    /// Drag the tile the rows show at `(x, y)` to the row the finger is on,
    /// moving it there in the settings' order: the rows above it close up, and
    /// the tiles after it shift down.
    fn reorder_tile(&mut self, k: usize, x: f32, y: f32, scroll: f32) {
        let rows: Vec<Rect> = match &self.frame {
            Some(fr) => fr.hits.iter().filter_map(|h| matches!(h.action, Action::ToggleTile(_)).then_some(h.rect)).collect(),
            None => return,
        };
        // The row the finger is over now is where the tile goes; the rows
        // below move down for it. A tile turned off is not on the center, so
        // there is nowhere for it to go.
        let Some(target) = rows.iter().position(|rect| rect.contains(x, y + scroll)) else { return };
        let id = crate::pages::TILES[k].id;
        let Some(at) = self.state.tiles.iter().position(|tile| tile == id) else { return };
        let to = target.min(self.state.tiles.len().saturating_sub(1));
        if to != at {
            let moved = self.state.tiles.remove(at);
            self.state.tiles.insert(to, moved);
            self.refresh();
        }
    }

    /// An existing cue uses the original click on phones without profiles.
    pub(super) fn touch_feedback(&self, scene: HapticScene, existing: bool) -> Option<Effect> {
        if !self.state.vibrate {
            return None;
        }
        if self.detailed_haptics { Some(Effect::HapticScene(scene)) } else { existing.then_some(Effect::Haptic) }
    }

    /// A control activated by the user, with feedback before its work starts.
    pub(super) fn activate(&mut self, action: Action, now: u64) -> Vec<Effect> {
        let scene = match action {
            Action::Back | Action::CloseSearch => Some(HapticScene::Back),
            Action::Toggle(_) | Action::MountToggle(_) | Action::TickEntry(_) | Action::TickAll => Some(HapticScene::Switch),
            action
                if matches!(action, Action::Type(_) | Action::TermKey(_) | Action::Edit(EditPart::Key(_))) =>
            {
                Some(HapticScene::Key)
            }
            Action::Slider(_) | Action::Pattern | Action::Confirm(_) => None,
            _ => Some(HapticScene::Click),
        };
        let mut fx = self.act(action, now);
        if let Some(cue) = scene.and_then(|scene| self.touch_feedback(scene, false)) {
            fx.insert(0, cue);
        }
        fx
    }

    /// Preview a new slider detent. On release include a detent skipped
    /// while moving too quickly for short pulses to be distinct.
    fn slider_feedback(&mut self, which: Slider, now: u64, released: bool) -> Option<Effect> {
        if !self.detailed_haptics {
            return self.touch_feedback(HapticScene::Slider, released && which == Slider::Vibration);
        }
        let cue = self.touch_feedback(HapticScene::Slider, false)?;
        let detent = (self.level(which) * 10.0).round() as u8;
        if self.slider_haptic.is_some_and(|(last, at)| last == detent || (!released && now.saturating_sub(at) < 80)) {
            return None;
        }
        self.slider_haptic = Some((detent, now));
        Some(cue)
    }

    /// A bottom-edge swipe up: any page goes into the background and the
    /// task cards come up at once. Closing the cards returns to that page,
    /// while cards opened from the home page close to what is under them.
    fn trigger_bottom_gesture(&mut self, home: bool, now: u64) -> Vec<Effect> {
        if self.state.recents_open {
            return self.close_recents(now);
        }
        let from_page = !home;
        if from_page {
            self.remember_recent_page();
            self.background_home();
        }
        self.state.recents_from_page = from_page;
        self.state.resumed_from_recents = false;
        self.state.recents_open = true;
        self.recents_slide = None;
        self.recents_swipe = None;
        self.state.recents_focus = 0;
        self.state.recents_pos = 0.0;
        self.refresh();
        Vec::new()
    }

    pub fn touch(&mut self, mut ev: Touch, f: &Fonts, now: u64) -> Vec<Effect> {
        // A finger on the dark panel lights nothing, as on the phone's own
        // system, where the power key lights it.
        if !self.display_on {
            return Vec::new();
        }
        // The power menu takes every touch while it shows.
        if self.power_menu.is_some() {
            return self.power_menu_touch(ev, now);
        }
        // A finger on the charging screen sends it away for the page, and
        // does nothing else until it lifts.
        if self.charge_shown() {
            if matches!(ev, Touch::Down(..)) {
                self.dismiss_charging(now);
                self.drag = Drag::Waking;
            }
            return Vec::new();
        }
        // The lock is dragged up, one for one with the finger, and the
        // page under it comes back when it is let go far enough.
        if self.screen() == Screen::Lock && self.lock_under.is_some() {
            return self.lock_touch(ev, now);
        }
        // A finger landing just after the panel lit only keeps it awake.
        if matches!(ev, Touch::Down(..)) && self.just_woke(now) {
            self.stir(now);
            self.drag = Drag::Waking;
            return Vec::new();
        }
        // A finger on the glass puts the keys' light out, whatever a key
        // held down was doing comes to nothing, and a page sliding comes to
        // rest.
        if matches!(ev, Touch::Down(..)) {
            if self.keys {
                self.keys = false;
                self.adjusting = false;
                self.dirty = true;
            }
            self.drop_button();
            self.end_turn();
        }
        self.stir(now);
        // A finger landing in the bottom strip may swipe up: from any page
        // it backgrounds that page and opens the background cards; from
        // the home page or the cards it toggles them. A tap still belongs
        // to whatever is there, so only the upward travel takes the
        // gesture.
        if matches!(ev, Touch::Up) {
            self.bottom_gesture = None;
        } else if let Touch::Down(_, y) = ev {
            self.bottom_gesture = None;
            if !self.split_active() && !matches!(self.screen(), Screen::Lock | Screen::Control) {
                let m = self.full_theme().m;
                if y >= m.h as f32 - m.dp(super::BOTTOM_GESTURE_EDGE_DP) {
                    self.bottom_gesture = Some((y, self.screen() == Screen::Home));
                }
            }
        }
        if let Touch::Move(_, y) = ev
            && let Some((start_y, home)) = self.bottom_gesture
            && start_y - y >= self.full_theme().m.dp(super::BOTTOM_GESTURE_SWIPE_DP)
        {
            self.bottom_gesture = None;
            let mut fx = Vec::new();
            if let Drag::BrowserView { last, .. } = &self.drag {
                fx.push(Effect::BrowserCommand(BrowserCmd::TouchUp(last.0, last.1)));
            }
            self.drag = Drag::Idle;
            self.sheet_body_touch = false;
            self.sheet_header_touch = false;
            self.sheet_outside_touch = false;
            self.sheet_edge_touch = false;
            self.row_press = None;
            self.row_art = None;
            self.tile_hold = None;
            self.state.held = None;
            fx.extend(self.trigger_bottom_gesture(home, now));
            return fx;
        }
        let split = self.split_active();
        let sidebar_w = if split {
            let sp = self.split.as_mut().expect("split active");
            let sw = sp.sidebar_w as f32;
            if !matches!(self.drag, Drag::Edge { .. }) {
                match ev {
                    Touch::Down(x, y) if x < sw => {
                        sp.touch_sidebar = true;
                        sp.key_pane = Pane::Sidebar;
                        return self.touch_sidebar(Touch::Down(x, y), now);
                    }
                    Touch::Down(x, y) => {                        sp.touch_sidebar = false;
                        sp.key_pane = Pane::Detail;
                        ev = Touch::Down(x - sw, y);
                    }
                    Touch::Move(x, y) if sp.touch_sidebar => return self.touch_sidebar(Touch::Move(x, y), now),
                    Touch::Move(x, y) => ev = Touch::Move(x - sw, y),
                    Touch::Up if sp.touch_sidebar => {
                        sp.touch_sidebar = false;
                        return self.touch_sidebar(Touch::Up, now);
                    }
                    Touch::Up => {}
                }
            }
            sw
        } else {
            0.0
        };
        // A card page answers in its own small coordinate space. Its header
        // takes the close X and the page's round buttons; a finger in the
        // body is moved into that space so the page's own controls work.
        if !split && self.is_sheet() {
            if let Touch::Down(x, y) = ev {
                self.sheet_body_touch = false;
                self.sheet_header_touch = false;
                self.sheet_outside_touch = false;
                self.sheet_edge_touch = false;
                if let Some(card) = self.sheet_card() {
                    let in_x = x >= card.x as f32 && x < (card.x + card.w as i32) as f32;
                    if self.frame.as_ref().is_some_and(|fr| fr.menu.is_some()) {
                        let in_y = y >= card.y as f32 && y < (card.y + card.h as i32) as f32;
                        if in_x && in_y {
                            self.sheet_body_touch = true;
                            ev = Touch::Down(x - card.x as f32, y - card.y as f32);
                        } else {
                            self.sheet_outside_touch = true;
                            return Vec::new();
                        }
                    } else {
                    let in_y = y >= card.y as f32 && y < (card.y + card.h as i32) as f32;
                    let in_body = in_x && in_y && y >= card.y as f32 + card.body_top;
                    if in_body {
                        self.sheet_body_touch = true;
                        ev = Touch::Down(x - card.x as f32, y - card.y as f32);
                    } else {
                        let hit = if in_x && y >= card.y as f32 && y < card.y as f32 + card.body_top {
                            self.card_header_hits()
                                .into_iter()
                                .find(|(r, _)| r.contains(x, y))
                                .map(|(_, action)| action)
                        } else {
                            None
                        };
                        if let Some(action) = hit {
                            self.field = None;
                            self.drag = Drag::Press { x, y, action: Some(action), edge: None, at: now };
                            self.sheet_header_touch = true;
                        } else {
                            let full = self.full_theme();
                            let edge = full.m.dp(20.0);
                            let side = if x < edge {
                                Some(true)
                            } else if x > full.m.w as f32 - edge {
                                Some(false)
                            } else {
                                None
                            };
                            if side.is_some() && self.can_edge_back() {
                                self.drag = Drag::Press { x, y, action: None, edge: side, at: now };
                                self.sheet_edge_touch = true;
                            } else {
                                self.sheet_outside_touch = true;
                            }
                        }
                        return Vec::new();
                    }
                    }
                }
            } else if self.sheet_edge_touch {
                match ev {
                    Touch::Move(..) => {}
                    Touch::Up => self.sheet_edge_touch = false,
                    _ => {}
                }
            } else if self.sheet_body_touch {
                if let Some(card) = self.sheet_card() {
                    match ev {
                        Touch::Move(x, y) => ev = Touch::Move(x - card.x as f32, y - card.y as f32),
                        Touch::Up => self.sheet_body_touch = false,
                        Touch::Down(..) => {}
                    }
                }
            } else if self.sheet_header_touch {
                match ev {
                    Touch::Move(..) => return Vec::new(),
                    Touch::Up => self.sheet_header_touch = false,
                    _ => {}
                }
            } else if self.sheet_outside_touch {
                match ev {
                    Touch::Move(..) => return Vec::new(),
                    Touch::Up => {
                        self.sheet_outside_touch = false;
                        return Vec::new();
                    }
                    _ => {}
                }
            }
        }
        // The pinyin candidates above the keyboard slide sideways under the
        // finger; a tap on one still picks it, a drag left brings the later
        // ones into the bar.
        match ev {
            Touch::Up => self.ime_swipe = None,
            Touch::Down(x, y) => {
                self.ime_swipe = None;
                if self.state.chinese
                    && !self.state.pinyin.buffer.is_empty()
                    && self
                        .frame
                        .as_ref()
                        .is_some_and(|fr| fr.menu.is_none() && fr.hits.iter().any(|h| h.action == Action::ImeToggle))
                {
                    let t = self.theme();
                    let layout = crate::pages::pinyin_bar_layout(&t, f, &self.state);
                    if layout.scroll_max > 0 && layout.viewport.contains(x, y) {
                        let max = layout.scroll_max;
                        let scroll = self.state.pinyin.scroll.clamp(0, max);
                        self.ime_swipe = Some(ImeSwipe { start_x: x, start_y: y, scroll, max, moved: false });
                    }
                }
            }
            Touch::Move(x, y) => {
                if let Some(swipe) = self.ime_swipe {
                    let (dx, dy) = (swipe.start_x - x, swipe.start_y - y);
                    let t = self.theme();
                    let slop = t.m.dp(8.0);
                    let mut moved = swipe.moved;
                    if !moved {
                        if dx.abs() > slop && dx.abs() > dy.abs() {
                            moved = true;
                            self.drag = Drag::Idle;
                        } else if dy.abs() > slop {
                            self.ime_swipe = None;
                        }
                    }
                    if moved {
                        let scroll = (swipe.scroll + dx.round() as i32).clamp(0, swipe.max);
                        self.ime_swipe = Some(ImeSwipe { moved: true, ..swipe });
                        if scroll != self.state.pinyin.scroll {
                            self.state.pinyin.scroll = scroll;
                            self.refresh_pinyin_bar();
                        }
                        return Vec::new();
                    }
                }
            }
            _ => {}
        }
        // A swipe in from either edge puts the home page's pop-up away, as
        // the back key does. A plain tap beside it does not.
        if let Touch::Down(x, y) = ev
            && !split
            && self.screen() == Screen::Home
            && (self.state.home_group.is_some() || self.state.recents_open)
            && self.can_edge_back()
        {
            let m = self.theme().m;
            let edge = m.dp(20.0);
            if x < edge || x > m.w as f32 - edge {
                self.drag = Drag::Press { x, y, action: None, edge: Some(x < edge), at: now };
                return Vec::new();
            }
        }
        // The recent-page stack follows a sideways drag and settles on the
        // nearest card when it lifts. A tap still picks the card its hit
        // says.
        match ev {
            Touch::Down(x, y) => {
                self.recents_swipe = None;
                if self.screen() == Screen::Home
                    && self.state.recents_open
                    && self.state.recents.len() > 1
                    && self.recents_slide.is_none()
                {
                    let on_clear = self
                        .frame
                        .as_ref()
                        .and_then(|fr| fr.menu.as_ref())
                        .is_some_and(|menu| menu.hits.iter().any(|h| matches!(h.action, Action::RecentClear) && h.rect.contains(x, y)));
                    if !on_clear {
                        self.recents_swipe =
                            Some(RecentsSwipe { start_x: x, start_y: y, pos: self.state.recents_pos, moved: false });
                    }
                }
            }
            Touch::Move(x, y) => {
                if let Some(mut swipe) = self.recents_swipe {
                    let (dx, dy) = (x - swipe.start_x, y - swipe.start_y);
                    let slop = self.theme().m.dp(8.0);
                    if !swipe.moved {
                        if dx.abs() > slop && dx.abs() > dy.abs() {
                            swipe.moved = true;
                        } else if dy.abs() > slop {
                            self.recents_swipe = None;
                            self.drag = Drag::Idle;
                            return Vec::new();
                        }
                    }
                    if swipe.moved {
                        let last = (self.state.recents.len() - 1) as f32;
                        let unit = self.theme().m.w as f32 * 0.45;
                        self.state.recents_pos = (swipe.pos + dx / unit).clamp(0.0, last);
                        self.recents_swipe = Some(swipe);
                        self.drag = Drag::Idle;
                        self.refresh_recents_overlay(f);
                        return Vec::new();
                    }
                }
            }
            Touch::Up => {
                if let Some(swipe) = self.recents_swipe.take()
                    && swipe.moved
                {
                    let last = (self.state.recents.len() - 1) as f32;
                    let to = self.state.recents_pos.round().clamp(0.0, last);
                    self.state.recents_focus = to as usize;
                    self.recents_slide = if (self.state.recents_pos - to).abs() > 0.001 {
                        Some(RecentsSlide { from: self.state.recents_pos, to, at: now })
                    } else {
                        self.state.recents_pos = to;
                        None
                    };
                    self.drag = Drag::Idle;
                    self.refresh_recents_overlay(f);
                    return Vec::new();
                }
            }
        }
        // A list open over the page answers first: a choice is pressed, and
        // a touch anywhere else puts it away where the menu allows that.
        // A back gesture already begun keeps the touch: it lies above the
        // list.
        let edge_drag = matches!(self.drag, Drag::Edge { .. } | Drag::Press { edge: Some(_), .. });
        if !edge_drag
            && let Some(menu) = self.frame.as_ref().and_then(|fr| fr.menu.as_ref())
        {
            match ev {
                Touch::Down(x, y) => {
                    let hit = menu.hits.iter().find(|h| h.rect.contains(x, y)).map(|h| h.action);
                    if let Some(action) = hit {
                        self.drag = Drag::Press { x, y, action: Some(action), edge: None, at: now };
                    } else if menu.outside_closes {
                        if self.menu_open() {
                            self.close_menu();
                        } else {
                            if let Some(fr) = &mut self.frame {
                                fr.menu = None;
                            }
                            if self.screen() == Screen::BrowserPage {
                                self.state.browser.menu = false;
                            }
                            self.state.home_group = None;
                            self.forget_home_return();
                            self.dirty = true;
                        }
                    }
                    return Vec::new();
                }
                Touch::Move(..) => return Vec::new(),
                Touch::Up => {}
            }
        }
        // A finger on the field puts the caret where it is, and slides it
        // along as the finger moves, so letters land where they are aimed.
        if self.state.typing
            && self.screen() != Screen::BackupName
            && let Some(r) = self.frame.as_ref().and_then(|fr| fr.text_field)
        {
            let at = match ev {
                Touch::Down(x, y) | Touch::Move(x, y) => Some((x, y)),
                Touch::Up => None,
            };
            if let Some((x, y)) = at
                && r.contains(x, y + self.top().1)
            {
                let t = self.theme();
                let m = t.m;
                let room = (r.w - m.inner * 2.0 - m.dp(4.0)).max(1.0);
                let px = m.row_title_px;
                let text = self.typing().clone();
                let chars: Vec<char> = text.chars().collect();
                let c = crate::canvas::Canvas::new(1, 1);
                let mut start = 0;
                while start < chars.len() {
                    let shown: String = chars[start..].iter().collect();
                    if c.text_width(&f.heading, &shown, px) <= room {
                        break;
                    }
                    start += 1;
                }
                let rel = (x - (r.x + m.inner)).max(0.0);
                let mut width = 0.0;
                let mut idx = start;
                for (k, ch) in chars[start..].iter().enumerate() {
                    let w = c.text_width(&f.heading, &ch.to_string(), px);
                    if rel < width + w / 2.0 {
                        idx = start + k;
                        break;
                    }
                    width += w;
                    idx = start + k + 1;
                }
                self.state.caret = idx.min(chars.len());
                self.refresh();
                return Vec::new();
            }
        }
        let t = self.theme();
        let m = t.m;
        let (slop, edge) = (m.dp(8.0), m.dp(20.0));
        let scroll = self.top().1;
        let mut fx = Vec::new();
        let pressing = self.pressing();
        match ev {
            Touch::Down(x, y) => {
                self.tracker.clear();
                self.tracker.add(now, y);
                let side = if !split && x < edge {
                    Some(true)
                } else if x > m.w as f32 - edge {
                    Some(false)
                } else {
                    None
                };
                // The first page has nothing to go back to: its edges are
                // like the rest of it.
                let at_edge = side.filter(|_| self.can_edge_back());
                // A swipe in from an edge goes back over whatever the page is
                // doing: a finger landing there leaves a gliding or springing
                // page alone until it drags the page, and presses nothing.
                if at_edge.is_some() && self.in_motion(now) {
                    self.drag = Drag::Press { x, y, action: None, edge: at_edge, at: now };
                    return fx;
                }
                // A terminal's screen or the editor's text gliding stops
                // under a finger landing on it, which holds it to scroll on.
                let glided = self.glide.take().filter(|(glide, ..)| !glide.at(now).1);
                let history = self.frame.as_ref().and_then(|fr| fr.scrollback).filter(|(r, _)| r.contains(x, y + scroll));
                if let (Some(_), Some((_, pitch))) = (glided, history) {
                    self.drag = Drag::History { last: y, carry: 0.0, pitch };
                    return fx;
                }
                // Anywhere else it stops such a page and holds it; the
                // control under the finger is not pressed.
                if self.catch(now) {
                    self.drag = Drag::Scroll { last: y };
                    return fx;
                }
                // The `<` stays put while the page scrolls; under the bar
                // only it answers. A pinned strip answers where it shows,
                // over the rows beneath it, and so does a docked one.
                let back = widgets::back_rect(&t);
                let strip = self.frame.as_ref().and_then(|fr| fr.pinned.as_ref()).map(|p| (p, pinned_top(&t, p, scroll)));
                let on_strip = strip.filter(|&(p, top)| y >= top && y < top + p.canvas.h as f32);
                let dock = self.frame.as_ref().and_then(|fr| fr.dock.as_ref()).map(|d| (d, self.page_h() as f32 - d.canvas.h as f32));
                let on_dock = dock.filter(|&(_, top)| y >= top);
                let button = self
                    .frame
                    .as_ref()
                    .and_then(|fr| fr.buttons().map(|(place, _, a)| (a, widgets::button_rect(&t, place))).find(|(_, r)| r.contains(x, y)));
                let hit = if self.frame.as_ref().is_some_and(|fr| fr.back) && back.contains(x, y) {
                    Some((Action::Back, back))
                } else if let Some(button) = button.filter(|(_, r)| r.contains(x, y)) {
                    Some(button)
                } else if let Some((d, top)) = on_dock {
                    d.hits.iter().find(|h| h.rect.contains(x, y - top)).map(|h| (h.action, Rect { y: h.rect.y + top, ..h.rect }))
                } else if let Some((p, top)) = on_strip {
                    p.hits.iter().find(|h| h.rect.contains(x, y - top)).map(|h| (h.action, Rect { y: h.rect.y + top, ..h.rect }))
                } else if self.bar.on && y < widgets::bar_bottom(&t) {
                    None
                } else {
                    // A search bar folding away answers only on what is
                    // left of it.
                    let fr = self.frame.as_ref();
                    fr.and_then(|fr| fr.hit(x, y + scroll).filter(|h| fr.shown(h.rect, scroll).is_some_and(|r| r.contains(x, y))))
                        .map(|h| (h.action, h.rect))
                };
                let action = hit.map(|h| h.0);
                // A finger on a field of the editor's bar puts its cursor
                // where it lifts or slides.
                self.field = action.and_then(|action| self.field_of(action));
                // A row of the page darkens behind its words a moment after
                // the finger lands on it, if the finger stays.
                let row = hit
                    .filter(|&(a, r)| self.frame.as_ref().is_some_and(|fr| fr.hits.contains(&Hit { rect: r, action: a })))
                    .filter(|&(a, r)| {
                        row_wide(&t, r)
                            && !matches!(
                                a,
                                Action::Open(Screen::Search)
                                    | Action::Confirm(_)
                                    | Action::TypeInto(_)
                                    | Action::Edit(_)
                                    | Action::Type(Cap::Enter)
                            )
                    })
                    .map(|(_, r)| r);
                // A finger held on a control center tile turns the panel
                // into its editing, the way the phone's own is held.
                self.tile_hold = None;
                self.tile_held = false;
                if self.screen() == Screen::Control
                    && let Some((action, _)) = hit
                    && !matches!(action, Action::Slider(_) | Action::Back | Action::Confirm(_) | Action::Pattern)
                {
                    self.tile_hold = Some((now, x, y));
                }
                self.drag = match hit {
                    // A handle of the editor's selection is held at once.
                    Some((Action::Edit(EditPart::Handle(end)), _)) => self.grab_handle(end, x, y + scroll, now),
                    Some((Action::Slider(which), track)) => {
                        self.slider_haptic = None;
                        self.set_slider(&t, which, track, x);
                        fx.extend(self.slider_feedback(which, now, false));
                        Drag::Slider(which, track)
                    }
                    Some((Action::MediaSeek, track)) => {
                        self.media_seek_start(track, x, now);
                        Drag::MediaSeek { track }
                    }
                    Some((Action::Confirm(which), track)) if self.on_knob(track, x) => {
                        let knob_x = track.x + (track.w - track.h) * self.state.confirm;
                        Drag::Confirm { which, track, grab: x - knob_x }
                    }
                    Some((Action::Pattern, _)) => {
                        self.state.pattern.clear();
                        self.trace(&t, x, y + scroll);
                        if !self.state.pattern.is_empty() {
                            fx.extend(self.touch_feedback(HapticScene::Key, false));
                        }
                        Drag::Pattern
                    }
                    // A control center notification answers a left sweep by
                    // opening its delete button, and a vertical drag by
                    // scrolling the list.
                    Some((Action::NoticeRow(index), _)) => {
                        Drag::Notice { index, x0: x, y0: y, scroll0: self.state.notice_scroll, decided: false }
                    }
                    // The page the browser draws takes the finger itself, in
                    // its own coordinates, from the first touch to the last.
                    Some((Action::BrowserViewport, rect)) if at_edge.is_none() => {
                        let full_h = rect.w * (FRAME_HEIGHT as f32 / FRAME_WIDTH as f32);
                        let pt = super::browser::map_viewport_point(rect, full_h, x, y + scroll);
                        fx.push(Effect::BrowserCommand(BrowserCmd::TouchDown(pt.0, pt.1)));
                        Drag::BrowserView { rect, last: pt }
                    }
                    _ => {
                        if let Some(rect) = row {
                            self.row_press = Some(RowPress { rect, rise: now + ROW_PRESS_DELAY_MS, fall: None });
                            self.row_art = None;
                        }
                        Drag::Press { x, y, action, edge: at_edge, at: now }
                    }
                };
            }
            Touch::Move(x, y) => match std::mem::replace(&mut self.drag, Drag::Idle) {
                Drag::Press { x: x0, y: y0, action, edge: at_edge, at } => {
                    self.tracker.add(now, y);
                    let (dx, dy) = (x - x0, y - y0);
                    self.drag = match at_edge {
                        // Sliding across the editor's text along it puts the
                        // cursor under the finger, while a drag up and down
                        // still scrolls.
                        None if self.screen() == Screen::Editor && action.is_none() && dx.abs() > slop && dx.abs() > dy.abs() => {
                            self.text_tapped(x, y + scroll, now);
                            self.dirty = true;
                            Drag::Press { x: x0, y: y0, action, edge: at_edge, at }
                        }
                        // The mark at the editor's edge is dragged from
                        // where the finger took it.
                        _ if dy.abs() > slop && action == Some(Action::Edit(EditPart::Thumb)) => {
                            let grab = self.thumb_grab(y0);
                            self.drag_thumb(grab, y);
                            Drag::Thumb { grab }
                        }
                        Some(from_left) if dx.abs() > slop && dx.abs() > dy.abs() => {
                            self.dirty = true;
                            Drag::Edge { start: x0 + sidebar_w, from_left, armed: false, x: x + sidebar_w, cy: y0 - m.dp(CUE_LIFT_DP) }
                        }
                        // Swiping up a lock without a page under it shows
                        // the page that opens the data partition.
                        _ if self.screen() == Screen::Lock && dy < -slop => {
                            fx.extend(self.act(Action::Back, now));
                            Drag::Idle
                        }
                        // Dragging down from the status bar of any page opens
                        // the control center, as the phone's own opens it.
                        _ if self.screen() != Screen::Control
                            && y0 < m.dp(48.0)
                            && dy > slop
                            && dy > dx.abs() => {
                            fx.extend(self.act(Action::Open(Screen::Control), now));
                            Drag::Idle
                        }
                        // Dragging up the control center's panel carries it
                        // with the finger; let go far enough, it goes.
                        _ if self.screen() == Screen::Control && self.control_under.is_some() && dy < -slop && dy.abs() > dx.abs() => {
                            self.control_pull(y0, y, now);
                            Drag::ControlPanel { y0 }
                        }
                        // A control center with no page under it still goes
                        // at a swipe.
                        _ if self.screen() == Screen::Control && dy < -slop && dy.abs() > dx.abs() => {
                            fx.extend(self.act(Action::Back, now));
                            Drag::Idle
                        }
                        // A tile is dragged along the page that chooses it to
                        // put it where it goes, rather than scrolling it.
                        _ if dy.abs() > slop
                            && matches!(action, Some(Action::ToggleTile(_)))
                            && self.screen() == Screen::Tiles =>
                        {
                            if let Some(Action::ToggleTile(k)) = action {
                                self.reorder_tile(k, x, y, scroll);
                                Drag::Tiles { tile: k }
                            } else {
                                Drag::Press { x: x0, y: y0, action, edge: at_edge, at }
                            }
                        }
                        // With a keypad up the page stays put: the keypad
                        // is drawn at the foot of the screen, and a page
                        // sliding under it would take the keypad with it.
                        _ if self.state.typing => Drag::Press { x: x0, y: y0, action, edge: at_edge, at },
                        _ if dy.abs() > slop => {
                            let history = self.frame.as_ref().and_then(|fr| fr.scrollback).filter(|(r, _)| r.contains(x0, y0 + scroll));
                            if let Some((_, pitch)) = history {
                                self.scroll_history(y0, y, 0.0, pitch)
                            } else {
                                // A page still gliding or springing back is
                                // caught where it has got to; one at rest
                                // follows the finger from where it came down.
                                if !self.catch(now) {
                                    self.drag_by(y0 - y);
                                }
                                Drag::Scroll { last: y }
                            }
                        }
                        _ => Drag::Press { x: x0, y: y0, action, edge: at_edge, at },
                    };
                    if !matches!(self.drag, Drag::Press { .. }) {
                        self.let_row_go(now);
                        self.tile_hold = None;
                    }
                }
                Drag::Scroll { last } => {
                    self.tracker.add(now, y);
                    self.drag_by(last - y);
                    self.drag = Drag::Scroll { last: y };
                }
                Drag::Edge { start, from_left, armed, cy, .. } => {
                    let travel = if from_left { x - start } else { start - x };
                    let ready = travel > m.dp(BACK_SWIPE_DP);
                    // A tap of the motor as the `<` appears, as the system
                    // gives.
                    if ready && !armed {
                        fx.extend(self.touch_feedback(HapticScene::Back, true));
                    }
                    self.drag = Drag::Edge { start, from_left, armed: ready, x, cy };
                    self.dirty = true;
                }
                Drag::Slider(which, track) => {
                    self.set_slider(&t, which, track, x);
                    fx.extend(self.slider_feedback(which, now, false));
                    self.drag = Drag::Slider(which, track);
                }
                Drag::MediaSeek { track } => {
                    self.media_seek_move(track, x);
                    self.drag = Drag::MediaSeek { track };
                }
                Drag::Confirm { which, track, grab } => {
                    let travel = (track.w - track.h).max(1.0);
                    self.state.confirm = ((x - grab - track.x) / travel).clamp(0.0, 1.0);
                    self.repaint_confirm(&t, f, which, track);
                    self.drag = Drag::Confirm { which, track, grab };
                }
                Drag::Pattern => {
                    let before = self.state.pattern.len();
                    self.trace(&t, x, y + scroll);
                    if self.state.pattern.len() > before {
                        fx.extend(self.touch_feedback(HapticScene::Key, false));
                    }
                    self.drag = Drag::Pattern;
                }
                Drag::BrowserView { rect, last } => {
                    let full_h = rect.w * (FRAME_HEIGHT as f32 / FRAME_WIDTH as f32);
                    let pt = super::browser::map_viewport_point(rect, full_h, x, y + scroll);
                    if pt != last {
                        fx.push(Effect::BrowserCommand(BrowserCmd::TouchMove(pt.0, pt.1)));
                    }
                    self.drag = Drag::BrowserView { rect, last: pt };
                }
                Drag::History { last, carry, pitch } => {
                    self.tracker.add(now, y);
                    self.drag = self.scroll_history(last, y, carry, pitch);
                }
                Drag::Handle { off, next, .. } => {
                    self.move_handle(off, (x, y));
                    self.drag = Drag::Handle { off, at: (x, y), next };
                }
                Drag::Thumb { grab } => {
                    self.drag_thumb(grab, y);
                    self.drag = Drag::Thumb { grab };
                }
                Drag::Notice { index, x0, y0, scroll0, decided } => {
                    if decided {
                        self.drag = Drag::Notice { index, x0, y0, scroll0, decided };
                    } else {
                        let (dx, dy) = (x - x0, y - y0);
                        if dx.abs() > slop && dx.abs() > dy.abs() {
                            if dx < 0.0 {
                                self.state.notice_open = Some(index);
                            } else if self.state.notice_open == Some(index) {
                                self.state.notice_open = None;
                            }
                            self.dirty = true;
                            self.drag = Drag::Notice { index, x0, y0, scroll0, decided: true };
                        } else if dy.abs() > slop && dy.abs() > dx.abs() {
                            self.state.notice_scroll = (scroll0 + (y0 - y)).clamp(0.0, self.notice_max_scroll());
                            self.dirty = true;
                            self.drag = Drag::NoticeScroll { y0, scroll0 };
                        } else {
                            self.drag = Drag::Notice { index, x0, y0, scroll0, decided };
                        }
                    }
                }
                Drag::NoticeScroll { y0, scroll0 } => {
                    self.state.notice_scroll = (scroll0 + (y0 - y)).clamp(0.0, self.notice_max_scroll());
                    self.dirty = true;
                    self.drag = Drag::NoticeScroll { y0, scroll0 };
                }
                Drag::Waking => self.drag = Drag::Waking,
                Drag::Held => self.drag = Drag::Held,
                Drag::ControlPanel { y0 } => {
                    self.control_pull(y0, y, now);
                    self.drag = Drag::ControlPanel { y0 };
                }
                Drag::Tiles { tile } => {
                    self.reorder_tile(tile, x, y, scroll);
                    self.drag = Drag::Tiles { tile };
                }
                Drag::Idle => {}
            },
            Touch::Up => {
                self.tile_hold = None;
                match std::mem::replace(&mut self.drag, Drag::Idle) {
                Drag::ControlPanel { .. } => self.control_release(now),
                Drag::Notice { index, decided: false, .. } => {
                    if self.state.notice_open == Some(index) {
                        self.state.notice_open = None;
                        self.dirty = true;
                    }
                }
                Drag::Notice { .. } | Drag::NoticeScroll { .. } => {}
                Drag::Press { action: Some(_), .. } if self.tile_held => {
                    // The hold already turned the panel into its editing;
                    // the tile under it is not pressed as well.
                    self.tile_held = false;
                    self.dirty = true;
                }
                // A tap on the editor's text, the mark that scrolls it
                // included, puts the cursor there.
                Drag::Press { x, y, action: None | Some(Action::Edit(EditPart::Thumb)), .. } if self.screen() == Screen::Editor => {
                    self.text_tapped(x, y + scroll, now)
                }
                Drag::Press { x, action: Some(a), .. } => {
                    if let Some(p) = &mut self.row_press {
                        p.lift(now);
                    }
                    let field = self.field.take();
                    fx.extend(self.activate(a, now));
                    // A tap on a field also puts its cursor where the
                    // finger was.
                    if let Some(field) = field {
                        self.put_caret(&field, x);
                    }
                }
                Drag::Handle { .. } => self.drop_handle(),
                Drag::History { pitch, .. } => {
                    // A finger lifted while still moving sends the rows
                    // gliding on.
                    let speed = self.tracker.velocity(now);
                    if speed.abs() >= m.dp(MIN_FLING_DP) {
                        let speed = speed.clamp(-m.dp(MAX_FLING_DP), m.dp(MAX_FLING_DP));
                        self.glide = Some((Fling::new(now, 0.0, speed, self.px_per_dp * 160.0), pitch, 0));
                    }
                }
                Drag::Scroll { .. } if self.pull != 0.0 => {
                    // A page let go past its end springs back.
                    self.bounce = Some(Spring::new(now, motion::rubber(self.pull, self.page_h() as f32), 0.0, 0.4));
                    self.pull = 0.0;
                    self.dirty = true;
                }
                Drag::Scroll { .. } => {
                    // A finger lifted while still moving sends the page
                    // gliding on. One lifted slower leaves it where it is,
                    // but for a search bar part folded, which settles
                    // folded or unfolded; so does one lifted in the fold
                    // whose glide would end in it too.
                    let speed = -self.tracker.velocity(now);
                    let folding = |s: f32| self.frame.as_ref().is_some_and(|fr| fr.settle(s) != s);
                    let glide = (speed.abs() >= m.dp(MIN_FLING_DP)).then(|| {
                        let speed = speed.clamp(-m.dp(MAX_FLING_DP), m.dp(MAX_FLING_DP));
                        Fling::new(now, scroll, speed, self.px_per_dp * 160.0)
                    });
                    match glide {
                        Some(glide) if !(folding(scroll) && folding(glide.at(u64::MAX).0)) => self.fling = Some(glide),
                        _ => self.settle_fold(now),
                    }
                }
                Drag::Edge { armed: true, .. } => fx.extend(self.act(Action::Back, now)),
                Drag::Edge { start, from_left, x, cy, .. } => {
                    // Short of going back, the cue sinks back into the edge.
                    let travel = if from_left { x - start } else { start - x };
                    let depth = widgets::back_cue_depth(&t, travel);
                    self.cue = Some((from_left, cy, Spring::new(now, depth, 0.0, 0.15)));
                    self.dirty = true;
                }
                Drag::Confirm { which, track, .. } => {
                    let done = self.state.confirm > SLID;
                    self.state.confirm = 0.0;
                    self.repaint_confirm(&t, f, which, track);
                    if done {
                        fx.extend(self.touch_feedback(HapticScene::Click, false));
                        fx.extend(self.confirmed(which, now));
                    }
                }
                Drag::Pattern => fx.extend(self.drawn(now)),
                Drag::BrowserView { last, .. } => fx.push(Effect::BrowserCommand(BrowserCmd::TouchUp(last.0, last.1))),
                Drag::MediaSeek { .. } => {
                    if let Some(effect) = self.media_seek_end(now) {
                        fx.push(effect);
                    }
                }
                // Let go, the strength slider taps the motor as strongly as
                // it was left at.
                Drag::Slider(which, _) => {
                    fx.extend(self.slider_feedback(which, now, true));
                    if which == Slider::BluetoothVolume && self.state.bluetooth_audio {
                        if let Some(volume) = self.state.bluetooth_volume {
                            fx.push(Effect::BluetoothVolume {
                                percent: (volume * 100.0).round().clamp(0.0, 100.0) as u8,
                            });
                        }
                    }
                }
                _ => {}
                }
            },
        }
        if self.pressing() != pressing {
            self.dirty = true;
        }
        // A key of the on-screen keyboard, or a choice of a list open over
        // the page, shows held down while the finger rests on it.
        let held = match self.drag {
            Drag::Press { action: Some(a @ (Action::Type(_) | Action::PickSecurity(_) | Action::CellularPickData(_) | Action::Edit(_) | Action::NewFolder | Action::NewFile)), .. } => Some(a),
            Drag::Thumb { .. } => Some(Action::Edit(EditPart::Thumb)),
            _ => None,
        };
        if held != self.state.held {
            let was = std::mem::replace(&mut self.state.held, held);
            // Only the rows of what is let go and what is held change.
            let rects: Option<Vec<Rect>> = self
                .frame
                .as_ref()
                .and_then(|fr| [was, held].into_iter().flatten().map(|a| fr.hits.iter().find(|h| h.action == a).map(|h| h.rect)).collect());
            match rects {
                Some(rects) => rects.into_iter().for_each(|r| self.refresh_rows(r.y.floor() as u32, (r.y + r.h).ceil() as u32)),
                None => self.refresh(),
            }
        }
        fx
    }

    /// How far the control center's notification list may be scrolled.
    fn notice_max_scroll(&self) -> f32 {
        let Some(rect) = self.frame.as_ref().and_then(|fr| fr.notice_rect) else { return 0.0 };
        let m = self.theme().m;
        let row = m.dp(crate::app::NOTICE_CARD_DP);
        let gap = m.dp(crate::app::NOTICE_GAP_DP);
        let n = self.state.notices.len() as f32;
        let content = if n == 0.0 { 0.0 } else { n * (row + gap) - gap };
        (content - rect.h).max(0.0)
    }

    pub(super) fn pressing(&self) -> Option<Action> {
        let button = |a: Action| self.frame.iter().flat_map(|fr| fr.buttons()).any(|(_, _, of)| of == a);
        match self.drag {
            Drag::Press { action: Some(a @ (Action::Back | Action::CloseSearch | Action::Open(Screen::Search))), .. } => Some(a),
            Drag::Press { action: Some(a), .. } if button(a) => Some(a),
            _ => None,
        }
    }

    /// The finger left the row it held, scrolling the page or swiping: a
    /// row not darkening yet never does, and one darkening fades back.
    fn let_row_go(&mut self, now: u64) {
        if scroll::let_row_go(&mut self.row_press, &mut self.row_art, now) {
            self.dirty = true;
        }
    }

    /// No touchscreen answers: the keys work the pages, their light shown
    /// from now on.
    pub fn touchscreen_missing(&mut self) {
        self.keys = true;
        self.dirty = true;
    }

    /// A button went down. With the keys working the page, the volume keys
    /// move the light from control to control and the power key works the
    /// one lit as it comes back up; otherwise the first volume press lights
    /// a control, and the power key turns the panel off. The power key and
    /// volume down together take a screenshot instead: whichever of the two
    /// goes down first waits [`CHORD_MS`] for the other, or until it is let
    /// go, and then does what it does alone, as pressed when it went down.
    pub fn key(&mut self, key: Key, now: u64) -> Vec<Effect> {
        // Any button stops a gliding page, and brings a sliding one to rest.
        self.fling = None;
        if let Some(sp) = &mut self.split {
            sp.fling = None;
        }
        self.end_turn();
        // The power menu takes every key while it shows.
        if self.power_menu.is_some() {
            return self.power_menu_key(key, now);
        }
        if let Some((first, at)) = self.chord
            && now < at + CHORD_MS
            && matches!((first, key), (Key::Power, Key::VolumeUp) | (Key::VolumeUp, Key::Power))
        {
            self.chord = None;
            self.button = Some((key, Press::Spent));
            return self.show_power_menu(now);
        }
        if let Some((first, at)) = self.chord
            && matches!((first, key), (Key::Power, Key::VolumeDown) | (Key::VolumeDown, Key::Power))
            && now < at + CHORD_MS
        {
            return self.screenshot(key, now);
        }
        let mut fx = self.let_chord_go(now);
        if !self.display_on {
            // The power key lights the dark panel, and does only that, as on
            // the phone's own system; the other keys leave it dark. The lock
            // screen lies over the page it went dark on, as the phone's own
            // comes back when its panel lights.
            if key == Key::Power {
                self.wake(now);
                self.lock_on_wake();
            }
            self.button = Some((key, Press::Spent));
            return fx;
        }
        // A key other than power sends the charging screen away for the
        // page, and does nothing else.
        if key != Key::Power && self.charge_shown() {
            self.dismiss_charging(now);
            self.button = Some((key, Press::Spent));
            return fx;
        }
        // A button pressed just after the panel lit only keeps it awake, so
        // a power press meant to wake it does not turn it back off.
        if self.just_woke(now) {
            self.stir(now);
            self.button = Some((key, Press::Spent));
            return fx;
        }
        self.stir(now);
        if matches!(key, Key::Power | Key::VolumeDown) {
            self.chord = Some((key, now));
            return fx;
        }
        fx.extend(self.key_down(key, now, now));
        fx
    }

    /// The power key and volume down went down together: what the panel
    /// shows is saved as a picture, with a tap of the motor, and neither key
    /// does anything more until let go.
    fn screenshot(&mut self, key: Key, now: u64) -> Vec<Effect> {
        self.chord = None;
        self.stir(now);
        self.button = Some((key, Press::Spent));
        let mut fx = Vec::new();
        if self.state.vibrate {
            fx.push(Effect::Haptic);
        }
        fx.push(Effect::Screenshot { storage: self.state.place_open(Place::Storage) });
        fx
    }

    /// The key waiting for its partner in a screenshot does what it does
    /// alone `now`, as pressed when it went down.
    pub(super) fn let_chord_go(&mut self, now: u64) -> Vec<Effect> {
        match self.chord.take() {
            Some((key, at)) => self.key_down(key, at, now),
            None => Vec::new(),
        }
    }

    /// What a button that went down `at` does on its own, `now`: a key
    /// held is timed from when it went down, the screen goes off from now.
    fn key_down(&mut self, key: Key, at: u64, now: u64) -> Vec<Effect> {
        match key {
            Key::Back => {
                self.button = Some((key, Press::Spent));
                self.activate(Action::Back, at)
            }
            Key::VolumeUp | Key::VolumeDown => {
                let down = key == Key::VolumeDown;
                self.button = Some((key, Press::Volume { down, next: at + REPEAT_DELAY_MS }));
                self.volume(down, at)
            }
            // A press before the page it lands on is drawn is lost, rather
            // than taken for one on nothing.
            Key::Power if self.keys && self.pane_frame(self.focus_pane()).is_none() => {
                self.button = Some((key, Press::Spent));
                Vec::new()
            }
            Key::Power => {
                self.dirty = true;
                let pane = self.focus_pane();
                match self.keys.then(|| self.lit_on(pane)).flatten() {
                    // Held on a swipe-to-confirm control, the key slides
                    // its knob along as a finger would.
                    Some(Spot { stop: Stop::Hit(Action::Confirm(which)), rect, .. }) => {
                        self.button = Some((key, Press::Slide { which, track: rect, at }))
                    }
                    Some(spot) => self.button = Some((key, Press::Power { pane, spot, at })),
                    // Turning the screen off, the key ticks the motor.
                    None => {
                        self.button = Some((key, Press::Spent));
                        let mut fx = self.sleep(now);
                        if !self.detailed_haptics || self.state.vibrate {
                            fx.push(Effect::Ticks);
                        }
                        return fx;
                    }
                }
                Vec::new()
            }
        }
    }

    /// A button came back up: the power key works the control it went down
    /// on, or confirms with the knob it slid far enough. Let go before its
    /// partner in a screenshot came, the key waiting for it first does what
    /// it does alone.
    pub fn key_up(&mut self, key: Key, now: u64) -> Vec<Effect> {
        let mut fx = match self.chord {
            Some((first, _)) if first == key => self.let_chord_go(now),
            _ => Vec::new(),
        };
        let Some((down, press)) = self.button else { return fx };
        if down != key {
            return fx;
        }
        self.button = None;
        self.dirty = true;
        match press {
            Press::Power { pane, spot, .. } => fx.extend(self.work(pane, spot, now)),
            Press::Slide { which, track, .. } => {
                let done = self.state.confirm > SLID;
                self.let_knob_go(which, track);
                if done {
                    fx.extend(self.confirmed(which, now));
                } else {
                    self.say(self.state.lang.pick(texts::toast::HOLD_POWER), now);
                }
            }
            Press::Volume { .. } | Press::Spent => {}
        }
        fx
    }

    /// Whatever the button held down was doing comes to nothing until it is
    /// let go: a knob it slid goes back.
    pub(super) fn drop_button(&mut self) {
        let Some((key, press)) = self.button else { return };
        if let Press::Slide { which, track, .. } = press {
            self.let_knob_go(which, track);
        }
        self.button = Some((key, Press::Spent));
    }

    /// Let go of a swipe-to-confirm control's knob, which goes back to the
    /// start of its track.
    fn let_knob_go(&mut self, which: Confirm, track: Rect) {
        self.state.confirm = 0.0;
        self.knob = Some((which, track));
        self.dirty = true;
    }

    fn on_knob(&self, track: Rect, x: f32) -> bool {
        let knob_x = track.x + (track.w - track.h) * self.state.confirm;
        x >= knob_x && x <= knob_x + track.h
    }

    fn repaint_confirm(&mut self, t: &Theme, f: &Fonts, which: Confirm, track: Rect) {
        self.paint_knob(t, f, which, track);
        self.dirty = true;
    }

    /// Draw the swipe-to-confirm control at `track` on the page again, its
    /// knob where it has come to.
    pub(super) fn paint_knob(&mut self, t: &Theme, f: &Fonts, which: Confirm, track: Rect) {
        let (label, danger) = pages::confirm_label(which, &self.state);
        if let Some(fr) = self.frame.as_mut() {
            fr.canvas.fill_rect(track.x, track.y, track.w, track.h, t.pal.bg);
            widgets::confirm(&mut fr.canvas, t, f, track.y, label, danger, self.state.confirm);
        }
        self.layer = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;
    use crate::color::over;

    #[test]
    fn a_row_held_darkens_behind_its_words_a_moment_after_the_finger_lands() {
        let (f, i) = (fonts(), info());
        let t = Theme::light(W, H, PPD);
        let mut app = App::new(Screen::Settings, W, H, PPD);
        let mut c = Canvas::new(W, H);
        let row = app
            .frame(&f, &i)
            .hits
            .iter()
            .find(|h| h.action == Action::Toggle(Switch::DoubleTap))
            .expect("on the settings page")
            .rect;
        // The card between the row's words and its arrow.
        let (x, y) = (W as f32 * 0.6, row.y + row.h / 2.0);
        app.compose(&mut c, &f, &i, "12:00", 0);
        let ink = darkest(&c, row);
        assert_eq!(grey_at(&c, x, y), t.pal.card.r);

        app.touch(Touch::Down(x, y), &f, 1000);
        let rise = 1000 + ROW_PRESS_DELAY_MS;
        assert_eq!(app.deadline(1000), Some(rise), "nothing moves until the row starts darkening");
        app.compose(&mut c, &f, &i, "12:00", 1000);
        assert!(app.row_art.is_none(), "a finger that may yet scroll does not wait for the row drawn held down");
        app.compose(&mut c, &f, &i, "12:00", rise);
        assert_eq!(grey_at(&c, x, y), t.pal.card.r, "it has not started yet");
        app.compose(&mut c, &f, &i, "12:00", rise + 30);
        let partway = grey_at(&c, x, y);
        assert!(partway < 255 && partway > 225, "darkening after 30 ms: {partway}");
        app.compose(&mut c, &f, &i, "12:00", 2000);
        assert_eq!(grey_at(&c, x, y), 225, "as dark as the stock settings' row held down");
        assert_eq!(darkest(&c, row), ink, "its words keep their ink");
        assert_ne!(app.deadline(2000), Some(0), "held still, nothing moves");

        // The finger moves on to scroll: the row fades back.
        app.touch(Touch::Move(x, y + t.m.dp(30.0)), &f, 2100);
        assert_eq!(app.deadline(2100), Some(0));
        app.touch(Touch::Up, &f, 2200);
        app.tick(3000);
        assert!(app.row_press.is_none() && app.row_art.is_none(), "faded, it is let go");
        assert_eq!(app.screen(), Screen::Settings, "a scroll opens nothing");
    }

    #[test]
    fn a_row_scrolled_away_from_before_it_darkens_never_shows_held() {
        let (f, i) = (fonts(), info());
        let t = Theme::light(W, H, PPD);
        let mut app = App::new(Screen::Settings, W, H, PPD);
        let row = app
            .frame(&f, &i)
            .hits
            .iter()
            .find(|h| h.action == Action::Toggle(Switch::DoubleTap))
            .expect("on the settings page")
            .rect;
        let (x, y) = (W as f32 * 0.6, row.y + row.h / 2.0);
        app.touch(Touch::Down(x, y), &f, 1000);
        app.touch(Touch::Move(x, y + t.m.dp(30.0)), &f, 1050);
        assert!(app.row_press.is_none());
    }

    #[test]
    fn a_row_tapped_quickly_shows_held_from_the_lift_and_fades_back() {
        let (f, i) = (fonts(), info());
        let t = Theme::light(W, H, PPD);
        let mut app = App::new(Screen::Settings, W, H, PPD);
        let mut c = Canvas::new(W, H);
        let row = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::Toggle(Switch::DoubleTap)).expect("on the settings page").rect;
        let (x, y) = (W as f32 * 0.6, row.y + row.h / 2.0);
        tap_at(&mut app, &f, &i, Action::Toggle(Switch::DoubleTap), 1000);
        assert!(!app.state.double_tap, "the tap worked the switch");
        app.compose(&mut c, &f, &i, "12:00", 1040);
        let held = grey_at(&c, x, y);
        assert!(held < t.pal.card.r, "held from the lift: {held}");
        app.tick(1040 + QUICK_TAP_MS + 1000);
        assert!(app.row_press.is_none(), "and let go once faded");
        app.compose(&mut c, &f, &i, "12:00", 2200);
        assert_eq!(grey_at(&c, x, y), t.pal.card.r);
    }

    #[test]
    fn the_back_control_and_the_search_buttons_darken_at_once_under_a_finger() {
        let (f, i) = (fonts(), info());
        let t = Theme::light(W, H, PPD);
        let mut c = Canvas::new(W, H);

        // `<`: a disc behind it, the `<` lighter on it, on a full-screen
        // browser page; ordinary pages now show the card's close X instead.
        let mut app = App::new(Screen::BrowserBookmarks, W, H, PPD);
        let (cx, cy, r) = widgets::back_disc(&t);
        let (bx, by) = widgets::back_rect(&t).centre();
        let around = Rect::new(cx - r, cy - r, r * 2.0, r * 2.0);
        app.compose(&mut c, &f, &i, "12:00", 5000);
        assert_eq!(grey_at(&c, cx + r * 0.6, cy), t.pal.bg.r);
        assert_eq!(darkest(&c, around), 0);
        app.touch(Touch::Down(bx, by), &f, 6000);
        app.compose(&mut c, &f, &i, "12:00", 6000);
        let disc = over(t.pal.button_press, t.pal.bg).r;
        assert_eq!(grey_at(&c, cx + r * 0.6, cy), disc, "darker at once");
        let arrow = darkest(&c, around);
        assert!(arrow.abs_diff(85) <= 2, "the stock `<` held down is 85, not {arrow}");
        // A finger moving off lets it go.
        app.touch(Touch::Move(bx, by + t.m.dp(40.0)), &f, 6050);
        app.compose(&mut c, &f, &i, "12:00", 6050);
        assert_eq!(grey_at(&c, cx + r * 0.6, cy), t.pal.bg.r);
        app.touch(Touch::Up, &f, 6100);
        assert_eq!(app.screen(), Screen::BrowserBookmarks);

        // The search page's round button.
        let mut app = App::new(Screen::Search, W, H, PPD);
        app.frame(&f, &i);
        let (_, button) = widgets::search_layout(&t);
        let (x, y) = button.centre();
        app.touch(Touch::Down(x, y), &f, 1000);
        app.compose(&mut c, &f, &i, "12:00", 1000);
        assert_eq!(
            grey_at(&c, x, y + button.h * 0.35),
            over(t.pal.button_press, t.pal.search).r
        );
        let cross = darkest(&c, button);
        assert!(
            cross.abs_diff(70) <= 2,
            "the stock cross held down is 70, not {cross}"
        );
    }

    #[test]
    fn swipe_from_the_left_edge_goes_back() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Reboot, &f, &i);
        app.touch(Touch::Down(10.0, 1600.0), &f, 0);
        app.touch(Touch::Move(90.0, 1605.0), &f, 0);
        app.touch(Touch::Move(320.0, 1610.0), &f, 0);
        app.touch(Touch::Up, &f, 0);
        assert_eq!(app.screen(), Screen::Home);
    }

    #[test]
    fn a_short_edge_swipe_does_not_go_back() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Reboot, &f, &i);
        app.touch(Touch::Down(10.0, 1600.0), &f, 0);
        app.touch(Touch::Move(80.0, 1600.0), &f, 0);
        app.touch(Touch::Up, &f, 0);
        assert_eq!(app.screen(), Screen::Reboot);
    }

    #[test]
    fn the_first_page_has_no_edge_swipe_back() {
        let f = fonts();
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.touch(Touch::Down(10.0, 1600.0), &f, 0);
        app.touch(Touch::Move(80.0, 1600.0), &f, 8);
        assert!(app.touch(Touch::Move(400.0, 1600.0), &f, 16).is_empty(), "no tap of the motor");
        assert!(!matches!(app.drag, Drag::Edge { .. }), "no cue");
        app.touch(Touch::Up, &f, 24);
        assert_eq!(app.screen(), Screen::Home);
        assert_eq!(app.deadline(24), app.idle_due(), "nothing left on screen to settle");
    }

    #[test]
    fn the_back_cue_taps_once_as_it_arms_and_sinks_when_let_go() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Reboot, &f, &i);
        let ready = app.theme().m.dp(BACK_SWIPE_DP);
        app.touch(Touch::Down(10.0, 1600.0), &f, 0);
        assert!(app.touch(Touch::Move(80.0, 1600.0), &f, 8).is_empty());
        assert_eq!(app.touch(Touch::Move(20.0 + ready, 1600.0), &f, 16), vec![Effect::Haptic]);
        assert!(app.touch(Touch::Move(60.0 + ready, 1600.0), &f, 24).is_empty(), "one tap while armed");
        app.touch(Touch::Move(40.0, 1600.0), &f, 32);
        app.touch(Touch::Up, &f, 40);
        assert_eq!(app.screen(), Screen::Reboot, "pulled back in, it does not go back");
        assert_eq!(app.deadline(40), Some(0), "the cue is sinking back");
        app.tick(1000);
        assert_eq!(app.deadline(1000), app.idle_due());
    }

    #[test]
    fn the_back_cue_stays_quiet_with_touch_vibration_off() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Reboot, &f, &i);
        app.state.vibrate = false;
        app.touch(Touch::Down(10.0, 1600.0), &f, 0);
        app.touch(Touch::Move(80.0, 1600.0), &f, 8);
        assert!(app.touch(Touch::Move(400.0, 1600.0), &f, 16).is_empty());
    }

    #[test]
    fn the_back_cue_keeps_to_the_height_the_swipe_began_at() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Reboot, &f, &i);
        let at = 1600.0 - app.theme().m.dp(CUE_LIFT_DP);
        app.touch(Touch::Down(10.0, 1600.0), &f, 0);
        app.touch(Touch::Move(80.0, 1610.0), &f, 8);
        app.touch(Touch::Move(200.0, 1300.0), &f, 16);
        app.touch(Touch::Move(150.0, 1900.0), &f, 24);
        let Drag::Edge { cy, .. } = app.drag else { panic!("still swiping in from the edge") };
        assert_eq!(cy, at, "the finger wandered up and down");
        app.touch(Touch::Move(40.0, 2100.0), &f, 32);
        app.touch(Touch::Up, &f, 40);
        assert_eq!(app.cue.as_ref().map(|c| c.1), Some(at), "it sinks back where it was");
    }
}
