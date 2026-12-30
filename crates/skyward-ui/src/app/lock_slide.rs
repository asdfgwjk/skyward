//! The lock screen dragged away: the page under it comes back as the lock
//! travels up with the finger, and keeps working when it is let go past the
//! mark. The lock is drawn whole over the page, rather than standing in the
//! stack, so the page under it is never taken away.

use super::*;

/// How far up the lock is dragged, as a share of the screen, for letting go
/// to put it away.
const KEEP: f32 = 0.18;
/// How long the lock takes to finish going or to come back, and how fast
/// a flick is that puts it away even short of the mark, in screens a
/// second.
const AWAY_MS: u64 = 520;
const BACK_MS: u64 = 340;
const FLING: f32 = 1.2;
/// How long the hold gesture keeps the finger before it unlocks.
const HOLD_MS: u64 = 900;
/// How long a fade takes.
const FADE_MS: u64 = 220;

/// A lock let go: where it was, where it goes, and since when.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LockSlide {
    pub(super) from: f32,
    pub(super) to: f32,
    pub(super) at: u64,
}

/// A finger on the hold gesture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LockHold {
    pub(super) at: u64,
}

/// The lock fading away after a slider or hold unlock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct LockFade {
    pub(super) at: u64,
}

impl App {
    /// The page the lock is over, at the scroll it had when the lock was
    /// raised, so it comes back as it was.
    pub(super) fn arm_lock(&mut self) {
        self.lock_under = Some((self.screen(), self.top().1));
        self.lock_under_canvas = None;
        self.lock_away = 0.0;
        self.lock_drag = None;
        self.lock_last = None;
        self.lock_slide = None;
        self.lock_hold = None;
        self.lock_fade = None;
        self.lock_alpha = 1.0;
        self.state.lock_progress = 0.0;
    }

    /// The lock is gone: the page under it is the page again.
    pub(super) fn clear_lock(&mut self) {
        self.lock_under = None;
        self.lock_under_canvas = None;
        self.lock_away = 0.0;
        self.lock_drag = None;
        self.lock_last = None;
        self.lock_slide = None;
        self.lock_hold = None;
        self.lock_fade = None;
        self.lock_alpha = 1.0;
        self.state.lock_progress = 0.0;
    }

    /// Take the lock away, or ask for its credential first.  Slider and hold
    /// unlock with a fade when the theme asks for one; swipe up has its own
    /// slide.
    fn lock_release(&mut self, now: u64, fade: bool) -> Vec<Effect> {
        self.lock_drag = None;
        self.lock_hold = None;
        self.state.lock_progress = 0.0;
        self.dirty = true;
        if self.state.lock_credential.is_some() {
            return self.act(Action::Back, now);
        }
        if fade && self.state.lock_skin.animation == 1 && self.state.lock_skin.unlock != 1 {
            self.lock_slide = None;
            self.lock_fade = Some(LockFade { at: now });
            self.lock_alpha = 1.0;
            return Vec::new();
        }
        self.lock_slide = None;
        self.act(Action::Back, now)
    }

    /// A finger on the lock: the gesture the theme asked for.
    pub(super) fn lock_touch(&mut self, ev: Touch, now: u64) -> Vec<Effect> {
        if self.lock_fade.is_some() {
            return Vec::new();
        }
        let h = self.h as f32;
        let gesture = self.state.lock_skin.unlock.min(2);
        let m = self.theme().m;
        let area = pages::lock_gesture_rect(&m, self.w, self.h, 1.0);
        match ev {
            Touch::Down(x, y) => {
                // The words over the swipe and the credential fallback are a
                // way out too: a tap there puts the lock away (or asks) at once.
                if self.frame.as_ref().and_then(|fr| fr.hit(x, y + self.top().1)).is_some_and(|h| h.action == Action::Back) {
                    return self.act(Action::Back, now);
                }
                if gesture == 1 {
                    self.lock_drag = Some(y);
                    self.lock_last = Some((now, 0.0));
                    self.lock_slide = None;
                    return Vec::new();
                }
                if !area.contains(x, y) {
                    return Vec::new();
                }
                if gesture == 0 {
                    self.lock_drag = Some(x);
                    self.lock_last = None;
                    self.lock_slide = None;
                    self.state.lock_progress = 0.0;
                    self.dirty = true;
                } else {
                    self.lock_hold = Some(LockHold { at: now });
                    self.lock_drag = None;
                    self.lock_last = None;
                    self.lock_slide = None;
                    self.state.lock_progress = 0.0;
                    self.dirty = true;
                }
            }
            Touch::Move(x, y) => {
                match gesture {
                    1 => {
                        if let Some(from) = self.lock_drag {
                            self.lock_away = (from - y).clamp(0.0, h);
                            self.lock_last = Some((now, self.lock_away));
                            self.dirty = true;
                        }
                    }
                    0 => {
                        if let Some(start) = self.lock_drag {
                            let travel = (area.w - area.h).max(1.0);
                            self.state.lock_progress = ((x - start) / travel).clamp(0.0, 1.0);
                            self.dirty = true;
                        }
                    }
                    _ => {
                        if self.lock_hold.is_some() && !area.contains(x, y) {
                            self.lock_hold = None;
                            self.state.lock_progress = 0.0;
                            self.dirty = true;
                        }
                    }
                }
            }
            Touch::Up => {
                match gesture {
                    1 => {
                        if self.lock_drag.take().is_some() {
                            // A quick flick puts it away short of the mark, as a
                            // thumb pushing the screen up reads as meant.
                            let fast = self.lock_last.is_some_and(|(at, was)| {
                                let dt = now.saturating_sub(at).max(1) as f32 / 1000.0;
                                (self.lock_away - was) / dt > h * FLING
                            });
                            if (self.lock_away > h * KEEP || fast) && self.state.lock_credential.is_some() {
                                // The gesture reaches the credential page rather than
                                // putting the lock away.
                                self.lock_away = 0.0;
                                self.lock_drag = None;
                                self.lock_last = None;
                                self.lock_slide = None;
                                self.dirty = true;
                                return self.act(Action::Back, now);
                            }
                            let to = if self.lock_away > h * KEEP || fast { h } else { 0.0 };
                            self.lock_slide = Some(LockSlide { from: self.lock_away, to, at: now });
                            self.lock_last = None;
                            self.dirty = true;
                        }
                    }
                    0 => {
                        if self.lock_drag.take().is_some() {
                            if self.state.lock_progress >= 0.75 {
                                return self.lock_release(now, true);
                            }
                            self.state.lock_progress = 0.0;
                            self.dirty = true;
                        }
                    }
                    _ => {
                        if self.lock_hold.take().is_some() {
                            self.state.lock_progress = 0.0;
                            self.dirty = true;
                        }
                    }
                }
            }
        }
        Vec::new()
    }

    /// The lock's slide, a frame at a time; true while it moves. A slide
    /// that reaches the end puts the lock away.
    pub(super) fn lock_tick(&mut self, now: u64) -> bool {
        if self.lock_fade.is_some() {
            let fade = self.lock_fade.expect("the fade was just checked");
            let q = ((now.saturating_sub(fade.at)) as f32 / FADE_MS as f32).clamp(0.0, 1.0);
            self.lock_alpha = 1.0 - q;
            self.dirty = true;
            if q >= 1.0 {
                self.lock_fade = None;
                self.lock_alpha = 1.0;
                if self.stack.len() > 1 {
                    self.stack.pop();
                }
                self.clear_lock();
                self.settle_page();
                self.refresh();
            }
            return true;
        }
        if let Some(hold) = self.lock_hold {
            let q = ((now.saturating_sub(hold.at)) as f32 / HOLD_MS as f32).clamp(0.0, 1.0);
            if q >= 1.0 {
                self.lock_hold = None;
                let _ = self.lock_release(now, true);
                return true;
            }
            self.state.lock_progress = q;
            self.dirty = true;
            return true;
        }
        let Some(slide) = self.lock_slide else { return false };
        let h = self.h as f32;
        let span = if slide.to >= h { AWAY_MS } else { BACK_MS };
        let q = ((now.saturating_sub(slide.at)) as f32 / span as f32).clamp(0.0, 1.0);
        let eased = 1.0 - (1.0 - q) * (1.0 - q) * (1.0 - q);
        self.lock_away = slide.from + (slide.to - slide.from) * eased;
        self.dirty = true;
        if q >= 1.0 {
            self.lock_slide = None;
            if slide.to >= h {
                if self.state.lock_credential.is_some() {
                    self.lock_away = 0.0;
                    self.lock_drag = None;
                    self.dirty = true;
                    self.act(Action::Back, now);
                    return true;
                }
                // The page under the lock is the page again.
                if self.stack.len() > 1 {
                    self.stack.pop();
                }
                self.clear_lock();
                self.settle_page();
                self.refresh();
            } else {
                self.lock_away = 0.0;
            }
        }
        true
    }

    /// Draw the page under the lock and the lock over it, carried up by
    /// however far it has been dragged.
    pub(super) fn compose_lock(&mut self, out: &mut Canvas, f: &Fonts, info: &DeviceInfo, clock: &str, now: u64) {
        let t = self.theme();
        let m = t.m;
        if self.lock_under_canvas.is_none()
            && let Some((under, scroll)) = self.lock_under
        {
            let band = Band { rows: (scroll.max(0.0) as u32, (scroll.max(0.0) as u32).saturating_add(self.h)), cols: (0, m.w) };
            let cx = Ctx { t: &t, f, info, state: &self.state, term: self.term.as_ref(), band: Some(band) };
            let frame = pages::render(under, &cx);
            let mut canvas = Canvas::new(m.w, self.h);
            canvas.blit_band(&frame.canvas, 0);
            self.lock_under_canvas = Some(canvas);
        }
        if let Some(canvas) = &self.lock_under_canvas {
            out.blit_at(canvas, 0, 0);
        }
        let cx = Ctx { t: &t, f, info, state: &self.state, term: self.term.as_ref(), band: None };
        let frame = pages::render(Screen::Lock, &cx);
        if self.lock_alpha < 0.999 {
            let mut layer = Canvas::new(m.w, self.h);
            layer.put(&frame.canvas, -(self.lock_away.round() as i32));
            out.lay(&layer, 0, 0, self.lock_alpha);
        } else {
            out.put(&frame.canvas, -(self.lock_away.round() as i32));
        }
        self.height = m.h as f32;
        self.frame = Some(frame);
        // The lock's ground is dark whether it is a picture, the main
        // wallpaper or plain, so the status bar keeps the light ink the
        // phone's own lock screen uses.
        let ink = Rgba::rgb(0xff, 0xff, 0xff);
        let status_theme = Theme::of(crate::theme::ThemeKind::Obsidian, t.m.w, t.m.h, t.m.px_per_dp);
        widgets::status_bar(out, &status_theme, f, &self.bar(clock, info), ink);
        let _ = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn a_lock_raised_over_home_draws_home_under_it() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        app.tick(0);
        crate::app::testing::press(&mut app, Key::Power, 1000);
        assert!(!app.display_on());
        app.key(Key::Power, 3000);
        assert_eq!(app.screen(), Screen::Lock);
        assert_eq!(app.lock_under.map(|(screen, _)| screen), Some(Screen::Home));
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 3000);
        assert!(app.lock_under_canvas.is_some());
    }

    #[test]
    fn a_late_word_that_data_opened_does_not_take_the_wake_lock_away() {
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        app.tick(0);
        crate::app::testing::press(&mut app, Key::Power, 1000);
        app.key(Key::Power, 3000);
        assert_eq!(app.screen(), Screen::Lock);
        app.data_opened();
        assert_eq!(app.screen(), Screen::Lock, "the lock over home stays");
    }

    #[test]
    fn the_lock_is_drawn_over_the_page_and_follows_the_finger() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Decrypt, W, H, PPD);
        app.show_lock();
        assert!(app.lock_under.is_some(), "the page under it is kept");
        let mut c = Canvas::new(W, H);
        app.compose(&mut c, &f, &i, "12:00", 0);
        assert!(app.lock_under_canvas.is_some(), "the page under it is drawn once");
        assert_eq!(app.screen(), Screen::Lock);
        app.touch(Touch::Down(W as f32 / 2.0, 2400.0), &f, 0);
        app.touch(Touch::Move(W as f32 / 2.0, 1600.0), &f, 10);
        assert!(app.lock_away > 0.0, "the lock travels with the finger");
        app.touch(Touch::Up, &f, 20);
        assert!(app.lock_slide.is_some(), "let go past the mark, it finishes going");
        app.tick(700);
        assert_eq!(app.screen(), Screen::Decrypt, "and the page under it is back");
        assert!(app.lock_under.is_none());
    }
}
