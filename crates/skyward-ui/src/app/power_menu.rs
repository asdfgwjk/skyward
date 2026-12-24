//! The power menu: what holding the power key opens, as the phone's own
//! does. A card rises over the page with the ways out of the recovery; the
//! volume keys move the light, the power key takes what is lit, and Back
//! puts the menu away. The choices that leave the phone ask once more.

use super::*;
use crate::canvas;

/// How long the power key is held before the menu opens, rather than the
/// panel going dark when it is let go.
pub(super) const POWER_MENU_MS: u64 = 600;
/// How long the card takes to rise from the foot.
pub(super) const RISE_MS: u64 = 240;
/// A pixel of every this many of the page is kept for the card's ground.
const BLUR_STEP: u32 = 10;
/// How many of the small copy's pixels either side are averaged.
const BLUR_REACH: usize = 2;

/// The ways out, or the question one of them asked, as the card shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Asking {
    PowerOff,
    Restart,
    Suspend,
}

/// The power menu as it stands: the row the volume keys are on, and the
/// question a row opened, if one did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PowerMenu {
    pub(super) chosen: usize,
    /// Whether the volume keys have asked for a light: a menu just come up
    /// is a menu nothing is chosen on yet.
    pub(super) lit: bool,
    pub(super) asking: Option<Asking>,
    pub(super) since: u64,
}

impl PowerMenu {
    /// The rows of keys this card holds, each one key wide or two, and what
    /// taking a key does, in the order the keys are lit through.
    fn rows(self, l: Lang) -> (Vec<Vec<(String, Action)>>, Vec<Action>) {
        let ok = l.pick(texts::power_menu::OK).to_string();
        let cancel = l.pick(texts::common::CANCEL).to_string();
        let one = |label: String, action: Action| vec![(label, action)];
        let rows = match self.asking {
            None => vec![
                one(l.pick(texts::reboot::target::POWER_OFF).to_string(), Action::PowerChoose(0)),
                one(l.pick(texts::page::REBOOT).to_string(), Action::PowerChoose(1)),
                one(l.pick(texts::power_menu::SUSPEND).to_string(), Action::PowerChoose(2)),
                one(cancel, Action::PowerChoose(3)),
            ],
            Some(Asking::PowerOff) => vec![vec![(ok, Action::PowerAnswer(0)), (cancel, Action::PowerAnswer(1))]],
            Some(Asking::Restart) => vec![
                vec![(ok, Action::PowerAnswer(0)), (cancel, Action::PowerAnswer(1))],
                one(
                    format!("{} {}", l.pick(texts::reboot::TO), l.pick(texts::reboot::target::RECOVERY)),
                    Action::PowerAnswer(2),
                ),
                one(format!("{} Bootloader", l.pick(texts::reboot::TO)), Action::PowerAnswer(3)),
            ],
            Some(Asking::Suspend) => vec![vec![(ok, Action::PowerAnswer(0)), (cancel, Action::PowerAnswer(1))]],
        };
        let actions: Vec<Action> = rows.iter().flatten().map(|(_, action)| *action).collect();
        (rows, actions)
    }

    /// The sentence under the title when a key opened a question.
    fn body(self, l: Lang) -> Option<&'static str> {
        match self.asking {
            Some(Asking::PowerOff) => Some(l.pick(texts::power_menu::OFF_BODY)),
            Some(Asking::Restart) => Some(l.pick(texts::power_menu::RESTART_BODY)),
            Some(Asking::Suspend) => Some(l.pick(texts::power_menu::SUSPEND_BODY)),
            None => None,
        }
    }

    /// The card's title: the menu's own, or the question a row opened.
    fn title(self, l: Lang) -> &'static str {
        match self.asking {
            None => l.pick(texts::power_menu::TITLE),
            Some(Asking::PowerOff) => l.pick(texts::reboot::target::POWER_OFF),
            Some(Asking::Restart) => l.pick(texts::page::REBOOT),
            Some(Asking::Suspend) => l.pick(texts::power_menu::SUSPEND),
        }
    }
}

impl App {
    /// Open the power menu over the page, as holding the power key does.
    pub(super) fn show_power_menu(&mut self, now: u64) -> Vec<Effect> {
        self.power_menu = Some(PowerMenu { chosen: 0, lit: false, asking: None, since: now });
        self.power_hits.clear();
        self.power_blur = None;
        self.stir(now);
        self.dirty = true;
        if self.state.vibrate {
            vec![Effect::Haptic]
        } else {
            Vec::new()
        }
    }

    /// Put the menu away, as Back or a touch beside it does.
    pub(super) fn close_power_menu(&mut self) {
        if self.power_menu.take().is_some() {
            self.power_hits.clear();
            self.power_blur = None;
            self.dirty = true;
        }
    }

    /// Whether the power menu is up; the keys and touches are its while it
    /// is, as a page of its own.
    pub fn power_menu_open(&self) -> bool {
        self.power_menu.is_some()
    }

    /// Whether the power menu is the only pages' overlay standing, so the
    /// browser can put its own frame under it instead of the page (and the
    /// pop-up) the browser was opened from.
    pub fn power_menu_alone(&self) -> bool {
        self.power_menu.is_some()
            && self.browser_prompt.is_none()
            && self.charging.is_none()
            && self.screen() != Screen::Lock
            && !(self.screen() == Screen::Control && self.control_under.is_some())
    }

    /// A key while the menu is up: the volume keys move the light, the
    /// power key takes what it is on, and Back goes back to the menu or
    /// puts it away.
    pub(super) fn power_menu_key(&mut self, key: Key, now: u64) -> Vec<Effect> {
        let Some(menu) = self.power_menu else { return Vec::new() };
        let (_, actions) = menu.rows(self.state.lang);
        let rows = actions.len();
        match key {
            Key::Back => {
                if let Some(menu) = &mut self.power_menu {
                    if menu.asking.take().is_some() {
                        menu.chosen = 0;
                    } else {
                        self.close_power_menu();
                    }
                }
                self.dirty = true;
                Vec::new()
            }
            Key::VolumeUp | Key::VolumeDown => {
                if let Some(menu) = &mut self.power_menu {
                    menu.lit = true;
                    menu.chosen = if key == Key::VolumeUp {
                        menu.chosen.saturating_sub(1)
                    } else {
                        (menu.chosen + 1).min(rows.saturating_sub(1))
                    };
                }
                self.stir(now);
                self.dirty = true;
                Vec::new()
            }
            Key::Power => actions.get(menu.chosen).copied().map_or_else(Vec::new, |a| self.act(a, now)),
        }
    }

    /// A finger while the menu is up: a tap on a row takes it, a tap beside
    /// the card puts the menu away.
    pub(super) fn power_menu_touch(&mut self, ev: Touch, now: u64) -> Vec<Effect> {
        let Touch::Down(x, y) = ev else { return Vec::new() };
        if let Some(hit) = self.power_hits.iter().rev().find(|h| h.rect.contains(x, y)) {
            return self.act(hit.action, now);
        }
        self.close_power_menu();
        Vec::new()
    }

    /// A row of the menu: the ways out open their question; Cancel puts the
    /// menu away.
    pub(super) fn power_choose(&mut self, row: usize) -> Vec<Effect> {
        let Some(menu) = &mut self.power_menu else { return Vec::new() };
        match row {
            0 => menu.asking = Some(Asking::PowerOff),
            1 => menu.asking = Some(Asking::Restart),
            2 => menu.asking = Some(Asking::Suspend),
            _ => {
                self.close_power_menu();
                return Vec::new();
            }
        }
        menu.chosen = 0;
        menu.lit = false;
        self.dirty = true;
        Vec::new()
    }

    /// A row of the question the menu opened: the one that leaves the phone
    /// goes, the others put the question away.
    pub(super) fn power_answer(&mut self, row: usize) -> Vec<Effect> {
        let Some(menu) = self.power_menu else { return Vec::new() };
        let (target, leaving) = match (menu.asking, row) {
            (Some(Asking::PowerOff), 0) => (Some(Target::PowerOff), true),
            (Some(Asking::Restart), 0) => (Some(Target::System), true),
            (Some(Asking::Restart), 2) => (Some(Target::Recovery), true),
            (Some(Asking::Restart), 3) => (Some(Target::Bootloader), true),
            (Some(Asking::Suspend), 0) => (None, true),
            _ => (None, false),
        };
        if leaving {
            self.close_power_menu();
        } else if let Some(menu) = &mut self.power_menu {
            menu.asking = None;
            menu.chosen = 0;
            self.dirty = true;
        }
        target.map_or_else(Vec::new, |target| vec![Effect::Reboot(target)])
    }

    /// Draw only the power menu and its screen dim over a frame already
    /// composed by the browser. The browser's own frame is its ground, so
    /// the page the browser was opened from — and its still-open pop-up —
    /// does not show behind the card. The pages use `compose_power_menu`
    /// instead when their own page is the ground.
    pub fn compose_power_over(&mut self, out: &mut Canvas, f: &Fonts, now: u64) {
        self.state.anim = now;
        self.settle_theme();
        let power_t = self.full_theme();
        self.compose_power_menu(out, &power_t, f, now);
        out.dim(self.curtain.level(now));
    }

    /// The menu's card and keys over the softened page, and the controls a
    /// touch finds on it. The ground is blurred once, then laid over the page
    /// a little more each frame as the card rises from the foot.
    pub(super) fn compose_power_menu(&mut self, out: &mut Canvas, t: &Theme, f: &Fonts, now: u64) {
        let Some(menu) = self.power_menu else {
            self.power_hits.clear();
            return;
        };
        let along = eased((now.saturating_sub(menu.since)) as f32, RISE_MS as f32);
        if along <= 0.0 {
            self.power_hits.clear();
            self.dirty = true;
            return;
        }
        if self.power_blur.is_none() {
            self.power_blur = Some(soft_ground(out, t.m.w, t.m.h));
        }
        if let Some(blur) = &self.power_blur {
            out.lay(blur, 0, 0, along);
        }
        let l = self.state.lang;
        let (rows, actions) = menu.rows(l);
        let body = menu.body(l);
        let title = menu.title(l);
        let m = &t.m;
        let (full_w, full_h) = (m.w as f32, m.h as f32);
        let card_w = (full_w - 2.0 * m.margin).min(m.dp(560.0));
        let card_h = m.dp(crate::app::CARD_HEIGHT_DP).min(full_h - 2.0 * m.margin);
        let card_x = (full_w - card_w) / 2.0;
        let rest = (full_h - card_h) / 2.0;
        let off = (1.0 - along) * (full_h - rest);
        let top = rest + off;
        let pad = m.dp(crate::app::CARD_PAD_DP);
        let header = m.dp(crate::app::CARD_HEADER_DP);
        let body_top = pad + header + m.dp(crate::app::CARD_TOP_GAP_DP);
        let close = m.dp(crate::app::CARD_CLOSE_DP);
        let close_x = card_x + card_w - pad - close;
        let close_y = top + pad;
        let shadow = m.dp(4.0);
        out.fill_round_rect(card_x - shadow, top - shadow, card_w + 2.0 * shadow, card_h + 2.0 * shadow, m.card_radius + shadow, t.pal.shadow);
        out.fill_round_rect(card_x, top, card_w, card_h, m.card_radius, t.pal.popup);
        out.text_vc(&f.heading, title, card_x + pad, top + pad + header / 2.0, m.dp(21.0), t.pal.text, Some(card_w - pad * 2.0 - close - m.dp(8.0)));
        out.fill_round_rect(close_x, close_y, close, close, close / 2.0, t.pal.search);
        let (cx, cy, r) = (close_x + close / 2.0, close_y + close / 2.0, m.dp(6.0));
        out.line(cx - r, cy - r, cx + r, cy + r, m.chevron_stroke, t.pal.text);
        out.line(cx + r, cy - r, cx - r, cy + r, m.chevron_stroke, t.pal.text);
        let key_h = m.dp(53.0);
        let gap = m.dp(12.5);
        let rows_h = rows.len() as f32 * key_h + (rows.len().saturating_sub(1)) as f32 * gap;
        let body_h = if body.is_some() { m.dp(30.0) } else { 0.0 };
        let area_top = top + body_top + body_h;
        let area_bottom = top + card_h - pad;
        let mut y = area_top + ((area_bottom - area_top - rows_h).max(0.0) / 2.0);
        if let Some(body) = body {
            out.text_top(&f.body, body, card_x + pad, top + body_top, m.dp(16.0), t.pal.subtitle, Some(card_w - pad * 2.0));
        }
        let mut hits = Vec::with_capacity(actions.len() + 1);
        hits.push(Hit { rect: Rect::new(close_x, close_y, close, close), action: Action::PowerMenuClose });
        let mut at = 0;
        for row in &rows {
            let columns = row.len();
            let key_w = if columns == 2 { (card_w - pad * 2.0 - gap) / 2.0 } else { card_w - pad * 2.0 };
            for (col, (label, action)) in row.iter().enumerate() {
                let x = card_x + pad + col as f32 * (key_w + gap);
                let lit = menu.lit && at == menu.chosen;
                out.fill_round_rect(x, y, key_w, key_h, m.dp(15.0), if lit { t.pal.accent } else { t.pal.search });
                let ink = if lit { Rgba::rgb(255, 255, 255) } else { t.pal.text };
                out.text_center(&f.heading, label, x + key_w / 2.0, y + key_h / 2.0, m.dp(16.0), ink);
                hits.push(Hit { rect: Rect::new(x, y, key_w, key_h), action: *action });
                at += 1;
            }
            y += key_h + gap;
        }
        self.power_hits = hits;
        if along < 1.0 {
            self.dirty = true;
        }
    }

    /// Whether the card is still rising, so the next frame is drawn at once.
    pub(super) fn power_menu_moving(&self, now: u64) -> bool {
        self.power_menu.is_some_and(|m| now < m.since + RISE_MS)
    }
}

/// Ease out of a rise: quick off the mark, settling at the end.
fn eased(ms: f32, span: f32) -> f32 {
    let q = (ms / span).clamp(0.0, 1.0);
    1.0 - (1.0 - q) * (1.0 - q) * (1.0 - q)
}

/// A small copy of the page, softened and stretched back over a screen: the
/// ground the card stands on.
fn soft_ground(picture: &Canvas, w: u32, h: u32) -> Canvas {
    if w == 0 || h == 0 {
        return Canvas::new(w, h);
    }
    let (sw, sh) = (w.div_ceil(BLUR_STEP), h.div_ceil(BLUR_STEP));
    let mut small = Canvas::new(sw, sh);
    for y in 0..sh {
        let row = (y * BLUR_STEP).min(h - 1) as usize * w as usize;
        for x in 0..sw {
            let from = (row + (x * BLUR_STEP).min(w - 1) as usize) * 4;
            let to = ((y * sw + x) * 4) as usize;
            small.data[to..to + 4].copy_from_slice(&picture.data[from..from + 4]);
        }
    }
    canvas::soften(&mut small, BLUR_REACH);
    let mut out = Canvas::new(w, h);
    for y in 0..h {
        let sy = (y / BLUR_STEP).min(sh - 1) as usize;
        for x in 0..w {
            let sx = (x / BLUR_STEP).min(sw - 1) as usize;
            let from = (sy * sw as usize + sx) * 4;
            let to = ((y * w + x) * 4) as usize;
            out.data[to..to + 4].copy_from_slice(&small.data[from..from + 4]);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn the_power_menu_is_alone_until_another_overlay_joins_it() {
        let mut app = App::new(Screen::Home, W, H, PPD);
        assert!(!app.power_menu_alone());
        app.act(Action::HomeGroup(HomeGroupId::Section(1)), 0);
        app.show_power_menu(0);
        assert!(app.power_menu_alone(), "a home pop-up is not another overlay");
        app.show_browser_prompt(crate::lang::same("WPE"), "Downloading.".into(), vec![vec![]], 0);
        assert!(!app.power_menu_alone(), "the browser prompt stands with the power menu");
        app.close_browser_prompt(0);
        assert!(app.power_menu_alone());
    }

    #[test]
    fn the_power_menu_can_use_the_browser_frame_as_its_ground() {
        let f = fonts();
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.act(Action::HomeGroup(HomeGroupId::Section(1)), 0);
        app.show_power_menu(0);
        let mut base = Canvas::new(W, H);
        base.data.fill(7);
        app.compose_power_over(&mut base, &f, 1000);
        assert_eq!(&base.data[..4], &[7, 7, 7, 7], "the home page and its pop-up are not drawn under the menu");
    }

    #[test]
    fn holding_the_power_key_opens_the_menu_and_its_ways_out() {
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.key(Key::Power, 0);
        app.tick(POWER_MENU_MS);
        assert!(app.power_menu_open());
        let (rows, _) = app.power_menu.unwrap().rows(Lang::En);
        let labels: Vec<&str> = rows.iter().flatten().map(|(label, _)| label.as_str()).collect();
        assert_eq!(labels, ["Power off", "Reboot", "Suspend", "Cancel"]);
        // The power key takes the row the volume keys are on: power off asks
        // once more.
        app.power_menu_key(Key::Power, POWER_MENU_MS + 10);
        assert!(matches!(app.power_menu.unwrap().asking, Some(Asking::PowerOff)));
        assert_eq!(app.power_menu_key(Key::Back, POWER_MENU_MS + 20), Vec::new());
        assert!(app.power_menu.is_some(), "Back puts the question away, not the menu");
        app.power_menu_key(Key::Back, POWER_MENU_MS + 30);
        assert!(!app.power_menu_open());
    }

    #[test]
    fn the_volume_keys_move_the_light_and_the_power_key_leaves_on_the_choice() {
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.show_power_menu(0);
        app.power_menu_key(Key::VolumeDown, 0);
        app.power_menu_key(Key::Power, 0);
        assert!(matches!(app.power_menu.unwrap().asking, Some(Asking::Restart)));
        app.power_menu_key(Key::VolumeDown, 0);
        app.power_menu_key(Key::VolumeDown, 0);
        let fx = app.power_menu_key(Key::Power, 0);
        assert_eq!(fx, vec![Effect::Reboot(Target::Recovery)]);
        assert!(!app.power_menu_open());
    }

    /// A blank pixel inside the power menu's card, after the card has risen.
    fn blank_card_pixel(app: &App) -> (u32, u32) {
        let t = app.full_theme();
        let m = &t.m;
        let card_w = (m.w as f32 - 2.0 * m.margin).min(m.dp(560.0));
        let card_h = m.dp(crate::app::CARD_HEIGHT_DP).min(m.h as f32 - 2.0 * m.margin);
        let (x, y) = (
            (m.w as f32 - card_w) / 2.0 + card_w / 2.0,
            (m.h as f32 - card_h) / 2.0 + m.dp(crate::app::CARD_PAD_DP + crate::app::CARD_HEADER_DP + crate::app::CARD_TOP_GAP_DP + 8.0),
        );
        (x as u32, y as u32)
    }

    #[test]
    fn the_power_menu_covers_a_home_pop_up() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        assert!(app.frame(&f, &i).menu.is_some(), "the home pop-up is open first");
        app.show_power_menu(0);
        let mut out = Canvas::new(W, H);
        app.compose(&mut out, &f, &i, "12:00", RISE_MS);
        let t = app.full_theme();
        let (x, y) = blank_card_pixel(&app);
        let k = ((y * W + x) * 4) as usize;
        assert_eq!(
            [out.data[k], out.data[k + 1], out.data[k + 2], out.data[k + 3]],
            [t.pal.popup.r, t.pal.popup.g, t.pal.popup.b, t.pal.popup.a],
            "the power menu's card is above the home pop-up and its dimming"
        );
    }

    #[test]
    fn the_power_menu_is_drawn_over_the_control_center() {
        let (f, i) = (fonts(), info());
        let mut with = App::new(Screen::Home, W, H, PPD);
        with.act(Action::Open(Screen::Control), 0);
        with.show_power_menu(0);
        let mut without = App::new(Screen::Home, W, H, PPD);
        without.act(Action::Open(Screen::Control), 0);
        let mut a = Canvas::new(W, H);
        let mut b = Canvas::new(W, H);
        with.compose(&mut a, &f, &i, "12:00", RISE_MS);
        without.compose(&mut b, &f, &i, "12:00", RISE_MS);
        let row = W as usize * 4;
        assert!(
            (0..H as usize / 2).any(|y| a.data[y * row..(y + 1) * row] != b.data[y * row..(y + 1) * row]),
            "the power menu's blurred ground replaces the top of the control center"
        );
    }

    #[test]
    fn a_tap_beside_the_card_puts_the_menu_away() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.show_power_menu(0);
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        app.touch(Touch::Down(10.0, 10.0), &f, 0);
        assert!(!app.power_menu_open(), "a touch on nothing closes it");
    }
}
