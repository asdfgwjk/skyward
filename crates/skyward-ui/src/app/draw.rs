//! Drawing: the page rendered a band at a time, and what the panel shows
//! composed from it, with the bar, the titles and what slides or fades
//! over the page.

use super::*;
use crate::icons::Icon;

/// ColorOS writes the current network type in the signal icon's free
/// upper-left: 2G, 3G, 4G, 5G and their plus forms.
fn compact_network(technology: &str) -> Option<&'static str> {
    match technology.trim() {
        "5G" | "5GA" | "5G+" | "NR" => Some("5G"),
        "4G+" | "LTE+" => Some("4G+"),
        "4G" | "LTE" => Some("4G"),
        "3G+" | "HSPA+" => Some("3G+"),
        "3G" | "UMTS" | "HSPA" => Some("3G"),
        "2G" | "GSM" | "EDGE" => Some("2G"),
        _ => None,
    }
}

/// What the current page transition is doing: a horizontal page slide or a
/// vertical bottom sheet.
#[derive(Clone, Copy)]
enum Slide {
    Horizontal { at: i32, shift: i32, dim: f32 },
    Vertical { along: f32, back: bool },
}

/// The card header shared by the page cards and the home pop-up: a compact
/// title on the left, the page's own round buttons and a close X on the
/// right. The page itself has already drawn its content beneath it.
fn draw_card_header(c: &mut Canvas, t: &Theme, f: &Fonts, card: &Card, title: &str, buttons: &[(usize, widgets::Glyph, Action)], pressing: Option<Action>) {
    c.fill_rect(0.0, 0.0, card.w as f32, card.body_top, t.pal.popup);
    let close_left = card.w as f32 - card.pad - card.close;
    let bt = crate::app::card_button_theme(t, card);
    let limit = match buttons.last() {
        Some((place, ..)) => {
            let (cx, _, r) = widgets::button_disc(&bt, *place);
            cx - r - t.m.dp(8.0)
        }
        None => close_left - t.m.dp(8.0),
    };
    let max_w = (limit - card.pad).max(0.0);
    if !title.is_empty() {
        c.text_vc(&f.heading, title, card.pad, card.header_cy(), t.m.dp(21.0), t.pal.text, Some(max_w));
    }
    if !buttons.is_empty() {
        let (chip, x, y) = widgets::button_chip(&bt);
        for (place, glyph, action) in buttons {
            c.lay(&chip, x - widgets::button_pitch(&bt) as i32 * *place as i32, y, 1.0);
            if pressing == Some(*action) {
                widgets::button_held(c, &bt, *place, *glyph);
            } else {
                widgets::button_glyph(c, &bt, *place, *glyph, t.pal.text);
            }
        }
    }
    let (cx, cy) = (close_left + card.close / 2.0, card.pad + card.close / 2.0);
    c.fill_round_rect(close_left, card.pad, card.close, card.close, card.close / 2.0, t.pal.search);
    let r = t.m.dp(6.0);
    let sw = t.m.chevron_stroke;
    c.line(cx - r, cy - r, cx + r, cy + r, sw, t.pal.text);
    c.line(cx + r, cy - r, cx - r, cy + r, sw, t.pal.text);
}

impl App {
    /// What the status bar shows, its clock reading `clock`: the battery,
    /// Bluetooth's mark, the network joined, the data partition's lock, the
    /// slot the system runs from, and the battery's temperature.
    pub fn bar<'a>(&self, clock: &'a str, info: &DeviceInfo) -> Bar<'a> {
        let battery = info.battery.as_ref();
        Bar {
            clock,
            notice: !self.state.notices.is_empty(),
            battery: battery.map(|b| (b.level, b.charging().then_some(if b.quick { Bolt::Quick } else { Bolt::Charging }))),
            wlan: self.wlan_mark(),
            cell: self.cellular_mark(),
            cell_speed: self.cellular_speed_mark(),
            data: match self.state.data {
                Data::Erased => None,
                Data::Open => Some(true),
                Data::Closed | Data::Opening | Data::Failed(_) | Data::Locked { .. } => Some(false),
            },
            slot: info.slot.map(Slot::letter),
            temp: battery.and_then(|b| b.temp),
            bluetooth: self.state.bluetooth_on.then(|| match self.state.bluetooth_battery {
                Some(level) => BluetoothMark::Battery(level),
                None if self.state.bluetooth_audio => BluetoothMark::Connected,
                None => BluetoothMark::On,
            }),
        }
    }

    /// The SIM signal bars the status bar shows from the QMI signal helper.
    /// The cellular page's own switch is the source of truth; the link
    /// arrives from the helper's status file and the RIL overlay.
    fn cellular_mark(&self) -> Option<CellMark> {
        if !matches!(self.state.cellular, Cellular::Starting | Cellular::On(_) | Cellular::Stopping) {
            return None;
        }
        let link = &self.state.cellular_link;
        // The large bars follow the selected data SIM; the dots under them
        // are the other SIM. Before the helper's first report the icon is
        // still drawn, with both at zero and the data SIM the switch chose.
        let preferred = if self.state.cellular_data[1] {
            1
        } else if self.state.cellular_data[0] {
            0
        } else if link.data_sim == 2 {
            1
        } else {
            0
        };
        // A powered-down slot has no bars to show.  If the default-data SIM
        // is disabled, the stacked icon follows the other enabled SIM.
        let chosen = if self.state.sim_enabled[preferred] { preferred } else { 1 - preferred };
        if !self.state.sim_enabled[chosen] {
            return None;
        }
        let other = 1 - chosen;
        let bars = link.bars[chosen].unwrap_or(0);
        // This phone's two SIMs share one stacked icon: the other SIM's
        // four dots sit under the data SIM's bars even before the first
        // signal report arrives.
        let second = if self.state.sim_enabled[other] { Some(link.bars[other].unwrap_or(0)) } else { None };
        let label = if !link.present[chosen] {
            None
        } else if link.roaming[chosen] {
            Some("R")
        } else if self.wlan_mark().is_none() {
            compact_network(&link.technology[chosen])
        } else {
            None
        };
        Some(CellMark { bars, second, label })
    }

    /// The mobile data speed shown at the far left while the cellular link
    /// carries the session's data, matching the stock speed text.
    fn cellular_speed_mark(&self) -> Option<(String, &'static str)> {
        if !self.state.cellular_link.connected || self.wlan_mark().is_some() {
            return None;
        }
        let t = self.state.cellular_traffic;
        Some(fmt::speed(t.rx + t.tx))
    }

    /// Render the current page if what it shows has changed: the rows of
    /// it on screen, the rest as they come into view; or, where only some
    /// rows changed, those rows.
    pub fn frame(&mut self, f: &Fonts, info: &DeviceInfo) -> &Frame {
        let w = self.pane_w();
        self.render(f, info, w)
    }

    /// [`App::frame`], drawing of a page rendered anew only its columns
    /// from the left edge to `wide`.
    fn render(&mut self, f: &Fonts, info: &DeviceInfo, wide: u32) -> &Frame {
        let w = self.pane_w();
        let hide_root_back = self.split_active() && self.stack.len() <= 2;
        if self.frame.is_some() && !self.stale.is_empty() {
            let t = self.theme();
            let screen = self.screen();
            for rows in std::mem::take(&mut self.stale) {
                let band = Band { rows, cols: (0, self.cols) };
                let cx = Ctx { t: &t, f, info, state: &self.state, term: self.term.as_ref(), band: Some(band) };
                let fresh = pages::render(screen, &cx);
                let mut canvas = self.frame.take().expect("checked above").canvas;
                assert_eq!(canvas.h, fresh.canvas.h, "a page drawn again in part is as tall as it was");
                canvas.replace(&fresh.canvas);
                let mut frame = Frame { canvas, ..fresh };
                if hide_root_back {
                    frame.back = false;
                }
                self.frame = Some(frame);
            }
        }
        if self.frame.is_none() {
            let t = self.theme();
            let screen = self.screen();
            let first = self.top().1.max(0.0) as u32;
            let band = Band { rows: (first, first + self.page_h()), cols: (0, wide.min(w)) };
            let cx = Ctx { t: &t, f, info, state: &self.state, term: self.term.as_ref(), band: Some(band) };
            let mut frame = pages::render(screen, &cx);
            if hide_root_back {
                frame.back = false;
            }
            // A page drawn in part across holds its rows whole, the columns
            // of them drawn on as they are needed.
            self.cols = frame.canvas.cols().end;
            if self.cols < w {
                let mut whole = Canvas::unfilled(w, frame.canvas.h, frame.canvas.held());
                whole.replace(&frame.canvas);
                frame.canvas = whole;
            }
            self.height = frame.height(&t);
            self.frame = Some(frame);
            self.clamp_scroll();
            // A control to bring into view is scrolled to as the keys would
            // reveal it: there at once, or easing there.
            if let Some((action, eased)) = self.bring.take() {
                let frame = self.frame.as_ref().expect("rendered above");
                let row = focus::spots(&t, frame).into_iter().find(|s| s.stop == Stop::Hit(action) && s.group == Group::Page);
                if let Some(row) = row {
                    let target = self.reveal_on(Pane::Detail, &row, self.top().1);
                    match eased {
                        Some(now) => self.seek_to(target, now),
                        None => {
                            self.top_mut().1 = target;
                            self.snap = true;
                        }
                    }
                }
            }
            if std::mem::take(&mut self.snap) {
                let (title, bar) = self.bar_wanted().expect("rendered above");
                self.title.jump(title);
                self.bar.jump(bar);
            }
        }
        self.frame.as_ref().expect("rendered above")
    }

    /// The current page rendered, all of it drawn.
    pub fn whole_frame(&mut self, f: &Fonts, info: &DeviceInfo) -> &Frame {
        let w = self.pane_w();
        let h = self.frame(f, info).canvas.h;
        self.draw_cols(f, info, w);
        self.draw_rows(f, info, 0.0, h as f32);
        self.frame.as_ref().expect("rendered above")
    }

    /// Draw a part of the current page not drawn yet: the rest of the
    /// columns of its rows drawn, then a band of rows below those or else
    /// above them, for a page at rest to have all of it drawn by the time
    /// it scrolls into view; that done, make the About page field's dither,
    /// for that page to open without making it. Whether any is left to do.
    pub fn draw_ahead(&mut self, f: &Fonts, info: &DeviceInfo) -> bool {
        let w = self.pane_w();
        let rise = self.field_rise();
        let Some(frame) = &self.frame else { return false };
        let (held, h) = (frame.canvas.held(), frame.canvas.h);
        if self.cols < w {
            self.draw_cols(f, info, w);
        } else if held.end < h {
            self.draw_rows(f, info, held.end as f32, (held.end + 1) as f32);
        } else if held.start > 0 {
            self.draw_rows(f, info, (held.start - 1) as f32, held.start as f32);
        } else if self.dither.as_ref().is_none_or(|d| !d.matches(w as usize, self.page_h() as usize, rise)) {
            self.dither = Some(glow::Dither::rising(w as usize, self.page_h() as usize, rise));
        }
        self.cols < w
            || self.frame.as_ref().is_some_and(|fr| !fr.canvas.whole())
            || self.dither.as_ref().is_none_or(|d| !d.matches(w as usize, self.page_h() as usize, rise))
    }

    /// Draw the columns of the current page's rows drawn from where they
    /// were drawn to, on to `wide`.
    fn draw_cols(&mut self, f: &Fonts, info: &DeviceInfo, wide: u32) {
        let w = self.pane_w();
        let wide = wide.min(w);
        let Some(frame) = &self.frame else { return };
        if self.cols >= wide {
            return;
        }
        let held = frame.canvas.held();
        let t = self.theme();
        let band = Band { rows: (held.start, held.end), cols: (self.cols, wide) };
        let cx = Ctx { t: &t, f, info, state: &self.state, term: self.term.as_ref(), band: Some(band) };
        let part = pages::render(self.screen(), &cx).canvas;
        self.frame.as_mut().expect("drawn above").canvas.replace(&part);
        self.cols = wide;
        self.layer = None;
    }

    /// Draw the rows `from..to` of the current page it has not drawn yet,
    /// a band at least a quarter of a screen tall at a time; the rows drawn
    /// are drawn across first.
    fn draw_rows(&mut self, f: &Fonts, info: &DeviceInfo, from: f32, to: f32) {
        let Some(frame) = &self.frame else { return };
        let h = frame.canvas.h;
        let (from, to) = ((from.max(0.0) as u32).min(h), (to.max(0.0).ceil() as u32).min(h));
        let held = frame.canvas.held();
        let least = self.page_h() / 4;
        let mut bands = Vec::new();
        if from < held.start {
            bands.push((from.min(held.start.saturating_sub(least)), held.start));
        }
        if to > held.end {
            bands.push((held.end, to.max(held.end + least).min(h)));
        }
        if bands.is_empty() {
            return;
        }
        let w = self.pane_w();
        self.draw_cols(f, info, w);
        let t = self.theme();
        let screen = self.screen();
        for rows in bands {
            let band = Band { rows, cols: (0, w) };
            let cx = Ctx { t: &t, f, info, state: &self.state, term: self.term.as_ref(), band: Some(band) };
            let part = pages::render(screen, &cx).canvas;
            self.frame.as_mut().expect("drawn above").canvas.join(&part);
        }
        self.layer = None;
    }

    pub(super) fn max_scroll(&self) -> f32 {
        (self.height - self.page_h() as f32).max(0.0)
    }

    fn clamp_scroll(&mut self) {
        let max = self.max_scroll();
        let top = self.top_mut();
        top.1 = top.1.clamp(0.0, max);
    }

    /// The status bar's inks over the home page: a light theme keeps its
    /// light cards, but the home wallpapers are dark, so the bar goes light
    /// on them.
    fn status_theme(&self, t: &Theme) -> Theme {
        if self.screen() == Screen::MediaViewer {
            t.over_video()
        } else if self.screen() == Screen::Home && self.state.wallpaper != 0 {
            t.over_home_wallpaper()
        } else {
            *t
        }
    }

    /// Draw what the panel shows now: the page, the charging screen over it
    /// while a cable has just gone in, both as dark as the content stands
    /// as the panel goes off or comes up.
    pub fn compose(
        &mut self,
        out: &mut Canvas,
        f: &Fonts,
        info: &DeviceInfo,
        clock: &str,
        now: u64,
    ) {
        self.compose_frame(out, f, info, clock, now, true);
    }

    /// Compose the panel for the recorder, leaving the recording pill off
    /// it.  The panel draws the pill after this frame has gone to the take,
    /// so the saved video shows the page instead of its own controls.
    pub fn compose_for_recording(
        &mut self,
        out: &mut Canvas,
        f: &Fonts,
        info: &DeviceInfo,
        clock: &str,
        now: u64,
    ) {
        self.compose_frame(out, f, info, clock, now, false);
    }

    fn compose_frame(
        &mut self,
        out: &mut Canvas,
        f: &Fonts,
        info: &DeviceInfo,
        clock: &str,
        now: u64,
        record_pill: bool,
    ) {
        self.state.anim = now;
        self.settle_theme();
        if self.ambient {
            self.compose_ambient(out, f);
            self.frame = None;
            self.height = self.theme().m.h as f32;
            self.record_hits = None;
            return;
        }
        let charge = self.charging.as_ref().map_or(0.0, |c| c.shown.level(now));
        if charge < 1.0 {
            self.compose_page(out, f, info, clock, now);
            // A new notification comes as a heads-up banner under the status
            // bar; the same words stay in the control center's list. The
            // panel itself shows that list, so it gets no banner over its
            // own clock.
            if !matches!(self.screen(), Screen::Control | Screen::Lock)
                && let Some((text, _)) = &self.toast
            {
                let t = self.full_theme();
                widgets::toast(out, &t, f, text, self.state.record.on);
            }
            if self.volume_hud_until.is_some_and(|until| now < until) {
                let level = if self.volume_hud_speaker {
                    Some(self.local_volume)
                } else if self.state.bluetooth_audio {
                    self.state.bluetooth_volume
                } else {
                    None
                };
                if let Some(level) = level {
                    let t = self.full_theme();
                    let icon = if self.volume_hud_speaker { Icon::Speaker } else { Icon::BluetoothBattery(9) };
                    widgets::volume_bar(out, &t, f, level, icon);
                }
            }
        }
        if charge > 0.0 {
            self.compose_charging(out, f, info, charge, now);
        }
        if record_pill {
            self.compose_record_pill(out, f);
        } else {
            self.record_hits = None;
        }
        // The power menu is a system layer: above the page, its pop-ups,
        // the control and lock sheets, the charging face and the recording
        // pill. Drawing it inside compose_page let a page's own overlay
        // cover it.
        let power_t = self.full_theme();
        self.compose_power_menu(out, &power_t, f, now);
        // The card keeps the status bar readable over its softened ground,
        // as the home pop-ups and the cards do.
        if self.power_menu.is_some() {
            widgets::status_bar(out, &power_t, f, &self.bar(clock, info), power_t.pal.status);
        }
        out.dim(self.curtain.level(now));
    }

    /// Draw the recording pill over what the panel now shows.  The recorder
    /// has already been given the frame without it.
    pub fn paint_record_pill(&mut self, out: &mut Canvas, f: &Fonts) {
        self.compose_record_pill(out, f);
    }

    /// Whether a point is on the recording pill drawn over the panel.
    pub fn record_pill_at(&self, x: f32, y: f32) -> bool {
        self.state.record.on && self.record_hits.is_some_and(|(body, _, _)| body.contains(x, y))
    }

    /// The recording pill over whatever is drawn: a red dot that pauses or
    /// carries on, the take's length, and a square that stops it. A finger
    /// drags it anywhere on the panel; the keys and the pages below never
    /// see it.
    fn compose_record_pill(&mut self, out: &mut Canvas, f: &Fonts) {
        if !self.state.record.on || self.split_active() {
            self.record_hits = None;
            return;
        }
        let t = self.full_theme();
        let m = &t.m;
        let ph = m.dp(27.0);
        let pw = m.dp(100.0);
        // The pill sits at the top of the panel, under the status bar and
        // clear of the camera's hole in its middle.
        let floor = m.dp(4.0);
        let (mut x, mut y) = self.record_pill.unwrap_or(((m.w as f32 - pw) / 2.0, m.status_cy + m.dp(14.0)));
        x = x.clamp(m.dp(4.0), (m.w as f32 - pw - m.dp(4.0)).max(m.dp(4.0)));
        y = y.clamp(floor, (m.h as f32 - ph - m.dp(4.0)).max(floor));
        self.record_pill = Some((x, y));
        out.fill_round_rect(x, y, pw, ph, ph / 2.0, Rgba::rgb(26, 26, 28));
        let dot = (x + m.dp(17.0), y + ph / 2.0);
        let dot_r = m.dp(6.5);
        let dot_color = if self.state.record.paused { Rgba::rgb(255, 255, 255) } else { Rgba::rgb(0xfa, 0x38, 0x2e) };
        out.fill_circle(dot.0, dot.1, dot_r, dot_color);
        if self.state.record.paused {
            // Two bars cut out of the white dot: carry on.
            out.fill_rect(dot.0 - dot_r * 0.45, dot.1 - dot_r * 0.6, dot_r * 0.3, dot_r * 1.2, Rgba::rgb(26, 26, 28));
            out.fill_rect(dot.0 + dot_r * 0.15, dot.1 - dot_r * 0.6, dot_r * 0.3, dot_r * 1.2, Rgba::rgb(26, 26, 28));
        }
        let sq = m.dp(9.0);
        let stop = (x + pw - m.dp(16.5), y + ph / 2.0);
        out.fill_round_rect(stop.0 - sq / 2.0, stop.1 - sq / 2.0, sq, sq, m.dp(2.0), Rgba::rgb(255, 255, 255));
        out.text_center(&f.value, &self.state.record.elapsed, x + pw / 2.0, y + ph / 2.0, m.dp(14.0), Rgba::rgb(255, 255, 255));
        let body = Rect::new(x, y, pw, ph);
        let dot_hit = Rect::new(dot.0 - m.dp(16.0), y, m.dp(32.0), ph);
        let stop_hit = Rect::new(stop.0 - m.dp(16.0), y, m.dp(32.0), ph);
        self.record_hits = Some((body, dot_hit, stop_hit));
    }

    /// The always-on clock: the page's clock and date at low light, on
    /// black, with no page furniture or lock hint.
    fn compose_ambient(&mut self, out: &mut Canvas, f: &Fonts) {
        let t = self.theme();
        out.fill_rect(0.0, 0.0, t.m.w as f32, t.m.h as f32, Rgba::rgb(0, 0, 0));
        crate::pages::lock_face(out, &t, f, &self.state, self.state.lang, t.m.w, t.m.h, 1.0, true);
    }

    /// The charging screen, `level` of the way over the page drawn on `out`.
    fn compose_charging(&mut self, out: &mut Canvas, f: &Fonts, info: &DeviceInfo, level: f32, now: u64) {
        let battery = info.battery.as_ref().expect("a cable went in on a phone whose battery is read");
        let (t, lang) = (self.full_theme(), self.state.lang);
        if !self.charge_art.as_ref().is_some_and(|a| a.shows(lang, battery)) {
            self.charge_art = Some(charge::Art::new(f, &t.m, lang, battery).expect("the screens' face takes the charging screen's weight"));
        }
        let since = self.charging.as_ref().map_or(now, |c| c.since);
        let dither = match &mut self.split {
            Some(sp) => sp
                .charge_dither
                .get_or_insert_with(|| glow::Dither::new(out.w as usize, out.h as usize)),
            None => {
                if self.dither.as_ref().is_none_or(|d| !d.matches(out.w as usize, out.h as usize, 0)) {
                    self.dither = Some(glow::Dither::new(out.w as usize, out.h as usize));
                }
                self.dither.as_mut().expect("inserted above")
            }
        };
        let art = self.charge_art.as_ref().expect("drawn above");
        if level >= 1.0 {
            charge::draw(out, art, &t.m, battery.level, now.saturating_sub(since), dither);
        } else {
            let screen = self.charge_canvas.get_or_insert_with(|| Canvas::new(out.w, out.h));
            charge::draw(screen, art, &t.m, battery.level, now.saturating_sub(since), dither);
            out.lay(screen, 0, 0, level);
        }
    }

    /// The visible part of the page, pulled past an end if it is, its large
    /// title fading as it scrolls, the bar and its title over a scrolled
    /// page, the `<`, the page sliding in or out over or under the page
    /// left, the status bar, any message, and the back cue while a swipe
    /// from an edge is under way. On wide landscape tablets in root view,
    /// composes the navigation sidebar on the left and the detail pane on
    /// the right before overlaying the full-width status bar and toast.
    pub(super) fn compose_page(&mut self, out: &mut Canvas, f: &Fonts, info: &DeviceInfo, clock: &str, now: u64) {
        if self.toast.as_ref().is_some_and(|m| now >= m.1) {
            self.toast = None;
        }
        // The lock is a sheet of its own over the page it was raised on:
        // the page is drawn under it, and the lock as far up as a finger
        // has carried it.
        if self.screen() == Screen::Lock && self.lock_under.is_some() {
            self.compose_lock(out, f, info, clock, now);
            return;
        }
        if self.screen() == Screen::Control && self.control_under.is_some() {
            self.compose_control_panel(out, f, info, clock, now);
            return;
        }
        if self.split_active() {
            self.morph = None;
            self.compose_sidebar(f, info, now);
            let mut detail = self
                .split
                .as_mut()
                .map(|sp| std::mem::replace(&mut sp.detail_canvas, Canvas::new(0, 0)))
                .expect("split view active");
            self.compose_detail(&mut detail, f, info, now);
            {
                let sp = self.split.as_mut().expect("split view active");
                sp.compose_split(out, &detail, self.corners, now);
                sp.detail_canvas = detail;
            }
            let full_t = self.full_theme();
            self.draw_back_cue(out, &full_t, now);
            if self.screen() != Screen::Control {
                widgets::status_bar(out, &full_t, f, &self.bar(clock, info), full_t.pal.status);
            }
            return;
        }
        if self.morph.is_some() {
            let w = self.pane_w();
            let opening = self.turn.as_ref().is_some_and(|t| !t.back);
            self.render(f, info, if opening { 0 } else { w });
            let screen = self.screen();
            let caret_on = match self.frame.as_ref().is_some_and(|fr| fr.caret.is_some()) {
                true => self.caret_up(screen, now),
                false => {
                    self.blink = None;
                    self.caret_shown = false;
                    false
                }
            };
            if let Some(m) = &self.morph {
                if !m.at(now).1 {
                    return self.compose_morph(out, f, info, clock, now, caret_on);
                }
                self.morph = None;
            }
        }
        if self.sheet_card().is_some() {
            self.compose_card_page(out, f, info, clock, now);
            return;
        }
        self.compose_detail(out, f, info, now);
        self.update_sheet_under();
        self.draw_sheet(out);
        let t = self.theme();
        self.draw_back_cue(out, &t, now);
        if let Some(menu) = self.frame.as_ref().and_then(|fr| fr.menu.as_ref()) {
            out.lay(&menu.canvas, menu.at.0, menu.at.1, 1.0);
        }
        // The control center covers the whole panel, its own clock at the
        // top: the status bar goes with the page under it. A page's pop-up
        // is under the status bar, as the home pop-up's card is.
        if self.screen() != Screen::Control {
            let status_t = self.status_theme(&t);
            widgets::status_bar(out, &status_t, f, &self.bar(clock, info), status_t.pal.status);
        }
        // The edge-swipe cue over the home page's pop-up lies above its
        // dimmed page and card, as the gesture is above the page.
        if self.screen() == Screen::Home && self.state.home_group.is_some() {
            self.draw_back_cue(out, &t, now);
        }
        if self.shrink.is_some() {
            self.compose_shrink(out, now);
            if self.shrink.is_some() {
                let status_t = self.status_theme(&t);
                widgets::status_bar(out, &status_t, f, &self.bar(clock, info), status_t.pal.status);
            }
        }
        // The prompt is above the page pop-up, the back cue and a shrink,
        // as its touch handling already is.
    }

    /// Fold a page opened from the home pop-up back into its tile: the page
    /// becomes a card, then the tile's icon settles into its place, with the
    /// pop-up still open behind it.
    fn compose_shrink(&mut self, out: &mut Canvas, now: u64) {
        let Some(shrink) = self.shrink.take() else { return };
        if self.screen() != Screen::Home || self.state.home_group.is_none() {
            return;
        }
        let ms = now.saturating_sub(shrink.start);
        if ms >= SHRINK_MS {
            return;
        }
        let t = self.theme();
        let m = &t.m;
        let (w, h) = (out.w as f32, out.h as f32);
        // The page becomes a card in the middle of the screen.
        let card = Ease::Out(SHRINK_CARD_MS, 2).progress(ms);
        let scale = 1.0 + (SHRINK_CARD_SCALE - 1.0) * card;
        let (pw, ph) = (w * scale, h * scale);
        // A pull from the foot that let go still carries the page as far up
        // as the finger held it, and lets it down as the card forms.
        let lift = shrink.lifted * (1.0 - card);
        let page = Rect::new((w - pw) / 2.0, (h - ph) / 2.0 - lift, pw, ph);
        let page_alpha = if ms < SHRINK_PAGE_FADES_FROM {
            1.0
        } else {
            1.0 - ((ms - SHRINK_PAGE_FADES_FROM) as f32 / SHRINK_PAGE_FADES_FOR as f32).clamp(0.0, 1.0)
        };
        if page_alpha > 0.0 {
            let radius = self.corners + (m.dp(28.0) - self.corners) * card;
            out.shrink_to(&shrink.page, page, radius, page_alpha);
        }
        // The tile's icon grows out of the card and settles into its place.
        if let Some(icon) = &shrink.icon
            && ms >= SHRINK_ICON_STARTS
        {
            let icon_ms = ms - SHRINK_ICON_STARTS;
            let progress = Ease::Out(SHRINK_ICON_MS, 2).progress(icon_ms);
            let size = shrink.target.w * (SHRINK_ICON_SCALE + (1.0 - SHRINK_ICON_SCALE) * progress);
            let (sx, sy) = (w / 2.0, h / 2.0);
            let (tx, ty) = shrink.target.centre();
            let cx = sx + (tx - sx) * progress;
            let cy = sy + (ty - sy) * progress;
            let alpha = (icon_ms as f32 / SHRINK_ICON_FADES_FOR as f32).clamp(0.0, 1.0);
            let rect = Rect::new(cx - size / 2.0, cy - size / 2.0, size, size);
            out.shrink_to(icon, rect, size * 0.3, alpha);
        }
        self.shrink = Some(shrink);
    }

    /// Whether this page is one of the popups over the page under it. The
    /// browser, the power menu, the control shade, the search page, the lock
    /// and the two startup pages stand whole; every other page above the root
    /// is a sheet.
    pub(super) fn is_sheet(&self) -> bool {
        self.stack.len() > 1 && sheet_screen(self.screen())
    }

    /// Whether any page in the stack above the root is a sheet.
    fn stack_has_sheet(&self) -> bool {
        self.stack.iter().skip(1).any(|(screen, ..)| sheet_screen(*screen))
    }

    /// Keep the top strip of the page under the first sheet for the sheet's
    /// rounded top and status-bar band. It comes from the page left before
    /// the sheet opened; a sheet above a sheet keeps the same strip.
    fn update_sheet_under(&mut self) {
        if !self.stack_has_sheet() {
            self.sheet_under = None;
            return;
        }
        if self.sheet_under.is_some() || !self.is_sheet() {
            return;
        }
        let t = self.theme();
        let top = t.m.dp(crate::app::SHEET_TOP_DP);
        let radius = t.m.dp(crate::app::SHEET_RADIUS_DP);
        let h = (top + radius).ceil() as u32;
        let w = self.pane_w();
        let strip = {
            let source = self
                .turn
                .as_ref()
                .filter(|turn| !turn.back)
                .map(|turn| &turn.left)
                .or(self.backdrop.as_ref());
            if let Some(source) = source.filter(|source| source.w == w && source.h >= h) {
                source.crop(0, 0, w, h)
            } else {
                let mut fallback = Canvas::new(w, h);
                fallback.clear(t.pal.bg);
                fallback
            }
        };
        self.sheet_under = Some(strip);
    }

    /// Cover the page's status-bar band with the page under it and round the
    /// sheet's top corners. The page's own rows in the corner band stay inside
    /// the rounded outline.
    fn draw_sheet_to(&mut self, out: &mut Canvas) {
        if !self.is_sheet() {
            return;
        }
        let t = self.theme();
        let top = t.m.dp(crate::app::SHEET_TOP_DP).round() as i32;
        let radius = t.m.dp(crate::app::SHEET_RADIUS_DP);
        if let Some(under) = &self.sheet_under {
            out.round_sheet_top(top, radius, under, 0.58);
        }
    }

    fn draw_sheet(&mut self, out: &mut Canvas) {
        if self.turn.is_some() {
            return;
        }
        self.draw_sheet_to(out);
    }

    /// Draw a page as the card the home More tools pop-up shows: the page
    /// below dimmed around it, the card's shadow, the page itself laid out
    /// at the card's width and height, then its title and close button.
    fn compose_card_page(&mut self, out: &mut Canvas, f: &Fonts, info: &DeviceInfo, clock: &str, now: u64) {
        let Some(card) = self.sheet_card() else { return };
        let full = self.full_theme();
        self.end_turn();
        if let Some(base) = self.sheet_base.as_ref().filter(|base| base.w == out.w && base.h == out.h) {
            out.put(base, 0);
        } else {
            out.fill_rect(0.0, 0.0, out.w as f32, out.h as f32, full.pal.bg);
            out.dim(135.0 / 255.0);
        }
        let d = full.m.dp(4.0);
        out.fill_round_rect(
            card.x as f32 - d,
            card.y as f32 - d,
            card.w as f32 + d * 2.0,
            card.h as f32 + d * 2.0,
            card.radius + d,
            full.pal.shadow,
        );
        let t = self.theme();
        let mut c = Canvas::new(card.w, card.h);
        self.compose_detail(&mut c, f, info, now);
        if let Some(menu) = self.frame.as_ref().and_then(|fr| fr.menu.as_ref()) {
            c.lay(&menu.canvas, menu.at.0, menu.at.1, 1.0);
        }
        let (title, buttons) = {
            let frame = self.frame.as_ref().expect("a card page is rendered");
            (frame.title.to_string(), frame.buttons().collect::<Vec<_>>())
        };
        draw_card_header(&mut c, &t, f, &card, &title, &buttons, self.pressing());
        out.lay_rounded(&c, card.x, card.y, card.radius);
        widgets::status_bar(out, &full, f, &self.bar(clock, info), full.pal.status);
    }

    /// Compose the active content pane onto `out` (width `pane_w()`), including
    /// its scrolling/sliding transitions and edge-swipe back cue.
    fn compose_detail(&mut self, out: &mut Canvas, f: &Fonts, info: &DeviceInfo, now: u64) {
        let w = self.pane_w();
        // A page opened is drawn from its left edge as it slides in.
        let opening = self.turn.as_ref().is_some_and(|t| !t.back);
        self.render(f, info, if opening { 0 } else { w });
        let screen = self.screen();
        let scroll = self.top().1;
        let offset = (scroll + self.overscroll(now)).round();
        let caret_on = match self.frame.as_ref().is_some_and(|fr| fr.caret.is_some()) {
            true => self.caret_up(screen, now),
            false => {
                self.blink = None;
                self.caret_shown = false;
                false
            }
        };
        let t = self.theme();
        if self.frame.as_ref().is_some_and(|fr| fr.hero.is_some()) {
            let look = t.hero.glow;
            if self.glow.as_ref().is_none_or(|g| !std::ptr::eq(g.look(), look)) {
                self.glow = Some(GlowClock::new(look, now));
            }
        }
        if let Some((which, track)) = self.knob.take() {
            self.paint_knob(&t, f, which, track);
        }
        let title = self.frame.as_ref().expect("rendered above").title.clone();
        let key = (title.to_string(), self.state.dark);
        if self.titles.as_ref().is_none_or(|(k, _, _)| *k != key) {
            self.titles = Some((key, Blurs::new(widgets::big_title(&t, f, &title)), Blurs::new(widgets::small_title(&t, f, &title))));
        }
        if let Some(fold) = self.frame.as_ref().and_then(|fr| fr.fold) {
            let key = (fold.hint, self.state.dark);
            if self.search_words.as_ref().is_none_or(|(k, _)| *k != key) {
                self.search_words = Some((key, widgets::search_words(&t, f, fold.bar, fold.hint)));
            }
        }
        if self.chip.as_ref().is_none_or(|c| c.0 != t.dark) {
            let (art, x, y) = widgets::back_chip(&t);
            self.chip = Some((t.dark, art, x, y));
        }
        let button = self.frame.as_ref().is_some_and(|fr| fr.button.is_some());
        if button && self.button_chip.as_ref().is_none_or(|c| c.0 != t.dark) {
            let (art, x, y) = widgets::button_chip(&t);
            self.button_chip = Some((t.dark, art, x, y));
        }
        let slide = self.slid(now);
        if self.frame.as_ref().is_some_and(|fr| fr.hero.is_none()) {
            // What of the page is on screen, drawn if it has not been yet.
            // While it slides in, that is its columns come in, and a
            // quarter of the screen more each frame, so it is drawn across
            // early in the slide; all of it once a row of it is held.
            let wide = match (slide, &self.turn) {
                (Some(Slide::Horizontal { at, .. }), Some(turn)) if !turn.back && self.row_press.is_none() => {
                    (w - at.clamp(0, w as i32) as u32).max(self.cols + w / 4)
                }
                _ => w,
            };
            self.draw_cols(f, info, wide);
            self.draw_rows(f, info, offset, offset + self.page_h() as f32);
        }
        // The row a finger holds, drawn once more as held down when it
        // starts darkening, and only that row: a finger that moves on
        // before then never waits for it.
        if let (Some(press), None) = (self.row_press.filter(|p| now >= p.rise), &self.row_art) {
            let page = &self.frame.as_ref().expect("rendered above").canvas;
            let (x, y, rw, rh) = row_part(press.rect, page);
            let pressed = t.pressed();
            let band = Band { rows: (y, y + rh), cols: (x, x + rw) };
            let cx = Ctx { t: &pressed, f, info, state: &self.state, term: self.term.as_ref(), band: Some(band) };
            let down = pages::render(screen, &cx).canvas;
            assert_eq!((down.w, down.h), (page.w, page.h), "a page held down is laid out as it was");
            // A row the page does not hold, such as one scrolled out of the
            // band it was drawn in, has nothing to lift.
            let inside = |c: &Canvas| {
                c.cols().start <= x && x + rw <= c.cols().end && c.held().start <= y && y + rh <= c.held().end
            };
            if inside(page) && inside(&down) {
                self.row_art = Some((page.crop(x, y, rw, rh), down.crop(x, y, rw, rh)));
            }
        }
        let view = View {
            scroll,
            offset,
            bar: self.bar.level(now),
            title: self.title.level(now),
            light: self.light(offset),
            caret: caret_on,
            row: self.row_press.map_or(0.0, |p| p.level(now)),
            pressing: self.pressing(),
        };
        let slide_corners = if self.split_active() { 0.0 } else { self.corners };
        match slide {
            Some(Slide::Horizontal { at, shift, dim }) => {
                // The page shown is drawn on its own canvas, once for as
                // long as it shows the same, and slid from there with the
                // page left.
                // A page opened shows nothing of itself until its edge comes
                // in from the right: the page left alone shows.
                let back = self.turn.as_ref().expect("sliding").back;
                if !back && at >= w as i32 {
                    let left = &self.turn.as_ref().expect("sliding").left;
                    out.slide(left, left, at, shift, dim, slide_corners);
                } else {
                    let still = self.frame.as_ref().is_some_and(|fr| fr.hero.is_none());
                    let page = match self.layer.take() {
                        Some((shown, c)) if still && shown == view && c.w == out.w && c.h == out.h => c,
                        kept => {
                            let mut c = kept
                                .map(|(_, c)| c)
                                .filter(|c| c.w == out.w && c.h == out.h)
                                .unwrap_or_else(|| Canvas::new(out.w, out.h));
                            self.paint_page(&mut c, &t, Some((f, info)), &view);
                            c
                        }
                    };
                    let turn = self.turn.as_ref().expect("sliding");
                    let (front, behind) = if back { (&turn.left, &page) } else { (&page, &turn.left) };
                    out.slide(front, behind, at, shift, dim, slide_corners);
                    self.layer = Some((view, page));
                }
            }
            Some(Slide::Vertical { along, back }) => {
                // The page shown is drawn whole on a canvas of its own, then
                // either rises from the foot over the page left, or the page
                // left goes down over it. The page's own status-bar band is
                // dropped; the top 60 dp of the page is the sheet's top edge.
                let mut page = Canvas::new(out.w, out.h);
                self.paint_page(&mut page, &t, Some((f, info)), &view);
                let top = t.m.dp(crate::app::SHEET_TOP_DP).round() as i32;
                let radius = t.m.dp(crate::app::SHEET_RADIUS_DP);
                let offset = (along * out.h as f32).round() as i32;
                if back {
                    self.update_sheet_under();
                    self.draw_sheet_to(&mut page);
                    out.put(&page, 0);
                    if let Some(turn) = &self.turn {
                        out.lay_cropped_rounded_top(&turn.left, top + offset, top, radius);
                    }
                } else if let Some(turn) = &self.turn {
                    out.put(&turn.left, 0);
                    out.dim(0.58);
                    out.lay_cropped_rounded_top(&page, top + offset, top, radius);
                } else {
                    out.put(&page, 0);
                }
                self.layer = None;
            }
            None => {
                self.layer = None;
                self.paint_page(out, &t, Some((f, info)), &view);
            }
        }
        self.shown = Some(view);
    }

    /// Draw the active or receding edge-swipe back cue along the physical
    /// left or right screen edge.
    fn draw_back_cue(&self, out: &mut Canvas, t: &Theme, now: u64) {
        match self.drag {
            Drag::Edge { start, from_left, armed, x, cy } => {
                let travel = if from_left { x - start } else { start - x };
                widgets::back_cue(out, t, from_left, cy, widgets::back_cue_depth(t, travel), armed);
            }
            _ => {
                if let Some((from_left, cy, s)) = self.cue {
                    widgets::back_cue(out, t, from_left, cy, s.at(now).0.max(0.0), false);
                }
            }
        }
    }

    /// Draw the page shown as `view` has it: all of it but the status bar,
    /// any message and the back cue, which lie over every page. Rows of its
    /// long list come into view are drawn with `fresh`; a page drawn again
    /// as it last showed has them drawn already.
    pub(super) fn paint_page(&mut self, out: &mut Canvas, t: &Theme, fresh: Option<(&Fonts, &DeviceInfo)>, view: &View) {
        let m = t.m;
        let screen = self.screen();
        let rise = self.field_rise();
        let (scroll, offset, pressing) = (view.scroll, view.offset, view.pressing);
        // The light goes over its control, in the part of the screen the
        // control is drawn in, under whatever is laid over that part.
        let shine = |out: &mut Canvas, part: Group| {
            if let Some((g, r, radius, tint)) = view.light
                && g == part
            {
                out.fill_round_rect(r.x, r.y, r.w, r.h, radius, tint);
            }
        };
        let frame = self.frame.as_ref().expect("a page is drawn from its frame");
        let (_, big, small) = self.titles.as_mut().expect("a page's titles are drawn with it");
        // The row a finger holds darkens as part of the page, under what is
        // laid over the page.
        let press_row = |out: &mut Canvas| {
            if let (Some(press), Some((was, is))) = (self.row_press, &self.row_art) {
                let (x, y, _, _) = row_part(press.rect, &frame.canvas);
                out.relay(was, is, x as i32, y as i32 - offset as i32, view.row);
            }
        };

        if let Some(art) = &frame.hero {
            // The field fills the screen and fades as the page scrolls; the
            // cards scroll over it. The version and the author's line fade
            // and shrink away first, then the wordmark.
            let glow = self.glow.as_ref().expect("the About page keeps its field");
            let fade = (1.0 - scroll / m.dp(ABOUT_FIELD_DP)).clamp(0.0, 1.0);
            let top = (widgets::bar_bottom(t) + m.dp(ABOUT_FIELD_DP)) / m.h as f32;
            let mut field = glow::sample(glow, out.w as usize, out.h as usize, FIELD_CELL, top, t.pal.bg, fade);
            if rise > 0 {
                field.rise(rise, t.pal.bg);
            }
            if self.dither.as_ref().is_none_or(|d| !d.matches(out.w as usize, out.h as usize, rise)) {
                self.dither = Some(glow::Dither::rising(out.w as usize, out.h as usize, rise));
            }
            let dither = self.dither.as_mut().expect("dither initialized above");
            glow::paint(out, &field, fade, &glow::Layer { canvas: &frame.canvas, runs: &art.runs, offset: offset as isize }, dither);
            press_row(out);
            let range = m.dp(ABOUT_LOGO_DP) - widgets::bar_bottom(t);
            let v = (scroll / range).clamp(0.0, 1.0);
            art.version.draw_scaled(out, 0.0, 0.0, 1.0 - 0.1 * v, t.hero.version, 1.0 - v);
            art.author.draw_scaled(out, 0.0, 0.0, 1.0 - 0.1 * v, t.hero.version, 1.0 - v);
            let l = ((scroll - range) / m.dp(ABOUT_LOGO_FADE_DP)).clamp(0.0, 1.0);
            glow::ink_wordmark(out, &field, &glow.look().ink, &art.wordmark, 1.0 - 0.1 * l, 1.0 - l, fade, dither);
        } else if frame.fixed_wallpaper {
            // The home wallpaper stands at the screen, not in the tall page:
            // its cards scroll over it and its clear pixels show it around
            // them and in the margin below the content.
            pages::paint_wallpaper(out, t, self.state.wallpaper);
            let from = offset.max(0.0) as i32;
            let y = (-offset).max(0.0) as i32;
            out.lay_rows(&frame.canvas, from, from + (out.h as i32 - y), y, 1.0);
            press_row(out);
        } else {
            // The page rows on screen above a long list's rows, those rows,
            // and the page colour past the ends; every pixel is written
            // once.
            let h = out.h as f32;
            let span = frame.rows.as_ref().map(|r| ((r.edges[0] - offset).clamp(0.0, h), (r.bottom() - offset).clamp(0.0, h)));
            let (list_top, list_end) = span.unwrap_or((h, h));
            let first = (-offset).clamp(0.0, h) as usize;
            let last = (frame.canvas.h as f32 - offset).clamp(first as f32, list_top) as usize;
            if first < last {
                let from = offset as i32 + first as i32;
                out.put_rows(&frame.canvas, from, from + (last - first) as i32, first as i32);
            }
            out.fill_rect(0.0, 0.0, out.w as f32, first as f32, frame.bg);
            out.fill_rect(0.0, last as f32, out.w as f32, list_top - last as f32, frame.bg);
            let below = list_end.max(last as f32);
            out.fill_rect(0.0, below, out.w as f32, h - below, frame.bg);
            if let Some(rows) = &frame.rows {
                // A long list's rows on screen, each drawn when it first
                // shows. Those more than half a screen away are let go, and
                // their canvases drawn over again for the rows coming in, as
                // a list view recycles its rows.
                let near = rows.within(offset - h * NEAR_SCREENS, offset + h * (1.0 + NEAR_SCREENS));
                self.spare.extend(self.drawn.extract_if(.., |(i, _)| !near.contains(i)).map(|(_, c)| c));
                for i in rows.within(offset, offset + h) {
                    let k = match self.drawn.iter().position(|(j, _)| *j == i) {
                        Some(k) => k,
                        None => {
                            let (f, info) = fresh.expect("a page drawn again as it last showed has its rows in view drawn");
                            let mut c = self.spare.pop().unwrap_or_else(|| Canvas::new(out.w, 0));
                            c.resize((rows.edges[i + 1] - rows.edges[i]) as u32);
                            let cx = Ctx { t, f, info, state: &self.state, term: self.term.as_ref(), band: None };
                            pages::row(screen, &cx, i, &mut c);
                            self.drawn.push((i, c));
                            self.drawn.len() - 1
                        }
                    };
                    out.put(&self.drawn[k].1, (rows.edges[i] - offset) as i32);
                }
            } else {
                // Off a long list, its rows' canvases are not kept.
                self.spare.clear();
            }
            press_row(out);
            if let Some(fold) = &frame.fold {
                let (_, words) = self.search_words.as_ref().expect("a folding search bar's words are made with its page");
                fold.draw(out, t, words, offset);
            }
            if frame.header {
                let level = (1.0 - frame.title_lift(scroll) / m.dp(TITLE_FADE_DP)).clamp(0.0, 1.0);
                draw_faded(out, big, 0.0, -frame.title_lift(offset), t.pal.text, level, (1.0 - level) * m.dp(TITLE_BLUR_DP));
            }
        }
        // The search page's round button and the home page's search bar
        // darken at once under a finger.
        if let Some(a) = pressing.filter(|a| matches!(a, Action::CloseSearch | Action::Open(Screen::Search))) {
            let r = frame.hits.iter().find(|h| h.action == a).expect("a button held down is on its page").rect;
            match frame.shown(r, offset) {
                Some(r) if a == Action::CloseSearch => widgets::cancel_held(out, t, r),
                Some(r) => widgets::search_bar_held(out, t, r),
                None => {}
            }
        }
        if let Some(caret) = frame.caret.as_ref().filter(|_| view.caret) {
            out.lay(&caret.art, caret.x, caret.y - offset as i32, 1.0);
        }
        let bar = view.bar;
        let strip = frame.pinned.as_ref().map(|p| (p, pinned_top(t, p, offset)));
        shine(out, Group::Page);
        if bar > 0.0 {
            match strip {
                // The strip under the bar is veiled with it, and the list
                // thins out below the strip.
                Some((p, top)) => widgets::strip_mask(out, t, frame.bg, bar, top.round(), top.round() + p.canvas.h as f32),
                None => {
                    let stops = if frame.hero.is_some() { &widgets::ABOUT_BAR_MASK[..] } else { &widgets::BAR_MASK[..] };
                    widgets::bar_mask(out, t, stops, frame.bg, bar);
                }
            }
        }
        if let Some((p, top)) = strip {
            out.put(&p.canvas, top.round() as i32);
            shine(out, Group::Strip);
        }
        if let Some(d) = &frame.dock {
            out.put(&d.canvas, (out.h - d.canvas.h) as i32);
            shine(out, Group::Dock);
        }
        if !m.sheet {
            if frame.back {
                let (_, chip, x, y) = self.chip.as_ref().expect("a page's `<` is drawn with it");
                out.lay(chip, *x, *y, bar);
                if pressing == Some(Action::Back) {
                    widgets::back_held(out, t);
                } else {
                    widgets::back_arrow(out, t, t.pal.text);
                }
            }
            for (place, glyph, action) in frame.buttons() {
                let (_, chip, x, y) = self.button_chip.as_ref().expect("a page's round buttons are drawn with their chip");
                out.lay(chip, *x - widgets::button_pitch(t) as i32 * place as i32, *y, bar);
                if pressing == Some(action) {
                    widgets::button_held(out, t, place, glyph);
                } else {
                    widgets::button_glyph(out, t, place, glyph, t.pal.text);
                }
            }
            if frame.back || frame.buttons().next().is_some() {
                shine(out, Group::Fixed);
            }
            let level = view.title;
            let blur = if frame.hero.is_some() { 0.0 } else { (1.0 - level) * m.dp(TITLE_BLUR_DP) };
            draw_faded(out, small, 0.0, 0.0, t.pal.text, level, blur);
        }
    }

    /// Where a page sliding in over the page left, or the page left
    /// sliding off, stands at `now`: how many pixels from the left edge the
    /// page in front stands, how many left of where it rests the page
    /// behind, and how dark that is; nothing once the slide is over. See
    /// [`Turn`].
    fn slid(&mut self, now: u64) -> Option<Slide> {
        let turn = self.turn.as_mut()?;
        let spring = *turn.spring.get_or_insert_with(|| {
            if turn.back {
                Spring::new(now, -1000.0, 0.0, BACK_PERIOD)
            } else {
                Spring::new(now, 1000.0, -OPEN_SPEED * 1000.0, OPEN_PERIOD)
            }
        });
        let (x, done) = spring.at(now);
        if done {
            self.backdrop = self.turn.take().map(|t| t.left);
            return None;
        }
        // Where the page in front stands, in screen widths from the left
        // edge; a sheet instead rises from the foot.
        let along = if turn.back { 1.0 + x / 1000.0 } else { x / 1000.0 };
        if turn.vertical {
            return Some(Slide::Vertical { along, back: turn.back });
        }
        let w = self.pane_w() as f32;
        Some(Slide::Horizontal {
            at: (along * w).round() as i32,
            shift: (BEHIND_SHIFT * w * (1.0 - along)).round() as i32,
            dim: BEHIND_DIM * (1.0 - along),
        })
    }

    /// Whether the cursor of the text field on `screen` shows at `now`: it
    /// comes up whole on each page it shows on and at each edit, then
    /// blinks.
    fn caret_up(&mut self, screen: Screen, now: u64) -> bool {
        let key = (screen, self.edits);
        if self.blink.is_none_or(|(s, e, _)| (s, e) != key) {
            self.blink = Some((screen, self.edits, now));
        }
        self.caret_shown = self.blink_at(now).is_some_and(|(on, _)| on);
        self.caret_shown
    }

    /// Draw the search bar on its way between the home page and the search
    /// page; see [`Morph`].
    fn compose_morph(&mut self, out: &mut Canvas, f: &Fonts, info: &DeviceInfo, clock: &str, now: u64, caret_on: bool) {
        let t = self.theme();
        let m = t.m;
        let mut morph = self.morph.take().expect("composing it");
        let (q, _) = morph.at(now);
        let (field, _) = widgets::search_layout(&t);
        let home = Rect::new(m.margin, m.content_top - morph.scroll, m.w as f32 - m.margin * 2.0, m.search_h);
        let along = |a: f32, b: f32| a + (b - a) * q;
        let bar = Rect::new(m.margin, along(home.y, field.y), along(home.w, field.w), m.search_h);
        let rise = bar.y - home.y;
        if !morph.into {
            // The home page's rows coming down with its bar.
            self.draw_rows(f, info, morph.scroll - rise, morph.scroll - rise + m.h as f32);
        }
        let frame = self.frame.as_ref().expect("rendered above");
        out.fill_rect(0.0, 0.0, out.w as f32, out.h as f32, frame.bg);
        if morph.into {
            // The search page's keyboard and what it shows under its
            // field, from its frame; that comes in once the bar is nearly
            // there.
            let (_, keys_top) = *morph.keyboard.get_or_insert_with(|| keyboard_strip(&t, frame));
            let (body, top) = morph.body.get_or_insert_with(|| {
                let top = (field.y + field.h).ceil() as i32;
                let mut body = Canvas::new(frame.canvas.w, (keys_top - top).max(0) as u32);
                body.put_rows(&frame.canvas, top, keys_top, 0);
                (body, top)
            });
            let (delay, span) = MORPH_BODY_MS;
            out.lay(body, 0, *top, (now.saturating_sub(morph.start + delay) as f32 / span as f32).min(1.0));
        } else {
            // The home page under its bar comes down with it.
            let below = m.content_top + m.search_h;
            out.put_rows(&frame.canvas, below.floor() as i32, frame.canvas.h as i32, (below - morph.scroll + rise).floor() as i32);
        }
        let title = morph.title.get_or_insert_with(|| Blurs::new(widgets::big_title(&t, f, pages::HOME_TITLE)));
        let level = (1.0 - q / MORPH_TITLE_GONE).clamp(0.0, 1.0);
        draw_faded(out, title, 0.0, rise - morph.scroll, t.pal.text, level, (1.0 - level) * m.dp(TITLE_BLUR_DP));
        if let Some((keys, top)) = &morph.keyboard {
            out.put(keys, (*top as f32 + (1.0 - q) * keys.h as f32).round() as i32);
        }
        widgets::search_capsule(out, &t, f, bar, self.state.lang.pick(texts::search::HINT));
        // The cursor shows from the start, going up with the field.
        if let Some(caret) = frame.caret.as_ref().filter(|_| morph.into && caret_on) {
            out.lay(&caret.art, caret.x, caret.y + (bar.y - field.y).round() as i32, 1.0);
        }
        let (disc, cross) = morph.cancel.get_or_insert_with(|| {
            let (disc, cross) = widgets::cancel_art(&t);
            (Blurs::new(disc), Blurs::new(cross))
        });
        let shown = ((q - MORPH_CANCEL.0) / (MORPH_CANCEL.1 - MORPH_CANCEL.0)).clamp(0.0, 1.0);
        let blur = (1.0 - shown) * m.dp(MORPH_CANCEL_BLUR_DP);
        draw_faded(out, disc, 0.0, 0.0, t.pal.search, shown, blur);
        draw_faded(out, cross, 0.0, 0.0, t.pal.text, shown, blur);
        self.morph = Some(morph);
        if self.screen() != Screen::Control {
            widgets::status_bar(out, &t, f, &self.bar(clock, info), t.pal.status);
        }
    }

    /// Put the page back where it rests, for a page just opened or returned
    /// to; its first frame shows the bar as its scroll has it.
    pub(super) fn settle_page(&mut self) {
        self.height = 0.0;
        self.fling = None;
        self.glide = None;
        self.pull = 0.0;
        self.bounce = None;
        self.seek = None;
        self.adjusting = false;
        self.titles = None;
        self.glow = None;
        self.row_press = None;
        self.row_art = None;
        let hero = false;
        self.title = title_fade(hero);
        self.bar = bar_fade(hero);
        self.snap = true;
    }

    /// Show the user what the runtime has to say about work it was asked
    /// to do.
    pub fn report(&mut self, text: &str, now: u64) {
        self.say(text, now);
    }

    /// The experimental Bluetooth controller's switch was answered. A
    /// failed request leaves the switch where it was before the tap.
    pub fn bluetooth_done(&mut self, on: bool, result: Result<String, String>, now: u64) {
        self.state.bluetooth_busy = false;
        self.state.bluetooth_on = if result.is_ok() { on } else { !on };
        if result.is_ok() {
            self.state.bluetooth_error = None;
            if !on {
                self.state.bluetooth_scanning = false;
                self.state.bluetooth_pairing = false;
                self.state.bluetooth_battery = None;
                self.state.bluetooth_connected.clear();
                self.state.bluetooth_audio = false;
                self.state.bluetooth_volume = None;
                self.state.bluetooth_muted = false;
                self.state.bluetooth_media = None;
                self.state.bluetooth_contacts = None;
                self.state.bluetooth_messages = None;
                self.clear_bluetooth_prompt(now);
            }
        }
        let l = self.state.lang;
        // Successful power changes are shown by the switch itself; only a
        // failure needs a notice. The start used to leave a notice in the
        // control centre at every boot.
        let text = match (on, result) {
            (true, Ok(_)) | (false, Ok(_)) => None,
            (true, Err(why)) => Some(l.among(
                format!("蓝牙控制器启动失败：{why}"),
                format!("藍牙控制器啟動失敗：{why}"),
                format!("Bluetooth controller failed to start: {why}"),
            )),
            (false, Err(why)) => Some(l.among(
                format!("蓝牙控制器关闭失败：{why}"),
                format!("藍牙控制器關閉失敗：{why}"),
                format!("Bluetooth controller failed to stop: {why}"),
            )),
        };
        if let Some(text) = text {
            self.report(&text, now);
        }
    }

    /// The screenshot [`Effect::Screenshot`] asked for went where `saved`
    /// says, or did not, as the system says why.
    pub fn screenshot_saved(&mut self, saved: Result<Shot, String>, now: u64) {
        let l = self.state.lang;
        let text = match saved {
            Ok(Shot::Album) => l.pick(fmt::SCREENSHOT_SAVED).to_string(),
            Ok(Shot::Held) => l.pick(fmt::SCREENSHOT_HELD).to_string(),
            Err(why) => fmt::screenshot_failed(l, &why),
        };
        self.say(&text, now);
    }

    /// The screenshots held while the owner's storage was closed did not go
    /// into the gallery's once it opened, as the system says why.
    pub fn screenshots_not_kept(&mut self, why: &str, now: u64) {
        self.say(&fmt::screenshots_not_kept(self.state.lang, why), now);
    }

    /// File transfer could not be turned on or off as the switch says: it
    /// shows how it stands, and why.
    pub fn file_transfer_failed(&mut self, on: bool, why: &str, now: u64) {
        self.state.file_transfer = on;
        self.refresh();
        self.say(why, now);
    }

    pub fn say(&mut self, text: &str, now: u64) {
        let text = notice_text::localize(self.state.lang, text);
        if let Some(at) = self.state.notices.iter().position(|n| n.text == text) {
            let mut notice = self.state.notices.remove(at);
            notice.count = notice.count.saturating_add(1);
            self.state.notices.insert(0, notice);
        } else {
            self.state.notices.insert(0, Notice::new(&text));
        }
        self.state.notice_open = None;
        self.toast = Some((text, now + TOAST_MS));
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;
    use skyward_info::Charge;

    #[test]
    fn a_page_drawn_a_band_at_a_time_is_the_page_drawn_whole() {
        let (f, i) = (fonts(), info());
        let state = State::default();
        // The About page lies over its field and is drawn whole.
        let screens = [
            Screen::Decrypt,
            Screen::Home,
            Screen::Settings,
            Screen::Control,
            Screen::Tiles,
            Screen::Lock,
            Screen::Root,
            Screen::KernelSu,
            Screen::KernelSuKmi,
            Screen::KernelSuModule,
            Screen::Magisk,
            Screen::Modules,
            Screen::ModuleInfo,
            Screen::ChooseKo(Place::Storage),
            Screen::Reboot,
            Screen::Wipe,
            Screen::FactoryReset,
            Screen::Mount,
            Screen::Install,
            Screen::Choose(Place::Storage),
            Screen::Specs,
            Screen::ScreenOff,
            Screen::Search,
            Screen::Backup,
            Screen::Restore,
            Screen::Advanced,
            Screen::Files,
            Screen::Terminal,
            Screen::Bluetooth,
            Screen::BluetoothDevice,
            Screen::BluetoothRename,
            Screen::BluetoothPrompt,
            Screen::BluetoothPromptInput,
            Screen::BluetoothFiles,
            Screen::BluetoothContacts,
            Screen::BluetoothMessages,
            Screen::Language,
            Screen::TimeZone,
            Screen::TimeZones(Region::Asia),
            Screen::Logs,
            Screen::Update,
            Screen::SkywardUpdate,
            Screen::License,
            Screen::FontLicense,
            Screen::Slot,
            Screen::Fastboot,
            Screen::Erase,
            Screen::CantStart,
            Screen::Unhandled,
        ];
        for t in [Theme::light(W, H, PPD), Theme::dark(W, H, PPD).pressed()] {
            for screen in screens {
                let cx = |band| Ctx { t: &t, f: &f, info: &i, state: &state, term: None, band };
                let whole = pages::render(screen, &cx(None)).canvas;
                let row = whole.w as usize * 4;
                let differs = |c: &Canvas| c.data.chunks(row).zip(whole.data.chunks(row)).position(|(a, b)| a != b);
                // Cuts through cards, text and icons, and a band one row
                // tall, the bands joined one under another.
                let mut cuts: Vec<u32> = [0, 1, 377, 1201, 3000, 3001, 4444, u32::MAX].map(|k| k.min(whole.h)).to_vec();
                cuts.dedup();
                let mut joined: Option<Canvas> = None;
                for rows in cuts.windows(2) {
                    let part = pages::render(screen, &cx(Some(Band { rows: (rows[0], rows[1]), cols: (0, W) }))).canvas;
                    assert_eq!((part.h, part.held()), (whole.h, rows[0]..rows[1]), "{screen:?}: a band is laid out as the whole");
                    match &mut joined {
                        Some(c) => c.join(&part),
                        None => joined = Some(part),
                    }
                }
                let joined = joined.expect("a page has rows");
                assert!(joined.whole(), "{screen:?}: the bands make the whole");
                assert_eq!(differs(&joined), None, "{screen:?}: the first row drawn otherwise in bands");
                // The page drawn across a part at a time, as one sliding
                // in, into a canvas holding all of it: cuts through cards
                // and text, and a part one column wide.
                let mut across = Canvas::unfilled(W, whole.h, 0..whole.h);
                for cols in [0, 1, 333, 720, W - 1, W].windows(2) {
                    let part = pages::render(screen, &cx(Some(Band { rows: (0, whole.h), cols: (cols[0], cols[1]) }))).canvas;
                    assert_eq!(part.cols(), cols[0]..cols[1], "{screen:?}: a part across holds its columns");
                    across.replace(&part);
                }
                assert_eq!(differs(&across), None, "{screen:?}: the first row drawn otherwise across");
            }
        }
    }

    #[test]
    fn a_page_at_rest_draws_the_rows_below_the_screen_a_band_at_a_time() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Settings, W, H, PPD);
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        assert_eq!(app.frame.as_ref().unwrap().canvas.held(), 0..H, "the page shown has the rows on screen drawn");
        let mut bands = 1;
        while app.draw_ahead(&f, &i) {
            bands += 1;
        }
        let t = app.theme();
        let whole = pages::render(Screen::Settings, &Ctx { t: &t, f: &f, info: &i, state: &app.state, term: None, band: None }).canvas;
        let page = &app.frame.as_ref().unwrap().canvas;
        assert!(whole.h > H + H / 4, "a page well over a screen long, drawn in {bands} more bands");
        assert!(page.whole() && page.data == whole.data, "the page drawn a band at a time is the page drawn whole");
    }

    #[test]
    fn a_page_typed_on_draws_again_only_what_changed_and_shows_what_it_would_drawn_anew() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Search, W, H, PPD);
        let mut out = Canvas::new(W, H);
        app.compose(&mut out, &f, &i, "12:00", 0);
        let anew = |app: &App| {
            let t = app.theme();
            pages::render(Screen::Search, &Ctx { t: &t, f: &f, info: &i, state: &app.state, term: None, band: None })
        };
        for cap in [Cap::Char('b'), Cap::Char('f'), Cap::Space, Cap::Backspace, Cap::Shift, Cap::Char('q')] {
            let (x, y) = spot(&mut app, &f, &i, Action::Type(cap));
            app.touch(Touch::Down(x, y), &f, 0);
            assert!(app.frame.is_some() && !app.stale.is_empty() || cap == Cap::Shift, "{cap:?}: the key held is drawn again on its own");
            app.compose(&mut out, &f, &i, "12:00", 0);
            assert!(app.frame.as_ref().unwrap().canvas.data == anew(&app).canvas.data, "{cap:?} held down");
            app.touch(Touch::Up, &f, 0);
            app.compose(&mut out, &f, &i, "12:00", 0);
            let (drawn, fresh) = (app.frame.as_ref().unwrap(), anew(&app));
            assert!(drawn.canvas.data == fresh.canvas.data, "{cap:?} typed");
            assert_eq!(drawn.hits.iter().map(|h| h.action).collect::<Vec<_>>(), fresh.hits.iter().map(|h| h.action).collect::<Vec<_>>(), "{cap:?} typed");
        }
        assert_eq!(app.state.search, "bfQ");
    }

    #[test]
    fn the_home_card_tells_of_a_battery_too_low_to_install_on() {
        let f = fonts();
        // The notice sits under the install card and the actions, as the
        // madrid home draws it: it makes the page taller rather than
        // moving the install card down.
        let height = |i: &DeviceInfo| {
            let mut app = App::new(Screen::Home, W, H, PPD);
            app.frame(&f, i).canvas.h
        };
        let plain = height(&info());
        assert!(
            height(&DeviceInfo {
                battery: Some(battery_at(19, Charge::Discharging)),
                ..info()
            }) > plain,
            "short of 20% unplugged"
        );
        assert_eq!(
            height(&DeviceInfo {
                battery: Some(battery_at(20, Charge::Discharging)),
                ..info()
            }),
            plain
        );
        assert!(
            height(&DeviceInfo {
                battery: Some(battery_at(14, Charge::Charging)),
                ..info()
            }) > plain,
            "short of 15% charging"
        );
        assert_eq!(
            height(&DeviceInfo {
                battery: Some(battery_at(16, Charge::Charging)),
                ..info()
            }),
            plain
        );
        let (title, note) = fmt::battery_low(Lang::Hans, 14, true);
        assert_eq!(
            (title.as_str(), note.as_str()),
            ("电量仅剩 14%", "充电至 15% 以上才能安装")
        );
    }

    #[test]
    fn the_home_card_tells_of_a_restart_into_the_other_slot_and_opens_the_slot_page() {
        let f = fonts();
        let i = DeviceInfo {
            slot: Some(Slot::B),
            ..info()
        };
        let mut app = App::new(Screen::Home, W, H, PPD);
        let slots = |active| BootSlots {
            active,
            bootable: [true, true],
            successful: [true, true],
        };
        app.set_boot_slots(Ok(slots(Slot::B)));
        assert_eq!(
            app.frame(&f, &i)
                .hits
                .iter()
                .filter(|h| h.action == Action::Open(Screen::Slot))
                .count(),
            0,
            "the slot it runs from needs no notice"
        );
        app.set_boot_slots(Ok(slots(Slot::A)));
        assert_eq!(
            app.frame(&f, &i)
                .hits
                .iter()
                .filter(|h| h.action == Action::Open(Screen::Slot))
                .count(),
            1,
            "the next-boot notice opens the slot page"
        );
        assert_eq!(
            tap(&mut app, &f, &i, Action::Open(Screen::Slot)),
            vec![Effect::ReadSlots]
        );
        assert_eq!(app.screen(), Screen::Slot);
        assert_eq!(
            fmt::next_boot(Lang::Hans, Slot::A, Slot::B),
            ("重启后从 A 槽位启动".into(), "当前运行的是 B 槽位".into())
        );
    }

    #[test]
    fn the_status_bar_carries_the_slot_the_data_partitions_lock_and_the_temperature() {
        let i = DeviceInfo {
            slot: Some(Slot::B),
            battery: Some(battery_at(64, Charge::Charging)),
            ..info()
        };
        let mut app = App::new(Screen::Home, W, H, PPD);
        let bar = app.bar("12:00", &i);
        assert_eq!(
            (bar.slot, bar.temp, bar.battery),
            (Some("B"), Some(352), Some((64, Some(Bolt::Charging)))),
            "the temperature to the tenth"
        );
        let quick = DeviceInfo {
            battery: Some(skyward_info::Battery {
                quick: true,
                ..battery_at(64, Charge::Charging)
            }),
            ..info()
        };
        assert_eq!(
            app.bar("12:00", &quick).battery,
            Some((64, Some(Bolt::Quick))),
            "a quick charger draws the stock bar's quick bolt"
        );
        let out = DeviceInfo {
            battery: Some(battery_at(64, Charge::Discharging)),
            ..info()
        };
        assert_eq!(
            app.bar("12:00", &out).battery,
            Some((64, None)),
            "no bolt with the cable out"
        );
        let lock = |app: &mut App, data: Data| {
            app.state.data = data;
            app.bar("12:00", &i).data
        };
        assert_eq!(
            lock(
                &mut app,
                Data::Locked {
                    user: 0,
                    keys: Keys::Digits,
                    checking: false
                }
            ),
            Some(false),
            "shut while its files are out of reach"
        );
        assert_eq!(lock(&mut app, Data::Open), Some(true));
        assert_eq!(
            lock(&mut app, Data::Erased),
            None,
            "nothing to open once wiped"
        );
        let none = app.bar("12:00", &info());
        assert_eq!(
            (none.slot, none.temp),
            (None, None),
            "a phone without slots or a fuel gauge"
        );
    }

    #[test]
    fn the_cursor_blinks_and_comes_up_whole_at_each_edit() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        let mut screen = Canvas::new(W, H);
        let mut shows = |app: &mut App, now: u64| {
            app.compose(&mut screen, &f, &i, "12:00", now);
            app.caret_shown
        };
        assert!(shows(&mut app, 1000), "it comes up whole on the page");
        assert_eq!(
            app.deadline(1200),
            Some(1500),
            "the loop wakes when it turns"
        );
        assert!(!shows(&mut app, 1500), "half a second on it hides");
        assert!(shows(&mut app, 2000));
        assert!(!shows(&mut app, 2600));
        tap(&mut app, &f, &i, Action::Type(Cap::Char('b')));
        assert!(
            shows(&mut app, 2700),
            "an edit brings it back whole at once"
        );
        assert!(!shows(&mut app, 3200));
        tap(&mut app, &f, &i, Action::CloseSearch);
        assert_eq!(
            app.screen(),
            Screen::Home,
            "the round button leaves the search"
        );
        // The madrid home has no search bar: leaving the search page now
        // slides home instead of unwinding a bar. The cursor itself is gone,
        // even though the page slide has its own frames to draw.
        assert!(!shows(&mut app, 3300), "no cursor off the page");
        assert!(app.blink.is_none(), "and no cursor blink kept for it");
    }
}
