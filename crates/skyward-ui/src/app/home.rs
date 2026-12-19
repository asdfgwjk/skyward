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
    Record,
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
            Entry::Record => "record",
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
            "record" => Entry::Record,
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
            Entry::Record => Screen::Record,
            Entry::Tasks => Screen::Tasks,
            Entry::Fetch => Screen::Fetch,
            Entry::Browser => Screen::Web,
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
        match self {
            Entry::Browser => crate::app::Action::Browser,
            _ => crate::app::Action::Open(self.screen()),
        }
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
            Entry::Record => l.among("录屏", "錄影", "Screen recording"),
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
            Entry::Record => Icon::Phone,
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
            Entry::Record => GREEN,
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
        Section::of("@tools", &[Entry::Tasks, Entry::Files, Entry::Modules, Entry::Partitions, Entry::Usb, Entry::Logs, Entry::Serve, Entry::Fetch, Entry::Browser, Entry::DataApps, Entry::ImageBackup, Entry::Record]),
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

    #[test]
    fn the_home_page_lists_its_sections_and_arranges_them() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let fr = app.frame(&f, &i);
        assert!(fr.hits.iter().any(|h| h.action == Action::Open(Screen::Install)), "the install section is on the page");
        assert!(
            fr.hits.iter().all(|h| h.action != Action::Open(Screen::HomeOrder)),
            "home order lives on the home layout page, not the home page"
        );
        app.act(Action::Open(Screen::HomeOrder), 0);
        assert_eq!(app.screen(), Screen::HomeOrder);
        tap(&mut app, &f, &i, Action::HomePick(Entry::Install));
        tap(&mut app, &f, &i, Action::HomePlace(Entry::Settings));
        let flat = flattened(&app.state.home_sections);
        let at = flat.iter().position(|entry| *entry == Entry::Install).expect("the entry stays");
        assert_eq!(flat[at + 1], Entry::Settings, "install sits before the settings entry");
        tap(&mut app, &f, &i, Action::HomeReset);
        assert_eq!(flattened(&app.state.home_sections), flattened(&default_sections()));
    }

    #[test]
    fn the_home_layout_page_offers_home_order() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Layout, W, H, PPD);
        let frame = app.frame(&f, &i);
        assert!(
            frame.hits.iter().any(|h| h.action == Action::Open(Screen::HomeOrder)),
            "home order is on the home layout page"
        );
    }

    #[test]
    fn the_home_title_is_typed_and_shown() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.act(Action::Open(Screen::HomeOrder), 0);
        tap(&mut app, &f, &i, Action::Open(Screen::HomeTitle));
        assert_eq!(app.screen(), Screen::HomeTitle);
        tap(&mut app, &f, &i, Action::TypeInto(Field::HomeTitle));
        for ch in "recovery".chars() {
            tap(&mut app, &f, &i, Action::Type(Cap::Char(ch)));
        }
        tap(&mut app, &f, &i, Action::Type(Cap::Enter));
        assert_eq!(app.screen(), Screen::HomeOrder, "the title page goes back to the arrangement");
        assert_eq!(app.state.home_title, "recovery");
        app.act(Action::Back, 0);
        assert_eq!(app.frame(&f, &i).title.as_ref(), "recovery", "the home page's title is the one typed");
    }
    #[test]
    fn home_groups_open_as_a_popup_and_pick_an_entry() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().all(|h| h.action != Action::Open(Screen::Root)), "a home group starts closed");
        assert!(frame.hits.iter().any(|h| h.action == Action::HomeGroup(HomeGroupId::Section(2))), "the system group's heading is on the page");
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        let frame = app.frame(&f, &i);
        let menu = frame.menu.as_ref().expect("the group opens as a pop-up");
        assert!(menu.hits.iter().any(|h| h.action == Action::HomeGroupPick(Entry::Root)), "the pop-up lists the group's entries");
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
    fn a_page_folds_back_into_its_popup_tile() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let mut out = crate::canvas::Canvas::new(W, H);
        app.compose(&mut out, &f, &i, "12:00", 0);
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        tap(&mut app, &f, &i, Action::HomeGroupPick(Entry::Root));
        assert_eq!((app.screen(), app.state.home_group.is_some()), (Screen::Root, true));
        assert!(app.home_return.is_some(), "the tile the page came from is remembered");
        // Let the opening slide finish, so the page has a last shown frame.
        app.compose(&mut out, &f, &i, "12:00", 1000);
        app.act(Action::Back, 1000);
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.turn.is_none(), "the page does not slide back");
        assert!(app.shrink.is_some(), "the page folds back into its tile");
        assert_eq!(app.deadline(1000), Some(0), "the fold asks for frame-by-frame drawing");
        assert!(app.frame(&f, &i).menu.is_some(), "the pop-up is already under the fold");
        app.compose(&mut out, &f, &i, "12:00", 1070);
        assert!(app.shrink.is_some(), "the fold is still moving");
        app.compose(&mut out, &f, &i, "12:00", 1270);
        assert!(app.shrink.is_none(), "the fold has settled");
        assert!(app.state.home_group.is_some(), "the pop-up remains open after the fold");
        assert!(app.frame(&f, &i).menu.is_some());
        app.act(Action::Back, 1300);
        assert!(app.state.home_group.is_none());
        assert!(app.frame(&f, &i).menu.is_none());
    }

    #[test]
    fn the_browser_tile_opens_the_wpe_browser_over_the_popup() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let mut out = crate::canvas::Canvas::new(W, H);
        app.act(Action::HomeGroup(HomeGroupId::Section(1)), 0);
        app.compose(&mut out, &f, &i, "12:00", 0);
        let effects = tap(&mut app, &f, &i, Action::HomeGroupPick(Entry::Browser));
        assert!(matches!(effects.as_slice(), [Effect::Browser]), "{effects:?}");
        assert_eq!(app.screen(), Screen::Home, "the browser stands over the popup, it is not a page");
        assert!(app.state.home_group.is_some(), "the pop-up stays where the browser will return to");
    }

    #[test]
    fn a_browser_page_pulls_up_by_its_foot_and_folds_into_its_tile() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let mut out = crate::canvas::Canvas::new(W, H);
        app.act(Action::HomeGroup(HomeGroupId::Section(1)), 0);
        app.compose(&mut out, &f, &i, "12:00", 0);
        // The AERA page is no longer opened from the browser tile; its foot
        // gesture is still checked here as a page the pop-up opened.
        app.remember_home_return(Entry::Browser);
        app.act(Action::Open(Screen::Web), 0);
        assert_eq!((app.screen(), app.state.home_group.is_some()), (Screen::Web, true));
        assert!(app.home_return.as_ref().is_some_and(|origin| origin.under.is_some()), "the pull can show the pop-up behind");
        app.compose(&mut out, &f, &i, "12:00", 1000);
        assert!(app.foot_ready(), "the browser page can be pulled up by its foot");
        let x = W as f32 / 2.0;
        let y = H as f32 - 5.0;
        app.touch(Touch::Down(x, y), &f, 1000);
        app.touch(Touch::Move(x, y - 100.0), &f, 1010);
        assert!(app.foot.is_some(), "the upward drag lifts the page");
        app.touch(Touch::Move(x, y - 600.0), &f, 1020);
        app.compose(&mut out, &f, &i, "12:00", 1020);
        assert!(app.foot.as_ref().is_some_and(|foot| foot.pull > H as f32 * 0.125), "the pull is past the mark");
        // A finger held still before lifting is a slow release.
        app.touch(Touch::Up, &f, 1220);
        app.tick(1220);
        assert_eq!(app.screen(), Screen::Home, "letting go past the mark leaves the browser");
        assert!(app.shrink.is_some(), "and folds the page into the tile it came from");
        assert!(app.shrink.as_ref().is_some_and(|shrink| shrink.lifted > 0.0), "the fold starts from where the pull left the page");
        assert!(app.state.home_group.is_some(), "the pop-up stays open behind");
        app.compose(&mut out, &f, &i, "12:00", 1500);
        assert!(app.shrink.is_none());
    }

    #[test]
    fn a_short_browser_foot_pull_sinks_back() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let mut out = crate::canvas::Canvas::new(W, H);
        app.act(Action::HomeGroup(HomeGroupId::Section(1)), 0);
        app.compose(&mut out, &f, &i, "12:00", 0);
        app.remember_home_return(Entry::Browser);
        app.act(Action::Open(Screen::Web), 0);
        app.compose(&mut out, &f, &i, "12:00", 1000);
        let (x, y) = (W as f32 / 2.0, H as f32 - 5.0);
        app.touch(Touch::Down(x, y), &f, 1000);
        app.touch(Touch::Move(x, y - 100.0), &f, 1010);
        app.touch(Touch::Move(x, y - 200.0), &f, 1020);
        app.compose(&mut out, &f, &i, "12:00", 1020);
        assert!(app.foot.as_ref().is_some_and(|foot| foot.pull < H as f32 * 0.125), "the pull is short of the mark");
        app.touch(Touch::Up, &f, 1220);
        app.tick(1220);
        assert!(app.foot.is_some(), "the page starts to sink back");
        app.tick(2000);
        assert!(app.foot.is_none(), "and settles where it stood");
        assert_eq!(app.screen(), Screen::Web, "a short pull does not leave the browser");
        assert!(app.shrink.is_none());
        assert!(app.state.home_group.is_some(), "the pop-up stays open behind");
    }

    #[test]
    fn an_edge_swipe_folds_a_page_back_to_its_home_popup() {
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
        assert_eq!(app.screen(), Screen::Home, "the edge swipe leaves the page");
        assert!(app.shrink.is_some(), "and folds it back into the pop-up tile");
        app.compose(&mut out, &f, &i, "12:00", 1290);
        assert!(app.shrink.is_none());
        assert!(app.state.home_group.is_some(), "the pop-up stays open");
        assert!(app.frame(&f, &i).menu.is_some());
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
    fn the_control_center_puts_the_home_popup_away() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.act(Action::HomeGroup(HomeGroupId::Section(2)), 0);
        assert!(app.frame(&f, &i).menu.is_some());
        app.open_over(Screen::Control);
        app.reveal_control(0.0);
        assert!(app.state.home_group.is_none(), "pulling the sheet down closes the pop-up");
        app.close_over();
        assert!(app.frame(&f, &i).menu.is_none(), "the pop-up does not come back when the sheet goes");
        assert_eq!(app.screen(), Screen::Home);
    }

    #[test]
    fn the_fixed_quick_actions_open_as_a_popup() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().all(|h| h.action != Action::Open(Screen::Mount)), "the fixed rows are not inline");
        assert!(
            frame.hits.iter().any(|h| h.action == Action::HomeGroup(HomeGroupId::Fixed)),
            "the fixed quick actions have a group heading"
        );
        app.act(Action::HomeGroup(HomeGroupId::Fixed), 0);
        let frame = app.frame(&f, &i);
        let menu = frame.menu.as_ref().expect("the fixed group opens as a pop-up");
        for entry in [Entry::Mount, Entry::Decrypt, Entry::Advanced, Entry::Settings, Entry::Wipe] {
            assert!(
                menu.hits.iter().any(|h| h.action == Action::HomeGroupPick(entry)),
                "the fixed pop-up lists its entry"
            );
        }
    }

    #[test]
    fn system_apps_is_not_a_home_entry() {
        assert!(Entry::from_id("system_apps").is_none(), "system apps are reached from the app page");
        assert!(default_sections().iter().flat_map(|s| &s.entries).all(|e| e.id() != "system_apps"));
    }

}
