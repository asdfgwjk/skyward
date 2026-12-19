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

    /// The home layout as its file keeps it: the home page's sections and
    /// the entries in them, then the control center's tiles and the colours
    /// they were given.
    pub fn layout_text(&self) -> String {
        let mut out = String::new();
        for section in &self.state.home_sections {
            out.push_str("section=");
            out.push_str(&section.name);
            out.push('\n');
            for entry in &section.entries {
                out.push_str("entry=");
                out.push_str(entry.id());
                out.push('\n');
            }
        }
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

    /// Take a layout read from its file: the home page's sections and the
    /// entries in them, and the control center's tiles and colours, as far
    /// as the pages offer them. Says whether anything was taken; a file
    /// naming nothing the pages offer leaves the layout as it is.
    pub fn apply_layout(&mut self, text: &str) -> bool {
        let mut tiles: Vec<String> = Vec::new();
        let mut colours: Vec<String> = Vec::new();
        let mut sections: Vec<Section> = Vec::new();
        let mut at: Option<usize> = None;
        for line in text.lines() {
            let line = line.trim();
            if let Some(name) = line.strip_prefix("section=") {
                sections.push(Section { name: name.to_string(), entries: Vec::new() });
                at = Some(sections.len() - 1);
            } else if let Some(id) = line.strip_prefix("entry=") {
                if let Some(section) = at.and_then(|at| sections.get_mut(at))
                    && let Some(entry) = Entry::from_id(id)
                    && !section.entries.contains(&entry)
                {
                    section.entries.push(entry);
                }
            } else if let Some(id) = line.strip_prefix("tile=")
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
        normalize(&mut sections);
        let home = sections.iter().any(|section| !section.entries.is_empty());
        if tiles.is_empty() && !home {
            return false;
        }
        if home {
            self.state.home_sections = sections;
        }
        if !tiles.is_empty() {
            self.state.tiles = tiles;
            self.state.tile_colors = colours;
        }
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
    fn every_field_page_shows_its_keypad_only_when_the_field_is_tapped() {
        let (f, i) = (fonts(), info());
        for (screen, field) in [
            (Screen::Serve, Field::ServeDir),
            (Screen::Fetch, Field::FetchUrl),
            (Screen::Modules, Field::ModulesSearch),
            (Screen::HomeTitle, Field::HomeTitle),
        ] {
            let mut app = App::new(screen, W, H, PPD);
            let frame = app.frame(&f, &i);
            assert!(!frame.hits.iter().any(|h| matches!(h.action, Action::Type(Cap::Char(_)))), "{screen:?} starts without a keypad");
            assert!(frame.hits.iter().any(|h| h.action == Action::TypeInto(field)), "{screen:?} has its field");
            tap(&mut app, &f, &i, Action::TypeInto(field));
            assert!(app.state.typing, "{screen:?} types after the field is tapped");
            let frame = app.frame(&f, &i);
            assert!(frame.hits.iter().any(|h| matches!(h.action, Action::Type(Cap::Char('q')))), "{screen:?} shows its keypad");
            tap(&mut app, &f, &i, Action::Type(Cap::Enter));
            assert!(!app.state.typing, "{screen:?} puts the keypad away");
        }
    }

    #[test]
    fn back_puts_the_keyboard_away_before_leaving_the_page() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Settings, W, H, PPD);
        tap(&mut app, &f, &i, Action::OpenWallpaper);
        assert_eq!(app.screen(), Screen::Wallpaper);
        tap(&mut app, &f, &i, Action::TypeInto(Field::WallpaperDir));
        assert!(app.state.typing);
        app.act(Action::Back, 0);
        assert_eq!(app.screen(), Screen::Wallpaper, "the first back only puts the keyboard away");
        assert!(!app.state.typing);
        app.act(Action::Back, 0);
        assert_eq!(app.screen(), Screen::Settings, "the second leaves the page");
        tap(&mut app, &f, &i, Action::OpenWallpaper);
        assert_eq!(app.screen(), Screen::Wallpaper);
        assert!(!app.state.typing, "it comes back with the keyboard away");
        let frame = app.frame(&f, &i);
        assert!(!frame.hits.iter().any(|h| matches!(h.action, Action::Type(Cap::Char(_)))), "and no keypad is drawn");
    }

    #[test]
    fn the_settings_page_has_no_debug_terminal() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Settings, W, H, PPD);
        let frame = app.frame(&f, &i);
        assert!(
            frame.hits.iter().all(|hit| hit.action != Action::Open(Screen::Terminal)),
            "the debug section and its terminal row are gone from the settings"
        );
    }

    #[test]
    fn the_blur_slider_stays_on_the_wallpaper_page_only() {
        let (f, i) = (fonts(), info());
        let mut wallpaper = App::new(Screen::Wallpaper, W, H, PPD);
        let track = {
            let frame = wallpaper.frame(&f, &i);
            frame
                .hits
                .iter()
                .find(|hit| hit.action == Action::Slider(crate::app::Slider::LockBlur))
                .expect("the wallpaper page has its blur slider")
                .rect
        };
        let t = wallpaper.theme();
        let travel = (track.w - track.h).max(1.0);
        let x = track.x + track.h / 2.0 + travel * 0.25;
        wallpaper.set_slider(&t, crate::app::Slider::LockBlur, track, x);
        assert!((wallpaper.state.lock_blur - 0.25).abs() < 0.02, "the slider still sets the lock screen blur");
        let mut settings = App::new(Screen::Settings, W, H, PPD);
        let frame = settings.frame(&f, &i);
        assert!(
            frame.hits.iter().all(|hit| hit.action != Action::Slider(crate::app::Slider::LockBlur)),
            "the lock blur row is gone from the settings page"
        );
    }

    #[test]
    fn the_wallpaper_notes_keep_the_bottom_margin() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Wallpaper, W, H, PPD);
        app.state.data = Data::Open;
        app.set_wallpaper_files(vec!["/sdcard/Skyward/one.jpg".into(), "/sdcard/Skyward/two.jpg".into()], None);
        let t = app.theme();
        let frame = app.whole_frame(&f, &i);
        assert!(frame.canvas.h > H, "the test page scrolls");
        let bg = [t.pal.bg.r, t.pal.bg.g, t.pal.bg.b, t.pal.bg.a];
        let w = frame.canvas.w as usize;
        let last = frame
            .canvas
            .data
            .chunks_exact(w * 4)
            .rposition(|row| row.as_chunks::<4>().0.iter().any(|px| px != &bg))
            .expect("the wallpaper notes have ink");
        let gap = frame.canvas.h as usize - last - 1;
        assert!(gap as f32 >= t.m.dp(16.0), "the notes stand clear of the bottom: {gap} px");
    }

    #[test]
    fn every_keypad_fits_the_screen_it_is_drawn_on() {
        let (f, i) = (fonts(), info());
        for screen in [Screen::Wallpaper, Screen::Serve, Screen::Fetch, Screen::Modules, Screen::HomeTitle] {
            let mut app = App::new(screen, W, H, PPD);
            if screen == Screen::HomeTitle {
                app.state.home_title = "x".into();
            }
            let field = match screen {
                Screen::Wallpaper => Field::WallpaperDir,
                Screen::Serve => Field::ServeDir,
                Screen::Fetch => Field::FetchUrl,
                Screen::Modules => Field::ModulesSearch,
                _ => Field::HomeTitle,
            };
            tap(&mut app, &f, &i, Action::TypeInto(field));
            assert!(app.state.typing, "{screen:?} types");
            let frame = app.frame(&f, &i);
            assert!(frame.canvas.h >= H, "{screen:?} keeps the keypad in the canvas: {}", frame.canvas.h);
            let q = frame.hits.iter().find(|h| h.action == Action::Type(Cap::Char('q')));
            if let Some(q) = q {
                assert!(q.rect.y + q.rect.h <= H as f32 + 1.0, "{screen:?} shows the whole keypad: {:?}", q.rect);
            }
        }
    }

    #[test]
    fn a_letter_lands_where_the_caret_is_put() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Wallpaper, W, H, PPD);
        tap(&mut app, &f, &i, Action::TypeInto(Field::WallpaperDir));
        for ch in ['a', 'b', 'c'] {
            app.act(Action::Type(Cap::Char(ch)), 0);
        }
        assert_eq!(app.state.wallpaper_dir, "abc");
        // A finger at the field's left edge puts the caret before the a.
        let r = app.frame(&f, &i).text_field.expect("the field tells where it is");
        let m = app.theme().m;
        let (x, y) = (r.x + m.inner + 1.0, r.y + r.h / 2.0);
        app.touch(Touch::Down(x, y), &f, 10);
        app.touch(Touch::Up, &f, 11);
        assert_eq!(app.state.caret, 0, "the caret went to the start");
        app.act(Action::Type(Cap::Char('X')), 0);
        assert_eq!(app.state.wallpaper_dir, "Xabc");
        assert_eq!(app.state.caret, 1);
        // Erasing takes the letter before the caret.
        app.act(Action::Type(Cap::Backspace), 0);
        assert_eq!(app.state.wallpaper_dir, "abc");
    }

    #[test]
    fn the_pinyin_works_in_every_field_the_keyboard_serves() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Wallpaper, W, H, PPD);
        tap(&mut app, &f, &i, Action::TypeInto(Field::WallpaperDir));
        app.act(Action::ImeToggle, 0);
        assert!(app.state.chinese);
        for ch in ['z', 'h', 'o', 'n', 'g'] {
            app.act(Action::Type(Cap::Char(ch)), 0);
        }
        assert_eq!(app.state.composing, "zhong", "the letters make pinyin in the folder field");
        app.act(Action::ImePick(1), 0);
        assert_eq!(app.state.wallpaper_dir, "中文");
        assert!(app.state.composing.is_empty(), "the pinyin is spent");
        assert!(app.state.typing, "the field is still being typed into");
    }

    #[test]
    fn the_keyboard_stays_at_the_foot_of_the_screen_while_the_page_is_dragged() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Wallpaper, W, H, PPD);
        tap(&mut app, &f, &i, Action::TypeInto(Field::WallpaperDir));
        assert!(app.state.typing);
        let before = app.frame(&f, &i);
        let q0 = before.hits.iter().find(|h| h.action == Action::Type(Cap::Char('q'))).expect("a q").rect;
        assert!(q0.y >= H as f32 - widgets::keyboard_height(&app.theme()) - 1.0, "the keypad sits at the foot: {q0:?}");
        // A drag up the page would once have carried the keypad with it.
        app.touch(Touch::Down(W as f32 / 2.0, 1500.0), &f, 0);
        app.touch(Touch::Move(W as f32 / 2.0, 700.0), &f, 10);
        app.touch(Touch::Up, &f, 20);
        assert_eq!(app.top().1, 0.0, "the page stays where it is");
        let after = app.frame(&f, &i);
        let q1 = after.hits.iter().find(|h| h.action == Action::Type(Cap::Char('q'))).expect("a q").rect;
        assert_eq!((q1.x, q1.y), (q0.x, q0.y), "the keypad did not move");
        assert!(app.state.typing);
    }

    #[test]
    fn the_back_gesture_puts_the_keyboard_away_before_leaving_the_page() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Settings, W, H, PPD);
        tap(&mut app, &f, &i, Action::OpenWallpaper);
        tap(&mut app, &f, &i, Action::TypeInto(Field::WallpaperDir));
        assert!(app.state.typing);
        // A swipe in from the left edge, over the keyboard.
        app.touch(Touch::Down(10.0, 1000.0), &f, 0);
        app.touch(Touch::Move(90.0, 1005.0), &f, 8);
        app.touch(Touch::Move(340.0, 1010.0), &f, 16);
        app.touch(Touch::Up, &f, 24);
        assert_eq!(app.screen(), Screen::Wallpaper, "the first swipe only puts the keyboard away");
        assert!(!app.state.typing);
        app.touch(Touch::Down(10.0, 1000.0), &f, 40);
        app.touch(Touch::Move(90.0, 1005.0), &f, 48);
        app.touch(Touch::Move(340.0, 1010.0), &f, 56);
        app.touch(Touch::Up, &f, 64);
        assert_eq!(app.screen(), Screen::Settings, "the second leaves the page");
    }

    #[test]
    fn the_wallpaper_folder_can_be_picked_in_the_file_manager() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Settings, W, H, PPD);
        tap(&mut app, &f, &i, Action::OpenWallpaper);
        assert_eq!(tap(&mut app, &f, &i, Action::WallpaperPickFolder), vec![Effect::ReadDir("/sdcard".into())]);
        assert_eq!(app.screen(), Screen::Files);
        assert!(app.state.wallpaper_picking);
        app.set_files("/sdcard/壁纸".into(), Ok(vec![entry("a.jpg", FileKind::File)]), LISTED);
        assert_eq!(app.act(Action::WallpaperUseHere, 0), vec![Effect::ReadWallpaper]);
        assert_eq!(app.screen(), Screen::Wallpaper);
        assert_eq!(app.state.wallpaper_dir, "/sdcard/壁纸");
        assert!(!app.state.wallpaper_picking);
    }

    #[test]
    fn the_wallpaper_keyboard_shows_only_while_the_folder_is_typed_in() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Wallpaper, W, H, PPD);
        let frame = app.frame(&f, &i);
        assert!(!frame.hits.iter().any(|h| matches!(h.action, Action::Type(Cap::Char(_)))), "no keyboard until the folder is tapped");
        assert!(frame.hits.iter().any(|h| h.action == Action::TypeInto(Field::WallpaperDir)), "and the folder field is there");
        tap(&mut app, &f, &i, Action::TypeInto(Field::WallpaperDir));
        assert!(app.state.typing);
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|h| matches!(h.action, Action::Type(Cap::Char('q')))), "the keyboard is up to type with");
        assert!(frame.caret.is_some(), "and the field shows its caret");
        tap(&mut app, &f, &i, Action::Type(Cap::Enter));
        assert!(!app.state.typing, "Enter puts the keyboard away");
        let frame = app.frame(&f, &i);
        assert!(!frame.hits.iter().any(|h| matches!(h.action, Action::Type(Cap::Char(_)))), "and it stays away");
    }

    #[test]
    fn the_wallpaper_page_shows_the_pictures_and_adjusts_the_one_taken() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Wallpaper, W, H, PPD);
        app.set_wallpaper_files(vec!["/pics/one.jpg".into(), "/pics/two.png".into()], None);
        tap(&mut app, &f, &i, Action::WallpaperPick(1));
        assert_eq!(app.state.wallpaper_file.as_deref(), Some("/pics/two.png"), "the second picture is taken");
        let dim = app.state.wallpaper_dim;
        tap(&mut app, &f, &i, Action::Slider(crate::app::Slider::WallpaperDim));
        assert_ne!(app.state.wallpaper_dim, dim, "the dim slider moves the value");
        let zoom = app.state.wallpaper_zoom;
        let track = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::Slider(crate::app::Slider::WallpaperZoom)).expect("the zoom slider").rect;
        let t = app.theme();
        app.set_slider(&t, crate::app::Slider::WallpaperZoom, track, track.centre().0);
        assert_ne!(app.state.wallpaper_zoom, zoom, "the zoom slider moves it too");
        assert!(app.state.wallpaper_zoom >= 1.0);
    }

    #[test]
    fn the_transfer_folder_is_chosen_in_the_file_manager() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Serve, W, H, PPD);
        app.state.serve_dir = "/data/media/0/Download".into();
        assert_eq!(tap(&mut app, &f, &i, Action::ServePick), vec![Effect::ReadDir("/data/media/0/Download".into())]);
        assert!(app.state.serve_picking);
        assert_eq!(app.screen(), Screen::Files);
        app.state.files.path = "/data/media/0/DCIM".into();
        app.act(Action::ServeUseHere, 0);
        assert_eq!(app.screen(), Screen::Serve, "the folder taken goes back to the transfer page");
        assert_eq!(app.state.serve_dir, "/data/media/0/DCIM");
        assert!(!app.state.serve_picking);
    }

    #[test]
    fn a_file_is_copied_to_the_drive_and_back_to_the_phone() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::FileInfo, W, H, PPD);
        app.state.files = Folder::new("/data/media/0/Download");
        app.state.file = Some(entry("photo.jpg", FileKind::File));
        app.state.usb_drive = Some(UsbDrive::Shown);
        assert_eq!(tap(&mut app, &f, &i, Action::ToDrive(FileOp::Copy)), vec![Effect::ReadDir("/mnt/usb".into())]);
        assert_eq!(app.state.clip.as_ref().map(|clip| clip.op), Some(FileOp::Copy), "the entry is on the clipboard");
        assert_eq!(app.state.files.path, "/mnt/usb");
        assert_eq!(app.screen(), Screen::FilesOtg, "the drive is where it is put down");
        let mut app = App::new(Screen::FileInfo, W, H, PPD);
        app.state.files = Folder::new("/mnt/usb");
        app.state.files_before_usb = Some("/data/media/0/Download".into());
        app.state.file = Some(entry("photo.jpg", FileKind::File));
        assert_eq!(tap(&mut app, &f, &i, Action::ToPhone(FileOp::Move)), vec![Effect::ReadDir("/data/media/0/Download".into())]);
        assert_eq!(app.state.clip.as_ref().map(|clip| clip.op), Some(FileOp::Move));
        assert_eq!(app.state.files.path, "/data/media/0/Download");
        assert_eq!(app.screen(), Screen::Files);
    }

    #[test]
    fn the_application_and_module_pages_narrow_their_lists() {
        let (f, i) = (fonts(), info());
        let row = |package: &str, label: &str| AppRow {
            package: package.into(),
            label: label.into(),
            dir: format!("/data/app/{package}-1"),
            size: 10,
            installed: 0,
            updated: 0,
            system: false,
            disabled: false,
            icon: None,
        };
        let mut app = App::new(Screen::DataApps, W, H, PPD);
        app.set_apps(false, Ok(vec![row("com.alpha.one", "Alpha"), row("com.beta.two", "Second")]));
        tap(&mut app, &f, &i, Action::SearchApps);
        assert_eq!(app.screen(), Screen::Search);
        assert_eq!(app.state.search_scope, SearchScope::Apps);
        type_text(&mut app, &f, &i, "second");
        let frame = app.frame(&f, &i);
        let hits = &frame.hits;
        assert!(hits.iter().any(|h| h.action == Action::OpenDataApp(1)), "a matching name is listed");
        assert!(!hits.iter().any(|h| h.action == Action::OpenDataApp(0)), "the other is narrowed out");
        app.state.search = "com.alpha".into();
        app.refresh();
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|h| h.action == Action::OpenDataApp(0)), "a matching package is listed too");

        let module = |name: &str| ModuleRow {
            id: name.into(),
            name: name.into(),
            note: String::new(),
            about: String::new(),
            enabled: true,
            removing: false,
            pending: false,
            editable: true,
        };
        let mut app = App::new(Screen::Modules, W, H, PPD);
        app.set_modules(Ok(vec![module("alpha-mod"), module("beta-mod")]));
        app.state.modules_search = "beta".into();
        let frame = app.frame(&f, &i);
        let hits = &frame.hits;
        assert!(hits.iter().any(|h| h.action == Action::ModuleOpen(1)), "the matching module is listed");
        assert!(!hits.iter().any(|h| h.action == Action::ModuleOpen(0)), "the other is narrowed out");
    }

    #[test]
    fn return_opens_the_first_app_an_app_search_names() {
        let (f, i) = (fonts(), info());
        let rows = vec![
            AppRow { package: "com.alpha.one".into(), label: "Alpha".into(), dir: "/data/app/com.alpha.one-1".into(), size: 10, installed: 0, updated: 0, system: false, disabled: false, icon: None },
            AppRow { package: "com.beta.two".into(), label: "Second".into(), dir: "/data/app/com.beta.two-2".into(), size: 10, installed: 0, updated: 0, system: false, disabled: false, icon: None },
        ];
        let mut app = App::new(Screen::DataApps, W, H, PPD);
        app.set_apps(false, Ok(rows));
        tap(&mut app, &f, &i, Action::SearchApps);
        type_text(&mut app, &f, &i, "second");
        tap(&mut app, &f, &i, Action::Type(Cap::Enter));
        assert_eq!(app.screen(), Screen::AppInfo);
        assert_eq!(app.state.app_open.as_ref().map(|app| app.package.as_str()), Some("com.beta.two"));
    }

    #[test]
    fn the_home_search_looks_through_features_after_an_app_search() {
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.search_scope = SearchScope::Apps;
        app.act(Action::Open(Screen::Search), 0);
        assert_eq!(app.state.search_scope, SearchScope::Features);
    }

    #[test]
    fn the_application_page_has_top_pills_and_turns_in_screens() {
        let (f, i) = (fonts(), info());
        let row = |k: usize| AppRow {
            package: format!("com.example.app{k}"),
            label: format!("Application {k}"),
            dir: format!("/data/app/com.example.app{k}-1"),
            size: 1000,
            installed: 0,
            updated: 0,
            system: false,
            disabled: false,
            icon: None,
        };
        let mut app = App::new(Screen::DataApps, W, H, PPD);
        app.set_apps(false, Ok((0..40).map(row).collect()));
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|h| h.action == Action::SearchApps), "the search pill is on the page");
        assert!(frame.hits.iter().any(|h| h.action == Action::Open(Screen::SystemApps)), "the system-apps pill is on the page");
        assert!(frame.hits.iter().any(|h| h.action == Action::AppPage(1)), "more apps than a screen turn a page");
        let first: Vec<usize> = frame
            .hits
            .iter()
            .filter_map(|h| match h.action {
                Action::OpenDataApp(k) => Some(k),
                _ => None,
            })
            .collect();
        tap(&mut app, &f, &i, Action::AppPage(1));
        assert_eq!(app.state.app_page, 1);
        let frame = app.frame(&f, &i);
        let second: Vec<usize> = frame
            .hits
            .iter()
            .filter_map(|h| match h.action {
                Action::OpenDataApp(k) => Some(k),
                _ => None,
            })
            .collect();
        assert!(!second.is_empty(), "the next screen lists apps");
        assert_ne!(first, second, "the page shows another screen of them");
    }

    #[test]
    fn a_link_is_taken_from_the_file_the_computer_put_it_in() {
        let mut app = App::new(Screen::Fetch, W, H, PPD);
        app.fetch_link_from("\n  https://example.com/a.zip \nignored\n", 0);
        assert_eq!(app.state.fetch_url, "https://example.com/a.zip", "the first line holding something is the link");
        app.fetch_link_from(" \n\n", 0);
        assert_eq!(app.state.fetch_url, "https://example.com/a.zip", "a file holding no link leaves the field as it was");
    }

    #[test]
    fn holding_a_tile_opens_the_page_it_stands_for() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Control, W, H, PPD);
        let mut out = Canvas::new(W, H);
        app.compose(&mut out, &f, &i, "12:00", 0);
        let frame = app.frame(&f, &i);
        let (action, tile) = frame
            .hits
            .iter()
            .find_map(|h| match h.action {
                Action::Open(screen) if screen != Screen::Tiles => Some((screen, h.rect.centre())),
                _ => None,
            })
            .expect("a tile that opens a page");
        app.touch(Touch::Down(tile.0, tile.1), &f, 0);
        app.tick(600);
        assert_eq!(app.screen(), action, "a hold opens the page the tile stands for");
        app.touch(Touch::Up, &f, 700);
        assert_eq!(app.screen(), action, "letting go does not take the tile as well");
    }

    #[test]
    fn a_hold_on_a_toggle_tile_opens_its_page() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Control, W, H, PPD);
        app.state.wlan = Some(Wlan { power: Power::On, ..Default::default() });
        let mut out = Canvas::new(W, H);
        app.compose(&mut out, &f, &i, "12:00", 0);
        let frame = app.frame(&f, &i);
        let wlan = frame
            .hits
            .iter()
            .find(|h| h.action == Action::Toggle(Switch::Wlan))
            .expect("the WLAN tile")
            .rect
            .centre();
        app.touch(Touch::Down(wlan.0, wlan.1), &f, 0);
        app.tick(600);
        assert_eq!(app.screen(), Screen::Wlan, "a held toggle opens its page, it does not switch");
        assert!(app.state.wlan.as_ref().is_some_and(|w| w.power == Power::On), "the hold leaves the switch alone");
    }

    #[test]
    fn the_ksu_page_takes_a_channel() {
        let mut app = App::new(Screen::KernelSu, W, H, PPD);
        app.act(Action::PickKernelSuChannel(2), 0);
        assert_eq!(app.state.kernel_su_channel, 2, "the page keeps the channel chosen");
        app.act(Action::PickKernelSuChannel(3), 0);
        assert_eq!(app.state.kernel_su_channel, 3, "FinaSU is the fourth channel");
        app.act(Action::PickKernelSuChannel(9), 0);
        assert_eq!(app.state.kernel_su_channel, 3, "a channel that is not there is left alone");
    }

    #[test]
    fn the_recording_tile_starts_and_stops_the_take() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Control, W, H, PPD);
        tap(&mut app, &f, &i, Action::RecordToggle);
        let started = app.act(Action::RecordToggle, 0);
        assert!(started.iter().any(|e| matches!(e, Effect::RecordStart | Effect::RecordStop)), "the tile answers with the take");
    }

    #[test]
    fn the_pencil_opens_the_page_that_chooses_the_tiles() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Control, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::Tiles));
        assert_eq!(app.screen(), Screen::Tiles, "the pencil opens the tile chooser");
    }

    #[test]
    fn a_prompt_is_a_capsule_at_the_top() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        app.say("已卸载", 0);
        let mut out = Canvas::new(W, H);
        app.compose(&mut out, &f, &i, "12:00", 0);
        let t = app.theme();
        let m = &t.m;
        let px = |c: &Canvas, x: usize, y: usize| c.data[(y * W as usize + x) * 4..(y * W as usize + x) * 4 + 3].to_vec();
        let top = px(&out, W as usize / 2, (m.status_cy + m.dp(28.0) + m.dp(10.0)) as usize);
        assert!(top.iter().all(|&c| c < 60), "the prompt is the dark card at the top: {top:?}");
        let row = (m.status_cy + m.dp(28.0) + m.dp(10.0)) as usize;
        for x in [(m.margin + m.dp(6.0)) as usize, (m.w as f32 - m.margin - m.dp(6.0)) as usize] {
            let edge = px(&out, x, row);
            assert!(edge.iter().all(|&c| c < 60), "it goes across the screen: {edge:?}");
        }
        let bottom = px(&out, W as usize / 2, (m.h as f32 - m.dp(100.0)) as usize);
        assert!(bottom.iter().any(|&c| c > 150), "the bottom is the page, not the prompt: {bottom:?}");
    }

    #[test]
    fn the_recording_pill_pauses_drags_and_stops_the_take() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let mut out = Canvas::new(W, H);
        app.record_started("a.avi".into(), "spec".into(), 0);
        app.compose(&mut out, &f, &i, "12:00", 0);
        let (body, dot, _) = app.record_hits.expect("the pill is drawn over the page");
        let dot = dot.centre();
        app.touch(Touch::Down(dot.0, dot.1), &f, 100);
        let fx = app.touch(Touch::Up, &f, 120);
        assert!(app.state.record.paused, "the dot pauses the take");
        assert!(fx.iter().any(|e| matches!(e, Effect::RecordPause(true))), "and the recorder is told");
        let before = app.record_pill.expect("a place");
        let body = body.centre();
        app.touch(Touch::Down(body.0, body.1), &f, 200);
        app.touch(Touch::Move(body.0 + 60.0, body.1 + 80.0), &f, 220);
        app.touch(Touch::Up, &f, 240);
        let after = app.record_pill.expect("a place");
        assert!(after.0 > before.0 && after.1 > before.1, "the pill follows the finger");
        app.compose(&mut out, &f, &i, "12:00", 260);
        let (_, _, stop) = app.record_hits.expect("the pill is drawn again");
        let stop = stop.centre();
        app.touch(Touch::Down(stop.0, stop.1), &f, 300);
        let fx = app.touch(Touch::Up, &f, 320);
        assert!(fx.iter().any(|e| matches!(e, Effect::RecordStop)), "the square ends the take");
    }

    #[test]
    fn the_recording_pill_works_while_a_home_popup_is_open() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let mut out = Canvas::new(W, H);
        app.record_started("a.avi".into(), "spec".into(), 0);
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        app.compose(&mut out, &f, &i, "12:00", 0);
        let (_, dot, _) = app.record_hits.expect("the pill is drawn over the pop-up");
        let dot = dot.centre();
        app.touch(Touch::Down(dot.0, dot.1), &f, 100);
        let fx = app.touch(Touch::Up, &f, 120);
        assert!(app.state.record.paused, "the dot pauses the take");
        assert!(fx.iter().any(|e| matches!(e, Effect::RecordPause(true))), "the recorder is told");
        assert!(app.state.home_group.is_some(), "the pop-up stays open");
        let before = app.record_pill.expect("a place");
        let (body, _, _) = app.record_hits.expect("the pill is still there");
        let body = body.centre();
        app.touch(Touch::Down(body.0, body.1), &f, 200);
        app.touch(Touch::Move(body.0 + 60.0, body.1 + 80.0), &f, 220);
        app.touch(Touch::Up, &f, 240);
        let after = app.record_pill.expect("a place");
        assert!(after.0 > before.0 && after.1 > before.1, "the pill still follows the finger");
        app.act(Action::HomeGroupClose, 0);
        app.compose(&mut out, &f, &i, "12:00", 260);
        let (_, _, stop) = app.record_hits.expect("the pill is drawn after the pop-up");
        let stop = stop.centre();
        app.touch(Touch::Down(stop.0, stop.1), &f, 300);
        let fx = app.touch(Touch::Up, &f, 320);
        assert!(fx.iter().any(|e| matches!(e, Effect::RecordStop)), "the square ends the take");
    }

    #[test]
    fn a_recording_frame_leaves_the_pill_out_and_the_panel_puts_it_back() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let mut out = Canvas::new(W, H);
        app.record_started("a.avi".into(), "spec".into(), 0);
        app.compose_for_recording(&mut out, &f, &i, "12:00", 0);
        assert!(app.record_hits.is_none(), "the saved frame has no pill to touch");
        app.paint_record_pill(&mut out, &f);
        let (body, _, _) = app.record_hits.expect("the panel gets the pill after the frame is recorded");
        let t = app.theme();
        assert_eq!(body.y, t.m.status_cy + t.m.dp(14.0), "and it is in its usual place");
    }

    #[test]
    fn the_recording_pill_lies_at_the_top_under_the_camera() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.record_started("a.avi".into(), "spec".into(), 0);
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        let (body, _, _) = app.record_hits.expect("the pill is drawn");
        let t = app.theme();
        let m = &t.m;
        assert_eq!(body.y, m.status_cy + m.dp(14.0), "the pill sits at the top, under the status bar");
        assert!(body.y + body.h <= crate::widgets::bar_bottom(&t), "and above the page below");
        assert_eq!((body.w, body.h), (m.dp(100.0), m.dp(27.0)), "small, as the glass build's is");
    }

    #[test]
    fn the_record_page_starts_and_stops_a_take() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Record, W, H, PPD);
        assert!(app.frame(&f, &i).hits.iter().any(|h| h.action == Action::Confirm(Confirm::Record)), "the slide is on the page");
        assert_eq!(app.confirmed(Confirm::Record, 0), vec![Effect::RecordStart], "the slide starts a take");
        app.record_started("Screenrecord_x.avi".into(), "600x1300 q75 30fps".into(), 0);
        assert!(app.state.record.on);
        let scale = app.state.record.scale;
        tap(&mut app, &f, &i, Action::RecordSetting(RecordSetting::Scale));
        assert_eq!(app.state.record.scale, scale, "a take under way keeps its settings");
        assert_eq!(app.confirmed(Confirm::Record, 0), vec![Effect::RecordStop]);
        app.record_stopped("Screenrecord_x.avi".into(), 3, 0);
        assert!(!app.state.record.on);
        tap(&mut app, &f, &i, Action::RecordSetting(RecordSetting::Quality));
        assert_ne!(app.state.record.quality, 1, "settings step once no take runs");
        app.record_started("a.avi".into(), "spec".into(), 10_000);
        assert!(app.record_tick(13_400));
        assert_eq!(app.state.record.elapsed, "00:03", "the take's length counts up");
    }

    #[test]
    fn the_usb_page_opens_the_drive_as_the_otg_page_and_back_returns() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Usb, W, H, PPD);
        app.state.usb_drive = Some(UsbDrive::Shown);
        app.state.files = Folder::new("/data/media/0/Download");
        assert_eq!(tap(&mut app, &f, &i, Action::OpenUsbFiles), vec![Effect::ReadDir("/mnt/usb".into())]);
        assert_eq!(app.screen(), Screen::FilesOtg, "the drive opens as the OTG page");
        assert_eq!(app.state.files.path, "/mnt/usb");
        app.act(Action::Back, 0);
        assert_eq!(app.screen(), Screen::Usb);
        assert_eq!(app.state.files.path, "/data/media/0/Download", "the file manager gets its own folder back");
    }

    #[test]
    fn the_image_backup_page_lists_writes_back_and_deletes_images() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::ImageBackup, W, H, PPD);
        app.state.partitions = Some(Ok(vec![PartRow { name: "boot_a".into(), size: 4096, filesystem: None }]));
        app.set_images(Ok(vec![ImageCopy { partition: "boot_a".into(), path: "/data/media/0/Skyward/partitions/boot_a.img".into(), bytes: 4096 }]));
        assert_eq!(
            tap(&mut app, &f, &i, Action::ExportPartition(0)),
            vec![Effect::ExportPartition("boot_a".into())],
            "a partition is copied out as an image"
        );
        app.act(Action::Back, 0);
        tap(&mut app, &f, &i, Action::PickImage(0));
        assert_eq!(app.state.image_pick, Some(0));
        assert_eq!(
            tap(&mut app, &f, &i, Action::RestoreImage),
            vec![Effect::RestoreImage { image: "/data/media/0/Skyward/partitions/boot_a.img".into(), partition: "boot_a".into() }],
            "the image goes back into the partition it is named for"
        );
        assert_eq!(
            tap(&mut app, &f, &i, Action::DeleteImage),
            vec![Effect::DeleteImage { path: "/data/media/0/Skyward/partitions/boot_a.img".into() }]
        );
    }

    #[test]
    fn the_app_pages_list_what_is_installed_and_work_on_one() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::DataApps, W, H, PPD);
        let row = |package: &str, dir: &str, size: u64, disabled: bool| AppRow { package: package.into(), label: package.into(), dir: dir.into(), size, installed: 0, updated: 0, system: false, disabled, icon: None };
        app.set_apps(false, Ok(vec![row("com.example.one", "/data/app/com.example.one-1", 1000, false), row("com.example.two", "/data/app/com.example.two-2", 2000, true)]));
        tap(&mut app, &f, &i, Action::OpenDataApp(1));
        assert_eq!(app.screen(), Screen::AppInfo);
        assert_eq!(app.state.app_open.as_ref().expect("one app is open").package, "com.example.two");
        // The page names its package, its room and when it last changed,
        // and a slide takes it away.
        let page = app.frame(&f, &i);
        assert!(page.hits.iter().any(|h| h.action == Action::Confirm(Confirm::AppRemove)), "a slide takes it away");
        // A slide to uninstall, not a touch: the application is not taken by a tap.
        assert!(tap(&mut app, &f, &i, Action::Confirm(Confirm::AppRemove)).is_empty(), "the slide is not done by a tap");
        assert_eq!(
            app.confirmed(Confirm::AppRemove, 0),
            vec![Effect::RemoveApp { dir: "/data/app/com.example.two-2".into(), package: "com.example.two".into() }],
            "sliding takes the application away"
        );
        app.app_removed(Ok(()), 0);
        assert_eq!(app.screen(), Screen::AppInfo);
        assert_eq!(
            app.state
                .data_apps
                .as_ref()
                .expect("the list is kept")
                .as_ref()
                .expect("the list was read")
                .iter()
                .map(|app| app.package.as_str())
                .collect::<Vec<_>>(),
            ["com.example.one"],
            "the removed app leaves the list at once"
        );
        // A system application has no slide, and says why.
        app.act(Action::Back, 0);
        app.act(Action::Open(Screen::SystemApps), 0);
        // Entering the page asks the runtime to read the system's apps.
        app.set_apps(true, Ok(vec![AppRow { package: "com.android.settings".into(), label: "Settings".into(), dir: "/system/app/Settings".into(), size: 3000, installed: 0, updated: 0, system: true, disabled: false, icon: None }]));
        tap(&mut app, &f, &i, Action::OpenSystemApp(0));
        assert_eq!(app.screen(), Screen::AppInfo);
        let page = app.frame(&f, &i);
        assert!(!page.hits.iter().any(|h| h.action == Action::Confirm(Confirm::AppRemove)), "a system app is not slid away");
        assert!(app.confirmed(Confirm::AppRemove, 0).is_empty(), "nothing is removed");
        assert!(app.toast.as_ref().is_some_and(|(text, _)| text.contains("系统应用")), "the page says a system app cannot go this way");
    }

    #[test]
    fn the_download_page_starts_a_fetch_and_shows_its_progress() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Fetch, W, H, PPD);
        app.state.fetch_url = "https://example.com/file.zip".into();
        assert_eq!(
            tap(&mut app, &f, &i, Action::FetchStart),
            vec![Effect::FetchUrl("https://example.com/file.zip".into())],
            "the address typed is the one fetched"
        );
        app.fetch_started();
        app.fetch_progress(100, Some(200));
        assert_eq!(app.state.fetch, Fetch::Running { done: 100, total: Some(200) });
        app.fetch_ended(Ok(("/data/media/0/Download/file.zip".into(), 200)));
        assert!(matches!(app.state.fetch, Fetch::Done { .. }), "the download ends with its path");
        app.fetch_started();
        assert_eq!(tap(&mut app, &f, &i, Action::FetchStop), vec![Effect::StopFetch], "a download under way can be stopped");
        app.fetch_stopped();
    }

    #[test]
    fn the_transfer_page_starts_and_stops_the_service() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Serve, W, H, PPD);
        assert_eq!(
            tap(&mut app, &f, &i, Action::ServeToggle),
            vec![Effect::ServeFiles { on: true, root: "/data/media/0".into() }],
            "the folder offered first is internal storage"
        );
        app.serve_started("/data/media/0".into(), "http://192.168.1.5:8080".into());
        assert!(matches!(app.state.serve, Serving::Running { .. }));
        assert_eq!(
            tap(&mut app, &f, &i, Action::ServeToggle),
            vec![Effect::ServeFiles { on: false, root: String::new() }],
            "turned off, the server goes"
        );
        app.serve_stopped();
        assert_eq!(app.state.serve, Serving::Off);
    }

    #[test]
    fn an_accent_colour_is_chosen_and_reselecting_the_theme_restores_its_own() {
        use crate::color::Rgba;
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Theme, W, H, PPD);
        let own = app.theme().pal.accent;
        let kind = app.state.theme;
        tap(&mut app, &f, &i, Action::Accent(Some((102, 156, 255))));
        assert_eq!(app.state.accent, Some((102, 156, 255)));
        assert_eq!(
            app.theme().pal.accent,
            Rgba::rgb(102, 156, 255),
            "the theme takes the colour"
        );
        assert_eq!(
            app.settings().accent,
            Some([102, 156, 255]),
            "and the settings keep it"
        );
        tap(&mut app, &f, &i, Action::PickTheme(kind));
        assert_eq!(
            app.state.accent, None,
            "choosing the theme again restores its own accent"
        );
        assert_eq!(app.theme().pal.accent, own);
        assert_eq!(app.settings().accent, None);
    }

    #[test]
    fn the_theme_follows_the_system_and_the_hour() {
        use crate::theme::ThemeKind;
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.night_theme = true;
        app.state.follow_system_zone = true;
        app.state.system_zone = Some(crate::app::SystemZone::named("UTC").unwrap());
        for (hour, kind) in [
            (6, ThemeKind::Obsidian),
            (7, ThemeKind::Dawn),
            (18, ThemeKind::Dawn),
            (19, ThemeKind::Obsidian),
        ] {
            app.state.now = hour * 3600;
            assert_eq!(app.resolved_theme(), kind, "at {hour}:00 UTC");
            assert_eq!(app.theme().dark, kind.dark());
        }
        app.state.night_theme = false;
        app.state.follow_system_theme = true;
        app.set_system_dark(Some(true));
        assert_eq!(app.resolved_theme(), ThemeKind::Obsidian);
        app.set_system_dark(Some(false));
        assert_eq!(app.resolved_theme(), ThemeKind::Dawn);
        app.set_system_dark(None);
        assert_eq!(
            app.resolved_theme(),
            ThemeKind::Dawn,
            "unknown dark mode falls back to Dawn"
        );
    }

    #[test]
    fn the_theme_page_switches_follow_the_system_and_the_night() {
        let mut app = App::new(Screen::Theme, W, H, PPD);
        app.act(Action::Toggle(Switch::FollowSystemTheme), 0);
        assert!(app.state.follow_system_theme);
        app.act(Action::Toggle(Switch::NightTheme), 0);
        assert!(app.state.night_theme);
        app.act(Action::Toggle(Switch::FollowSystemTheme), 0);
        assert!(!app.state.follow_system_theme);
    }

    #[test]
    fn a_layout_written_out_reads_back_the_tiles_and_their_colours() {
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.tiles = vec!["wlan".into(), "shot".into()];
        app.state.tile_colors = vec!["wlan:3".into()];
        app.state.home_sections = default_sections();
        let text = app.layout_text();
        let mut other = App::new(Screen::Home, W, H, PPD);
        assert!(other.apply_layout(&text));
        assert_eq!(other.state.tiles, ["wlan", "shot"]);
        assert_eq!(other.state.tile_colors, ["wlan:3"]);
        assert_eq!(other.state.home_sections, default_sections(), "the home page's sections come back too");
        assert!(!other.apply_layout("tile=not-a-tile"), "a file naming no tile the pages offer changes nothing");
    }


}
