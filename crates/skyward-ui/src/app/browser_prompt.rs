//! The card that stands over the pages while the WPE browser's runtime is
//! fetched, unpacked or opened, and says why it could not be. It is a sheet
//! of the same stock shape the power menu's questions use: a ground dimmed
//! over the page, a card, a title, its words, and rows of keys. It is only
//! ever raised by the runtime, so it has no rise or fall of its own; the
//! first and last frames are enough.

use super::*;
use crate::lang::Text;

/// The rows of keys on a browser prompt card: one key fills the row, two
/// share it.
pub type PromptRows = Vec<Vec<(Text, Action)>>;

/// What a browser prompt holds. The sheet itself is its geometry, re-made
/// whenever it is drawn; the words and the actions are what the runtime can
/// change.
pub(super) struct BrowserPrompt {
    title: Text,
    body: String,
    rows: PromptRows,
    /// When it was put up, for a page that wants to animate it.
    #[allow(dead_code)]
    since: u64,
}

// The card's measurements, from the same sheet the stock pages use.
const SIDE: f32 = 12.6;
const FOOT: f32 = 29.7;
const RADIUS: f32 = 41.5;
const PAD_X: f32 = 29.5;
const TITLE_CY: f32 = 38.0;
const TITLE_PX: f32 = 18.5;
const BODY_CY: f32 = 71.0;
const BODY_PX: f32 = 16.0;
const LINE: f32 = 23.5;
const BODY_TO_KEYS: f32 = 44.0;
const KEYS_NO_BODY: f32 = 72.0;
const BTN_BOTTOM: f32 = 25.5;
const BTN_ROW_GAP: f32 = 12.0;
const KEY_H: f32 = 53.0;
const KEY_RADIUS: f32 = 15.0;
const KEY_PAD: f32 = 25.0;
const KEY_BETWEEN: f32 = 12.5;

struct Geometry {
    card: Rect,
    lines: Vec<String>,
    rows: Vec<Vec<Rect>>,
}

fn wrap_body(f: &Fonts, body: &str, px: f32, max_w: f32) -> Vec<String> {
    let probe = Canvas::new(1, 1);
    let mut lines = Vec::new();
    for paragraph in body.split('\n') {
        if paragraph.is_empty() {
            lines.push(String::new());
        } else {
            lines.extend(widgets::wrap(&probe, &f.label, paragraph, px, max_w));
        }
    }
    lines
}

fn geometry(t: &Theme, f: &Fonts, body: &str, rows: &PromptRows) -> Geometry {
    let m = &t.m;
    let w = m.w as f32 - 2.0 * m.dp(SIDE);
    let x = m.dp(SIDE);
    let lines = wrap_body(f, body, m.dp(BODY_PX), w - 2.0 * m.dp(PAD_X));
    let keys_top = if lines.is_empty() {
        m.dp(KEYS_NO_BODY)
    } else {
        m.dp(BODY_CY + (lines.len() - 1) as f32 * LINE + BODY_TO_KEYS)
    };
    let count = rows.len().max(1);
    let keys_h = count as f32 * m.dp(KEY_H) + (count as f32 - 1.0) * m.dp(BTN_ROW_GAP);
    let h = keys_top + keys_h + m.dp(BTN_BOTTOM);
    let y = (m.h as f32 - m.dp(FOOT) - h).max(m.dp(8.0));
    let inner = w - 2.0 * m.dp(KEY_PAD);
    let rects = rows
        .iter()
        .enumerate()
        .map(|(ri, row)| {
            let ry = y + keys_top + ri as f32 * (m.dp(KEY_H) + m.dp(BTN_ROW_GAP));
            let n = row.len().max(1) as f32;
            let gap = m.dp(KEY_BETWEEN);
            let each = (inner - gap * (n - 1.0)).max(1.0) / n;
            (0..row.len())
                .map(|k| Rect::new(x + m.dp(KEY_PAD) + k as f32 * (each + gap), ry, each, m.dp(KEY_H)))
                .collect()
        })
        .collect();
    Geometry { card: Rect::new(x, y, w, h), lines, rows: rects }
}

impl BrowserPrompt {
    fn hits(&self, t: &Theme, f: &Fonts, x: f32, y: f32) -> Option<Action> {
        let geom = geometry(t, f, &self.body, &self.rows);
        for (rects, labels) in geom.rows.iter().zip(self.rows.iter()) {
            for (rect, (_, action)) in rects.iter().zip(labels.iter()) {
                if rect.contains(x, y) {
                    return Some(*action);
                }
            }
        }
        None
    }
}

impl App {
    /// Put up the browser's prompt, or replace what it says. The runtime
    /// calls this on the pages' turn, so the card is the one the next frame
    /// shows.
    pub fn show_browser_prompt(&mut self, title: Text, body: String, rows: PromptRows, now: u64) {
        self.browser_prompt = Some(BrowserPrompt { title, body, rows, since: now });
        self.dirty = true;
    }

    /// Change the words on the open prompt as the download or unpacking
    /// moves.
    pub fn set_browser_prompt_body(&mut self, body: String) {
        if let Some(prompt) = &mut self.browser_prompt {
            prompt.body = body;
            self.dirty = true;
        }
    }

    /// Put the prompt away. The runtime calls this when it starts the
    /// browser, cancels it, or leaves a failure it has shown.
    pub fn close_browser_prompt(&mut self, _now: u64) {
        if self.browser_prompt.take().is_some() {
            self.dirty = true;
        }
    }

    /// Whether the browser's prompt is up. An overlay over the browser is
    /// the pages' turn, not the browser's.
    pub fn browser_prompt_open(&self) -> bool {
        self.browser_prompt.is_some()
    }

    /// A touch on the browser prompt's keys, if it lands on one. Any other
    /// touch is swallowed while the prompt stands.
    pub(super) fn browser_prompt_touch(&mut self, ev: Touch, f: &Fonts, now: u64) -> Vec<Effect> {
        let Touch::Down(x, y) = ev else { return Vec::new() };
        let t = self.theme();
        let Some(action) = self.browser_prompt.as_ref().and_then(|prompt| prompt.hits(&t, f, x, y)) else {
            return Vec::new();
        };
        self.act(action, now)
    }

    /// Draw the browser prompt above whatever the pages show.
    pub(super) fn compose_browser_prompt(&mut self, out: &mut Canvas, f: &Fonts, _now: u64) {
        let Some(prompt) = self.browser_prompt.as_ref() else { return };
        let t = self.theme();
        let m = &t.m;
        let geom = geometry(&t, f, &prompt.body, &prompt.rows);
        out.fill_rect(0.0, 0.0, m.w as f32, m.h as f32, Rgba::rgb(0, 0, 0).with_alpha(150));
        let title = self.state.lang.pick(prompt.title);
        out.shadow_round_rect(geom.card.x, geom.card.y, geom.card.w, geom.card.h, m.dp(RADIUS), m.dp(16.0), t.pal.shadow);
        out.fill_round_rect(geom.card.x, geom.card.y, geom.card.w, geom.card.h, m.dp(RADIUS), t.pal.card);
        let cx = geom.card.x + geom.card.w / 2.0;
        out.text_center(&f.heading, title, cx, geom.card.y + m.dp(TITLE_CY), m.dp(TITLE_PX), t.pal.text);
        for (i, line) in geom.lines.iter().enumerate() {
            out.text_top(
                &f.label,
                line,
                geom.card.x + m.dp(PAD_X),
                geom.card.y + m.dp(BODY_CY + i as f32 * LINE),
                m.dp(BODY_PX),
                t.pal.info,
                None,
            );
        }
        for (rects, labels) in geom.rows.iter().zip(prompt.rows.iter()) {
            for (rect, (label, _)) in rects.iter().zip(labels.iter()) {
                let text = self.state.lang.pick(*label);
                out.fill_round_rect(rect.x, rect.y, rect.w, rect.h, m.dp(KEY_RADIUS), t.pal.track);
                out.text_center_in(&f.label, text, rect.x + rect.w / 2.0, rect.y + rect.h / 2.0, m.row_title_px, t.pal.info, rect.w - m.dp(KEY_RADIUS));
            }
        }
    }
}

impl App {
    /// The toast showing at `now`, for a browser that draws over the pages
    /// and must carry their words.
    pub fn toast(&self, now: u64) -> Option<&str> {
        self.toast.as_ref().filter(|(_, until)| now < *until).map(|(text, _)| text.as_str())
    }

    /// Put the keys' light out: the browser has the panel, or a prompt for
    /// it does.
    pub fn keys_off(&mut self) {
        if self.keys {
            self.keys = false;
            self.adjusting = false;
            self.dirty = true;
        }
    }

    /// Whether the pages have something over them that must show in place
    /// of the browser. The browser hides while one of these stands, and the
    /// pages' own overlays answer the finger.
    pub fn overlay_open(&self, _now: u64) -> bool {
        self.power_menu.is_some()
            || self.browser_prompt.is_some()
            || self.charge_shown()
            || self.screen() == Screen::Lock
            || (self.screen() == Screen::Control && self.control_under.is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{fonts, info, H, PPD, W};
    use crate::lang::same;

    #[test]
    fn the_browser_prompt_covers_a_home_pop_up() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        assert!(app.frame(&f, &i).menu.is_some(), "the home pop-up is open first");
        let rows: PromptRows = vec![vec![(same("Cancel"), Action::BrowserCancel)]];
        app.show_browser_prompt(same("Browser exited"), "The browser process ended.".into(), rows, 0);
        let mut out = Canvas::new(W, H);
        app.compose(&mut out, &f, &i, "12:00", 0);
        let body = app.browser_prompt.as_ref().map(|p| p.body.clone()).unwrap_or_default();
        let rows = app.browser_prompt.as_ref().map(|p| p.rows.clone()).unwrap_or_default();
        let t = app.theme();
        let geom = geometry(&t, &f, &body, &rows);
        let x = (geom.card.x + geom.card.w / 2.0) as u32;
        let y = (geom.card.y + t.m.dp(8.0)) as u32;
        let k = ((y * W + x) * 4) as usize;
        assert_eq!(
            [out.data[k], out.data[k + 1], out.data[k + 2], out.data[k + 3]],
            [t.pal.card.r, t.pal.card.g, t.pal.card.b, t.pal.card.a],
            "the prompt's card is above the home pop-up and its dimming"
        );
    }

    #[test]
    fn the_browser_prompt_answers_the_key_under_the_finger() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let rows: PromptRows = vec![vec![(same("Cancel"), Action::BrowserCancel)]];
        app.show_browser_prompt(same("WPE"), "Downloading the browser.".into(), rows, 0);
        assert!(app.browser_prompt_open());
        let mut out = Canvas::new(W, H);
        app.compose(&mut out, &f, &i, "12:00", 0);
        let body = app.browser_prompt.as_ref().map(|p| p.body.clone()).unwrap_or_default();
        let rows = app.browser_prompt.as_ref().map(|p| p.rows.clone()).unwrap_or_default();
        let geom = geometry(&app.theme(), &f, &body, &rows);
        let hit = geom.rows[0][0];
        let fx = app.touch(Touch::Down(hit.x + hit.w / 2.0, hit.y + hit.h / 2.0), &f, 10);
        assert_eq!(fx, vec![Effect::BrowserCancel]);
        app.close_browser_prompt(10);
        assert!(!app.browser_prompt_open());
    }
}
