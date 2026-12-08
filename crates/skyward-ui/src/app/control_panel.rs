//! The control center as a panel: its cards end under the phone's state,
//! with the two bottom corners rounded, and the page it was pulled over
//! shows below. The page under is drawn once and kept while the panel is up.

use super::*;

impl App {
    /// The page the panel was pulled over, at the scroll it had, so it shows
    /// below the panel and comes back as it was when the panel goes.
    pub(super) fn arm_control(&mut self) {
        if self.screen() == Screen::Control {
            return;
        }
        self.control_under = Some((self.screen(), self.top().1));
        self.control_under_canvas = None;
    }

    /// The panel is gone; the page under it is the page again.
    pub(super) fn clear_control(&mut self) {
        self.control_under = None;
        self.control_under_canvas = None;
    }

    /// Draw the page under the panel, then the panel itself, cut under the
    /// phone's state with both bottom corners rounded.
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
        let cx = Ctx { t: &t, f, info, state: &self.state, term: self.term.as_ref(), band: None };
        let frame = pages::render(Screen::Control, &cx);
        let panel = &frame.canvas;
        let h = panel.h.min(self.h);
        let w = panel.w.min(m.w);
        // The bottom corners are the card's own rounding: the rows above the
        // curve go across, the rows through it are inset by what the circle
        // leaves out, and the page under shows at the corners.
        let r = m.card_radius.min(h as f32 / 2.0) as u32;
        for y in 0..h {
            let inset = if y + r >= h {
                let dy = (y + r - h) as f32;
                (r as f32 - (r as f32 * r as f32 - dy * dy).max(0.0).sqrt()).round() as u32
            } else {
                0
            };
            let start = (y as usize * panel.w as usize + inset as usize) * 4;
            let to = (y as usize * out.w as usize + inset as usize) * 4;
            let len = (w - inset * 2) as usize * 4;
            out.data[to..to + len].copy_from_slice(&panel.data[start..start + len]);
        }
        self.height = h as f32;
        self.frame = Some(frame);
    }
}
