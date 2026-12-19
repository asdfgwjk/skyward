//! Pulling the browser page up by its foot to leave it for the home page and
//! the pop-up it opened from. The gesture is the one the extra desktop's
//! pages use: the page rises with the finger over the page behind it, and a
//! pull past the mark folds it back into its icon.

use super::*;

/// How tall, in dp, the strip at the foot of the screen a finger lands in
/// to pull the page off. The browser's bar sits over the bottom of the
/// screen, so a tap on a bar control still works; only a gesture that moves
/// up from the strip becomes a pull.
pub(super) const FOOT_DP: f32 = 24.0;
/// How far a pull may carry the page, as a share of the screen's height.
pub(super) const FOOT_LIFT: f32 = 0.25;
/// How far a pull has to come, in screen heights, before letting go takes
/// the page off for the home page.
pub(super) const FOOT_MARK: f32 = 0.125;
/// How fast a pull has to be thrown, in screen heights a second, for a
/// throw short of the mark to take the page off.
pub(super) const FOOT_FLING: f32 = 1.2;
/// How long a throw takes to carry the page up to where it folds, in
/// seconds.
pub(super) const FOOT_AWAY: f32 = 0.30;
/// How long a pull short of the mark takes to sink back, in seconds.
pub(super) const FOOT_BACK: f32 = 0.34;

/// A finger at the foot of the browser page, lifting it to reveal the home
/// page behind. Let go past the mark and the page leaves for home and folds
/// into its icon; short of it, the page sinks back.
pub(super) struct Foot {
    /// How far the page has left by, in pixels.
    pub(super) pull: f32,
    /// Where the pull comes to rest once the finger lifts: above the mark
    /// it goes on up as far as the throw carries it, or nothing when it
    /// sinks back.
    pub(super) to: f32,
    /// The spring carrying it there, once the finger has gone.
    pub(super) spring: Option<Spring>,
}

impl App {
    /// Whether the browser page can be pulled up by its foot: it was opened
    /// from a home pop-up, and is not typing, showing a sheet, or in a
    /// split view.
    pub(super) fn foot_ready(&self) -> bool {
        self.screen() == Screen::Web
            && !self.split_active()
            && !self.state.typing
            && !self.state.web.keyboard
            && !self.state.web.downloads_open
            && self.state.web.panel == WebPanel::None
            && self.home_return.as_ref().is_some_and(|origin| {
                origin.under.as_ref().is_some_and(|under| under.w == self.pane_w() && under.h == self.h)
            })
    }

    /// How far up a pull may take the page, in pixels.
    pub(super) fn lift_top(&self) -> f32 {
        self.h as f32 * FOOT_LIFT
    }

    /// Carry a pull let go to where it goes: back home with the page folding
    /// into its icon, or back down where it stood.
    pub(super) fn settle_foot(&mut self, now: u64) -> Vec<Effect> {
        let top = self.lift_top();
        let (to, pull) = {
            let Some(foot) = self.foot.as_mut() else { return Vec::new() };
            let Some(spring) = foot.spring else { return Vec::new() };
            let (off, settled) = spring.at(now);
            foot.pull = (foot.to + off).clamp(0.0, top);
            self.dirty = true;
            // Held at the end, a spring that overshot has nothing left to
            // show, even while it reads as unsettled by a fraction of a
            // pixel: a page never quite gone is a page that never quite lets
            // a finger through.
            if !settled && (foot.pull - foot.to).abs() >= 0.5 {
                return Vec::new();
            }
            (foot.to, foot.pull)
        };
        if to > 0.5 {
            return self.leave_by_foot(now, pull);
        }
        self.foot = None;
        self.dirty = true;
        Vec::new()
    }

    /// The pull let the page go: fold it back into the tile it came from
    /// and close the browser.
    fn leave_by_foot(&mut self, now: u64, pull: f32) -> Vec<Effect> {
        self.fold_from = pull;
        self.foot = None;
        self.drag = Drag::Idle;
        self.act(Action::WebClose, now)
    }
}
