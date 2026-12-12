//! The lock screen's wallpaper folder and the home layout's file: the
//! pictures found in the folder, and the tiles and their colours written
//! down and read back.

use super::*;

impl App {
    /// What the wallpaper folder holds, as the runtime read it, and what
    /// the page says where it holds nothing.
    pub fn set_wallpaper_files(&mut self, files: Vec<String>, note: Option<String>) {
        self.state.wallpaper_files = files;
        self.state.wallpaper_note = note;
        if matches!(self.screen(), Screen::Wallpaper | Screen::Lock) {
            self.refresh();
        }
        self.dirty = true;
    }

    /// The layout was written, read back, or could not be.
    pub fn layout_saved(&mut self, now: u64) {
        let l = self.state.lang;
        self.say(l.pick(crate::texts::layout::EXPORTED), now);
    }

    pub fn layout_imported(&mut self, now: u64) {
        let l = self.state.lang;
        self.say(l.pick(crate::texts::layout::IMPORTED), now);
    }

    pub fn layout_failed(&mut self, now: u64) {
        let l = self.state.lang;
        self.say(l.pick(crate::texts::layout::FAILED), now);
    }

    /// The home layout as its file keeps it: the tiles shown, in order, and
    /// the colours they were given.
    pub fn layout_text(&self) -> String {
        let mut out = String::new();
        for id in &self.state.tiles {
            out.push_str("tile=");
            out.push_str(id);
            out.push('\n');
        }
        for colour in &self.state.tile_colors {
            out.push_str("color=");
            out.push_str(colour);
            out.push('\n');
        }
        out
    }

    /// Take a layout read from its file: the tiles the pages offer, in the
    /// order written, and the colours given to them. Says whether anything
    /// was taken; a file naming no tile the pages offer leaves the layout
    /// as it is.
    pub fn apply_layout(&mut self, text: &str) -> bool {
        let mut tiles: Vec<String> = Vec::new();
        let mut colours: Vec<String> = Vec::new();
        for line in text.lines() {
            if let Some(id) = line.trim().strip_prefix("tile=")
                && crate::pages::TILES.iter().any(|tile| tile.id == id)
                && !tiles.iter().any(|tile| tile == id)
            {
                tiles.push(id.to_string());
            } else if let Some(colour) = line.trim().strip_prefix("color=")
                && let Some((id, at)) = colour.split_once(':')
                && crate::pages::TILES.iter().any(|tile| tile.id == id)
                && at.parse::<usize>().is_ok_and(|at| at < crate::pages::TILE_COLORS.len())
            {
                colours.retain(|kept| kept.split_once(':').is_none_or(|(who, _)| who != id));
                colours.push(colour.to_string());
            }
        }
        if tiles.is_empty() {
            return false;
        }
        self.state.tiles = tiles;
        self.state.tile_colors = colours;
        self.refresh();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn the_wallpaper_page_takes_a_picture_and_goes_back_to_the_system() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Settings, W, H, PPD);
        let fx = tap(&mut app, &f, &i, Action::OpenWallpaper);
        assert_eq!(fx, vec![Effect::ReadWallpaper], "opening the page reads its folder");
        assert_eq!(app.screen(), Screen::Wallpaper);
        app.set_wallpaper_files(vec!["/pics/a.jpg".into(), "/pics/b.png".into()], None);
        tap(&mut app, &f, &i, Action::WallpaperPick(1));
        assert_eq!(app.state.wallpaper_file.as_deref(), Some("/pics/b.png"));
        assert_eq!(app.settings().wallpaper_file.as_deref(), Some("/pics/b.png"), "the choice is kept");
        tap(&mut app, &f, &i, Action::WallpaperSystem);
        assert_eq!(app.state.wallpaper_file, None, "the system's wallpaper again");
        assert_eq!(app.settings().wallpaper_file, None);
    }

    #[test]
    fn an_accent_colour_is_chosen_and_the_theme_takes_it() {
        use crate::color::Rgba;
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Accent, W, H, PPD);
        let own = app.theme().pal.accent;
        tap(&mut app, &f, &i, Action::Accent(Some((0x1d, 0xcd, 0x3a))));
        assert_eq!(app.state.accent, Some((0x1d, 0xcd, 0x3a)));
        assert_eq!(app.theme().pal.accent, Rgba::rgb(0x1d, 0xcd, 0x3a), "the theme takes the colour");
        assert_eq!(app.settings().accent, Some([0x1d, 0xcd, 0x3a]), "and the settings keep it");
        tap(&mut app, &f, &i, Action::Accent(None));
        assert_eq!(app.theme().pal.accent, own, "the default is the theme's own again");
        assert_eq!(app.settings().accent, None);
    }

    #[test]
    fn a_layout_written_out_reads_back_the_tiles_and_their_colours() {
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.tiles = vec!["wlan".into(), "shot".into()];
        app.state.tile_colors = vec!["wlan:3".into()];
        let text = app.layout_text();
        let mut other = App::new(Screen::Home, W, H, PPD);
        assert!(other.apply_layout(&text));
        assert_eq!(other.state.tiles, ["wlan", "shot"]);
        assert_eq!(other.state.tile_colors, ["wlan:3"]);
        assert!(!other.apply_layout("tile=not-a-tile"), "a file naming no tile the pages offer changes nothing");
    }
}
