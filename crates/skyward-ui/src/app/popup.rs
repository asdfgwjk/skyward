//! Returning from a page opened in one of the home page's pop-ups: what the
//! pop-up's tile icon is, and how long the page takes to fold back into it.

use super::*;

impl App {
    /// Remember the tile of the home pop-up that opens `entry`, and its icon,
    /// so the page can fold back into it when the page is left. The pop-up
    /// stays open until the user puts it away.
    pub(super) fn remember_home_return(&mut self, entry: Entry) {
        self.shrink = None;
        let t = self.theme();
        let fallback = t.m.dp(30.0);
        let fallback = Rect::new(
            (t.m.w as f32 - fallback) / 2.0,
            (t.m.h as f32 - fallback) / 2.0,
            fallback,
            fallback,
        );
        let found = self
            .frame
            .as_ref()
            .and_then(|frame| frame.menu.as_ref())
            .and_then(|menu| {
                let hit = menu.hits.iter().find(|hit| hit.action == Action::HomeGroupPick(entry))?;
                let icon = pages::home_group_icon_rect(&t, hit.rect);
                Some(match crop_icon(&menu.canvas, icon) {
                    Some((target, icon)) => (target, Some(icon)),
                    None => (icon, None),
                })
            });
        let (target, icon) = found.unwrap_or((fallback, None));
        self.home_return = Some(PopupReturn { target, icon, under: None });
    }

    /// The home pop-up was put away: there is no tile for a page to return to
    /// once it is closed.
    pub(super) fn forget_home_return(&mut self) {
        self.home_return = None;
        self.shrink = None;
        self.foot = None;
        self.fold_from = 0.0;
    }
}

/// The whole-pixel square of `icon` inside `canvas`, and those pixels.
fn crop_icon(canvas: &Canvas, icon: Rect) -> Option<(Rect, Canvas)> {
    if icon.x < 0.0 || icon.y < 0.0 || icon.w <= 0.0 || icon.h <= 0.0 {
        return None;
    }
    let (x, y) = (icon.x.round() as u32, icon.y.round() as u32);
    let (right, bottom) = ((icon.x + icon.w).round() as u32, (icon.y + icon.h).round() as u32);
    if x >= right || y >= bottom || right > canvas.w || bottom > canvas.h {
        return None;
    }
    Some((Rect::new(x as f32, y as f32, (right - x) as f32, (bottom - y) as f32), canvas.crop(x, y, right - x, bottom - y)))
}
