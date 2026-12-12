//! The control center's tiles: taking one out, putting one in, and moving
//! one before another, from the panel itself.

use super::*;

impl App {
    /// The tiles shown, by the ids the settings keep.
    fn tile_ids(&self) -> Vec<String> {
        crate::pages::shown_tiles(&self.state).iter().map(|tile| tile.id.to_string()).collect()
    }

    /// Take the tile at `at` out of the panel.
    pub(super) fn tile_remove(&mut self, at: usize) {
        let mut ids = self.tile_ids();
        if at < ids.len() {
            ids.remove(at);
            self.state.tiles = ids;
        }
        if self.state.control_pick == Some(at) {
            self.state.control_pick = None;
        } else if let Some(pick) = self.state.control_pick
            && pick > at
        {
            self.state.control_pick = Some(pick - 1);
        }
        self.refresh();
    }

    /// Put the tile picked before the one at `at`.
    pub(super) fn tile_place(&mut self, at: usize) {
        let Some(from) = self.state.control_pick.take() else { return };
        let mut ids = self.tile_ids();
        if from < ids.len() && at <= ids.len() {
            let id = ids.remove(from);
            let at = if from < at { at - 1 } else { at };
            ids.insert(at.min(ids.len()), id);
            self.state.tiles = ids;
        }
        self.refresh();
    }

    /// Put the catalog's tile at `at` at the end of the panel.
    pub(super) fn tile_add(&mut self, at: usize) {
        let Some(tile) = crate::pages::TILES.get(at) else { return };
        if !self.state.tiles.iter().any(|id| id == tile.id) {
            self.state.tiles.push(tile.id.to_string());
            self.refresh();
        }
    }
}
