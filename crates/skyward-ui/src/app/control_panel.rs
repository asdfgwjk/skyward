//! The control center as a panel: its cards and dark sheet end under the
//! phone's state, with the two bottom corners rounded above the outer glass.
//! The page under is drawn once and kept while the panel is up; it only
//! shows raw while the panel is pulled down or lifted up.

use super::*;

/// How far the panel must be dragged up, as a share of its height, for
/// letting go to put it away rather than bring it back.
const KEEP: f32 = 0.2;
/// How long its slide takes.
const SLIDE_MS: u64 = 260;

/// How much of the page behind the panel is kept lit, as the phone's own
/// shade leaves it: the rest is darkened so the glass reads over it.
const CONTROL_KEEP: f32 = 0.427;

/// A panel let go: where it was, where it goes, and since when.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PanelSlide {
    pub(super) from: f32,
    pub(super) to: f32,
    pub(super) at: u64,
}

impl App {
    /// The page the panel was pulled over, at the scroll it had, so it shows
    /// below the panel and comes back as it was when the panel goes.
    pub(super) fn arm_control(&mut self) {
        if self.screen() == Screen::Control {
            return;
        }
        // The page under the panel keeps its pop-ups: the More tools card,
        // a page card and its menus stay as they stood and come back when
        // the panel goes.
        self.control_under = Some((self.screen(), self.top().1));
        self.control_under_canvas = None;
        self.control_under_blurred = None;
        self.control_away = 0.0;
        self.control_reveal = self.h as f32;
        self.control_last = None;
        self.control_slide = None;
    }

    /// The panel is gone; the page under it is the page again.
    pub(super) fn clear_control(&mut self) {
        self.control_under = None;
        self.control_under_canvas = None;
        self.control_under_blurred = None;
        self.control_away = 0.0;
        self.control_reveal = self.h as f32;
        self.control_last = None;
        self.control_slide = None;
    }

    /// The pull from the status bar has brought the panel down `rows` rows:
    /// the page under shows below them until the finger has carried the
    /// panel all the way.
    pub fn reveal_control(&mut self, rows: f32) {
        self.control_reveal = rows.clamp(0.0, self.h as f32);
        self.refresh();
    }

    /// A finger drags the panel up one for one; `y0` is where it came down.
    pub(super) fn control_pull(&mut self, y0: f32, y: f32, now: u64) {
        // The pull is a touch, and a touch brings the screen back at once:
        // the panel does not show through the dark it was dimmed by.
        self.curtain.snap(true);
        self.control_away = (y0 - y).clamp(0.0, self.h as f32);
        self.control_last = Some((now, self.control_away));
        self.dirty = true;
    }

    /// The finger let go: far enough up, the panel goes; else it comes back.
    pub(super) fn control_release(&mut self, now: u64) {
        let h = self.h as f32;
        let far = self.control_away > self.height.max(h / 2.0) * KEEP;
        let fast = self.control_last.is_some_and(|(at, was)| {
            let dt = now.saturating_sub(at).max(1) as f32 / 1000.0;
            (self.control_away - was) / dt > h * 1.2
        });
        let to = if far || fast { h } else { 0.0 };
        self.control_slide = Some(PanelSlide { from: self.control_away, to, at: now });
        self.control_last = None;
        self.dirty = true;
    }

    /// The panel's slide, a frame at a time; true while it moves. A slide
    /// that reaches the end puts the control center away.
    pub(super) fn control_tick(&mut self, now: u64) -> bool {
        let Some(slide) = self.control_slide else { return false };
        let h = self.h as f32;
        let q = ((now.saturating_sub(slide.at)) as f32 / SLIDE_MS as f32).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - q) * (1.0 - q) * (1.0 - q);
        self.control_away = slide.from + (slide.to - slide.from) * eased;
        self.dirty = true;
        if q >= 1.0 {
            self.control_slide = None;
            if slide.to >= h {
                if self.stack.len() > 1 {
                    self.stack.pop();
                }
                self.clear_control();
                self.settle_page();
                self.refresh();
            } else {
                self.control_away = 0.0;
            }
        }
        true
    }

    /// Draw the page under the panel, then the panel itself, cut under the
    /// phone's state with both bottom corners rounded. The outer glass fills
    /// the screen; at rest the dark sheet leaves fifteen dp at its foot over
    /// that glass rather than the raw page. A finger can carry the panel up,
    /// when the page under shows below it.
    pub(super) fn compose_control_panel(&mut self, out: &mut Canvas, f: &Fonts, info: &DeviceInfo, clock: &str, now: u64) {
        let t = self.theme();
        let m = t.m;
        if self.control_under_canvas.is_none() && self.control_under.is_some() && self.stack.len() > 1 {
            // Draw the page under the panel as it stood: its card, its
            // home pop-up or its page menu, not the bare page laid out
            // full-screen. Pop the panel for one ordinary compose, then put
            // it back.
            let control = self.stack.pop().expect("the panel stands over a page");
            let mut canvas = Canvas::new(m.w, self.h);
            self.compose_page(&mut canvas, f, info, clock, now);
            self.stack.push(control);
            self.control_under_blurred = Some(blur_canvas(&canvas, m.dp(18.0) as u32));
            self.control_under_canvas = Some(canvas);
        }
        // The page the panel is raised over is blurred and darkened whole,
        // as the phone's own shade leaves it: the glass shows through the
        // dimming and the page does not read under the panel's words.
        if let Some(blurred) = &self.control_under_blurred {
            out.blit_at(blurred, 0, 0);
            out.dim(CONTROL_KEEP);
        } else if let Some(canvas) = &self.control_under_canvas {
            out.blit_at(canvas, 0, 0);
        }
        // The sheet's own design is laid out at 480 dpi, whatever the panel
        // sets for the pages: its circles and cards were drawn for it.
        let panel_theme = self.themed(m.w, m.h, 480.0 / 160.0);
        let cx = Ctx {
            t: &panel_theme,
            f,
            info,
            state: &self.state,
            term: self.term.as_ref(),
            band: None,
        };
        let frame = pages::render(Screen::Control, &cx);
        // The sheet is drawn over the page it is raised on: the clock and
        // the pencil lie on that page, the sheet itself a rounded layer a
        // little narrower than the screen.
        // A finger carrying the panel up moves it up: the page under it
        // comes into view below.
        let shift = -(self.control_away.round() as i32);
        let panel = &frame.canvas;
        if panel.h <= self.h && panel.whole() {
            out.lay(panel, 0, shift, 1.0);
        }
        // A pull from the status bar shows the panel only as far down as the
        // finger has brought it, and the panel itself ends under the state
        // card: below either the page under is as it was, with nothing of
        // the overlay drawn over it.
        let reveal = self.control_reveal.round() as usize;
        let below = (panel.h as i32 + shift).max(0) as usize;
        let reveal = reveal.min(below);
        if reveal < out.h as usize
            && let Some(under) = &self.control_under_canvas
        {
            let row = out.w as usize * 4;
            for y in reveal..out.h as usize {
                let at = y * row;
                out.data[at..at + row].copy_from_slice(&under.data[at..at + row]);
            }
        }
        // The overlay's foot is rounded at both ends: what the corners leave
        // out is the page under, as the rows below the foot are.
        let corner = (m.dp(20.0).round() as usize).min(reveal);
        if corner > 0
            && reveal < out.h as usize
            && let Some(under) = &self.control_under_canvas
        {
            let row = out.w as usize * 4;
            let c = corner as f32;
            for y in (reveal - corner)..reveal {
                let d = (y - (reveal - corner)) as f32;
                let s = (c * c - d * d).max(0.0).sqrt();
                let cut = ((c - s).ceil() as usize).min(out.w as usize);
                for x in (0..cut).chain((out.w as usize - cut)..out.w as usize) {
                    let at = y * row + x * 4;
                    out.data[at..at + 4].copy_from_slice(&under.data[at..at + 4]);
                }
            }
        }
        let h = panel.h.min(self.h);
        self.height = h as f32;
        self.frame = Some(frame);
    }
}

/// The whole canvas blurred, a box blur `radius` pixels wide: the page the
/// glass shows, made once rather than a frame at a time.
fn blur_canvas(src: &Canvas, radius: u32) -> Canvas {
    let mut c = src.clone();
    if radius > 0 {
        box_blur(&mut c.data, c.w as usize, c.h as usize, radius as i32);
    }
    c
}

/// A box blur of `data`, `w` by `h`, in place: one pass across and one down,
/// each a window slid from pixel to pixel.
fn box_blur(data: &mut [u8], w: usize, h: usize, r: i32) {
    let n = (2 * r + 1) as u32;
    let mut tmp = data.to_vec();
    for y in 0..h {
        let base = y * w * 4;
        let mut acc = [0u32; 4];
        for k in -r..=r {
            let x = k.clamp(0, w as i32 - 1) as usize;
            for c in 0..4 {
                acc[c] += data[base + x * 4 + c] as u32;
            }
        }
        for x in 0..w {
            let at = base + x * 4;
            for c in 0..4 {
                tmp[at + c] = (acc[c] / n) as u8;
            }
            let add = (x as i32 + r + 1).clamp(0, w as i32 - 1) as usize;
            let rem = (x as i32 - r).clamp(0, w as i32 - 1) as usize;
            for c in 0..4 {
                acc[c] += data[base + add * 4 + c] as u32;
                acc[c] -= data[base + rem * 4 + c] as u32;
            }
        }
    }
    for x in 0..w {
        let mut acc = [0u32; 4];
        for k in -r..=r {
            let y = k.clamp(0, h as i32 - 1) as usize;
            for c in 0..4 {
                acc[c] += tmp[(y * w + x) * 4 + c] as u32;
            }
        }
        for y in 0..h {
            let at = (y * w + x) * 4;
            for c in 0..4 {
                data[at + c] = (acc[c] / n) as u8;
            }
            let add = (y as i32 + r + 1).clamp(0, h as i32 - 1) as usize;
            let rem = (y as i32 - r).clamp(0, h as i32 - 1) as usize;
            for c in 0..4 {
                acc[c] += tmp[(add * w + x) * 4 + c] as u32;
                acc[c] -= tmp[(rem * w + x) * 4 + c] as u32;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    /// Whether `line`, as drawn, is `blurred` darkened by the shade's dim.
    fn is_dimmed_blurred(line: &[u8], blurred: &[u8]) -> bool {
        line.chunks(4).zip(blurred.chunks(4)).all(|(got, was)| (0..3).all(|k| (f32::from(got[k]) - f32::from(was[k]) * CONTROL_KEEP).abs() <= 3.0))
    }

    #[test]
    fn notifications_show_in_the_panel_and_delete_from_the_right() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.lang = Lang::En;
        app.state.data = Data::Open;
        app.say("first notice", 0);
        app.say("second notice", 1);
        assert_eq!(app.state.notices.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["second notice", "first notice"], "newest first");
        app.act(Action::Open(Screen::Control), 0);
        let mut c = Canvas::new(W, H);
        app.compose(&mut c, &f, &i, "12:00", 0);
        assert!(app.frame(&f, &i).notice_rect.is_some(), "the notifications have their list");
        // Sweep the newest row left; its delete button opens on the right.
        let (x, y) = spot(&mut app, &f, &i, Action::NoticeRow(0));
        app.touch(Touch::Down(x, y), &f, 2);
        app.touch(Touch::Move(x - 100.0, y), &f, 4);
        app.touch(Touch::Up, &f, 6);
        app.compose(&mut c, &f, &i, "12:00", 6);
        assert_eq!(app.state.notice_open, Some(0), "the row is open");
        // The delete button is on the right of that row.
        let row = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::NoticeRow(0)).expect("the row").rect;
        let delete = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::NoticeDelete(0)).expect("the delete button").rect;
        assert!(delete.x > row.x, "delete is on the right");
        tap(&mut app, &f, &i, Action::NoticeDelete(0));
        assert_eq!(app.state.notices.iter().map(|n| n.text.as_str()).collect::<Vec<_>>(), ["first notice"], "the swept row is gone");
        assert_eq!(app.state.notice_open, None);
    }

    #[test]
    fn repeated_notifications_are_one_row_with_their_count() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.lang = Lang::En;
        app.state.data = Data::Open;
        app.say("Load request cancelled", 0);
        app.say("other notice", 1);
        app.say("Load request cancelled", 2);
        let texts: Vec<_> = app.state.notices.iter().map(|n| n.text.as_str()).collect();
        assert_eq!(texts, ["Load request cancelled", "other notice"], "the repeated words move back to the top once");
        assert_eq!(app.state.notices[0].count, 2, "the repeat is counted");
        assert_eq!(app.state.notices[1].count, 1, "the other notice is untouched");
        app.act(Action::Open(Screen::Control), 0);
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        let hits = app.frame(&f, &i).hits.iter().filter(|h| matches!(h.action, Action::NoticeRow(_))).count();
        assert_eq!(hits, 2, "the control center shows two rows, not three");
    }

    #[test]
    fn clearing_all_notifications_empties_the_list_and_the_badge() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.lang = Lang::En;
        app.state.data = Data::Open;
        app.say("one", 0);
        app.say("two", 1);
        assert!(app.bar("12:00", &i).notice, "the status bar knows there is a notification");
        app.act(Action::Open(Screen::Control), 0);
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        assert!(app.frame(&f, &i).hits.iter().any(|h| h.action == Action::ClearNotices), "the clear-all button is in the header");
        tap(&mut app, &f, &i, Action::ClearNotices);
        assert!(app.state.notices.is_empty(), "all notifications are gone");
        assert!(!app.bar("12:00", &i).notice, "the status-bar mark goes with them");
        assert!(app.toast.is_none());
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        let frame = app.frame(&f, &i);
        assert!(frame.notice_rect.is_none(), "the list is gone");
        assert!(!frame.hits.iter().any(|h| h.action == Action::ClearNotices), "the clear-all button is gone too");
    }

    #[test]
    fn notification_rows_scroll_when_they_do_not_fit() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.lang = Lang::En;
        app.state.data = Data::Open;
        for at in 0..20 {
            app.say(&format!("notice {at}"), at);
        }
        app.act(Action::Open(Screen::Control), 0);
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        let (x, y) = spot(&mut app, &f, &i, Action::NoticeRow(0));
        app.touch(Touch::Down(x, y), &f, 1);
        app.touch(Touch::Move(x, y - 120.0), &f, 3);
        app.touch(Touch::Up, &f, 5);
        assert!(app.state.notice_scroll > 0.0, "the list moves under the finger");
        assert!(app.state.notice_open.is_none(), "a vertical drag does not open a delete button");
    }

    #[test]
    fn a_home_popup_stays_under_the_panel_and_comes_back() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        app.act(Action::HomeGroup(crate::app::HomeGroupId::More), 0);
        let mut before = Canvas::new(W, H);
        app.compose(&mut before, &f, &i, "12:00", 0);
        app.act(Action::Open(Screen::Control), 0);
        assert!(app.state.home_group.is_some(), "the More tools pop-up stays");
        let mut over = Canvas::new(W, H);
        app.compose(&mut over, &f, &i, "12:00", 0);
        let under = app.control_under_canvas.as_ref().expect("the pop-up is drawn under the panel");
        assert_eq!(under.data, before.data, "the page under is the pop-up, not the bare home page");
        app.close_over();
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.state.home_group.is_some(), "the pop-up is still open");
        let mut after = Canvas::new(W, H);
        app.compose(&mut after, &f, &i, "12:00", 0);
        assert_eq!(after.data, before.data, "the pop-up returns as it was");
    }

    #[test]
    fn a_page_card_stays_a_card_under_the_panel() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        tap(&mut app, &f, &i, Action::Open(Screen::Settings));
        assert!(app.sheet_card().is_some(), "the settings page is a card");
        let mut before = Canvas::new(W, H);
        app.compose(&mut before, &f, &i, "12:00", 0);
        app.act(Action::Open(Screen::Control), 0);
        let mut over = Canvas::new(W, H);
        app.compose(&mut over, &f, &i, "12:00", 0);
        let under = app.control_under_canvas.as_ref().expect("the card is drawn under the panel");
        assert_eq!(under.data, before.data, "the card stays a card under the panel");
        app.close_over();
        assert_eq!(app.screen(), Screen::Settings);
        assert!(app.sheet_card().is_some(), "the card is still a card");
        let mut after = Canvas::new(W, H);
        app.compose(&mut after, &f, &i, "12:00", 0);
        assert_eq!(after.data, before.data, "the card returns as it was");
    }

    #[test]
    fn the_panel_follows_the_finger_and_goes_when_let_go_far_enough() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        app.act(Action::Open(Screen::Control), 0);
        let mut c = Canvas::new(W, H);
        app.compose(&mut c, &f, &i, "12:00", 0);
        assert!(app.control_under.is_some());
        let panel = app.height;
        app.touch(Touch::Down(W as f32 / 2.0, panel * 0.7), &f, 10);
        app.touch(Touch::Move(W as f32 / 2.0, panel * 0.3), &f, 20);
        assert!(app.control_away > 0.0, "the panel moves with the finger");
        assert_eq!(app.screen(), Screen::Control);
        app.touch(Touch::Up, &f, 30);
        app.tick(400);
        assert_eq!(app.screen(), Screen::Home, "let go far enough, it goes");
        assert!(app.control_under.is_none());
        // The page under is drawn again, lit, not left black.
        let mut back = Canvas::new(W, H);
        app.compose(&mut back, &f, &i, "12:00", 400);
        assert!(
            back.data.chunks(4).any(|p| p[0] > 24 || p[1] > 24 || p[2] > 24),
            "the home page shows after the panel goes"
        );
    }

    #[test]
    fn the_page_under_shows_while_the_panel_is_still_dragged_open() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        let mut under = Canvas::new(W, H);
        app.compose(&mut under, &f, &i, "12:00", 0);
        app.touch(Touch::Down(W as f32 / 2.0, 10.0), &f, 10);
        app.touch(Touch::Move(W as f32 / 2.0, 300.0), &f, 50);
        assert_eq!(app.screen(), Screen::Control, "the drag opens the panel");
        let mut during = Canvas::new(W, H);
        app.compose(&mut during, &f, &i, "12:00", 60);
        // Beside the sheet's edge the page under shows, blurred and dimmed.
        let beside = 100usize;
        let blurred = app.control_under_blurred.as_ref().expect("the blurred page is kept");
        let edge = |c: &Canvas, y: usize| (0..8usize).flat_map(|x| c.data[(y * W as usize + x) * 4..(y * W as usize + x) * 4 + 3].to_vec()).collect::<Vec<u8>>();
        assert!(is_dimmed_blurred(&edge(&during, beside), &edge(blurred, beside)), "the page under shows blurred and dimmed while the finger is down");
    }

    #[test]
    fn the_clock_lies_on_the_page_under_while_the_panel_is_dragged_open() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Settings, W, H, PPD);
        app.state.data = Data::Open;
        let mut under = Canvas::new(W, H);
        app.compose(&mut under, &f, &i, "12:00", 0);
        app.touch(Touch::Down(W as f32 / 2.0, 10.0), &f, 10);
        app.touch(Touch::Move(W as f32 / 2.0, 300.0), &f, 50);
        assert_eq!(app.screen(), Screen::Control);
        let mut during = Canvas::new(W, H);
        app.compose(&mut during, &f, &i, "12:00", 60);
        let row = W as usize * 4;
        let pixel = |c: &Canvas, x: usize, y: usize| c.data[y * row + x * 4..y * row + x * 4 + 4].to_vec();
        // The bare edges of the sheet let the page under through, not black.
        for x in [8, W as usize - 8] {
            let p = pixel(&during, x, 400);
            assert!(p[0] > 40 || p[1] > 40 || p[2] > 40, "the page shows at the edge, not black: {p:?}");
        }
    }

    #[test]
    fn the_page_shows_below_the_panel_while_it_is_dragged_up() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Settings, W, H, PPD);
        app.state.data = Data::Open;
        let mut under = Canvas::new(W, H);
        app.compose(&mut under, &f, &i, "12:00", 0);
        app.act(Action::Open(Screen::Control), 0);
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        let panel = app.height;
        app.touch(Touch::Down(W as f32 / 2.0, panel * 0.8), &f, 10);
        app.touch(Touch::Move(W as f32 / 2.0, panel * 0.3), &f, 20);
        assert!(app.control_away > 0.0);
        let mut during = Canvas::new(W, H);
        app.compose(&mut during, &f, &i, "12:00", 30);
        let row = W as usize * 4;
        let line = |c: &Canvas, y: usize| c.data[y * row..(y + 1) * row].to_vec();
        // The panel's top is carried up with the finger: the band below the
        // status bar is the panel itself, not the page left behind by a
        // panel that moved the other way.
        let away = app.control_away.round() as usize;
        let lifted = 40usize.min(H as usize - 1);
        assert_ne!(line(&during, lifted), line(&under, lifted), "the sheet is carried up with the finger");
        // Below the lifted panel the page under shows as it was: nothing of
        // the panel or its overlay is drawn there.
        let below = ((panel as usize).saturating_sub(away) + 40).min(H as usize - 1);
        assert_eq!(line(&during, below), line(&under, below), "the page below the panel is the page, not the overlay");
    }

    #[test]
    fn the_pull_shows_the_panel_as_far_down_as_the_finger_brings_it() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        let mut under = Canvas::new(W, H);
        app.compose(&mut under, &f, &i, "12:00", 0);
        app.act(Action::Open(Screen::Control), 0);
        let mut open = Canvas::new(W, H);
        app.compose(&mut open, &f, &i, "12:00", 0);
        let mut pulled = Canvas::new(W, H);
        app.reveal_control(900.0);
        app.compose(&mut pulled, &f, &i, "12:00", 0);
        let row = W as usize * 4;
        let line = |c: &Canvas, y: usize| c.data[y * row..(y + 1) * row].to_vec();
        assert_eq!(line(&pulled, 400), line(&open, 400), "the panel shows above the finger's line");
        assert_eq!(line(&pulled, 1200), line(&under, 1200), "the page under shows below it");
        assert_ne!(line(&pulled, 1200), line(&open, 1200), "where the panel would have been");
    }

    #[test]
    fn closing_the_panel_puts_away_the_page_it_was_raised_over() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        app.act(Action::Open(Screen::Control), 0);
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        assert!(app.control_under.is_some());
        app.close_over();
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.control_under.is_none(), "the page under is the page again");
    }

    #[test]
    fn the_sheet_lies_on_the_page_it_was_raised_over() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        let mut under = Canvas::new(W, H);
        app.compose(&mut under, &f, &i, "12:00", 0);
        app.act(Action::Open(Screen::Control), 0);
        let mut over = Canvas::new(W, H);
        app.compose(&mut over, &f, &i, "12:00", 0);
        let row = W as usize * 4;
        let line = |c: &Canvas, y: usize| c.data[y * row..(y + 1) * row].to_vec();
        // The outer glass still fills the screen; the dark sheet sits on it
        // with its own rounded foot above the glass.
        let beside = 100usize;
        let edge = |c: &Canvas, y: usize| (0..8usize).flat_map(|x| c.data[(y * W as usize + x) * 4..(y * W as usize + x) * 4 + 3].to_vec()).collect::<Vec<u8>>();
        let blurred = app.control_under_blurred.as_ref().expect("the blurred page is kept");
        assert!(is_dimmed_blurred(&edge(&over, beside), &edge(blurred, beside)), "the page beside the sheet shows blurred and dimmed");
        let inside = app.height as usize - 200;
        assert!(inside < H as usize, "the sheet reaches the foot of the screen");
        assert_ne!(line(&over, inside), line(&under, inside), "the sheet covers the page there");
    }

    #[test]
    fn the_page_behind_the_panel_is_blurred_and_dimmed() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        let mut plain = Canvas::new(W, H);
        app.compose(&mut plain, &f, &i, "12:00", 0);
        let _ = plain;
        app.act(Action::Open(Screen::Control), 0);
        let mut over = Canvas::new(W, H);
        app.compose(&mut over, &f, &i, "12:00", 0);
        let blurred = app.control_under_blurred.as_ref().expect("the blurred page is kept");
        let px = |c: &Canvas, x: usize, y: usize| c.data[(y * W as usize + x) * 4..(y * W as usize + x) * 4 + 3].to_vec();
        // The page shows beside the panel and above it, blurred and dimmed;
        // the panel now runs all the way to the foot.
        for (x, y) in [(W as usize - 10, 120usize), (10usize, 300usize)] {
            let want: Vec<f32> = px(blurred, x, y).iter().map(|v| f32::from(*v) * CONTROL_KEEP).collect();
            let got = px(&over, x, y);
            for (w, g) in want.iter().zip(&got) {
                assert!((w - f32::from(*g)).abs() <= 3.0, "the page behind the panel is blurred and dimmed at {x},{y}: {got:?}");
            }
        }
        let row = W as usize * 4;
        let line = |c: &Canvas, y: usize| c.data[y * row..(y + 1) * row].to_vec();
        // The outer glass still fills the screen. The dark sheet, laid out at
        // 480 dpi, leaves a fifteen-dp (45 px) strip above it; the strip is
        // glass, not the raw page that was under the panel.
        let gap = 45usize;
        assert_eq!(app.height as usize, H as usize, "the outer glass still reaches the foot");
        let frame = app.frame(&f, &i);
        let sheet = frame.sheet.expect("the control center has its sheet");
        assert!((sheet.y + sheet.h - (H as f32 - gap as f32)).abs() <= 1.0, "the dark sheet leaves fifteen dp at the foot");
        let bottom = H as usize - 4;
        assert_ne!(px(&over, W as usize / 2, bottom), px(&plain, W as usize / 2, bottom), "the foot shows the glass, not the raw page");
        let foot = H as usize - gap - 40;
        assert_ne!(line(&over, foot), line(&plain, foot), "the dark sheet covers the page above its foot");
    }

    #[test]
    fn a_short_drag_brings_the_panel_back() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        app.act(Action::Open(Screen::Control), 0);
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        let panel = app.height;
        app.touch(Touch::Down(W as f32 / 2.0, panel * 0.5), &f, 10);
        app.touch(Touch::Move(W as f32 / 2.0, panel * 0.48), &f, 20);
        app.touch(Touch::Up, &f, 30);
        app.tick(400);
        assert_eq!(app.screen(), Screen::Control);
        assert_eq!(app.control_away, 0.0);
    }
}
