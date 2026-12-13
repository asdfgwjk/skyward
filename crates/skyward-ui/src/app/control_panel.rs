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
        self.control_away = 0.0;
        self.control_last = None;
        self.control_slide = None;
    }

    /// The panel is gone; the page under it is the page again.
    pub(super) fn clear_control(&mut self) {
        self.control_under = None;
        self.control_under_canvas = None;
        self.control_away = 0.0;
        self.control_last = None;
        self.control_slide = None;
    }

    /// A finger drags the panel up one for one; `y0` is where it came down.
    pub(super) fn control_pull(&mut self, y0: f32, y: f32, now: u64) {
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
            let band = Band { rows: (scroll.max(0.0) as u32, (scroll.max(0.0) as u32).saturating_add(self.h)), cols: (0, m.w) };
            let cx = Ctx { t: &t, f, info, state: &self.state, term: self.term.as_ref(), band: Some(band) };
            let frame = pages::render(under, &cx);
            let mut canvas = Canvas::new(m.w, self.h);
            canvas.blit_band(&frame.canvas, 0);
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
        let panel = &frame.canvas;
        let h = panel.h.min(self.h);
        let w = panel.w.min(m.w);
        // The bottom corners are the card's own rounding: the rows above the
        // curve go across, the rows through it are inset by what the circle
        // leaves out, and the page under shows at the corners.
        let r = m.card_radius.min(h as f32 / 2.0) as u32;
        let shift = self.control_away.round() as i32;
        for y in 0..h {
            let dy = y as i32 - shift;
            if dy < 0 || dy >= out.h as i32 {
                continue;
            }
            let inset = if y + r >= h {
                let d = (y + r - h) as f32;
                (r as f32 - (r as f32 * r as f32 - d * d).max(0.0).sqrt()).round() as u32
            } else {
                0
            };
            let start = (y as usize * panel.w as usize + inset as usize) * 4;
            let to = (dy as usize * out.w as usize + inset as usize) * 4;
            let len = (w - inset * 2) as usize * 4;
            out.data[to..to + len].copy_from_slice(&panel.data[start..start + len]);
        }
        self.height = h as f32;
        self.frame = Some(frame);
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
