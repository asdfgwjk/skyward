//! The home page's sections: which entries it holds, and in what order.
//! Every entry names a page; a section is a name and the entries under it.

use crate::color::Rgba;
use crate::icons::Icon;

/// One entry the home page may hold. The short names are what the settings
/// file keeps; they must not change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Entry {
    Install,
    Backup,
    Restore,
    Mount,
    Decrypt,
    Files,
    Modules,
    Partitions,
    Usb,
    Logs,
    DataApps,
    ImageBackup,
    Tasks,
    Serve,
    Fetch,
    Browser,
    Update,
    Avb,
    Root,
    Advanced,
    Settings,
    Reboot,
    Wipe,
    SkywardUpdate,
}

impl Entry {
    pub fn id(self) -> &'static str {
        match self {
            Entry::Install => "install",
            Entry::Backup => "backup",
            Entry::Restore => "restore",
            Entry::Mount => "mount",
            Entry::Decrypt => "decrypt",
            Entry::Files => "files",
            Entry::Modules => "modules",
            Entry::Partitions => "partitions",
            Entry::Usb => "usb",
            Entry::Logs => "logs",
            Entry::Serve => "serve",
            Entry::DataApps => "apps",
            Entry::ImageBackup => "images",
            Entry::Tasks => "tasks",
            Entry::Fetch => "fetch",
            Entry::Browser => "browser",
            Entry::Update => "update",
            Entry::Avb => "avb",
            Entry::Root => "root",
            Entry::Advanced => "advanced",
            Entry::Settings => "settings",
            Entry::Reboot => "reboot",
            Entry::Wipe => "wipe",
            Entry::SkywardUpdate => "skyward_update",
        }
    }

    pub fn from_id(id: &str) -> Option<Entry> {
        Some(match id {
            "install" => Entry::Install,
            "backup" => Entry::Backup,
            "restore" => Entry::Restore,
            "mount" => Entry::Mount,
            "decrypt" => Entry::Decrypt,
            "files" => Entry::Files,
            "modules" => Entry::Modules,
            "partitions" => Entry::Partitions,
            "usb" => Entry::Usb,
            "logs" => Entry::Logs,
            "serve" => Entry::Serve,
            "apps" => Entry::DataApps,
            "images" => Entry::ImageBackup,
            "tasks" => Entry::Tasks,
            "fetch" => Entry::Fetch,
            "browser" => Entry::Browser,
            "update" => Entry::Update,
            "avb" => Entry::Avb,
            "root" => Entry::Root,
            "advanced" => Entry::Advanced,
            "settings" => Entry::Settings,
            "reboot" => Entry::Reboot,
            "wipe" => Entry::Wipe,
            "skyward_update" => Entry::SkywardUpdate,
            _ => return None,
        })
    }

    /// The page the entry opens.
    pub fn screen(self) -> crate::app::Screen {
        use crate::app::Screen;
        match self {
            Entry::Install => Screen::Install,
            Entry::Backup => Screen::Backup,
            Entry::Restore => Screen::Restore,
            Entry::Mount => Screen::Mount,
            Entry::Decrypt => Screen::Decrypt,
            Entry::Files => Screen::Files,
            Entry::Modules => Screen::Modules,
            Entry::Partitions => Screen::Partitions,
            Entry::Usb => Screen::Usb,
            Entry::Logs => Screen::Logs,
            Entry::Serve => Screen::Serve,
            Entry::DataApps => Screen::DataApps,
            Entry::ImageBackup => Screen::ImageBackup,
            Entry::Tasks => Screen::Tasks,
            Entry::Fetch => Screen::Fetch,
            Entry::Browser => Screen::BrowserPage,
            Entry::Update => Screen::Update,
            Entry::Avb => Screen::Avb,
            Entry::Root => Screen::Root,
            Entry::Advanced => Screen::Advanced,
            Entry::Settings => Screen::Settings,
            Entry::Reboot => Screen::Reboot,
            Entry::Wipe => Screen::Wipe,
            Entry::SkywardUpdate => Screen::SkywardUpdate,
        }
    }

    pub fn action(self) -> crate::app::Action {
        crate::app::Action::Open(self.screen())
    }

    pub fn name(self, l: crate::lang::Lang) -> &'static str {
        use crate::texts;
        match self {
            Entry::Install => l.pick(texts::page::INSTALL),
            Entry::Backup => l.pick(texts::page::BACKUP),
            Entry::Restore => l.pick(texts::page::RESTORE),
            Entry::Mount => l.pick(texts::page::MOUNT),
            Entry::Decrypt => l.pick(texts::page::DECRYPT),
            Entry::Files => l.pick(texts::page::FILES),
            Entry::Modules => l.among("模块管理", "模組管理", "Modules"),
            Entry::Partitions => l.pick(texts::page::PARTITION_MANAGEMENT),
            Entry::Usb => l.pick(texts::page::USB_MANAGEMENT),
            Entry::Logs => l.pick(texts::page::LOGS),
            Entry::Serve => l.among("无线传输", "無線傳輸", "Wireless transfer"),
            Entry::Fetch => l.among("网络下载", "網路下載", "Download"),
            Entry::Browser => l.among("浏览器", "瀏覽器", "Browser"),
            Entry::DataApps => l.among("应用管理", "應用管理", "Applications"),
            Entry::ImageBackup => l.among("镜像备份", "映像備份", "Image backup"),
            Entry::Tasks => l.among("任务", "任務", "Tasks"),
            Entry::Update => l.pick(texts::page::UPDATE),
            Entry::Avb => l.pick(texts::page::AVB),
            Entry::Root => l.pick(texts::page::ROOT_MANAGER),
            Entry::Advanced => l.pick(texts::page::ADVANCED),
            Entry::Settings => l.pick(texts::page::SETTINGS),
            Entry::Reboot => l.pick(texts::page::REBOOT),
            Entry::Wipe => l.pick(texts::page::WIPE),
            Entry::SkywardUpdate => l.pick(texts::page::SKYWARD_UPDATE),
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Entry::Install => Icon::Install,
            Entry::Backup => Icon::Backup,
            Entry::Restore => Icon::Restore,
            Entry::Mount => Icon::Mount,
            Entry::Decrypt => Icon::Lock,
            Entry::Files => Icon::Folder,
            Entry::Modules => Icon::Layers,
            Entry::Partitions => Icon::Mount,
            Entry::Usb => Icon::UsbDrive,
            Entry::Logs => Icon::Log,
            Entry::Serve => Icon::Globe,
            Entry::Fetch => Icon::Install,
            Entry::Browser => Icon::Globe,
            Entry::DataApps => Icon::Layers,
            Entry::ImageBackup => Icon::Backup,
            Entry::Tasks => Icon::Clock,
            Entry::Update => Icon::Install,
            Entry::Avb => Icon::Shield,
            Entry::Root => Icon::Shield,
            Entry::Advanced => Icon::More,
            Entry::Settings => Icon::Gear,
            Entry::Reboot => Icon::Power,
            Entry::Wipe => Icon::Wipe,
            Entry::SkywardUpdate => Icon::Install,
        }
    }

    pub fn color(self) -> Rgba {
        match self {
            Entry::Install | Entry::Update | Entry::SkywardUpdate => GREEN,
            Entry::Backup | Entry::Files | Entry::Decrypt => BLUE,
            Entry::Restore | Entry::Modules => PURPLE,
            Entry::Mount | Entry::Logs | Entry::Advanced => SLATE,
            Entry::Partitions | Entry::Wipe => RED,
            Entry::Usb | Entry::Serve => SLATE,
            Entry::DataApps => BLUE,
            Entry::ImageBackup => BLUE,
            Entry::Tasks => GREEN,
            Entry::Fetch | Entry::Browser => BLUE,
            Entry::Avb | Entry::Root => GREEN,
            Entry::Settings => SLATE,
            Entry::Reboot => ORANGE,
        }
    }
}

const BLUE: Rgba = Rgba::rgb(0x34, 0x82, 0xff);
const GREEN: Rgba = Rgba::rgb(0x1d, 0xcd, 0x3a);
const PURPLE: Rgba = Rgba::rgb(0x77, 0x67, 0xf9);
const SLATE: Rgba = Rgba::rgb(0x8c, 0x9d, 0xb0);
const ORANGE: Rgba = Rgba::rgb(0xff, 0x69, 0x00);
const RED: Rgba = Rgba::rgb(0xfa, 0x38, 0x2e);

/// A section of the home page: a name and the entries under it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Section {
    pub name: String,
    pub entries: Vec<Entry>,
}

impl Section {
    fn of(name: &str, entries: &[Entry]) -> Section {
        Section { name: name.to_string(), entries: entries.to_vec() }
    }
}

/// The home groups that open a pop-up: the fixed quick actions, and the
/// arranged sections by their place in the home order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HomeGroupId {
    Fixed,
    Section(usize),
    /// Every tool the home page does not draw itself.
    More,
}

/// The fixed quick actions that sit below the four tiles on the home page.
pub fn fixed_actions() -> [Entry; 5] {
    [Entry::Mount, Entry::Decrypt, Entry::Advanced, Entry::Settings, Entry::Wipe]
}

/// The sections a home page starts with, before it is arranged. Their names
/// are the keys the pages read, so a language chosen later still writes
/// them.
pub fn default_sections() -> Vec<Section> {
    vec![
        Section::of("@install", &[Entry::Install, Entry::Backup, Entry::Restore, Entry::Mount, Entry::Decrypt]),
        Section::of("@tools", &[Entry::Tasks, Entry::Files, Entry::Partitions, Entry::Usb, Entry::Logs, Entry::Serve, Entry::Fetch, Entry::Browser, Entry::DataApps]),
        Section::of("@system", &[Entry::Update, Entry::Avb, Entry::Root, Entry::Advanced]),
        Section::of("@settings", &[Entry::Settings, Entry::Reboot, Entry::Wipe, Entry::SkywardUpdate]),
    ]
}

/// What a section is called: the pages' own word for one of the sections
/// every home page starts with, or the name the user gave it.
pub fn section_name(l: crate::lang::Lang, name: &str) -> &str {
    match name {
        "@install" => l.among("刷机与备份", "刷機與備份", "Install and backup"),
        "@tools" => l.among("工具", "工具", "Tools"),
        "@system" => l.among("系统", "系統", "System"),
        "@settings" => l.among("设置", "設定", "Settings"),
        "" => l.among("更多", "更多", "More"),
        _ => name,
    }
}

/// Put every entry the sections name once and only once, in the order they
/// are first named: an entry the settings name twice, or name and no longer
/// knows, does not take a place. Entries the sections leave out are left out
/// of the home page too, as the user arranged.
pub fn normalize(sections: &mut Vec<Section>) {
    let mut seen = std::collections::BTreeSet::new();
    for section in sections.iter_mut() {
        section.entries.retain(|entry| seen.insert(*entry));
    }
    sections.retain(|section| !section.entries.is_empty() || !section.name.is_empty());
}

/// Every entry named, in the order the sections show them.
pub fn flattened(sections: &[Section]) -> Vec<Entry> {
    sections.iter().flat_map(|section| section.entries.iter().copied()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;
    use crate::app::{Action, App, Cap, Drag, Effect, Field, Screen, Shrink, Touch};
    use crate::canvas::Canvas;

    fn bottom_swipe(app: &mut App, f: &crate::font::Fonts, now: u64) {
        let y = H as f32 - app.theme().m.dp(12.0);
        app.touch(Touch::Down(W as f32 / 2.0, y), f, now);
        app.touch(Touch::Move(W as f32 / 2.0, y - app.theme().m.dp(80.0)), f, now + 16);
        app.touch(Touch::Up, f, now + 16);
    }

    #[test]
    fn home_groups_open_as_a_popup_and_pick_an_entry() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().all(|h| h.action != Action::Open(Screen::Root)), "a home group starts closed");
        assert!(frame.hits.iter().any(|h| h.action == Action::HomeGroup(HomeGroupId::More)), "the more-tools tile is on the page");
        app.act(Action::HomeGroup(HomeGroupId::More), 0);
        let frame = app.frame(&f, &i);
        let menu = frame.menu.as_ref().expect("the group opens as a pop-up");
        assert!(menu.hits.iter().any(|h| h.action == Action::HomeGroupPick(Entry::Root)), "the pop-up lists the entries the home page does not draw itself");
        let mut out = crate::canvas::Canvas::new(W, H);
        app.compose(&mut out, &f, &i, "12:00", 0);
        tap(&mut app, &f, &i, Action::HomeGroupPick(Entry::Root));
        assert_eq!(app.screen(), Screen::Root);
        assert!(app.state.home_group.is_some(), "picking an entry keeps the group open");
        app.act(Action::Back, 0);
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.state.home_group.is_some(), "coming back from the page keeps the pop-up open");
        assert!(app.frame(&f, &i).menu.is_some());
        app.act(Action::Back, 0);
        assert_eq!(app.screen(), Screen::Home, "Back closes the pop-up, not the home page");
        assert!(app.state.home_group.is_none());
        assert!(app.frame(&f, &i).menu.is_none());
    }

    #[test]
    fn a_fold_asks_for_a_frame_on_every_tick() {
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.shrink = Some(Shrink {
            page: Canvas::new(W, H),
            target: crate::geom::Rect::new(0.0, 0.0, 30.0, 30.0),
            icon: None,
            start: 0,
            lifted: 0.0,
        });
        app.take_dirty();
        app.tick(1);
        assert!(app.take_dirty(), "the fold drives its own frames, even with nothing else changing");
    }

    #[test]
    fn a_page_backs_to_its_home_popup_and_keeps_its_task() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let mut out = crate::canvas::Canvas::new(W, H);
        app.compose(&mut out, &f, &i, "12:00", 0);
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        tap(&mut app, &f, &i, Action::HomeGroupPick(Entry::Root));
        assert_eq!((app.screen(), app.state.home_group.is_some()), (Screen::Root, true));
        assert!(app.home_return.is_some(), "the tile the page came from is remembered");
        app.compose(&mut out, &f, &i, "12:00", 1000);
        app.act(Action::Back, 1000);
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.turn.is_none(), "the card does not slide back");
        assert!(app.shrink.is_none(), "the card closes rather than folding into its tile");
        assert!(app.frame(&f, &i).menu.is_some(), "the pop-up is open under the card");
        assert_eq!(app.state.recents.first().map(|recent| recent.screen), Some(Screen::Root), "the page stays as a background task");
        app.act(Action::Back, 1800);
        assert!(app.state.home_group.is_none());
        assert!(app.frame(&f, &i).menu.is_none());
    }

    #[test]
    fn the_browser_tile_opens_the_browser_from_the_popup() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let mut out = crate::canvas::Canvas::new(W, H);
        app.act(Action::HomeGroup(HomeGroupId::Section(1)), 0);
        app.compose(&mut out, &f, &i, "12:00", 0);
        let effects = tap(&mut app, &f, &i, Action::HomeGroupPick(Entry::Browser));
        assert!(matches!(effects.as_slice(), [Effect::StartBrowser]), "{effects:?}");
        assert_eq!(app.screen(), Screen::BrowserPage, "the browser is a page of its own");
        assert!(app.state.home_group.is_some(), "the pop-up stays where the browser will return to");
    }

    #[test]
    fn an_edge_swipe_backs_a_page_to_its_home_popup_and_keeps_its_task() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let mut out = crate::canvas::Canvas::new(W, H);
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        app.compose(&mut out, &f, &i, "12:00", 0);
        tap(&mut app, &f, &i, Action::HomeGroupPick(Entry::Root));
        app.compose(&mut out, &f, &i, "12:00", 1000);
        let y = H as f32 / 2.0;
        app.touch(Touch::Down(10.0, y), &f, 1000);
        app.touch(Touch::Move(80.0, y), &f, 1008);
        app.touch(Touch::Move(320.0, y), &f, 1016);
        app.touch(Touch::Up, &f, 1024);
        assert_eq!(app.screen(), Screen::Home, "the edge swipe leaves the card");
        assert!(app.shrink.is_none(), "the card closes rather than folding into its tile");
        assert!(app.state.home_group.is_some(), "the pop-up stays open");
        assert!(app.frame(&f, &i).menu.is_some());
        assert_eq!(app.state.recents.first().map(|recent| recent.screen), Some(Screen::Root), "the page stays as a background task");
    }

    #[test]
    fn touching_beside_the_home_popup_does_not_close_it() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        assert!(app.frame(&f, &i).menu.is_some());
        for (x, y) in [(5.0, 5.0), (W as f32 / 2.0, 5.0)] {
            app.touch(Touch::Down(x, y), &f, 0);
            app.touch(Touch::Up, &f, 0);
            assert!(app.frame(&f, &i).menu.is_some(), "a touch beside the card leaves it open");
            assert!(app.state.home_group.is_some());
        }
        app.act(Action::Back, 0);
        assert!(app.state.home_group.is_none());
        assert!(app.frame(&f, &i).menu.is_none());
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        tap(&mut app, &f, &i, Action::HomeGroupClose);
        assert!(app.state.home_group.is_none(), "the close button still puts it away");
        assert!(app.frame(&f, &i).menu.is_none());
    }

    #[test]
    fn an_edge_swipe_puts_the_home_popup_away() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        assert!(app.frame(&f, &i).menu.is_some());
        app.touch(Touch::Down(10.0, 1600.0), &f, 0);
        app.touch(Touch::Move(80.0, 1600.0), &f, 8);
        app.touch(Touch::Up, &f, 16);
        assert!(app.state.home_group.is_some(), "a short swipe leaves the card where it is");
        app.touch(Touch::Down(10.0, 1600.0), &f, 24);
        app.touch(Touch::Move(80.0, 1600.0), &f, 32);
        app.touch(Touch::Move(320.0, 1600.0), &f, 40);
        app.touch(Touch::Up, &f, 48);
        assert!(app.state.home_group.is_none(), "the edge swipe puts the pop-up away");
        assert!(app.frame(&f, &i).menu.is_none());
        assert_eq!(app.screen(), Screen::Home);
    }

    #[test]
    fn the_back_cue_is_drawn_over_the_home_popup() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        assert!(app.frame(&f, &i).menu.is_some());
        app.touch(Touch::Down(10.0, 1600.0), &f, 0);
        app.touch(Touch::Move(80.0, 1600.0), &f, 8);
        app.touch(Touch::Move(600.0, 1600.0), &f, 16);
        let (cy, armed) = match &app.drag {
            Drag::Edge { cy, armed, .. } => (*cy, *armed),
            _ => panic!("expected an edge swipe"),
        };
        assert!(armed, "the gesture is far enough to show its cue");
        let t = app.theme();
        assert!(t.pal.popup.r > 200, "the card this test covers is light");
        let mut out = Canvas::new(W, H);
        app.compose(&mut out, &f, &i, "12:00", 16);
        assert!(grey_at(&out, 80.0, cy) < 120, "the cue is painted above the pop-up card");
    }

    #[test]
    fn the_control_center_keeps_the_home_popup_under_it() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        assert!(app.frame(&f, &i).menu.is_some());
        app.open_over(Screen::Control);
        app.reveal_control(0.0);
        assert!(app.state.home_group.is_some(), "the pop-up stays under the sheet");
        app.close_over();
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.frame(&f, &i).menu.is_some(), "the pop-up is back when the sheet goes");
    }

    #[test]
    fn the_fixed_quick_actions_open_as_a_popup() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let frame = app.frame(&f, &i);
        for screen in [Screen::Mount, Screen::Decrypt, Screen::Advanced, Screen::Settings, Screen::Wipe] {
            assert!(
                frame.hits.iter().any(|h| h.action == Action::Open(screen)),
                "the quick action is on the page itself"
            );
        }
        assert!(
            frame.hits.iter().any(|h| h.action == Action::HomeGroup(HomeGroupId::More)),
            "the rest opens from the more-tools tile"
        );
        assert!(
            frame.hits.iter().any(|h| h.action == Action::Open(Screen::BrowserPage)),
            "the browser tile is still on the page itself"
        );
        app.act(Action::HomeGroup(HomeGroupId::More), 0);
        let frame = app.frame(&f, &i);
        let menu = frame.menu.as_ref().expect("the more-tools tile opens as a pop-up");
        for entry in [Entry::Root, Entry::Files] {
            assert!(
                menu.hits.iter().any(|h| h.action == Action::HomeGroupPick(entry)),
                "the pop-up lists {entry:?}"
            );
        }
        assert!(
            !menu.hits.iter().any(|h| h.action == Action::HomeGroupPick(Entry::Modules)),
            "module management moved into the root manager"
        );
        assert!(
            !menu.hits.iter().any(|h| h.action == Action::HomeGroupPick(Entry::Browser)),
            "the pop-up no longer repeats the direct browser tile"
        );
    }

    #[test]
    fn system_apps_is_not_a_home_entry() {
        assert!(Entry::from_id("system_apps").is_none(), "system apps are reached from the app page");
        assert!(default_sections().iter().flat_map(|s| &s.entries).all(|e| e.id() != "system_apps"));
    }

    #[test]
    fn image_backup_is_not_a_more_tools_entry() {
        assert!(
            default_sections().iter().flat_map(|s| &s.entries).all(|e| *e != Entry::ImageBackup),
            "the image backup page is reached from Partitions, not from More tools"
        );
    }

    #[test]
    fn the_home_wallpaper_stays_full_screen_as_the_page_scrolls() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.wallpaper = 3;
        app.refresh();
        let full = app.frame(&f, &i).canvas.h;
        assert!(full > H, "the home page scrolls past one screen");
        app.top_mut().1 = (full - H) as f32;
        let mut out = Canvas::new(W, H);
        app.compose(&mut out, &f, &i, "12:00", 0);
        // The margin at the top and bottom is the wallpaper, not the light
        // page colour that used to show once the first screen had passed.
        assert!(grey_at(&out, 2.0, H as f32 - 2.0) < 100, "the wallpaper reaches the bottom of the screen");
        assert!(grey_at(&out, 2.0, 2.0) < 100, "the wallpaper shows behind the status bar");
    }

    #[test]
    fn bottom_swipe_backgrounds_a_page_and_shows_its_card() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        tap(&mut app, &f, &i, Action::HomeGroupPick(Entry::Root));
        assert_eq!(app.screen(), Screen::Root);
        let _ = app.frame(&f, &i);
        bottom_swipe(&mut app, &f, 0);
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.state.home_group.is_some(), "the page returns to the popup it came from");
        assert!(app.state.recents_open, "the first swipe from a page opens the cards");
        assert_eq!(app.state.recents.len(), 1);
        assert_eq!(app.state.recents[0].screen, Screen::Root);
        let recent = &app.state.recents[0];
        assert!(recent.preview_w > 0 && recent.preview_h > 0);
        assert_eq!(recent.preview.len(), (recent.preview_w * recent.preview_h * 4) as usize);
        assert!(recent.preview.chunks_exact(4).all(|pixel| pixel[3] == 255), "a card preview is opaque");
        assert!(!app.state.recents[0].title.is_empty());
        assert!(app.state.home_group.is_some(), "the popup is still behind the cards");
        let frame = app.frame(&f, &i);
        let menu = frame.menu.as_ref().expect("the background cards cover the home page");
        assert!(menu.canvas.data.chunks_exact(4).all(|pixel| pixel[3] == 255), "the card layer is opaque");
        assert!(menu.hits.iter().any(|h| h.action == Action::RecentPick(0)));
        app.act(Action::Back, 2000);
        assert_eq!(app.screen(), Screen::Root, "back returns to the page the cards were opened from");
        assert!(!app.state.recents_open);
        assert!(app.state.recents.is_empty(), "the page in front is no longer in the background");
        assert!(app.state.home_group.is_some(), "its pop-up is still under the page");
        bottom_swipe(&mut app, &f, 3000);
        tap(&mut app, &f, &i, Action::RecentPick(0));
        assert_eq!(app.screen(), Screen::Root);
        assert!(app.state.recents.is_empty(), "an open page is no longer in the background");
        assert!(app.state.home_group.is_some());
    }

    #[test]
    fn a_second_up_swipe_returns_to_the_page_it_backgrounded() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        tap(&mut app, &f, &i, Action::HomeGroupPick(Entry::Root));
        let _ = app.frame(&f, &i);
        bottom_swipe(&mut app, &f, 0);
        assert!(app.state.recents_open);
        bottom_swipe(&mut app, &f, 1000);
        assert_eq!(app.screen(), Screen::Root);
        assert!(!app.state.recents_open);
        assert!(app.state.recents.is_empty());
        assert!(app.state.home_group.is_some(), "the pop-up stays under the page");
    }

    #[test]
    fn leaving_a_resumed_page_back_to_the_popup_keeps_it_in_the_cards() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        tap(&mut app, &f, &i, Action::HomeGroupPick(Entry::Root));
        let _ = app.frame(&f, &i);
        bottom_swipe(&mut app, &f, 0);
        app.act(Action::Back, 1000);
        assert_eq!(app.screen(), Screen::Root, "the card returns to the page");
        let _ = app.act(Action::Back, 2000);
        assert_eq!(app.screen(), Screen::Home, "the page goes back to its pop-up");
        assert!(app.state.home_group.is_some(), "the pop-up is still open");
        assert!(!app.state.recents_open);
        assert_eq!(app.state.recents.first().map(|recent| recent.screen), Some(Screen::Root), "the page stays in the background cards");
    }

    #[test]
    fn a_page_opened_from_the_popup_is_a_task_without_an_up_swipe() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        tap(&mut app, &f, &i, Action::HomeGroupPick(Entry::Root));
        assert_eq!(app.screen(), Screen::Root);
        let _ = app.frame(&f, &i);
        app.act(Action::Back, 1000);
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.state.home_group.is_some(), "the pop-up is back under the page");
        assert!(!app.state.recents_open, "the cards were not opened by a swipe");
        assert_eq!(app.state.recents.first().map(|recent| recent.screen), Some(Screen::Root), "the page is already a background task");
    }

    #[test]
    fn a_home_swipe_with_no_pages_shows_an_empty_card_manager() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        bottom_swipe(&mut app, &f, 0);
        assert!(app.state.recents_open);
        let frame = app.frame(&f, &i);
        let menu = frame.menu.as_ref().expect("the manager is still shown");
        assert!(menu.hits.iter().all(|h| h.action != Action::RecentClear), "nothing to clear");
        app.act(Action::Back, 1000);
        assert!(!app.state.recents_open);
    }

    #[test]
    fn clearing_the_background_cards_returns_home() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        tap(&mut app, &f, &i, Action::HomeGroupPick(Entry::Root));
        let _ = app.frame(&f, &i);
        bottom_swipe(&mut app, &f, 0);
        assert!(app.state.recents_open);
        assert!(!app.state.recents.is_empty());
        tap(&mut app, &f, &i, Action::RecentClear);
        assert!(app.state.recents.is_empty());
        assert!(!app.state.recents_open);
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.state.home_group.is_some(), "the home popup is back under the cleared cards");
    }

    #[test]
    fn a_bottom_swipe_from_a_keyboard_page_opens_the_cards() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Search, W, H, PPD);
        let _ = app.frame(&f, &i);
        bottom_swipe(&mut app, &f, 0);
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.state.recents_open, "the cards open with the first swipe");
        assert_eq!(app.state.recents.first().map(|recent| recent.screen), Some(Screen::Search));
    }

    #[test]
    fn the_back_gesture_puts_the_background_cards_away() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        bottom_swipe(&mut app, &f, 0);
        assert!(app.state.recents_open);
        let _ = app.frame(&f, &i);
        let y = H as f32 / 2.0;
        app.touch(Touch::Down(10.0, y), &f, 1000);
        app.touch(Touch::Move(90.0, y + 5.0), &f, 1000);
        app.touch(Touch::Move(320.0, y + 10.0), &f, 1000);
        app.touch(Touch::Up, &f, 1000);
        assert!(!app.state.recents_open);
        assert_eq!(app.screen(), Screen::Home);
    }

    #[test]
    fn another_up_swipe_puts_the_background_cards_away() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        bottom_swipe(&mut app, &f, 0);
        assert!(app.state.recents_open);
        let _ = app.frame(&f, &i);
        bottom_swipe(&mut app, &f, 1000);
        assert!(!app.state.recents_open);
        assert_eq!(app.screen(), Screen::Home);
        let _ = i;
    }

    #[test]
    fn the_background_cards_stack_and_keep_more_than_four_pages() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        for (n, screen) in [Screen::Settings, Screen::Files, Screen::Theme, Screen::Root, Screen::Search].into_iter().enumerate() {
            app.act(Action::Open(screen), n as u64 * 1000);
            let _ = app.frame(&f, &i);
            bottom_swipe(&mut app, &f, n as u64 * 1000 + 100);
        }
        assert_eq!(app.state.recents.len(), 5, "five pages stay behind the home page");
        assert!(app.state.recents_open, "the last swipe left the cards open");
        assert_eq!(app.state.recents_focus, 0, "the newest card is in front");
        let frame = app.frame(&f, &i);
        let menu = frame.menu.as_ref().expect("the stack is open");
        assert!(menu.hits.iter().any(|h| h.action == Action::RecentPick(0)));
        assert!(menu.hits.iter().any(|h| h.action == Action::RecentPick(1)), "the next card shows its title edge");
        let card = menu.hits.iter().find(|h| h.action == Action::RecentPick(0)).expect("the front card");
        assert!((card.rect.w / W as f32 - 0.65).abs() < 0.01, "the cards have the film's width");
        assert!((card.rect.x / W as f32 - 0.255).abs() < 0.01, "the front card sits where the film puts it");
        assert!((card.rect.w / card.rect.h - 600.0 / 1320.0).abs() < 0.005, "the cards keep a phone page's shape");
        let (x, y) = (W as f32 * 0.8, H as f32 / 2.0);
        let dx = app.theme().m.dp(100.0);
        app.touch(Touch::Down(x, y), &f, 7000);
        app.touch(Touch::Move(x + dx, y), &f, 7016);
        app.touch(Touch::Up, &f, 7016);
        assert_eq!(app.state.recents_focus, 1, "a rightward drag brings the older card forward");
        assert!(app.state.recents_open);
        assert!(app.state.recents_pos > 0.0 && app.state.recents_pos < 1.0, "the stack is still between cards");
        let before = app.state.recents_pos;
        app.tick_with(7016 + 140, &f);
        assert!(app.state.recents_pos > before && app.state.recents_pos < 1.0, "the slide moves on a tick");
        app.tick_with(9000, &f);
        assert_eq!(app.state.recents_pos, 1.0, "the stack settles on the card the drag chose");
        let frame = app.frame(&f, &i);
        assert!(frame.menu.as_ref().expect("still open").hits.iter().any(|h| h.action == Action::RecentPick(1)));
    }

    #[test]
    fn the_home_wallpaper_is_chosen_and_kept() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Theme, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::HomeWallpaper));
        assert_eq!(app.screen(), Screen::HomeWallpaper);
        tap(&mut app, &f, &i, Action::HomeWallpaper(2));
        assert_eq!(app.state.wallpaper, 2);
        let kept = crate::settings::Settings::of(&app.state);
        let mut back = crate::app::State::default();
        kept.apply(&mut back);
        assert_eq!(back.wallpaper, 2, "the choice is kept between starts");
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.wallpaper = 1;
        app.refresh();
        assert!(
            app.frame(&f, &i).hits.iter().any(|h| h.action == Action::HomeGroup(HomeGroupId::More)),
            "the home page is the one the wallpaper sits behind"
        );
    }

}
