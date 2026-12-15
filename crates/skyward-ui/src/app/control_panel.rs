//! The control center as a panel: its cards end under the phone's state,
//! with the two bottom corners rounded, and the page it was pulled over
//! shows below. The page under is drawn once and kept while the panel is up.

use super::*;

/// How far the panel must be dragged up, as a share of its height, for
/// letting go to put it away rather than bring it back.
const KEEP: f32 = 0.2;
/// How long its slide takes.
const SLIDE_MS: u64 = 260;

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
    /// phone's state with both bottom corners rounded. A finger can have
    /// carried the panel up, and the page under shows below it.
    pub(super) fn compose_control_panel(&mut self, out: &mut Canvas, f: &Fonts, info: &DeviceInfo) {
        let t = self.theme();
        let m = t.m;
        if self.control_under_canvas.is_none()
            && let Some((under, scroll)) = self.control_under
        {
            // Drawn whole: a band leaves the wallpaper, a picture of the
            // whole screen, black under the sheet while the panel is
            // dragged open. It shows the page as it stood, at the scroll it
            // had: pulling the panel down does not carry the page with it.
            let cx = Ctx { t: &t, f, info, state: &self.state, term: self.term.as_ref(), band: None };
            let frame = pages::render(under, &cx);
            // The page's own colour under its drawing: a page whose field the
            // compose draws (the hero glow) leaves its canvas clear, and
            // without this the glass would show black where the page is.
            let mut canvas = Canvas::new(m.w, self.h);
            canvas.fill_rect(0.0, 0.0, m.w as f32, self.h as f32, frame.bg);
            let row = m.w as usize * 4;
            let first = scroll.round().max(0.0) as usize;
            let rows = self.h as usize;
            for y in 0..rows {
                let from = (first + y) * row;
                if from + row > frame.canvas.data.len() {
                    break;
                }
                canvas.data[y * row..y * row + row].copy_from_slice(&frame.canvas.data[from..from + row]);
            }
            self.control_under_blurred = Some(blur_canvas(&canvas, m.dp(18.0) as u32));
            self.control_under_canvas = Some(canvas);
        }
        if let Some(canvas) = &self.control_under_canvas {
            out.blit_at(canvas, 0, 0);
        }
        // The sheet's own design is laid out at 480 dpi, whatever the panel
        // sets for the pages: its circles and cards were drawn for it.
        let mut panel_theme = if t.dark {
            Theme::dark(m.w, m.h, 480.0 / 160.0)
        } else {
            Theme::light(m.w, m.h, 480.0 / 160.0)
        };
        panel_theme.pal.accent = t.pal.accent;
        let cx = Ctx { t: &panel_theme, f, info, state: &self.state, term: self.term.as_ref(), band: None };
        let frame = pages::render(Screen::Control, &cx);
        // The sheet is drawn over the page it is raised on: the clock and
        // the pencil lie on that page, the sheet itself a rounded layer a
        // little narrower than the screen.
        // A finger carrying the panel up moves it up: the page under it
        // comes into view below.
        let shift = -(self.control_away.round() as i32);
        // The page under the glass is blurred where the sheet covers it, so
        // its words do not stand through the glass.
        if let (Some(rect), Some(blurred)) = (frame.sheet, &self.control_under_blurred) {
            frost_rect(out, blurred, rect, shift, panel_theme.m.card_radius);
        }
        let panel = &frame.canvas;
        if panel.h <= self.h && panel.whole() {
            out.lay(panel, 0, shift, 1.0);
        }
        // A pull from the status bar shows the panel only as far down as the
        // finger has brought it: below that the page under it is as it was.
        let reveal = self.control_reveal.round() as usize;
        if reveal < out.h as usize
            && let Some(under) = &self.control_under_canvas
        {
            let row = out.w as usize * 4;
            for y in reveal..out.h as usize {
                let at = y * row;
                out.data[at..at + row].copy_from_slice(&under.data[at..at + row]);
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

/// Put the blurred page inside the sheet's rounded shape, `shift` pixels
/// down: what shows through the glass.
fn frost_rect(out: &mut Canvas, blurred: &Canvas, rect: Rect, shift: i32, corner: f32) {
    let (w, h) = (out.w, out.h);
    let x0 = rect.x.max(0.0) as u32;
    let y0 = (rect.y + shift as f32).max(0.0) as u32;
    let x1 = ((rect.x + rect.w) as u32).min(w);
    let y1 = (((rect.y + rect.h) as u32).saturating_add_signed(shift)).min(h);
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let corner = corner.max(0.0).round() as u32;
    let (rw, rh) = (x1 - x0, y1 - y0);
    let c = corner as f32;
    for y in 0..rh {
        for x in 0..rw {
            // Only the four rounded corners leave pixels out; the rest of
            // the sheet is frosted whole.
            if corner > 0 {
                let centre = match (x < corner, y < corner, x + corner >= rw, y + corner >= rh) {
                    (true, true, _, _) => Some((c, c)),
                    (_, true, true, _) => Some((rw as f32 - c, c)),
                    (true, _, _, true) => Some((c, rh as f32 - c)),
                    (_, _, true, true) => Some((rw as f32 - c, rh as f32 - c)),
                    _ => None,
                };
                if let Some((cx, cy)) = centre
                    && (x as f32 - cx).powi(2) + (y as f32 - cy).powi(2) > c * c
                {
                    continue;
                }
            }
            let at = (((y0 + y) * w + x0 + x) * 4) as usize;
            let from = (((y0 + y) * blurred.w + x0 + x) * 4) as usize;
            out.data[at..at + 4].copy_from_slice(&blurred.data[from..from + 4]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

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
        let row = W as usize * 4;
        let line = |c: &Canvas, y: usize| c.data[y * row..(y + 1) * row].to_vec();
        let below = app.height as usize + 200;
        assert!(below < H as usize, "a row of the page shows below the sheet");
        assert_eq!(line(&during, below), line(&under, below), "the page shows while the finger is down");
    }

    #[test]
    fn the_clock_lies_on_the_page_under_while_the_panel_is_dragged_open() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Record, W, H, PPD);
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
        let mut app = App::new(Screen::Record, W, H, PPD);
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
        // Below the lifted panel the page under shows, not black.
        let below = ((panel as usize).saturating_sub(away) + 40).min(H as usize - 1);
        assert_eq!(line(&during, below), line(&under, below), "the page shows below the panel");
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
    fn the_frost_covers_the_sheet_beside_its_rounded_corners() {
        let (w, h) = (400u32, 300u32);
        let mut out = Canvas::new(w, h);
        out.fill_rect(0.0, 0.0, w as f32, h as f32, Rgba::rgb(200, 0, 0));
        let mut blurred = Canvas::new(w, h);
        blurred.fill_rect(0.0, 0.0, w as f32, h as f32, Rgba::rgb(0, 0, 200));
        frost_rect(&mut out, &blurred, Rect::new(50.0, 50.0, 300.0, 200.0), 0, 40.0);
        let px = |x: usize, y: usize| out.data[(y * w as usize + x) * 4..][..4].to_vec();
        assert_eq!(px(200, 150), vec![0, 0, 200, 255], "the middle of the sheet is frosted");
        assert_eq!(px(200, 60), vec![0, 0, 200, 255], "so is a row near the top, between the corners");
        assert_eq!(px(300, 240), vec![0, 0, 200, 255], "and a row near the foot");
        assert_eq!(px(52, 52), vec![200, 0, 0, 255], "a corner outside the rounding is left as it was");
        assert_eq!(px(10, 10), vec![200, 0, 0, 255], "and so is the page beyond the sheet");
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
        // Under the sheet the page it was raised over shows as it stands;
        // where the sheet is, it does not.
        let below = app.height as usize + 200;
        assert!(below < H as usize, "the sheet ends above the foot of the screen");
        assert_eq!(line(&over, below), line(&under, below), "the page shows below the sheet");
        let inside = app.height as usize - 200;
        assert_ne!(line(&over, inside), line(&under, inside), "the sheet covers the page there");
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
