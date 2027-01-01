use crate::app::{
    ADDABLE, Action, BACKUP_PARTS, BackupAt, BackupEnd, BluetoothMediaAction,
    BackupField, BackupJob, BootKind, BrowserDownloadStatus, BrowserPhase, Check, ClashChoice, FRAME_HEIGHT, FRAME_WIDTH,
    Confirm, Cellular, DATA_PART, DATA_PARTITION, DOWNLOADS, Damage,
    Data, Dock, DownloadEnd, Entry, EraseStop,
    FASTBOOT_CHOICES, Fetch, Field, FileMenu, FileKind, FileOp, FileSort,
    FileTask, Folder, Frame, FsAction, FsChoice,
    FsRow, Have, Hit, HomeGroupId,
    Install, ItemState, JobEnd, Keep, KernelSuEnd,
    Keys, LOGS, LeftOutWhy, Log, MEDIA_PART,
    MediaPhase, Menu, Pick, Place, Region,
    RECENT_PREVIEW_H, RECENT_PREVIEW_W,
    RecentPage, RecentsShadow, Rows, SCREEN_OFF, Screen, Serving, SkywardCheck,
    SkywardEnd, SkywardJob, SkywardStage, Slider, Source,
    SearchScope, State, Switch, SystemsWork, TARGETS, TIME_ZONES,
    Target, Task, UTC, UsbDrive, UsbLink,
    WIPES, Wipe, installs, listed, starting, Missing, Part,
};
use crate::canvas::Canvas;
use crate::color::{Rgba, mix};
use crate::editor::{self, EditAct, EditPart, Under};
use crate::files;
use crate::fmt::{self, Verb};
use crate::font::Fonts;
use crate::geom::Rect;
use crate::icons::{self, Icon};
use crate::lang::{Lang, Text, same};
use crate::search;
use crate::term::{self, Term};
use crate::texts;
use crate::theme::{Theme, ThemeKind};
use crate::widgets::{
    self, Cap, Caption, Detail, Outline, Row, Spec, SystemCard, SystemMark, Tone, Trail,
};
use skyward_info::{build_number, DeviceInfo, VERSION};
use skyward_install::{Outcome, Place as FlashPlace, Reflash, Refusal, Stage};
use skyward_net::download::Progress;
use skyward_net::supplicant::Security;
use skyward_net::wlan::{Bands, Known, Network, Power, Stage as Joining};
use skyward_systems::{Held, Other, Who};
use skyward_vab::{Slot, Standing};
use std::borrow::Cow;
use std::path::Path;

/// The glass baseline's field behind the home page: a light lavender, a
/// little darker than the pages' own grey, as the 0.5.32-glass build has it.
const HOME_FIELD: Rgba = Rgba::rgb(0xcd, 0xc6, 0xda);

// The colours the stock Settings fills its icons' tiles with, the same in
// light and dark mode.
const BLUE: Rgba = Rgba::rgb(0x34, 0x82, 0xff);
const GREEN: Rgba = Rgba::rgb(0x1d, 0xcd, 0x3a);
const PURPLE: Rgba = Rgba::rgb(0x77, 0x67, 0xf9);
const SLATE: Rgba = Rgba::rgb(0x8c, 0x9d, 0xb0);
const ORANGE: Rgba = Rgba::rgb(0xff, 0x69, 0x00);
const RED: Rgba = Rgba::rgb(0xfa, 0x38, 0x2e);

/// The eight accent colours the theme page offers, in the order it shows
/// them. A chosen one goes into `State::accent`.
const ACCENTS: [(u8, u8, u8); 8] = [
    (102, 156, 255),
    (61, 219, 132),
    (167, 139, 250),
    (254, 159, 67),
    (244, 115, 182),
    (247, 113, 112),
    (45, 212, 192),
    (250, 204, 22),
];

/// The colours a tile may be given, in the order the chooser turns them.
pub(crate) const TILE_COLORS: [Rgba; 8] = [
    BLUE,
    GREEN,
    PURPLE,
    SLATE,
    ORANGE,
    RED,
    Rgba::rgb(0x00, 0xb8, 0xc8),
    Rgba::rgb(0xff, 0x4f, 0xa0),
];

/// The colour a tile was given, by its place in [`TILE_COLORS`], where it
/// was given one.
fn tile_color(s: &State, id: &str) -> Option<Rgba> {
    for entry in &s.tile_colors {
        if let Some((who, at)) = entry.split_once(':')
            && who == id
            && let Ok(at) = at.parse::<usize>()
        {
            return TILE_COLORS.get(at).copied();
        }
    }
    None
}

/// What a tile of the control center does when it is touched.
pub(crate) enum TileAction {
    Screen(Screen),
    Toggle(Switch),
    Shot,
    Sleep,
    /// Light the torch LED or put it out.
    Torch,
    /// The power menu, which is laid over the page rather than opened as one.
    Power,
    /// Turn mobile data on or off, without touching the baseband.
    CellularData,
}

/// A tile of the control center: how the page that chooses the tiles names
/// and draws it, and what it does.
pub(crate) struct Tile {
    pub id: &'static str,
    pub icon: Icon,
    pub color: Rgba,
    pub action: TileAction,
}

/// The tiles the control center offers, in the order they are offered in
/// until the page that chooses them puts them in another.
pub(crate) const TILES: &[Tile] = &[
    Tile { id: "wlan", icon: Icon::Wlan, color: BLUE, action: TileAction::Toggle(Switch::Wlan) },
    Tile { id: "shot", icon: Icon::Layers, color: SLATE, action: TileAction::Shot },
    Tile { id: "sleep", icon: Icon::Phone, color: SLATE, action: TileAction::Sleep },
    Tile { id: "reboot", icon: Icon::Power, color: ORANGE, action: TileAction::Power },
    Tile { id: "transfer", icon: Icon::Globe, color: BLUE, action: TileAction::Toggle(Switch::FileTransfer) },
    Tile { id: "files", icon: Icon::Folder, color: BLUE, action: TileAction::Screen(Screen::Files) },
    Tile { id: "mount", icon: Icon::Mount, color: PURPLE, action: TileAction::Screen(Screen::Mount) },
    Tile { id: "settings", icon: Icon::Gear, color: SLATE, action: TileAction::Screen(Screen::Settings) },
    Tile { id: "apps", icon: Icon::Layers, color: SLATE, action: TileAction::Screen(Screen::DataApps) },
    Tile { id: "root", icon: Icon::Shield, color: GREEN, action: TileAction::Screen(Screen::Root) },
    Tile { id: "partitions", icon: Icon::Mount, color: RED, action: TileAction::Screen(Screen::Partitions) },
    Tile { id: "bt", icon: Icon::Bluetooth, color: BLUE, action: TileAction::Toggle(Switch::Bluetooth) },
    Tile { id: "torch", icon: Icon::Torch, color: ORANGE, action: TileAction::Torch },
    Tile { id: "cellular", icon: Icon::Phone, color: GREEN, action: TileAction::CellularData },
    Tile { id: "terminal", icon: Icon::Terminal, color: SLATE, action: TileAction::Screen(Screen::Terminal) },
    Tile { id: "backup", icon: Icon::Backup, color: BLUE, action: TileAction::Screen(Screen::Backup) },
    Tile { id: "restore", icon: Icon::Restore, color: PURPLE, action: TileAction::Screen(Screen::Restore) },
    Tile { id: "filesystems", icon: Icon::Mount, color: RED, action: TileAction::Screen(Screen::Filesystems) },
    Tile { id: "systems", icon: Icon::Systems, color: PURPLE, action: TileAction::Screen(Screen::Systems) },
    Tile { id: "images", icon: Icon::Backup, color: BLUE, action: TileAction::Screen(Screen::ImageBackup) },
];


/// What the chooser calls tile `id`.
fn tile_name(l: Lang, id: &str) -> &'static str {
    if id == "images" {
        return l.among("镜像备份", "映像備份", "Image backup");
    }
    if id == "cellular" {
        return l.among("移动数据", "移動數據", "Mobile data");
    }
    if id == "bt" {
        return l.among("蓝牙", "藍牙", "Bluetooth");
    }
    if id == "torch" {
        return l.pick(texts::home::TORCH);
    }
    l.pick(match id {
        "wlan" => texts::page::WLAN,
        "shot" => texts::page::SCREENSHOT,
        "sleep" => texts::page::SCREEN_OFF_NOW,
        "reboot" => texts::page::REBOOT,
        "transfer" => texts::page::WIRELESS_TRANSFER,
        "files" => texts::page::FILES,
        "mount" => texts::page::MOUNT,
        "settings" => texts::page::SETTINGS,
        "apps" => texts::page::APP_MANAGEMENT,
        "root" => texts::page::ROOT_MANAGER,
        "partitions" => texts::page::PARTITION_MANAGEMENT,
        "terminal" => texts::page::TERMINAL,
        "backup" => texts::page::BACKUP,
        "restore" => texts::page::RESTORE,
        "filesystems" => texts::page::FILESYSTEMS,
        "systems" => texts::page::DUAL_BOOT,
        _ => texts::page::CONTROL_CENTER,
    })
}

/// The tiles the control center shows, in their order: the ones the state
/// holds, each once and only as one the pages offer.
pub(crate) fn shown_tiles(state: &State) -> Vec<&'static Tile> {
    let mut out: Vec<&'static Tile> = Vec::new();
    for id in &state.tiles {
        if let Some(tile) = TILES.iter().find(|t| t.id == id.as_str())
            && !out.iter().any(|t| t.id == tile.id)
        {
            out.push(tile);
        }
    }
    out
}

/// What every page draws from: style, typefaces, the device readings, and
/// what the pages hold, from the choices made on them to where the data
/// partition stands.
pub struct Ctx<'a> {
    pub t: &'a Theme,
    pub f: &'a Fonts,
    pub info: &'a DeviceInfo,
    pub state: &'a State,
    /// The shell the terminal page shows, once one has started.
    pub term: Option<&'a Term>,
    /// The part of the page to draw; all of it if none is given. The page
    /// is laid out whole either way.
    pub band: Option<Band>,
}

/// Rows `rows` of a page, and of them the columns `cols`, each from the
/// first to one past the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Band {
    pub rows: (u32, u32),
    pub cols: (u32, u32),
}

pub fn render(screen: Screen, cx: &Ctx) -> Frame {
    match screen {
        Screen::Decrypt => decrypt(cx),
        Screen::DecryptStatus => decrypt_status(cx),
        Screen::Home => home(cx),
        Screen::Settings => settings(cx),
        Screen::Control => control(cx),
        Screen::Tiles => tiles(cx),
        Screen::Wallpaper => wallpaper(cx),
        Screen::HomeWallpaper => home_wallpaper(cx),
        Screen::Theme => theme_page(cx),
        Screen::Serve => serve(cx),
        Screen::Fetch => fetch(cx),
        Screen::DataApps => data_apps(cx),
        Screen::SystemApps => system_apps(cx),
        Screen::AppInfo => app_info(cx),
        Screen::BrowserPage => browser(cx),
        Screen::Media => media(cx),
        Screen::MediaViewer => media_viewer(cx),
        Screen::BrowserDownloads => browser_downloads(cx),
        Screen::BrowserBookmarks => browser_bookmarks(cx),
        Screen::BrowserHistory => browser_history(cx),
        Screen::BrowserSettings => browser_settings(cx),
        Screen::ImageBackup => image_backup(cx),
        Screen::ImageRestore => image_restore(cx),
        Screen::FilesOtg => files_otg(cx),
        Screen::Lock => lock(cx),
        Screen::LockSettings => lock_settings(cx),
        Screen::LockOwner => lock_owner(cx),
        Screen::LockCredential => lock_credential(cx),
        Screen::Root => root(cx),
        Screen::KernelSu => kernel_su(cx),
        Screen::KernelSuKmi => kernel_su_kmi(cx),
        Screen::KernelSuModule => kernel_su_module(cx),
        Screen::Modules => modules(cx),
        Screen::ModuleInfo => module_info(cx),
        Screen::Lsp => lsp(cx),
        Screen::Reboot => reboot(cx),
        Screen::Wipe => wipe(cx),
        Screen::FactoryReset => reset(cx),
        Screen::Mount => mount(cx),
        Screen::Install => install(cx),
        Screen::Choose(place) => choose(cx, place),
        Screen::ChooseKo(place) => choose_ko(cx, place),
        Screen::Installing => installing(cx),
        Screen::About => about(cx),
        Screen::Specs => specs(cx),
        Screen::ScreenOff => screen_off(cx),
        Screen::Search => search(cx),
        Screen::Backup => backup(cx),
        Screen::Restore => restore(cx),
        Screen::RestoreBackup => restore_backup(cx),
        Screen::BackupJob => backup_job(cx),
        Screen::BackupName => backup_name(cx),
        Screen::Advanced => advanced(cx),
        Screen::Tasks => tasks(cx),
        Screen::Files => files(cx),
        Screen::FileInfo => file_info(cx),
        Screen::Permissions => permissions(cx),
        Screen::Editor => editor(cx),
        Screen::Unsaved => unsaved(cx),
        Screen::Terminal => terminal(cx),
        Screen::Relabel => relabel(cx),
        Screen::Filesystems => filesystems(cx),
        Screen::Filesystem => filesystem(cx),
        Screen::Avb => avb(cx),
        Screen::Vbmeta => vbmeta(cx),
        Screen::Partitions => partitions(cx),
        Screen::PartExport => part_export(cx),
        Screen::Usb => usb_page(cx),
        Screen::PartWork => part_work(cx),
        Screen::Language => language(cx),
        Screen::TimeZone => time_zone(cx),
        Screen::TimeZones(region) => time_zones(cx, region),
        Screen::Logs => logs(cx),
        Screen::Update => update(cx),
        Screen::SkywardUpdate => skyward_update(cx),
        Screen::License => license(cx),
        Screen::FontLicense => font_license(cx),
        Screen::Slot => slot(cx),
        Screen::Systems => systems(cx),
        Screen::Fastboot => fastboot(cx),
        Screen::Erase => erase(cx),
        Screen::CantStart => cant_start(cx),
        Screen::Unhandled => unhandled(cx),
        Screen::Rename => rename(cx),
        Screen::NewFolder => new_folder(cx),
        Screen::NewFile => new_file(cx),
        Screen::Clash => clash(cx),
        Screen::FileJob => file_job(cx),
        Screen::Wlan => wlan(cx),
        Screen::Cellular => cellular(cx),
        Screen::Bluetooth => bluetooth(cx),
        Screen::BluetoothDevice => bluetooth_device(cx),
        Screen::BluetoothRename => bluetooth_rename(cx),
        Screen::BluetoothPrompt => bluetooth_prompt(cx),
        Screen::BluetoothPromptInput => bluetooth_prompt_input(cx),
        Screen::WlanPassword => wlan_password(cx),
        Screen::WlanNetwork => wlan_network(cx),
        Screen::WlanAdd => wlan_add(cx),
        Screen::WlanStatic => wlan_static(cx),
    }
}

/// Label and colour of each swipe-to-confirm control: the filesystem
/// page's as `s` says what it is to do.
pub fn confirm_label(which: Confirm, s: &State) -> (&'static str, bool) {
    use texts::confirm;
    if which == Confirm::AppRemove {
        return (s.lang.among("滑动以卸载应用", "滑動以卸載應用程式", "Slide to uninstall"), true);
    }
    if which == Confirm::BluetoothForget {
        return (s.lang.among("滑动以忘记蓝牙设备", "滑動以忘記藍牙裝置", "Slide to forget the Bluetooth device"), true);
    }
    let (label, danger) = match which {
        Confirm::Avb => (crate::lang::tri("滑动以修改 vbmeta", "滑動以變更 vbmeta", "Slide to change vbmeta"), true),
        Confirm::AvbDisable => (crate::lang::tri("滑动以关闭校验", "滑動以關閉驗證", "Slide to turn the check off"), true),
        Confirm::VbmetaRestore => (crate::lang::tri("滑动以写回备份", "滑動以寫回備份", "Slide to write the copy back"), true),
        Confirm::Filesystem => match s.fs_action {
            FsAction::Repair => (confirm::REPAIR, true),
            FsAction::Remake(_) => (confirm::CHANGE, true),
        },
        Confirm::Reboot => (confirm::REBOOT, false),
        Confirm::Edl => (confirm::ENTER_EDL, true),
        Confirm::Wipe => (confirm::WIPE, true),
        Confirm::Flash => (confirm::FLASH, true),
        Confirm::Backup => (confirm::BACK_UP, false),
        Confirm::Restore => (confirm::RESTORE, true),
        Confirm::Slot => (confirm::SWITCH, true),
        Confirm::FactoryReset => {
            let label = match s.reset_keep {
                None => confirm::FACTORY_RESET,
                Some(Keep::Storage) => confirm::RESET_KEEPING_STORAGE,
                Some(Keep::Backups) => confirm::RESET_KEEPING_BACKUPS,
                Some(Keep::Nothing) => confirm::RESET_ALL,
            };
            (label, true)
        }
        Confirm::DeleteEntry | Confirm::DeleteEntries | Confirm::DeleteBackup => (confirm::DELETE, true),
        Confirm::Install => (confirm::INSTALL, false),
        Confirm::InstallWipe => (confirm::INSTALL_AND_WIPE, true),
        Confirm::RunScript => (confirm::INSTALL, true),
        Confirm::Merge => (confirm::MERGE, true),
        Confirm::Relabel => (confirm::FIX, true),
        Confirm::SwitchSystem => (confirm::SWITCH_AND_REBOOT, false),
        Confirm::RemoveSystem => (confirm::REMOVE, true),
        Confirm::InstallSystem => (confirm::INSTALL, false),
        Confirm::KernelSu => (texts::kernel_su::INSTALL, true),
        Confirm::AppRemove => unreachable!("the uninstall slide is labelled above"),
        Confirm::BluetoothForget => unreachable!("the Bluetooth forget slide is labelled above"),
    };
    (s.lang.pick(label), danger)
}

/// The home page's large title.
pub const HOME_TITLE: &str = "Skyward";

/// Where the phone can restart to, and what is said under the name of one
/// that wants it.
const REBOOT_TARGETS: [(Text, Option<Text>); 6] = [
    (texts::reboot::target::SYSTEM, None),
    (texts::reboot::target::RECOVERY, None),
    (same("Fastboot"), Some(texts::reboot::target::FASTBOOT_NOTE)),
    (same("Bootloader"), None),
    (same("EDL"), Some(texts::reboot::target::EDL_NOTE)),
    (texts::reboot::target::POWER_OFF, None),
];

/// A canvas for a page `h` tall in the colour `bg`, holding the rows `cx`
/// asks to be drawn.
fn sheet(cx: &Ctx, h: u32, bg: Rgba) -> Canvas {
    let w = cx.t.m.w;
    let Band { rows, cols } = cx.band.unwrap_or(Band { rows: (0, h), cols: (0, w) });
    Canvas::band(w, h, rows.0..rows.1, cols.0..cols.1, bg)
}

fn page(cx: &Ctx) -> Canvas {
    sheet(cx, cx.t.m.h, cx.t.pal.bg)
}

/// A canvas tall enough for a scrolling page; [`fit`] trims it to the content.
fn long_page(cx: &Ctx) -> Canvas {
    sheet(cx, cx.t.m.h * 3, cx.t.pal.bg)
}

/// The same long page with a clear background, for the home page whose
/// wallpaper is painted at the screen behind its scrolling cards.
fn clear_long_page(cx: &Ctx) -> Canvas {
    let w = cx.t.m.w;
    let h = cx.t.m.h * 3;
    let Band { rows, cols } = cx.band.unwrap_or(Band { rows: (0, h), cols: (0, w) });
    Canvas::band(w, h, rows.0..rows.1, cols.0..cols.1, Rgba { r: 0, g: 0, b: 0, a: 0 })
}

/// A rectangle of `w` × `h` centred on (`cx`, `cy`).
fn rect_centred(cx: f32, cy: f32, w: f32, h: f32) -> Rect {
    Rect::new(cx - w / 2.0, cy - h / 2.0, w, h)
}

/// How tall a long page whose content ends at `bottom` is: to the bottom
/// margin after it, and never shorter than one screen.
fn fitted(t: &Theme, bottom: f32) -> u32 {
    ((bottom + t.m.bottom_margin).ceil() as u32).max(t.m.h)
}

/// Trim a long page to its content plus the bottom margin, and never shorter
/// than one screen.
fn fit(c: Canvas, t: &Theme, bottom: f32) -> Canvas {
    c.crop_height(fitted(t, bottom))
}

fn hits(rects: &[Rect], actions: &[Action]) -> Vec<Hit> {
    rects
        .iter()
        .zip(actions)
        .map(|(&rect, &action)| Hit { rect, action })
        .collect()
}

/// How a tile's ink reads on `color`: black on a bright fill, white on a
/// dark one.
/// What a field shows while pinyin is being typed into it: the letters at
/// the caret, until a candidate replaces them.
fn typing_text<'a>(s: &'a State, text: &'a str, active: bool) -> std::borrow::Cow<'a, str> {
    if !active || !s.chinese || s.composing.is_empty() {
        return std::borrow::Cow::Borrowed(text);
    }
    let at = s.caret.min(text.chars().count());
    let start = text.char_indices().nth(at).map_or(text.len(), |(at, _)| at);
    std::borrow::Cow::Owned(format!("{}{}{}", &text[..start], s.composing, &text[start..]))
}

fn home_ink_on(color: Rgba) -> Rgba {
    let lum = 0.2126 * color.r as f32 + 0.7152 * color.g as f32 + 0.0722 * color.b as f32;
    if lum > 150.0 {
        Rgba::rgb(0, 0, 0)
    } else {
        Rgba::rgb(255, 255, 255)
    }
}

/// The colour of one of the four quick tiles' icon. The restore tile keeps
/// the green the stock backup tools give it.
fn home_quick_color(entry: Entry) -> Rgba {
    match entry {
        Entry::Restore => GREEN,
        _ => entry.color(),
    }
}

/// The label of the fixed quick actions' group.
fn home_fixed_group_label(l: Lang) -> &'static str {
    l.among("快捷操作", "快捷操作", "Quick actions")
}

/// One of the home page's groups in the pop-up variant: a backplated card
/// with its count and chevron. Returns the card's bottom edge.
fn home_group_header(c: &mut Canvas, t: &Theme, f: &Fonts, y: f32, label: &str, note: &str) -> f32 {
    let m = &t.m;
    let x = m.margin;
    let w = m.w as f32 - 2.0 * m.margin;
    let h = m.dp(58.0);
    c.fill_round_rect(x, y, w, h, m.card_radius, t.pal.card);
    let cy = y + h / 2.0;
    let right = x + w - m.inner;
    let sw = m.chevron_stroke;
    let count_w = c.text_width(&f.body, note, m.sub_px);
    let count_x = right - m.chevron_w - m.dp(12.0) - count_w;
    c.text_vc(&f.body, note, count_x, cy, m.sub_px, t.pal.section, None);
    c.text_vc(
        &f.heading,
        label,
        x + m.inner,
        cy,
        m.dp(18.0),
        t.pal.text,
        Some((count_x - m.dp(12.0) - x - m.inner).max(0.0)),
    );
    c.line(right - m.chevron_w + sw / 2.0, cy - m.chevron_h / 2.0 + sw / 2.0, right - sw / 2.0, cy, sw, t.pal.chevron);
    c.line(right - sw / 2.0, cy, right - m.chevron_w + sw / 2.0, cy + m.chevron_h / 2.0 - sw / 2.0, sw, t.pal.chevron);
    y + h
}

/// The icon square inside a home group's pop-up tile. A page opened from
/// that tile folds back into this square.
pub fn home_group_icon_rect(t: &Theme, tile: Rect) -> Rect {
    let m = &t.m;
    let size = m.dp(30.0);
    Rect::new(tile.x + m.dp(10.0), tile.y + (tile.h - size) / 2.0, size, size)
}

/// A compact entry in the home group's pop-up.
#[allow(clippy::too_many_arguments)]
fn home_group_tile(c: &mut Canvas, t: &Theme, f: &Fonts, l: Lang, entry: Entry, note: Option<&str>, x: f32, y: f32, w: f32, h: f32) {
    let m = &t.m;
    c.fill_round_rect(x, y, w, h, m.dp(14.0), t.pal.search);
    let icon = home_group_icon_rect(t, Rect::new(x, y, w, h));
    let (ix, iy, size) = (icon.x, icon.y, icon.w);
    c.fill_round_rect(ix, iy, size, size, m.dp(9.0), home_quick_color(entry));
    icons::glyph(c, entry.icon(), ix + size / 2.0, iy + size / 2.0, m.dp(18.0), Rgba::rgb(255, 255, 255));
    let label_x = ix + size + m.dp(10.0);
    let max_w = Some((x + w - m.dp(10.0) - label_x).max(0.0));
    let label_y = if note.is_some() { y + h / 2.0 - m.dp(8.0) } else { y + h / 2.0 };
    c.text_vc(&f.heading, entry.name(l), label_x, label_y, m.dp(15.0), t.pal.text, max_w);
    if let Some(note) = note {
        c.text_vc(&f.body, note, label_x, y + h / 2.0 + m.dp(11.0), m.dp(12.0), t.pal.subtitle, max_w);
    }
}

/// The pop-up a home group opens: a dimmed page and a two-column card of its
/// entries, all of them on screen without scrolling.
#[allow(clippy::too_many_arguments)]
fn home_group_menu(t: &Theme, f: &Fonts, l: Lang, heading: &str, entries: &[Entry], group: HomeGroupId, data_text: &str) -> Menu {
    let m = &t.m;
    let (w, h) = (m.w as f32, m.h as f32);
    let mut canvas = Canvas::new(m.w, m.h);
    canvas.fill_rect(0.0, 0.0, w, h, Rgba::rgb(0, 0, 0).with_alpha(120));
    let pad = m.dp(16.0);
    let header_h = m.dp(40.0);
    let tile_h = m.dp(60.0);
    let gap = m.dp(10.0);
    let top_gap = m.dp(10.0);
    let card_w = (w - 2.0 * m.margin).min(m.dp(560.0));
    let card_h = m.dp(crate::app::CARD_HEIGHT_DP).min(h - 2.0 * m.margin);
    let card_x = (w - card_w) / 2.0;
    let card_y = (h - card_h) / 2.0;
    canvas.fill_round_rect(
        card_x - m.dp(4.0),
        card_y - m.dp(4.0),
        card_w + m.dp(8.0),
        card_h + m.dp(8.0),
        m.card_radius + m.dp(4.0),
        t.pal.shadow,
    );
    canvas.fill_round_rect(card_x, card_y, card_w, card_h, m.card_radius, t.pal.popup);
    let title_cy = card_y + pad + header_h / 2.0;
    let close = m.dp(36.0);
    let close_x = card_x + card_w - pad - close;
    let close_y = card_y + pad;
    canvas.text_vc(
        &f.heading,
        heading,
        card_x + pad,
        title_cy,
        m.dp(21.0),
        t.pal.text,
        Some((close_x - m.dp(10.0) - card_x - pad).max(0.0)),
    );
    canvas.fill_round_rect(close_x, close_y, close, close, close / 2.0, t.pal.search);
    let (cx, cy, r, sw) = (close_x + close / 2.0, close_y + close / 2.0, m.dp(6.0), m.chevron_stroke);
    canvas.line(cx - r, cy - r, cx + r, cy + r, sw, t.pal.text);
    canvas.line(cx + r, cy - r, cx - r, cy + r, sw, t.pal.text);
    let tile_w = (card_w - 2.0 * pad - gap) / 2.0;
    let grid_y = card_y + pad + header_h + top_gap;
    let mut hits = Vec::new();
    for (k, entry) in entries.iter().enumerate() {
        let x = card_x + pad + (k % 2) as f32 * (tile_w + gap);
        let y = grid_y + (k / 2) as f32 * (tile_h + gap);
        let note = (*entry == Entry::Decrypt).then_some(data_text);
        home_group_tile(&mut canvas, t, f, l, *entry, note, x, y, tile_w, tile_h);
        hits.push(Hit { rect: Rect::new(x, y, tile_w, tile_h), action: Action::HomeGroupPick(*entry) });
    }
    hits.push(Hit { rect: Rect::new(close_x, close_y, close, close), action: Action::HomeGroupClose });
    hits.push(Hit { rect: Rect::new(card_x, card_y, card_w, card_h), action: Action::HomeGroup(group) });
    Menu { canvas, at: (0, 0), hits, outside_closes: false }
}

/// One recent page drawn as a card at the given size: the whole page fitted
/// inside, with a border inside the card's own canvas. Its name is drawn
/// above the fan in [`recents_menu`], not on the card.
fn recent_card(t: &Theme, recent: &RecentPage, cw: u32, ch: u32) -> Canvas {
    let m = &t.m;
    let mut card = Canvas::filled(cw, ch, t.pal.card);
    let area = ch as f32;
    if recent.preview_w > 0
        && recent.preview_h > 0
        && recent.preview.len() == (recent.preview_w * recent.preview_h * 4) as usize
    {
        let scale = (cw as f32 / recent.preview_w as f32).min(area / recent.preview_h as f32);
        let dw = ((recent.preview_w as f32 * scale).round() as u32).clamp(1, cw);
        let dh = ((recent.preview_h as f32 * scale).round() as u32).clamp(1, area.round() as u32);
        let left = (cw - dw) / 2;
        let top = ((area - dh as f32) / 2.0).round() as i32;
        card.blit_rgba(left as i32, top, dw, dh, recent.preview_w, recent.preview_h, &recent.preview);
    } else {
        icons::glyph(&mut card, Icon::Layers, cw as f32 / 2.0, area / 2.0, m.dp(38.0), t.pal.accent);
    }
    card.stroke_round_rect(0.0, 0.0, cw as f32, ch as f32, m.card_radius, m.dp(1.0), mix(t.pal.card, t.pal.text, 0.18));
    card
}

impl RecentsShadow {
    fn for_card(cw: u32, ch: u32, radius: f32, sigma: f32) -> Self {
        let reach = crate::canvas::SHADOW_REACH * sigma;
        let pad = reach.ceil() as u32 + 1;
        let mut tile = Canvas::new(cw + 2 * pad, ch + 2 * pad);
        tile.shadow_round_rect(pad as f32, pad as f32, cw as f32, ch as f32, radius, sigma, Rgba::rgb(0, 0, 0).with_alpha(40));
        RecentsShadow {
            key: (cw, ch, radius.to_bits(), sigma.to_bits()),
            pad,
            top: tile.crop(0, 0, tile.w, pad),
            bottom: tile.crop(0, pad + ch, tile.w, pad),
            left: tile.crop(0, pad, pad, ch),
            right: tile.crop(pad + cw, pad, pad, ch),
        }
    }
}

/// The home page's background-task cards: an opaque layer over the home
/// page, the pages left through the bottom-edge home gesture, and the way to
/// open or clear them. The back gesture puts the manager away.
pub(crate) fn recents_menu(t: &Theme, f: &Fonts, s: &State, l: Lang) -> Menu {
    let m = &t.m;
    let (w, h) = (m.w as f32, m.h as f32);
    // Opaque: the page behind the cards must not show through, either in the
    // gaps between them or through a transparent page preview.
    let bg = mix(t.pal.bg, t.pal.text, 0.20);
    let mut c = Canvas::filled(m.w, m.h, bg);
    let title = l.among("后台任务", "後台工作", "Background tasks");
    let clear = l.among("清除", "清除", "Clear");
    let empty = l.among("没有后台页面", "沒有後台頁面", "No background pages");
    let top = m.status_cy + m.dp(24.0);
    let title_cy = top + m.dp(18.0);
    c.text_vc(&f.heading, title, m.margin, title_cy, m.dp(22.0), t.pal.text, Some((w - 2.0 * m.margin).max(0.0)));
    let n = s.recents.len();
    let focus = s.recents_focus.min(n.saturating_sub(1));
    if n > 1 {
        let count = format!("{}/{}", focus + 1, n);
        let count_w = c.text_width(&f.body, &count, m.sub_px);
        c.text_vc(&f.body, &count, w - m.margin - count_w, title_cy, m.sub_px, t.pal.subtitle, None);
    }
    let mut hits = Vec::new();
    let clear_h = m.dp(44.0);
    let clear_y = h - m.dp(24.0 + 12.0) - clear_h;
    let cards_top = top + m.dp(50.0);
    let cards_bottom = clear_y - m.dp(14.0);
    if n == 0 {
        c.text_center(&f.heading, empty, w / 2.0, (cards_top + cards_bottom) / 2.0, m.dp(18.0), t.pal.text);
    } else {
        // One row of equally sized cards, as the phone's overview lays them
        // out: the front card is a little right of centre, the older cards
        // overlap behind it to the left. The front card's right margin and
        // the size are the phone's proportions; the stack is drawn at its
        // fractional position so a drag and the slide after it move every
        // card on the same path.
        let aspect = RECENT_PREVIEW_W as f32 / RECENT_PREVIEW_H as f32;
        let area_h = (cards_bottom - cards_top).max(1.0);
        let card_w = (w * 0.65).min(area_h * aspect);
        let card_h = card_w / aspect;
        let cw = card_w.round().max(1.0) as u32;
        let ch = card_h.round().max(1.0) as u32;
        let focus_x = w - w * 0.095 - card_w;
        let card_y = (h * 0.51 - card_h / 2.0).clamp(cards_top, (cards_bottom - card_h).max(cards_top));
        let focus_gap = card_w * 0.22;
        let older_gap = card_w * 0.13;
        let exit_gap = w - focus_x + m.dp(12.0);
        let pos = s.recents_pos.clamp(0.0, (n - 1) as f32);
        let resting = (pos - pos.round()).abs() < 0.001;
        let resting_focus = pos.round() as usize;
        // The offset of a card `rel` places from the front one, with linear
        // travel between the whole-number places. Cards newer than the
        // front one leave to the right; older ones make a small fan on the
        // left.
        let offset = |rel: f32| -> f32 {
            let (lo, hi) = (rel.floor(), rel.ceil());
            let along = rel - lo;
            let place = |j: f32| -> f32 {
                if j < 0.0 {
                    -j * exit_gap
                } else if j < 1.0 {
                    0.0
                } else if j < 2.0 {
                    -focus_gap
                } else {
                    -focus_gap - (j - 1.0) * older_gap
                }
            };
            place(lo) * (1.0 - along) + place(hi) * along
        };
        let first = pos.floor() as i32 - 1;
        let last = pos.floor() as i32 + 2;
        let mut shadow = s.recents_cards.shadow();
        let key = (cw, ch, m.card_radius.to_bits(), m.dp(4.0).to_bits());
        if shadow.as_ref().is_none_or(|s| s.key != key) {
            *shadow = Some(RecentsShadow::for_card(cw, ch, m.card_radius, m.dp(4.0)));
        }
        let shadow = shadow.as_ref().expect("the card shadow was just made");
        let mut cards = s.recents_cards.borrow_mut();
        let (keep_from, keep_to) = (first.max(0) as usize, last.min(n as i32 - 1) as usize);
        cards.retain(|(k, _)| *k >= keep_from && *k <= keep_to);
        for k in (first..=last).rev() {
            if k < 0 || k >= n as i32 {
                continue;
            }
            let x = focus_x + offset(k as f32 - pos);
            if x >= w || x + card_w <= 0.0 {
                continue;
            }
            if !cards.iter().any(|(at, _)| *at == k as usize) {
                cards.push((k as usize, recent_card(t, &s.recents[k as usize], cw, ch)));
            }
            let card = &cards.iter().find(|(at, _)| *at == k as usize).expect("the card was just kept or made").1;
            let (ix, iy) = (x as i32, card_y as i32);
            let pad = shadow.pad as i32;
            c.lay(&shadow.top, ix - pad, iy - pad, 1.0);
            c.lay(&shadow.bottom, ix - pad, iy + ch as i32, 1.0);
            c.lay(&shadow.left, ix - pad, iy, 1.0);
            c.lay(&shadow.right, ix + cw as i32, iy, 1.0);
            c.lay_rounded(card, ix, iy, m.card_radius);
        }
        drop(cards);
        // Each card's name sits above it, like the phone's own overview.
        // Names of cards behind the front one stop where the next card's
        // strip starts, so the labels never run into one another.
        for k in (first..=last).rev() {
            if k < 0 || k >= n as i32 {
                continue;
            }
            let rel = k as f32 - pos;
            let x = focus_x + offset(rel);
            if x >= w || x + card_w <= 0.0 {
                continue;
            }
            let start = x + m.dp(2.0);
            let width = if rel > 0.0 {
                let front_x = focus_x + offset(rel - 1.0);
                (front_x - start).max(0.0)
            } else {
                (card_w - m.dp(8.0)).max(0.0)
            };
            if width <= 0.0 {
                continue;
            }
            let recent = &s.recents[k as usize];
            let name = if recent.title.is_empty() {
                l.among("页面", "頁面", "Page")
            } else {
                recent.title.as_str()
            };
            c.text_vc(&f.heading, name, start, card_y - m.dp(23.0), m.dp(13.0), t.pal.text, Some(width));
        }
        if resting {
            let front = resting_focus.min(n - 1);
            // The front card owns its whole rectangle; each older card owns
            // only the strip the next card in front leaves showing.
            hits.push(Hit {
                rect: Rect::new(focus_x, card_y, card_w, card_h),
                action: Action::RecentPick(front),
            });
            for k in front + 1..n.min(front + 3) {
                let x = focus_x + offset((k - front) as f32);
                let front_x = focus_x + offset((k - front - 1) as f32);
                let x0 = x.max(0.0);
                let x1 = (x + card_w).min(front_x).max(x0);
                if x1 <= x0 {
                    continue;
                }
                hits.push(Hit { rect: Rect::new(x0, card_y, x1 - x0, card_h), action: Action::RecentPick(k) });
            }
        }
    }
    if n > 0 {
        let clear_w = (w - 2.0 * m.margin).min(m.dp(210.0));
        let clear_x = (w - clear_w) / 2.0;
        c.fill_round_rect(clear_x, clear_y, clear_w, clear_h, clear_h / 2.0, t.pal.card);
        c.text_center(&f.heading, clear, w / 2.0, clear_y + clear_h / 2.0, m.sub_px, t.pal.text);
        hits.push(Hit { rect: Rect::new(clear_x, clear_y, clear_w, clear_h), action: Action::RecentClear });
    }
    Menu { canvas: c, at: (0, 0), hits, outside_closes: false }
}

/// The entries the new home page lays out itself, rather than leaving them
/// to the sections below.
fn home_fixed(entry: Entry) -> bool {
    matches!(
        entry,
        Entry::Install
            | Entry::Backup
            | Entry::Restore
            | Entry::Reboot
            | Entry::Mount
            | Entry::Decrypt
            | Entry::Advanced
            | Entry::Settings
            | Entry::Wipe
    )
}

/// The line under the four quick tiles.
fn home_quick_sub(entry: Entry, l: Lang) -> &'static str {
    match entry {
        Entry::Install => l.among("刷入 zip 包", "刷入 zip 包", "Flash zip packages"),
        Entry::Backup => l.among("分区与数据", "分區與資料", "Partitions and data"),
        Entry::Restore => l.among("从备份还原", "從備份還原", "Restore from backup"),
        Entry::Reboot => l.among("系统 / recovery", "系統 / recovery", "System / recovery"),
        _ => "",
    }
}

/// The battery in the home summary: an outline with the charged part
/// filled, and the terminal on its right; no bolt, the words beside it say
/// whether it charges.
fn home_battery(c: &mut Canvas, t: &Theme, x: f32, y: f32, level: u8) {
    let m = &t.m;
    let (w, h) = (m.dp(22.0), m.dp(12.0));
    let stroke = m.dp(1.6);
    c.stroke_round_rect(x, y, w, h, h / 2.0, stroke, t.pal.accent);
    let pad = m.dp(2.6);
    let inner_w = (w - pad * 2.0).max(0.0);
    let inner_h = (h - pad * 2.0).max(0.0);
    let ratio = (level as f32 / 100.0).clamp(0.0, 1.0);
    if ratio > 0.0 {
        c.fill_round_rect(
            x + pad,
            y + pad,
            (inner_w * ratio).max(inner_h),
            inner_h,
            inner_h / 2.0,
            t.pal.accent,
        );
    }
    c.fill_round_rect(
        x + w + m.dp(0.5),
        y + (h - m.dp(5.0)) / 2.0,
        m.dp(2.5),
        m.dp(5.0),
        m.dp(0.8),
        t.pal.accent,
    );
}

/// The device summary at the top of the home page: the phone, its system,
/// the charge and the storage room, in one card.
fn home_summary(c: &mut Canvas, t: &Theme, f: &Fonts, i: &DeviceInfo, l: Lang, top: f32) -> Rect {
    let m = &t.m;
    let x = m.margin;
    let w = m.w as f32 - m.margin * 2.0;
    let h = m.dp(134.0);
    c.fill_round_rect(x, top, w, h, m.card_radius, t.pal.card);
    let (left, right) = (x + m.inner, x + w - m.inner);
    let version = format!("Skyward {VERSION}");
    let vpx = m.dp(14.0);
    let vw = c.text_width(&f.body, &version, vpx);
    c.text_top(
        &f.heading,
        &i.model,
        left,
        top + m.dp(20.0),
        m.dp(21.0),
        t.pal.text,
        Some((right - left - vw - m.dp(10.0)).max(m.dp(40.0))),
    );
    c.text_top(
        &f.body,
        &version,
        right - vw,
        top + m.dp(20.0),
        vpx,
        t.pal.subtitle,
        None,
    );
    let sub = match &i.os_version {
        Some(v) => format!("{} · {v}", i.codename),
        None => i.codename.clone(),
    };
    c.text_top(
        &f.body,
        &sub,
        left,
        top + m.dp(48.0),
        m.dp(15.0),
        t.pal.subtitle,
        Some(right - left),
    );

    if let Some(b) = &i.battery {
        let cy = top + m.dp(80.0);
        home_battery(c, t, left, cy - m.dp(6.0), b.level);
        let level = format!("{}%", b.level);
        let px = m.dp(16.0);
        c.text_top(
            &f.heading,
            &level,
            left + m.dp(30.0),
            top + m.dp(74.0),
            px,
            t.pal.text,
            None,
        );
        let lw = c.text_width(&f.heading, &level, px);
        let charge = fmt::charge(l, b.charge);
        c.text_top(
            &f.heading,
            charge,
            left + m.dp(30.0) + lw + m.dp(6.0),
            top + m.dp(74.0),
            px,
            t.pal.accent,
            None,
        );
        if let Some(temp) = b.temp {
            let text = fmt::celsius(temp);
            let tw = c.text_width(&f.body, &text, m.dp(15.0));
            c.text_top(
                &f.body,
                &text,
                right - tw,
                top + m.dp(74.0),
                m.dp(15.0),
                t.pal.subtitle,
                None,
            );
        }
    }

    c.text_top(
        &f.body,
        l.among("存储空间", "儲存空間", "Storage"),
        left,
        top + m.dp(101.0),
        m.dp(15.0),
        t.pal.subtitle,
        None,
    );
    if let Some(storage) = &i.storage {
        if let Some(text) = fmt::storage_used(storage).map(|text| text.replace('/', " / ")) {
            let tw = c.text_width(&f.body, &text, m.dp(15.0));
            c.text_top(
                &f.body,
                &text,
                right - tw,
                top + m.dp(101.0),
                m.dp(15.0),
                t.pal.subtitle,
                None,
            );
        }
        let (bar_x, bar_y, bar_h) = (left, top + m.dp(120.0), m.dp(6.0));
        let bar_w = right - left;
        c.fill_round_rect(bar_x, bar_y, bar_w, bar_h, bar_h / 2.0, t.pal.track);
        if let Some(free) = storage.free {
            let used = storage.total.saturating_sub(free);
            let ratio = (used as f32 / storage.total.max(1) as f32).clamp(0.0, 1.0);
            if ratio > 0.0 {
                c.fill_round_rect(
                    bar_x,
                    bar_y,
                    (bar_w * ratio).max(bar_h),
                    bar_h,
                    bar_h / 2.0,
                    t.pal.accent,
                );
            }
        }
    }
    Rect::new(x, top, w, h)
}

/// One of the four quick tiles: its fill, its icon tile, its name and the
/// line under it.
#[allow(clippy::too_many_arguments)]
fn home_quick_tile(
    c: &mut Canvas,
    t: &Theme,
    f: &Fonts,
    l: Lang,
    entry: Entry,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    primary: bool,
    active: bool,
) {
    let m = &t.m;
    let fill = if primary { t.pal.accent } else { t.pal.card };
    c.fill_round_rect(x, y, w, h, m.dp(18.0), fill);
    let (ix, iy, size) = (x + m.dp(15.0), y + m.dp(15.0), m.dp(39.0));
    let (back, ink) = if primary {
        (t.pal.bg, t.pal.accent)
    } else {
        (home_quick_color(entry), Rgba::rgb(255, 255, 255))
    };
    c.fill_round_rect(ix, iy, size, size, m.dp(10.0), back);
    icons::glyph(
        c,
        entry.icon(),
        ix + size / 2.0,
        iy + size / 2.0,
        m.dp(22.0),
        ink,
    );
    let text = if primary {
        home_ink_on(t.pal.accent)
    } else {
        t.pal.text
    };
    let sub = if primary {
        text.with_alpha(200)
    } else {
        t.pal.subtitle
    };
    c.text_top(
        &f.heading,
        entry.name(l),
        x + m.dp(15.0),
        y + m.dp(74.0),
        m.dp(18.0),
        text,
        Some(w - m.dp(30.0)),
    );
    c.text_top(
        &f.body,
        home_quick_sub(entry, l),
        x + m.dp(15.0),
        y + m.dp(99.0),
        m.dp(13.0),
        sub,
        Some(w - m.dp(30.0)),
    );
    if active {
        c.stroke_round_rect(
            x + m.dp(1.5),
            y + m.dp(1.5),
            w - m.dp(3.0),
            h - m.dp(3.0),
            m.dp(18.0),
            m.dp(2.5),
            t.pal.accent,
        );
    }
}

/// One state tag under the device card. Returns where the next tag starts.
#[allow(clippy::too_many_arguments)]
fn home_tag(
    c: &mut Canvas,
    t: &Theme,
    f: &Fonts,
    x: f32,
    y: f32,
    h: f32,
    text: &str,
    back: Rgba,
    ink: Rgba,
    action: Action,
    out: &mut Vec<Hit>,
) -> f32 {
    let m = &t.m;
    let px = m.dp(13.0);
    let pad = m.dp(12.0);
    let w = c.text_width(&f.heading, text, px) + pad * 2.0;
    c.fill_round_rect(x, y, w, h, h / 2.0, back);
    c.text_vc(&f.heading, text, x + pad, y + h / 2.0, px, ink, None);
    out.push(Hit {
        rect: Rect::new(x, y, w, h),
        action,
    });
    x + w + m.dp(8.0)
}

/// The notices that ask for something: a low battery, an update waiting, a
/// restart into the other slot, tasks still running, or a system that did
/// not start. Drawn under the tags, a list of their own.
fn home_alerts(cx: &Ctx, c: &mut Canvas, y: f32) -> Option<(f32, Vec<Hit>)> {
    let (t, f, i, l) = (cx.t, cx.f, cx.info, cx.state.lang);
    let m = &t.m;
    let low = match i
        .battery
        .as_ref()
        .and_then(skyward_install::battery_refusal)
    {
        Some(Refusal::Battery { level, charging }) => Some(fmt::battery_low(l, level, charging)),
        _ => None,
    };
    let next = match (i.slot, &cx.state.boot_slots) {
        (Some(now), Some(Ok(slots))) if slots.active != now => {
            Some(fmt::next_boot(l, slots.active, now))
        }
        _ => None,
    };
    let running = crate::app::running_tasks(cx.state);
    let task_note: Option<String> = (!running.is_empty()).then(|| {
        let names: Vec<&str> = running.iter().map(|task| task.title(l)).collect();
        format!(
            "{} · {}",
            running.len(),
            names.join(l.among("、", "、", ", "))
        )
    });
    let mut rows = Vec::new();
    let mut opens = Vec::new();
    if let Some((title, note)) = &low {
        rows.push(
            Row::new(title)
                .icon(RED, Icon::Battery)
                .subtitle(note)
                .trail(Trail::None),
        );
        opens.push(None);
    }
    if let Some(note) = fmt::snapshot_note(l, &i.snapshot) {
        rows.push(
            Row::new(fmt::snapshot(l, &i.snapshot))
                .icon(ORANGE, Icon::Layers)
                .subtitle(note)
                .trail(Trail::Arrow),
        );
        opens.push(Some(Action::Open(Screen::Update)));
    }
    if let Some((title, note)) = &next {
        rows.push(
            Row::new(title)
                .icon(ORANGE, Icon::Power)
                .subtitle(note)
                .trail(Trail::Arrow),
        );
        opens.push(Some(Action::Open(Screen::Slot)));
    }
    if let Some(note) = &task_note {
        rows.push(
            Row::new(l.among("任务", "任務", "Tasks"))
                .icon(GREEN, Icon::Clock)
                .subtitle(note)
                .trail(Trail::Arrow),
        );
        opens.push(Some(Action::Open(Screen::Tasks)));
    }
    if cx.state.system_notice.is_some() {
        let why = l.pick(texts::home::TAP_TO_SEE_WHY);
        rows.push(
            Row::new(l.pick(texts::systems::SECOND_FAILED))
                .icon(RED, Icon::Systems)
                .subtitle(why)
                .trail(Trail::Arrow),
        );
        opens.push(Some(Action::Open(Screen::Systems)));
    }
    // What the recovery started without, each with the way to the log
    // that says why.
    for missing in &cx.state.missing {
        use texts::home::missing as said;
        let title = l.pick(match missing {
            Missing::Vibration => said::VIBRATION,
            Missing::Brightness => said::BRIGHTNESS,
            Missing::Settings => said::SETTINGS,
            Missing::Details => said::DETAILS,
        });
        rows.push(Row::new(title).icon(ORANGE, Icon::Log).subtitle(l.pick(said::WHY)).trail(Trail::Arrow));
        opens.push(Some(Action::Open(Screen::Logs)));
    }
    if rows.is_empty() {
        return None;
    }
    let list = widgets::list(c, t, f, y + m.card_gap, &rows);
    Some((
        list.bottom,
        list.rows
            .iter()
            .zip(opens)
            .filter_map(|(&rect, action)| action.map(|action| Hit { rect, action }))
            .collect(),
    ))
}

/// The home page the split-pane sidebar draws: every section and entry,
/// the way a tablet navigates its sidebar.
pub(crate) fn home_split(cx: &Ctx, active: Option<Screen>) -> Frame {
    let (t, f, i, l) = (cx.t, cx.f, cx.info, cx.state.lang);
    let m = &t.m;
    // A light home keeps the glass baseline's lavender field; a dark theme
    // or a split sidebar keeps the page's own ground.
    let field = if t.dark || active.is_some() { t.pal.bg } else { HOME_FIELD };
    let mut c = sheet(cx, if m.h < 1600 { m.h * 6 } else { m.h * 3 }, field);
    let mut out = Vec::new();
    let title = HOME_TITLE.to_string();
    let head = false;
    let top = m.dp(84.0);

    let card = home_summary(&mut c, t, f, i, l, top);
    if active == Some(Screen::About) {
        c.stroke_round_rect(
            card.x + m.dp(1.5),
            card.y + m.dp(1.5),
            card.w - m.dp(3.0),
            card.h - m.dp(3.0),
            m.card_radius,
            m.dp(2.5),
            t.pal.accent,
        );
    }
    // The version label doubles as the search button: the target home page
    // has no search bar, and this keeps search one touch away.
    let version = format!("Skyward {VERSION}");
    let vw = c.text_width(&f.body, &version, m.dp(14.0));
    out.push(Hit {
        rect: Rect::new(
            card.x + card.w - m.inner - vw - m.dp(8.0),
            top + m.dp(8.0),
            vw + m.dp(16.0),
            m.dp(36.0),
        ),
        action: Action::Open(Screen::Search),
    });
    out.push(Hit {
        rect: Rect::new(card.x, top + m.dp(48.0), card.w, m.dp(86.0)),
        action: Action::Open(Screen::About),
    });

    let y = top + m.dp(134.0);
    let tag_y = y + m.dp(7.0);
    let tag_h = m.dp(24.0);
    let mut tx = m.margin;
    if let Some(slot) = i.slot {
        let text = format!("{} {}", l.among("槽位", "槽位", "Slot"), slot.letter());
        tx = home_tag(
            &mut c,
            t,
            f,
            tx,
            tag_y,
            tag_h,
            &text,
            t.pal.badge,
            BLUE,
            Action::Open(Screen::Slot),
            &mut out,
        );
    }
    let status = fmt::data(l, &cx.state.data);
    tx = home_tag(
        &mut c,
        t,
        f,
        tx,
        tag_y,
        tag_h,
        status,
        t.pal.card,
        t.pal.text,
        Action::Open(Screen::Decrypt),
        &mut out,
    );
    if cx.state.offers(Screen::Systems) {
        let no_second = l.among("未安装", "未安裝", "Not installed");
        let text = match systems_value(cx) {
            Some(value) if value.as_str() == l.pick(texts::home::NO_SECOND_SYSTEM) => {
                no_second.to_string()
            }
            Some(value) => value,
            None => no_second.to_string(),
        };
        tx = home_tag(
            &mut c,
            t,
            f,
            tx,
            tag_y,
            tag_h,
            &text,
            t.pal.badge,
            t.pal.accent,
            Action::Open(Screen::Systems),
            &mut out,
        );
    }
    let _ = tx;

    let mut after = tag_y + tag_h;
    let mut had_alerts = false;
    if let Some((bottom, hits)) = home_alerts(cx, &mut c, after) {
        out.extend(hits);
        after = bottom;
        had_alerts = true;
    }
    if let Some(w) = &cx.state.wlan {
        let gap = if !had_alerts { m.dp(19.0) } else { m.card_gap };
        let row = Row::new(l.pick(texts::page::WLAN))
            .icon(BLUE, Icon::Wlan)
            .trail(Trail::Value(fmt::wlan_value(l, w)));
        let list = if active == Some(Screen::Wlan) {
            widgets::list_active(&mut c, t, f, after + gap, &[row], Some(0))
        } else {
            widgets::list(&mut c, t, f, after + gap, &[row])
        };
        out.extend(hits(&list.rows, &[Action::Open(Screen::Wlan)]));
        after = list.bottom;
    }
    {
        let gap = if cx.state.wlan.is_some() {
            m.card_gap
        } else if !had_alerts {
            m.dp(19.0)
        } else {
            m.card_gap
        };
        let value = match &cx.state.cellular {
            Cellular::Off => l.among("已关闭", "已關閉", "Off"),
            Cellular::Starting => l.among("启动中", "啟動中", "Starting"),
            Cellular::On(_) if cx.state.cellular_link.connected => l.among("已连接", "已連線", "Connected"),
            Cellular::On(_) => l.among("已打开", "已開啟", "On"),
            Cellular::Stopping => l.among("停止中", "停止中", "Stopping"),
            Cellular::Failed(_) => l.among("失败", "失敗", "Failed"),
        };
        let row = Row::new(l.among("移动数据", "移動數據", "Mobile data"))
            .icon(GREEN, Icon::Phone)
            .trail(Trail::Value(value));
        let list = if active == Some(Screen::Cellular) {
            widgets::list_active(&mut c, t, f, after + gap, &[row], Some(0))
        } else {
            widgets::list(&mut c, t, f, after + gap, &[row])
        };
        out.extend(hits(&list.rows, &[Action::Open(Screen::Cellular)]));
        after = list.bottom;
    }

    let groups_only = active.is_none();
    let quick_y = after + m.card_gap;
    let tile_w = (m.w as f32 - m.margin * 2.0 - m.card_gap) / 2.0;
    let tile_h = m.dp(118.0);
    for (at, entry) in [Entry::Install, Entry::Backup, Entry::Restore, Entry::Reboot]
        .into_iter()
        .enumerate()
    {
        let (col, row) = (at % 2, at / 2);
        let x = m.margin + (tile_w + m.card_gap) * col as f32;
        let y = quick_y + (tile_h + m.card_gap) * row as f32;
        home_quick_tile(
            &mut c,
            t,
            f,
            l,
            entry,
            x,
            y,
            tile_w,
            tile_h,
            entry == Entry::Install,
            active == Some(entry.screen()),
        );
        out.push(Hit {
            rect: Rect::new(x, y, tile_w, tile_h),
            action: entry.action(),
        });
    }
    let mut after = quick_y + tile_h * 2.0 + m.card_gap;
    let fixed = crate::app::fixed_actions();
    if groups_only {
        let note = l.among(format!("{} 项", fixed.len()), format!("{} 項", fixed.len()), format!("{} items", fixed.len()));
        let y = after + m.card_gap;
        let bottom = home_group_header(&mut c, t, f, y, home_fixed_group_label(l), &note);
        out.push(Hit {
            rect: Rect::new(m.margin, y, m.w as f32 - 2.0 * m.margin, bottom - y),
            action: Action::HomeGroup(HomeGroupId::Fixed),
        });
        after = bottom;
    } else {
        let mut rows = Vec::new();
        let mut acts = Vec::new();
        let mut screens = Vec::new();
        for entry in fixed {
            let mut row = Row::new(entry.name(l)).icon(entry.color(), entry.icon());
            if entry == Entry::Decrypt {
                row = row.trail(Trail::Value(fmt::data(l, &cx.state.data)));
            }
            rows.push(row);
            acts.push(entry.action());
            screens.push(entry.screen());
        }
        let at = screens.iter().position(|&screen| active == Some(screen));
        let list = if let Some(at) = at {
            widgets::list_active(&mut c, t, f, after + m.card_gap, &rows, Some(at))
        } else {
            widgets::list(&mut c, t, f, after + m.card_gap, &rows)
        };
        out.extend(hits(&list.rows, &acts));
        after = list.bottom;
    }

    for (index, section) in crate::app::default_sections().iter().enumerate() {
        let entries: Vec<Entry> = section
            .entries
            .iter()
            .copied()
            .filter(|entry| !home_fixed(*entry) && cx.state.offers(entry.screen()))
            .collect();
        if entries.is_empty() {
            continue;
        }
        let heading = if section.name.is_empty() {
            l.among("更多", "更多", "More")
        } else {
            crate::app::section_name(l, &section.name)
        };
        if groups_only {
            let note = l.among(format!("{} 项", entries.len()), format!("{} 項", entries.len()), format!("{} items", entries.len()));
            let y = after + m.card_gap;
            let bottom = home_group_header(&mut c, t, f, y, heading, &note);
            out.push(Hit {
                rect: Rect::new(m.margin, y, m.w as f32 - 2.0 * m.margin, bottom - y),
                action: Action::HomeGroup(HomeGroupId::Section(index)),
            });
            after = bottom;
            continue;
        }
        let top = widgets::section(&mut c, t, f, after, heading);
        let rows: Vec<Row> = entries
            .iter()
            .map(|entry| Row::new(entry.name(l)).icon(entry.color(), entry.icon()))
            .collect();
        let acts: Vec<Action> = entries.iter().map(|entry| entry.action()).collect();
        let screens: Vec<Screen> = entries.iter().map(|entry| entry.screen()).collect();
        let at = screens.iter().position(|&screen| active == Some(screen));
        let list = if let Some(at) = at {
            widgets::list_active(&mut c, t, f, top, &rows, Some(at))
        } else {
            widgets::list(&mut c, t, f, top, &rows)
        };
        out.extend(hits(&list.rows, &acts));
        after = list.bottom + m.card_gap;
    }

    let height = fitted(t, after);
    let menu = if groups_only {
        let data_text = fmt::data(l, &cx.state.data);
        cx.state.home_group.and_then(|group| match group {
            HomeGroupId::Fixed => Some(home_group_menu(
                t,
                f,
                l,
                home_fixed_group_label(l),
                &fixed,
                group,
                data_text,
            )),
            HomeGroupId::Section(at) => {
                let sections = crate::app::default_sections();
                let section = sections.get(at)?;
                let entries: Vec<Entry> = section
                    .entries
                    .iter()
                    .copied()
                    .filter(|entry| !home_fixed(*entry) && cx.state.offers(entry.screen()))
                    .collect();
                if entries.is_empty() {
                    return None;
                }
                let heading = if section.name.is_empty() {
                    l.among("更多", "更多", "More")
                } else {
                    crate::app::section_name(l, &section.name)
                };
                Some(home_group_menu(t, f, l, heading, &entries, group, data_text))
            }
            // The split sidebar lists every entry itself; it has no
            // more-tools pop-up.
            HomeGroupId::More => None,
        })
    } else {
        None
    };
    let mut frame = Frame::new(t, c.crop_height(height), out, title, top);
    frame.header = head;
    frame.back = false;
    frame.fold = None;
    frame.menu = menu;
    frame
}

/// The recovery home page, the dashboard the madrid build draws.
pub fn home(cx: &Ctx) -> Frame {
    home_with_active(cx, None)
}

/// [`home`] with `active` screen highlighted for split-pane navigation sidebars.
pub fn home_with_active(cx: &Ctx, active: Option<Screen>) -> Frame {
    if active.is_some() {
        return home_split(cx, active);
    }
    let (t, f, i, l) = (cx.t, cx.f, cx.info, cx.state.lang);
    let fixed_wallpaper = cx.state.wallpaper != 0;
    let mut c = if fixed_wallpaper { clear_long_page(cx) } else { long_page(cx) };
    let mut out = Vec::new();
    // No home title setting any more: the cards start right under the
    // status bar.
    let head = false;
    let title = HOME_TITLE.to_string();
    let top = t.m.dp(84.0);
    let cards_top = top;

    let sub = match &i.os_version {
        Some(v) => format!("{} · {v}", i.codename),
        None => i.codename.clone(),
    };
    // Under the phone's name the card holds only what asks for something to
    // be done: a battery too low to install on, an update waiting to merge,
    // and a restart into the slot the system does not run from now.
    let low = match i.battery.as_ref().and_then(skyward_install::battery_refusal) {
        Some(Refusal::Battery { level, charging }) => Some(fmt::battery_low(l, level, charging)),
        _ => None,
    };
    let next = match (i.slot, &cx.state.boot_slots) {
        (Some(now), Some(Ok(slots))) if slots.active != now => Some(fmt::next_boot(l, slots.active, now)),
        _ => None,
    };
    let mut rows = Vec::new();
    let mut opens = Vec::new();
    if let Some((title, note)) = &low {
        rows.push(Row::new(title).icon(RED, Icon::Battery).subtitle(note).trail(Trail::None));
        opens.push(None);
    }
    if let Some(note) = fmt::snapshot_note(l, &i.snapshot) {
        rows.push(Row::new(fmt::snapshot(l, &i.snapshot)).icon(ORANGE, Icon::Layers).subtitle(note).trail(Trail::Arrow));
        opens.push(Some(Action::Open(Screen::Update)));
    }
    if let Some((title, note)) = &next {
        rows.push(Row::new(title).icon(ORANGE, Icon::Power).subtitle(note).trail(Trail::Arrow));
        opens.push(Some(Action::Open(Screen::Slot)));
    }
    if cx.state.system_notice.is_some() {
        let why = l.pick(texts::home::TAP_TO_SEE_WHY);
        rows.push(Row::new(l.pick(texts::systems::SECOND_FAILED)).icon(RED, Icon::Systems).subtitle(why).trail(Trail::Arrow));
        opens.push(Some(Action::Open(Screen::Systems)));
    }
    // What the recovery started without, each with the way to the log
    // that says why.
    for missing in &cx.state.missing {
        use texts::home::missing as said;
        let title = l.pick(match missing {
            Missing::Vibration => said::VIBRATION,
            Missing::Brightness => said::BRIGHTNESS,
            Missing::Settings => said::SETTINGS,
            Missing::Details => said::DETAILS,
        });
        rows.push(Row::new(title).icon(ORANGE, Icon::Log).subtitle(l.pick(said::WHY)).trail(Trail::Arrow));
        opens.push(Some(Action::Open(Screen::Logs)));
    }
    // ---- Card-style home: neutral graphite cards on the theme's own ground.
    // No decorative glow: hierarchy comes from the card sizes, the strong
    // accent slab for Install, and the quiet hairline grid below it.
    let m = &t.m;
    let x = m.margin;
    let w = m.w as f32 - x * 2.0;
    let r_card = m.dp(16.0);
    let hair = m.dp(0.67);
    let accent = t.pal.accent;
    let bright = 0.2126 * accent.r as f32 + 0.7152 * accent.g as f32 + 0.0722 * accent.b as f32;
    let on_accent = if bright > 150.0 { Rgba::rgb(7, 14, 11) } else { Rgba::rgb(255, 255, 255) };
    let edge = mix(t.pal.card, t.pal.text, if t.dark { 0.10 } else { 0.08 });
    let hairline = mix(t.pal.card, t.pal.text, if t.dark { 0.12 } else { 0.10 });
    let tile = mix(t.pal.card, t.pal.text, if t.dark { 0.025 } else { 0.02 });
    let tile_edge = mix(tile, t.pal.text, if t.dark { 0.08 } else { 0.07 });
    let pad = m.dp(16.67);

    // ===== compact top row: device card + battery card =====
    let top_gap = m.dp(6.67);
    let th = m.dp(126.67);
    let left_w = (w - top_gap) * 0.6197;
    let right_x = x + left_w + top_gap;
    let right_w = w - top_gap - left_w;
    let left_pad = m.dp(14.67);
    let lx = x + left_pad;
    let inner_x = x + pad;

    c.fill_round_rect(x, top, left_w, th, r_card, t.pal.card);
    c.stroke_round_rect(x, top, left_w, th, r_card, hair, edge);
    let version = format!("Skyward {VERSION}");
    c.text_vc(&f.body, &version, lx, top + m.dp(12.0), m.dp(8.0), t.pal.subtitle, None);
    c.text_vc(&f.strong, &i.model, lx, top + m.dp(30.67), m.dp(19.33), t.pal.text, Some(left_w - left_pad * 2.0));
    c.text_vc(&f.body, &sub, lx, top + m.dp(47.67), m.dp(9.0), t.pal.subtitle, Some(left_w - left_pad * 2.0));
    c.fill_rect(lx, top + m.dp(59.33), left_w - left_pad * 2.0, hair, hairline);

    c.text_vc(&f.body, l.pick(texts::specs::STORAGE), lx, top + m.dp(68.33), m.dp(8.33), t.pal.subtitle, None);
    let bar_w = left_w - left_pad * 2.0;
    if let Some((free, total)) = i.storage.as_ref().and_then(|s| s.free.map(|free| (free, s.total.max(1)))) {
        let text = format!("{} / {}", fmt::bytes(free), fmt::capacity(total));
        let vw = c.text_width(&f.body, &text, m.dp(8.33));
        c.text_vc(&f.body, &text, lx + bar_w - vw, top + m.dp(68.33), m.dp(8.33), t.pal.text, None);
        let bar_y = top + m.dp(78.67);
        let bar_h = m.dp(4.0);
        c.fill_round_rect(lx, bar_y, bar_w, bar_h, bar_h / 2.0, t.pal.track);
        let shown = (free as f32 / total as f32).clamp(0.0, 1.0);
        c.fill_round_rect(lx, bar_y, bar_w * shown, bar_h, bar_h / 2.0, accent);
    }

    let pill_y = top + m.dp(92.67);
    let pill_h = m.dp(15.33);
    let pill_px = m.dp(8.0);
    let mut pill_x = lx;
    let slot_text = i.slot.map(|slot| crate::texts::slot::named(l, slot.letter()));
    let data_text = fmt::data(l, &cx.state.data).to_string();
    let root_text = kernel_su_value(cx).unwrap_or_else(|| l.pick(crate::texts::kernel_su::NOT_INSTALLED).to_string());
    for (text, dot) in [
        (slot_text, accent),
        (Some(data_text), t.pal.text),
        (Some(root_text), accent),
    ] {
        if let Some(text) = text {
            let tw = c.text_width(&f.body, &text, pill_px);
            let pw = tw + m.dp(19.33);
            c.fill_round_rect(pill_x, pill_y, pw, pill_h, pill_h / 2.0, mix(t.pal.card, t.pal.text, 0.05));
            c.stroke_round_rect(pill_x, pill_y, pw, pill_h, pill_h / 2.0, hair, mix(t.pal.card, t.pal.text, 0.12));
            c.fill_circle(pill_x + m.dp(6.67), pill_y + pill_h / 2.0, m.dp(2.0), dot);
            c.text_vc(&f.body, &text, pill_x + m.dp(14.33), pill_y + pill_h / 2.0, pill_px, t.pal.text, None);
            pill_x += pw + m.dp(4.0);
        }
    }

    let na = "—".to_string();
    let health = i.battery.as_ref().and_then(|b| match (b.full, b.design) {
        (Some(full), Some(design)) if design > 0 => Some(format!("{}%", (full * 100 + design / 2) / design)),
        _ => None,
    }).unwrap_or_else(|| na.clone());
    let cycles = i.battery.as_ref().and_then(|b| b.cycles.map(|n| texts::specs::cycles(l, n))).unwrap_or_else(|| na.clone());
    let temp = i.battery.as_ref().and_then(|b| b.temp.map(fmt::celsius)).unwrap_or_else(|| na.clone());
    let voltage = i.battery.as_ref().and_then(|b| b.voltage.map(fmt::volts)).unwrap_or_else(|| na.clone());

    // the battery card: the ring, its two lines of health numbers
    c.fill_round_rect(right_x, top, right_w, th, r_card, t.pal.card);
    c.stroke_round_rect(right_x, top, right_w, th, r_card, hair, edge);
    c.text_vc(&f.body, l.pick(texts::about::BATTERY), right_x + m.dp(10.67), top + m.dp(12.0), m.dp(8.0), t.pal.subtitle, None);
    let ring_cx = right_x + right_w / 2.0;
    let ring_cy = top + m.dp(48.67);
    let ring_r = m.dp(20.67);
    let ring_t = m.dp(3.67);
    c.stroke_circle(ring_cx, ring_cy, ring_r, ring_t, t.pal.track);
    if let Some(b) = &i.battery {
        let level = b.level.min(100);
        let sweep = std::f32::consts::TAU * level as f32 / 100.0;
        if sweep > 0.0 {
            c.stroke_arc(ring_cx, ring_cy, ring_r, -std::f32::consts::FRAC_PI_2, sweep, ring_t, accent);
        }
        c.text_center(&f.heading, &format!("{level}%"), ring_cx, ring_cy - m.dp(4.0), m.dp(13.33), t.pal.text);
        c.text_center(&f.body, fmt::charge(l, b.charge), ring_cx, ring_cy + m.dp(9.0), m.dp(6.33), accent);
    } else {
        c.text_center(&f.heading, "--", ring_cx, ring_cy, m.dp(13.33), t.pal.subtitle);
    }
    let line1 = format!("{} {}  ·  {} {}", l.pick(texts::specs::HEALTH), health, l.pick(texts::specs::CHARGE_CYCLES), cycles);
    c.text_center_in(&f.body, &line1, ring_cx, top + m.dp(95.0), m.dp(8.33), mix(t.pal.text, t.pal.subtitle, 0.15), right_w - m.dp(16.0));
    let line2 = format!("{} {}  ·  {} {}", l.pick(texts::specs::TEMPERATURE), temp, l.pick(texts::specs::VOLTAGE), voltage);
    c.text_center_in(&f.body, &line2, ring_cx, top + m.dp(108.67), m.dp(8.33), mix(t.pal.text, t.pal.subtitle, 0.15), right_w - m.dp(16.0));
    let vw = c.text_width(&f.body, &version, m.dp(8.0));
    out.push(Hit { rect: Rect::new(lx - m.dp(4.0), top, vw + m.dp(16.0), m.dp(22.0)), action: Action::Open(Screen::Search) });
    out.push(Hit { rect: Rect::new(x, top + m.dp(20.0), w, th - m.dp(20.0)), action: Action::Open(Screen::About) });

    // one slim note card for the hardware, system and security facts
    let dy = top + th + m.dp(6.67);
    let dh = m.dp(53.33);
    let strip_bg = if t.dark { mix(t.pal.card, Rgba::rgb(0, 0, 0), 0.25) } else { t.pal.card };
    c.fill_round_rect(x, dy, w, dh, m.dp(10.67), strip_bg);
    c.stroke_round_rect(x, dy, w, dh, m.dp(10.67), hair, edge);
    let strip_pad = m.dp(14.67);
    let soc_text = soc(l, i).unwrap_or("—").to_string();
    let mut facts: Vec<String> = Vec::new();
    if let Some(ram) = i.ram_kib {
        facts.push(format!("{} RAM", fmt::ram(ram).replace(' ', "")));
    }
    if let (Some(screen), Some(panel)) = (i.screen, i.panel) {
        facts.push(format!("{screen:.1}″ {}×{}", panel.0, panel.1));
    }
    let hw_right = facts.join(" · ");
    c.text_vc(&f.heading, &soc_text, x + strip_pad, dy + m.dp(14.0), m.dp(8.67), mix(t.pal.text, t.pal.subtitle, 0.15), None);
    let hw_w = c.text_width(&f.body, &hw_right, m.dp(8.0));
    c.text_vc(&f.body, &hw_right, x + w - strip_pad - hw_w, dy + m.dp(14.0), m.dp(8.0), t.pal.subtitle, None);
    let mut sys_parts: Vec<String> = Vec::new();
    if let Some(android) = &i.android {
        sys_parts.push(format!("Android {android}"));
    }
    if let Some(p) = &i.security_patch {
        sys_parts.push(format!("{} {:04}-{:02}-{:02}", l.pick(texts::install::SECURITY_PATCH), p.year, p.month, p.day));
    }
    if let Some(kernel) = &i.kernel {
        sys_parts.push(format!("{} {}", l.pick(texts::specs::KERNEL_VERSION), kernel.split('-').next().unwrap_or(kernel)));
    }
    let sys_line = sys_parts.join(" · ");
    c.text_vc(&f.body, &sys_line, x + strip_pad, dy + m.dp(27.67), m.dp(8.33), mix(t.pal.text, t.pal.subtitle, 0.10), Some(w - strip_pad * 2.0));
    let mut sec_parts: Vec<String> = Vec::new();
    if let Some(unlocked) = i.boot.unlocked {
        sec_parts.push(format!("Bootloader {}", l.pick(if unlocked { texts::specs::UNLOCKED } else { texts::specs::LOCKED })));
    }
    if let Some(verified) = &i.boot.verified {
        sec_parts.push(format!("{} {}", l.pick(texts::specs::VERIFIED_BOOT), fmt::verified(l, verified)));
    }
    let sec_line = sec_parts.join(" · ");
    c.text_vc(&f.body, &sec_line, x + strip_pad, dy + m.dp(41.33), m.dp(8.33), accent, Some(w - strip_pad * 2.0));
    let mut y = dy + dh;

    // ===== install hero: big title, format chips, and a dark arrow button =====
    let install_y = y + m.dp(8.0);
    let install_h = m.dp(110.0);
    c.fill_round_rect(x, install_y, w, install_h, r_card, accent);
    c.stroke_round_rect(x + 1.0, install_y + 1.0, w - 2.0, install_h - 2.0, r_card - 1.0, hair, mix(accent, Rgba::rgb(255, 255, 255), 0.30));
    c.text_vc(&f.strong, l.pick(texts::page::INSTALL), inner_x, install_y + m.dp(33.67), m.dp(28.0), on_accent, None);
    c.text_vc(&f.body, l.pick(texts::home::TILE_INSTALL), inner_x, install_y + m.dp(61.0), m.dp(10.33), mix(on_accent, accent, 0.20), None);
    let mut chip_x = inner_x;
    let chip_y = install_y + m.dp(74.67);
    let chip_h = m.dp(15.33);
    for label in ["ZIP", "IMG", "OTA"] {
        let chip_px = m.dp(8.0);
        let tw = c.text_width(&f.body, label, chip_px);
        let cw = tw + m.dp(14.0);
        c.fill_round_rect(chip_x, chip_y, cw, chip_h, chip_h / 2.0, mix(accent, Rgba::rgb(0, 0, 0), 0.14));
        c.stroke_round_rect(chip_x, chip_y, cw, chip_h, chip_h / 2.0, hair, mix(accent, Rgba::rgb(0, 0, 0), 0.30));
        c.text_center(&f.body, label, chip_x + cw / 2.0, chip_y + chip_h / 2.0, chip_px, on_accent);
        chip_x += cw + m.dp(4.0);
    }
    let bs = m.dp(64.0);
    let bxx = x + w - m.dp(13.33) - bs;
    let byy = install_y + (install_h - bs) / 2.0;
    let icon_bg = mix(accent, Rgba::rgb(0, 0, 0), 0.82);
    c.fill_round_rect(bxx, byy, bs, bs, m.dp(18.67), icon_bg);
    c.stroke_round_rect(bxx, byy, bs, bs, m.dp(18.67), hair, mix(icon_bg, accent, 0.30));
    icons::glyph(&mut c, Icon::Install, bxx + bs / 2.0, byy + bs / 2.0, m.dp(34.67), mix(accent, Rgba::rgb(255, 255, 255), 0.35));
    out.push(Hit { rect: Rect::new(x, install_y, w, install_h), action: Action::Open(Screen::Install) });
    y = install_y + install_h + m.dp(8.0);

    // ===== three quiet action cards =====
    let ay = y;
    let ah = m.dp(104.0);
    let action_gap = m.dp(6.67);
    let cw = (w - action_gap * 2.0) / 3.0;
    let blue = Rgba::rgb(0x5c, 0x9b, 0xff);
    let green = Rgba::rgb(0x3d, 0xcd, 0x96);
    let amber = Rgba::rgb(0xf0, 0xaa, 0x55);
    let actions = [
        (l.pick(texts::page::BACKUP), l.pick(texts::home::TILE_BACKUP), Icon::Backup, blue, Screen::Backup),
        (l.pick(texts::page::RESTORE), l.pick(texts::home::TILE_RESTORE), Icon::Restore, green, Screen::Restore),
        (l.pick(texts::page::REBOOT), l.pick(texts::home::TILE_REBOOT), Icon::Power, amber, Screen::Reboot),
    ];
    for (k, (title, detail, icon, color, screen)) in actions.iter().enumerate() {
        let bx = x + (cw + action_gap) * k as f32;
        c.fill_round_rect(bx, ay, cw, ah, m.dp(13.33), t.pal.card);
        c.stroke_round_rect(bx, ay, cw, ah, m.dp(13.33), hair, edge);
        let icx = bx + m.dp(27.33);
        let icy = ay + m.dp(26.33);
        c.fill_circle(icx, icy, m.dp(16.0), mix(t.pal.card, *color, if t.dark { 0.20 } else { 0.13 }));
        icons::glyph(&mut c, *icon, icx, icy, m.dp(17.0), *color);
        widgets::chevron(&mut c, t, bx + cw - m.dp(18.0), ay + m.dp(26.0), t.pal.chevron);
        c.text_vc(&f.heading, title, bx + m.dp(11.33), ay + m.dp(68.67), m.dp(15.33), t.pal.text, None);
        c.text_vc(&f.body, detail, bx + m.dp(11.33), ay + m.dp(87.33), m.dp(9.0), t.pal.subtitle, None);
        out.push(Hit { rect: Rect::new(bx, ay, cw, ah), action: Action::Open(*screen) });
    }
    y = ay + ah + m.dp(20.0);

    if !rows.is_empty() {
        let alerts = widgets::list_active(&mut c, t, f, y, &rows, None);
        for (&rect, open) in alerts.rows.iter().zip(&opens) {
            if let Some(action) = open {
                out.push(Hit { rect, action: *action });
            }
        }
        y = alerts.bottom + m.card_gap;
    }

    // ===== tools, a quiet 2-column grid inside one card =====
    let mut tools: Vec<(String, Icon, Option<String>, Action, Rgba)> = Vec::new();
    if let Some(wl) = &cx.state.wlan {
        tools.push((l.pick(texts::page::WLAN).to_string(), Icon::Wlan, Some(fmt::wlan_value(l, wl).to_string()), Action::Open(Screen::Wlan), accent));
    }
    let starts = systems_value(cx);
    if cx.state.offers(Screen::Systems) {
        tools.push((l.pick(texts::page::DUAL_BOOT).to_string(), Icon::Systems, starts.clone(), Action::Open(Screen::Systems), accent));
    }
    // Ace 6: the mobile-data page, with the SIM switches and the live
    // signal, is a tool of its own here.
    let cellular = match &cx.state.cellular {
        Cellular::Off => l.among("已关闭", "已關閉", "Off"),
        Cellular::Starting => l.among("启动中", "啟動中", "Starting"),
        Cellular::On(_) if cx.state.cellular_link.connected => l.among("已连接", "已連線", "Connected"),
        Cellular::On(_) => l.among("已打开", "已開啟", "On"),
        Cellular::Stopping => l.among("停止中", "停止中", "Stopping"),
        Cellular::Failed(_) => l.among("失败", "失敗", "Failed"),
    };
    tools.push((
        l.among("移动数据", "移動數據", "Mobile data").to_string(),
        Icon::Phone,
        Some(cellular.to_string()),
        Action::Open(Screen::Cellular),
        GREEN,
    ));
    tools.push((
        l.pick(texts::page::BROWSER).to_string(),
        Icon::Globe,
        None,
        Action::Open(Screen::BrowserPage),
        BLUE,
    ));
    tools.push((
        l.pick(texts::page::MEDIA).to_string(),
        Icon::Media,
        None,
        Action::Open(Screen::Media),
        PURPLE,
    ));
    tools.push((l.pick(texts::page::MOUNT).to_string(), Icon::Mount, None, Action::Open(Screen::Mount), t.pal.subtitle));
    tools.push((l.pick(texts::page::DECRYPT).to_string(), Icon::Lock, Some(fmt::data(l, &cx.state.data).to_string()), Action::Open(Screen::Decrypt), accent));
    tools.push((l.pick(texts::page::ADVANCED).to_string(), Icon::More, None, Action::Open(Screen::Advanced), t.pal.subtitle));
    tools.push((l.pick(texts::page::SETTINGS).to_string(), Icon::Gear, None, Action::Open(Screen::Settings), t.pal.subtitle));
    tools.push((l.pick(texts::page::WIPE).to_string(), Icon::Wipe, None, Action::Open(Screen::Wipe), t.pal.danger));
    // Everything else the Ace 6 tree can open, in the order the home
    // layout page holds it: a pop-up, the way the older home page opened
    // its sections.
    tools.push((
        l.pick(texts::page::MORE_TOOLS).to_string(),
        Icon::More,
        None,
        Action::HomeGroup(HomeGroupId::More),
        t.pal.subtitle,
    ));

    let tools_y = y;
    let cell_x = x + m.dp(8.0);
    let cell_gap = m.dp(6.0);
    let cell_w = (w - m.dp(16.0) - cell_gap) / 2.0;
    let cell_h = m.dp(78.67);
    let grid_rows = (tools.len() + 1) / 2;
    let tools_h = m.dp(32.0) + grid_rows as f32 * cell_h + grid_rows.saturating_sub(1) as f32 * cell_gap + m.dp(8.0);
    let tools_bg = if t.dark { mix(t.pal.card, Rgba::rgb(0, 0, 0), 0.25) } else { t.pal.card };
    c.fill_round_rect(x, tools_y, w, tools_h, r_card, tools_bg);
    c.stroke_round_rect(x, tools_y, w, tools_h, r_card, hair, edge);
    c.text_vc(&f.heading, l.pick(texts::page::TOOLS), x + pad, tools_y + m.dp(17.0), m.dp(10.0), mix(t.pal.text, t.pal.subtitle, 0.2), None);
    let count_text = format!("{}", tools.len());
    let count_w = c.text_width(&f.body, &count_text, m.dp(8.0));
    c.text_vc(&f.body, &count_text, x + w - pad - count_w, tools_y + m.dp(17.0), m.dp(8.0), t.pal.value, None);

    let cell_y0 = tools_y + m.dp(32.0);
    for (k, (title, icon, value, action, tint)) in tools.iter().enumerate() {
        let col = k % 2;
        let row = k / 2;
        let tx = cell_x + (cell_w + cell_gap) * col as f32;
        let ty = cell_y0 + (cell_h + cell_gap) * row as f32;
        let active_tile = active.is_some_and(|a| *action == Action::Open(a));
        let tile_fill = if active_tile { mix(tile, accent, 0.10) } else { tile };
        let tile_stroke = if active_tile { accent } else { tile_edge };
        c.fill_round_rect(tx, ty, cell_w, cell_h, m.dp(10.0), tile_fill);
        c.stroke_round_rect(tx, ty, cell_w, cell_h, m.dp(10.0), hair, tile_stroke);
        let icx = tx + m.dp(21.0);
        let icy = ty + cell_h / 2.0;
        c.fill_circle(icx, icy, m.dp(14.0), mix(tile, *tint, if t.dark { 0.22 } else { 0.12 }));
        let gsize = match icon {
            Icon::Wlan => m.dp(18.67),
            Icon::Gear => m.dp(13.33),
            _ => m.dp(15.33),
        };
        icons::glyph(&mut c, *icon, icx, icy, gsize, *tint);
        let ink = if *action == Action::Open(Screen::Wipe) { t.pal.danger } else { t.pal.text };
        let value_px = m.dp(9.0);
        let mut vw = 0.0;
        if let Some(value) = value {
            vw = c.text_width(&f.body, value, value_px);
            c.text_vc(&f.body, value, tx + cell_w - m.dp(22.0) - vw, icy, value_px, t.pal.subtitle, None);
        }
        let title_max = (cell_w - m.dp(42.67) - m.dp(22.0) - vw - if vw > 0.0 { m.dp(4.0) } else { 0.0 }).max(m.dp(20.0));
        c.text_vc(&f.heading, &title, tx + m.dp(42.67), icy, m.dp(14.33), ink, Some(title_max));
        widgets::chevron(&mut c, t, tx + cell_w - m.dp(12.0), icy, t.pal.chevron);
        out.push(Hit { rect: Rect::new(tx, ty, cell_w, cell_h), action: *action });
    }

    let footer_y = tools_y + tools_h + m.dp(8.0);
    c.text_center(&f.body, &format!("Skyward Recovery {VERSION}"), x + w / 2.0, footer_y, m.dp(8.0), t.pal.value);
    let bottom = footer_y + m.dp(10.0);
    // A pop-up over the home page: the "More tools" list, or a group an
    // older home page or a test opened. Its entries follow the arrangement
    // the home layout page keeps.
    let data_text = fmt::data(l, &cx.state.data).to_string();
    let menu = if cx.state.recents_open {
        Some(recents_menu(t, f, cx.state, l))
    } else {
        cx.state.home_group.and_then(|group| {
            let (heading, entries): (String, Vec<Entry>) = match group {
                HomeGroupId::Fixed => (
                    home_fixed_group_label(l).to_string(),
                    crate::app::fixed_actions()
                        .into_iter()
                        .filter(|entry| cx.state.offers(entry.screen()))
                        .collect(),
                ),
                HomeGroupId::Section(at) => {
                    let sections = crate::app::default_sections();
                    let section = sections.get(at)?;
                    let entries: Vec<Entry> = section
                        .entries
                        .iter()
                        .copied()
                        .filter(|entry| !home_fixed(*entry) && cx.state.offers(entry.screen()))
                        .collect();
                    if entries.is_empty() {
                        return None;
                    }
                    let heading = if section.name.is_empty() {
                        l.among("更多", "更多", "More")
                    } else {
                        crate::app::section_name(l, &section.name)
                    };
                    (heading.to_string(), entries)
                }
                HomeGroupId::More => (
                    l.pick(texts::page::MORE_TOOLS).to_string(),
                    crate::app::flattened(&crate::app::default_sections())
                        .into_iter()
                        .filter(|entry| !home_on_page(*entry) && cx.state.offers(entry.screen()))
                        .collect(),
                ),
            };
            if entries.is_empty() {
                return None;
            }
            Some(home_group_menu(t, f, l, &heading, &entries, group, &data_text))
        })
    };
    // However little it holds, the page scrolls far enough to fold its bar away.
    let height = fitted(t, bottom);
    let mut frame = Frame::new(t, c.crop_height(height), out, title, cards_top);
    frame.header = head;
    frame.back = false;
    frame.fold = None;
    frame.fixed_wallpaper = fixed_wallpaper;
    if fixed_wallpaper {
        frame.bg = home_wallpaper_base(cx.state.wallpaper);
    }
    frame.menu = menu;
    frame
}

/// The base colour of one of the home wallpapers, behind its art.
fn home_wallpaper_base(which: u8) -> Rgba {
    match which {
        1 => Rgba::rgb(0x0b, 0x14, 0x20),
        2 => Rgba::rgb(0x0b, 0x0d, 0x14),
        3 => Rgba::rgb(0x0b, 0x0b, 0x0d),
        _ => Rgba::rgb(0x0b, 0x0b, 0x0d),
    }
}

/// The entries the home page draws itself, so the "More tools" list keeps
/// only the others.
fn home_on_page(entry: Entry) -> bool {
    matches!(
        entry,
        Entry::Install
            | Entry::Backup
            | Entry::Restore
            | Entry::Reboot
            | Entry::Browser
            | Entry::Mount
            | Entry::Decrypt
            | Entry::Advanced
            | Entry::Settings
            | Entry::Wipe
    )
}

/// Draw a centered, wrapped media message; returns the next line's top.
fn media_message(c: &mut Canvas, f: &Fonts, text: &str, cx: f32, top: f32, max_w: f32, px: f32, color: Rgba) -> f32 {
    let pitch = px * 1.45;
    let lines = widgets::wrap(c, &f.body, text, px, max_w);
    for (index, line) in lines.iter().enumerate() {
        c.text_center(&f.body, line, cx, top + px + index as f32 * pitch, px, color);
    }
    top + px + lines.len() as f32 * pitch
}

fn media_time(ms: i64) -> String {
    let seconds = ms.max(0) / 1000;
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

fn media_play_icon(c: &mut Canvas, cx: f32, cy: f32, size: f32, playing: bool, color: Rgba) {
    if playing {
        let w = size * 0.26;
        let h = size * 0.56;
        let gap = size * 0.16;
        c.fill_round_rect(cx - gap / 2.0 - w, cy - h / 2.0, w, h, w * 0.36, color);
        c.fill_round_rect(cx + gap / 2.0, cy - h / 2.0, w, h, w * 0.36, color);
    } else {
        c.fill_convex(
            &[
                (cx - size * 0.23, cy - size * 0.36),
                (cx + size * 0.34, cy),
                (cx - size * 0.23, cy + size * 0.36),
            ],
            color,
        );
    }
}

/// The AERA Media library: its count and preparation line, then the
/// two-column (or four-column landscape) cards of music and video. Video
/// cards get one lazy preview at a time, loaded by `App::media_tick`.
pub fn media(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let media = &s.media;
    let title = l.pick(texts::media::TITLE);
    let grid = crate::app::media_grid(t);
    let subtitle_y = m.content_top;
    let status_y = m.content_top + m.dp(26.0);
    let locked = matches!(media.phase, MediaPhase::Locked);
    let count = media.items.len();
    let rows = grid.rows(count);
    let bottom = if locked {
        subtitle_y + m.dp(150.0)
    } else if media.scanned && count == 0 {
        grid.top + m.dp(150.0)
    } else if count > 0 {
        grid.top + rows.saturating_sub(1) as f32 * grid.row_stride + grid.tile_h
    } else {
        grid.top + m.dp(80.0)
    };
    let mut c = sheet(cx, fitted(t, bottom), t.pal.bg);
    let mut out: Vec<Hit> = Vec::new();
    let max_text = (m.w as f32 - m.title_x - m.margin).max(0.0);
    c.text_vc(&f.body, l.pick(texts::media::SUBTITLE), m.title_x, subtitle_y, m.sub_px, t.pal.subtitle, Some(max_text));

    if locked {
        media_message(
            &mut c,
            f,
            l.pick(texts::media::LOCKED),
            m.w as f32 / 2.0,
            subtitle_y + m.dp(12.0),
            grid.width,
            m.dp(14.0),
            t.pal.subtitle,
        );
        let button = widgets::button(&mut c, t, f, subtitle_y + m.dp(78.0), l.pick(texts::page::DECRYPT));
        out.push(Hit { rect: button, action: Action::Open(Screen::Decrypt) });
    } else {
        let (status, color) = match &media.phase {
            MediaPhase::Failed(why) => (why.clone(), t.pal.danger),
            MediaPhase::Ready => (l.pick(texts::media::READY).to_string(), t.pal.subtitle),
            _ => {
                let items = texts::files::line::items(l, count as u64);
                (format!("{}  {}", l.pick(texts::media::PREPARING), items), t.pal.subtitle)
            }
        };
        c.text_vc(&f.label, &status, m.title_x, status_y, m.label_px, color, Some(max_text));

        if media.scanned && count == 0 {
            media_message(
                &mut c,
                f,
                l.pick(texts::media::EMPTY),
                m.w as f32 / 2.0,
                grid.top + m.dp(72.0),
                grid.width,
                m.dp(14.0),
                t.pal.subtitle,
            );
        } else {
            for (index, item) in media.items.iter().enumerate() {
                let tile = grid.tile(index);
                // A page can be drawn a band at a time. Tiles outside this
                // band still answer a finger, but they need no paint.
                if cx.band.is_none_or(|band| tile.y < band.rows.1 as f32 && tile.y + tile.h > band.rows.0 as f32) {
                    c.fill_round_rect(tile.x, tile.y, tile.w, tile.h, m.dp(14.0), t.pal.card);
                    c.stroke_round_rect(tile.x, tile.y, tile.w, tile.h, m.dp(14.0), m.stroke, t.pal.track);
                    let preview = grid.preview(index);
                    let dark = mix(t.pal.card, Rgba::rgb(0, 0, 0), 0.86);
                    c.fill_round_rect(preview.x, preview.y, preview.w, preview.h, m.dp(10.0), dark);
                    if let Some(thumb) = item.thumb.as_ref()
                        && let Some(image) = &thumb.image
                    {
                        c.blit_argb_cover(
                            image,
                            thumb.width,
                            thumb.height,
                            preview.x as i32,
                            preview.y as i32,
                            preview.w as i32,
                            preview.h as i32,
                        );
                    } else {
                        let icon = if item.video { Icon::Record } else { Icon::Music };
                        icons::glyph(&mut c, icon, preview.x + preview.w / 2.0, preview.y + preview.h / 2.0, m.dp(44.0), t.pal.accent);
                    }
                    let caption = grid.caption(index);
                    c.fill_round_rect(caption.x, caption.y, caption.w, caption.h, m.dp(8.0), Rgba::rgb(8, 10, 13).with_alpha(190));
                    c.text_vc(
                        &f.label,
                        &item.name,
                        caption.x + m.dp(8.0),
                        caption.y + caption.h / 2.0,
                        m.dp(10.0),
                        Rgba::rgb(245, 247, 250),
                        Some((caption.w - m.dp(16.0)).max(0.0)),
                    );
                }
                out.push(Hit { rect: tile, action: Action::MediaOpen(index) });
            }
        }
    }

    let mut frame = Frame::new(t, c, out, title, m.content_top);
    frame.back = true;
    frame.header = true;
    frame
}

/// The full-screen player. The video sits letterboxed on black; the
/// controls appear on open and after a touch, and hide again after AERA's
/// one second. A finger on the timeline scrubs before it lifts, and the
/// play button restarts a finished item.
pub fn media_viewer(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let media = &s.media;
    let title = media
        .current
        .and_then(|index| media.items.get(index))
        .map(|item| item.name.clone())
        .unwrap_or_default();
    let mut c = Canvas::filled(m.w, m.h, Rgba::rgb(0, 0, 0));
    let mut out: Vec<Hit> = Vec::new();
    out.push(Hit { rect: Rect::new(0.0, 0.0, m.w as f32, m.h as f32), action: Action::MediaChrome });
    let current = media.current.and_then(|index| media.items.get(index));

    if let Some(frame) = &media.frame
        && media.frame_width > 0
        && media.frame_height > 0
        && frame.len() >= (media.frame_width as usize) * (media.frame_height as usize) * 4
    {
        let scale = (m.w as f32 / media.frame_width as f32).min(m.h as f32 / media.frame_height as f32);
        let (dw, dh) = ((media.frame_width as f32 * scale) as i32, (media.frame_height as f32 * scale) as i32);
        c.blit_argb_scaled(
            frame,
            media.frame_width,
            media.frame_height,
            (m.w as i32 - dw) / 2,
            (m.h as i32 - dh) / 2,
            dw,
            dh,
        );
    } else if let Some(item) = current {
        let color = t.pal.subtitle;
        if item.video {
            icons::glyph(&mut c, Icon::Record, m.w as f32 / 2.0, m.h as f32 / 2.0 - m.dp(40.0), m.dp(68.0), color);
            let (message, color) = match &media.phase {
                MediaPhase::Failed(why) => (why.as_str(), t.pal.danger),
                MediaPhase::Ready => (l.pick(texts::media::OPENING), color),
                _ => (l.pick(texts::media::PREPARING_VIEWER), color),
            };
            media_message(&mut c, f, message, m.w as f32 / 2.0, m.h as f32 / 2.0 + m.dp(16.0), (m.w as f32 - m.margin * 2.0).max(0.0), m.dp(14.0), color);
        } else {
            icons::glyph(&mut c, Icon::Music, m.w as f32 / 2.0, m.h as f32 / 2.0 - m.dp(22.0), m.dp(80.0), color);
            match &media.phase {
                MediaPhase::Failed(why) => {
                    media_message(
                        &mut c,
                        f,
                        why,
                        m.w as f32 / 2.0,
                        m.h as f32 / 2.0 + m.dp(42.0),
                        (m.w as f32 - m.margin * 2.0).max(0.0),
                        m.dp(14.0),
                        t.pal.danger,
                    );
                }
                MediaPhase::Ready => {}
                _ => {
                    media_message(
                        &mut c,
                        f,
                        l.pick(texts::media::PREPARING_VIEWER),
                        m.w as f32 / 2.0,
                        m.h as f32 / 2.0 + m.dp(42.0),
                        (m.w as f32 - m.margin * 2.0).max(0.0),
                        m.dp(14.0),
                        color,
                    );
                }
            }
        }
    }
    if let Some(error) = &media.error {
        media_message(&mut c, f, error, m.w as f32 / 2.0, m.h as f32 / 2.0 + m.dp(72.0), (m.w as f32 - m.margin * 2.0).max(0.0), m.dp(13.0), t.pal.danger);
    }

    let chrome = media.chrome_visible || media.seeking;
    if chrome {
        let back_cx = m.dp(42.0);
        let back_cy = m.status_cy + m.dp(42.0);
        let back_r = m.dp(22.0);
        c.fill_circle(back_cx, back_cy, back_r, Rgba::rgb(8, 10, 13).with_alpha(160));
        let chev = m.dp(7.0);
        c.line(back_cx + chev * 0.3, back_cy - chev, back_cx - chev * 0.6, back_cy, m.dp(2.0), Rgba::rgb(255, 255, 255));
        c.line(back_cx - chev * 0.6, back_cy, back_cx + chev * 0.3, back_cy + chev, m.dp(2.0), Rgba::rgb(255, 255, 255));
        out.push(Hit {
            rect: Rect::new(back_cx - back_r, back_cy - back_r, back_r * 2.0, back_r * 2.0),
            action: Action::Back,
        });

        let panel_x = m.margin;
        let panel_w = (m.w as f32 - panel_x * 2.0).max(m.dp(160.0));
        let panel_h = m.dp(84.0);
        let panel_y = m.h as f32 - m.dp(102.0) - panel_h;
        c.fill_round_rect(panel_x, panel_y, panel_w, panel_h, m.dp(24.0), Rgba::rgb(8, 10, 13).with_alpha(210));
        c.stroke_round_rect(panel_x, panel_y, panel_w, panel_h, m.dp(24.0), m.dp(1.0), Rgba::rgb(255, 255, 255).with_alpha(40));

        let play_cx = panel_x + m.dp(38.0);
        let play_cy = panel_y + panel_h / 2.0;
        let play_r = m.dp(23.0);
        c.fill_circle(play_cx, play_cy, play_r, t.pal.accent);
        media_play_icon(&mut c, play_cx, play_cy, play_r * 1.15, media.playing, Rgba::rgb(7, 17, 22));
        out.push(Hit {
            rect: Rect::new(play_cx - play_r, play_cy - play_r, play_r * 2.0, play_r * 2.0),
            action: Action::MediaToggle,
        });

        let track_x = play_cx + play_r + m.dp(14.0);
        let track_w = (panel_x + panel_w - m.dp(16.0) - track_x).max(m.dp(40.0));
        let track_y = panel_y + m.dp(24.0);
        let track_h = m.dp(3.5);
        let duration = media.duration_ms.max(0);
        let position = if media.seeking { media.seek_ms } else { media.position_ms };
        let frac = if duration > 0 { (position as f32 / duration as f32).clamp(0.0, 1.0) } else { 0.0 };
        c.fill_round_rect(track_x, track_y, track_w, track_h, track_h / 2.0, Rgba::rgb(255, 255, 255).with_alpha(45));
        c.fill_round_rect(track_x, track_y, track_w * frac, track_h, track_h / 2.0, t.pal.accent);
        c.fill_circle(track_x + track_w * frac, track_y + track_h / 2.0, m.dp(6.0), t.pal.accent);
        out.push(Hit {
            rect: Rect::new(track_x, track_y - m.dp(12.0), track_w, m.dp(28.0)),
            action: Action::MediaSeek,
        });

        let time = format!("{} / {}", media_time(position), media_time(duration));
        c.text_vc(&f.label, &time, track_x, panel_y + m.dp(46.0), m.dp(10.5), Rgba::rgb(231, 235, 240), None);
        c.text_vc(&f.label, &title, track_x, panel_y + m.dp(64.0), m.dp(10.5), Rgba::rgb(184, 190, 198), Some(track_w));
    }

    let mut frame = Frame::new(t, c, out, title, 0.0);
    frame.header = false;
    frame.back = false;
    frame.bg = Rgba::rgb(0, 0, 0);
    frame.content_top = 0.0;
    frame
}

pub(crate) fn browser_bar_y(t: &Theme) -> f32 {
    t.m.status_cy + t.m.dp(16.0)
}

pub(crate) fn browser_view_y(t: &Theme) -> f32 {
    let m = &t.m;
    browser_bar_y(t) + m.dp(38.0) + m.dp(4.0) + m.dp(4.0)
}

pub fn browser(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let b = &s.browser;
    let bar_y = browser_bar_y(t);
    let bar_h = m.dp(38.0);
    let progress_y = bar_y + bar_h + m.dp(4.0);
    let view_y = browser_view_y(t);
    let full_h = (m.w as f32 * FRAME_HEIGHT as f32 / FRAME_WIDTH as f32).round() as u32;
    let view_only = cx.band.is_some_and(|band| {
        matches!(b.phase, BrowserPhase::Ready)
            && b.frame.is_some()
            && !b.menu
            && !b.keyboard_open()
            && band.rows.0 >= view_y as u32
            && band.rows.1 <= (view_y as u32 + full_h).min(m.h)
    });

    let mut c = if view_only {
        let band = cx.band.expect("checked above");
        Canvas::unfilled(m.w, m.h, band.rows.0..band.rows.1)
    } else {
        page(cx)
    };
    let mut out = Vec::new();
    let title = l.pick(texts::page::BROWSER);

    let kb_top = if b.keyboard_open() {
        let enter = if b.editing_url { l.pick(texts::browser::GO) } else { l.pick(texts::keyboard::ENTER) };
        keyboard_hits(&mut c, t, f, s, enter, &mut out)
    } else {
        m.h as f32
    };

    let pad = m.dp(8.0);
    let gap = m.dp(4.0);
    let btn_w = m.dp(31.0);
    let radius = m.dp(10.0);
    let label_px = m.dp(13.0);

    // Compact icon buttons beside the address capsule: exit, back, forward, reload/stop, downloads, keyboard.
    let loading = b.progress > 0 && b.progress < 100;
    let downloading = b.active_downloads() > 0;
    let exit_r = Rect::new(pad, bar_y, btn_w, bar_h);
    let back_r = Rect::new(exit_r.x + btn_w + gap, bar_y, btn_w, bar_h);
    let fwd_r = Rect::new(back_r.x + btn_w + gap, bar_y, btn_w, bar_h);
    let kb_r = Rect::new(m.w as f32 - pad - btn_w, bar_y, btn_w, bar_h);
    let menu_r = Rect::new(kb_r.x - gap - btn_w, bar_y, btn_w, bar_h);
    let dl_r = Rect::new(menu_r.x - gap - btn_w, bar_y, btn_w, bar_h);
    let reload_r = Rect::new(dl_r.x - gap - btn_w, bar_y, btn_w, bar_h);
    let url_x = fwd_r.x + btn_w + gap;
    let url_w = (reload_r.x - gap - url_x).max(m.dp(60.0));
    let url_r = Rect::new(url_x, bar_y, url_w, bar_h);

    if !view_only {
        let draw_btn = |c: &mut Canvas, r: Rect, txt: &str, active: bool| {
            let bg = if active { t.pal.accent } else { t.pal.card };
            let fg = if active { Rgba::rgb(255, 255, 255) } else { t.pal.text };
            c.fill_round_rect(r.x, r.y, r.w, r.h, radius, bg);
            c.text_center_in(&f.label, txt, r.x + r.w / 2.0, r.y + r.h / 2.0, label_px, fg, r.w - m.dp(4.0));
        };
        // The buttons whose meaning a pair of letters leaves to be guessed
        // are drawn instead: the typeface has no arrow that points down
        // into a tray and no arrow that runs back round a ring, so each
        // is put together here from the strokes the canvas has.
        let draw_icon = |c: &mut Canvas, r: Rect, glyph: &dyn Fn(&mut Canvas, f32, f32, f32, Rgba), active: bool| {
            let bg = if active { t.pal.accent } else { t.pal.card };
            let fg = if active { Rgba::rgb(255, 255, 255) } else { t.pal.text };
            c.fill_round_rect(r.x, r.y, r.w, r.h, radius, bg);
            glyph(c, r.x + r.w / 2.0, r.y + r.h / 2.0, m.dp(7.0), fg);
        };
        // A solid arrow pointing down into a tray: the downloads. The
        // head is a triangle filled row by row, narrowing to its tip,
        // over a bar for the shaft.
        let into_tray = |c: &mut Canvas, cx: f32, cy: f32, s: f32, fg: Rgba| {
            let bar_w = (s * 0.42).max(2.0);
            let head_w = s * 1.25;
            let head_h = s * 0.72;
            let top = cy - s;
            let head_top = cy + s * 0.02;
            // The shaft, from the top down into the head.
            c.fill_rect(cx - bar_w / 2.0, top, bar_w, head_top - top + 1.0, fg);
            // The head, one row at a time so it narrows to the tip.
            let rows = head_h.ceil().max(1.0);
            for i in 0..rows as u32 {
                let at = i as f32 + 0.5;
                let w = head_w * (1.0 - at / rows);
                if w > 0.5 {
                    c.fill_rect(cx - w / 2.0, head_top + i as f32, w, 1.0, fg);
                }
            }
            // The tray it falls into, open at the top.
            let t = (s * 0.24).max(1.5);
            c.line(cx - s * 0.85, cy + s * 0.45, cx - s * 0.85, cy + s * 0.85, t, fg);
            c.line(cx - s * 0.85, cy + s * 0.85, cx + s * 0.85, cy + s * 0.85, t, fg);
            c.line(cx + s * 0.85, cy + s * 0.85, cx + s * 0.85, cy + s * 0.45, t, fg);
        };
        // A ring that runs round and ends in an arrowhead: the reload. The
        // ring leaves a gap where the head stands, so the head is read on
        // its own and never lies across the ring.
        let round_again = |c: &mut Canvas, cx: f32, cy: f32, s: f32, fg: Rgba| {
            let t = (s * 0.26).max(1.5);
            let r = s * 0.72;
            // From just past the head, clockwise all the way round to it,
            // leaving a gap of a sixth of a turn for the head.
            let start = -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU / 6.0;
            let sweep = std::f32::consts::TAU * 5.0 / 6.0;
            c.stroke_arc(cx, cy, r, start, sweep, t, fg);
            // The head, at the end of the ring: a tip leading along the way
            // the ring runs, and two wings trailing back from it, kept
            // inside the ring's own width so none of it lies over the ring.
            let end = start + sweep;
            let (ex, ey) = (cx + r * end.cos(), cy + r * end.sin());
            let (tx, ty) = (-end.sin(), end.cos());
            let (nx, ny) = (end.cos(), end.sin());
            let tip = (ex + tx * s * 0.34, ey + ty * s * 0.34);
            let back = |side: f32| (ex - tx * s * 0.10 + nx * s * 0.30 * side, ey - ty * s * 0.10 + ny * s * 0.30 * side);
            c.line(back(1.0).0, back(1.0).1, tip.0, tip.1, t, fg);
            c.line(back(-1.0).0, back(-1.0).1, tip.0, tip.1, t, fg);
        };
        // A board of keys with a space bar along the bottom: the keyboard.
        // The keys stand clear of the frame by the same gap they leave between
        // one another, so they read as a grid and not as a texture. This is
        // drawn rather than set in a character because the font this recovery
        // carries has no keyboard sign to set.
        let keys_of = |c: &mut Canvas, cx: f32, cy: f32, s: f32, fg: Rgba| {
            // The frame: wider than it is tall, as a keyboard is.
            let (hw, hh) = (s * 1.30, s * 0.85);
            let t = (s * 0.17).max(1.5);
            c.stroke_round_rect(cx - hw, cy - hh, hw * 2.0, hh * 2.0, s * 0.30, t, fg);
            // The room the keys have, inside the frame's own width.
            let pad = s * 0.13;
            let (uw, uh) = (2.0 * (hw - t / 2.0 - pad), 2.0 * (hh - t / 2.0 - pad));
            // Three rows of keys of one height, parted by one gap.
            let g = s * 0.13;
            let kh = (uh - 2.0 * g) / 3.0;
            let top = cy - uh / 2.0;
            let kr = (kh * 0.30).min(s * 0.10);
            // The two rows of letter keys, four across each.
            let kw = (uw - 3.0 * g) / 4.0;
            for row in 0..2 {
                for i in 0..4 {
                    c.fill_round_rect(cx - uw / 2.0 + i as f32 * (kw + g), top + row as f32 * (kh + g), kw, kh, kr, fg);
                }
            }
            // The space bar: two keys and the gap they leave, set in the
            // middle of the last row.
            let sw = kw * 2.0 + g;
            c.fill_round_rect(cx - sw / 2.0, top + 2.0 * (kh + g), sw, kh, kr, fg);
        };

        // Three dots, the browser's menu.
        let dots = |c: &mut Canvas, cx: f32, cy: f32, s: f32, fg: Rgba| {
            let r = (s * 0.24).max(1.3);
            let gap = s * 0.66;
            for i in -1..=1 {
                c.fill_circle(cx, cy + i as f32 * gap, r, fg);
            }
        };

        draw_btn(&mut c, exit_r, "×", false);
        draw_btn(&mut c, back_r, "<", false);
        draw_btn(&mut c, fwd_r, ">", false);
        if loading {
            draw_btn(&mut c, reload_r, "■", false);
        } else {
            draw_icon(&mut c, reload_r, &round_again, false);
        }
        draw_icon(&mut c, dl_r, &into_tray, downloading);
        draw_icon(&mut c, menu_r, &dots, b.menu);
        draw_icon(&mut c, kb_r, &keys_of, b.web_keyboard);

        c.fill_round_rect(url_r.x, url_r.y, url_r.w, url_r.h, radius, t.pal.search);
        let url_text = if b.editing_url {
            b.url_draft.as_str()
        } else if b.url.is_empty() {
            l.pick(texts::browser::URL_HINT)
        } else {
            b.url.as_str()
        };
        let url_color = if b.editing_url || !b.url.is_empty() { t.pal.text } else { t.pal.placeholder };
        c.text_vc(&f.body, url_text, url_r.x + m.dp(10.0), url_r.y + url_r.h / 2.0, m.dp(13.0), url_color, Some(url_r.w - m.dp(20.0)));
    }

    out.extend([
        Hit { rect: exit_r, action: Action::BrowserExit },
        Hit { rect: back_r, action: Action::BrowserBack },
        Hit { rect: fwd_r, action: Action::BrowserForward },
        Hit { rect: url_r, action: Action::BrowserEditUrl },
        Hit { rect: reload_r, action: Action::BrowserReload },
        Hit { rect: dl_r, action: Action::Open(Screen::BrowserDownloads) },
        Hit { rect: menu_r, action: Action::BrowserMenu },
        Hit { rect: kb_r, action: Action::BrowserKeyboard },
    ]);

    if loading && !view_only {
        let fill_w = (m.w as f32 * (f32::from(b.progress) / 100.0)).max(m.dp(12.0));
        c.fill_rect(0.0, progress_y, fill_w, m.dp(2.5), t.pal.accent);
    }

    let avail_h = (kb_top - view_y).max(0.0);

    match &b.phase {
        BrowserPhase::Ready if b.frame.is_some() => {
            let rgba = b.frame.as_ref().expect("checked above");
            let vis_dst_h = (avail_h as u32).min(full_h);
            if vis_dst_h > 0 {
                let vis_src_h = ((u64::from(vis_dst_h) * u64::from(FRAME_HEIGHT)) / u64::from(full_h))
                    .clamp(1, u64::from(FRAME_HEIGHT)) as u32;
                let byte_len = (FRAME_WIDTH * vis_src_h * 4) as usize;
                if rgba.len() >= byte_len {
                    c.blit_rgba(0, view_y as i32, m.w, vis_dst_h, FRAME_WIDTH, vis_src_h, &rgba[..byte_len]);
                    out.push(Hit {
                        rect: Rect::new(0.0, view_y, m.w as f32, vis_dst_h as f32),
                        action: Action::BrowserViewport,
                    });
                }
            }
        }
        BrowserPhase::Failed(why) => {
            let y = widgets::progress_card(&mut c, t, f, view_y + m.dp(24.0), l.pick(texts::browser::FAILED), why, None);
            let btn = widgets::button(&mut c, t, f, y + m.dp(16.0), l.pick(texts::common::TRY_AGAIN));
            out.push(Hit { rect: btn, action: Action::BrowserPageRetry });
        }
        phase => {
            let (detail, frac) = match phase {
                BrowserPhase::Idle | BrowserPhase::Checking => (l.pick(texts::browser::CHECKING).to_string(), None),
                BrowserPhase::Downloading { done, total } => {
                    let msg = texts::browser::downloading(l, fmt::bytes(*done), fmt::bytes(*total));
                    let frac = (*total > 0).then(|| (*done as f32 / *total as f32).clamp(0.0, 1.0));
                    (msg, frac)
                }
                BrowserPhase::Unpacking { done, total } => {
                    let msg = texts::browser::unpacking(l, fmt::bytes(*done), fmt::bytes(*total));
                    let frac = (*total > 0).then(|| (*done as f32 / *total as f32).clamp(0.0, 1.0));
                    (msg, frac)
                }
                BrowserPhase::Starting | BrowserPhase::Ready => (l.pick(texts::browser::STARTING).to_string(), None),
                BrowserPhase::Failed(_) => unreachable!("handled above"),
            };
            let title_card = l.pick(texts::page::BROWSER);
            widgets::progress_card(&mut c, t, f, view_y + m.dp(24.0), title_card, &detail, frac);
        }
    }

    let mut frame = Frame { back: false, header: false, ..Frame::new(t, c, out, title, 0.0) };
    if b.menu {
        frame.menu = Some(browser_menu_sheet(t, f, s, l));
    }
    frame
}

/// The browser's bottom-sheet menu, rebuilt over the AERA page: home,
/// the bookmark of the page shown, its saved lists, downloads and the
/// settings.
fn browser_menu_sheet(t: &Theme, f: &Fonts, s: &State, l: Lang) -> Menu {
    let m = &t.m;
    let (w, h) = (m.w as f32, m.h as f32);
    let card_w = (w - 2.0 * m.margin).min(m.dp(560.0));
    let card_h = m.dp(crate::app::CARD_HEIGHT_DP).min(h - 2.0 * m.margin);
    let card_x = (w - card_w) / 2.0;
    let card_y = (h - card_h) / 2.0;
    let mut c = Canvas::new(m.w, m.h);
    c.fill_rect(0.0, 0.0, w, h, Rgba::rgb(0, 0, 0).with_alpha(120));
    c.fill_round_rect(card_x - m.dp(4.0), card_y - m.dp(4.0), card_w + m.dp(8.0), card_h + m.dp(8.0), m.card_radius + m.dp(4.0), t.pal.shadow);
    c.fill_round_rect(card_x, card_y, card_w, card_h, m.card_radius, t.pal.popup);
    let pad = m.dp(16.0);
    let header = m.dp(40.0);
    let body_top = pad + header + m.dp(10.0);
    let close = m.dp(36.0);
    let close_x = card_x + card_w - pad - close;
    let close_y = card_y + pad;
    c.text_vc(&f.heading, l.pick(texts::page::BROWSER), card_x + pad, card_y + pad + header / 2.0, m.dp(21.0), t.pal.text, None);
    c.fill_round_rect(close_x, close_y, close, close, close / 2.0, t.pal.search);
    let (cx, cy, r) = (close_x + close / 2.0, close_y + close / 2.0, m.dp(6.0));
    c.line(cx - r, cy - r, cx + r, cy + r, m.chevron_stroke, t.pal.text);
    c.line(cx + r, cy - r, cx - r, cy + r, m.chevron_stroke, t.pal.text);
    let mut hits = Vec::with_capacity(8);
    hits.push(Hit { rect: Rect::new(close_x, close_y, close, close), action: Action::BrowserMenu });
    let rows: [(&str, Action, Option<String>, Rgba); 6] = [
        (
            l.pick(texts::page::HOME),
            Action::BrowserHome,
            None,
            t.pal.text,
        ),
        (
            if s.browser.url.starts_with("http://") || s.browser.url.starts_with("https://") {
                if s.browser_bookmarks.iter().any(|url| url == &s.browser.url) {
                    l.pick(texts::browser::REMOVE_BOOKMARK)
                } else {
                    l.pick(texts::browser::ADD_BOOKMARK)
                }
            } else {
                l.pick(texts::browser::ADD_BOOKMARK)
            },
            Action::BrowserToggleBookmark,
            None,
            if s.browser.url.starts_with("http://") || s.browser.url.starts_with("https://") {
                t.pal.text
            } else {
                t.pal.placeholder
            },
        ),
        (
            l.pick(texts::browser::BOOKMARKS),
            Action::Open(Screen::BrowserBookmarks),
            None,
            t.pal.text,
        ),
        (
            l.pick(texts::browser::HISTORY),
            Action::Open(Screen::BrowserHistory),
            None,
            t.pal.text,
        ),
        (
            l.pick(texts::page::BROWSER_DOWNLOADS),
            Action::Open(Screen::BrowserDownloads),
            (s.browser.active_downloads() > 0).then(|| s.browser.active_downloads().to_string()),
            t.pal.text,
        ),
        (
            l.pick(texts::page::SETTINGS),
            Action::Open(Screen::BrowserSettings),
            None,
            t.pal.text,
        ),
    ];
    let row_h = ((card_h - body_top - pad) / 6.0).max(m.dp(40.0));
    for (row, (label, action, right, ink)) in rows.into_iter().enumerate() {
        let y = card_y + body_top + row as f32 * row_h;
        let cy = y + row_h / 2.0;
        c.text_vc(&f.body, label, card_x + pad, cy, m.dp(17.0), ink, Some(card_w - pad * 2.0 - m.dp(84.0)));
        if let Some(right) = right {
            let px = m.dp(15.0);
            let rw = c.text_width(&f.body, &right, px);
            c.text_vc(&f.body, &right, card_x + card_w - pad - rw, cy, px, t.pal.subtitle, None);
        }
        hits.push(Hit { rect: Rect::new(card_x, y, card_w, row_h), action });
    }
    Menu { canvas: c, at: (0, 0), hits, outside_closes: true }
}


/// The addresses the browser saved, or those it visited.
fn browser_saved(cx: &Ctx, bookmarks: bool) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let bookmarks = bookmarks;
    let urls: &[String] = if bookmarks { &s.browser_bookmarks } else { &s.browser_history };
    let title = l.pick(if bookmarks { texts::browser::BOOKMARKS } else { texts::browser::HISTORY });
    let empty = l.pick(if bookmarks { texts::browser::NO_BOOKMARKS } else { texts::browser::NO_HISTORY });
    let clear = l.pick(if bookmarks { texts::browser::CLEAR_BOOKMARKS } else { texts::browser::CLEAR_HISTORY });
    let mut c = long_page(cx);
    let top = m.content_top;
    let mut out = Vec::new();
    if urls.is_empty() {
        let list = widgets::list(&mut c, t, f, top, &[Row::new(empty).trail(Trail::None)]);
        return Frame::new(t, fit(c, t, list.bottom), out, title, top);
    }
    let clear = widgets::list(&mut c, t, f, top, &[Row::new(clear).trail(Trail::None)]);
    out.extend(hits(
        &clear.rows,
        &[if bookmarks { Action::BrowserClearBookmarks } else { Action::BrowserClearHistory }],
    ));
    let entries: Vec<(String, String)> = urls.iter().map(|url| (browser_site(url), url.clone())).collect();
    let trail = if bookmarks { Trail::Text(" ") } else { Trail::Arrow };
    let rows: Vec<Row<'_>> = entries
        .iter()
        .map(|(site, url)| Row::new(site.as_str()).subtitle(url.as_str()).trail(trail))
        .collect();
    let list = widgets::list(&mut c, t, f, clear.bottom + m.card_gap, &rows);
    let open: Vec<Action> = (0..entries.len())
        .map(|at| if bookmarks { Action::BrowserOpenBookmark(at) } else { Action::BrowserOpenHistory(at) })
        .collect();
    out.extend(hits(&list.rows, &open));
    if bookmarks {
        let mut remove_rects = Vec::with_capacity(entries.len());
        for rect in &list.rows {
            let (cx, cy) = (rect.x + rect.w - m.dp(28.0), rect.y + rect.h / 2.0);
            let s = m.dp(6.0);
            c.line(cx - s, cy - s, cx + s, cy + s, m.dp(2.0), t.pal.subtitle);
            c.line(cx + s, cy - s, cx - s, cy + s, m.dp(2.0), t.pal.subtitle);
            remove_rects.push(Rect::new(rect.x + rect.w - m.dp(52.0), rect.y, m.dp(52.0), rect.h));
        }
        let remove: Vec<Action> = (0..entries.len()).map(Action::BrowserRemoveBookmark).collect();
        out.extend(hits(&remove_rects, &remove));
    }
    let bottom = list.bottom;
    Frame::new(t, fit(c, t, bottom), out, title, top)
}

fn browser_site(url: &str) -> String {
    let rest = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = host.strip_prefix("www.").unwrap_or(host);
    if host.is_empty() { url.to_string() } else { host.to_string() }
}

fn browser_bookmarks(cx: &Ctx) -> Frame {
    browser_saved(cx, true)
}

fn browser_history(cx: &Ctx) -> Frame {
    browser_saved(cx, false)
}

/// The AERA browser's default page zoom, as the settings page offers it.
fn browser_settings(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = m.content_top;
    let title = l.pick(texts::page::SETTINGS);
    let zoom_text = format!("{}%", s.browser_zoom_percent);
    let rows = [
        Row::new(l.pick(texts::browser::DEFAULT_ZOOM)).trail(Trail::Text(&zoom_text)),
        Row::new(l.pick(texts::browser::ZOOM_OUT)).trail(Trail::None),
        Row::new(l.pick(texts::browser::ZOOM_IN)).trail(Trail::None),
        Row::new(l.pick(texts::browser::PINCH_ZOOM)).trail(Trail::Switch(s.browser_pinch)),
    ];
    let list = widgets::list(&mut c, t, f, top, &rows);
    out.extend(hits(&list.rows[1..2], &[Action::BrowserZoomOut]));
    out.extend(hits(&list.rows[2..3], &[Action::BrowserZoomIn]));
    out.extend(hits(&list.rows[3..4], &[Action::BrowserPinchToggle]));
    Frame::new(t, fit(c, t, list.bottom), out, title, top)
}

/// Download queue and history for files fetched in the sandboxed browser.
pub fn browser_downloads(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let mut out = Vec::new();
    let title = l.pick(texts::page::BROWSER_DOWNLOADS);

    let folder_sub = if s.data.storage_open() { "/sdcard/Download/Skyward" } else { l.pick(texts::browser::DOWNLOADS_DECRYPT_HINT) };
    let mut top_rows = vec![Row::new(l.pick(texts::browser::DOWNLOADS_OPEN_FOLDER)).icon(BLUE, Icon::Folder).subtitle(folder_sub)];
    let mut top_actions = vec![Action::BrowserOpenDownloadsDir];
    if s.browser.has_clearable_downloads() {
        top_rows.push(Row::new(l.pick(texts::browser::DOWNLOADS_CLEAR)).trail(Trail::None));
        top_actions.push(Action::BrowserClearDownloads);
    }
    let header_list = widgets::list(&mut c, t, f, top, &top_rows);
    out.extend(hits(&header_list.rows, &top_actions));
    let mut y = header_list.bottom;

    if s.browser.downloads.is_empty() {
        let empty = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(l.pick(texts::browser::DOWNLOADS_EMPTY)).trail(Trail::None)]);
        y = widgets::footnote(&mut c, t, f, empty.bottom, l.pick(texts::browser::DOWNLOADS_EMPTY_HINT));
        return Frame::new(t, fit(c, t, y), out, title, top);
    }

    for item in s.browser.downloads.iter().filter(|d| matches!(d.status, BrowserDownloadStatus::Downloading)) {
        let received = fmt::file_size(item.received_kib.saturating_mul(1024));
        let detail = if item.total_kib > 0 {
            let total = fmt::file_size(item.total_kib.saturating_mul(1024));
            format!("{}% · {received} / {total}", item.percent)
        } else {
            format!("{}% · {received}", item.percent)
        };
        let share = Some((f32::from(item.percent) / 100.0).clamp(0.0, 1.0));
        y = widgets::progress_card(&mut c, t, f, y + t.m.card_gap, &item.name, &detail, share);
        let cancel = widgets::list(
            &mut c,
            t,
            f,
            y + t.m.card_gap,
            &[Row::new(l.pick(texts::browser::DOWNLOAD_CANCEL)).tint(t.pal.danger).trail(Trail::None)],
        );
        out.extend(hits(&cancel.rows, &[Action::BrowserCancelDownload(item.id)]));
        y = cancel.bottom;
    }

    let history_subs: Vec<(&str, String, Option<Rgba>)> = s
        .browser
        .downloads
        .iter()
        .filter_map(|d| {
            let size_kib = d.total_kib.max(d.received_kib);
            let sub = match &d.status {
                BrowserDownloadStatus::Downloading => return None,
                BrowserDownloadStatus::Finished => {
                    if size_kib > 0 {
                        format!("{} · {}", l.pick(texts::browser::DOWNLOAD_DONE), fmt::file_size(size_kib.saturating_mul(1024)))
                    } else {
                        l.pick(texts::browser::DOWNLOAD_DONE).to_string()
                    }
                }
                BrowserDownloadStatus::Cancelled => l.pick(texts::browser::DOWNLOAD_STATE_CANCELLED).to_string(),
                BrowserDownloadStatus::Failed(err) => texts::browser::download_failed(l, err),
            };
            let tint = matches!(d.status, BrowserDownloadStatus::Failed(_)).then_some(t.pal.danger);
            let title = if d.name.is_empty() { title } else { d.name.as_str() };
            Some((title, sub, tint))
        })
        .collect();

    if !history_subs.is_empty() {
        let rows: Vec<Row<'_>> = history_subs
            .iter()
            .map(|(name, sub, tint)| {
                let mut r = Row::new(name).subtitle(sub).trail(Trail::None);
                if let Some(color) = tint {
                    r = r.tint(*color);
                }
                r
            })
            .collect();
        let list = widgets::list(&mut c, t, f, y + t.m.card_gap, &rows);
        y = list.bottom;
    }

    Frame::new(t, fit(c, t, y), out, title, top)
}


/// The wireless file transfer: the folder offered, whether the service
/// runs, and the address a browser on the same network opens.
pub fn serve(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = m.content_top;
    let y = widgets::section_first(&mut c, t, f, top, l.among("文件夹", "資料夾", "Folder"));
    let typed = typing_text(s, &s.serve_dir, s.typing);
    let at = if s.typing { s.caret + s.composing.chars().count() } else { s.serve_dir.chars().count() };
    let (below, caret) = widgets::text_field_at(&mut c, t, f, y, &typed, at);
    let field_top = y;
    out.push(Hit { rect: Rect::new(m.margin, y, m.w as f32 - m.margin * 2.0, m.dp(56.0)), action: Action::TypeInto(Field::ServeDir) });
    let pick = widgets::list(&mut c, t, f, below + m.card_gap, &[
        Row::new(l.among("从文件管理器选择", "從檔案管理員選擇", "Choose in File manager")).icon(BLUE, Icon::Folder),
    ]);
    out.extend(hits(&pick.rows, &[Action::ServePick]));
    let below = pick.bottom;
    let on = matches!(s.serve, Serving::Running { .. });
    let line = Row::new(l.among("启动服务", "啟動服務", "Serve"))
        .icon(if on { GREEN } else { SLATE }, Icon::Globe)
        .trail(Trail::Switch(on));
    let run = widgets::list(&mut c, t, f, below + m.card_gap, &[line]);
    out.extend(hits(&run.rows, &[Action::ServeToggle]));
    let below = run.bottom + m.card_gap;
    let y = match &s.serve {
        Serving::Running { at, .. } => {
            let info = widgets::list(&mut c, t, f, below, &[Row::new(l.among("地址", "位址", "Address")).subtitle(at)]);
            widgets::footnote(
                &mut c,
                t,
                f,
                info.bottom,
                l.among(
                    "在同一网络下用浏览器打开这个地址，即可上传或下载这个文件夹里的文件。",
                    "在同一網路下用瀏覽器開啟這個位址，即可上傳或下載這個資料夾裡的檔案。",
                    "Open this address in a browser on the same network to move files in and out of the folder.",
                ),
            )
        }
        Serving::Failed(why) => {
            let y = widgets::footnote(&mut c, t, f, below, why);
            widgets::footnote(&mut c, t, f, y, l.among("服务没有起来。", "服務沒有起來。", "The service did not start."))
        }
        Serving::Off => widgets::footnote(&mut c, t, f, below, l.among("无线网络需先连接。", "無線網路需先連線。", "Wi-Fi has to be joined first.")),
    };
    if s.typing {
        keyboard_hits(&mut c, t, f, s, l.among("应用", "套用", "Apply"), &mut out);
    }
    Frame { caret: s.typing.then_some(caret), text_field: Some(Rect::new(m.margin, field_top, m.w as f32 - m.margin * 2.0, m.dp(56.0))), ..Frame::new(t, c.crop_height(fitted(t, y)), out, l.among("无线传输", "無線傳輸", "Wireless transfer"), top) }
}

/// Downloading one file from an address typed in: the address, the button
/// that starts or stops it, and how far it has come.
pub fn fetch(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = m.content_top;
    let y = widgets::section_first(&mut c, t, f, top, l.among("网址", "網址", "Address"));
    let typed = typing_text(s, &s.fetch_url, s.typing);
    let at = if s.typing { s.caret + s.composing.chars().count() } else { s.fetch_url.chars().count() };
    let (below, caret) = widgets::text_field_at(&mut c, t, f, y, &typed, at);
    let field_top = y;
    out.push(Hit { rect: Rect::new(m.margin, y, m.w as f32 - m.margin * 2.0, m.dp(56.0)), action: Action::TypeInto(Field::FetchUrl) });
    let running = matches!(s.fetch, Fetch::Running { .. });
    let (label, action) = if running {
        (l.among("停止下载", "停止下載", "Stop"), Action::FetchStop)
    } else {
        (l.among("开始下载", "開始下載", "Download"), Action::FetchStart)
    };
    let button = widgets::list(&mut c, t, f, below + m.card_gap, &[Row::new(label).icon(if running { RED } else { GREEN }, Icon::Install)]);
    out.extend(hits(&button.rows, &[action]));
    let mut y = button.bottom + m.dp(6.0);
    // A link too long to type can be put in a file from a computer and taken
    // from there with one tap.
    let from_file = l.among("从 /sdcard/Download/link.txt 读链接", "從 /sdcard/Download/link.txt 讀連結", "Take the link from /sdcard/Download/link.txt");
    c.text_center(&f.body, from_file, m.w as f32 / 2.0, y + m.dp(18.0), m.sub_px, t.pal.accent);
    out.push(Hit { rect: Rect::new(m.margin, y, m.w as f32 - m.margin * 2.0, m.dp(40.0)), action: Action::FetchFromFile });
    y += m.dp(40.0) + m.card_gap;
    match &s.fetch {
        Fetch::Running { done, total } => {
            let (fraction, detail) = match total {
                Some(total) if *total > 0 => {
                    (Some(*done as f32 / *total as f32), format!("{} / {}", fmt::bytes(*done), fmt::bytes(*total)))
                }
                Some(total) => (Some(0.0), format!("{} / {}", fmt::bytes(*done), fmt::bytes(*total))),
                None => (None, fmt::bytes(*done).to_string()),
            };
            y = widgets::progress_card(&mut c, t, f, y, l.among("下载中", "下載中", "Downloading"), &detail, fraction);
        }
        Fetch::Done { path, bytes } => {
            let detail = format!("{path} · {}", fmt::bytes(*bytes));
            y = widgets::progress_card(&mut c, t, f, y, l.among("下载完成", "下載完成", "Downloaded"), &detail, Some(1.0));
        }
        Fetch::Failed(why) => y = widgets::footnote(&mut c, t, f, y, why),
        Fetch::Off => {
            y = widgets::footnote(
                &mut c,
                t,
                f,
                y,
                l.among(
                    "文件保存到 /sdcard/Download，名字取网址里最后一段。",
                    "檔案儲存到 /sdcard/Download，名字取網址裡最後一段。",
                    "Files are saved in /sdcard/Download, named after the last part of the address.",
                ),
            );
        }
    }
    if s.typing {
        keyboard_hits(&mut c, t, f, s, l.among("下载", "下載", "Download"), &mut out);
    }
    Frame { caret: s.typing.then_some(caret), text_field: Some(Rect::new(m.margin, field_top, m.w as f32 - m.margin * 2.0, m.dp(56.0))), ..Frame::new(t, c.crop_height(fitted(t, y)), out, l.among("网络下载", "網路下載", "Download"), top) }
}

/// The application list's rows sit a little tighter than the stock
/// settings rows: the page is a card, and the owner's applications should
/// run down to its bottom rather than stop above it.
fn app_rows_theme(t: &Theme) -> Theme {
    let mut rt = *t;
    rt.m.row_pad_v = rt.m.dp(8.0);
    rt.m.row_h = rt.m.dp(54.0);
    rt
}

/// How many rows of `sample` fit on a page whose content starts at `top`.
fn rows_that_fit(t: &Theme, f: &Fonts, top: f32, sample: &Row) -> usize {
    let probe = Canvas::band(t.m.w, 1, 0..1, 0..t.m.w, t.pal.bg);
    let h = widgets::one_height(&probe, t, f, sample);
    // The list starts at `top`; only the bottom margin is still to come.
    // Leaving half a row (or the top margin again) made the application
    // pages stop a row or more above the bottom of their card.
    let room = t.m.h as f32 - top - t.m.bottom_margin;
    ((room / h).floor() as usize).max(1)
}

/// The touch area of a pill: a little taller than the pill itself, as the
/// stock buttons' own area is.
fn pill_hit(t: &Theme, x: f32, y: f32, w: f32, h: f32, action: Action) -> Hit {
    let pad = (t.m.dp(44.0) - h).max(0.0) / 2.0;
    Hit { rect: Rect::new(x - t.m.dp(4.0), y - pad, w + t.m.dp(8.0), h + pad * 2.0), action }
}

/// The pager a page turned a screen at a time draws at its top right: the
/// count and a way back and on. The three cells keep their places whether
/// they can be used or not, so a finger that just turned the page does not
/// turn it back.
#[allow(clippy::too_many_arguments)]
fn pager(t: &Theme, f: &Fonts, c: &mut Canvas, out: &mut Vec<Hit>, l: Lang, y: f32, page: usize, pages: usize, turn: fn(usize) -> Action) {
    let ph = t.m.dp(widgets::PILL_DP);
    if pages <= 1 {
        let only = l.among("只有一页", "只有一頁", "One page");
        let w = widgets::pill_width(c, t, f, only);
        let x = t.m.w as f32 - t.m.margin - w;
        widgets::pill(c, t, f, x, y, only, t.pal.search, t.pal.text);
        return;
    }
    let gaps = t.m.dp(widgets::PILL_GAP_DP);
    let counter = format!("{}/{}", page + 1, pages);
    let back = l.among("上一页", "上一頁", "Newer");
    let fwd = l.among("下一页", "下一頁", "Older");
    let w_prev = widgets::pill_width(c, t, f, back);
    let w_next = widgets::pill_width(c, t, f, fwd);
    let w_counter = c.text_width(&f.value, &counter, t.m.sub_px) + t.m.dp(8.0);
    let x_next = t.m.w as f32 - t.m.margin - w_next;
    let x_counter = x_next - gaps - w_counter;
    let x_prev = x_counter - gaps - w_prev;
    let faint = t.pal.subtitle;
    // The right third of the screen turns the page on: a finger a little
    // wide still turns it.
    if page + 1 < pages {
        out.push(Hit { rect: Rect::new(t.m.w as f32 * 0.66, y - t.m.dp(12.0), t.m.w as f32 * 0.34 - t.m.margin, ph + t.m.dp(24.0)), action: turn(page + 1) });
    }
    if page > 0 {
        let wd = widgets::pill(c, t, f, x_prev, y, back, t.pal.search, t.pal.text);
        let left = x_prev - t.m.dp(16.0);
        let right = (x_prev + wd + t.m.dp(8.0)).min(t.m.w as f32 * 0.62);
        out.push(Hit { rect: Rect::new(left, y - t.m.dp(10.0), (right - left).max(wd), ph + t.m.dp(20.0)), action: turn(page - 1) });
    } else {
        widgets::pill(c, t, f, x_prev, y, back, t.pal.search, faint);
    }
    c.text_center(&f.value, &counter, x_counter + w_counter / 2.0, y + ph / 2.0, t.m.sub_px, faint);
    if page + 1 < pages {
        widgets::pill(c, t, f, x_next, y, fwd, t.pal.search, t.pal.text);
    } else {
        widgets::pill(c, t, f, x_next, y, fwd, t.pal.search, faint);
    }
}

/// One application row: the app's own APK icon where it has one, and the
/// coloured Layers tile where it has not.
fn app_row<'a>(app: &'a crate::app::AppRow, fallback: Rgba) -> Row<'a> {
    let mut row = Row::new(&app.label).icon(fallback, Icon::Layers);
    row.sub = Some(app.package.as_str());
    if let Some(icon) = &app.icon {
        row = row.app_icon(icon);
    }
    row
}

/// The applications the data partition holds, newest first, one screen at a
/// time: a screen fits what the phone's height leaves rather than laying the
/// whole list out tall.
pub fn data_apps(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let pill_h = t.m.dp(widgets::PILL_DP);
    let top = if t.m.sheet {
        t.m.content_top + 2.0 * (pill_h + t.m.dp(10.0))
    } else {
        t.m.content_top
    };
    let mut c = page(cx);
    let mut out = Vec::new();
    let rt = app_rows_theme(t);
    // The marked list sits a touch lower than the pager above it, using the
    // slack the taller eight-row page leaves; it still reaches the bottom.
    let list_top = top + t.m.dp(10.0);
    let mut sample = Row::new("Ag").icon(PURPLE, Icon::Layers);
    sample.sub = Some("com.example.app");
    let per = rows_that_fit(&rt, f, list_top, &sample);
    let mut rows: Vec<Row> = Vec::new();
    let mut acts: Vec<Action> = Vec::new();
    let mut pages = 1usize;
    match &s.data_apps {
        None => rows.push(Row::new(l.among("正在读取…", "正在讀取…", "Reading…"))),
        Some(Err(why)) => {
            let mut row = Row::new(l.among("读取失败", "讀取失敗", "Not read"));
            row.sub = Some(why.as_str());
            rows.push(row);
        }
        Some(Ok(list)) if list.is_empty() => rows.push(Row::new(l.among("数据分区里没有应用", "資料分區裡沒有應用程式", "No apps in the data partition"))),
        Some(Ok(list)) => {
            pages = list.len().div_ceil(per).max(1);
            let page = s.app_page.min(pages - 1);
            let (from, to) = (page * per, ((page + 1) * per).min(list.len()));
            for (k, a) in list.iter().enumerate().take(to).skip(from) {
                rows.push(app_row(a, PURPLE));
                acts.push(Action::OpenDataApp(k));
            }
        }
    }
    let page = s.app_page.min(pages.saturating_sub(1));
    // The search pill stands on the line the back arrow is on; the pager on
    // the title's. A card has neither line: both sit in a strip of its body.
    let ph = pill_h;
    let py = if t.m.sheet { t.m.content_top } else { t.m.back_cy - ph / 2.0 };
    let pager_y = if t.m.sheet {
        t.m.content_top + ph + t.m.dp(10.0)
    } else {
        t.m.title_top + t.m.title_px * 0.46 - ph / 2.0
    };
    let mut x = t.m.w as f32 - t.m.margin;
    let search_label = l.among("搜索应用", "搜尋應用程式", "Search apps");
    let w = widgets::pill_width(&c, t, f, search_label);
    x -= w;
    let wd = widgets::pill(&mut c, t, f, x, py, search_label, t.pal.search, t.pal.text);
    out.push(pill_hit(t, x, py, wd, ph, Action::SearchApps));
    let sys_label = l.among("系统应用", "系統應用", "System applications");
    let w = widgets::pill_width(&c, t, f, sys_label);
    x -= t.m.dp(widgets::PILL_GAP_DP) + w;
    let wd = widgets::pill(&mut c, t, f, x, py, sys_label, t.pal.search, t.pal.subtitle);
    out.push(pill_hit(t, x, py, wd, ph, Action::Open(Screen::SystemApps)));
    pager(t, f, &mut c, &mut out, l, pager_y, page, pages, Action::AppPage);
    let listed = widgets::list(&mut c, &rt, f, list_top, &rows);
    out.extend(hits(&listed.rows, &acts));
    Frame::new(t, c, out, l.among("应用管理", "應用管理", "Applications"), top)
}

/// The applications the system came with, laid out as the owner's are but
/// only to be looked at: taking one away keeps the system from starting.
pub fn system_apps(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let pill_h = t.m.dp(widgets::PILL_DP);
    let top = if t.m.sheet {
        t.m.content_top + pill_h + t.m.dp(10.0)
    } else {
        t.m.content_top
    };
    let mut c = page(cx);
    let mut out = Vec::new();
    let mut sample = Row::new("Ag").icon(SLATE, Icon::Layers);
    sample.sub = Some("/system/app");
    let per = rows_that_fit(t, f, top, &sample);
    let mut rows: Vec<Row> = Vec::new();
    let mut acts: Vec<Action> = Vec::new();
    let mut pages = 1usize;
    match &s.system_apps {
        None => rows.push(Row::new(l.among("正在读取…", "正在讀取…", "Reading…"))),
        Some(Err(why)) => {
            let mut row = Row::new(l.among("读取失败", "讀取失敗", "Not read"));
            row.sub = Some(why.as_str());
            rows.push(row);
        }
        Some(Ok(list)) if list.is_empty() => rows.push(Row::new(l.among("没有读到系统应用", "沒有讀到系統應用程式", "No system apps read"))),
        Some(Ok(list)) => {
            pages = list.len().div_ceil(per).max(1);
            let page = s.sys_page.min(pages - 1);
            let (from, to) = (page * per, ((page + 1) * per).min(list.len()));
            for (k, a) in list.iter().enumerate().take(to).skip(from) {
                rows.push(app_row(a, SLATE));
                acts.push(Action::OpenSystemApp(k));
            }
        }
    }
    let page = s.sys_page.min(pages.saturating_sub(1));
    let ph = pill_h;
    let pager_y = if t.m.sheet {
        t.m.content_top
    } else {
        t.m.title_top + t.m.title_px * 0.46 - ph / 2.0
    };
    pager(t, f, &mut c, &mut out, l, pager_y, page, pages, Action::SysPage);
    let listed = widgets::list(&mut c, t, f, top, &rows);
    out.extend(hits(&listed.rows, &acts));
    let bottom = widgets::footnote(&mut c, t, f, listed.bottom, l.among("这些装在系统分区里，不能这样卸载", "這些裝在系統分區裡，不能這樣卸載", "These are in the system's partitions, and are not removed here"));
    Frame::new(t, fit(c, t, bottom), out, l.among("系统应用", "系統應用", "System applications"), top)
}

/// One application's own page: what it is, and what can be done with it.
pub fn app_info(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = m.content_top;
    let Some(app) = &s.app_open else {
        return Frame::new(t, fit(c, t, top), Vec::new(), l.among("应用", "應用", "Application"), top);
    };
    let zone = s.zone();
    let installed = if app.installed > 0 {
        fmt::datetime(l, app.installed, zone)
    } else {
        l.among("未知", "未知", "Unknown").to_string()
    };
    let when = if app.updated > 0 {
        fmt::datetime(l, app.updated, zone)
    } else {
        l.among("未知", "未知", "Unknown").to_string()
    };
    let used = fmt::bytes(app.size);
    let rows = vec![
        Row::new(l.among("包名", "包名", "Package")).icon(SLATE, Icon::Layers).subtitle(app.package.as_str()),
        Row::new(l.among("位置", "位置", "Where")).icon(SLATE, Icon::Folder).subtitle(app.dir.as_str()),
        Row::new(l.among("占用", "佔用", "Space used")).icon(SLATE, Icon::Folder).trail(Trail::Value(&used)),
        Row::new(l.among("安装", "安裝", "Installed")).icon(SLATE, Icon::Install).trail(Trail::Value(&installed)),
        Row::new(l.among("更新", "更新", "Updated")).icon(SLATE, Icon::Clock).trail(Trail::Value(&when)),
    ];
    let list = widgets::list(&mut c, t, f, top, &rows);
    let y = list.bottom;
    let y = if app.system {
        let row = Row::new(l.among("系统应用，不能这样卸载", "系統應用程式，不能這樣卸載", "A system app: not removed here")).icon(SLATE, Icon::Shield);
        let listed = widgets::list(&mut c, t, f, y + m.card_gap, &[row]);
        widgets::footnote(&mut c, t, f, listed.bottom, l.among("这些装在系统分区里，删掉系统就起不来", "這些裝在系統分區裡，刪掉系統就起不來", "These are in the system's partitions; taking one away keeps it from starting"))
    } else {
        // The slide is the one way to take an application away: a row
        // above it used to repeat the same words and looked like a second
        // way in.
        let track = widgets::confirm(&mut c, t, f, y + m.card_gap, l.among("滑动以卸载应用", "滑動以卸載應用程式", "Slide to uninstall"), true, s.confirm);
        out.push(Hit { rect: track, action: Action::Confirm(Confirm::AppRemove) });
        widgets::footnote(&mut c, t, f, track.y + track.h, l.among("卸载会删掉它的安装目录和 /data/data 里的数据", "卸載會刪掉它的安裝目錄和 /data/data 裡的資料", "Uninstalling removes its folder and what it kept in /data/data"))
    };
    Frame::new(t, fit(c, t, y), out, app.label().to_string(), top)
}

/// The images kept of the partitions: copy one out, write one back, or let
/// one go.
pub fn image_backup(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = m.content_top;
    let y = widgets::section_first(&mut c, t, f, top, l.among("导出成镜像", "匯出成映像檔", "Export as an image"));
    let y = match &s.partitions {
        None => widgets::footnote(&mut c, t, f, y, l.among("正在读取分区", "正在讀取分割區", "Reading partitions")),
        Some(Err(error)) => widgets::footnote(&mut c, t, f, y, error),
        Some(Ok(parts)) => {
            let sizes: Vec<String> = parts.iter().map(|part| fmt::bytes(part.size)).collect();
            let rows: Vec<Row> = parts.iter().zip(&sizes).map(|(part, size)| Row::new(&part.name).subtitle(size)).collect();
            let list = widgets::list(&mut c, t, f, y, &rows);
            out.extend(hits(&list.rows, &(0..parts.len()).map(Action::ExportPartition).collect::<Vec<_>>()));
            list.bottom
        }
    };
    let y = widgets::section(&mut c, t, f, y + m.card_gap, l.among("已有的镜像", "已有的映像檔", "Images kept"));
    let y = match &s.image_copies {
        None => widgets::footnote(&mut c, t, f, y, l.among("正在读取", "正在讀取", "Reading")),
        Some(Err(error)) => widgets::footnote(&mut c, t, f, y, error),
        Some(Ok(list)) if list.is_empty() => widgets::footnote(&mut c, t, f, y, l.among("这里还没有镜像", "這裡還沒有映像檔", "No images here yet")),
        Some(Ok(list)) => {
            let details: Vec<String> = list.iter().map(|copy| format!("{} · {}", copy.partition, fmt::bytes(copy.bytes))).collect();
            let rows: Vec<Row> = list
                .iter()
                .zip(&details)
                .enumerate()
                .map(|(at, (copy, detail))| Row::new(&copy.partition).subtitle(detail).trail(Trail::Check(s.image_pick == Some(at))))
                .collect();
            let list = widgets::list(&mut c, t, f, y, &rows);
            out.extend(hits(&list.rows, &(0..list.rows.len()).map(Action::PickImage).collect::<Vec<_>>()));
            list.bottom
        }
    };
    let mut y = y;
    if let Some(Ok(list)) = &s.image_copies
        && let Some(copy) = s.image_pick.and_then(|at| list.get(at))
    {
        let label = format!("{} {}", l.among("写回", "寫回", "Write back"), copy.partition);
        let rows = [
            Row::new(&label).icon(GREEN, Icon::Install),
            Row::new(l.among("删除镜像", "刪除映像檔", "Delete the image")).icon(RED, Icon::Wipe),
        ];
        let actions = [Action::RestoreImage, Action::DeleteImage];
        let list = widgets::list(&mut c, t, f, y + m.card_gap, &rows);
        out.extend(hits(&list.rows, &actions));
        y = list.bottom;
    }
    y = widgets::footnote(
        &mut c,
        t,
        f,
        y,
        l.among(
            "镜像保存在 /sdcard/Skyward/partitions，名字就是分区名；写回会把镜像原样写进同名分区。",
            "映像檔保存在 /sdcard/Skyward/partitions，名字就是分割區名；寫回會把映像原樣寫進同名分割區。",
            "Images live in /sdcard/Skyward/partitions, named for their partition; writing one back writes it over the partition of that name.",
        ),
    );
    Frame::new(t, c.crop_height(fitted(t, y)), out, l.among("镜像备份", "映像備份", "Image backup"), top)
}

/// Writing one image back into its partition.
pub fn image_restore(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let Some(job) = &s.image_restore else {
        return Frame::new(t, { let mut c = long_page(cx); let y = widgets::paragraph(&mut c, t, f, t.m.content_top, l.among("没有正在写回的镜像", "沒有正在寫回的映像檔", "No image is being written back")); fit(c, t, y) }, Vec::new(), l.among("镜像备份", "映像備份", "Image backup"), t.m.content_top);
    };
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let (title, detail, done) = match &job.end {
        None => {
            let done = if job.total == 0 { 0.0 } else { job.done as f32 / job.total as f32 };
            (l.among("正在写回", "正在寫回", "Writing back").to_string(), format!("{} · {}", job.name, fmt::bytes(job.done)), Some(done))
        }
        Some(Ok(bytes)) => (l.among("已写回", "已寫回", "Written").to_string(), format!("{} · {}", job.name, fmt::bytes(*bytes)), Some(1.0)),
        Some(Err(why)) => (l.among("写回失败", "寫回失敗", "Failed").to_string(), why.clone(), None),
    };
    let y = widgets::progress_card(&mut c, t, f, top, &title, &detail, done);
    let label = l.pick(if job.end.is_some() { texts::common::DONE } else { texts::common::STOP });
    let row = widgets::list(&mut c, t, f, y + t.m.dp(16.0), &[Row::new(label).trail(Trail::None)]);
    out.push(Hit { rect: row.rows[0], action: if job.end.is_some() { Action::Back } else { Action::StopRestore } });
    Frame::new(t, fit(c, t, row.bottom), out, l.among("镜像备份", "映像備份", "Image backup"), top)
}

/// The four themes, the accent colour that overrides the chosen theme's own,
/// and the two switches that let the installed system's dark mode or the
/// clock's hour choose one.
pub fn theme_page(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = m.content_top;
    let cards = widgets::theme_cards(&mut c, t, f, l, top, s.theme, t.pal.accent);
    let picks = [
        Action::PickTheme(ThemeKind::Obsidian),
        Action::PickTheme(ThemeKind::Graphite),
        Action::PickTheme(ThemeKind::Midnight),
        Action::PickTheme(ThemeKind::Dawn),
    ];
    out.extend(hits(&cards.rows, &picks));

    let mut y = widgets::section(
        &mut c,
        t,
        f,
        cards.bottom + m.dp(18.0),
        l.among("强调色", "強調色", "Accent colour"),
    );
    let card_h = m.dp(74.0);
    c.fill_round_rect(
        m.margin,
        y,
        m.w as f32 - m.margin * 2.0,
        card_h,
        m.card_radius,
        t.pal.card,
    );
    let swatch = m.dp(34.0);
    let gap = m.dp(5.0);
    let cy = y + card_h / 2.0;
    for (k, &(r, g, b)) in ACCENTS.iter().enumerate() {
        let cx = m.margin + m.dp(16.0) + swatch / 2.0 + (swatch + gap) * k as f32;
        c.fill_circle(cx, cy, swatch / 2.0, Rgba::rgb(r, g, b));
        if s.accent == Some((r, g, b)) {
            c.stroke_circle(cx, cy, swatch / 2.0 + m.dp(3.0), m.dp(2.0), t.pal.text);
        }
        out.push(Hit {
            rect: Rect::new(cx - swatch / 2.0, cy - swatch / 2.0, swatch, swatch),
            action: Action::Accent(Some((r, g, b))),
        });
    }
    y += card_h;
    y = widgets::footnote(
        &mut c,
        t,
        f,
        y,
        l.among(
            "选中的颜色用于开关、滑块和高亮部分；重新选择主题会恢复该主题自带的强调色。",
            "選中的顏色用於開關、滑塊和高亮部分；重新選擇主題會恢復該主題自帶的強調色。",
            "The chosen colour is used for switches, sliders and highlights; choosing a theme again restores that theme's own accent.",
        ),
    );
    y = widgets::footnote(
        &mut c,
        t,
        f,
        y,
        l.among(
            "只换配色，页面布局不变。",
            "只換配色，頁面佈局不變。",
            "Only the colours change; the page layout stays.",
        ),
    );
    y += m.card_gap;

    let wall = match s.wallpaper {
        1 => texts::home_wallpaper::RIDGE,
        2 => texts::home_wallpaper::ORBIT,
        3 => texts::home_wallpaper::DOTS,
        _ => texts::home_wallpaper::NONE,
    };
    let rows = [
        Row::new(l.among("锁屏", "鎖屏", "Lock screen"))
            .subtitle(l.among("时钟、日期、壁纸和行为", "時鐘、日期、桌布和行為", "Clock, date, wallpaper and behaviour"))
            .trail(Trail::Arrow),
        Row::new(l.pick(texts::page::HOME_WALLPAPER)).trail(Trail::Value(l.pick(wall))),
        Row::new(l.among("跟随系统", "跟隨系統", "Follow system"))
            .subtitle(l.among(
                "按安装系统的深色模式自动选择",
                "按安裝系統的深色模式自動選擇",
                "Takes the installed system's dark mode.",
            ))
            .trail(Trail::Switch(s.follow_system_theme)),
        Row::new(l.among("夜间自动深色", "夜間自動深色", "Dark at night"))
            .subtitle(l.among(
                "按所选时区，07:00–19:00 使用晨雾，其余时间使用曜石。",
                "按所選時區，07:00–19:00 使用晨霧，其餘時間使用曜石。",
                "Dawn from 07:00 to 19:00 and Obsidian otherwise, by the clock's zone.",
            ))
            .trail(Trail::Switch(s.night_theme)),
    ];
    let list = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(
        &list.rows,
        &[
            Action::Open(Screen::LockSettings),
            Action::Open(Screen::HomeWallpaper),
            Action::Toggle(Switch::FollowSystemTheme),
            Action::Toggle(Switch::NightTheme),
        ],
    ));
    let y = list.bottom;
    Frame::new(t, fit(c, t, y), out, l.among("主题", "主題", "Theme"), top)
}

/// What the home page says beside its entry to the systems: the one that
/// starts, where a second system is installed, once they are read.
fn systems_value(cx: &Ctx) -> Option<String> {
    let l = cx.state.lang;
    match &cx.state.systems {
        Some(Ok(systems)) => Some(match (&systems.other, starting(systems)) {
            (None, _) => l.pick(texts::home::NO_SECOND_SYSTEM).into(),
            (Some(_), Who::Installed) => systems.installed.name.clone(),
            (Some(other), Who::Other) => other.name.clone(),
        }),
        _ => None,
    }
}

/// A module the phone's root keeps in its data partition, as its folder and
/// its `module.prop` say it.
/// One row of the Root manager's choices: equal-width pills filling the
/// page, the chosen one outlined in the accent. Returns where the next
/// section starts and the touch targets.
fn choice_chips(c: &mut Canvas, t: &Theme, f: &Fonts, y: f32, labels: &[String], selected: Option<usize>, actions: &[Action]) -> (f32, Vec<Hit>) {
    choice_chips_enabled(c, t, f, y, labels, selected, actions, None)
}

/// Like [`choice_chips`], with some choices disabled: they are still drawn,
/// but take no touch.  A choice not named in `enabled` is enabled.
fn choice_chips_enabled(
    c: &mut Canvas,
    t: &Theme,
    f: &Fonts,
    y: f32,
    labels: &[String],
    selected: Option<usize>,
    actions: &[Action],
    enabled: Option<&[bool]>,
) -> (f32, Vec<Hit>) {
    let m = &t.m;
    if labels.is_empty() {
        return (y, Vec::new());
    }
    let gap = m.dp(9.0);
    let h = m.dp(44.0);
    let room = m.w as f32 - m.margin * 2.0;
    let w = (room - gap * labels.len().saturating_sub(1) as f32) / labels.len() as f32;
    let mut x = m.margin;
    let mut out = Vec::new();
    for (i, label) in labels.iter().enumerate() {
        let on = selected == Some(i);
        let off = enabled.is_some_and(|on| !on.get(i).copied().unwrap_or(true));
        c.fill_round_rect(x, y, w, h, h / 2.0, t.pal.card);
        if on && !off {
            c.stroke_round_rect(x, y, w, h, h / 2.0, m.dp(1.8), t.pal.accent);
        }
        let ink = if off { t.pal.value } else if on { t.pal.accent } else { t.pal.text };
        c.text_center_in(&f.heading, label, x + w / 2.0, y + h / 2.0, m.dp(14.0), ink, w - m.dp(12.0));
        if !off && let Some(action) = actions.get(i) {
            out.push(Hit { rect: Rect::new(x, y, w, h), action: *action });
        }
        x += w + gap;
    }
    (y + h + gap, out)
}

/// Root's manager in a card with one action: remove it when installed, or
/// install the saved APK when it is not.
#[allow(clippy::too_many_arguments)]
fn root_manager_card(
    c: &mut Canvas,
    t: &Theme,
    f: &Fonts,
    l: Lang,
    top: f32,
    title: &str,
    subtitle: &str,
    button_label: &str,
    action: Action,
    out: &mut Vec<Hit>,
) -> f32 {
    let m = &t.m;
    let card = Rect::new(m.margin, top, m.w as f32 - m.margin * 2.0, m.dp(96.0));
    c.fill_round_rect(card.x, card.y, card.w, card.h, m.card_radius, t.pal.card);
    icons::tile(c, t, card.x + m.dp(16.0), card.y + m.dp(20.0), BLUE, Icon::Install);
    let text_x = card.x + m.dp(16.0) + m.dp(40.0) + m.dp(14.0);
    let px = m.dp(11.0);
    let btn_w = c.text_width(&f.value, button_label, px) + m.dp(28.0);
    let btn_h = m.dp(36.0);
    let button = Rect::new(card.x + card.w - m.dp(16.0) - btn_w, card.y + m.dp(30.0), btn_w, btn_h);
    let room = (button.x - text_x - m.dp(10.0)).max(m.dp(24.0));
    c.text_top(&f.heading, title, text_x, card.y + m.dp(22.0), m.row_title_px, t.pal.text, Some(room));
    c.text_top(&f.body, subtitle, text_x, card.y + m.dp(51.0), m.dp(11.0), t.pal.subtitle, Some(room));
    c.fill_round_rect(button.x, button.y, button.w, button.h, button.h / 2.0, mix(t.pal.card, t.pal.text, 0.08));
    let ink = if action == Action::RootManagerRemove { t.pal.danger } else { t.pal.text };
    c.text_center_in(&f.value, button_label, button.x + button.w / 2.0, button.y + button.h / 2.0, px, ink, button.w - m.dp(8.0));
    out.push(Hit { rect: button, action });
    card.y + card.h
}

/// The modules on Root's page: a count and the check-updates button, then
/// one card per module with its enable and remove actions, as AERA shows
/// them.  A module's own page is still reached by touching the card.
fn root_modules(c: &mut Canvas, t: &Theme, f: &Fonts, s: &State, top: f32, out: &mut Vec<Hit>) -> f32 {
    let m = &t.m;
    let l = s.lang;
    let mut y = widgets::section(c, t, f, top, l.among("模块", "模組", "Modules"));
    let rows = s.modules.as_ref().and_then(|r| r.as_ref().ok());
    let count = rows.map(|rows| rows.len());
    let count_label = count.map_or_else(
        || l.pick(texts::modules::READING).to_string(),
        |count| l.among(format!("{count} 安装的模块"), format!("{count} 個已安裝模組"), format!("{count} installed modules")),
    );
    let check_label = l.among("检查更新", "檢查更新", "Check updates");
    let check_px = m.dp(11.0);
    let check_w = c.text_width(&f.value, check_label, check_px) + m.dp(28.0);
    let check_h = m.dp(36.0);
    let check = Rect::new(m.w as f32 - m.margin - check_w, y, check_w, check_h);
    c.fill_round_rect(check.x, check.y, check.w, check.h, check.h / 2.0, t.pal.card);
    c.text_center(&f.value, check_label, check.x + check.w / 2.0, check.y + check.h / 2.0, check_px, t.pal.text);
    out.push(Hit { rect: check, action: Action::ModulesCheckUpdates });
    c.text_vc(
        &f.body,
        &count_label,
        m.margin,
        y + check_h / 2.0,
        m.sub_px,
        t.pal.subtitle,
        Some(check.x - m.margin - m.dp(10.0)),
    );
    y += check_h + m.card_gap;
    match s.modules.as_ref() {
        None => return widgets::footnote(c, t, f, y, l.pick(texts::modules::READING)),
        Some(Err(why)) => {
            let top = widgets::footnote(c, t, f, y, l.pick(texts::modules::NOT_READ));
            return widgets::footnote(c, t, f, top, why);
        }
        Some(Ok(list)) if list.is_empty() => {
            return widgets::footnote(c, t, f, y, l.pick(texts::modules::EMPTY));
        }
        Some(Ok(list)) => {
            let card_x = m.margin;
            let card_w = m.w as f32 - m.margin * 2.0;
            let card_h = m.dp(124.0);
            let icon = m.dp(40.0);
            let text_x = card_x + m.dp(16.0) + icon + m.dp(14.0);
            for (at, module) in list.iter().enumerate() {
                let card = Rect::new(card_x, y, card_w, card_h);
                c.fill_round_rect(card.x, card.y, card.w, card.h, m.card_radius, t.pal.card);
                let (tile, tile_x, tile_y) = (m.dp(40.0), card_x + m.dp(16.0), y + m.dp(18.0));
                c.fill_round_rect(tile_x, tile_y, tile, tile, m.dp(11.0), if module.enabled { BLUE } else { t.pal.track });
                if module.enabled {
                    let (cx, cy) = (tile_x + tile / 2.0, tile_y + tile / 2.0);
                    c.line(cx - m.dp(9.0), cy, cx - m.dp(2.5), cy + m.dp(6.0), m.dp(2.1), Rgba::rgb(255, 255, 255));
                    c.line(cx - m.dp(2.5), cy + m.dp(6.0), cx + m.dp(9.0), cy - m.dp(6.0), m.dp(2.1), Rgba::rgb(255, 255, 255));
                }
                let (btn_h, toggle_w, trash_w, gap) = (m.dp(34.0), m.dp(58.0), m.dp(40.0), m.dp(8.0));
                let btn_y = y + m.dp(16.0);
                let trash = Rect::new(card_x + card_w - m.dp(16.0) - trash_w, btn_y, trash_w, btn_h);
                let toggle = Rect::new(trash.x - gap - toggle_w, btn_y, toggle_w, btn_h);
                let button = mix(t.pal.card, t.pal.text, 0.08);
                let title_w = if module.editable {
                    card.w - (text_x - card_x) - (card.w - toggle.x) - m.dp(10.0)
                } else {
                    card.w - (text_x - card_x) - m.dp(16.0)
                };
                c.text_top(&f.heading, &module.name, text_x, y + m.dp(17.0), m.row_title_px, t.pal.text, Some(title_w.max(m.dp(24.0))));
                let note = if module.note.is_empty() { module.about.as_str() } else { module.note.as_str() };
                c.text_top(&f.body, note, text_x, y + m.dp(45.0), m.sub_px, t.pal.subtitle, Some(title_w.max(m.dp(24.0))));
                c.text_top(
                    &f.body,
                    &module.about,
                    text_x,
                    y + m.dp(78.0),
                    m.sub_px,
                    t.pal.subtitle,
                    Some((card.w - (text_x - card_x) - m.dp(16.0)).max(m.dp(24.0))),
                );
                if module.editable {
                    c.fill_round_rect(toggle.x, toggle.y, toggle.w, toggle.h, toggle.h / 2.0, button);
                    c.fill_round_rect(trash.x, trash.y, trash.w, trash.h, trash.h / 2.0, button);
                    let toggle_label = if module.enabled {
                        l.among("禁用", "停用", "Disable")
                    } else {
                        l.among("启用", "啟用", "Enable")
                    };
                    c.text_center_in(&f.value, toggle_label, toggle.x + toggle.w / 2.0, toggle.y + toggle.h / 2.0, m.dp(10.5), t.pal.text, toggle.w - m.dp(8.0));
                    icons::glyph(c, Icon::Wipe, trash.x + trash.w / 2.0, trash.y + trash.h / 2.0, m.dp(17.0), t.pal.text);
                } else {
                    c.text_vc(
                        &f.value,
                        l.among("只读", "唯讀", "Read only"),
                        card_x + card_w - m.dp(16.0) - c.text_width(&f.value, l.among("只读", "唯讀", "Read only"), m.dp(10.5)),
                        y + m.dp(30.0),
                        m.dp(10.5),
                        t.pal.subtitle,
                        None,
                    );
                }
                out.push(Hit { rect: card, action: Action::ModuleOpen(at) });
                if module.editable {
                    out.push(Hit { rect: toggle, action: Action::ModuleToggle(at) });
                    out.push(Hit { rect: trash, action: Action::ModuleRemove(at) });
                }
                y += card_h + m.card_gap;
            }
            y - m.card_gap
        }
    }
}

/// The kernel compatibility card at the top of Root's page, as AERA draws
/// it: one gear, one title, then the release and KMI/slot on two lines.
fn root_kernel_card(c: &mut Canvas, t: &Theme, f: &Fonts, l: Lang, top: f32, kernel: &str, kmi: &str, slot: &str) -> f32 {
    let m = &t.m;
    let card = Rect::new(m.margin, top, m.w as f32 - m.margin * 2.0, m.dp(108.0));
    c.fill_round_rect(card.x, card.y, card.w, card.h, m.card_radius, t.pal.card);
    icons::tile(c, t, card.x + m.dp(16.0), card.y + m.dp(18.0), BLUE, Icon::Gear);
    let text_x = card.x + m.dp(16.0) + m.dp(40.0) + m.dp(14.0);
    let room = (card.x + card.w - m.dp(16.0) - text_x).max(m.dp(24.0));
    c.text_top(
        &f.heading,
        l.among("内核兼容", "核心相容", "Kernel compatibility"),
        text_x,
        card.y + m.dp(17.0),
        m.row_title_px,
        t.pal.text,
        Some(room),
    );
    c.text_top(&f.body, kernel, text_x, card.y + m.dp(48.0), m.dp(9.0), t.pal.subtitle, Some(room));
    let line = l.among(
        format!("精确 KMI：{kmi} · 当前启动槽 {slot}"),
        format!("精確 KMI：{kmi} · 目前啟動槽 {slot}"),
        format!("Exact KMI: {kmi} · active slot {slot}"),
    );
    c.text_top(&f.body, &line, text_x, card.y + m.dp(72.0), m.dp(9.0), t.pal.subtitle, Some(room));
    card.y + card.h
}

/// A rounded button in Root's patch card. Disabled buttons still draw in
/// the place the target has them, but answer no touch.
fn root_patch_button(
    c: &mut Canvas,
    t: &Theme,
    f: &Fonts,
    rect: Rect,
    label: &str,
    enabled: bool,
    action: Option<Action>,
    out: &mut Vec<Hit>,
) {
    let fill = if enabled { mix(t.pal.card, t.pal.text, 0.07) } else { t.pal.track };
    c.fill_round_rect(rect.x, rect.y, rect.w, rect.h, rect.h / 2.0, fill);
    let ink = if enabled { t.pal.text } else { t.pal.value };
    c.text_center_in(&f.value, label, rect.x + rect.w / 2.0, rect.y + rect.h / 2.0, t.m.dp(11.0), ink, rect.w - t.m.dp(8.0));
    if enabled && let Some(action) = action {
        out.push(Hit { rect, action });
    }
}

/// The patch card: the selected target's state, a compact explanation, and
/// the three actions AERA puts in one row.
#[allow(clippy::too_many_arguments)]
fn root_patch_card(
    c: &mut Canvas,
    t: &Theme,
    f: &Fonts,
    l: Lang,
    top: f32,
    target: &str,
    state: &str,
    provider: &str,
    kmi: &str,
    version: &str,
    selected: &str,
    selected_installed: bool,
    selected_version: Option<&str>,
    built_in: bool,
    patched: bool,
    can_restore: bool,
    bundled: bool,
    out: &mut Vec<Hit>,
) -> f32 {
    let m = &t.m;
    let card = Rect::new(m.margin, top, m.w as f32 - m.margin * 2.0, m.dp(160.0));
    c.fill_round_rect(card.x, card.y, card.w, card.h, m.card_radius, t.pal.card);
    let room = card.w - m.dp(32.0);
    c.text_top(
        &f.heading,
        &format!("{target} {state}"),
        card.x + m.dp(16.0),
        card.y + m.dp(17.0),
        m.row_title_px,
        t.pal.text,
        Some(room),
    );
    let detail1 = if built_in {
        l.among(
            format!("已内置 {provider} · KMI {kmi}"),
            format!("已內建 {provider} · KMI {kmi}"),
            format!("{provider} built in · KMI {kmi}"),
        )
    } else if patched {
        l.among(
            format!("已检测到修补 · {provider} 兼容 · KMI {kmi}"),
            format!("已偵測到修補 · {provider} 相容 · KMI {kmi}"),
            format!("Patched LKM detected · {provider}-compatible · KMI {kmi}"),
        )
    } else {
        l.among(
            format!("未检测到修补 · KMI {kmi}"),
            format!("未偵測到修補 · KMI {kmi}"),
            format!("No patch detected · KMI {kmi}"),
        )
    };
    let detail2 = if provider != selected || !selected_installed {
        // The line follows the provider picker: the manager the next patch
        // would use.  Its installed version is the manager's own, not the
        // userspace version of the root that is on the phone now.
        if selected_installed {
            match selected_version {
                Some(v) => l.among(
                    format!("{selected} {v} · 已安装"),
                    format!("{selected} {v} · 已安裝"),
                    format!("{selected} {v} · Installed"),
                ),
                None => l.among(
                    format!("{selected} · 已安装"),
                    format!("{selected} · 已安裝"),
                    format!("{selected} · Installed"),
                ),
            }
        } else {
            l.among(
                format!("{selected} · 未安装"),
                format!("{selected} · 未安裝"),
                format!("{selected} · Not installed"),
            )
        }
    } else if built_in {
        l.among(
            format!("{provider} {version} · 已内置"),
            format!("{provider} {version} · 已內建"),
            format!("{provider} {version} · Built in"),
        )
    } else if bundled {
        l.among(
            format!("{provider} {version} · 已打包，可离线使用"),
            format!("{provider} {version} · 已封裝，可離線使用"),
            format!("{provider} {version} · Bundled and ready offline"),
        )
    } else {
        format!("{provider} {version}")
    };
    c.text_top(&f.body, &detail1, card.x + m.dp(16.0), card.y + m.dp(45.0), m.dp(9.0), t.pal.subtitle, Some(room));
    c.text_top(&f.body, &detail2, card.x + m.dp(16.0), card.y + m.dp(65.0), m.dp(9.0), t.pal.subtitle, Some(room));
    let gap = m.dp(8.0);
    let inner = card.w - m.dp(32.0);
    let usable = inner - gap * 2.0;
    let (first_w, check_w) = (usable * 0.46, usable * 0.26);
    let restore_w = usable - first_w - check_w;
    let btn_y = card.y + m.dp(96.0);
    let btn_h = m.dp(48.0);
    let first = Rect::new(card.x + m.dp(16.0), btn_y, first_w, btn_h);
    let check = Rect::new(first.x + first.w + gap, btn_y, check_w, btn_h);
    let restore = Rect::new(check.x + check.w + gap, btn_y, restore_w, btn_h);
    let selected_patched = provider == selected && selected_installed && (built_in || patched);
    let first_label = if selected_patched {
        l.among("已修补", "已修補", "Patched")
    } else {
        l.among("未修补", "未修補", "Unpatched")
    };
    let (first_action, first_enabled) = (Some(Action::Open(Screen::KernelSu)), true);
    root_patch_button(c, t, f, first, first_label, first_enabled, first_action, out);
    root_patch_button(
        c,
        t,
        f,
        check,
        l.among("请在线检查", "請線上檢查", "Check online"),
        true,
        Some(Action::CheckRootUpdates),
        out,
    );
    root_patch_button(
        c,
        t,
        f,
        restore,
        l.among("恢复备份", "還原備份", "Restore backup"),
        can_restore,
        can_restore.then_some(Action::RestoreKernelSu),
        out,
    );
    card.y + card.h
}

/// Root's own page: the provider to patch with, the boot image it goes
/// into, the manager, and the modules the phone keeps.
pub fn root(cx: &Ctx) -> Frame {
    let (t, f, s, i, l) = (cx.t, cx.f, cx.state, cx.info, cx.state.lang);
    let m = &t.m;
    // The sheet's own height is shorter than the screen and the module cards
    // plus the settings under them can run past three of it; give Root enough
    // canvas that fit() keeps the whole page, footer included.
    let mut c = sheet(cx, cx.t.m.h * 6, cx.t.pal.bg);
    let top = m.content_top;
    let mut out = Vec::new();
    let mut y = top;
    y = widgets::footnote(
        &mut c,
        t,
        f,
        y,
        l.among(
            "由 ksud 提供内核修补与模块管理功能。",
            "由 ksud 提供核心修補與模組管理功能。",
            "Kernel patching and module control provided by ksud.",
        ),
    );
    if let Some(Err(why)) = &s.kernel_su {
        y = widgets::footnote(&mut c, t, f, y, why);
    }
    let status = s.kernel_su.as_ref().and_then(|r| r.as_ref().ok());
    let picked = status.and_then(|st| st.kmis.get(st.default.unwrap_or(0)));
    let provider_channels = [1usize, 2];
    let provider_names = ["FinaSU", "SukiSU Ultra"];
    let selected_provider = provider_channels
        .iter()
        .position(|channel| *channel == s.root_provider)
        .unwrap_or(0);
    if let Some(st) = status {
        let kernel = i.kernel.clone().unwrap_or_else(|| l.pick(texts::kernel_su::NONE).to_string());
        let target_kmi = picked.map(|k| k.id.clone()).unwrap_or_else(|| l.pick(texts::kernel_su::NONE).to_string());
        let current = st.slot.clone().map(|slot| format!("_{}", slot.to_lowercase())).unwrap_or_default();
        y = root_kernel_card(&mut c, t, f, l, y, &kernel, &target_kmi, &current);
        y = widgets::section(&mut c, t, f, y, l.among("根提供者", "根提供者", "Root provider"));
        let labels: Vec<String> = provider_names.iter().map(|name| (*name).to_string()).collect();
        let actions: Vec<Action> = provider_channels.iter().map(|channel| Action::PickRootProvider(*channel)).collect();
        let (next, chip_hits) = choice_chips(&mut c, t, f, y, &labels, Some(selected_provider), &actions);
        out.extend(chip_hits);
        y = next;

        let selected_letter = s
            .root_slot
            .map(|slot| slot.letter().to_string())
            .or_else(|| st.slot.clone())
            .unwrap_or_default();
        if !st.slots.is_empty() {
            y = widgets::section(&mut c, t, f, y, l.among("目标槽位", "目標槽位", "Target slot"));
            let labels: Vec<String> = st
                .slots
                .iter()
                .map(|slot| format!("{}_{}", slot.target, slot.slot.to_lowercase()))
                .collect();
            let selected = st.slots.iter().position(|slot| slot.slot == selected_letter);
            let actions: Vec<Action> = (0..st.slots.len()).map(Action::PickRootSlot).collect();
            let (next, chip_hits) = choice_chips(&mut c, t, f, y, &labels, selected, &actions);
            out.extend(chip_hits);
            y = next;
        }

        let slot_row = st.slots.iter().find(|slot| slot.slot == selected_letter);
        let target_label = slot_row
            .map(|slot| format!("{}_{}", slot.target, slot.slot.to_lowercase()))
            .or_else(|| picked.map(|k| k.target.clone()))
            .unwrap_or_else(|| l.pick(texts::kernel_su::NONE).to_string());
        let boot = slot_row.and_then(|slot| slot.boot).or(st.boot);
        let patched = matches!(boot, Some(BootKind::KernelSu));
        let state = match boot {
            Some(BootKind::KernelSu) => l.among("已修补", "已修補", "Patched").to_string(),
            Some(BootKind::Magisk) => l.among("已检测到 Magisk", "已偵測到 Magisk", "Magisk detected").to_string(),
            Some(BootKind::Stock) => l.among("原厂未修补", "原廠未修補", "Stock, unpatched").to_string(),
            None => l.pick(texts::common::UNREADABLE).to_string(),
        };
        let provider = provider_names[selected_provider];
        // The first line describes the root that is on the phone.  The
        // version line and the manager card follow the provider picker,
        // which is the next patch's provider; a different provider must not
        // inherit the current root's userspace version.
        let current_provider = st.current_provider(provider);
        let version = st.version.clone().unwrap_or_else(|| l.pick(texts::kernel_su::NONE).to_string());
        let selected_manager = st.managers.iter().find(|manager| manager.provider == provider);
        y = root_patch_card(
            &mut c,
            t,
            f,
            l,
            y,
            &target_label,
            &state,
            current_provider,
            &target_kmi,
            &version,
            provider,
            selected_manager.is_some_and(|manager| manager.installed),
            selected_manager.and_then(|manager| manager.version.as_deref()),
            st.built_in,
            patched,
            st.has_backup || patched,
            st.manager.is_some(),
            &mut out,
        );
        y += m.card_gap;

        if let Some(job) = &s.kernel_su_job {
            let working = l.among(
                format!("正在写入{provider}…"),
                format!("正在寫入{provider}…"),
                format!("Writing {provider}…"),
            );
            let (title, detail, done) = match &job.outcome {
                None => (working, provider.to_string(), None),
                Some(KernelSuEnd::Failed(_)) => (l.pick(texts::kernel_su::FAILED).to_string(), String::new(), Some(0.0)),
                Some(KernelSuEnd::Installed { target, .. } | KernelSuEnd::Restored { target }) => {
                    (l.pick(texts::common::DONE).to_string(), target.clone(), Some(1.0))
                }
            };
            y = widgets::progress_card(&mut c, t, f, y, &title, &detail, done);
            if let Some(outcome) = &job.outcome {
                let said = match outcome {
                    KernelSuEnd::Installed { target, backup, manager } => {
                        let mut said = format!("{} {target} · {backup}", l.pick(texts::kernel_su::INSTALLED_TO));
                        if !manager.is_empty() {
                            said.push_str(&format!(" · {manager}"));
                        }
                        said
                    }
                    KernelSuEnd::Restored { target } => format!("{} {target}", l.pick(texts::kernel_su::RESTORED)),
                    KernelSuEnd::Failed(why) => format!("{} {why}", l.pick(texts::kernel_su::FAILED)),
                };
                y = widgets::footnote(&mut c, t, f, y, &said);
            }
            if let Some(version) = &job.fetched {
                let said = format!("{} {version}", l.among(
                    format!("已下载最新{provider}"),
                    format!("已下載最新{provider}"),
                    format!("Downloaded the latest {provider}"),
                ));
                y = widgets::footnote(&mut c, t, f, y, &said);
            }
        }

        let manager = st.managers.iter().find(|manager| manager.provider == provider_names[selected_provider]);
        if let Some(manager) = manager {
            if manager.installed {
                let subtitle = format!(
                    "{} {}",
                    manager.provider,
                    l.among("已安装在 Android 中。", "已安裝在 Android 中。", "is installed in Android.")
                );
                y = root_manager_card(
                    &mut c,
                    t,
                    f,
                    l,
                    y,
                    l.among("已安装的管理器", "已安裝的管理器", "Installed manager"),
                    &subtitle,
                    l.among("卸载", "解除安裝", "Remove"),
                    Action::RootManagerRemove,
                    &mut out,
                );
                y = widgets::footnote(
                    &mut c,
                    t,
                    f,
                    y,
                    l.among("卸载会在下一次启动 Android 后完成。", "解除安裝會在下一次啟動 Android 後完成。", "Removal happens when Android next boots."),
                );
            } else if manager.saved.is_some() {
                y = root_manager_card(
                    &mut c,
                    t,
                    f,
                    l,
                    y,
                    l.among("未安装的管理器", "未安裝的管理器", "Manager not installed"),
                    manager.saved.as_deref().unwrap_or_default(),
                    l.among("安装", "安裝", "Install"),
                    Action::RootManagerInstall,
                    &mut out,
                );
                y = widgets::footnote(
                    &mut c,
                    t,
                    f,
                    y,
                    l.among("安装会在下一次启动 Android 后完成。", "安裝會在下一次啟動 Android 後完成。", "Installation happens when Android next boots."),
                );
            } else {
                let subtitle = format!(
                    "{} {}",
                    manager.provider,
                    l.among("未安装。从 GitHub 下载官方管理应用。", "未安裝。從 GitHub 下載官方管理應用。", "is not installed. Download the official manager from GitHub.")
                );
                y = root_manager_card(
                    &mut c,
                    t,
                    f,
                    l,
                    y,
                    l.among("管理员应用缺失", "管理員應用缺失", "Manager app missing"),
                    &subtitle,
                    l.among("下载并安装", "下載並安裝", "Download and install"),
                    Action::RootManagerDownload,
                    &mut out,
                );
                y = widgets::footnote(
                    &mut c,
                    t,
                    f,
                    y,
                    l.among("下载和安装会在下一次启动 Android 后完成。", "下載和安裝會在下一次啟動 Android 後完成。", "Downloading sets the install for Android's next boot."),
                );
            }
        } else if st.provider.is_none() && st.manager.is_some() {
            y = widgets::footnote(
                &mut c,
                t,
                f,
                y,
                l.among("还没有读到此提供者的管理器状态。", "還沒有讀到此提供者的管理器狀態。", "This provider's manager state has not been read."),
            );
        }
    } else if s.kernel_su.is_none() {
        y = widgets::footnote(&mut c, t, f, y, l.pick(texts::kernel_su::READING));
    }

    y = root_modules(&mut c, t, f, s, y, &mut out);
    y += m.card_gap;
    let lsp = widgets::list(
        &mut c,
        t,
        f,
        y,
        &[Row::new(LSPOSED).icon(PURPLE, Icon::Shield)],
    );
    out.extend(hits(&lsp.rows, &[Action::Open(Screen::Lsp)]));
    let y = lsp.bottom;

    Frame::new(t, fit(c, t, y), out, l.pick(texts::page::ROOT_MANAGER), top)
}

/// The Root provider the picker has chosen for the next patch.
fn selected_root_provider(s: &State) -> &'static str {
    if s.root_provider == 2 { "SukiSU Ultra" } else { "FinaSU" }
}

/// The note under the KMI rows and the patch popup, without the old
/// instruction to copy a provider's APK by hand.
fn kernel_su_note(l: Lang) -> &'static str {
    l.among(
        "默认按内核版本选择 KMI；如果本机需要别的 KMI，可以手动选择。只写入当前槽。",
        "預設依核心版本選擇 KMI；如果本機需要別的 KMI，可以手動選擇。只寫入目前槽位。",
        "The default KMI follows the kernel version; choose another if this phone needs it. Only the current slot is written.",
    )
}

pub fn kernel_su_kmi(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let status = match &s.kernel_su {
        Some(Ok(status)) => status,
        Some(Err(why)) => {
            let mut row = Row::new(l.pick(texts::kernel_su::NOT_READ));
            row.sub = Some(why.as_str());
            let list = widgets::list(&mut c, t, f, top, &[row]);
            return Frame::new(t, fit(c, t, list.bottom), Vec::new(), l.pick(texts::kernel_su::KMI), top);
        }
        None => {
            let y = widgets::footnote(&mut c, t, f, top, l.pick(texts::kernel_su::READING));
            return Frame::new(t, fit(c, t, y), Vec::new(), l.pick(texts::kernel_su::KMI), top);
        }
    };
    let chosen = s.kernel_su_kmi.or(status.default).unwrap_or(0);
    let labels: Vec<String> = status.kmis.iter().map(|k| format!("Android {} · {}", k.android, k.kernel)).collect();
    let rows: Vec<Row> = labels
        .iter()
        .zip(&status.kmis)
        .enumerate()
        .map(|(at, (label, kmi))| Row::new(label).icon(BLUE, Icon::Layers).subtitle(&kmi.target).trail(Trail::Check(at == chosen)))
        .collect();
    let list = widgets::list(&mut c, t, f, top, &rows);
    let mut out = hits(&list.rows, &(0..status.kmis.len()).map(Action::KernelSuKmi).collect::<Vec<_>>());
    let module_value = s
        .kernel_su_ko
        .as_deref()
        .and_then(|path| Path::new(path).file_name().map(|name| name.to_string_lossy().into_owned()))
        .unwrap_or_else(|| l.pick(texts::kernel_su::BUILT_IN).to_string());
    let module = widgets::list(
        &mut c,
        t,
        f,
        list.bottom + t.m.card_gap,
        &[Row::new(l.pick(texts::kernel_su::LOCAL_MODULE)).icon(BLUE, Icon::Layers).trail(Trail::Value(&module_value))],
    );
    out.extend(hits(&module.rows, &[Action::Open(Screen::KernelSuModule)]));
    let y = widgets::footnote(&mut c, t, f, module.bottom, kernel_su_note(l));
    Frame::new(t, fit(c, t, y), out, l.pick(texts::kernel_su::KMI), top)
}

pub fn kernel_su_module(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let mut out = Vec::new();
    let current = s.kernel_su_ko.as_deref().unwrap_or_else(|| l.pick(texts::kernel_su::BUILT_IN));
    let facts = [(l.pick(texts::kernel_su::LOCAL_MODULE), current.to_string())];
    let mut y = widgets::info_card(&mut c, t, f, top, &facts);
    y += t.m.dp(10.0);
    let usb = match &s.usb_drive {
        Some(UsbDrive::Shown) => texts::install::CHOOSE_ON_USB_DRIVE,
        Some(UsbDrive::Unreadable(_)) => texts::usb_drive::UNREADABLE,
        None => texts::usb_drive::WANTED,
    };
    // Internal storage opens with the data partition, which the decrypt
    // page opens or tells why it does not.
    let (storage, storage_action) = if s.data.storage_open() {
        (texts::kernel_su::CHOOSE_KO, Action::Open(Screen::ChooseKo(Place::Storage)))
    } else if s.data == Data::Erased {
        (texts::data::ERASED, Action::Open(Screen::Decrypt))
    } else {
        (texts::decrypt::NEEDED, Action::Open(Screen::Decrypt))
    };
    let rows = [
        Row::new(place_name(l, Place::Storage)).icon(BLUE, Icon::Phone).subtitle(l.pick(storage)),
        Row::new(place_name(l, Place::UsbDrive)).icon(PURPLE, Icon::UsbDrive).subtitle(l.pick(usb)),
        Row::new(l.pick(texts::kernel_su::BUILT_IN)).icon(BLUE, Icon::Layers).trail(Trail::Check(s.kernel_su_ko.is_none())),
    ];
    let list = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(&list.rows, &[
        storage_action,
        Action::Open(Screen::ChooseKo(Place::UsbDrive)),
        Action::KernelSuModuleBuiltIn,
    ]));
    let y = widgets::footnote(&mut c, t, f, list.bottom, l.pick(texts::kernel_su::KO_NOTE));
    Frame::new(t, fit(c, t, y), out, l.pick(texts::kernel_su::LOCAL_MODULE), top)
}

/// KernelSU's payloads: the KMI the kernel picks first, any other the user
/// chooses, and the swipe that writes the chosen one into the current slot.
pub fn kernel_su(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let mut out = Vec::new();
    let name = selected_root_provider(s);
    let status = match &s.kernel_su {
        None => {
            let y = widgets::footnote(&mut c, t, f, top, l.pick(texts::kernel_su::READING));
            return Frame::new(t, fit(c, t, y), out, name, top);
        }
        Some(Err(why)) => {
            let mut row = Row::new(l.pick(texts::kernel_su::NOT_READ));
            row.sub = Some(why.as_str());
            let list = widgets::list(&mut c, t, f, top, &[row]);
            return Frame::new(t, fit(c, t, list.bottom), out, name, top);
        }
        Some(Ok(status)) => status,
    };
    let chosen = s.kernel_su_kmi.or(status.default).unwrap_or(0);
    let picked = status.kmis.get(chosen);
    // The popup is for the provider chosen for the next patch: its manager
    // and its version, not the root that is on the phone now.  The target
    // slot and KMI still come from the phone.
    let manager = status.managers.iter().find(|manager| manager.provider == name);
    let installed = manager.is_some_and(|manager| manager.installed);
    let manager_version = manager
        .and_then(|manager| manager.version.clone())
        .unwrap_or_else(|| l.pick(texts::kernel_su::NONE).to_string());
    let status_text = if installed { l.pick(texts::kernel_su::INSTALLED) } else { l.pick(texts::kernel_su::NOT_INSTALLED) };
    let target = picked.map(|k| k.target.clone()).unwrap_or_else(|| l.pick(texts::kernel_su::NONE).to_string());
    let facts = [
        (l.among("状态", "狀態", "Status"), status_text.to_string()),
        (l.among("版本", "版本", "Version"), manager_version),
        (l.pick(texts::kernel_su::TARGET), target),
    ];
    let mut y = widgets::info_card(&mut c, t, f, top, &facts);
    y += t.m.dp(10.0);
    let kmi_value = picked.map(|k| k.id.clone()).unwrap_or_else(|| l.pick(texts::kernel_su::NONE).to_string());
    let kmi = widgets::list(
        &mut c,
        t,
        f,
        y,
        &[Row::new(l.pick(texts::kernel_su::KMI)).icon(BLUE, Icon::Layers).trail(Trail::Value(&kmi_value))],
    );
    out.extend(hits(&kmi.rows, &[Action::Open(Screen::KernelSuKmi)]));
    y = kmi.bottom + t.m.card_gap;

    let working = l.among(
        format!("正在写入{name}…"),
        format!("正在寫入{name}…"),
        format!("Writing {name}…"),
    );
    let downloaded = l.among(
        format!("已下载最新{name}"),
        format!("已下載最新{name}"),
        format!("Downloaded the latest {name}"),
    );
    if let Some(job) = &s.kernel_su_job {
        let (title, detail, done) = match &job.outcome {
            None => (working, picked.map(|k| format!("{} · {}", k.id, k.target)).unwrap_or_default(), None),
            Some(KernelSuEnd::Failed(_)) => (l.pick(texts::kernel_su::FAILED).to_string(), String::new(), Some(0.0)),
            Some(KernelSuEnd::Installed { target, .. } | KernelSuEnd::Restored { target }) => {
                (l.pick(texts::common::DONE).to_string(), target.clone(), Some(1.0))
            }
        };
        y = widgets::progress_card(&mut c, t, f, y, &title, &detail, done);
        if let Some(outcome) = &job.outcome {
            let said = match outcome {
                KernelSuEnd::Installed { target, backup, manager } => {
                    let mut said = format!("{} {target} · {backup}", l.pick(texts::kernel_su::INSTALLED_TO));
                    if !manager.is_empty() {
                        said.push_str(&format!(" · {manager}"));
                    }
                    said
                }
                KernelSuEnd::Restored { target } => format!("{} {target}", l.pick(texts::kernel_su::RESTORED)),
                KernelSuEnd::Failed(why) => format!("{} {why}", l.pick(texts::kernel_su::FAILED)),
            };
            y = widgets::footnote(&mut c, t, f, y, &said);
        }
        if let Some(version) = &job.fetched {
            let said = format!("{} {version}", downloaded);
            y = widgets::footnote(&mut c, t, f, y, &said);
        }
        let y = widgets::footnote(&mut c, t, f, y, kernel_su_note(l));
        return Frame::new(t, fit(c, t, y), out, name, top);
    }

    let online_label = l.among(
        format!("在线获取最新{name}"),
        format!("線上取得最新{name}"),
        format!("Get the latest {name} online"),
    );
    let online = widgets::list(
        &mut c,
        t,
        f,
        y,
        &[Row::new(&online_label).icon(BLUE, Icon::Globe).trail(Trail::Switch(s.kernel_su_online))],
    );
    out.extend(hits(&online.rows, &[Action::Toggle(Switch::KernelSuOnline)]));
    y = online.bottom + t.m.card_gap;
    y = widgets::footnote(&mut c, t, f, y, l.pick(texts::kernel_su::ONLINE_NOTE));

    // A kernel that carries the chosen provider itself needs no boot image
    // written.  A different provider still needs its own patch.
    let selected_current = status.current_provider(name) == name;
    if selected_current && status.built_in {
        let built_in_note = l.among(
            format!("此内核已内置{name}，只需安装管理器 APK。"),
            format!("此核心已內建{name}，只需安裝管理員 APK。"),
            format!("This kernel already has {name} built in; only its manager app is needed."),
        );
        let y = widgets::footnote(&mut c, t, f, y, &built_in_note);
        return Frame::new(t, fit(c, t, y), out, name, top);
    }

    let label = l.among(
        format!("写入{name}"),
        format!("寫入{name}"),
        format!("Write {name}"),
    );
    let track = widgets::confirm(&mut c, t, f, y + t.m.dp(18.0), &label, true, s.confirm);
    out.push(Hit { rect: track, action: Action::Confirm(Confirm::KernelSu) });
    y = track.y + track.h;
    y = widgets::footnote(&mut c, t, f, y + t.m.dp(8.0), kernel_su_note(l));
    Frame::new(t, fit(c, t, y), out, name, top)
}

/// What the device page says beside its root entry once it has been read.
fn kernel_su_value(cx: &Ctx) -> Option<String> {
    let l = cx.state.lang;
    match &cx.state.kernel_su {
        None => None,
        Some(Err(_)) => Some(l.pick(texts::kernel_su::NOT_READ).to_string()),
        Some(Ok(status)) if status.installed => Some(status.version.clone().unwrap_or_else(|| l.pick(texts::kernel_su::INSTALLED).to_string())),
        Some(Ok(_)) => Some(l.pick(texts::kernel_su::NOT_INSTALLED).to_string()),
    }
}

/// The name LSPosed and its modules go under, which is the same in every
/// language.
const LSPOSED: &str = "LSPosed";

/// The modules LSPosed loads, as its own configuration names them.
pub fn lsp(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let mut y = top;
    // A write that did not go is said over the list, which stays as it was.
    if let Some(note) = &s.lsp_note
        && !s.lsp.is_empty()
    {
        y = widgets::footnote(&mut c, t, f, y, note);
    }
    // The rows borrow their words, so those are built first: a module whose
    // APK gave no label is known by its package, and says it once.
    let lines: Vec<(String, String, bool)> = s
        .lsp
        .iter()
        .map(|m| {
            let said = l.pick(match m.enabled {
                true => texts::modules::ON,
                false => texts::modules::OFF,
            });
            let (name, sub) = match &m.label {
                Some(name) => (name.clone(), format!("{} · {said}", m.package)),
                None => (m.package.clone(), said.to_string()),
            };
            (name, sub, m.enabled)
        })
        .collect();
    let rows: Vec<Row> = match (&s.lsp_note, s.lsp.is_empty()) {
        (Some(note), true) => vec![Row::new(note).trail(Trail::None)],
        (_, true) => vec![Row::new(l.pick(texts::modules::NONE)).trail(Trail::None)],
        _ => lines
            .iter()
            .map(|(name, sub, enabled)| Row::new(name).subtitle(sub).trail(Trail::Switch(*enabled)))
            .collect(),
    };
    let list = widgets::list(&mut c, t, f, y, &rows);
    // The list draws the switch; what is under it turns the module over, and
    // every module of the list has one to turn.
    if !s.lsp.is_empty() {
        for (k, &rect) in list.rows.iter().enumerate() {
            let switch = Rect::new(rect.x + rect.w - t.m.dp(72.0), rect.y, t.m.dp(72.0), rect.h);
            out.push(Hit { rect: switch, action: Action::LspToggle(k) });
        }
    }
    Frame::new(t, fit(c, t, list.bottom), out, LSPOSED, top)
}

/// The modules the phone's own system loads, each with its switch.
pub fn modules(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = long_page(cx);
    let page_top = m.content_top;
    let mut out = Vec::new();
    let top = page_top;
    // The search narrows the modules while it is typed: a name, or what a
    // module says of itself.
    let field_y = widgets::section_first(&mut c, t, f, top, l.among("搜索", "搜尋", "Search"));
    let typed = typing_text(s, &s.modules_search, s.typing);
    let at = if s.typing { s.caret + s.composing.chars().count() } else { s.modules_search.chars().count() };
    let (below, caret) = widgets::text_field_at(&mut c, t, f, field_y, &typed, at);
    let field_top = field_y;
    out.push(Hit { rect: Rect::new(m.margin, field_y, m.w as f32 - m.margin * 2.0, m.dp(56.0)), action: Action::TypeInto(Field::ModulesSearch) });
    let list_top = below + m.card_gap;
    let query = s.modules_search.trim().to_lowercase();
    let mut rows = Vec::new();
    let mut shown: Vec<usize> = Vec::new();
    match &s.modules {
        None => rows.push(Row::new(l.pick(texts::modules::READING))),
        Some(Err(why)) => {
            let mut row = Row::new(l.pick(texts::modules::NOT_READ));
            row.sub = Some(why.as_str());
            rows.push(row);
        }
        Some(Ok(list)) if list.is_empty() => rows.push(Row::new(l.pick(texts::modules::EMPTY))),
        Some(Ok(list)) => {
            for (at, module) in list.iter().enumerate() {
                if !query.is_empty()
                    && !(module.name.to_lowercase().contains(&query) || module.about.to_lowercase().contains(&query) || module.note.to_lowercase().contains(&query))
                {
                    continue;
                }
                shown.push(at);
                let sub = match (module.editable, module.enabled, module.removing, module.pending, module.note.is_empty()) {
                    (false, ..) => l.pick(texts::modules::READ_ONLY),
                    (true, _, true, _, _) => l.pick(texts::modules::REMOVING),
                    (true, true, false, true, _) => l.pick(texts::modules::PENDING),
                    (true, false, false, _, _) => l.among("未启动", "未啟動", "Not started"),
                    (true, true, false, false, false) => module.note.as_str(),
                    (true, true, false, false, true) => module.about.as_str(),
                };
                let trail = if module.editable { Trail::Switch(module.enabled) } else { Trail::None };
                rows.push(Row::new(&module.name).icon(BLUE, Icon::Layers).subtitle(sub).trail(trail));
            }
            if shown.is_empty() {
                rows.push(Row::new(l.among("没有匹配的模块", "沒有符合的模組", "No module matches")));
            }
        }
    }
    let list = widgets::list(&mut c, t, f, list_top, &rows);
    if rows.len() == shown.len() {
        let opens: Vec<Action> = shown.iter().map(|&at| Action::ModuleOpen(at)).collect();
        out.extend(hits(&list.rows, &opens));
    }
    // The switch is part of the row that opens the module, so its own
    // touch target goes over the row: the switch turns it off and on, the
    // rest of the row opens it.
    for (k, row) in list.rows.iter().enumerate() {
        if let Some(&at) = shown.get(k)
            && matches!(s.modules.as_ref(), Some(Ok(list)) if list.get(at).is_some_and(|m| m.editable))
        {
            let w = t.m.dp(88.0);
            out.push(Hit { rect: Rect::new(row.x + row.w - w, row.y, w, row.h), action: Action::ModuleToggle(at) });
        }
    }
    let mut y = list.bottom;
    if let Some(Ok(rows)) = &s.modules
        && rows.iter().any(|module| module.editable && module.enabled)
    {
        let off = widgets::list(
            &mut c,
            t,
            f,
            y + t.m.card_gap,
            &[Row::new(l.among("全部禁用（安全救砖）", "全部停用（安全救磚）", "Switch every module off")).tint(t.pal.danger).trail(Trail::None)],
        );
        out.extend(hits(&off.rows, &[Action::ModuleDisableAll]));
        y = off.bottom;
    }
    let y = widgets::footnote(&mut c, t, f, y, l.pick(texts::modules::NOTE));
    if s.typing {
        keyboard_hits(&mut c, t, f, s, l.among("完成", "完成", "Done"), &mut out);
    }
    Frame { caret: s.typing.then_some(caret), text_field: Some(Rect::new(m.margin, field_top, m.w as f32 - m.margin * 2.0, m.dp(56.0))), ..Frame::new(t, fit(c, t, y), out, l.pick(texts::modules::TITLE), page_top) }
}

/// One module: what it says of itself, its switch, and its removal mark.
pub fn module_info(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let at = s.module_at.unwrap_or(0);
    let picked = match &s.modules {
        Some(Ok(list)) => list.get(at),
        _ => None,
    };
    let Some(m) = picked else {
        return Frame::new(t, c, Vec::new(), l.pick(texts::modules::TITLE), top);
    };
    let state = match (m.enabled, m.removing) {
        (true, true) => l.pick(texts::modules::REMOVING),
        (true, false) => l.among("已启动", "已啟動", "Started"),
        (false, _) => l.among("未启动", "未啟動", "Not started"),
    };
    let facts = [
        (l.pick(texts::fonts::VERSION), m.note.clone()),
        (l.pick(texts::kernel_su::STATUS), state.to_string()),
        (l.pick(texts::common::LOCATION), format!("/data/adb/modules/{}", m.id)),
    ];
    let y = widgets::info_card(&mut c, t, f, top, &facts);
    if !m.editable {
        let y = widgets::footnote(&mut c, t, f, y + t.m.dp(10.0), l.pick(texts::modules::READ_ONLY));
        return Frame::new(t, fit(c, t, y), Vec::new(), l.pick(texts::modules::TITLE), top);
    }
    let switch_label = l.pick(if m.enabled { texts::modules::TURN_OFF } else { texts::modules::TURN_ON });
    let switched =
        widgets::list(&mut c, t, f, y + t.m.dp(10.0), &[Row::new(switch_label).icon(BLUE, Icon::Layers).trail(Trail::Switch(m.enabled))]);
    let remove_label = l.pick(if m.removing { texts::modules::KEEP } else { texts::modules::UNINSTALL });
    let removed = widgets::list(
        &mut c,
        t,
        f,
        switched.bottom + t.m.card_gap,
        &[Row::new(remove_label).icon(RED, Icon::Wipe).tint(t.pal.danger).trail(Trail::None)],
    );
    let mut out = hits(&switched.rows, &[Action::ModuleToggle(at)]);
    out.extend(hits(&removed.rows, &[Action::ModuleRemove(at)]));
    let y = widgets::footnote(&mut c, t, f, removed.bottom, l.pick(texts::modules::UNINSTALL_NOTE));
    Frame::new(t, fit(c, t, y), out, l.pick(texts::modules::TITLE), top)
}

/// The colour the lock screen's clock takes.
fn lock_clock_colour(t: &Theme, skin: &crate::lock::LockSkin) -> Rgba {
    match skin.clock_colour {
        0 => t.pal.accent,
        1 => Rgba::rgb(0xff, 0xff, 0xff),
        _ => Rgba::rgb(skin.clock_rgb[0], skin.clock_rgb[1], skin.clock_rgb[2]),
    }
}

/// The colour the lock screen's date takes.
fn lock_date_colour(t: &Theme, skin: &crate::lock::LockSkin, clock: Rgba) -> Rgba {
    match skin.date_colour {
        0 => Rgba::rgb(0xff, 0xff, 0xff),
        1 => clock,
        _ => t.pal.accent,
    }
}

/// The lock screen's ground: the picture chosen for it, else the main
/// wallpaper, else a dark ground so the clock reads whatever the page
/// theme is.
fn lock_backdrop(c: &mut Canvas, t: &Theme, s: &State, w: u32, h: u32, scale: f32) {
    if let Some(bg) = crate::wallpaper::backdrop(
        s.wallpaper_file.as_deref(),
        w,
        h,
        s.lock_blur,
        s.wallpaper_dim,
        s.wallpaper_zoom,
        s.wallpaper_pan_x,
        s.wallpaper_pan_y,
        Rgba::rgb(0x0b, 0x0b, 0x0d),
    ) {
        c.blit_at(&bg, 0, 0);
        return;
    }
    if s.wallpaper != 0 {
        let scaled = Theme::of(s.theme, w, h, t.m.px_per_dp * scale);
        paint_wallpaper(c, &scaled, s.wallpaper);
        if s.wallpaper_dim > 0.0 {
            let keep = 1.0 - s.wallpaper_dim.clamp(0.0, 1.0);
            for px in c.data.as_chunks_mut::<4>().0 {
                for channel in &mut px[..3] {
                    *channel = (*channel as f32 * keep).round() as u8;
                }
            }
        }
        return;
    }
    c.fill_rect(0.0, 0.0, w as f32, h as f32, Rgba::rgb(0x0b, 0x0b, 0x0d));
}

/// The lock screen's clock, date and owner, on a ground already painted.
/// `scale` is how much smaller than the phone this face is, so the same
/// code draws both the screen and the editor's little preview.
#[allow(clippy::too_many_arguments)]
pub(crate) fn lock_face(c: &mut Canvas, t: &Theme, f: &Fonts, s: &State, l: crate::Lang, w: u32, h: u32, scale: f32, ambient: bool) {
    let m = &t.m;
    let skin = &s.lock_skin;
    let zone = s.zone();
    let clock = fmt::clock(s.now, zone);
    let clock_colour = lock_clock_colour(t, skin);
    let date_colour = lock_date_colour(t, skin, clock_colour);
    let ink = |colour: Rgba| if ambient { colour.with_alpha(145) } else { colour };
    let (clock_colour, date_colour) = (ink(clock_colour), ink(date_colour));
    let (w_f, h_f) = (w as f32, h as f32);
    let centre = w_f / 2.0;
    let max_w = w_f - m.dp(28.0) * scale;
    let clock_size = skin.clock_size as f32 / 100.0;
    let clock_px = m.title_px * 2.4 * clock_size * scale;
    let analog_d = (m.dp(200.0) * clock_size * scale).min(max_w);
    let clock_h = match skin.clock {
        1 => analog_d,
        2 => clock_px * 0.78 * 2.0,
        _ => clock_px,
    };
    let date = fmt::lock_date(l, s.now, zone, skin.date_style);
    let date_px = m.sub_px * 1.25 * (skin.date_size as f32 / 100.0) * scale;
    let date_lines = if date.is_empty() { 0 } else { date.lines().count() };
    let date_h = date_px * 1.32 * date_lines as f32;
    let show_date = !date.is_empty();
    let owner = if ambient { "" } else { skin.owner.as_str() };
    let owner_px = m.sub_px * 1.05 * scale;
    let owner_h = if owner.is_empty() { 0.0 } else { owner_px * 1.3 };
    let gap = m.dp(10.0) * scale;
    let date_in_group = show_date && skin.date_placement != 2;
    let mut group_h = clock_h;
    if date_in_group {
        group_h += gap + date_h;
    }
    if skin.date_placement == 1 && date_in_group {
        group_h += gap;
    }
    if owner_h > 0.0 {
        group_h += gap + owner_h;
    }
    let min_top = m.dp(90.0) * scale;
    let mut hint_reserve = m.dp(150.0) * scale;
    if show_date && skin.date_placement == 2 {
        hint_reserve += date_h + gap;
    }
    let max_top = (h_f - hint_reserve - group_h).max(min_top);
    let mut y = match skin.clock_placement {
        1 => ((h_f - group_h) / 2.0).clamp(min_top, max_top),
        2 => max_top,
        _ => min_top,
    };
    let draw_date = |c: &mut Canvas, y: f32| -> f32 {
        if date.is_empty() {
            return y;
        }
        let mut at = y;
        for line in date.lines() {
            c.text_center_in(&f.body, line, centre, at + date_px * 0.66, date_px, date_colour, max_w);
            at += date_px * 1.32;
        }
        at
    };
    if skin.date_placement == 1 && date_in_group {
        y = draw_date(c, y) + gap;
    }
    match skin.clock {
        1 => {
            let (cx, cy, r) = (centre, y + analog_d / 2.0, analog_d / 2.0);
            let stroke = (m.dp(2.0) * scale).max(1.0);
            c.stroke_circle(cx, cy, r * 0.94, stroke, clock_colour);
            for i in 0..60 {
                let a = i as f32 * std::f32::consts::TAU / 60.0;
                let (inner, outer) = if i % 5 == 0 { (0.80, 0.90) } else { (0.86, 0.90) };
                c.line(cx + a.cos() * r * inner, cy + a.sin() * r * inner, cx + a.cos() * r * outer, cy + a.sin() * r * outer, if i % 5 == 0 { stroke * 1.4 } else { stroke * 0.7 }, clock_colour);
            }
            let parts: Vec<&str> = clock.split(':').collect();
            let hour: f32 = parts.first().and_then(|v| v.parse().ok()).unwrap_or(0.0);
            let minute: f32 = parts.get(1).and_then(|v| v.parse().ok()).unwrap_or(0.0);
            let hour_a = (hour % 12.0 + minute / 60.0) / 12.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            let minute_a = minute / 60.0 * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
            c.line(cx, cy, cx + hour_a.cos() * r * 0.46, cy + hour_a.sin() * r * 0.46, (m.dp(5.0) * scale).max(1.0), clock_colour);
            c.line(cx, cy, cx + minute_a.cos() * r * 0.66, cy + minute_a.sin() * r * 0.66, (m.dp(3.4) * scale).max(1.0), clock_colour);
            c.fill_circle(cx, cy, (m.dp(4.0) * scale).max(1.0), clock_colour);
        }
        2 => {
            let parts: Vec<&str> = clock.split(':').collect();
            let hour = parts.first().copied().unwrap_or("00");
            let minute = parts.get(1).copied().unwrap_or("00");
            let line_px = clock_px * 0.78;
            let line_h = line_px * 1.0;
            c.text_center_in(&f.title, hour, centre, y + line_h / 2.0, line_px, clock_colour, max_w);
            c.text_center_in(&f.title, minute, centre, y + line_h + line_h / 2.0, line_px, clock_colour, max_w);
        }
        _ => {
            c.text_center_in(&f.title, &clock, centre, y + clock_px * 0.5, clock_px, clock_colour, max_w);
        }
    }
    y += clock_h;
    if date_in_group {
        y += gap;
        if skin.date_placement == 0 {
            y = draw_date(c, y);
        }
    }
    if owner_h > 0.0 {
        y += gap;
        let owner_colour = if ambient { Rgba::rgb(0xff, 0xff, 0xff).with_alpha(145) } else { Rgba::rgb(0xff, 0xff, 0xff) };
        c.text_center_in(&f.body, owner, centre, y + owner_px * 0.65, owner_px, owner_colour, max_w);
    }
    if show_date && skin.date_placement == 2 {
        let date_y = h_f - m.dp(150.0) * scale - date_h;
        draw_date(c, date_y);
    }
    if ambient {
        lock_fingerprint_icon(c, t, s, w, h, scale, true);
    }
}

/// The fingerprint sensor's icon, when the AERA lock uses it and the HAL
/// has placed it. The always-on clock shows it only when its own switch
/// allows it, dimmer than the lock page.
fn lock_fingerprint_icon(c: &mut Canvas, t: &Theme, s: &State, w: u32, h: u32, scale: f32, ambient: bool) {
    if !s.lock_credential.as_ref().is_some_and(|credential| credential.fingerprint) || !s.fingerprint.ready {
        return;
    }
    if ambient && !s.lock_skin.aod_fingerprint {
        return;
    }
    let m = &t.m;
    let radius = s.fingerprint.radius;
    // The HAL reports the sensor area; the lock-screen hint is drawn a
    // little larger than that so it stays readable on both the lock page
    // and the always-on clock.
    let diameter = if radius > 0 { radius as f32 * 2.0 * 1.35 * scale } else { m.dp(64.0) * scale };
    let (fallback_x, fallback_y) = (w as f32 / 2.0, h as f32 * 0.82);
    let cx = if s.fingerprint.x > 0 { s.fingerprint.x as f32 * scale } else { fallback_x };
    let cy = if s.fingerprint.y > 0 { s.fingerprint.y as f32 * scale } else { fallback_y };
    let r = diameter / 2.0;
    let cx = cx.clamp(r + m.dp(4.0), (w as f32 - r - m.dp(4.0)).max(r + m.dp(4.0)));
    let cy = cy.clamp(r + m.dp(4.0), (h as f32 - r - m.dp(4.0)).max(r + m.dp(4.0)));
    let pulse = if ambient {
        0.40
    } else {
        0.65 + 0.35 * (0.5 + 0.5 * (s.anim as f32 / 650.0).sin())
    };
    let ink = t.pal.accent.with_alpha((pulse * 255.0).round() as u8);
    icons::glyph(c, crate::icons::Icon::Fingerprint, cx, cy, diameter, ink);
}

/// The lock screen editor's little phone: the same face as the screen,
/// drawn small, with the bar that brings the lock away under it.
/// The lock's unlock control: the pill at the bottom of the screen.  The
/// page and the touch handler use the same rectangle, so what the eye sees
/// is what the finger hits.
pub(crate) fn lock_gesture_rect(m: &crate::theme::Metrics, w: u32, h: u32, scale: f32) -> Rect {
    let pw = (w as f32 * 0.62).min(w as f32 - m.dp(64.0) * scale);
    let ph = m.dp(58.0) * scale;
    Rect::new((w as f32 - pw) / 2.0, h as f32 - m.dp(78.0) * scale - ph, pw, ph)
}

fn lock_gesture_hint(l: crate::Lang, gesture: usize) -> &'static str {
    match gesture {
        0 => l.among("滑动解锁", "滑動解鎖", "Slide to unlock"),
        2 => l.among("按住解锁", "按住解鎖", "Hold to unlock"),
        _ => l.among("上滑解锁", "上滑解鎖", "Swipe up to unlock"),
    }
}

fn lock_gesture(c: &mut Canvas, t: &Theme, f: &Fonts, s: &State, l: crate::Lang, w: u32, h: u32, scale: f32, preview: bool) -> Option<Hit> {
    let m = &t.m;
    let r = lock_gesture_rect(m, w, h, scale);
    let gesture = s.lock_skin.unlock.min(2);
    let progress = s.lock_progress.clamp(0.0, 1.0);
    let accent = t.pal.accent;
    c.shadow_round_rect(r.x, r.y, r.w, r.h, r.h / 2.0, m.dp(8.0) * scale, Rgba::rgb(0, 0, 0).with_alpha(40));
    c.fill_round_rect(r.x, r.y, r.w, r.h, r.h / 2.0, Rgba::rgb(0x20, 0x23, 0x28).with_alpha(0xcc));
    if gesture == 2 {
        let inset = m.dp(14.0) * scale;
        let barh = (m.dp(5.0) * scale).max(2.0);
        let barw = ((r.w - inset * 2.0) * progress).max(0.0);
        if barw > 0.0 {
            c.fill_round_rect(r.x + inset, r.y + r.h - m.dp(14.0) * scale, barw, barh, barh / 2.0, accent);
        }
    }
    if !preview {
        let hint = lock_gesture_hint(l, gesture);
        c.text_center(&f.body, hint, w as f32 / 2.0, r.y + r.h / 2.0, m.sub_px * 1.1 * scale, Rgba::rgb(0xff, 0xff, 0xff));
    }
    if gesture == 0 {
        let head = r.h / 2.0;
        let kx = r.x + head + (r.w - r.h).max(0.0) * progress;
        c.fill_circle(kx, r.y + r.h / 2.0, head, accent);
    }
    if !preview && gesture == 1 {
        Some(Hit { rect: r, action: Action::Back })
    } else {
        None
    }
}

fn lock_preview(c: &mut Canvas, t: &Theme, f: &Fonts, s: &State, l: crate::Lang, top: f32) -> f32 {
    let m = &t.m;
    let (pw, ph) = (m.dp(152.0), m.dp(300.0));
    let (px_w, px_h) = (pw.round() as u32, ph.round() as u32);
    let scale = px_w as f32 / m.w as f32;
    let mut pv = Canvas::new(px_w, px_h);
    lock_backdrop(&mut pv, t, s, px_w, px_h, scale);
    lock_face(&mut pv, t, f, s, l, px_w, px_h, scale, false);
    let _ = lock_gesture(&mut pv, t, f, s, l, px_w, px_h, scale, true);
    let x = (m.w as f32 - pw) / 2.0;
    c.shadow_round_rect(x, top, pw, ph, m.dp(22.0), m.dp(8.0), Rgba::rgb(0, 0, 0).with_alpha(38));
    c.paint_picture_round_in(&pv, x, top, pw, ph, m.dp(22.0));
    top + ph + m.card_gap
}

/// The lock screen: the time and the date, what the battery is doing, and a
/// swipe up to the page that opens the data partition. Drawn as the phone's
/// own lock screens are, without the page title.
pub fn lock(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = page(cx);
    lock_backdrop(&mut c, t, s, m.w, m.h, 1.0);
    lock_face(&mut c, t, f, s, l, m.w, m.h, 1.0, false);
    let mut out = Vec::new();
    let fingerprint = s.lock_credential.as_ref().is_some_and(|credential| credential.fingerprint);
    let gesture = s.lock_skin.unlock.min(2);
    let hint = if fingerprint {
        l.among("触摸指纹传感器，或使用 PIN 码", "觸摸指紋感應器，或使用 PIN 碼", "Touch the fingerprint sensor, or use your PIN")
    } else {
        lock_gesture_hint(l, gesture)
    };
    if !fingerprint && let Some(hit) = lock_gesture(&mut c, t, f, s, l, m.w, m.h, 1.0, false) {
        out.push(hit);
    }
    if fingerprint {
        lock_fingerprint_icon(&mut c, t, s, m.w, m.h, 1.0, false);
        if let Some(error) = s.fingerprint.error {
            let message = match error {
                crate::lock::FingerprintError::Unavailable => l.among("指纹传感器不可用，请使用 PIN 或密码", "指紋感應器無法使用，請使用 PIN 或密碼", "Fingerprint is unavailable. Use your PIN or password."),
                crate::lock::FingerprintError::NoEnrollment => l.among("没有已录入的指纹，请使用 PIN 或密码", "沒有已錄入的指紋，請使用 PIN 或密碼", "No fingerprint is enrolled. Use your PIN or password."),
                crate::lock::FingerprintError::Lockout => l.among("指纹已暂时锁定，请使用 PIN 或密码", "指紋已暫時鎖定，請使用 PIN 或密碼", "Fingerprint is locked. Use your PIN or password."),
                crate::lock::FingerprintError::Unsupported => l.among("此指纹传感器暂不支持，请使用 PIN 或密码", "此指紋感應器暫不支援，請使用 PIN 或密碼", "This fingerprint sensor is unsupported. Use your PIN or password."),
                crate::lock::FingerprintError::Rejected => l.among("未能识别指纹，请重试", "未能識別指紋，請重試", "Fingerprint not recognized. Try again."),
                crate::lock::FingerprintError::Stopped => l.among("指纹已停止，请使用 PIN 或密码", "指紋已停止，請使用 PIN 或密碼", "Fingerprint stopped. Use your PIN or password."),
            };
            c.text_center_in(&f.body, message, m.w as f32 / 2.0, m.h as f32 - m.dp(88.0), m.sub_px * 0.85, Rgba::rgb(0xff, 0xb4, 0xaa), m.w as f32 - m.dp(48.0));
        }
    }
    if let Some(credential) = &s.lock_credential {
        let label = match credential.kind {
            crate::lock::LockKind::Pin => l.among("使用 PIN", "使用 PIN", "Use PIN"),
            crate::lock::LockKind::Password => l.among("使用密码", "使用密碼", "Use password"),
        };
        let px = m.sub_px * 0.95;
        let cy = m.h as f32 - m.dp(48.0);
        let tw = c.text_width(&f.body, label, px);
        let w = m.w as f32;
        c.text_center(&f.body, label, w / 2.0, cy, px, Rgba::rgb(0xe8, 0xe8, 0xe8));
        out.push(Hit { rect: Rect::new(w / 2.0 - tw / 2.0 - m.dp(24.0), cy - m.dp(24.0), tw + m.dp(48.0), m.dp(48.0)), action: Action::Back });
    }
    Frame { back: false, header: false, ..Frame::new(t, c, out, hint, m.content_top) }
}

/// The control center, as the phone's own opens: the time and date, the tiles
/// that are on or off and the pages they open, four to a row, the brightness
/// under them and the phone's state below. It opens by dragging down from the
/// top of the pages, and closes by dragging up.
/// The control centre's own sheet: a dark layer laid over the page under
/// it, whatever theme the page below keeps, with the clock at its top and
/// the phone's state on a card of its own.
// The sheet is glass, not a card: it lets the page under it through, dark
// enough that the tiles and words stay legible.
const CONTROL_SHEET: Rgba = Rgba::rgb(0x28, 0x29, 0x2d).with_alpha(0x80);
/// A card on that sheet, a step darker than it.
const CONTROL_CARD: Rgba = Rgba::rgb(0x1e, 0x1e, 0x26).with_alpha(0xd9);
/// The track a tile or a capsule stands on while it is off.
const CONTROL_TRACK: Rgba = Rgba::rgb(0x2e, 0x2e, 0x38);

pub fn control(cx: &Ctx) -> Frame {
    // The control centre: the clock, the date beside it and the recovery's
    // name under it lie on the page the sheet is raised over, and the sheet
    // — one dark, rounded layer a little narrower than the screen — holds
    // the tiles, the sliders and the phone's state. It is dark whatever
    // theme the page below keeps.
    // The panel is laid out at 480 dpi whatever the pages use: its sheet,
    // tiles and clock were drawn for it.
    let mut theme = Theme::dark(cx.t.m.w, cx.t.m.h, 480.0 / 160.0);
    theme.pal.bg = CONTROL_SHEET;
    theme.pal.card = CONTROL_CARD;
    theme.pal.track = CONTROL_TRACK;
    theme.pal.switch_off = CONTROL_TRACK;
    theme.pal.accent = cx.t.pal.accent;
    let t = &theme;
    let (f, s, i, l) = (cx.f, cx.state, cx.info, cx.state.lang);
    let m = &t.m;
    // The page is drawn over the one under it, so what it leaves bare stays
    // clear: the clock and the pencil lie on that page, not on the sheet.
    let tall = m.h * 3;
    let Band { rows, cols } = cx.band.unwrap_or(Band { rows: (0, tall), cols: (0, m.w) });
    let mut c = Canvas::band(m.w, tall, rows.0..rows.1, cols.0..cols.1, Rgba::rgb(0, 0, 0).with_alpha(0));
    let mut out = Vec::new();
    let zone = s.zone();
    let (left, right) = (m.margin, m.w as f32 - m.margin);
    let inner = m.dp(16.0);
    let content_x = left + inner;
    let content_right = right - inner;
    // The clock, the date beside it and the recovery's name under it.
    let top = m.status_cy + m.dp(22.0);
    let clock_px = m.title_px * 1.75;
    let clock = fmt::clock(s.now, zone);
    let clock_w = c.text_width(&f.title, &clock, clock_px);
    let date_px = m.sub_px * 1.05;
    let date_y = top + clock_px - date_px * 1.25;
    // The way into the tile editing: a pencil over the last tile column.
    let cell = (right - left) / 4.0;
    let d = m.dp(34.0);
    let (bcx, bcy) = (left + cell * 3.5, top + clock_px * 0.45);
    // The sheet's own shape, and what stands on it: the tiles, the two
    // sliders and the phone's state.
    let panel_top = top + clock_px + m.dp(4.0) + m.sub_px + m.dp(14.0);
    let side = m.dp(56.0);
    let label = m.dp(12.0);
    let pitch = side + label + m.dp(14.0);
    let shown = shown_tiles(s);
    let rows = shown.len().div_ceil(4) as f32;
    let grid_top = panel_top + inner;
    let capsule_h = m.dp(40.0);
    let gap = m.dp(28.0);
    let capsule_w = (content_right - content_x - gap) / 2.0;
    let capsules_y = grid_top + rows * pitch + m.dp(16.0);
    // The sheet runs to ten dp above the panel's foot, both its lower
    // corners rounded, so the page under shows in that strip. The device
    // card and the notifications stand on it.
    let card_h = m.dp(74.0);
    let card_y = capsules_y + capsule_h + m.dp(28.0) + m.dp(11.0);
    let panel_bottom = m.h as f32 - m.dp(15.0);
    let sheet_h = panel_bottom - panel_top;
    let panel_h = sheet_h;
    // The tiles and their two sliders sit on a card of their own, the same
    // backplate the device status card and the notifications use.
    let tiles_card_y = panel_top + m.dp(8.0);
    let tiles_card_h = capsules_y + capsule_h + m.dp(12.0) - tiles_card_y;
    // What lies over the darkened page: the clock, the date, the name and
    // the pencil, in light ink, as the phone's own shade writes them over a
    // page it has darkened.
    let under = t.pal;
    let card_inset = m.dp(8.0);
    let card_left = left + card_inset;
    let card_right = right - card_inset;
    c.text_top(&f.title, &clock, content_x, top, clock_px, under.text, None);
    c.text_top(&f.body, &fmt::date(l, s.now, zone), content_x + clock_w + m.dp(12.0), date_y, date_px, under.text, None);
    c.text_top(&f.body, "Skyward", content_x, top + clock_px + m.dp(4.0), m.sub_px, under.text, None);
    // The sheet's shadow, then the sheet itself, with both lower corners
    // rounded above the ten-dp gap.
    c.shadow_round_rect(left, panel_top, right - left, sheet_h, m.card_radius, m.dp(14.0), Rgba::rgb(0, 0, 0).with_alpha(22));
    c.fill_round_rect(left, panel_top, right - left, sheet_h, m.card_radius, CONTROL_SHEET);
    c.shadow_round_rect(card_left, tiles_card_y, card_right - card_left, tiles_card_h, m.card_radius, m.dp(14.0), Rgba::rgb(0, 0, 0).with_alpha(22));
    c.fill_round_rect(card_left, tiles_card_y, card_right - card_left, tiles_card_h, m.card_radius, t.pal.card);
    c.fill_circle(bcx, bcy, d / 2.0, t.pal.accent);
    let ink = Rgba::rgb(0xff, 0xff, 0xff);
    // A pencil: its shaft, its tip and the band that holds it. It opens the
    // page that chooses the tiles, as a hold on the panel does.
    c.line(bcx - d * 0.20, bcy + d * 0.22, bcx + d * 0.14, bcy - d * 0.18, m.dp(2.4), ink);
    c.line(bcx - d * 0.24, bcy + d * 0.26, bcx - d * 0.13, bcy + d * 0.15, m.dp(2.4), ink);
    c.line(bcx + d * 0.10, bcy - d * 0.24, bcx + d * 0.20, bcy - d * 0.14, m.dp(2.4), ink);
    out.push(Hit {
        rect: Rect::new(bcx - d / 2.0, bcy - d / 2.0, d, d),
        action: Action::Open(Screen::Tiles),
    });
    // The tiles, four to a row, round and with their names under them: on
    // ones in the accent, off ones in the sheet's grey.
    let mut at = 0usize;
    let mut place = |c: &mut Canvas, tile: &Tile, on: bool, name: &str, out: &mut Vec<Hit>| {
        let at_now = at;
        at += 1;
        let cx0 = left + cell * ((at_now % 4) as f32 + 0.5);
        let top0 = grid_top + (at_now / 4) as f32 * pitch;
        let cy0 = top0 + side / 2.0;
        let fill = if on { tile_color(s, tile.id).unwrap_or(t.pal.accent) } else { t.pal.track };
        let icon_ink = if on { Rgba::rgb(0xff, 0xff, 0xff) } else { t.pal.text };
        c.fill_circle(cx0, cy0, side / 2.0, fill);
        icons::glyph(c, tile.icon, cx0, cy0, side * 0.5, icon_ink);
        c.text_center_in(&f.body, name, cx0, cy0 + side / 2.0 + label * 0.9 + m.dp(2.0), label, t.pal.text, cell - m.dp(4.0));
        let hit = Rect::new(cx0 - side / 2.0, top0, side, side + label + m.dp(8.0));
        let action = match tile.action {
            TileAction::Screen(screen) => Action::Open(screen),
            TileAction::Toggle(switch) => Action::Toggle(switch),
            TileAction::Shot => Action::Shot,
            TileAction::Sleep => Action::Sleep,
            TileAction::Torch => Action::Torch,
            TileAction::Power => Action::PowerMenu,
            TileAction::CellularData => Action::CellularDataSwitch,
        };
        out.push(Hit { rect: hit, action });
    };
    for tile in &shown {
        let (on, name) = match tile.id {
            "wlan" => (s.wlan.as_ref().is_some_and(|w| w.power == Power::On), tile_name(l, tile.id).to_string()),
            "transfer" => (s.file_transfer, tile_name(l, tile.id).to_string()),
            "cellular" => (s.cellular_data_on, tile_name(l, tile.id).to_string()),
            "bt" => (s.bluetooth_on, tile_name(l, tile.id).to_string()),
            "torch" => (s.torch, tile_name(l, tile.id).to_string()),
            _ => (false, tile_name(l, tile.id).to_string()),
        };
        place(&mut c, tile, on, &name, &mut out);
    }
    // The brightness and the vibration, as two capsules side by side.
    let capsules = [(Slider::Brightness, s.brightness), (Slider::Vibration, s.vibration)];
    let white = Rgba::rgb(0xff, 0xff, 0xff);
    for (k, (which, level)) in capsules.iter().enumerate() {
        let x = content_x + k as f32 * (capsule_w + gap);
        let y = capsules_y;
        c.fill_round_rect(x, y, capsule_w, capsule_h, capsule_h / 2.0, t.pal.switch_off);
        let filled = (capsule_w * level.clamp(0.0, 1.0)).max(capsule_h);
        c.fill_round_rect(x, y, filled, capsule_h, capsule_h / 2.0, t.pal.accent);
        c.fill_circle(x + capsule_h / 2.0, y + capsule_h / 2.0, capsule_h / 2.0, t.pal.accent);
        let (icx, icy) = (x + capsule_h / 2.0, y + capsule_h / 2.0);
        let r = capsule_h * 0.5;
        if k == 0 {
            // The sun: its disc and eight rays.
            c.fill_circle(icx, icy, r * 0.34, white);
            for ray in 0..8 {
                let a = ray as f32 * std::f32::consts::PI / 4.0;
                let (sin, cos) = a.sin_cos();
                c.line(icx + cos * r * 0.58, icy + sin * r * 0.58, icx + cos * r * 0.86, icy + sin * r * 0.86, m.dp(2.0), white);
            }
        } else {
            // The motor: three bars of different heights.
            for (k, h) in [0.5f32, 0.9, 0.65].into_iter().enumerate() {
                let bx = icx + (k as f32 - 1.0) * r * 0.34 - r * 0.08;
                c.fill_round_rect(bx, icy - r * h / 2.0, r * 0.16, r * h, r * 0.08, white);
            }
        }
        out.push(Hit { rect: Rect::new(x, y, capsule_w, capsule_h), action: Action::Slider(*which) });
    }
    // What the phone is doing, on a card of its own inside the sheet.
    let mut parts: Vec<String> = vec![fmt::data(l, &s.data).to_string()];
    if let Some(slot) = i.slot {
        parts.push(format!("{} {}", l.among("槽位", "槽位", "Slot"), slot.letter()));
    }
    if let Some(battery) = &i.battery {
        parts.push(format!("{}%", battery.level));
        if let Some(temp) = battery.temp {
            parts.push(format!("{:.1}°C", temp as f32 / 10.0));
        }
    }
    c.shadow_round_rect(card_left, card_y, card_right - card_left, card_h, m.card_radius, m.dp(14.0), Rgba::rgb(0, 0, 0).with_alpha(22));
    c.fill_round_rect(card_left, card_y, card_right - card_left, card_h, m.card_radius, t.pal.card);
    let icon_side = m.dp(40.0);
    c.fill_round_rect(card_left + m.dp(18.0), card_y + (card_h - icon_side) / 2.0, icon_side, icon_side, m.dp(12.0), t.pal.accent);
    icons::glyph(&mut c, Icon::Phone, card_left + m.dp(18.0) + icon_side / 2.0, card_y + card_h / 2.0, icon_side * 0.5, Rgba::rgb(0xff, 0xff, 0xff));
    let text_x = card_left + m.dp(18.0) + icon_side + m.dp(16.0);
    c.text_top(&f.heading, l.pick(texts::page::CONTROL_STATUS), text_x, card_y + m.dp(14.0), m.dp(19.0), t.pal.text, None);
    c.text_top(&f.body, &parts.join(" · "), text_x, card_y + m.dp(43.0), m.dp(15.0), t.pal.subtitle, None);
    // The notifications, newest first, as cards of the same kind as the
    // device card. A left sweep on a card opens its delete button on the
    // right; the list scrolls under the card stack.
    let notice_label_y = card_y + card_h + m.dp(20.0);
    let notice_top = notice_label_y + m.dp(27.0);
    let notice_bottom = panel_bottom - m.dp(16.0);
    let notice_view_h = (notice_bottom - notice_top).max(0.0);
    let row_h = m.dp(crate::app::NOTICE_CARD_DP);
    let gap = m.dp(crate::app::NOTICE_GAP_DP);
    let delete_w = m.dp(crate::app::NOTICE_DELETE_DP);
    let row_w = card_right - card_left;
    let count = s.notices.len();
    let content_h = if count == 0 { 0.0 } else { count as f32 * (row_h + gap) - gap };
    let max_scroll = (content_h - notice_view_h).max(0.0);
    let scroll = s.notice_scroll.clamp(0.0, max_scroll);
    let clear_size = m.dp(30.0);
    let mut label_x = card_left;
    if count > 0 {
        let cy = notice_label_y + m.dp(9.0);
        c.fill_circle(card_left + clear_size / 2.0, cy, clear_size / 2.0, RED);
        icons::glyph(&mut c, Icon::Wipe, card_left + clear_size / 2.0, cy, clear_size * 0.5, white);
        out.push(Hit { rect: Rect::new(card_left, cy - clear_size / 2.0, clear_size, clear_size), action: Action::ClearNotices });
        label_x += clear_size + m.dp(10.0);
    }
    c.text_top(&f.heading, l.among("通知", "通知", "Notifications"), label_x, notice_label_y, m.dp(16.0), t.pal.text, None);
    let mut notice_rect = None;
    if count == 0 {
        c.text_top(&f.body, l.among("暂无通知", "暫無通知", "No notifications"), card_left, notice_top, m.dp(15.0), t.pal.subtitle, None);
    } else if notice_view_h > 0.0 {
        let mut list = Canvas::new(row_w.ceil().max(1.0) as u32, notice_view_h.ceil().max(1.0) as u32);
        for (i, notice) in s.notices.iter().enumerate() {
            let text = &notice.text;
            let top = i as f32 * (row_h + gap) - scroll;
            if top >= notice_view_h || top + row_h <= 0.0 {
                continue;
            }
            let open = s.notice_open == Some(i);
            if open {
                list.fill_round_rect(row_w - delete_w, top, delete_w, row_h, m.card_radius, RED);
                list.text_center_in(&f.heading, l.among("删除", "刪除", "Delete"), row_w - delete_w / 2.0, top + row_h / 2.0, m.dp(15.0), white, delete_w - m.dp(12.0));
            }
            let x = if open { -delete_w } else { 0.0 };
            list.shadow_round_rect(x, top, row_w, row_h, m.card_radius, m.dp(14.0), Rgba::rgb(0, 0, 0).with_alpha(22));
            list.fill_round_rect(x, top, row_w, row_h, m.card_radius, t.pal.card);
            let icon_side = m.dp(40.0);
            let ix = x + m.dp(18.0);
            list.fill_round_rect(ix, top + (row_h - icon_side) / 2.0, icon_side, icon_side, m.dp(12.0), t.pal.accent);
            icons::glyph(&mut list, Icon::Bell, ix + icon_side / 2.0, top + row_h / 2.0, icon_side * 0.5, Rgba::rgb(0xff, 0xff, 0xff));
            if notice.count > 1 {
                let badge = m.dp(18.0);
                let bx = ix + icon_side - m.dp(3.0);
                let by = top + (row_h - icon_side) / 2.0 + m.dp(3.0);
                list.fill_circle(bx, by, badge / 2.0, RED);
                let label = if notice.count > 99 { "99+".to_string() } else { notice.count.to_string() };
                list.text_center_in(&f.badge, &label, bx, by, m.dp(10.0), white, badge - m.dp(2.0));
            }
            let text_x = ix + icon_side + m.dp(16.0);
            let text_w = (row_w - m.dp(18.0) - icon_side - m.dp(16.0) - m.dp(14.0)).max(1.0);
            let px = m.dp(16.0);
            let mut lines = widgets::wrap(&list, &f.heading, text, px, text_w);
            let cut = lines.len() > 2;
            if cut {
                lines.truncate(2);
                lines[1].push('…');
            }
            let first_y = if lines.len() <= 1 { top + row_h / 2.0 } else { top + row_h / 2.0 - m.dp(11.0) };
            for (k, line) in lines.iter().enumerate() {
                // A line the wrap closed may carry its closing punctuation a
                // little past the width; only a line this cut short is bound
                // again, so the closing mark is not turned into another ellipsis.
                let width = (cut && k == 1).then_some(text_w);
                list.text_vc(&f.heading, line, text_x, first_y + k as f32 * m.dp(22.0), px, t.pal.text, width);
            }
            let sy = notice_top + top;
            let vis_start = sy.max(notice_top);
            let vis_end = (sy + row_h).min(notice_top + notice_view_h);
            if vis_end > vis_start {
                let hit_right = if open { card_right - delete_w } else { card_right };
                out.push(Hit {
                    rect: Rect::new(card_left, vis_start, hit_right - card_left, vis_end - vis_start),
                    action: Action::NoticeRow(i),
                });
                if open {
                    out.push(Hit {
                        rect: Rect::new(card_right - delete_w, vis_start, delete_w, vis_end - vis_start),
                        action: Action::NoticeDelete(i),
                    });
                }
            }
        }
        c.lay(&list, card_left.round() as i32, notice_top.round() as i32, 1.0);
        notice_rect = Some(Rect::new(card_left, notice_top, row_w, notice_view_h));
    }
    // The dark sheet ends fifteen dp above the foot, with rounded lower
    // corners; the outer glass still covers the whole screen, so the strip
    // below the sheet is glass rather than the page under.
    let end = m.h;
    // The shape of the sheet, for the compose to frost what lies under it:
    // the glass shows the page below blurred, not its words.
    let sheet = Some(Rect::new(left, panel_top, right - left, panel_h));
    Frame { back: false, header: false, sheet, notice_rect, ..Frame::new(t, c.crop_height(end), out, l.pick(texts::page::CONTROL_CENTER), top) }
}

/// "Screen lock" as AERA draws it: a card with its title and status, two
/// side-by-side action buttons, and a full-width remove button once enabled.
fn lock_screen_lock_card(
    c: &mut Canvas,
    t: &Theme,
    f: &Fonts,
    l: Lang,
    top: f32,
    s: &State,
    out: &mut Vec<Hit>,
) -> f32 {
    let m = &t.m;
    let configured = s.lock_credential.is_some();
    let card_x = m.margin;
    let card_w = m.w as f32 - m.margin * 2.0;
    let pad = m.dp(10.0);
    let status_px = m.dp(11.5);
    let gap = m.dp(6.0);
    let btn_h = m.dp(36.0);
    let title_h = m.label_px;
    let status_h = status_px * 1.25;
    let card_h = pad * 2.0 + title_h + m.dp(6.0) + status_h + m.dp(8.0) + btn_h + if configured { gap + btn_h } else { 0.0 };
    let card = Rect::new(card_x, top, card_w, card_h);
    c.fill_round_rect(card.x, card.y, card.w, card.h, m.card_radius, t.pal.card);
    let title = l.among("屏幕锁", "螢幕鎖", "Screen lock");
    c.text_top(&f.label, title, card_x + pad, top + pad, m.label_px, t.pal.accent, Some(card_w - pad * 2.0));
    let status = match &s.lock_credential {
        Some(credential) => match credential.kind {
            crate::lock::LockKind::Pin => l.among("已启用 AERA PIN", "已啟用 AERA PIN", "AERA PIN enabled").to_string(),
            crate::lock::LockKind::Password => l.among("已启用 AERA 密码", "已啟用 AERA 密碼", "AERA password enabled").to_string(),
        },
        None => l.among("未设置 AERA PIN 或密码", "未設定 AERA PIN 或密碼", "No AERA PIN or password set").to_string(),
    };
    c.text_top(
        &f.body,
        &status,
        card_x + pad,
        top + pad + title_h + m.dp(6.0),
        status_px,
        t.pal.subtitle,
        Some(card_w - pad * 2.0),
    );
    let btn_y = top + pad + title_h + m.dp(6.0) + status_h + m.dp(8.0);
    let inner_w = card_w - pad * 2.0;
    let half = (inner_w - gap) / 2.0;
    let (pin_label, pin_action) = if configured {
        (l.among("改用 PIN 码", "改用 PIN 碼", "Change to PIN"), Action::LockAsk(crate::lock::LockAskKind::SetPin))
    } else {
        (l.among("设置 PIN", "設定 PIN", "Set PIN"), Action::LockAsk(crate::lock::LockAskKind::SetPin))
    };
    let (password_label, password_action) = if configured {
        (l.among("改用密码", "改用密碼", "Change to password"), Action::LockAsk(crate::lock::LockAskKind::SetPassword))
    } else {
        (l.among("设置密码", "設定密碼", "Set password"), Action::LockAsk(crate::lock::LockAskKind::SetPassword))
    };
    let button = |c: &mut Canvas, x: f32, y: f32, w: f32, label: &str, ink: Rgba, action: Action, out: &mut Vec<Hit>| {
        c.fill_round_rect(x, y, w, btn_h, m.dp(12.0), mix(t.pal.card, t.pal.text, 0.06));
        c.text_vc(&f.value, label, x + m.dp(12.0), y + btn_h / 2.0, m.dp(12.5), ink, Some(w - m.dp(20.0)));
        out.push(Hit { rect: Rect::new(x, y, w, btn_h), action });
    };
    button(c, card_x + pad, btn_y, half, pin_label, t.pal.text, pin_action, out);
    button(c, card_x + pad + half + gap, btn_y, half, password_label, t.pal.text, password_action, out);
    if configured {
        button(
            c,
            card_x + pad,
            btn_y + btn_h + gap,
            inner_w,
            l.among("移除屏幕锁", "移除螢幕鎖", "Remove screen lock"),
            t.pal.danger,
            Action::LockAsk(crate::lock::LockAskKind::Remove),
            out,
        );
    }
    card.y + card.h
}

/// The AERA-style lock screen editor: a preview, four tabs, and the
/// settings the tab in hand shows.
pub fn lock_settings(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = long_page(cx);
    let top = m.content_top;
    let mut out = Vec::new();
    let mut y = top;

    // The way back to the theme engine, as the phone's own lock editor has.
    let engine = l.among("主题引擎", "主題引擎", "Theme engine");
    let engine_px = m.sub_px * 1.05;
    let engine_w = c.text_width(&f.heading, engine, engine_px) + m.dp(46.0);
    let engine_h = m.dp(40.0);
    let engine_x = m.w as f32 - m.margin - engine_w;
    c.shadow_round_rect(engine_x, y, engine_w, engine_h, engine_h / 2.0, m.dp(6.0), Rgba::rgb(0, 0, 0).with_alpha(22));
    c.fill_round_rect(engine_x, y, engine_w, engine_h, engine_h / 2.0, t.pal.card);
    let (cx0, cy0) = (engine_x + m.dp(19.0), y + engine_h / 2.0);
    c.line(cx0 + m.dp(3.0), cy0 - m.dp(6.0), cx0, cy0, m.dp(2.0), t.pal.accent);
    c.line(cx0, cy0, cx0 + m.dp(3.0), cy0 + m.dp(6.0), m.dp(2.0), t.pal.accent);
    c.text_vc(&f.heading, engine, engine_x + m.dp(29.0), cy0, engine_px, t.pal.accent, None);
    out.push(Hit { rect: Rect::new(engine_x, y, engine_w, engine_h), action: Action::Open(Screen::Theme) });
    y += engine_h + m.card_gap;

    y = lock_preview(&mut c, t, f, s, l, y);

    let tab_names = [
        l.among("时钟", "時鐘", "Clock"),
        l.among("日期", "日期", "Date"),
        l.among("壁纸", "桌布", "Wallpaper"),
        l.among("行为", "行為", "Behaviour"),
    ];
    let tabs: Vec<String> = tab_names.iter().map(|name| (*name).to_string()).collect();
    let tab_actions: Vec<Action> = (0..4).map(Action::LockTab).collect();
    let (next, tab_hits) = choice_chips(&mut c, t, f, y, &tabs, Some(s.lock_tab.min(3)), &tab_actions);
    out.extend(tab_hits);
    y = next;

    match s.lock_tab.min(3) {
        0 => {
            y = widgets::section(&mut c, t, f, y, l.among("时钟样式", "時鐘樣式", "Clock style"));
            let labels: Vec<String> = [l.among("经典", "經典", "Classic"), l.among("指针", "指針", "Analogue"), l.among("上下排列", "上下排列", "Stacked")]
                .iter()
                .map(|name| (*name).to_string())
                .collect();
            let actions: Vec<Action> = (0..3).map(Action::LockClock).collect();
            let (next, hits) = choice_chips(&mut c, t, f, y, &labels, Some(s.lock_skin.clock.min(2)), &actions);
            out.extend(hits);
            y = next;
            y = widgets::section(&mut c, t, f, y, l.among("时钟位置", "時鐘位置", "Clock position"));
            let labels: Vec<String> = [l.among("顶部", "頂部", "Top"), l.among("居中", "居中", "Centre"), l.among("底部", "底部", "Bottom")].iter().map(|v| (*v).to_string()).collect();
            let actions: Vec<Action> = (0..3).map(Action::LockClockPlace).collect();
            let (next, hits) = choice_chips(&mut c, t, f, y, &labels, Some(s.lock_skin.clock_placement.min(2)), &actions);
            out.extend(hits);
            y = next;
            let card = widgets::slider_card(&mut c, t, f, y, Caption::Sun, l.among("时钟大小", "時鐘大小", "Clock size"), (s.lock_skin.clock_size as f32 - 60.0) / 120.0, None);
            out.push(Hit { rect: card.track, action: Action::Slider(Slider::LockClockSize) });
            y = card.bottom + m.card_gap;
            y = widgets::section(&mut c, t, f, y, l.among("时钟颜色", "時鐘顏色", "Clock colour"));
            let labels: Vec<String> = [l.among("跟随强调色", "跟隨強調色", "Follow accent"), l.among("白色", "白色", "White"), l.among("用户选择", "使用者選擇", "User select")].iter().map(|v| (*v).to_string()).collect();
            let actions: Vec<Action> = (0..3).map(Action::LockClockColour).collect();
            let (next, hits) = choice_chips(&mut c, t, f, y, &labels, Some(s.lock_skin.clock_colour.min(2)), &actions);
            out.extend(hits);
            y = next;
            if s.lock_skin.clock_colour == 2 {
                let swatch = m.dp(30.0);
                let gap = m.dp(12.0);
                let total = ACCENTS.len() as f32 * swatch + (ACCENTS.len().saturating_sub(1)) as f32 * gap;
                let mut x = ((m.w as f32 - total) / 2.0).max(m.margin);
                for &(r, g, b) in &ACCENTS {
                    let (cx, cy) = (x + swatch / 2.0, y + swatch / 2.0);
                    c.fill_circle(cx, cy, swatch / 2.0, Rgba::rgb(r, g, b));
                    if s.lock_skin.clock_rgb == [r, g, b] {
                        c.stroke_circle(cx, cy, swatch / 2.0 + m.dp(3.0), m.dp(2.0), t.pal.text);
                    }
                    out.push(Hit { rect: Rect::new(x, y, swatch, swatch), action: Action::LockClockRgb([r, g, b]) });
                    x += swatch + gap;
                }
                y += swatch + m.card_gap;
            }
        }
        1 => {
            y = widgets::section(&mut c, t, f, y, l.among("日期样式", "日期樣式", "Date style"));
            let labels: Vec<String> = [l.among("全部", "全部", "Full"), l.among("简短", "簡短", "Short"), l.among("数字", "數字", "Numeric"), l.among("上下排列", "上下排列", "Stacked"), l.among("隐藏", "隱藏", "Hidden")].iter().map(|v| (*v).to_string()).collect();
            let actions: Vec<Action> = (0..5).map(Action::LockDateStyle).collect();
            let (next, hits) = choice_chips(&mut c, t, f, y, &labels, Some(s.lock_skin.date_style.min(4)), &actions);
            out.extend(hits);
            y = next;
            let card = widgets::slider_card(&mut c, t, f, y, Caption::Sun, l.among("日期大小", "日期大小", "Date size"), (s.lock_skin.date_size as f32 - 60.0) / 140.0, None);
            out.push(Hit { rect: card.track, action: Action::Slider(Slider::LockDateSize) });
            y = card.bottom + m.card_gap;
            y = widgets::section(&mut c, t, f, y, l.among("日期颜色", "日期顏色", "Date colour"));
            let labels: Vec<String> = [l.among("白色", "白色", "White"), l.among("时钟颜色", "時鐘顏色", "Clock colour"), l.among("强调色", "強調色", "Accent")].iter().map(|v| (*v).to_string()).collect();
            let actions: Vec<Action> = (0..3).map(Action::LockDateColour).collect();
            let (next, hits) = choice_chips(&mut c, t, f, y, &labels, Some(s.lock_skin.date_colour.min(2)), &actions);
            out.extend(hits);
            y = next;
            y = widgets::section(&mut c, t, f, y, l.among("日期位置", "日期位置", "Date position"));
            let labels: Vec<String> = [l.among("时钟下方", "時鐘下方", "Below clock"), l.among("时钟上方", "時鐘上方", "Above clock"), l.among("底部", "底部", "Bottom")].iter().map(|v| (*v).to_string()).collect();
            let actions: Vec<Action> = (0..3).map(Action::LockDatePlace).collect();
            let (next, hits) = choice_chips(&mut c, t, f, y, &labels, Some(s.lock_skin.date_placement.min(2)), &actions);
            out.extend(hits);
            y = next;
        }
        2 => {
            let choose = widgets::button(&mut c, t, f, y, l.among("选择锁屏壁纸", "選擇鎖屏桌布", "Choose lock-screen wallpaper"));
            out.push(Hit { rect: choose, action: Action::OpenWallpaper });
            y = choose.y + choose.h + m.card_gap;
            let list = widgets::list(
                &mut c,
                t,
                f,
                y,
                &[Row::new(l.among("使用主壁纸", "使用主桌布", "Use main wallpaper")).trail(Trail::Check(s.wallpaper_file.is_none()))],
            );
            out.extend(hits(&list.rows, &[Action::WallpaperSystem]));
            y = list.bottom;
            if s.wallpaper_file.is_some() {
                y += m.card_gap;
                let adjust = widgets::list(&mut c, t, f, y, &[Row::new(l.among("调整图片", "調整圖片", "Adjust image"))]);
                out.extend(hits(&adjust.rows, &[Action::OpenWallpaper]));
                y = adjust.bottom;
            }
            y += m.card_gap;
            let card = widgets::slider_card(&mut c, t, f, y, Caption::Sun, l.among("壁纸变暗", "桌布變暗", "Wallpaper dimming"), s.wallpaper_dim, None);
            out.push(Hit { rect: card.track, action: Action::Slider(Slider::WallpaperDim) });
            y = card.bottom + m.card_gap;
            let card = widgets::slider_card(&mut c, t, f, y, Caption::Sun, l.among("壁纸模糊", "桌布模糊", "Wallpaper blur"), s.lock_blur, None);
            out.push(Hit { rect: card.track, action: Action::Slider(Slider::LockBlur) });
            y = card.bottom + m.card_gap;
        }
        _ => {
            y = widgets::section(&mut c, t, f, y, l.among("息屏显示", "息屏顯示", "Always-on display"));
            let aod = widgets::list(
                &mut c,
                t,
                f,
                y,
                &[Row::new(l.among("常亮时钟", "常亮時鐘", "Always-on clock"))
                    .subtitle(l.among("息屏时在黑色背景上低亮度显示时钟", "息屏時在黑色背景上低亮度顯示時鐘", "Shows a dim clock on black while the screen is off"))
                    .trail(Trail::Switch(s.lock_skin.aod))],
            );
            out.extend(hits(&aod.rows, &[Action::Toggle(Switch::LockAod)]));
            y = aod.bottom + m.card_gap;
            if s.lock_skin.aod {
                let card = widgets::slider_card(
                    &mut c,
                    t,
                    f,
                    y,
                    Caption::Sun,
                    l.among("AOD 亮度", "AOD 亮度", "AOD brightness"),
                    (s.lock_skin.aod_brightness as f32 - 1.0) / 99.0,
                    None,
                );
                out.push(Hit { rect: card.track, action: Action::Slider(Slider::LockAodBrightness) });
                y = card.bottom + m.card_gap;
                let fp_on = s.lock_credential.as_ref().is_some_and(|credential| credential.fingerprint);
                let note = if fp_on {
                    l.among("息屏时也可用指纹解锁", "息屏時也可用指紋解鎖", "Unlock from the always-on clock too")
                } else {
                    l.among("请先开启指纹解锁", "請先開啟指紋解鎖", "Turn fingerprint unlock on first")
                };
                let row = widgets::list(
                    &mut c,
                    t,
                    f,
                    y,
                    &[Row::new(l.among("息屏指纹解锁", "息屏指紋解鎖", "Fingerprint on AOD"))
                        .subtitle(note)
                        .trail(Trail::Switch(s.lock_skin.aod_fingerprint && fp_on))],
                );
                out.extend(hits(&row.rows, &[Action::LockAodFingerprint]));
                y = row.bottom + m.card_gap;
            }
            y = lock_screen_lock_card(&mut c, t, f, l, y, s, &mut out);
            y += m.card_gap;
            // The AERA fingerprint card: Android's enrolled fingerprints,
            // behind the AERA lock, and its keyboard fallback.
            let fp_on = s.lock_credential.as_ref().is_some_and(|credential| credential.fingerprint);
            let fp_configured = s.lock_credential.is_some();
            y = widgets::section(&mut c, t, f, y, l.among("指纹", "指紋", "Fingerprint"));
            let row = widgets::list(
                &mut c,
                t,
                f,
                y,
                &[Row::new(l.among("指纹解锁", "指紋解鎖", "Fingerprint unlock"))
                    .subtitle(l.among("使用已在 Android 中录入的指纹。", "使用已在 Android 中錄入的指紋。", "Use a fingerprint already enrolled in Android."))
                    .trail(Trail::Switch(fp_on))],
            );
            if fp_configured {
                out.extend(hits(&row.rows, &[Action::LockFingerprint]));
            }
            y = row.bottom;
            if !fp_configured {
                y = widgets::footnote(
                    &mut c,
                    t,
                    f,
                    y,
                    l.among("请先设置 AERA PIN 或密码以启用指纹解锁。", "請先設定 AERA PIN 或密碼以啟用指紋解鎖。", "Set an AERA PIN or password to enable fingerprint unlock."),
                );
            }
            y += m.card_gap;
            if !fp_on {
                y = widgets::section(&mut c, t, f, y, l.among("解锁手势", "解鎖手勢", "Unlock gesture"));
                let labels: Vec<String> = [l.among("滑块", "滑塊", "Slider"), l.among("上滑", "上滑", "Swipe up"), l.among("长按", "長按", "Hold")]
                    .iter()
                    .map(|value| (*value).to_string())
                    .collect();
                let actions: Vec<Action> = (0..3).map(Action::LockUnlock).collect();
                let (next, gesture_hits) = choice_chips(&mut c, t, f, y, &labels, Some(s.lock_skin.unlock.min(2)), &actions);
                out.extend(gesture_hits);
                y = next;
            }
            y = widgets::section(&mut c, t, f, y, l.among("解锁动画", "解鎖動畫", "Unlock animation"));
            let labels: Vec<String> = [l.among("无", "無", "None"), l.among("淡入淡出", "淡入淡出", "Fade")]
                .iter()
                .map(|value| (*value).to_string())
                .collect();
            let actions: Vec<Action> = (0..2).map(Action::LockAnimation).collect();
            let (next, animation_hits) = choice_chips(&mut c, t, f, y, &labels, Some(s.lock_skin.animation.min(1)), &actions);
            out.extend(animation_hits);
            y = next + m.card_gap;
            let owner = if s.lock_skin.owner.trim().is_empty() {
                l.among("没有机主文字", "沒有機主文字", "No owner text").to_string()
            } else {
                s.lock_skin.owner.clone()
            };
            let owner_row = widgets::list(
                &mut c,
                t,
                f,
                y,
                &[Row::new(l.among("机主文字", "機主文字", "Owner text")).subtitle(&owner).trail(Trail::Arrow)],
            );
            out.extend(hits(&owner_row.rows, &[Action::Open(Screen::LockOwner)]));
            y = owner_row.bottom + m.card_gap;
        }
    }

    let reset = widgets::list(
        &mut c,
        t,
        f,
        y + m.card_gap,
        &[Row::new(l.among("重置此部分", "重置此部分", "Reset this section")).trail(Trail::None)],
    );
    out.extend(hits(&reset.rows, &[Action::LockReset]));
    y = reset.bottom;

    Frame::new(t, fit(c, t, y), out, l.among("锁屏", "鎖屏", "Lock screen"), top)
}

/// The owner's words on the lock screen, edited on a page of their own.
pub fn lock_owner(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = page(cx);
    let top = m.content_top;
    let mut out = Vec::new();
    let typed = typing_text(s, &s.lock_skin.owner, s.typing);
    let at = if s.typing { s.caret + s.composing.chars().count() } else { typed.chars().count() };
    let (below, caret) = widgets::text_field_at(&mut c, t, f, top, &typed, at);
    let field = Rect::new(m.margin, top, m.w as f32 - m.margin * 2.0, m.dp(56.0));
    out.push(Hit { rect: field, action: Action::TypeInto(Field::LockOwner) });
    let y = widgets::footnote(
        &mut c,
        t,
        f,
        below + m.card_gap,
        l.among(
            "显示在时钟下方；留空则不显示。最多 160 个字。",
            "顯示在時鐘下方；留空則不顯示。最多 160 個字。",
            "Shown under the clock; empty leaves it out. At most 160 characters.",
        ),
    );
    if s.typing {
        keyboard_hits(&mut c, t, f, s, l.among("完成", "完成", "Done"), &mut out);
    }
    Frame {
        caret: s.typing.then_some(caret),
        text_field: Some(field),
        ..Frame::new(t, fit(c, t, y), out, l.among("机主文字", "機主文字", "Owner text"), top)
    }
}

/// The title of a question on the AERA screen lock's page.
fn lock_ask_title(l: crate::Lang, ask: &crate::lock::LockAsk) -> String {
    match ask.kind {
        crate::lock::LockAskKind::Verify => l.among("解锁 AERA", "解鎖 AERA", "Unlock AERA").to_string(),
        crate::lock::LockAskKind::Remove => l.among("移除 AERA 屏幕锁", "移除 AERA 螢幕鎖", "Remove AERA screen lock").to_string(),
        crate::lock::LockAskKind::EnableFingerprint => l.among("开启指纹解锁", "開啟指紋解鎖", "Enable fingerprint unlock").to_string(),
        crate::lock::LockAskKind::DisableFingerprint => l.among("关闭指纹解锁", "關閉指紋解鎖", "Disable fingerprint unlock").to_string(),
        crate::lock::LockAskKind::SetPin => {
            if ask.existing {
                l.among("更改 AERA PIN", "變更 AERA PIN", "Change AERA PIN").to_string()
            } else {
                l.among("设置 AERA PIN", "設定 AERA PIN", "Set AERA PIN").to_string()
            }
        }
        crate::lock::LockAskKind::SetPassword => {
            if ask.existing {
                l.among("更改 AERA 密码", "變更 AERA 密碼", "Change AERA password").to_string()
            } else {
                l.among("设置 AERA 密码", "設定 AERA 密碼", "Set AERA password").to_string()
            }
        }
    }
}

/// What the credential page asks for at this step.
fn lock_ask_prompt(l: crate::Lang, ask: &crate::lock::LockAsk) -> String {
    if ask.current() {
        return match ask.kind {
            crate::lock::LockAskKind::Verify => l.among("输入 AERA PIN 或密码。", "輸入 AERA PIN 或密碼。", "Enter the AERA PIN or password.").to_string(),
            crate::lock::LockAskKind::Remove => l
                .among("输入当前 AERA PIN 或密码以移除屏幕锁。", "輸入目前 AERA PIN 或密碼以移除螢幕鎖。", "Enter the current AERA PIN or password to remove the screen lock.")
                .to_string(),
            crate::lock::LockAskKind::EnableFingerprint => l
                .among("输入当前 AERA PIN 或密码以开启指纹解锁。", "輸入目前 AERA PIN 或密碼以開啟指紋解鎖。", "Enter the current AERA PIN or password to enable fingerprint unlock.")
                .to_string(),
            crate::lock::LockAskKind::DisableFingerprint => l
                .among("输入当前 AERA PIN 或密码以关闭指纹解锁。", "輸入目前 AERA PIN 或密碼以關閉指紋解鎖。", "Enter the current AERA PIN or password to disable fingerprint unlock.")
                .to_string(),
            _ => l.among("先输入当前 AERA PIN 或密码。", "先輸入目前 AERA PIN 或密碼。", "Enter the current AERA PIN or password first.").to_string(),
        };
    }
    if ask.confirm() {
        return l.among("再次输入以确认。", "再次輸入以確認。", "Enter it again to confirm.").to_string();
    }
    match ask.kind {
        crate::lock::LockAskKind::SetPin => l.among("输入新的 PIN（4 到 16 位数字）。", "輸入新的 PIN（4 到 16 位數字）。", "Enter a new PIN of 4 to 16 digits.").to_string(),
        crate::lock::LockAskKind::SetPassword => l
            .among("输入新的密码（6 到 128 个字符）。", "輸入新的密碼（6 到 128 個字元）。", "Enter a new password of 6 to 128 characters.")
            .to_string(),
        _ => String::new(),
    }
}

/// The button that submits the credential page's question.
fn lock_ask_button(l: crate::Lang, ask: &crate::lock::LockAsk) -> String {
    match ask.kind {
        crate::lock::LockAskKind::Verify => l.among("解锁", "解鎖", "Unlock").to_string(),
        crate::lock::LockAskKind::Remove => l.among("移除", "移除", "Remove").to_string(),
        crate::lock::LockAskKind::EnableFingerprint | crate::lock::LockAskKind::DisableFingerprint => {
            l.among("确认", "確認", "Confirm").to_string()
        }
        crate::lock::LockAskKind::SetPin | crate::lock::LockAskKind::SetPassword => {
            if ask.current() {
                l.among("继续", "繼續", "Continue").to_string()
            } else if ask.confirm() {
                l.among("确认", "確認", "Confirm").to_string()
            } else {
                l.among("下一步", "下一步", "Next").to_string()
            }
        }
    }
}

/// The AERA screen lock's own page: the PIN or password question, a field
/// that keeps what is typed hidden, and the button that answers it.
pub fn lock_credential(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = page(cx);
    let top = m.content_top;
    let mut out = Vec::new();
    let Some(ask) = s.lock_ask.as_ref() else {
        return Frame::new(t, c, out, l.among("AERA 屏幕锁", "AERA 螢幕鎖", "AERA screen lock"), top);
    };
    let title = lock_ask_title(l, ask);
    let mut y = widgets::footnote(&mut c, t, f, top, &lock_ask_prompt(l, ask));
    let shown = "•".repeat(ask.entry.chars().count());
    let typed = typing_text(s, &shown, s.typing);
    let at = if s.typing { s.caret + s.composing.chars().count() } else { shown.chars().count() };
    let (below, caret) = widgets::text_field_at(&mut c, t, f, y, &typed, at);
    let field = Rect::new(m.margin, y, m.w as f32 - m.margin * 2.0, m.dp(56.0));
    out.push(Hit { rect: field, action: Action::TypeInto(Field::LockCredential) });
    y = below + m.card_gap;
    let button_label = lock_ask_button(l, ask);
    let button = widgets::button(&mut c, t, f, y, &button_label);
    out.push(Hit { rect: button, action: Action::LockAskSubmit });
    y = button.y + button.h;
    if let Some(error) = &ask.error {
        y = widgets::footnote(&mut c, t, f, y, error);
    }
    let note = match ask.kind {
        crate::lock::LockAskKind::Verify => l
            .among("AERA 屏幕锁独立于 Android 锁屏。", "AERA 螢幕鎖獨立於 Android 鎖屏。", "The AERA screen lock is separate from Android's.")
            .to_string(),
        crate::lock::LockAskKind::Remove => l.among("移除后，锁屏将直接上滑打开。", "移除後，鎖屏將直接上滑開啟。", "After removal, swiping the lock opens it directly.").to_string(),
        crate::lock::LockAskKind::EnableFingerprint | crate::lock::LockAskKind::DisableFingerprint => l
            .among(
                "指纹来自 Android 已录入的指纹；PIN/密码仍是备用解锁方式。",
                "指紋來自 Android 已錄入的指紋；PIN/密碼仍是備用解鎖方式。",
                "Fingerprints come from Android's enrollment; the PIN/password remains the fallback.",
            )
            .to_string(),
        _ => l
            .among(
                "请记住这个 PIN/密码。忘记后需要清除 /metadata 中的 Skyward 设置。",
                "請記住這個 PIN/密碼。忘記後需要清除 /metadata 中的 Skyward 設定。",
                "Remember this PIN/password. Forgetting it needs the Skyward settings in /metadata cleared.",
            )
            .to_string(),
    };
    y = widgets::footnote(&mut c, t, f, y, &note);
    if s.typing {
        keyboard_hits(&mut c, t, f, s, &button_label, &mut out);
    }
    Frame {
        caret: s.typing.then_some(caret),
        text_field: Some(field),
        ..Frame::new(t, fit(c, t, y), out, title, top)
    }
}

/// The lock screen's wallpaper: the folder its pictures are read from, the
/// installed system's wallpaper or the picture taken, and the pictures the
/// folder holds.
pub fn wallpaper(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = m.content_top;
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::wallpaper::FOLDER));
    let typed = typing_text(s, &s.wallpaper_dir, s.typing);
    let at = if s.typing { s.caret + s.composing.chars().count() } else { s.wallpaper_dir.chars().count() };
    let (below, caret) = widgets::text_field_at(&mut c, t, f, y, &typed, at);
    let field_top = y;
    out.push(Hit { rect: Rect::new(m.margin, y, m.w as f32 - m.margin * 2.0, m.dp(56.0)), action: Action::TypeInto(Field::WallpaperDir) });
    let pick = widgets::list(&mut c, t, f, below + m.card_gap, &[
        Row::new(l.among("选择文件夹", "選擇資料夾", "Choose a folder")).icon(BLUE, Icon::Folder),
    ]);
    out.extend(hits(&pick.rows, &[Action::WallpaperPickFolder]));
    let system = widgets::list(&mut c, t, f, pick.bottom + m.card_gap, &[
        Row::new(l.pick(texts::wallpaper::SYSTEM)).trail(Trail::Check(s.wallpaper_file.is_none())),
    ]);
    out.extend(hits(&system.rows, &[Action::WallpaperSystem]));
    let mut y = system.bottom + m.card_gap;
    // The pictures, two to a row, each with its own preview.
    if !s.wallpaper_files.is_empty() {
        let total = s.wallpaper_files.len();
        const SHOWN: usize = 6;
        let pages = total.div_ceil(SHOWN).max(1);
        let page = s.wallpaper_page.min(pages - 1);
        let heading = if pages > 1 {
            widgets::section(&mut c, t, f, y, &format!("{} · {} / {}", l.pick(texts::wallpaper::PICTURES), page + 1, pages))
        } else {
            widgets::section(&mut c, t, f, y, l.pick(texts::wallpaper::PICTURES))
        };
        let gap = m.dp(12.0);
        let cell_w = (m.w as f32 - m.margin * 2.0 - gap) / 2.0;
        let cell_h = (cell_w * 0.56).round();
        let name_h = m.dp(22.0);
        let mut row_top = heading;
        // Three rows hold six, which is what a page three screens tall
        // holds with the sliders under them.
        for row in s.wallpaper_files.iter().skip(page * SHOWN).take(SHOWN).collect::<Vec<_>>().chunks(2) {
            for (column, path) in row.iter().enumerate() {
                let x = m.margin + column as f32 * (cell_w + gap);
                c.fill_round_rect(x, row_top, cell_w, cell_h, m.card_radius, t.pal.card);
                if let Some(thumb) = crate::wallpaper::thumbnail(path.as_str(), cell_w.round() as u32, cell_h.round() as u32, t.pal.card) {
                    c.paint_picture_round_in(&thumb, x, row_top, cell_w, cell_h, m.card_radius);
                }
                let name = path.rsplit('/').next().unwrap_or(path);
                c.text_top(&f.body, name, x + m.inner, row_top + cell_h + m.dp(4.0), m.dp(11.0), t.pal.subtitle, Some(cell_w - m.inner * 2.0));
                if s.wallpaper_file.as_deref() == Some(path.as_str()) {
                    c.stroke_round_rect(x, row_top, cell_w, cell_h, m.card_radius, m.dp(3.0), t.pal.accent);
                }
                let at = s.wallpaper_files.iter().position(|kept| kept == *path).unwrap_or(0);
                out.push(Hit { rect: Rect::new(x, row_top, cell_w, cell_h + name_h), action: Action::WallpaperPick(at) });
            }
            row_top += cell_h + name_h + gap;
        }
        y = row_top + m.dp(16.0);
        if pages > 1 {
            let mut rows: Vec<Row> = Vec::new();
            let mut acts: Vec<Action> = Vec::new();
            if page > 0 {
                rows.push(Row::new(l.among("上一页", "上一頁", "Previous page")));
                acts.push(Action::WallpaperPage(page - 1));
            }
            if page + 1 < pages {
                rows.push(Row::new(l.among("下一页", "下一頁", "Next page")));
                acts.push(Action::WallpaperPage(page + 1));
            }
            let list = widgets::list(&mut c, t, f, y, &rows);
            out.extend(hits(&list.rows, &acts));
            y = list.bottom + m.dp(16.0);
        }
    }
    // How the chosen picture is shown.
    let section = widgets::section(&mut c, t, f, y + m.card_gap, l.among("调整", "調整", "Adjust"));
    let sliders: [(Slider, &'static str); 6] = [
        (Slider::WallpaperDim, l.among("压暗", "壓暗", "Dim")),
        (Slider::WallpaperZoom, l.among("缩放", "縮放", "Zoom")),
        (Slider::WallpaperPanX, l.among("左右", "左右", "Left / right")),
        (Slider::WallpaperPanY, l.among("上下", "上下", "Up / down")),
        (Slider::LockBlur, l.among("模糊", "模糊", "Blur")),
        (Slider::CardOpacity, l.among("卡片不透明度", "卡片不透明度", "Card opacity")),
    ];
    let mut at = section;
    for (which, label) in sliders {
        let level = match which {
            Slider::WallpaperDim => s.wallpaper_dim,
            Slider::WallpaperZoom => (s.wallpaper_zoom - 1.0) / 3.0,
            Slider::WallpaperPanX => s.wallpaper_pan_x,
            Slider::WallpaperPanY => s.wallpaper_pan_y,
            Slider::LockBlur => s.lock_blur,
            Slider::CardOpacity => (s.card_opacity - 0.2) / 0.8,
            _ => 0.0,
        };
        let card = widgets::slider_card(&mut c, t, f, at, Caption::Sun, label, level, None);
        out.push(Hit { rect: card.track, action: Action::Slider(which) });
        at = card.bottom + m.card_gap;
    }
    y = at;
    let note = s.wallpaper_note.as_deref().unwrap_or(if s.wallpaper_dir.trim().is_empty() {
        l.pick(texts::wallpaper::NOTE)
    } else if s.wallpaper_files.is_empty() {
        l.pick(texts::wallpaper::EMPTY)
    } else {
        l.pick(texts::wallpaper::NOTE)
    });
    y = widgets::footnote(&mut c, t, f, y, note);
    let typing = s.typing;
    if typing {
        keyboard_hits(&mut c, t, f, s, l.pick(texts::wlan::APPLY), &mut out);
    } else {
        y = widgets::footnote(
            &mut c,
            t,
            f,
            y,
            l.among("点上面的文件夹框可以输入路径。", "點上面的資料夾框可以輸入路徑。", "Tap the folder field above to type a path."),
        );
    }
    Frame { caret: typing.then_some(caret), text_field: Some(Rect::new(m.margin, field_top, m.w as f32 - m.margin * 2.0, m.dp(56.0))), ..Frame::new(t, c.crop_height(fitted(t, y)), out, l.pick(texts::wallpaper::TITLE), top) }
}

/// The page that chooses the control center's tiles, and the order they
/// are shown in: one with the switch on is on the center, and the order
/// here is the order there.
pub fn tiles(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    // The tiles on the center come first, in the order they are shown in, so
    // one can be dragged to where it goes; the rest follow it, off.
    let mut order: Vec<(usize, bool)> = Vec::new();
    for id in &s.tiles {
        if let Some(k) = TILES.iter().position(|tile| tile.id == id.as_str())
            && !order.iter().any(|(at, _)| *at == k)
        {
            order.push((k, true));
        }
    }
    for k in 0..TILES.len() {
        if !order.iter().any(|(at, _)| *at == k) {
            order.push((k, false));
        }
    }
    let rows: Vec<Row> = order
        .iter()
        .map(|&(k, on)| {
            let tile = &TILES[k];
            Row::new(tile_name(l, tile.id)).icon(tile_color(s, tile.id).unwrap_or(tile.color), tile.icon).trail(Trail::Switch(on))
        })
        .collect();
    let actions: Vec<Action> = order.iter().map(|&(k, _)| Action::ToggleTile(k)).collect();
    let list = widgets::list(&mut c, t, f, top, &rows);
    let mut out = hits(&list.rows, &actions);
    // The icon is a button of its own: touching it turns the tile's colour.
    for (&(k, _), rect) in order.iter().zip(&list.rows) {
        out.push(Hit { rect: Rect::new(rect.x, rect.y, rect.h, rect.h), action: Action::TileColor(k) });
    }
    Frame::new(t, c.crop_height(fitted(t, list.bottom)), out, l.pick(texts::page::CHOOSE_TILES), top)
}

/// Preferences, opening with the stock「显示与亮度」theme previews.
pub fn settings(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let mut y = widgets::section_first(&mut c, t, f, top, l.pick(texts::settings::BRIGHTNESS));
    let off = fmt::screen_off(l, SCREEN_OFF[s.screen_off]);
    let below = Row::new(l.pick(texts::page::SCREEN_TIMEOUT)).trail(Trail::Value(&off));
    let slider = widgets::slider_card(
        &mut c,
        t,
        f,
        y,
        Caption::Sun,
        l.pick(texts::settings::SCREEN_BRIGHTNESS),
        s.brightness,
        Some(below),
    );
    out.push(Hit {
        rect: slider.track,
        action: Action::Slider(Slider::Brightness),
    });
    if let Some(r) = slider.below {
        out.push(Hit {
            rect: r,
            action: Action::Open(Screen::ScreenOff),
        });
    }
    y = widgets::section(
        &mut c,
        t,
        f,
        slider.bottom,
        l.pick(texts::settings::LOCK_SCREEN),
    );
    let lock = widgets::list(
        &mut c,
        t,
        f,
        y,
        &[Row::new(l.pick(texts::page::DOUBLE_TAP)).trail(Trail::Switch(s.double_tap))],
    );
    out.extend(hits(&lock.rows, &[Action::Toggle(Switch::DoubleTap)]));
    y = widgets::section(
        &mut c,
        t,
        f,
        lock.bottom,
        l.pick(texts::settings::VIBRATION),
    );

    let below = Row::new(l.pick(texts::settings::TOUCH_VIBRATION)).trail(Trail::Switch(s.vibrate));
    let vibration = widgets::slider_card(
        &mut c,
        t,
        f,
        y,
        Caption::Vibrate,
        l.pick(texts::settings::VIBRATION_INTENSITY),
        s.vibration,
        Some(below),
    );
    out.push(Hit {
        rect: vibration.track,
        action: Action::Slider(Slider::Vibration),
    });
    if let Some(r) = vibration.below {
        out.push(Hit {
            rect: r,
            action: Action::Toggle(Switch::Vibrate),
        });
    }
    y = widgets::section(
        &mut c,
        t,
        f,
        vibration.bottom,
        l.pick(texts::settings::GENERAL),
    );
    let general = widgets::list(
        &mut c,
        t,
        f,
        y,
        &[
            Row::new(l.pick(texts::page::LANGUAGE))
                .icon(BLUE, Icon::Globe)
                .trail(Trail::Value(l.name())),
            Row::new(l.pick(texts::page::TIME_ZONE))
                .icon(ORANGE, Icon::Clock)
                .trail(Trail::Value(s.zone_name())),
        ],
    );
    out.extend(hits(
        &general.rows,
        &[
            Action::Open(Screen::Language),
            Action::Open(Screen::TimeZone),
        ],
    ));
    y = widgets::section(
        &mut c,
        t,
        f,
        general.bottom,
        l.pick(texts::settings::APPEARANCE),
    );
    let wallpaper_value = match &s.wallpaper_file {
        Some(path) => path.rsplit('/').next().unwrap_or(path),
        None => l.pick(texts::wallpaper::SYSTEM_VALUE),
    };
    let look = widgets::list(
        &mut c,
        t,
        f,
        y,
        &[
            Row::new(l.among("主题", "主題", "Theme")).icon(GREEN, Icon::Layers),
            Row::new(l.among("锁屏", "鎖屏", "Lock screen")).icon(t.pal.accent, Icon::Lock),
            Row::new(l.pick(texts::settings::WALLPAPER))
                .icon(PURPLE, Icon::Layers)
                .trail(Trail::Value(wallpaper_value)),
            Row::new(l.pick(texts::page::FONTS)).icon(ORANGE, Icon::Log).trail(Trail::Value("MiSans")),
        ],
    );
    out.extend(hits(
        &look.rows,
        &[
            Action::Open(Screen::Theme),
            Action::Open(Screen::LockSettings),
            Action::OpenWallpaper,
            Action::Open(Screen::FontLicense),
        ],
    ));
    y = widgets::section(&mut c, t, f, look.bottom, "USB");
    let usb = widgets::list(
        &mut c,
        t,
        f,
        y,
        &[Row::new(l.pick(texts::settings::FILE_TRANSFER))
            .icon(BLUE, Icon::Usb)
            .trail(Trail::Switch(s.file_transfer))],
    );
    out.extend(hits(&usb.rows, &[Action::Toggle(Switch::FileTransfer)]));
    y = widgets::footnote(&mut c, t, f, usb.bottom, l.pick(texts::settings::FILE_TRANSFER_NOTE));
    let adb = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(l.pick(texts::settings::ADB)).icon(GREEN, Icon::Terminal).trail(Trail::Switch(s.adb))]);
    out.extend(hits(&adb.rows, &[Action::Toggle(Switch::Adb)]));
    y = widgets::footnote(&mut c, t, f, adb.bottom, l.pick(texts::settings::ADB_NOTE));
    y = widgets::section(&mut c, t, f, y, l.among("充电", "充電", "Charging"));
    let charge = widgets::list(&mut c, t, f, y, &[Row::new(l.among("快速充电", "快速充電", "Fast charging")).icon(ORANGE, Icon::Battery).trail(Trail::Switch(s.fast_charge))]);
    out.extend(hits(&charge.rows, &[Action::Toggle(Switch::FastCharge)]));
    y = widgets::footnote(&mut c, t, f, charge.bottom, l.among(
        "开启后提高恢复模式下的充电电流上限，接在充电器上的手机会充得更快；关闭则按厂家的设置充电。",
        "開啟後提高恢復模式下的充電電流上限，接在充電器上的手機會充得更快；關閉則依原廠設定充電。",
        "Raises the current limit while the recovery runs, so a phone on a charger fills faster; switched off, it charges as the maker set it.",
    ));
    Frame::new(
        t,
        fit(c, t, y),
        out,
        l.pick(texts::page::SETTINGS),
        top,
    )
}

/// How long the screen stays on with nothing touched, opened from the
/// settings.
pub fn screen_off(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = page(cx);
    let top = t.m.content_top;
    let labels = SCREEN_OFF.map(|ms| fmt::screen_off(l, ms));
    let rows: Vec<Row> = labels.iter().enumerate().map(|(k, label)| Row::new(label).trail(Trail::Check(s.screen_off == k))).collect();
    let times = widgets::list(&mut c, t, f, top, &rows);
    let picks: Vec<Action> = (0..SCREEN_OFF.len()).map(Action::ScreenOff).collect();
    let y = widgets::footnote(&mut c, t, f, times.bottom, l.pick(texts::screen_off::NOTE));
    if SCREEN_OFF[s.screen_off].is_none() {
        widgets::footnote(&mut c, t, f, y, l.pick(texts::screen_off::STAYS_ON));
    }
    Frame::new(t, c, hits(&times.rows, &picks), l.pick(texts::page::SCREEN_TIMEOUT), top)
}

/// Mount manager: the slot's partitions, each with a switch to mount it
/// read-only or unmount it; one that programs are using says which, and
/// stays.
pub fn mount(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;

    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::mount::PARTITIONS));
    let bottom = match &s.mounts {
        Err(why) => {
            let y = widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::mount::UNREADABLE)).trail(Trail::None)]).bottom;
            widgets::footnote(&mut c, t, f, y, why)
        }
        Ok(mounts) if mounts.is_empty() => widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::mount::NONE)).trail(Trail::None)]).bottom,
        Ok(mounts) => {
            let subs: Vec<String> = mounts
                .iter()
                .map(|m| match m.holders.is_empty() {
                    true => m.point.clone(),
                    false => texts::mount::in_use_by(l, &m.point, m.holders.join(l.pick(texts::list::SEPARATOR))),
                })
                .collect();
            let rows: Vec<Row> = mounts
                .iter()
                .zip(&subs)
                .map(|(m, sub)| {
                    let trail = if m.holders.is_empty() { Trail::Switch(m.mounted) } else { Trail::Text(l.pick(texts::mount::IN_USE)) };
                    Row::new(&m.base).subtitle(sub).trail(trail)
                })
                .collect();
            let list = widgets::list(&mut c, t, f, y, &rows);
            out.extend(list.rows.iter().zip(mounts).enumerate().map(|(i, (&rect, m))| {
                let action = match m.holders.is_empty() {
                    true => Action::MountToggle(i),
                    false => Action::Unavailable(l.pick(texts::mount::CANT_UNMOUNT_IN_USE)),
                };
                Hit { rect, action }
            }));
            let y = match &s.mount_failure {
                Some(failure) => widgets::footnote(&mut c, t, f, list.bottom, &fmt::mount_failure(l, failure)),
                None => list.bottom,
            };
            let about = match cx.info.slot.map(|s| s.letter()) {
                Some(slot) => texts::mount::shows_slot(l, slot),
                None => l.pick(texts::mount::SHOWS).into(),
            };
            widgets::footnote(&mut c, t, f, y, &about)
        }
    };

    Frame::new(t, fit(c, t, bottom), out, l.pick(texts::page::MOUNT), top)
}

/// Who made the recovery, as the footer under About names them.
const AUTHOR: &str = "© 2026 Kirk Lin";

/// About this device, modelled on the stock ColorOS「关于本机」: a large
/// ColorOS card at the top, the phone name and storage, the specification
/// card and the information links.
pub fn about(cx: &Ctx) -> Frame {
    let (t, f, i, l) = (cx.t, cx.f, cx.info, cx.state.lang);
    let m = &t.m;
    let top = m.content_top;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let mut y = about_hero(&mut c, t, f, i, l, top);
    y = about_device_card(&mut c, t, f, i, l, y + m.card_gap);
    let items = about_specs(i, l);
    let title = about_phone_name(l, &i.model);
    y = widgets::about_specs_card(&mut c, t, f, y + m.card_gap, &title, i.build.as_deref(), &items);
    let links = widgets::list(&mut c, t, f, y + m.card_gap, &[
        Row::new(l.among("版本信息", "版本資訊", "Version info")),
        Row::new(l.among("法律信息", "法律資訊", "Legal information")),
    ]);
    out.extend(hits(&links.rows, &[Action::Open(Screen::Specs), Action::Open(Screen::License)]));
    y = links.bottom;
    let footer = format!("Skyward {VERSION} · {AUTHOR}");
    y = widgets::footnote(&mut c, t, f, y + m.card_gap, &footer);
    Frame::new(t, fit(c, t, y), out, l.pick(texts::page::ABOUT), top)
}

/// The phone's name as the stock settings page writes it.
fn about_phone_name(l: Lang, model: &str) -> String {
    match l {
        Lang::Hans | Lang::Hant => model.replacen("OnePlus", "一加", 1),
        _ => model.to_string(),
    }
}

fn about_coloros_version(i: &DeviceInfo) -> String {
    let raw = i.os_version.as_deref().unwrap_or("").trim();
    let raw = raw.strip_prefix("ColorOS").map(str::trim).unwrap_or(raw);
    raw.strip_prefix('V').unwrap_or(raw).to_string()
}

fn about_storage_value(i: &DeviceInfo) -> String {
    let Some(storage) = i.storage.as_ref() else {
        return String::new();
    };
    let total = fmt::capacity_gb(storage.total);
    match storage.free {
        Some(free) => {
            let used = total as f64 - free as f64 / 1e9;
            format!("{used:.0} GB / {total} GB")
        }
        None => format!("{total} GB"),
    }
}

/// The large ColorOS card: gradient field, two soft colour blobs, the
/// wordmark, the installed version and its state.
fn about_hero(c: &mut Canvas, t: &Theme, f: &Fonts, i: &DeviceInfo, l: Lang, top: f32) -> f32 {
    let m = &t.m;
    let x = m.margin;
    let w = m.w as f32 - m.margin * 2.0;
    let h = (w * 0.95).clamp(m.dp(250.0), m.dp(430.0));
    let (start, end) = (Rgba::rgb(0x1d, 0x15, 0x58), Rgba::rgb(0x6f, 0x3b, 0xbc));
    c.fill_round_rect_graded(x, top, w, h, m.card_radius, &|py| mix(start, end, ((py - top) / h).clamp(0.0, 1.0)));
    c.fill_circle(x + w * 0.76, top + h * 0.47, h * 0.23, Rgba::rgb(0xd4, 0x6f, 0xd5).with_alpha(155));
    c.fill_circle(x + w * 0.22, top + h * 0.74, h * 0.22, Rgba::rgb(0xff, 0x8b, 0x4a).with_alpha(160));
    c.fill_circle(x + w * 0.46, top + h * 0.18, h * 0.18, Rgba::rgb(0x3b, 0x2d, 0xa4).with_alpha(170));
    let white = Rgba::rgb(255, 255, 255);
    let coloros = i.codename == "PLQ110";
    let (mark, version, status) = if coloros {
        ("ColorOS", about_coloros_version(i), l.among("已安装", "已安裝", "Installed"))
    } else {
        ("Skyward", VERSION.to_string(), l.among("恢复模式", "復原模式", "Recovery"))
    };
    c.text_center(&f.display, mark, x + w / 2.0, top + h * 0.34, m.dp(54.0), white);
    if !version.is_empty() {
        c.text_center(&f.heading, &version, x + w / 2.0, top + h * 0.46, m.dp(20.0), white);
    }
    c.text_center(&f.body, status, x + w / 2.0, top + h * 0.82, m.sub_px, white.with_alpha(205));
    top + h
}

/// The phone name and storage card, with the storage bar under its rows.
/// The rows are informational; a recovery cannot rename the phone or move
/// the installed system's storage page here.
fn about_device_card(c: &mut Canvas, t: &Theme, f: &Fonts, i: &DeviceInfo, l: Lang, top: f32) -> f32 {
    let m = &t.m;
    let (card_x, right) = (m.margin, m.w as f32 - m.margin);
    let w = right - card_x;
    let row_h = m.row_h;
    let bottom = top + row_h * 2.0 + m.dp(26.0);
    c.fill_round_rect(card_x, top, w, bottom - top, m.card_radius, t.pal.card);
    let labels = [
        l.among("手机名称", "手機名稱", "Phone name").to_string(),
        l.pick(texts::specs::STORAGE).to_string(),
    ];
    let values = [about_phone_name(l, &i.model), about_storage_value(i)];
    for index in 0..2 {
        let cy = top + row_h * (index as f32 + 0.5);
        let left = card_x + m.inner;
        c.text_vc(&f.heading, &labels[index], left, cy, m.row_title_px, t.pal.text, None);
        let value_right = right - m.inner;
        let room = (value_right - left - m.dp(20.0)).max(1.0);
        let value_w = c.text_width(&f.value, &values[index], m.sub_px).min(room);
        c.text_vc(&f.value, &values[index], value_right - value_w, cy, m.sub_px, t.pal.subtitle, Some(room));
    }
    if let Some(storage) = &i.storage
        && let Some(free) = storage.free
    {
        let used = (1.0 - free as f32 / storage.total.max(1) as f32).clamp(0.0, 1.0);
        widgets::progress_bar(c, t, card_x + m.inner, top + row_h * 2.0 + m.dp(2.0), w - m.inner * 2.0, used);
    }
    bottom
}

/// The specifications of the ColorOS About card. The Ace 6 profile is
/// shown when the phone is the PLQ110; other devices get what the runtime
/// and configuration read.
fn about_specs(i: &DeviceInfo, l: Lang) -> Vec<(String, String)> {
    let ace6 = i.codename == "PLQ110";
    let mut items = Vec::new();
    let processor = soc(l, i)
        .map(str::to_string)
        .or_else(|| i.cpu.as_ref().map(|c| fmt::cpu(l, c)))
        .unwrap_or_default();
    items.push((l.pick(texts::specs::PROCESSOR).to_string(), processor));
    let mut ram = i.ram_kib.map(fmt::ram).unwrap_or_default();
    if ace6 {
        if ram.is_empty() {
            ram = "16.0 GB".into();
        }
        ram.push_str(" + 12.0 GB");
    }
    items.push((l.pick(texts::specs::RAM).to_string(), ram));
    if ace6 {
        items.push((
            l.among("摄像头", "相機", "Camera").to_string(),
            l.among(
                "影像系统\n前置：1600万像素\n后置：5000万像素 + 800万像素",
                "影像系統\n前置：1600萬像素\n後置：5000萬像素 + 800萬像素",
                "Camera system\nFront: 16 MP\nRear: 50 MP + 8 MP",
            )
            .to_string(),
        ));
        let mah = i
            .battery
            .as_ref()
            .and_then(|b| b.design)
            .map(|design| format!("{} mAh", design / 1000))
            .unwrap_or_else(|| "7800 mAh".to_string());
        items.push((
            l.among("电池", "電池", "Battery").to_string(),
            l.among(
                format!("{mah} 冰川电池（典型值）\n120 W 超级闪充"),
                format!("{mah} 冰川電池（典型值）\n120 W 超級閃充"),
                format!("{mah} Glacier Battery (typical)\n120 W Super Flash Charge"),
            ),
        ));
    } else if let Some(design) = i.battery.as_ref().and_then(|b| b.design) {
        items.push((l.pick(texts::specs::BATTERY_CAPACITY).to_string(), fmt::mah(design)));
    }
    if let Some(d) = i.screen {
        let mut value = l.among(format!("{d:.2} 英寸"), format!("{d:.2} 吋"), format!("{d:.2} inches"));
        if ace6 {
            value.push_str(l.among("\n165 Hz 高刷屏", "\n165 Hz 高刷屏", "\n165 Hz high-refresh display"));
        }
        items.push((l.among("屏幕", "螢幕", "Screen").to_string(), value));
    }
    if ace6 {
        items.push((
            l.among("游戏架构", "遊戲架構", "Gaming architecture").to_string(),
            l.among(
                "风驰游戏内核\n电竞三芯\n极速高刷",
                "風馳遊戲內核\n電競三芯\n極速高刷",
                "Trinity Game Engine\nEsports Triple Chip\nUltra-high refresh",
            )
            .to_string(),
        ));
        items.push((
            l.among("性能平台", "效能平台", "Performance platform").to_string(),
            l.among("潮汐引擎", "潮汐引擎", "Tidal Engine").to_string(),
        ));
    }
    items
}

/// The phone's processor by its marketing name in `l`, from the phone's
/// settings, or else by its cores.
fn soc(l: Lang, i: &DeviceInfo) -> Option<&str> {
    i.soc.as_ref().map(|n| l.among(n.hans.as_str(), n.hant.as_str(), n.en.as_str()))
}

/// Every reading the recovery has, modelled on the stock「全部参数与信息」.
pub fn specs(cx: &Ctx) -> Frame {
    let (t, f, i, l) = (cx.t, cx.f, cx.info, cx.state.lang);
    let gap = t.m.card_gap;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    // This page leaves more room under the big title; a card header leaves
    // all of it to the page.
    let top = if t.m.sheet { t.m.content_top } else { t.m.dp(188.0) };

    let mut grid = vec![Spec { icon: Outline::Phone, label: l.pick(texts::specs::MODEL), value: fmt::model_lines(&i.model) }];
    if let Some(design) = i.battery.as_ref().and_then(|b| b.design) {
        grid.push(Spec { icon: Outline::Battery, label: l.pick(texts::specs::BATTERY_CAPACITY), value: fmt::mah(design) });
    }
    let cpu = i.cpu.as_ref().map(|c| fmt::cpu(l, c)).unwrap_or_default();
    let cpu = match soc(l, i) {
        Some(soc) => format!("{soc}\n{cpu}"),
        None => cpu,
    };
    grid.push(Spec { icon: Outline::Chip, label: l.pick(texts::specs::PROCESSOR), value: cpu });
    let ram = i.ram_kib.map(fmt::ram).unwrap_or_default();
    grid.push(Spec { icon: Outline::Memory, label: l.pick(texts::specs::RAM), value: ram });
    if let Some(p) = i.panel {
        grid.push(Spec { icon: Outline::Resolution, label: l.pick(texts::specs::RESOLUTION), value: fmt::panel(p) });
    }
    if let Some(d) = i.screen {
        grid.push(Spec { icon: Outline::Screen, label: l.pick(texts::specs::SCREEN_SIZE), value: fmt::inches(d) });
    }
    let capacity = i.storage.as_ref().map(|s| fmt::capacity(s.total)).unwrap_or_default();
    grid.push(Spec { icon: Outline::Storage, label: l.pick(texts::specs::STORAGE_CAPACITY), value: capacity });
    grid.push(Spec { icon: Outline::Tag, label: l.pick(texts::specs::CODENAME), value: i.codename.clone() });
    let mut y = widgets::spec_grid(&mut c, t, f, top, &grid);

    if let Some(v) = &i.os_version {
        y = widgets::info_card(&mut c, t, f, y + gap, &[(l.pick(texts::specs::OS_VERSION), v.clone())]);
    }
    if let Some(r) = &i.android {
        y = widgets::info_card(&mut c, t, f, y + gap, &[(l.pick(texts::specs::ANDROID_VERSION), fmt::android(l, r, i.security_patch.as_ref()))]);
    }
    y = widgets::info_card(&mut c, t, f, y + gap, &[
        (l.pick(texts::specs::RECOVERY_VERSION), format!("Skyward {VERSION}")),
        (l.pick(texts::specs::KERNEL_VERSION), i.kernel.clone().unwrap_or_default()),
    ]);

    let mut boot = Vec::new();
    if let Some(s) = i.slot {
        boot.push((l.pick(texts::slot::CURRENT), s.letter().to_string()));
        boot.push((l.pick(texts::page::UPDATE), fmt::snapshot(l, &i.snapshot).to_string()));
    }
    if let Some(unlocked) = i.boot.unlocked {
        let state = if unlocked { texts::specs::UNLOCKED } else { texts::specs::LOCKED };
        boot.push(("Bootloader", l.pick(state).to_string()));
    }
    if let Some(v) = &i.boot.verified {
        boot.push((l.pick(texts::specs::VERIFIED_BOOT), fmt::verified(l, v)));
    }
    boot.push((l.pick(texts::specs::DATA_PARTITION), fmt::data(l, &cx.state.data).to_string()));
    y = widgets::info_card(&mut c, t, f, y + gap, &boot);

    if let Some(b) = &i.battery {
        let mut rows = vec![(l.pick(texts::specs::LEVEL), fmt::level(l, b))];
        if let Some(v) = b.temp {
            rows.push((l.pick(texts::specs::TEMPERATURE), fmt::celsius(v)));
        }
        if let Some(v) = fmt::wear(l, b) {
            rows.push((l.pick(texts::specs::HEALTH), v));
        }
        if let Some(v) = b.cycles {
            rows.push((l.pick(texts::specs::CHARGE_CYCLES), texts::specs::cycles(l, v)));
        }
        if let Some(v) = b.voltage {
            rows.push((l.pick(texts::specs::VOLTAGE), fmt::volts(v)));
        }
        y = widgets::info_card(&mut c, t, f, y + gap, &rows);
    }

    let total = i.storage.as_ref().map(|s| fmt::capacity(s.total)).unwrap_or_default();
    let storage = match i.storage.as_ref().and_then(|s| s.free).map(fmt::gb) {
        Some(free) => texts::specs::free_of(l, free, total),
        None => texts::specs::total_unmounted(l, total),
    };
    y = widgets::info_card(&mut c, t, f, y + gap, &[(l.pick(texts::specs::INTERNAL_STORAGE), storage)]);
    Frame::new(t, fit(c, t, y), out, l.pick(texts::page::SPECS), top)
}

/// The data partition and its users' own files. The page opens the
/// partition as it shows, which is how it learns each user's screen lock;
/// a user whose files wait on one is asked with the control that lock is
/// answered with, from the start.
pub fn decrypt(cx: &Ctx) -> Frame {
    let (c, l) = (page(cx), cx.state.lang);
    match &cx.state.data {
        Data::Locked { user, keys, checking } => {
            if *keys == Keys::Digits {
                pin_code(cx, c, *user, *checking)
            } else {
                code(cx, c, *user, *keys, *checking)
            }
        }
        Data::Closed | Data::Opening => data_status(
            cx,
            c,
            Icon::Lock,
            l.pick(texts::decrypt::DATA_PARTITION),
            Some(l.pick(texts::decrypt::READING_LOCK)),
            None,
        ),
        Data::Open => data_status(cx, c, Icon::Folder, l.pick(texts::decrypt::DECRYPTED), Some(l.pick(texts::decrypt::SEE_FILES)), None),
        Data::Failed(why) => data_status(cx, c, Icon::Lock, l.pick(texts::decrypt::FAILED), None, Some(why)),
        Data::Erased => data_status(cx, c, Icon::Wipe, l.pick(texts::data::ERASED), Some(l.pick(texts::decrypt::MADE_ANEW)), None),
    }
}

/// The decrypt page after the partition opened: the same status page, but
/// opened as a pop-up over the page the user came from. Its switch and title
/// share the card's margins, so the marked switch lines up with the words
/// over it.
pub fn decrypt_status(cx: &Ctx) -> Frame {
    let (c, l) = (page(cx), cx.state.lang);
    match &cx.state.data {
        Data::Open => data_status(cx, c, Icon::Folder, l.pick(texts::decrypt::DECRYPTED), Some(l.pick(texts::decrypt::SEE_FILES)), None),
        _ => decrypt(cx),
    }
}

/// How far apart, in dp, the lines of the Decrypt page's title are where
/// it takes more than one.
const TITLE_PITCH: f32 = 32.0;

/// Where the partition stands, under its sign: a line on it, or why it
/// did not open and a way to try again; then the way off the page.
fn data_status(cx: &Ctx, mut c: Canvas, icon: Icon, title: &str, note: Option<&str>, why: Option<&str>) -> Frame {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    let m = &t.m;
    let x = m.w as f32 / 2.0;
    let sign_cy = m.dp(150.0);
    c.fill_circle(x, sign_cy, m.dp(30.0), t.pal.card);
    icons::glyph(&mut c, icon, x, sign_cy, m.dp(40.0), t.pal.accent);
    // While the partition is being opened, a ring of dots turns round it.
    if matches!(cx.state.data, Data::Closed | Data::Opening) {
        let phase = (cx.state.anim / 90) as usize % 8;
        for dot in 0..8 {
            let angle = dot as f32 * std::f32::consts::TAU / 8.0;
            let lit = (phase + 8 - dot) % 8 < 2;
            let color = if lit { t.pal.accent } else { t.pal.chevron };
            c.fill_circle(x + m.dp(40.0) * angle.cos(), sign_cy + m.dp(40.0) * angle.sin(), m.dp(4.0), color);
        }
    }
    // What stands under the title moves down by the lines the title takes.
    let room = m.w as f32 - m.title_x * 2.0;
    let more = widgets::centred(&mut c, &f.heading, title, x, sign_cy + m.dp(64.0), m.dp(24.0), m.dp(TITLE_PITCH), t.pal.text, room);
    if let Some(note) = note {
        widgets::centred(&mut c, &f.body, note, x, sign_cy + m.dp(98.0) + more, m.sub_px, m.sub_pitch, t.pal.subtitle, room);
    }
    let mut out = Vec::new();
    if let Some(why) = why {
        widgets::paragraph(&mut c, t, f, sign_cy + m.dp(88.0) + more, why);
        let again = widgets::button(&mut c, t, f, m.h as f32 * 0.62, l.pick(texts::common::TRY_AGAIN));
        out.push(Hit { rect: again, action: Action::OpenData });
    }
    // Once the partition is open, the password may still be kept or let go:
    // the switch stands under what the page says, as it does while the lock
    // is being answered.
    if matches!(cx.state.data, Data::Open | Data::Erased) {
        // The marked switch card is only as wide as the words over it, not
        // the whole card: its edges follow the marked text above, with the
        // same air either side.
        let title_w = c.text_width(&f.heading, title, m.dp(24.0)).min(room);
        let note_w = note.map_or(0.0, |text| c.text_width(&f.body, text, m.sub_px));
        let row_w = (title_w.max(note_w) + m.dp(48.0)).clamp(0.0, (m.w as f32 - 2.0 * m.margin).max(0.0));
        let note_y = if note.is_some() { m.dp(98.0) + more + m.sub_pitch } else { m.dp(64.0) + more };
        let switch = Row::new(l.pick(texts::page::REMEMBER_PASSWORD)).icon(PURPLE, Icon::Lock).trail(Trail::Switch(cx.state.remember_password));
        let mut row_theme = *t;
        row_theme.m.w = row_w.round() as u32;
        row_theme.m.margin = 0.0;
        let probe = Canvas::band(row_theme.m.w, 1, 0..1, 0..row_theme.m.w, row_theme.pal.bg);
        let row_h = widgets::one_height(&probe, &row_theme, f, &switch);
        let row_x = (m.w as f32 - row_w) / 2.0;
        let row_y = sign_cy + note_y + m.dp(28.0);
        let mut row_canvas = Canvas::new(row_theme.m.w, row_h.ceil() as u32);
        widgets::list(&mut row_canvas, &row_theme, f, 0.0, &[switch]);
        c.lay(&row_canvas, row_x.round() as i32, row_y.round() as i32, 1.0);
        out.push(Hit { rect: Rect::new(row_x, row_y, row_w, row_h), action: Action::Toggle(Switch::RememberPassword) });
    }
    let leave_cy = m.h as f32 - m.dp(64.0);
    let leave = l.pick(if matches!(cx.state.data, Data::Open | Data::Erased) { texts::common::DONE } else { texts::decrypt::NOT_NOW });
    c.text_center(&f.heading, leave, x, leave_cy, m.row_title_px, t.pal.accent);
    out.push(Hit { rect: Rect::new(x - m.dp(80.0), leave_cy - m.dp(24.0), m.dp(160.0), m.dp(48.0)), action: Action::Skip });
    Frame { header: false, ..Frame::new(t, c, out, l.pick(texts::page::DECRYPT), 0.0) }
}

/// The decrypt page for a PIN: a lock over the title, the keypad clear of
/// an unlock button, and the ways off the page under it, as AERA lays it
/// out. The code stays on the dots while it is checked.
fn pin_code(cx: &Ctx, mut c: Canvas, user: u32, checking: bool) -> Frame {
    use crate::app::TurnedDown;
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let x = m.w as f32 / 2.0;
    // A taller page, as the phone's is, keeps the PIN block lower in it, as
    // AERA does; the shorter test page keeps the whole block in view.
    let shift = ((m.h as f32 - m.dp(800.0)) * 0.5).max(0.0);
    let mut out = Vec::new();
    let title = if user == 0 {
        l.among("解锁您的存储", "解鎖您的儲存", "Unlock your storage").to_string()
    } else {
        l.among(format!("解锁用户 {user} 的存储"), format!("解鎖使用者 {user} 的儲存"), format!("Unlock user {user}'s storage"))
    };
    let subtitle = if user == 0 {
        l.among("使用手机 PIN 码继续。", "使用手機 PIN 碼繼續。", "Use your phone PIN to continue.").to_string()
    } else {
        l.among(format!("使用用户 {user} 的 PIN 码继续。"), format!("使用使用者 {user} 的 PIN 碼繼續。"), format!("Use user {user}'s PIN to continue."))
    };
    let held_off = matches!(s.turned_down, Some(TurnedDown::Wait { .. }));
    let takes = !checking && !held_off;
    let badge = m.dp(42.0);
    let badge_y = m.dp(84.0) + shift;
    c.fill_round_rect(x - badge / 2.0, badge_y - badge / 2.0, badge, badge, m.dp(12.0), t.pal.accent);
    icons::glyph(&mut c, Icon::Lock, x, badge_y, m.dp(26.0), Rgba::rgb(255, 255, 255));
    let room = m.w as f32 - m.title_x * 2.0;
    let more = widgets::centred(&mut c, &f.heading, &title, x, m.dp(130.0) + shift, m.dp(24.0), m.dp(TITLE_PITCH), t.pal.text, room);
    let more = more + widgets::centred(&mut c, &f.body, &subtitle, x, m.dp(166.0) + shift + more, m.sub_px, m.sub_pitch, t.pal.subtitle, room);
    widgets::code_dots_in(&mut c, t, x, m.dp(208.0) + shift + more, s.code.chars().count(), t.pal.text);
    let (status, ink) = match s.turned_down {
        _ if checking => (
            Some(l.among("正在解锁并准备 /data...", "正在解鎖並準備 /data...", "Unlocking and preparing /data...").to_string()),
            t.pal.subtitle,
        ),
        Some(TurnedDown::Wrong) => (Some(l.among("PIN 码错误", "PIN 碼錯誤", "Wrong PIN").to_string()), t.pal.danger),
        Some(TurnedDown::Later) => (Some(l.pick(texts::decrypt::TRY_LATER).to_string()), t.pal.danger),
        Some(TurnedDown::Wait { left, .. }) => (Some(texts::decrypt::retry_in(l, left)), t.pal.danger),
        None => (None, t.pal.subtitle),
    };
    if let Some(status) = &status {
        c.text_center(&f.body, status, x, m.dp(234.0) + shift + more, m.sub_px, ink);
    }
    let keypad_top = m.dp(262.0) + shift + more;
    let caps = widgets::pin_keypad(&mut c, t, f, l, keypad_top, s.key_held());
    if takes {
        for (rect, key) in caps {
            let action = match key {
                widgets::PinKey::Digit(ch) => Action::Type(Cap::Char(ch)),
                widgets::PinKey::Clear => Action::ClearCode,
                widgets::PinKey::Backspace => Action::Type(Cap::Backspace),
            };
            out.push(Hit { rect, action });
        }
    }
    if held_off {
        widgets::resting(&mut c, t, Rect::new(0.0, keypad_top, m.w as f32, widgets::pin_keypad_height(t)));
    }
    let button_top = keypad_top + widgets::pin_keypad_height(t) + m.dp(12.0);
    // The button matches the width of the pad above it.
    let button_w = m.dp(3.0 * 64.0 + 2.0 * 34.0);
    let button_h = m.dp(48.0);
    let button = Rect::new(x - button_w / 2.0, button_top, button_w, button_h);
    c.fill_round_rect(button.x, button.y, button.w, button.h, button.h / 2.0, t.pal.accent);
    let label = if checking { l.among("正在解锁...", "正在解鎖...", "Unlocking...") } else { l.among("解锁", "解鎖", "Unlock") };
    c.text_center_in(&f.heading, label, x, button.y + button.h / 2.0, m.row_title_px, Rgba::rgb(255, 255, 255), button.w - m.dp(44.0));
    widgets::chevron(&mut c, t, button.x + button.w - m.dp(18.0), button.y + button.h / 2.0, Rgba::rgb(255, 255, 255));
    if takes {
        out.push(Hit { rect: button, action: Action::Type(Cap::Enter) });
    }
    let skip_cy = button.y + button.h + m.dp(30.0);
    c.text_center(&f.heading, l.among("暂时跳过", "暫時跳過", "Skip for now"), x, skip_cy, m.row_title_px, t.pal.text);
    out.push(Hit { rect: Rect::new(x - m.dp(80.0), skip_cy - m.dp(24.0), m.dp(160.0), m.dp(48.0)), action: Action::Skip });
    c.text_center(
        &f.body,
        l.among("跳过会保持内部存储锁定。", "跳過會保持內部儲存鎖定。", "Skipping keeps internal storage locked."),
        x,
        skip_cy + m.dp(40.0),
        m.sub_px,
        t.pal.subtitle,
    );
    if takes {
        // Keep the switch's card under the keypad and unlock button, at the
        // same width, rather than letting it span the whole page.
        let top = skip_cy + m.dp(66.0);
        let h = m.row_h;
        let card = Rect::new(button.x, top, button.w, h);
        c.fill_round_rect(card.x, card.y, card.w, card.h, m.card_radius, t.pal.card);
        c.text_vc(
            &f.heading,
            l.pick(texts::page::REMEMBER_PASSWORD),
            card.x + m.dp(18.0),
            card.y + card.h / 2.0,
            m.row_title_px,
            t.pal.text,
            Some(card.w - m.dp(84.0)),
        );
        widgets::switch(&mut c, t, card.x + card.w - m.dp(16.0), card.y + card.h / 2.0, s.remember_password);
        out.push(Hit { rect: card, action: Action::Toggle(Switch::RememberPassword) });
    }
    Frame { header: false, ..Frame::new(t, c, out, l.pick(texts::page::DECRYPT), 0.0) }
}

/// A user's own files wait on their screen lock: the control it is
/// answered with, which takes nothing while what was entered is checked,
/// nor while the phone's secure hardware holds off further tries for a
/// time the page counts down, the control drawn at rest meanwhile. Under
/// the title the page says how the hardware turned the last try down, in
/// the colour of what went wrong.
fn code(cx: &Ctx, mut c: Canvas, user: u32, keys: Keys, checking: bool) -> Frame {
    use crate::app::TurnedDown;
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let x = m.w as f32 / 2.0;
    let mut out = Vec::new();
    let title = match (keys == Keys::Pattern, user) {
        (true, 0) => l.pick(texts::decrypt::DRAW_PATTERN).to_string(),
        (true, user) => texts::decrypt::draw_pattern_of(l, user),
        (false, 0) => l.pick(texts::decrypt::ENTER_LOCK).to_string(),
        (false, user) => texts::decrypt::enter_lock_of(l, user),
    };
    let held_off = matches!(s.turned_down, Some(TurnedDown::Wait { .. }));
    let takes = !checking && !held_off;
    let (note, ink) = match s.turned_down {
        _ if checking => (l.pick(texts::decrypt::CHECKING).to_string(), t.pal.subtitle),
        None => (l.pick(texts::decrypt::TO_SEE_FILES).to_string(), t.pal.subtitle),
        Some(TurnedDown::Wrong) if keys == Keys::Pattern => (l.pick(texts::decrypt::WRONG_PATTERN).to_string(), t.pal.danger),
        Some(TurnedDown::Wrong) => (l.pick(texts::decrypt::WRONG_PASSWORD).to_string(), t.pal.danger),
        Some(TurnedDown::Later) => (l.pick(texts::decrypt::TRY_LATER).to_string(), t.pal.danger),
        Some(TurnedDown::Wait { left, .. }) => (texts::decrypt::retry_in(l, left), t.pal.danger),
    };
    let room = m.w as f32 - m.title_x * 2.0;
    let more = widgets::centred(&mut c, &f.heading, &title, x, m.dp(130.0), m.dp(24.0), m.dp(TITLE_PITCH), t.pal.text, room);
    widgets::centred(&mut c, &f.body, &note, x, m.dp(166.0) + more, m.sub_px, m.sub_pitch, ink, room);
    // Whether the password is kept for the starts that follow.
    if keys != Keys::Pattern {
        let top = m.dp(166.0) + more + m.dp(28.0);
        let row = widgets::list(&mut c, t, f, top, &[
            Row::new(l.pick(texts::page::REMEMBER_PASSWORD)).trail(Trail::Switch(s.remember_password)),
        ]);
        out.extend(hits(&row.rows, &[Action::Toggle(Switch::RememberPassword)]));
    }
    let mut pattern = None;
    let bottom = match keys {
        Keys::Letters => {
            let top = m.h as f32 - widgets::keyboard_height(t);
            let caps = widgets::keyboard(&mut c, t, f, l, top, s.layer, s.key_held(), l.pick(texts::page::DECRYPT));
            if takes {
                out.extend(caps.into_iter().map(|(rect, cap)| Hit { rect, action: Action::Type(cap) }));
            }
            if held_off {
                widgets::resting(&mut c, t, Rect::new(0.0, top, m.w as f32, widgets::keyboard_height(t)));
            }
            top
        }
        Keys::Pattern => {
            let span = m.dp(300.0);
            let cy = m.dp(300.0) + span / 2.0;
            widgets::pattern_lock(&mut c, t, x, cy, span, &s.pattern, s.turned_down.is_some());
            if takes {
                out.push(Hit { rect: Rect::new(x - span, cy - span, span * 2.0, span * 2.0), action: Action::Pattern });
                pattern = Some((x, cy, span));
            }
            // A pattern turned down shows through until it is wiped; the
            // grid rests once it is empty.
            if held_off && s.pattern.is_empty() {
                let reach = widgets::pattern_reach(t, span);
                widgets::resting(&mut c, t, Rect::new(x - reach, cy - reach, reach * 2.0, reach * 2.0));
            }
            m.h as f32 - m.dp(26.0)
        }
        Keys::Digits => {
            let top = m.h as f32 - widgets::keypad_height(t);
            let caps = widgets::keypad(&mut c, t, f, l, top, s.key_held());
            if takes {
                out.extend(caps.into_iter().map(|(rect, cap)| Hit { rect, action: Action::Type(cap) }));
            }
            if held_off {
                widgets::resting(&mut c, t, Rect::new(0.0, top, m.w as f32, widgets::keypad_height(t)));
            }
            top
        }
    };
    // The dots sit just above whatever types into them; a pattern is its
    // own showing of what has been drawn.
    if keys != Keys::Pattern {
        widgets::code_dots(&mut c, t, x, bottom - m.dp(92.0), s.code.chars().count());
    }
    let skip_cy = bottom - m.dp(34.0);
    c.text_center(&f.heading, l.pick(texts::decrypt::NOT_NOW), x, skip_cy, m.row_title_px, t.pal.accent);
    out.push(Hit { rect: Rect::new(x - m.dp(80.0), skip_cy - m.dp(24.0), m.dp(160.0), m.dp(48.0)), action: Action::Skip });
    Frame { header: false, pattern, ..Frame::new(t, c, out, l.pick(texts::page::DECRYPT), 0.0) }
}

/// Reboot target picker with a swipe-to-confirm control. With emergency
/// download chosen, what the phone does there and how it is brought out
/// stand above the control, which is that target's own.
pub fn reboot(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let mut y = widgets::section_first(&mut c, t, f, top, l.pick(texts::reboot::TO));
    let rows: Vec<Row> = REBOOT_TARGETS
        .iter()
        .enumerate()
        .map(|(k, &(title, sub))| {
            let r = Row::new(l.pick(title)).trail(Trail::Check(s.reboot == k));
            match sub {
                Some(text) => r.subtitle(l.pick(text)),
                None => r,
            }
        })
        .collect();
    let targets = widgets::list(&mut c, t, f, y, &rows);
    let picks: Vec<Action> = (0..TARGETS.len()).map(Action::RebootTarget).collect();
    out.extend(hits(&targets.rows, &picks));
    y = targets.bottom;
    if let Some(slot) = cx.info.slot {
        let next = match &s.boot_slots {
            Some(Ok(slots)) if slots.active == slot => texts::reboot::current(l, slot.letter()),
            Some(Ok(slots)) => slots.active.letter().to_string(),
            Some(Err(_)) => l.pick(texts::common::UNREADABLE).to_string(),
            None => String::new(),
        };
        y = widgets::section(&mut c, t, f, y, l.pick(texts::slot::TITLE));
        let slots = widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::reboot::NEXT_BOOT)).trail(Trail::Value(&next))]);
        out.extend(hits(&slots.rows, &[Action::Open(Screen::Slot)]));
        y = slots.bottom;
    }
    let which = crate::app::reboot_confirm(TARGETS[s.reboot]);
    if which == Confirm::Edl {
        use texts::reboot::edl;
        let points = [l.pick(edl::SCREEN), l.pick(edl::COMPUTER), l.pick(edl::LEAVE)];
        y = widgets::notes(&mut c, t, f, y + t.m.card_gap, l.pick(edl::ONCE_THERE), &points);
    }
    let (label, danger) = confirm_label(which, cx.state);
    let track = widgets::confirm(&mut c, t, f, y + t.m.dp(28.0), label, danger, s.confirm);
    out.push(Hit { rect: track, action: Action::Confirm(which) });
    Frame::new(t, fit(c, t, track.y + track.h), out, l.pick(texts::page::REBOOT), top)
}

/// Installing, opened from the home page: the system on the phone now, and
/// where a package can come from.
pub fn install(cx: &Ctx) -> Frame {
    let (t, f, i, l) = (cx.t, cx.f, cx.info, cx.state.lang);
    let m = &t.m;
    let mut c = long_page(cx);
    let top = m.content_top;
    let x = m.margin;
    let w = m.w as f32 - x * 2.0;
    let mut out = Vec::new();
    let accent = t.pal.accent;
    let bright = 0.2126 * accent.r as f32 + 0.7152 * accent.g as f32 + 0.0722 * accent.b as f32;
    let on_accent = if bright > 150.0 { Rgba::rgb(7, 14, 11) } else { Rgba::rgb(255, 255, 255) };
    let hair = m.dp(0.67);
    let edge = mix(t.pal.card, t.pal.text, if t.dark { 0.10 } else { 0.08 });
    let hairline = mix(t.pal.card, t.pal.text, if t.dark { 0.12 } else { 0.10 });
    let r_card = m.dp(16.0);

    let data = &cx.state.data;
    let (storage, from_storage) = if data.storage_open() {
        (texts::install::CHOOSE_IN_STORAGE, Action::Open(Screen::Choose(Place::Storage)))
    } else if *data == Data::Erased {
        (texts::data::ERASED, Action::Open(Screen::Decrypt))
    } else {
        (texts::decrypt::NEEDED, Action::Open(Screen::Decrypt))
    };
    let usb = match &cx.state.usb_drive {
        Some(UsbDrive::Shown) => texts::install::CHOOSE_ON_USB_DRIVE,
        Some(UsbDrive::Unreadable(_)) => texts::usb_drive::UNREADABLE,
        None => texts::usb_drive::WANTED,
    };
    let sideload = l.pick(texts::install::SIDELOAD);

    // ===== system + target-slot summary =====
    let sy = top;
    let sh = m.dp(110.0);
    c.fill_round_rect(x, sy, w, sh, r_card, t.pal.card);
    c.stroke_round_rect(x, sy, w, sh, r_card, hair, edge);
    let lx = x + m.dp(13.33);
    c.text_vc(&f.body, l.pick(texts::install::CURRENT_SYSTEM), lx, sy + m.dp(13.0), m.dp(8.67), t.pal.subtitle, None);
    let os_text = i.os_version.clone().unwrap_or_else(|| "—".to_string());
    c.text_vc(&f.strong, &os_text, lx, sy + m.dp(30.67), m.dp(14.67), t.pal.text, Some(w - m.dp(94.0)));
    let mut subline = String::new();
    if let Some(android) = &i.android {
        subline.push_str(&format!("Android {android}"));
    }
    if let Some(p) = &i.security_patch {
        if !subline.is_empty() {
            subline.push_str(" · ");
        }
        subline.push_str(&format!("{} {:04}-{:02}-{:02}", l.pick(texts::install::SECURITY_PATCH), p.year, p.month, p.day));
    }
    c.text_vc(&f.body, &subline, lx, sy + m.dp(46.67), m.dp(8.33), t.pal.subtitle, Some(w - m.dp(94.0)));
    c.fill_rect(lx, sy + m.dp(58.0), w - m.dp(26.67), hair, hairline);
    if let Some(slot) = i.slot {
        let detail = texts::install::slot_detail(l, slot.letter(), slot.other().letter());
        c.text_vc(&f.body, &detail, lx, sy + m.dp(74.0), m.dp(8.67), accent, Some(w - m.dp(40.0)));
        let bs = m.dp(29.33);
        let box_gap = m.dp(13.33);
        let right = x + w - m.dp(13.33);
        let bx = right - bs * 2.0 - box_gap;
        let by = sy + m.dp(14.0);
        let label_y = sy + m.dp(7.33);
        c.text_center_in(&f.body, l.pick(texts::slot::CURRENT), bx + bs / 2.0, label_y, m.dp(7.33), t.pal.subtitle, bs + m.dp(14.0));
        c.text_center_in(&f.body, l.pick(texts::install::TARGET_SLOT), bx + bs + box_gap + bs / 2.0, label_y, m.dp(7.33), t.pal.subtitle, bs + m.dp(14.0));
        c.fill_round_rect(bx, by, bs, bs, m.dp(10.0), accent);
        c.text_center(&f.strong, &slot.letter().to_string(), bx + bs / 2.0, by + bs / 2.0, m.dp(14.67), on_accent);
        let ax = bx + bs + box_gap;
        c.fill_round_rect(ax, by, bs, bs, m.dp(10.0), mix(t.pal.card, accent, 0.12));
        c.stroke_round_rect(ax, by, bs, bs, m.dp(10.0), m.dp(1.0), accent);
        c.text_center(&f.strong, &slot.other().letter().to_string(), ax + bs / 2.0, by + bs / 2.0, m.dp(14.67), accent);
        let mid_y = by + bs / 2.0;
        let a0 = bx + bs + m.dp(2.67);
        let a1 = ax - m.dp(2.0);
        c.line(a0, mid_y, a1, mid_y, m.dp(1.33), t.pal.subtitle);
        c.fill_convex(&[(a1 - m.dp(3.33), mid_y - m.dp(2.67)), (a1, mid_y), (a1 - m.dp(3.33), mid_y + m.dp(2.67))], t.pal.subtitle);
    }
    let mut y = sy + sh;

    // ===== ways to install =====
    let ways_y = y + m.dp(12.0);
    c.text_vc(&f.heading, l.pick(texts::install::WAYS), x, ways_y, m.dp(9.33), mix(t.pal.text, t.pal.subtitle, 0.2), None);
    y = ways_y + m.dp(12.67);

    let primary_h = m.dp(72.0);
    c.fill_round_rect(x, y, w, primary_h, m.dp(13.33), mix(t.pal.card, accent, 0.10));
    c.stroke_round_rect(x, y, w, primary_h, m.dp(13.33), hair, mix(edge, accent, 0.32));
    let icx = x + m.dp(30.0);
    let icy = y + primary_h / 2.0;
    c.fill_circle(icx, icy, m.dp(16.67), accent);
    icons::glyph(&mut c, Icon::Phone, icx, icy, m.dp(18.67), on_accent);
    let ptx = icx + m.dp(27.33);
    c.text_vc(&f.strong, install_title(l, Source::File(Place::Storage)), ptx, y + m.dp(26.0), m.dp(12.0), t.pal.text, None);
    c.text_vc(&f.body, l.pick(storage), ptx, y + m.dp(44.0), m.dp(8.67), t.pal.subtitle, Some(w - m.dp(62.0)));
    widgets::chevron(&mut c, t, x + w - m.dp(22.0), icy, accent);
    out.push(Hit { rect: Rect::new(x, y, w, primary_h), action: from_storage });
    y += primary_h + m.dp(6.67);

    let mgap = m.dp(6.67);
    let mw = (w - mgap) / 2.0;
    let mh = m.dp(68.0);
    // internal storage is drawn above; here the other two ways
    let bx1 = x;
    let bx2 = x + mw + mgap;
    c.fill_round_rect(bx1, y, mw, mh, m.dp(13.33), t.pal.card);
    c.stroke_round_rect(bx1, y, mw, mh, m.dp(13.33), hair, edge);
    c.fill_circle(bx1 + m.dp(21.33), y + m.dp(22.67), m.dp(14.0), mix(t.pal.card, PURPLE, if t.dark { 0.22 } else { 0.13 }));
    icons::glyph(&mut c, Icon::UsbDrive, bx1 + m.dp(21.33), y + m.dp(22.67), m.dp(15.33), PURPLE);
    widgets::chevron(&mut c, t, bx1 + mw - m.dp(14.67), y + m.dp(20.0), t.pal.chevron);
    c.text_vc(&f.strong, install_title(l, Source::File(Place::UsbDrive)), bx1 + m.dp(10.67), y + m.dp(46.67), m.dp(11.33), t.pal.text, Some(mw - m.dp(21.33)));
    c.text_vc(&f.body, l.pick(usb), bx1 + m.dp(10.67), y + m.dp(60.0), m.dp(8.33), t.pal.subtitle, Some(mw - m.dp(21.33)));

    c.fill_round_rect(bx2, y, mw, mh, m.dp(13.33), t.pal.card);
    c.stroke_round_rect(bx2, y, mw, mh, m.dp(13.33), hair, edge);
    c.fill_circle(bx2 + m.dp(21.33), y + m.dp(22.67), m.dp(14.0), mix(t.pal.card, GREEN, if t.dark { 0.22 } else { 0.13 }));
    icons::glyph(&mut c, Icon::Usb, bx2 + m.dp(21.33), y + m.dp(22.67), m.dp(15.33), GREEN);
    widgets::chevron(&mut c, t, bx2 + mw - m.dp(14.67), y + m.dp(20.0), t.pal.chevron);
    c.text_vc(&f.strong, install_title(l, Source::Computer), bx2 + m.dp(10.67), y + m.dp(46.67), m.dp(11.33), t.pal.text, Some(mw - m.dp(21.33)));
    c.text_vc(&f.body, sideload, bx2 + m.dp(10.67), y + m.dp(60.0), m.dp(8.33), t.pal.subtitle, Some(mw - m.dp(21.33)));

    out.push(Hit { rect: Rect::new(bx1, y, mw, mh), action: Action::Open(Screen::Choose(Place::UsbDrive)) });
    out.push(Hit { rect: Rect::new(bx2, y, mw, mh), action: Action::Sideload });
    y += mh + m.dp(9.33);

    if let Some(note) = fmt::snapshot_note(l, &i.snapshot) {
        let row = Row::new(fmt::snapshot(l, &i.snapshot)).icon(ORANGE, Icon::Layers).subtitle(note).trail(Trail::None);
        let snap = widgets::list(&mut c, t, f, y, &[row]);
        y = snap.bottom + m.card_gap;
    }

    // what may be installed: a card whose wrapped body is the page's own wording
    let what = l.pick(match cx.state.dual_boot {
        true => texts::install::WHAT_WITH_SECOND_SYSTEM,
        false => texts::install::WHAT,
    });
    let body_px = m.dp(8.0);
    let text_x = x + m.dp(13.33);
    let max_w = w - m.dp(26.67);
    let lines = widgets::wrap(&c, &f.body, what, body_px, max_w);
    let fmt_h = m.dp(37.0) + lines.len() as f32 * m.dp(13.0);
    let fmt_bg = if t.dark { mix(t.pal.card, Rgba::rgb(0, 0, 0), 0.25) } else { t.pal.card };
    c.fill_round_rect(x, y, w, fmt_h, m.dp(13.33), fmt_bg);
    c.stroke_round_rect(x, y, w, fmt_h, m.dp(13.33), hair, edge);
    c.text_vc(&f.heading, l.pick(texts::install::FORMATS), text_x, y + m.dp(15.33), m.dp(9.33), mix(t.pal.text, t.pal.subtitle, 0.2), None);
    let chip_px = m.dp(6.67);
    let chip_h = m.dp(14.0);
    let mut chip_x = x + w - m.dp(13.33);
    for label in ["SPARSE", "IMG", "ZIP"] {
        let cw = c.text_width(&f.body, label, chip_px) + m.dp(10.0);
        chip_x -= cw;
        c.stroke_round_rect(chip_x, y + m.dp(12.0), cw, chip_h, chip_h / 2.0, hair, accent.with_alpha(170));
        c.text_center(&f.body, label, chip_x + cw / 2.0, y + m.dp(12.0) + chip_h / 2.0, chip_px, accent);
        chip_x -= m.dp(3.33);
    }
    let mut line_y = y + m.dp(34.0);
    for line in &lines {
        c.text_top(&f.body, line, text_x, line_y, body_px, if t.dark { t.pal.text } else { t.pal.info }, None);
        line_y += m.dp(13.0);
    }
    y += fmt_h + m.dp(16.0);

    // ===== options =====
    let opt_label = y + m.dp(12.0);
    c.text_vc(&f.heading, l.pick(texts::common::OPTIONS), x, opt_label, m.dp(9.33), mix(t.pal.text, t.pal.subtitle, 0.2), None);
    y = opt_label + m.dp(12.67);
    let oy = y;
    let oh = m.dp(108.0);
    c.fill_round_rect(x, oy, w, oh, r_card, t.pal.card);
    c.stroke_round_rect(x, oy, w, oh, r_card, hair, edge);
    let sw = m.dp(34.67);
    let sx = x + w - m.dp(13.33) - sw;
    install_switch(&mut c, t, sx, oy + m.dp(20.0), cx.state.check_signature);
    install_switch(&mut c, t, sx, oy + m.dp(74.0), cx.state.merge_after);
    c.fill_rect(x + m.dp(13.33), oy + m.dp(54.0), w - m.dp(26.67), hair, hairline);
    c.text_vc(&f.heading, l.pick(texts::install::VERIFY_SIGNATURES), x + m.dp(13.33), oy + m.dp(16.0), m.dp(10.67), t.pal.text, None);
    c.text_vc(&f.body, l.pick(texts::install::VERIFY_SIGNATURES_NOTE), x + m.dp(13.33), oy + m.dp(30.0), m.dp(8.0), t.pal.subtitle, Some(w - m.dp(62.0)));
    c.text_vc(&f.heading, l.pick(texts::local::MERGE_AFTER), x + m.dp(13.33), oy + m.dp(70.0), m.dp(10.67), t.pal.text, None);
    c.text_vc(&f.body, l.pick(texts::local::MERGE_AFTER_NOTE), x + m.dp(13.33), oy + m.dp(84.0), m.dp(8.0), t.pal.subtitle, Some(w - m.dp(62.0)));
    out.push(Hit { rect: Rect::new(x, oy, w, m.dp(54.0)), action: Action::Toggle(Switch::Signature) });
    out.push(Hit { rect: Rect::new(x, oy + m.dp(54.0), w, m.dp(54.0)), action: Action::Toggle(Switch::MergeAfter) });
    y = oy + oh;

    if cx.state.recovery_partitions {
        let row = Row::new(l.pick(texts::install::FLASH_SKYWARD_AGAIN)).trail(Trail::Switch(cx.state.keep_recovery));
        let opts = widgets::list(&mut c, t, f, y + t.m.card_gap, &[row]);
        out.extend(hits(&opts.rows, &[Action::Toggle(Switch::KeepRecovery)]));
        y = widgets::footnote(&mut c, t, f, opts.bottom, l.pick(texts::install::FLASH_SKYWARD_AGAIN_NOTE));
    }

    // After a ROM that was not signed with this phone's keys, the checks
    // have to be off for it to start. This is the recovery's own act, not
    // the package's: an install script may or may not turn them off itself.
    let avb = Row::new(l.among(
        "刷入后禁用 AVB",
        "刷入後停用 AVB",
        "Disable AVB after installation",
    ))
    .trail(Trail::Switch(cx.state.disable_avb));
    let rows = widgets::list(&mut c, t, f, y + t.m.card_gap, &[avb]);
    out.extend(hits(&rows.rows, &[Action::Toggle(Switch::DisableAvb)]));
    y = widgets::footnote(
        &mut c,
        t,
        f,
        rows.bottom,
        l.among(
            "关闭目标槽位的启动验证与 dm-verity，重启生效。原 vbmeta 暂存 /tmp，重启即清空。",
            "停用目標槽位的啟動驗證與 dm-verity，重新啟動生效。原 vbmeta 暫存 /tmp，重新啟動即清空。",
            "Disable boot verification and dm-verity in the target slot after reboot. The vbmeta backup in /tmp is lost on reboot.",
        ),
    );

    // ===== a backup reminder; tapping it goes to the Backup page =====
    let ry = y + m.dp(10.67);
    let rh = m.dp(48.0);
    c.fill_round_rect(x, ry, w, rh, m.dp(12.0), t.pal.card);
    c.stroke_round_rect(x, ry, w, rh, m.dp(12.0), hair, edge);
    let rcx = x + m.dp(23.33);
    let rcy = ry + rh / 2.0;
    c.fill_circle(rcx, rcy, m.dp(11.33), mix(t.pal.card, accent, 0.18));
    c.text_center(&f.strong, "i", rcx, rcy, m.dp(13.33), accent);
    let rtx = x + m.dp(42.0);
    c.text_vc(&f.heading, l.pick(texts::install::BACKUP_HINT), rtx, ry + m.dp(18.0), m.dp(10.0), t.pal.text, Some(w - m.dp(60.0)));
    c.text_vc(&f.body, l.pick(texts::install::BACKUP_HINT_NOTE), rtx, ry + m.dp(34.67), m.dp(8.0), t.pal.subtitle, Some(w - m.dp(60.0)));
    widgets::chevron(&mut c, t, x + w - m.dp(16.67), rcy, t.pal.chevron);
    out.push(Hit { rect: Rect::new(x, ry, w, rh), action: Action::Open(Screen::Backup) });

    let footer_y = ry + rh + m.dp(42.0);
    c.text_center(&f.body, &format!("Skyward Recovery {VERSION}"), x + w / 2.0, footer_y, m.dp(8.0), t.pal.value);
    let bottom = footer_y + m.dp(10.0);
    Frame::new(t, fit(c, t, bottom), out, l.pick(texts::page::INSTALL), top)
}

/// The switch drawn inside the install options card (whole row is the hit).
fn install_switch(c: &mut Canvas, t: &Theme, x: f32, cy: f32, on: bool) {
    let w = t.m.dp(34.67);
    let h = t.m.dp(18.67);
    let r = h / 2.0;
    c.fill_round_rect(x, cy - r, w, h, r, if on { t.pal.accent } else { mix(t.pal.card, t.pal.text, 0.10) });
    let kr = (h - t.m.dp(4.0)) / 2.0;
    let kx = if on { x + w - r } else { x + r };
    c.fill_circle(kx, cy, kr, Rgba::rgb(255, 255, 255));
}
/// How installing from `source` is named: on the install page, and as the
/// title of the page that installs.
fn install_title(l: Lang, source: Source) -> &'static str {
    use texts::install::title;
    l.pick(match source {
        Source::Computer => title::FROM_COMPUTER,
        Source::File(Place::Storage) => title::FROM_STORAGE,
        Source::File(Place::UsbDrive) => title::FROM_USB_DRIVE,
        Source::Opened { .. } => title::FROM_FILES,
        Source::Asked { security: false } => title::SYSTEM_UPDATE,
        Source::Asked { security: true } => title::SECURITY_UPDATE,
        Source::Rescue => title::RESCUE,
    })
}

/// What a place is called at the top of its folders.
/// Where a place's files start, from the top of the phone.
fn place_root(place: Place) -> &'static str {
    match place {
        Place::Storage => "/sdcard",
        Place::UsbDrive => "/mnt/usb",
    }
}

fn place_name(l: Lang, place: Place) -> &'static str {
    l.pick(match place {
        Place::Storage => texts::place::STORAGE,
        Place::UsbDrive => texts::place::USB_DRIVE,
    })
}

/// A one-line card on how things stand.
fn standing<'a>(title: &'a str, color: Rgba, icon: Icon, detail: &'a str) -> Row<'a> {
    Row::new(title).icon(color, icon).subtitle(detail).trail(Trail::None)
}

fn share(done: u64, total: u64) -> f32 {
    if total == 0 {
        0.0
    } else {
        (done as f64 / total as f64) as f32
    }
}

fn percent(share: f32) -> u32 {
    (share * 100.0).floor() as u32
}

/// Where an update stands, and the share of its step done when known.
fn update_stage(l: Lang, stage: Option<&Stage>) -> (String, Option<f32>) {
    match stage {
        Some(Stage::Writing { done, total }) => {
            let s = share(*done, *total);
            (texts::installing::update_writing(l, percent(s)), Some(s))
        }
        Some(Stage::Verifying { index, count, partition }) => {
            (texts::installing::update_verifying(l, partition, index + 1, count), Some(*index as f32 / *count as f32))
        }
        Some(Stage::Finishing) => (l.pick(texts::installing::UPDATE_FINISHING).into(), None),
        Some(Stage::Reflashing { done, total }) => (l.pick(texts::installing::REFLASHING).into(), Some(*done as f32 / *total as f32)),
        Some(
            Stage::Resizing | Stage::Flashing { .. } | Stage::Script { .. } | Stage::Signature { .. } | Stage::Allocating { .. } | Stage::Root { .. } | Stage::Storing,
        )
        | None => {
            (l.pick(texts::installing::GETTING_READY).into(), None)
        }
    }
}

/// Where installing a system beside the installed one stands, and the share
/// of its step done when known.
fn system_stage(l: Lang, stage: Option<&Stage>) -> (String, Option<f32>) {
    match stage {
        Some(Stage::Allocating { done, total }) => {
            let s = share(*done, *total);
            (texts::installing::system_allocating(l, percent(s)), Some(s))
        }
        Some(Stage::Root { done, total }) => {
            let s = share(*done, *total);
            let said = match done * 2 <= *total {
                true => texts::installing::system_writing(l, percent(s)),
                false => texts::installing::system_verifying(l, percent(s)),
            };
            (said, Some(s))
        }
        Some(Stage::Storing) => (l.pick(texts::installing::SYSTEM_STORING).into(), None),
        _ => (l.pick(texts::installing::GETTING_READY).into(), None),
    }
}

/// What the card says while an install script runs, and how far it is: the
/// last line the script showed and how far it says it is, then Skyward
/// going back into the recovery partitions it wrote over.
fn script_stage<'a>(l: Lang, stage: Option<&Stage>, said: &'a [String]) -> (&'a str, Option<f32>) {
    let running = l.pick(texts::installing::RUNNING_SCRIPT);
    let last = said.iter().rev().map(|line| line.trim()).find(|line| !line.is_empty()).unwrap_or(running);
    match stage {
        Some(Stage::Reflashing { done, total }) => (l.pick(texts::installing::REFLASHING), Some(*done as f32 / *total as f32)),
        Some(Stage::Script { thousandths }) => (last, Some(f32::from(*thousandths) / 1000.0)),
        _ => (last, None),
    }
}

/// How Skyward went back into the recovery partitions the install wrote
/// over, where it did.
fn reflashed(c: &mut Canvas, cx: &Ctx, y: f32) -> f32 {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    match &cx.state.reflash {
        None => y,
        Some(Reflash::Written(written)) => {
            let said = match written.as_slice() {
                [slot] => texts::installing::reflashed_one(l, slot.letter()),
                [a, b] => texts::installing::reflashed_two(l, a.letter(), b.letter()),
                other => unreachable!("a phone has two slots, and Skyward went back into {other:?}"),
            };
            widgets::footnote(c, t, f, y, &said)
        }
        Some(Reflash::Failed(why)) => {
            let y = widgets::footnote(c, t, f, y, l.pick(texts::installing::REFLASH_FAILED));
            widgets::footnote(c, t, f, y, why)
        }
    }
}

/// What the install's own AVB step said, where it ran.
fn avb_noticed(c: &mut Canvas, cx: &Ctx, y: f32) -> f32 {
    let (t, f) = (cx.t, cx.f);
    match &cx.state.avb_notice {
        Some(said) => widgets::footnote(c, t, f, y, said),
        None => y,
    }
}

/// What the install script showed, where there is any: its heading, and
/// under it the lines as the page's long list, the last thing on the page.
fn script_output(c: &mut Canvas, cx: &Ctx, y: f32, rows: &mut Option<Rows>) -> f32 {
    let lines = &cx.state.script_output;
    if lines.is_empty() {
        return y;
    }
    let y = widgets::section(c, cx.t, cx.f, y, cx.state.lang.pick(texts::installing::SCRIPT_OUTPUT));
    *rows = Some(Rows { edges: widgets::output_edges(c, cx.t, cx.f, y, lines), action: None, cols: None, cells: None });
    y
}

/// The slots an image can be flashed to, each by its letter where the
/// slot the phone runs from is known.
fn pick_title(l: Lang, pick: Pick, current: Option<Slot>) -> String {
    match (pick, current) {
        (Pick::Current, Some(slot)) => texts::flash::current_slot(l, slot.letter()),
        (Pick::Current, None) => l.pick(texts::slot::CURRENT).into(),
        (Pick::Other, Some(slot)) => texts::flash::other_slot(l, slot.other().letter()),
        (Pick::Other, None) => l.pick(texts::flash::OTHER_SLOT_UNNAMED).into(),
        (Pick::Both, _) => l.pick(texts::flash::BOTH_SLOTS).into(),
    }
}

/// Installing a package step by step: receiving what the computer sends
/// with `adb sideload`, or reading the file chosen, then installing it.
pub fn installing(cx: &Ctx) -> Frame {
    let (t, f, s, i, l) = (cx.t, cx.f, cx.state, cx.info, cx.state.lang);
    let mut c = long_page(cx);
    let (mut out, mut rows) = (Vec::new(), None);
    let top = t.m.content_top;
    let computer = s.source == Source::Computer;
    let bottom = match &s.install {
        Install::Idle | Install::Starting | Install::Ending if computer => {
            let to = if s.adb { texts::installing::TO_SIDELOAD } else { texts::installing::TO_SIDELOAD_ADB_OFF };
            let row = standing(l.pick(texts::installing::SWITCHING_USB), GREEN, Icon::Usb, l.pick(to));
            widgets::list(&mut c, t, f, top, &[row]).bottom
        }
        Install::Idle | Install::Starting | Install::Ending if s.source == Source::Rescue => {
            let to = if s.adb { texts::installing::TO_RESCUE } else { texts::installing::TO_RESCUE_ADB_OFF };
            let row = standing(l.pick(texts::installing::SWITCHING_USB), GREEN, Icon::Usb, l.pick(to));
            widgets::list(&mut c, t, f, top, &[row]).bottom
        }
        Install::Idle | Install::Starting | Install::Ending => {
            widgets::list(&mut c, t, f, top, &[Row::new(l.pick(texts::installing::READING_FILE)).icon(GREEN, Icon::Install).trail(Trail::None)]).bottom
        }
        Install::Opening => {
            let opening = Row::new(l.pick(texts::installing::OPENING_DATA)).icon(GREEN, Icon::Lock).trail(Trail::None);
            let y = widgets::list(&mut c, t, f, top, &[opening]).bottom;
            asked_package(&mut c, cx, y)
        }
        Install::Locked(_) => {
            let row = standing(l.pick(texts::installing::CANT_READ_YET), ORANGE, Icon::Lock, l.pick(texts::decrypt::NEEDED));
            let y = widgets::list(&mut c, t, f, top, &[row]).bottom;
            let open = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(l.pick(texts::page::DECRYPT))]);
            out.extend(hits(&open.rows, &[Action::Open(Screen::Decrypt)]));
            let y = widgets::footnote(&mut c, t, f, open.bottom, l.pick(texts::installing::INSTALLS_ONCE_DECRYPTED));
            asked_package(&mut c, cx, y)
        }
        Install::Waiting if s.source == Source::Rescue => {
            let row = standing(l.pick(texts::installing::WAITING), GREEN, Icon::Usb, l.pick(texts::installing::CONNECT));
            let y = widgets::list(&mut c, t, f, top, &[row]).bottom;
            let y = widgets::section(&mut c, t, f, y, l.pick(texts::installing::RUN_ON_COMPUTER));
            let y = widgets::info_card(&mut c, t, f, y, &[
                (l.pick(texts::installing::RESCUE_INSTALL), l.pick(texts::installing::RESCUE_INSTALL_NOTE).into()),
                ("adb rescue getprop", l.pick(texts::installing::RESCUE_GETPROP_NOTE).into()),
                ("adb rescue wipe userdata", l.pick(texts::installing::RESCUE_WIPE_NOTE).into()),
            ]);
            widgets::footnote(&mut c, t, f, y, l.pick(if s.adb { texts::installing::RESCUE_NOTE } else { texts::installing::RESCUE_NOTE_ADB_OFF }))
        }
        Install::Waiting => {
            let row = standing(l.pick(texts::installing::WAITING), GREEN, Icon::Usb, l.pick(texts::installing::CONNECT));
            let y = widgets::list(&mut c, t, f, top, &[row]).bottom;
            let y = widgets::section(&mut c, t, f, y, l.pick(texts::installing::RUN_ON_COMPUTER));
            let y = widgets::info_card(&mut c, t, f, y, &[(l.pick(texts::installing::SIDELOAD), l.pick(texts::installing::SIDELOAD_FILE_NOTE).into())]);
            widgets::footnote(&mut c, t, f, y, l.pick(if s.adb { texts::installing::SIDELOAD_NOTE } else { texts::installing::SIDELOAD_NOTE_ADB_OFF }))
        }
        Install::Checking { stage: Some(Stage::Signature { done, total }), .. } => {
            let read = share(*done, *total);
            let detail = texts::installing::read(l, percent(read));
            let y = widgets::progress_card(&mut c, t, f, top, l.pick(texts::installing::VERIFYING_SIGNATURE), &detail, Some(read));
            let note = l.pick(match s.source {
                Source::Computer => texts::installing::CANCEL_ENDS_SIDELOAD,
                Source::Rescue => texts::installing::CANCEL_LEAVES_RESCUE,
                Source::File(Place::Storage) | Source::Opened { drive: false } | Source::Asked { .. } => texts::installing::CANCEL,
                Source::File(Place::UsbDrive) | Source::Opened { drive: true } => texts::installing::CANCEL_KEEP_USB_DRIVE,
            });
            widgets::footnote(&mut c, t, f, y, note)
        }
        Install::Checking { size, .. } => {
            let detail = texts::installing::file_size(l, fmt::bytes(*size));
            let y = widgets::list(&mut c, t, f, top, &[standing(l.pick(texts::installing::READING_FILE), GREEN, Icon::Install, &detail)]).bottom;
            match s.source {
                Source::Computer | Source::Rescue => widgets::footnote(&mut c, t, f, y, l.pick(texts::installing::KEEP_CABLE)),
                Source::File(Place::Storage) | Source::Opened { drive: false } | Source::Asked { .. } => y,
                Source::File(Place::UsbDrive) | Source::Opened { drive: true } => widgets::footnote(&mut c, t, f, y, l.pick(texts::installing::KEEP_USB_DRIVE)),
            }
        }
        Install::Choosing(choice) => {
            let (name, holds) = fmt::image_kind(l, choice.kind);
            let detail = texts::installing::size_and_holds(l, fmt::bytes(choice.size), &holds);
            let y = widgets::list(&mut c, t, f, top, &[standing(name, GREEN, Icon::Install, &detail)]).bottom;
            let y = widgets::section(&mut c, t, f, y, l.pick(texts::flash::PARTITION));
            let rows: Vec<Row> = choice
                .partitions
                .iter()
                .enumerate()
                .map(|(k, p)| Row::new(&p.name).subtitle(fmt::partition_role(l, p)).trail(Trail::Check(k == choice.partition)))
                .collect();
            let parts = widgets::list(&mut c, t, f, y, &rows);
            let choose: Vec<Action> = (0..choice.partitions.len()).map(Action::FlashPartition).collect();
            out.extend(hits(&parts.rows, &choose));
            // A partition the phone has in each slot goes to the slots
            // picked, and a logical one to the slot the phone runs from,
            // which is shown with nothing to pick; super is in no slot.
            let bottom = match choice.partitions[choice.partition].place {
                FlashPlace::Slotted => {
                    let y = widgets::section(&mut c, t, f, parts.bottom, l.pick(texts::slot::TITLE));
                    let titles = Pick::ALL.map(|p| pick_title(l, p, i.slot));
                    let rows: Vec<Row> =
                        Pick::ALL.iter().zip(&titles).map(|(p, title)| Row::new(title).trail(Trail::Check(*p == choice.pick))).collect();
                    let picks = widgets::list(&mut c, t, f, y, &rows);
                    out.extend(hits(&picks.rows, &Pick::ALL.map(Action::FlashSlots)));
                    picks.bottom
                }
                FlashPlace::Logical => {
                    let y = widgets::section(&mut c, t, f, parts.bottom, l.pick(texts::slot::TITLE));
                    let title = pick_title(l, Pick::Current, i.slot);
                    widgets::list(&mut c, t, f, y, &[Row::new(&title).trail(Trail::Check(true))]).bottom
                }
                FlashPlace::Single => parts.bottom,
            };
            let (label, danger) = confirm_label(Confirm::Flash, cx.state);
            let track = widgets::confirm(&mut c, t, f, bottom + t.m.dp(28.0), label, danger, s.confirm);
            out.push(Hit { rect: track, action: Action::Confirm(Confirm::Flash) });
            let note = l.pick(match s.source {
                Source::Computer => texts::flash::OVERWRITES_ENDS_SIDELOAD,
                Source::Rescue => texts::flash::OVERWRITES_LEAVES_RESCUE,
                Source::File(_) | Source::Opened { .. } | Source::Asked { .. } => texts::flash::OVERWRITES,
            });
            widgets::footnote(&mut c, t, f, track.y + track.h, note)
        }
        Install::Confirming { version, wipe } => {
            use texts::installing::confirm;
            let (title, color, icon, detail, which) = if *wipe {
                let detail = match (version, s.cache_partition) {
                    (Some(v), true) => confirm::version_resets_with_cache(l, v),
                    (Some(v), false) => confirm::version_resets(l, v),
                    (None, true) => l.pick(confirm::UPDATE_RESETS_WITH_CACHE).into(),
                    (None, false) => l.pick(confirm::UPDATE_RESETS).into(),
                };
                (l.pick(confirm::WIPE_NEEDED).to_string(), ORANGE, Icon::Wipe, detail, Confirm::InstallWipe)
            } else {
                let title = match version {
                    Some(v) => confirm::version(l, v),
                    None => l.pick(confirm::UPDATE).into(),
                };
                let detail = match i.slot.map(|s| s.other().letter()) {
                    Some(slot) => confirm::to_slot(l, slot),
                    None => l.pick(confirm::STARTS_AFTER_REBOOT).into(),
                };
                (title, GREEN, Icon::Install, detail, Confirm::Install)
            };
            let y = widgets::list(&mut c, t, f, top, &[standing(&title, color, icon, &detail)]).bottom;
            let (label, danger) = confirm_label(which, cx.state);
            let track = widgets::confirm(&mut c, t, f, y + t.m.dp(28.0), label, danger, s.confirm);
            out.push(Hit { rect: track, action: Action::Confirm(which) });
            widgets::footnote(&mut c, t, f, track.y + track.h, l.pick(texts::installing::CANCEL_WRITES_NOTHING))
        }
        Install::Updating { version, stage, overwriting } => {
            let title = match version {
                Some(v) => texts::installing::named(l, v),
                None => l.pick(texts::installing::UPDATE).into(),
            };
            let (detail, done) = update_stage(l, stage.as_ref());
            let y = widgets::progress_card(&mut c, t, f, top, &title, &detail, done);
            let until = until_installed(l, s.source);
            let note = match i.slot.map(|s| s.other().letter()) {
                Some(slot) => texts::installing::until_and_slot(l, until, slot),
                None => until.to_string(),
            };
            let y = widgets::footnote(&mut c, t, f, y, &note);
            if *overwriting {
                widgets::footnote(&mut c, t, f, y, l.pick(texts::installing::OVERWRITING))
            } else {
                y
            }
        }
        Install::Flashing { partition, stage } => {
            let (detail, done) = match stage {
                Some(Stage::Flashing { done, total }) => {
                    let s = share(*done, *total);
                    let detail = match done * 2 < *total {
                        true => texts::flash::writing(l, percent(s)),
                        false => texts::flash::verifying(l, percent(s)),
                    };
                    (detail, Some(s))
                }
                _ => (l.pick(texts::installing::GETTING_READY).into(), None),
            };
            let y = widgets::progress_card(&mut c, t, f, top, &texts::flash::flashing(l, partition), &detail, done);
            let keep = l.pick(match s.source {
                Source::Computer | Source::Rescue => texts::flash::KEEP_CABLE,
                Source::File(Place::Storage) | Source::Opened { drive: false } | Source::Asked { .. } => texts::flash::KEEP_POWER,
                Source::File(Place::UsbDrive) | Source::Opened { drive: true } => texts::flash::KEEP_USB_DRIVE,
            });
            widgets::footnote(&mut c, t, f, y, keep)
        }
        Install::SystemChoosing(choice) => {
            let detail = texts::installing::as_second_system(l, &choice.version);
            let y = widgets::list(&mut c, t, f, top, &[standing(&choice.name, PURPLE, Icon::Systems, &detail)]).bottom;
            let y = widgets::section(&mut c, t, f, y, l.pick(texts::installing::ROOM));
            let sizes: Vec<String> = choice.sizes.iter().map(|&b| fmt::bytes(b)).collect();
            let least = l.pick(texts::installing::LEAST_ROOM);
            let rows: Vec<Row> = sizes
                .iter()
                .enumerate()
                .map(|(k, size)| {
                    let row = Row::new(size).trail(Trail::Check(k == choice.size));
                    if k == 0 { row.subtitle(least) } else { row }
                })
                .collect();
            let list = widgets::list(&mut c, t, f, y, &rows);
            let picks: Vec<Action> = (0..choice.sizes.len()).map(Action::SystemSize).collect();
            out.extend(hits(&list.rows, &picks));
            let y = widgets::footnote(&mut c, t, f, list.bottom, l.pick(texts::installing::ROOM_NOTE));
            let (label, danger) = confirm_label(Confirm::InstallSystem, cx.state);
            let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
            out.push(Hit { rect: track, action: Action::Confirm(Confirm::InstallSystem) });
            widgets::footnote(&mut c, t, f, track.y + track.h, l.pick(texts::installing::CANCEL_WRITES_NOTHING))
        }
        Install::Systeming { name, stage } => {
            let (detail, done) = system_stage(l, stage.as_ref());
            let y = widgets::progress_card(&mut c, t, f, top, &texts::installing::named(l, name), &detail, done);
            widgets::footnote(&mut c, t, f, y, until_installed(l, s.source))
        }
        Install::ConfirmingScript => {
            let name = s.package_name.as_deref().unwrap_or(l.pick(texts::installing::FLASHABLE_ZIP));
            let detail = l.pick(texts::installing::SCRIPT_WARNING);
            let mut y = widgets::list(&mut c, t, f, top, &[standing(name, ORANGE, Icon::Install, detail)]).bottom;
            if let Some(note) = fmt::snapshot_script_note(l, &i.snapshot) {
                y = widgets::footnote(&mut c, t, f, y, note);
            }
            let (label, danger) = confirm_label(Confirm::RunScript, cx.state);
            let track = widgets::confirm(&mut c, t, f, y + t.m.dp(28.0), label, danger, s.confirm);
            out.push(Hit { rect: track, action: Action::Confirm(Confirm::RunScript) });
            widgets::footnote(&mut c, t, f, track.y + track.h, l.pick(texts::installing::CANCEL_RUNS_NOTHING))
        }
        Install::Scripting { stage, .. } => {
            let (detail, done) = script_stage(l, stage.as_ref(), &s.script_output);
            let y = widgets::progress_card(&mut c, t, f, top, l.pick(texts::installing::SCRIPT), detail, done);
            let y = widgets::footnote(&mut c, t, f, y, until_installed(l, s.source));
            script_output(&mut c, cx, y, &mut rows)
        }
        Install::Wiping => {
            let y = widgets::progress_card(&mut c, t, f, top, l.pick(texts::wipe::WIPING), factory_reset(s), None);
            widgets::footnote(&mut c, t, f, y, l.pick(texts::wipe::KEEP_POWER))
        }
        Install::Wiped(Ok(())) => {
            let made_anew = l.pick(texts::installing::DATA_MADE_ANEW);
            let y = widgets::list(&mut c, t, f, top, &[standing(l.pick(texts::wipe::WIPED), GREEN, Icon::Wipe, made_anew)]).bottom;
            widgets::footnote(&mut c, t, f, y, l.pick(texts::installing::MORE_COMMANDS))
        }
        Install::Wiped(Err(stop)) => {
            let (what, detail) = fmt::erase_stop(l, stop);
            let mut y = widgets::list(&mut c, t, f, top, &[standing(l.pick(texts::wipe::INCOMPLETE), RED, Icon::Wipe, &what)]).bottom;
            if let Some(d) = detail {
                y = widgets::footnote(&mut c, t, f, y, &d);
            }
            widgets::footnote(&mut c, t, f, y, l.pick(texts::installing::MORE_COMMANDS))
        }
        Install::Finished { outcome, damage } => finished(&mut c, cx, top, outcome, damage.as_ref(), &mut out, &mut rows),
    };
    // What the system asked for says why, where it said.
    let bottom = match (s.source, &s.asked.reason) {
        (Source::Asked { .. }, Some(reason)) => widgets::info_card(&mut c, t, f, bottom + t.m.dp(12.0), &[(l.pick(texts::installing::REASON), reason.clone())]),
        _ => bottom,
    };
    Frame { rows, ..Frame::new(t, fit(c, t, bottom), out, install_title(l, s.source), top) }
}

/// The package the system asked for, by the path it gave, at `y`.
fn asked_package(c: &mut Canvas, cx: &Ctx, y: f32) -> f32 {
    let name = cx.state.package_name.clone().unwrap_or_default();
    widgets::info_card(c, cx.t, cx.f, y + cx.t.m.dp(12.0), &[(cx.state.lang.pick(texts::installing::PACKAGE), name)])
}

/// What not to do while a package from `source` is installed.
fn until_installed(l: Lang, source: Source) -> &'static str {
    l.pick(match source {
        Source::Computer | Source::Rescue => texts::installing::UNTIL_KEEP_CABLE,
        Source::File(Place::Storage) | Source::Opened { drive: false } | Source::Asked { .. } => texts::installing::UNTIL_KEEP_POWER,
        Source::File(Place::UsbDrive) | Source::Opened { drive: true } => texts::installing::UNTIL_KEEP_USB_DRIVE,
    })
}

/// How an install ended, and where to go from there: another package from
/// the computer, or back to choose another file.
fn finished(
    c: &mut Canvas,
    cx: &Ctx,
    top: f32,
    outcome: &Outcome,
    damage: Option<&Damage>,
    out: &mut Vec<Hit>,
    rows: &mut Option<Rows>,
) -> f32 {
    let (t, f, source, l) = (cx.t, cx.f, cx.state.source, cx.state.lang);
    let gap = t.m.card_gap;
    use texts::installed;
    let choose_another = installed::CHOOSE_ANOTHER;
    let (again, another) = match source {
        Source::Computer => (Row::new(l.pick(installed::SEND_AGAIN)).icon(GREEN, Icon::Usb), Action::Sideload),
        Source::File(_) | Source::Opened { .. } => (Row::new(l.pick(choose_another)).icon(GREEN, Icon::Folder), Action::Back),
        Source::Asked { .. } => (Row::new(l.pick(choose_another)).icon(GREEN, Icon::Folder), Action::Open(Screen::Install)),
        Source::Rescue => (Row::new(l.pick(installed::LEAVE_RESCUE)).icon(GREEN, Icon::Usb), Action::Back),
    };
    let restart = Row::new(l.pick(installed::REBOOT_TO_SYSTEM)).icon(ORANGE, Icon::Power);
    let done = l.pick(installed::INSTALLED);
    let nothing_written = l.pick(installed::NOTHING_WRITTEN);
    match outcome {
        Outcome::Installed { slot, .. } => {
            let detail = installed::to_slot(l, slot.letter());
            let y = widgets::list(c, t, f, top, &[standing(done, GREEN, Icon::Install, &detail)]).bottom;
            let next = widgets::list(c, t, f, y + gap, &[restart]);
            out.extend(hits(&next.rows, &[Action::RebootTo(Target::System)]));
            let y = reflashed(c, cx, next.bottom);
            let y = avb_noticed(c, cx, y);
            afterwards_of(c, cx, y, true)
        }
        Outcome::Flashed { partition, slots } => {
            let detail = match slots.as_slice() {
                [] => installed::flashed_whole(l, partition),
                [slot] => installed::flashed_one(l, partition, slot.letter()),
                [a, b] => installed::flashed_two(l, partition, a.letter(), b.letter()),
                other => unreachable!("a phone has two slots, and the image went to {other:?}"),
            };
            let y = widgets::list(c, t, f, top, &[standing(l.pick(installed::FLASHED), GREEN, Icon::Install, &detail)]).bottom;
            let mut rows = vec![restart];
            let mut acts = vec![Action::RebootTo(Target::System)];
            if *partition == "recovery" {
                rows.push(Row::new(l.pick(installed::REBOOT_TO_RECOVERY)).icon(ORANGE, Icon::Power));
                acts.push(Action::RebootTo(Target::Recovery));
            }
            rows.push(again);
            acts.push(another);
            let next = widgets::list(c, t, f, y + gap, &rows);
            out.extend(hits(&next.rows, &acts));
            afterwards_of(c, cx, next.bottom, true)
        }
        Outcome::Ran { .. } => {
            let ran = l.pick(installed::SCRIPT_RAN);
            let y = widgets::list(c, t, f, top, &[standing(done, GREEN, Icon::Install, ran)]).bottom;
            let next = widgets::list(c, t, f, y + gap, &[restart, again]);
            out.extend(hits(&next.rows, &[Action::RebootTo(Target::System), another]));
            let y = reflashed(c, cx, next.bottom);
            let y = avb_noticed(c, cx, y);
            let y = afterwards_of(c, cx, y, true);
            script_output(c, cx, y, rows)
        }
        Outcome::SystemInstalled { name } => {
            let detail = installed::second_system(l, name);
            let y = widgets::list(c, t, f, top, &[standing(done, GREEN, Icon::Systems, &detail)]).bottom;
            let next = widgets::list(c, t, f, y + gap, &[Row::new(l.pick(texts::page::DUAL_BOOT)).icon(PURPLE, Icon::Systems)]);
            out.extend(hits(&next.rows, &[Action::Open(Screen::Systems)]));
            afterwards_of(c, cx, next.bottom, true)
        }
        Outcome::Cancelled => {
            let y = widgets::list(c, t, f, top, &[standing(l.pick(installed::CANCELLED), SLATE, Icon::Install, nothing_written)]).bottom;
            let next = widgets::list(c, t, f, y + gap, &[again]);
            out.extend(hits(&next.rows, &[another]));
            next.bottom
        }
        Outcome::Refused(r) => {
            let reason = fmt::refusal(l, r, &cx.info.codename, source, cx.state.zone());
            let y = widgets::list(c, t, f, top, &[standing(l.pick(installed::CANT_INSTALL), ORANGE, Icon::Install, &reason)]).bottom;
            // What the system asked for and did not go in leaves the phone
            // where it was, from which it may go back to the system.
            let (rows, acts) = match source {
                Source::Asked { .. } => (vec![again, restart], vec![another, Action::RebootTo(Target::System)]),
                _ => (vec![again], vec![another]),
            };
            let next = widgets::list(c, t, f, y + gap, &rows);
            out.extend(hits(&next.rows, &acts));
            let y = widgets::footnote(c, t, f, next.bottom, nothing_written);
            afterwards_of(c, cx, y, false)
        }
        Outcome::Failed(failure) => {
            let (what, detail) = fmt::failure(l, failure, source);
            let y = widgets::list(c, t, f, top, &[standing(l.pick(installed::FAILED), RED, Icon::Install, &what)]).bottom;
            let next = widgets::list(c, t, f, y + gap, &[again, restart]);
            out.extend(hits(&next.rows, &[another, Action::RebootTo(Target::System)]));
            // The package is sent again, or installed or flashed again.
            let sent = matches!(source, Source::Computer | Source::Rescue);
            let warning = match (damage, sent) {
                (Some(Damage::System), true) => l.pick(installed::damage::SYSTEM_SEND).into(),
                (Some(Damage::System), false) => l.pick(installed::damage::SYSTEM_INSTALL).into(),
                (Some(Damage::Partition(p)), true) => installed::damage::partition_send(l, p),
                (Some(Damage::Partition(p)), false) => installed::damage::partition_flash(l, p),
                (Some(Damage::Script), true) => l.pick(installed::damage::SCRIPT_SEND).into(),
                (Some(Damage::Script), false) => l.pick(installed::damage::SCRIPT_INSTALL).into(),
                (None, _) => l.pick(installed::damage::NONE).to_string(),
            };
            let mut y = widgets::footnote(c, t, f, next.bottom, &warning);
            if let Some(d) = detail {
                y = widgets::footnote(c, t, f, y, &d);
            }
            let y = reflashed(c, cx, y);
            let y = afterwards_of(c, cx, y, false);
            script_output(c, cx, y, rows)
        }
    }
}

/// What comes after an install, where it is not the user's to choose:
/// rescue waits for the computer's next command, and a package the system
/// asked for, once in, has the phone leave on its own.
fn afterwards_of(c: &mut Canvas, cx: &Ctx, y: f32, installed: bool) -> f32 {
    let l = cx.state.lang;
    let leaving = match cx.state.asked.shutdown_after {
        true => texts::installed::leaving::POWER_OFF,
        false => texts::installed::leaving::REBOOT,
    };
    match cx.state.source {
        Source::Rescue => widgets::footnote(c, cx.t, cx.f, y, l.pick(texts::installing::MORE_COMMANDS)),
        Source::Asked { .. } if installed => widgets::footnote(c, cx.t, cx.f, y, l.pick(leaving)),
        _ => y,
    }
}

/// What the wipe page lists of [`WIPES`]: the parts that hold what a user
/// keeps, then the parts the system and the apps make again.
const WIPE_GROUPS: [(Text, &[Wipe]); 2] = [
    (texts::wipe::SINGLE, &[Wipe::AppData, Wipe::Media, Wipe::Modules]),
    (texts::wipe::FREE_SPACE, &[Wipe::AppCaches, Wipe::SystemCaches, Wipe::Art, Wipe::Logs, Wipe::Updates, Wipe::Cache]),
];

/// What a factory reset that keeps nothing erases, as the page that
/// carries one out for rescue tells it.
fn factory_reset(s: &State) -> &'static str {
    s.lang.pick(match s.cache_partition {
        true => texts::wipe::factory_reset::WITH_CACHE,
        false => texts::wipe::factory_reset::WITHOUT_CACHE,
    })
}

/// A choice of the wipe page as it lists it: its title, and exactly what it
/// erases.
fn wipe_row(w: Wipe, s: &State) -> (&'static str, String) {
    use texts::wipe::{part, what};
    let l = s.lang;
    let (title, what): (Text, String) = match w {
        Wipe::Modules => (part::MODULES, l.pick(what::MODULES).into()),
        Wipe::AppData => (part::APP_DATA, l.pick(what::APP_DATA).into()),
        Wipe::Media => (part::MEDIA, l.pick(what::MEDIA).into()),
        Wipe::AppCaches => (part::APP_CACHES, l.pick(what::APP_CACHES).into()),
        Wipe::SystemCaches => (part::SYSTEM_CACHES, l.pick(what::SYSTEM_CACHES).into()),
        Wipe::Art => (part::ART, l.pick(what::ART).into()),
        Wipe::Logs => match s.phone_logs {
            0 => (part::LOGS, l.pick(what::LOGS).into()),
            n => (part::LOGS, what::logs_and_own(l, n as u64)),
        },
        Wipe::Updates => (part::UPDATES, l.pick(what::UPDATES).into()),
        Wipe::Cache => (part::CACHE, l.pick(what::CACHE).into()),
    };
    (l.pick(title), what)
}

/// What to erase: a factory reset, which has a page of its own, or parts
/// on their own, each with what it takes: the parts that hold what a user
/// keeps, then the parts the system and the apps make again, the cache
/// partition among them where the phone has one. A swipe erases the parts
/// chosen.
pub fn wipe(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let chosen = |w: Wipe| s.wipe[WIPES.iter().position(|&x| x == w).expect("every choice is one of WIPES")];
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let reset = widgets::list(&mut c, t, f, top, &[Row::new(l.pick(texts::wipe::RESET)).subtitle(l.pick(texts::wipe::RESET_SUB))]);
    out.extend(hits(&reset.rows, &[Action::Open(Screen::FactoryReset)]));
    let mut y = reset.bottom;
    let (backups, bytes) = s.storage_backups();
    let kept = texts::wipe::backups_kept(l, backups as u64, fmt::bytes(bytes));
    for (title, items) in WIPE_GROUPS {
        let offered = |w: &Wipe| match w {
            Wipe::Cache => s.cache_partition,
            Wipe::Modules => s.sizes.modules,
            _ => true,
        };
        let shown: Vec<Wipe> = items.iter().copied().filter(offered).collect();
        let below = widgets::section(&mut c, t, f, y, l.pick(title));
        let lines: Vec<(&str, String, String)> = shown
            .iter()
            .map(|&w| {
                let (name, sub) = wipe_row(w, s);
                (name, sub, s.wipe_size(w).map(fmt::bytes).unwrap_or_default())
            })
            .collect();
        let mut rows = Vec::new();
        let mut acts = Vec::new();
        for (&w, (name, sub, size)) in shown.iter().zip(&lines) {
            rows.push(Row::new(name).subtitle(sub).trail(Trail::CheckValue(size, Some(chosen(w)))));
            acts.push(Action::WipeItem(w));
            // Wiping internal storage leaves the backups found in it, unless
            // the switch under it is turned off.
            if w == Wipe::Media && backups > 0 {
                rows.push(Row::new(l.pick(texts::wipe::KEEP_BACKUPS)).subtitle(&kept).trail(Trail::Switch(s.keep_backups)));
                acts.push(Action::Toggle(Switch::KeepBackups));
            }
        }
        let list = widgets::list(&mut c, t, f, below, &rows);
        out.extend(hits(&list.rows, &acts));
        y = list.bottom;
    }
    let mut y = widgets::footnote(&mut c, t, f, y, l.pick(texts::wipe::FREES_NOTE));
    y = widgets::footnote(&mut c, t, f, y, l.pick(texts::wipe::NOTE));
    if let (n @ 1.., bytes @ 1..) = s.wipe_chosen() {
        y = widgets::footnote(&mut c, t, f, y, &texts::wipe::chosen(l, n as u64, fmt::bytes(bytes)));
    }
    let (label, danger) = confirm_label(Confirm::Wipe, cx.state);
    let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
    out.push(Hit { rect: track, action: Action::Confirm(Confirm::Wipe) });
    Frame::new(t, fit(c, t, track.y + track.h), out, l.pick(texts::page::WIPE), top)
}

/// A row of the factory reset page's lists: what it names, what that is,
/// and the room it takes where that is measured.
type ResetRow = (&'static str, Cow<'static, str>, String);

/// What the factory reset the page has set to `keep` erases, in the order
/// it goes.
fn reset_wipes(s: &State, keep: Keep) -> Vec<ResetRow> {
    use texts::reset;
    use texts::wipe::{part, what};
    let l = s.lang;
    let size = |p: Part| s.sizes.of(p).map(fmt::bytes).unwrap_or_default();
    let row = |title: Text, sub: Text, size: String| -> ResetRow { (l.pick(title), l.pick(sub).into(), size) };
    let system = |other: &Other| -> ResetRow { (l.pick(part::SYSTEMS), other.name.clone().into(), size(Part::Systems)) };
    let cache = s.cache_partition.then(|| row(part::CACHE, what::CACHE, String::new()));
    let mut out = Vec::new();
    match keep {
        Keep::Nothing => {
            out.push(row(part::DATA, reset::DATA_SUB, size(Part::Data)));
            out.push(row(part::METADATA, reset::METADATA_SUB, String::new()));
            out.extend(cache);
            out.extend(s.second_system().map(system));
        }
        Keep::Storage | Keep::Backups => {
            out.push(row(part::APPS, reset::APPS_SUB, size(Part::Apps)));
            out.push(row(part::SETTINGS, reset::SETTINGS_SUB, size(Part::Settings)));
            out.push(match keep {
                Keep::Backups => {
                    let rest = s.sizes.of(Part::Media).map(|all| fmt::bytes(all.saturating_sub(s.storage_backups().1)));
                    row(part::STORAGE_REST, reset::FILES_SUB, rest.unwrap_or_default())
                }
                _ => row(part::STORAGE, reset::STORAGE_SUB, size(Part::Storage)),
            });
            if !s.sizes.others.is_empty() {
                out.push(row(reset::OTHERS, reset::OTHERS_SUB, String::new()));
            }
            if s.sizes.modules {
                out.push(row(part::MODULES, reset::MODULES_SUB, String::new()));
            }
            out.extend(s.second_system().filter(|_| !s.keeps_systems()).map(system));
            out.extend(cache);
        }
    }
    out
}

/// What a factory reset that keeps `keep` leaves of what users keep on the
/// phone; with `systems`, the second system too.
fn reset_keeps(s: &State, keep: Keep, systems: bool) -> Vec<ResetRow> {
    use texts::reset;
    use texts::wipe::part;
    let l = s.lang;
    let row = |title: Text, sub: Text| -> ResetRow { (l.pick(title), l.pick(sub).into(), String::new()) };
    let mut out = Vec::new();
    match keep {
        Keep::Storage => out.push(row(part::MEDIA, reset::FILES_SUB)),
        Keep::Backups => {
            // Locked files tell nothing of the backups in them but where
            // they are.
            let (backups, bytes) = s.storage_backups();
            let kept = match backups {
                0 => "Skyward/backups".into(),
                n => texts::wipe::backups_kept(l, n as u64, fmt::bytes(bytes)).into(),
            };
            out.push((l.pick(reset::BACKUPS), kept, String::new()));
        }
        Keep::Nothing => {}
    }
    if keep != Keep::Nothing {
        out.push(row(reset::LOCK, reset::LOCK_SUB));
    }
    if let (true, Some(other)) = (systems, s.second_system()) {
        out.push((l.pick(part::SYSTEMS), other.name.clone().into(), String::new()));
    }
    out
}

/// The rows of one of the factory reset page's lists at `y`, none of them
/// to be tapped, and where the list ends.
fn reset_rows(c: &mut Canvas, t: &Theme, f: &Fonts, y: f32, lines: &[ResetRow]) -> f32 {
    let rows: Vec<Row> = lines
        .iter()
        .map(|(title, sub, size)| {
            let row = Row::new(title).trail(Trail::Text(size));
            if sub.is_empty() { row } else { row.subtitle(sub) }
        })
        .collect();
    widgets::list(c, t, f, y, &rows).bottom
}

/// A factory reset: what it leaves of internal storage, chosen first, and
/// with files kept whether a second system stays; then what stands in its
/// way, what it erases and what it leaves, each as chosen, and a swipe that
/// carries it out.
pub fn reset(cx: &Ctx) -> Frame {
    use texts::reset;
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let storage = l.pick(texts::wipe::part::MEDIA);
    let y = match s.reset_unfinished {
        true => {
            let below = widgets::paragraph(&mut c, t, f, top, l.pick(reset::UNFINISHED));
            widgets::section(&mut c, t, f, below, storage)
        }
        false => widgets::section_first(&mut c, t, f, top, storage),
    };
    let (backups, bytes) = s.storage_backups();
    let kept: Cow<str> = match backups {
        0 => l.pick(reset::KEEP_BACKUPS_SUB).into(),
        n => texts::wipe::backups_kept(l, n as u64, fmt::bytes(bytes)).into(),
    };
    // Keeping the backups alone is offered where there are some, and while
    // locked files leave it unknown.
    let offered = [
        Some((Keep::Storage, reset::KEEP_STORAGE, Cow::from(l.pick(reset::KEEP_STORAGE_SUB)))),
        (backups > 0 || !s.data.storage_open() || s.reset_keep == Some(Keep::Backups)).then_some((Keep::Backups, reset::KEEP_BACKUPS, kept)),
        Some((Keep::Nothing, reset::KEEP_NOTHING, Cow::from(l.pick(reset::KEEP_NOTHING_SUB)))),
    ];
    let mut rows = Vec::new();
    let mut acts = Vec::new();
    for (keep, title, sub) in offered.iter().flatten() {
        rows.push(Row::new(l.pick(*title)).subtitle(sub).trail(Trail::Check(s.reset_keep == Some(*keep))));
        acts.push(Action::ResetKeep(*keep));
    }
    // With files kept, a second system can stay too; erasing the data
    // partition whole takes it either way.
    if let (Some(other), Some(Keep::Storage | Keep::Backups)) = (s.second_system(), s.reset_keep) {
        rows.push(Row::new(l.pick(reset::KEEP_SYSTEMS)).subtitle(&other.name).trail(Trail::Switch(s.keep_systems)));
        acts.push(Action::Toggle(Switch::KeepSystems));
    }
    let choices = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(&choices.rows, &acts));
    let mut y = choices.bottom;
    if let Some(hold) = s.reset_hold {
        y = widgets::footnote(&mut c, t, f, y, &fmt::erase_stop(l, &EraseStop::Update(hold)).0);
    }
    if matches!(s.reset_keep, Some(Keep::Storage | Keep::Backups)) && !s.data.storage_open() {
        y = widgets::footnote(&mut c, t, f, y, l.pick(reset::NEEDS_DECRYPT));
        let decrypt = widgets::list(&mut c, t, f, y + t.m.dp(8.0), &[Row::new(l.pick(texts::page::DECRYPT)).trail(Trail::Value(fmt::data(l, &s.data)))]);
        out.extend(hits(&decrypt.rows, &[Action::Open(Screen::Decrypt)]));
        y = decrypt.bottom;
    }
    if let Some(keep) = s.reset_keep {
        let below = widgets::section(&mut c, t, f, y, l.pick(reset::WIPES));
        y = reset_rows(&mut c, t, f, below, &reset_wipes(s, keep));
        let below = widgets::section(&mut c, t, f, y, l.pick(reset::KEEPS));
        let mut keeps = reset_keeps(s, keep, s.keeps_systems());
        keeps.push((l.pick(reset::SYSTEM), "".into(), String::new()));
        y = reset_rows(&mut c, t, f, below, &keeps);
        if keep != Keep::Nothing {
            y = widgets::footnote(&mut c, t, f, y, l.pick(reset::SAME_KEY));
        }
        y = widgets::footnote(&mut c, t, f, y, l.pick(texts::cant_start::CANT_UNDO));
    }
    let (label, danger) = confirm_label(Confirm::FactoryReset, s);
    let track = match s.reset_waits() {
        Some(_) => widgets::confirm_waiting(&mut c, t, f, y + t.m.dp(24.0), label),
        None => widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm),
    };
    out.push(Hit { rect: track, action: Action::Confirm(Confirm::FactoryReset) });
    Frame::new(t, fit(c, t, track.y + track.h), out, l.pick(texts::wipe::RESET), top)
}

/// A page laid out above the on-screen keyboard: where the keyboard's top
/// is, and its keys as touch targets.
/// Where the pinyin bar above the keyboard sits and what part of it slides:
/// the bar, the language chip, the candidate viewport and the widths of the
/// candidates in the strip. The input uses this too, so a sideways swipe on
/// the bar scrolls exactly what is drawn there.
pub(crate) struct PinyinBarLayout {
    pub bar: Rect,
    pub chip: Rect,
    pub pinyin_w: f32,
    pub viewport: Rect,
    pub widths: Vec<f32>,
    pub scroll_max: i32,
}

pub(crate) fn pinyin_bar_layout(t: &Theme, f: &Fonts, s: &State) -> PinyinBarLayout {
    let m = &t.m;
    let top = m.h as f32 - widgets::keyboard_height(t);
    let bar = Rect::new(m.margin, top - m.dp(52.0), m.w as f32 - m.margin * 2.0, m.dp(44.0));
    let chip = rect_centred(bar.x + bar.w - m.dp(30.0), bar.y + bar.h / 2.0, m.dp(50.0), bar.h);
    let mut probe = Canvas::band(m.w, 1, 0..1, 0..m.w, t.pal.bg);
    let mut x = bar.x + m.dp(14.0);
    let mut pinyin_w = 0.0;
    if s.chinese && !s.pinyin.buffer.is_empty() {
        let shown = s.pinyin.display_buffer();
        let room = (chip.x - m.dp(8.0) - x).max(0.0);
        let w = probe.text_width(&f.heading, &shown, m.sub_px).min(room);
        if w > 0.0 {
            pinyin_w = w;
            x += w + m.dp(12.0);
        }
    }
    let widths: Vec<f32> = if s.chinese && !s.pinyin.buffer.is_empty() {
        s.pinyin
            .candidate_list()
            .iter()
            .map(|word| probe.text_width(&f.body, &word.text, m.sub_px) + m.dp(22.0))
            .collect()
    } else {
        Vec::new()
    };
    let gap = m.dp(6.0);
    let total = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
    let viewport = Rect::new(x, bar.y, (chip.x - x).max(0.0), bar.h);
    let scroll_max = (total - viewport.w).max(0.0).floor() as i32;
    PinyinBarLayout { bar, chip, pinyin_w, viewport, widths, scroll_max }
}

fn keyboard_hits(c: &mut Canvas, t: &Theme, f: &Fonts, s: &State, enter: &str, out: &mut Vec<Hit>) -> f32 {
    let top = t.m.h as f32 - widgets::keyboard_height(t);
    // The pinyin typed, offered above the keyboard, with the switch between
    // Chinese and the letters beside it. Every field takes either.
    let m = &t.m;
    let layout = pinyin_bar_layout(t, f, s);
    let (bar, chip) = (layout.bar, layout.chip);
    c.fill_round_rect(bar.x, bar.y, bar.w, bar.h, bar.h / 2.0, t.pal.card);
    c.text_center(&f.value, if s.chinese { "中" } else { "EN" }, chip.centre().0, chip.centre().1, m.sub_px, t.pal.text);
    out.push(Hit { rect: chip, action: Action::ImeToggle });
    // The pinyin itself is shown first, split into its syllables: letters
    // that have not made a whole syllable yet still stay visible.
    if s.chinese && !s.pinyin.buffer.is_empty() && layout.pinyin_w > 0.0 {
        c.text_vc(
            &f.heading,
            &s.pinyin.display_buffer(),
            bar.x + m.dp(14.0),
            bar.y + bar.h / 2.0,
            m.sub_px,
            t.pal.accent,
            Some(layout.pinyin_w),
        );
    }
    if !layout.widths.is_empty() && layout.viewport.w >= 1.0 {
        let candidates = s.pinyin.candidate_list();
        let vw = layout.viewport.w.round() as u32;
        let vh = (bar.h.round() as u32).max(1);
        let mut view = Canvas::new(vw, vh);
        let scroll = s.pinyin.scroll.clamp(0, layout.scroll_max) as f32;
        let gap = m.dp(6.0);
        let mut x = 0.0;
        for (k, wide) in layout.widths.iter().enumerate() {
            let left = x - scroll;
            if left + wide > 0.0 && left < layout.viewport.w {
                if let Some(word) = candidates.get(k) {
                    view.text_center(&f.body, &word.text, left + wide / 2.0, bar.h / 2.0, m.sub_px, t.pal.text);
                }
                let x0 = left.max(0.0);
                let x1 = (left + wide).min(layout.viewport.w);
                if x1 > x0 {
                    out.push(Hit {
                        rect: Rect::new(layout.viewport.x + x0, bar.y, x1 - x0, bar.h),
                        action: Action::ImePick(k),
                    });
                }
            }
            x += wide + gap;
        }
        c.lay(&view, layout.viewport.x.round() as i32, bar.y.round() as i32, 1.0);
    }
    let keys = widgets::keyboard(c, t, f, s.lang, top, s.layer, s.key_held(), enter);
    out.extend(keys.into_iter().map(|(rect, cap)| Hit { rect, action: Action::Type(cap) }));
    top
}

/// Finding a feature or partition: the field where the title would be, the
/// button that leaves the search beside it, what it finds, and the
/// keyboard.
pub fn search(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = page(cx);
    let mut out = Vec::new();
    let (at, cancel) = widgets::search_layout(t);
    let typed = typing_text(s, &s.search, true);
    let hint = match s.search_scope {
        SearchScope::Features => l.pick(texts::search::HINT),
        SearchScope::Apps => l.among("搜索应用", "搜尋應用程式", "Search apps"),
        SearchScope::Files => l.among("搜索当前文件夹", "搜尋目前資料夾", "Search this folder"),
    };
    let field = widgets::search_field(&mut c, t, f, at.x, at.w, at.y + at.h / 2.0, &typed, hint);
    widgets::cancel_button(&mut c, t, cancel);
    out.push(Hit { rect: cancel, action: Action::CloseSearch });
    let top = field.field.y + field.field.h + m.dp(12.0);
    let kb_top = m.h as f32 - widgets::keyboard_height(t);
    if s.search.trim().is_empty() {
        let how = match s.search_scope {
            SearchScope::Features => l.pick(texts::search::HOW),
            SearchScope::Apps => l.among(
                "输入应用名称或包名筛选，例如输入 chrome 可找到 Chrome。",
                "輸入應用程式名稱或套件名稱篩選，例如輸入 chrome 可找到 Chrome。",
                "Type an app's name or package, such as chrome to find Chrome.",
            ),
            SearchScope::Files => l.among(
                "输入文件名或其中的一部分，在当前文件夹中查找。",
                "輸入檔名或其中的一部分，在目前資料夾中尋找。",
                "Type a file name or part of one to find it in the folder shown.",
            ),
        };
        widgets::footnote(&mut c, t, f, top, how);
    } else {
        match s.search_scope {
            SearchScope::Features => {
                let found = search::find_on(&s.search, l, |screen| s.offers(screen));
                if found.is_empty() {
                    let none = texts::search::none(l, s.search.trim());
                    widgets::list(&mut c, t, f, top, &[Row::new(&none).trail(Trail::None)]);
                } else {
                    let rows: Vec<Row> = found.iter().map(|e| Row::new(l.pick(e.title)).subtitle(l.pick(e.place))).collect();
                    let list = widgets::list(&mut c, t, f, top, &rows);
                    // The keyboard covers what does not fit above it.
                    let shown = list.rows.iter().zip(&found).filter(|(r, _)| r.y + r.h <= kb_top);
                    out.extend(shown.map(|(&rect, e)| Hit { rect, action: Action::Open(e.screen) }));
                }
            }
            SearchScope::Apps => {
                let query = s.search.trim().to_lowercase();
                let mut rows = Vec::new();
                let mut acts = Vec::new();
                if let Some(Ok(list)) = &s.data_apps {
                    for (k, app) in list.iter().enumerate() {
                        if app.label.to_lowercase().contains(&query) || app.package.to_lowercase().contains(&query) {
                            rows.push(app_row(app, PURPLE));
                            acts.push(Action::OpenDataApp(k));
                        }
                    }
                }
                if rows.is_empty() {
                    let none = texts::search::none(l, s.search.trim());
                    widgets::list(&mut c, t, f, top, &[Row::new(&none).trail(Trail::None)]);
                } else {
                    let list = widgets::list(&mut c, t, f, top, &rows);
                    let shown = list.rows.iter().zip(&acts).filter(|(r, _)| r.y + r.h <= kb_top);
                    out.extend(shown.map(|(&rect, &action)| Hit { rect, action }));
                }
            }
            SearchScope::Files => {
                let query = s.search.trim().to_lowercase();
                let mut found: Vec<(usize, String, String)> = Vec::new();
                let folder = s.search_folder.as_ref().unwrap_or(&s.files);
                if let Ok(entries) = &folder.entries {
                    for (at, &k) in crate::files::order(s, entries).iter().enumerate() {
                        let entry = &entries[k];
                        if entry.name.to_lowercase().contains(&query) {
                            found.push((at, entry.name.clone(), fmt::file_line(l, entry, folder.listed, &s.zone())));
                        }
                    }
                }
                if found.is_empty() {
                    let none = texts::search::none(l, s.search.trim());
                    widgets::list(&mut c, t, f, top, &[Row::new(&none).trail(Trail::None)]);
                } else {
                    let rows: Vec<Row> = found.iter().map(|(_, name, sub)| Row::new(name).subtitle(sub)).collect();
                    let acts: Vec<Action> = found.iter().map(|(at, _, _)| Action::OpenFoundEntry(*at)).collect();
                    let list = widgets::list(&mut c, t, f, top, &rows);
                    let shown = list.rows.iter().zip(&acts).filter(|(r, _)| r.y + r.h <= kb_top);
                    out.extend(shown.map(|(&rect, &action)| Hit { rect, action }));
                }
            }
        }
    }
    let find = l.pick(texts::search::SEARCH);
    keyboard_hits(&mut c, t, f, s, find, &mut out);
    if let Some(rect) = field.clear {
        out.push(Hit { rect, action: Action::ClearSearch });
    }
    Frame { back: false, header: false, caret: Some(field.caret), text_field: Some(field.field), ..Frame::new(t, c, out, find, 0.0) }
}

/// Backing up: what to take, where it goes, and how.
pub fn backup(cx: &Ctx) -> Frame {
    let (t, f, s, i, l) = (cx.t, cx.f, cx.state, cx.info, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::backup::CONTENTS));
    let system = fmt::snapshot_backup_note(l, &i.snapshot).unwrap_or(l.pick(texts::backup::SYSTEM_HOLDS));
    let (data, media) = match s.data == Data::Open {
        true => (texts::backup::DATA_HOLDS, texts::backup::MEDIA_HOLDS),
        false => (texts::backup::DATA_HOLDS_LOCKED, texts::backup::MEDIA_HOLDS_LOCKED),
    };
    let boot = l.pick(texts::backup::BOOT_HOLDS);
    let modem = l.pick(texts::backup::MODEM_HOLDS);
    let subs = [boot, system, l.pick(data), l.pick(media), modem];
    let rows: Vec<Row> = BACKUP_PARTS
        .iter()
        .zip(subs)
        .enumerate()
        .map(|(k, (name, sub))| Row::new(l.pick(*name)).subtitle(sub).trail(Trail::Check(s.backup[k])))
        .collect();
    let parts = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(&parts.rows, &[0, 1, 2, 3, 4].map(Action::BackupPart)));
    let y = widgets::section(&mut c, t, f, parts.bottom, l.pick(texts::backup::SAVE_TO));
    let storage = match (s.data.storage_open(), i.storage.as_ref().and_then(|s| s.free).map(fmt::gb)) {
        (true, Some(free)) => texts::backup::free(l, free),
        (true, None) => l.pick(texts::backup::FREE_UNKNOWN).to_string(),
        (false, _) if s.data == Data::Erased => l.pick(texts::data::ERASED).to_string(),
        (false, _) => l.pick(texts::decrypt::NEEDED).to_string(),
    };
    let usb = l.pick(match &s.usb_drive {
        Some(UsbDrive::Shown) => texts::backup::CONNECTED,
        Some(UsbDrive::Unreadable(_)) => texts::usb_drive::UNREADABLE,
        None => texts::usb_drive::WANTED,
    });
    let places = widgets::list(&mut c, t, f, y, &[
        Row::new(place_name(l, Place::Storage)).subtitle(&storage).trail(Trail::Check(s.backup_to == Place::Storage)),
        Row::new(place_name(l, Place::UsbDrive)).subtitle(usb).trail(Trail::Check(s.backup_to == Place::UsbDrive)),
    ]);
    out.extend(hits(&places.rows, &[Action::BackupTo(Place::Storage), Action::BackupTo(Place::UsbDrive)]));
    let y = widgets::section(&mut c, t, f, places.bottom, l.pick(texts::common::OPTIONS));
    let options = widgets::list(&mut c, t, f, y, &[
        Row::new(l.pick(texts::backup::COMPRESS)).subtitle(l.pick(texts::backup::COMPRESS_NOTE)).trail(Trail::Switch(s.compress)),
        Row::new(l.pick(texts::backup::VERIFY)).subtitle(l.pick(texts::backup::VERIFY_NOTE)).trail(Trail::Switch(s.verify)),
    ]);
    out.extend(hits(&options.rows, &[Action::Toggle(Switch::Compress), Action::Toggle(Switch::Verify)]));
    let y = widgets::footnote(&mut c, t, f, options.bottom, l.pick(texts::backup::NOTE));
    let (label, danger) = confirm_label(Confirm::Backup, cx.state);
    let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
    out.push(Hit { rect: track, action: Action::Confirm(Confirm::Backup) });
    Frame::new(t, fit(c, t, track.y + track.h), out, l.pick(texts::page::BACKUP), top)
}

/// The backups found, newest first, to restore one; those that cannot be
/// read are listed after them, to be deleted.
pub fn restore(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::restore::BACKUPS));
    let bottom = if s.backups.is_empty() {
        widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::restore::NONE)).trail(Trail::None)]).bottom
    } else {
        let lines: Vec<(String, String)> = s
            .backups
            .iter()
            .map(|b| match &b.held {
                Ok(h) => (fmt::datetime(l, h.made, s.zone()), format!("{} · {} · {}", fmt::parts(l, &h.parts), fmt::bytes(h.size), place_name(l, b.place))),
                Err(_) => (b.name.clone(), format!("{} · {}", l.pick(texts::common::UNREADABLE), place_name(l, b.place))),
            })
            .collect();
        let rows: Vec<Row> = lines.iter().map(|(title, sub)| Row::new(title).subtitle(sub)).collect();
        let list = widgets::list(&mut c, t, f, y, &rows);
        out.extend(list.rows.iter().enumerate().map(|(k, &rect)| Hit { rect, action: Action::OpenBackup(k) }));
        list.bottom
    };
    let bottom = widgets::footnote(&mut c, t, f, bottom, l.pick(texts::restore::NOTE));
    Frame::new(t, fit(c, t, bottom), out, l.pick(texts::page::RESTORE), top)
}

/// One backup: when and where it was made, and which of its parts to
/// restore. One made on another phone is not restored here, and one that
/// cannot be read can only be deleted.
pub fn restore_backup(cx: &Ctx) -> Frame {
    let (t, f, s, i, l) = (cx.t, cx.f, cx.state, cx.info, cx.state.lang);
    let (entry, chosen) = s.restore.as_ref().expect("the restore page shows a backup");
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let location = l.pick(texts::common::LOCATION);
    let y = match &entry.held {
        Err(why) => {
            let facts = [(l.pick(texts::restore::FOLDER), entry.name.clone()), (location, place_name(l, entry.place).to_string())];
            let y = widgets::info_card(&mut c, t, f, top, &facts);
            widgets::footnote(&mut c, t, f, y, &texts::restore::unreadable(l, why))
        }
        Ok(held) => {
            let mut facts = vec![
                (l.pick(texts::restore::MADE), fmt::datetime(l, held.made, s.zone())),
                (l.pick(texts::common::SIZE), fmt::bytes(held.size)),
                (location, place_name(l, entry.place).to_string()),
            ];
            if let Some(system) = &held.system {
                facts.push((l.pick(texts::restore::SYSTEM_VERSION), system.clone()));
            }
            if let Some(slot) = held.slot {
                facts.push((l.pick(texts::slot::TITLE), slot.letter().to_string()));
            }
            let y = widgets::info_card(&mut c, t, f, top, &facts);
            if held.device != i.codename {
                widgets::footnote(&mut c, t, f, y, &texts::backup::refused::other_phone(l, &held.device))
            } else {
                let y = widgets::section(&mut c, t, f, y, l.pick(texts::restore::CONTENTS));
                let kept: Vec<usize> = (0..BACKUP_PARTS.len()).filter(|&k| held.parts[k]).collect();
                let rows: Vec<Row> = kept.iter().map(|&k| Row::new(l.pick(BACKUP_PARTS[k])).trail(Trail::Check(chosen[k]))).collect();
                let list = widgets::list(&mut c, t, f, y, &rows);
                out.extend(list.rows.iter().zip(&kept).map(|(&rect, &k)| Hit { rect, action: Action::RestorePart(k) }));
                let mut y = list.bottom;
                if !held.left_out.is_empty() {
                    y = widgets::section(&mut c, t, f, y, l.among("未进备份的文件", "未進備份的檔案", "Files left out"));
                    let reasons: Vec<String> = held
                        .left_out
                        .iter()
                        .take(6)
                        .map(|left| match &left.why {
                            LeftOutWhy::NoKey => l.among("无密钥", "無密鑰", "No key").to_string(),
                            LeftOutWhy::Changed => l.among("备份时变了", "備份時變了", "Changed meanwhile").to_string(),
                            LeftOutWhy::Failed(said) => said.clone(),
                        })
                        .collect();
                    let rows: Vec<Row> = held
                        .left_out
                        .iter()
                        .take(6)
                        .zip(&reasons)
                        .map(|(left, why)| Row::new(&left.path).subtitle(why).trail(Trail::None))
                        .collect();
                    let list = widgets::list(&mut c, t, f, y, &rows);
                    y = list.bottom;
                    if held.left_out.len() > 6 {
                        y = widgets::footnote(&mut c, t, f, y, &format!("…还有 {} 个", held.left_out.len() - 6));
                    }
                }
                let mut y = widgets::footnote(&mut c, t, f, y, l.pick(texts::restore::OVERWRITES));
                if chosen[DATA_PART] {
                    y = widgets::footnote(&mut c, t, f, y, l.pick(texts::restore::DATA_NOTE));
                }
                if chosen[MEDIA_PART] {
                    y = widgets::footnote(&mut c, t, f, y, l.pick(texts::restore::MEDIA_NOTE));
                }
                // The boot partitions' vbmeta checks the system's: one of
                // another version without the other may not start.
                if let (Some(was), Some(now)) = (&held.system, &i.os_version)
                    && was != now
                    && chosen[0] != chosen[1]
                {
                    y = widgets::footnote(&mut c, t, f, y, &texts::restore::other_version(l, was, now));
                }
                let (label, danger) = confirm_label(Confirm::Restore, cx.state);
                let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
                out.push(Hit { rect: track, action: Action::Confirm(Confirm::Restore) });
                track.y + track.h
            }
        }
    };
    let delete = widgets::list(&mut c, t, f, y + t.m.dp(28.0), &[Row::new(l.pick(texts::restore::DELETE)).tint(t.pal.danger).trail(Trail::None)]);
    out.extend(hits(&delete.rows, &[Action::AskDelete]));
    let mut bottom = delete.bottom;
    if s.asking_delete {
        let y = widgets::footnote(&mut c, t, f, delete.bottom, l.pick(texts::restore::ASK_DELETE));
        let (label, danger) = confirm_label(Confirm::DeleteBackup, cx.state);
        let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
        out.push(Hit { rect: track, action: Action::Confirm(Confirm::DeleteBackup) });
        bottom = track.y + track.h;
    }
    Frame::new(t, fit(c, t, bottom), out, l.pick(texts::restore::TITLE), top)
}

/// The share of its pass the part under way has done.
fn part_share(a: &BackupAt) -> f32 {
    if a.of == 0 {
        1.0
    } else {
        share(a.done, a.of).min(1.0)
    }
}

/// How far backing up or restoring has come over all, 0 to 1, and the
/// bytes of the parts the pass under way has gone through, the part under
/// way by its share. Each part counts by its bytes in each pass: a restore
/// checks all its parts first, and a backup checks them last.
fn job_progress(job: &BackupJob, a: &BackupAt) -> (f32, u64) {
    let total: u64 = job.plan.iter().map(|(_, n)| n).sum();
    let before: u64 = job.plan[..a.item].iter().map(|(_, n)| n).sum();
    let passed = before as f64 + f64::from(part_share(a)) * job.plan[a.item].1 as f64;
    let second = job.checks && a.checking != job.restore;
    let passes = if job.checks { 2.0 } else { 1.0 };
    let over = (if second { total as f64 } else { 0.0 } + passed) / (passes * total.max(1) as f64);
    (over as f32, passed as u64)
}

/// What a backup or a restore does to a part as it goes through them:
/// takes it, puts it back, or checks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pass {
    BackUp,
    Restore,
    Verify,
}

impl Pass {
    /// The pass that writes: a restore's, or a backup's.
    fn writing(restore: bool) -> Pass {
        if restore { Pass::Restore } else { Pass::BackUp }
    }

    /// The pass a job is on at `a`.
    fn at(job: &BackupJob, a: &BackupAt) -> Pass {
        if a.checking { Pass::Verify } else { Pass::writing(job.restore) }
    }

    /// Under way: 正在备份, Backing up.
    fn doing(self) -> Text {
        match self {
            Pass::BackUp => texts::backup::job::BACKING_UP,
            Pass::Restore => texts::backup::job::RESTORING,
            Pass::Verify => texts::backup::job::VERIFYING,
        }
    }

    /// Done to a part: 已备份, Backed up.
    fn done(self) -> Text {
        match self {
            Pass::BackUp => texts::backup::job::BACKED_UP,
            Pass::Restore => texts::backup::job::RESTORED,
            Pass::Verify => texts::backup::job::VERIFIED,
        }
    }

    /// Under way on the part `name`: 正在备份 boot.
    fn doing_part(self, l: Lang, name: &str) -> String {
        match self {
            Pass::BackUp => texts::backup::job::backing_up_part(l, name),
            Pass::Restore => texts::backup::job::restoring_part(l, name),
            Pass::Verify => texts::backup::job::verifying_part(l, name),
        }
    }

    /// Under way on a part, `p` hundredths of it done: 正在备份 37%.
    fn doing_share(self, l: Lang, p: u32) -> String {
        match self {
            Pass::BackUp => texts::backup::job::backing_up_share(l, p),
            Pass::Restore => texts::backup::job::restoring_share(l, p),
            Pass::Verify => texts::backup::job::verifying_share(l, p),
        }
    }

    /// How much of the whole is done: 已备份 1.2GB，共 5.0GB.
    fn done_of(self, l: Lang, passed: &str, total: &str) -> String {
        match self {
            Pass::BackUp => texts::backup::job::backed_up_of(l, passed, total),
            Pass::Restore => texts::backup::job::restored_of(l, passed, total),
            Pass::Verify => texts::backup::job::verified_of(l, passed, total),
        }
    }
}

/// Where part `k` of a backup or restore stands, as its row says it.
fn part_state(l: Lang, job: &BackupJob, k: usize) -> String {
    use std::cmp::Ordering;
    use texts::backup::job as said;
    let wrote = Pass::writing(job.restore).done();
    let ended = job.outcome.is_some();
    let a = match (&job.outcome, job.at) {
        (Some(BackupEnd::Saved(_)), _) => return l.pick(if job.checks { said::VERIFIED } else { wrote }).to_string(),
        (Some(BackupEnd::Restored { .. }), _) => return l.pick(wrote).to_string(),
        (_, None) => return l.pick(if ended { said::NOT_STARTED } else { texts::common::WAITING }).to_string(),
        (_, Some(a)) => a,
    };
    let state = match k.cmp(&a.item) {
        Ordering::Less if a.checking => said::VERIFIED,
        Ordering::Less => wrote,
        Ordering::Equal if ended => texts::common::UNFINISHED,
        Ordering::Equal => return Pass::at(job, &a).doing_share(l, percent(part_share(&a))),
        // Ahead of the pass under way: a backup checks its parts once all
        // are written, and a restore writes them once all are checked.
        Ordering::Greater => match (a.checking, job.restore, ended) {
            (true, false, false) => wrote,
            (true, false, true) => said::NOT_VERIFIED,
            (false, false, false) | (true, true, false) => texts::common::WAITING,
            (false, false, true) => said::NOT_BACKED_UP,
            (false, true, false) => said::VERIFIED,
            (_, true, true) => said::NOT_RESTORED,
        },
    };
    l.pick(state).to_string()
}

/// Backing up or restoring: how far it has come over all, each part and
/// where it stands, and a way to stop while stopping breaks nothing. Once
/// it has ended, how, and where to go.
/// Names and notes a backup: its user's words are kept in its manifest.
pub fn backup_name(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = m.content_top;
    let Some(naming) = s.naming.as_ref() else {
        return Frame::new(t, c, out, l.among("命名备份", "命名備份", "Name the backup"), top);
    };
    let y = widgets::section_first(&mut c, t, f, top, l.among("名称", "名稱", "Name"));
    let name = widgets::text_field_line(&mut c, t, f, y, &naming.name);
    out.push(Hit { rect: name.text, action: Action::TypeIntoBackup(BackupField::Name) });
    let y = widgets::section(&mut c, t, f, name.bottom, l.among("备注", "備註", "Note"));
    let note = widgets::text_field_line(&mut c, t, f, y, &naming.note);
    out.push(Hit { rect: note.text, action: Action::TypeIntoBackup(BackupField::Note) });
    let caret = if naming.field == BackupField::Name { name.caret } else { note.caret };
    widgets::footnote(&mut c, t, f, note.bottom, l.among("名字和备注只保存在备份里，文件夹名不变。", "名字和備註只儲存在備份裡，資料夾名不變。", "The name and note are kept in the backup; its folder keeps its name."));
    keyboard_hits(&mut c, t, f, s, l.among("保存", "儲存", "Save"), &mut out);
    Frame { caret: s.typing.then_some(caret), text_field: Some(name.text), ..Frame::new(t, c, out, l.among("命名备份", "命名備份", "Name the backup"), top) }
}

pub fn backup_job(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let job = s.backup_job.as_ref().expect("the backup page shows work");
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    use texts::backup::job as said;
    let icon = if job.restore { Icon::Restore } else { Icon::Backup };
    let writing = job.at.is_some_and(|a| !a.checking);
    let mut y = match &job.outcome {
        None => {
            let (title, detail, done) = match job.at {
                Some(a) => {
                    let (over, passed) = job_progress(job, &a);
                    let total = fmt::bytes(job.plan.iter().map(|(_, n)| n).sum());
                    let pass = Pass::at(job, &a);
                    (pass.doing_part(l, &job.plan[a.item].0), pass.done_of(l, &fmt::bytes(passed), &total), over)
                }
                None if job.restore => (l.pick(said::READING).to_string(), l.pick(said::CHECKING).to_string(), 0.0),
                None => (l.pick(texts::installing::GETTING_READY).to_string(), l.pick(said::SIZING).to_string(), 0.0),
            };
            widgets::progress_card(&mut c, t, f, top, &title, &detail, Some(done))
        }
        Some(end) => {
            let gone = l.pick(if job.restore { texts::installed::NOTHING_WRITTEN } else { said::NOTHING_SAVED });
            let failed = l.pick(if job.restore { said::RESTORE_FAILED } else { said::BACKUP_FAILED });
            let (title, color, detail) = match end {
                BackupEnd::Saved(name) => {
                    let saved = match job.place {
                        Place::Storage => said::saved_to_storage(l, name),
                        Place::UsbDrive => said::saved_to_usb_drive(l, name),
                    };
                    (l.pick(said::BACKUP_COMPLETE), GREEN, saved)
                }
                BackupEnd::Restored { .. } => (l.pick(said::RESTORE_COMPLETE), GREEN, l.pick(said::USES_RESTORED).to_string()),
                BackupEnd::Stopped => (l.pick(texts::common::STOPPED), SLATE, gone.to_string()),
                BackupEnd::Refused(r) => {
                    let title = l.pick(if job.restore { said::CANT_RESTORE } else { said::CANT_BACK_UP });
                    (title, ORANGE, fmt::backup_refusal(l, r, job.restore))
                }
                BackupEnd::Failed(_) if job.restore && writing => (failed, RED, l.pick(said::PARTLY_WRITTEN).to_string()),
                BackupEnd::Failed(_) => (failed, RED, gone.to_string()),
            };
            widgets::list(&mut c, t, f, top, &[standing(title, color, icon, &detail)]).bottom
        }
    };
    match &job.outcome {
        None => {
            let note = match (job.restore, job.at, job.place) {
                (false, _, Place::Storage) => said::BACKUP_KEEP_POWER,
                (false, _, Place::UsbDrive) => said::BACKUP_KEEP_USB_DRIVE,
                (true, Some(a), Place::Storage) if !a.checking => said::RESTORE_KEEP_POWER,
                (true, Some(a), Place::UsbDrive) if !a.checking => said::RESTORE_KEEP_USB_DRIVE,
                (true, _, _) => said::NOTHING_UNTIL_VERIFIED,
            };
            y = widgets::footnote(&mut c, t, f, y, l.pick(note));
            // A restore that has begun writing goes on to its end.
            if !(job.restore && writing) {
                let label = l.pick(if job.stopping { texts::common::STOPPING } else { texts::common::STOP });
                let stop = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(label).trail(Trail::None)]);
                if !job.stopping {
                    out.extend(hits(&stop.rows, &[Action::StopBackup]));
                }
                y = stop.bottom;
            }
        }
        Some(end) => {
            match end {
                BackupEnd::Restored { unmade } if !unmade.is_empty() => {
                    let note = said::users_gone(l, unmade.join(l.pick(texts::list::SEPARATOR)));
                    y = widgets::footnote(&mut c, t, f, y, &note);
                }
                BackupEnd::Failed(why) => y = widgets::footnote(&mut c, t, f, y, why),
                _ => {}
            }
            let (rows, acts): (Vec<Row>, Vec<Action>) = match end {
                BackupEnd::Restored { .. } => (
                    vec![Row::new(l.pick(texts::installed::REBOOT_TO_SYSTEM)).icon(ORANGE, Icon::Power), Row::new(l.pick(texts::common::DONE)).trail(Trail::None)],
                    vec![Action::RebootTo(Target::System), Action::Back],
                ),
                _ => (vec![Row::new(l.pick(texts::common::DONE)).trail(Trail::None)], vec![Action::Back]),
            };
            let next = widgets::list(&mut c, t, f, y + t.m.card_gap, &rows);
            out.extend(hits(&next.rows, &acts));
            y = next.bottom;
        }
    }
    // The parts come after what can be done, which a long list would push
    // off the screen.
    if !job.plan.is_empty() {
        let heading = l.pick(if job.restore { texts::restore::CONTENTS } else { texts::backup::CONTENTS });
        let y0 = widgets::section(&mut c, t, f, y, heading);
        let states: Vec<String> = (0..job.plan.len()).map(|k| part_state(l, job, k)).collect();
        let rows: Vec<Row> = job.plan.iter().zip(&states).map(|((name, _), state)| Row::new(name).trail(Trail::Text(state))).collect();
        y = widgets::list(&mut c, t, f, y0, &rows).bottom;
    }
    let title = l.pick(match (&job.outcome, job.restore) {
        (None, restore) => Pass::writing(restore).doing(),
        (Some(BackupEnd::Saved(_)), _) => said::BACKUP_COMPLETE,
        (Some(BackupEnd::Restored { .. }), _) => said::RESTORE_COMPLETE,
        (Some(_), false) => said::BACKUP_INCOMPLETE,
        (Some(_), true) => said::RESTORE_INCOMPLETE,
    });
    Frame::new(t, fit(c, t, y), out, title, top)
}

/// Tools for the experienced.
pub fn advanced(cx: &Ctx) -> Frame {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    let mut c = page(cx);
    let top = t.m.content_top;
    // Tasks, the transfer, downloading and the browser are in the home
    // page's Tools group already; Advanced keeps the two that are not there.
    let tools = widgets::list(&mut c, t, f, top, &[
        Row::new(l.pick(texts::page::TERMINAL)).icon(SLATE, Icon::Terminal),
        Row::new(l.pick(texts::page::RELABEL)).icon(PURPLE, Icon::Shield),
    ]);
    let out = hits(&tools.rows, &[Action::Open(Screen::Terminal), Action::Open(Screen::Relabel)]);
    Frame::new(t, c, out, l.pick(texts::page::ADVANCED), top)
}

/// The mobile-data page: the two SIM cards, the default data SIM, its
/// switch and what the baseband did.
/// The Bluetooth pairing page: the controller switch, a scan and the
/// devices the scan found. Tapping a device pairs it and, where it takes
/// the connection, connects it.
/// The Bluetooth worker speaks its failures in English; the page says the
/// ones the recovery knows in the language the rest of the page uses.
pub(crate) fn bluetooth_why(l: Lang, why: &str) -> String {
    match why {
        "the headset did not connect" => l.among("耳机未连接", "耳機未連線", "The headset did not connect").to_string(),
        "the headset did not disconnect" => l.among("耳机未断开连接", "耳機未中斷連線", "The headset did not disconnect").to_string(),
        "the headset refused its audio connection" => l
            .among(
                "耳机已连上，但拒绝了音频连接；请断开其它设备，或在耳机上重置旧配对后重试",
                "耳機已連上，但拒絕了音訊連線；請中斷其他裝置，或在耳機上重設舊配對後重試",
                "The headset is connected but refused its audio profile; disconnect other devices or reset its pairing and try again",
            )
            .to_string(),
        _ => why.to_string(),
    }
}

pub fn bluetooth(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = page(cx);
    let m = &t.m;
    let top = m.content_top;
    let title = l.among("蓝牙", "藍牙", "Bluetooth");
    let mut out = Vec::new();

    let power = widgets::list(&mut c, t, f, top, &[
        Row::new(l.among("蓝牙开关", "藍牙開關", "Bluetooth switch")).icon(BLUE, Icon::Bluetooth).trail(Trail::Switch(s.bluetooth_on)),
    ]);
    out.extend(hits(&power.rows, &[Action::Toggle(Switch::Bluetooth)]));
    let mut y = power.bottom + t.m.card_gap;

    if s.bluetooth_busy {
        y = widgets::footnote(&mut c, t, f, y, l.among("正在开启蓝牙…", "正在開啟藍牙…", "Turning Bluetooth on…"));
    }
    if !s.bluetooth_on {
        y = widgets::footnote(&mut c, t, f, y, l.among(
            "开启蓝牙后可以搜索附近设备并配对。",
            "開啟藍牙後可以搜尋附近裝置並配對。",
            "Turn Bluetooth on to look for nearby devices and pair them.",
        ));
        return Frame::new(t, fit(c, t, y), out, title, top);
    }

    if let Some(why) = &s.bluetooth_error {
        y = widgets::footnote(&mut c, t, f, y, &bluetooth_why(l, why));
    }
    let refresh = widgets::list(&mut c, t, f, y, &[
        Row::new(l.among("刷新设备状态", "重新整理裝置狀態", "Refresh device states"))
            .icon(BLUE, Icon::Restore)
            .subtitle(l.among("不重新扫描", "不重新掃描", "Without scanning again")),
    ]);
    out.extend(hits(&refresh.rows, &[Action::BluetoothRefresh]));
    y = refresh.bottom + t.m.card_gap;

    if s.bluetooth_pairing {
        y = widgets::footnote(&mut c, t, f, y, l.among("正在配对…", "正在配對…", "Pairing…"));
    } else if s.bluetooth_scanning {
        y = widgets::footnote(&mut c, t, f, y, l.among("正在搜索附近设备…", "正在搜尋附近裝置…", "Looking for nearby devices…"));
    } else if s.bluetooth_acting {
        y = widgets::footnote(&mut c, t, f, y, l.among("正在处理蓝牙设备…", "正在處理藍牙裝置…", "Working on the Bluetooth device…"));
    }

    if !s.bluetooth_connected.is_empty() {
        y = widgets::section(&mut c, t, f, y, l.among("当前连接", "目前連線", "Connected now"));
        let rows: Vec<Row> = s.bluetooth_connected.iter().map(|d| bluetooth_device_row(d, l, t.pal.accent)).collect();
        let actions: Vec<Action> = s
            .bluetooth_connected
            .iter()
            .map(|d| Action::BluetoothTap(s.bluetooth_devices.iter().position(|known| known.address == d.address).unwrap_or(usize::MAX)))
            .collect();
        let list = widgets::list(&mut c, t, f, y, &rows);
        out.extend(hits(&list.rows, &actions));
        y = list.bottom;
    }

    if s.bluetooth_audio
        && let Some(volume) = s.bluetooth_volume
    {
        y = widgets::section(&mut c, t, f, y, l.among("音频", "音訊", "Audio"));
        let mute = Row::new(l.among("静音", "靜音", "Mute"))
            .icon(BLUE, Icon::BluetoothBattery(9))
            .trail(Trail::Switch(s.bluetooth_muted));
        let card = widgets::slider_card(
            &mut c,
            t,
            f,
            y,
            Caption::Volume,
            l.among("音量", "音量", "Volume"),
            volume,
            Some(mute),
        );
        out.push(Hit { rect: card.track, action: Action::Slider(Slider::BluetoothVolume) });
        if let Some(rect) = card.below {
            out.push(Hit { rect, action: Action::BluetoothMute });
        }
        y = card.bottom + t.m.card_gap;
    }

    if let Some(status) = &s.bluetooth_media {
        y = widgets::section(&mut c, t, f, y, l.among("媒体控制", "媒體控制", "Media controls"));
        let playing = status == "playing";
        let state = match status.as_str() {
            "playing" => l.among("播放中", "播放中", "Playing"),
            "paused" => l.among("已暂停", "已暫停", "Paused"),
            "stopped" => l.among("已停止", "已停止", "Stopped"),
            other => other,
        };
        y = widgets::footnote(&mut c, t, f, y, state);
        let rows = [
            Row::new(if playing { l.among("暂停", "暫停", "Pause") } else { l.among("播放", "播放", "Play") })
                .icon(BLUE, Icon::Bluetooth),
            Row::new(l.among("上一首", "上一首", "Previous")).icon(BLUE, Icon::Bluetooth),
            Row::new(l.among("下一首", "下一首", "Next")).icon(BLUE, Icon::Bluetooth),
        ];
        let acts = [
            Action::BluetoothMedia(if playing { BluetoothMediaAction::Pause } else { BluetoothMediaAction::Play }),
            Action::BluetoothMedia(BluetoothMediaAction::Previous),
            Action::BluetoothMedia(BluetoothMediaAction::Next),
        ];
        let list = widgets::list(&mut c, t, f, y, &rows);
        out.extend(hits(&list.rows, &acts));
        y = list.bottom + t.m.card_gap;
    }

    let scan = if s.bluetooth_scanning {
        l.among("扫描中", "掃描中", "Scanning")
    } else {
        l.among("扫描", "掃描", "Scan")
    };
    let (below, rect) = widgets::section_action(&mut c, t, f, y, l.among("附近设备", "附近裝置", "Nearby devices"), scan);
    out.push(Hit { rect, action: Action::BluetoothScan });
    y = below;

    let hint = l.among(
        "点按未配对的设备开始配对；已配对的设备可以打开设备页。若耳机已配对其他手机，请长按耳机进入配对模式后再扫描。",
        "點按未配對的裝置開始配對；已配對的裝置可以開啟裝置頁。若耳機已配對其他手機，請長按耳機進入配對模式後再掃描。",
        "Tap an unpaired device to pair it; a paired device opens its page. If the headset is paired with another phone, enter pairing mode before scanning.",
    );
    let rows = bluetooth_rows(t, f, s, y, hint);
    Frame { rows: Some(rows), ..Frame::new(t, c, out, title, top) }
}

/// The device rows and the hint under them, laid out for the virtual list
/// the pairing page scrolls. `y` is where the section ends. The hint is the
/// last row; its action falls past the devices, so touching it does nothing.
fn bluetooth_rows(t: &Theme, f: &Fonts, s: &State, y: f32, hint: &str) -> Rows {
    let l = s.lang;
    let mut probe = Canvas::band(t.m.w, 1, 0..1, 0..t.m.w, t.pal.bg);
    let mut edges = Vec::with_capacity(s.bluetooth_devices.len() + 2);
    // The virtual list carries every row in a canvas of its own. Its edges
    // must be whole pixels or accumulating fractions can leave a one-pixel
    // page-coloured seam between two card rows.
    edges.push(y.round());
    if s.bluetooth_devices.is_empty() {
        let row = Row::new(l.among("没有发现设备", "沒有發現裝置", "No devices found")).trail(Trail::None);
        let height = widgets::row_height(&probe, t, f, &row);
        edges.push((edges.last().copied().unwrap_or(y) + height).round());
    } else {
        for d in &s.bluetooth_devices {
            let row = bluetooth_device_row(d, l, t.pal.accent);
            let height = widgets::row_height(&probe, t, f, &row);
            edges.push((edges.last().copied().unwrap_or(y) + height).round());
        }
    }
    let bottom = widgets::footnote(&mut probe, t, f, 0.0, hint).ceil();
    edges.push((edges.last().copied().unwrap_or(y) + bottom).round());
    Rows { edges, action: Some(Action::BluetoothTap), cols: None, cells: None }
}

/// One device on the pairing page: its name, its address, and the action
/// of pairing it.
fn bluetooth_device_row<'a>(device: &'a crate::app::BluetoothDevice, l: Lang, accent: Rgba) -> Row<'a> {
    let name = if device.name.trim().is_empty() { device.address.as_str() } else { device.name.as_str() };
    let row = Row::new(name).icon(accent, Icon::Bluetooth).subtitle(&device.address).trail(Trail::Arrow);
    match bluetooth_tag(l, device) {
        Some(tag) => row.tag(tag),
        None => row,
    }
}

/// One Bluetooth device's page: its address and states, the connect or
/// disconnect action, rename, and the slide that forgets it.
pub fn bluetooth_device(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let top = t.m.content_top;
    let title = l.among("蓝牙设备", "藍牙裝置", "Bluetooth device");
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let Some(device) = s.bluetooth_selected.as_deref().and_then(|address| {
        s.bluetooth_devices.iter().find(|d| d.address == address).or_else(|| s.bluetooth_connected.iter().find(|d| d.address == address))
    }).cloned() else {
        let y = widgets::footnote(&mut c, t, f, top, l.among("这个设备已不在列表里。", "這個裝置已不在清單裡。", "This device is no longer in the list."));
        return Frame::new(t, fit(c, t, y), out, title, top);
    };
    let name = if device.name.trim().is_empty() { device.address.as_str() } else { device.name.as_str() };
    let status = bluetooth_status(l, &device);
    let facts = vec![
        Row::new(l.among("地址", "位址", "Address")).subtitle(&device.address).trail(Trail::None),
        Row::new(l.among("状态", "狀態", "State")).subtitle(&status).trail(Trail::None),
    ];
    let list = widgets::list(&mut c, t, f, top, &facts);
    let mut y = list.bottom + t.m.card_gap;
    let connect = if device.connected {
        Row::new(l.among("断开连接", "中斷連線", "Disconnect")).icon(BLUE, Icon::Bluetooth)
    } else {
        Row::new(l.among("连接", "連線", "Connect")).icon(BLUE, Icon::Bluetooth)
    };
    let actions = vec![
        connect,
        Row::new(l.among("重命名", "重新命名", "Rename")).icon(BLUE, Icon::Bluetooth),
    ];
    let actions_hits = vec![
        if device.connected { Action::BluetoothDisconnect } else { Action::BluetoothConnect },
        Action::BluetoothRename,
    ];
    let list = widgets::list(&mut c, t, f, y, &actions);
    out.extend(hits(&list.rows, &actions_hits));
    y = list.bottom;
    if s.bluetooth_acting {
        y = widgets::footnote(&mut c, t, f, y, l.among("正在处理蓝牙设备…", "正在處理藍牙裝置…", "Working on the Bluetooth device…"));
    }
    if let Some(why) = &s.bluetooth_error {
        y = widgets::footnote(&mut c, t, f, y, &bluetooth_why(l, why));
    }
    let (label, danger) = confirm_label(Confirm::BluetoothForget, s);
    let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
    out.push(Hit { rect: track, action: Action::Confirm(Confirm::BluetoothForget) });
    Frame::new(t, fit(c, t, track.y + track.h), out, name.to_string(), top)
}

/// The name of the Bluetooth device whose page is open, typed on the
/// keyboard.
pub fn bluetooth_rename(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let (y, caret) = widgets::text_field(&mut c, t, f, top, &s.new_name);
    widgets::footnote(&mut c, t, f, y, l.among("输入这个蓝牙设备的新名称。", "輸入這個藍牙裝置的新名稱。", "Enter a new name for this Bluetooth device."));
    keyboard_hits(&mut c, t, f, s, l.pick(texts::common::DONE), &mut out);
    Frame {
        caret: Some(caret),
        ..Frame::new(t, c, out, l.among("重命名蓝牙设备", "重新命名藍牙裝置", "Rename Bluetooth device"), top)
    }
}

/// A yes/no question from the BlueZ pairing agent, with the passkey the
/// phone and headset show when there is one.
pub fn bluetooth_prompt(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let Some(prompt) = &s.bluetooth_prompt else {
        let y = widgets::footnote(&mut c, t, f, top, l.among("没有待回答的蓝牙配对请求。", "沒有待回答的藍牙配對請求。", "There is no Bluetooth pairing request waiting."));
        return Frame::new(t, fit(c, t, y), Vec::new(), l.among("蓝牙配对", "藍牙配對", "Bluetooth pairing"), top);
    };
    let device = if s.bluetooth_prompt_name.trim().is_empty() {
        l.among("蓝牙设备", "藍牙裝置", "Bluetooth device").to_string()
    } else {
        s.bluetooth_prompt_name.clone()
    };
    let (title, question, passkey) = match prompt {
        crate::app::BluetoothPrompt::Confirm(passkey) => (
            l.among("确认蓝牙配对", "確認藍牙配對", "Confirm Bluetooth pairing"),
            l.among(
                "请确认这台设备上显示的配对码与上面的配对码一致。",
                "請確認這台裝置上顯示的配對碼與上面的配對碼一致。",
                "Check that the passkey on the device matches the one above.",
            ),
            Some(format!("{passkey:06}")),
        ),
        crate::app::BluetoothPrompt::Authorize => (
            l.among("允许蓝牙配对", "允許藍牙配對", "Allow Bluetooth pairing"),
            l.among("允许这台设备与恢复系统配对吗？", "允許這台裝置與復原系統配對嗎？", "Allow this device to pair with the recovery?"),
            None,
        ),
        _ => (
            l.among("蓝牙配对", "藍牙配對", "Bluetooth pairing"),
            l.among("请回答这个配对请求。", "請回答這個配對請求。", "Answer this pairing request."),
            None,
        ),
    };
    let facts = vec![Row::new(l.among("设备", "裝置", "Device")).subtitle(&device).trail(Trail::None)];
    let list = widgets::list(&mut c, t, f, top, &facts);
    let mut y = list.bottom + t.m.card_gap;
    if let Some(passkey) = passkey {
        let code = widgets::list(&mut c, t, f, y, &[
            Row::new(l.among("配对码", "配對碼", "Passkey")).subtitle(&passkey).trail(Trail::None),
        ]);
        y = code.bottom + t.m.card_gap;
    }
    y = widgets::footnote(&mut c, t, f, y, question);
    let actions = [
        Row::new(l.among("确认", "確認", "Confirm")).icon(BLUE, Icon::Bluetooth),
        Row::new(l.among("拒绝", "拒絕", "Reject")).icon(RED, Icon::Bluetooth),
    ];
    let list = widgets::list(&mut c, t, f, y, &actions);
    let out = hits(&list.rows, &[Action::BluetoothPromptConfirm(true), Action::BluetoothPromptConfirm(false)]);
    Frame::new(t, fit(c, t, list.bottom), out, title, top)
}

/// The PIN or passkey the pairing agent asked for, typed on the keyboard.
pub fn bluetooth_prompt_input(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let (title, hint, label) = match s.bluetooth_prompt {
        Some(crate::app::BluetoothPrompt::Passkey) => (
            l.among("输入配对码", "輸入配對碼", "Enter passkey"),
            l.among("输入设备上显示的 0 到 999999 的数字配对码。", "輸入裝置上顯示的 0 到 999999 的數字配對碼。", "Enter the numeric passkey from 0 to 999999 shown on the device."),
            l.among("配对码", "配對碼", "Passkey"),
        ),
        _ => (
            l.among("输入 PIN", "輸入 PIN", "Enter PIN"),
            l.among("输入配对的 PIN 码。", "輸入配對的 PIN 碼。", "Enter the pairing PIN code."),
            l.among("PIN 码", "PIN 碼", "PIN code"),
        ),
    };
    let y = widgets::section(&mut c, t, f, top, label);
    let (y, caret) = widgets::text_field(&mut c, t, f, y, &s.new_name);
    widgets::footnote(&mut c, t, f, y, hint);
    keyboard_hits(&mut c, t, f, s, l.pick(texts::common::DONE), &mut out);
    Frame {
        caret: Some(caret),
        ..Frame::new(t, c, out, title, top)
    }
}

/// The states of a device in words, for its page.
fn bluetooth_status(l: Lang, device: &crate::app::BluetoothDevice) -> String {
    let mut parts = Vec::new();
    if device.connected {
        parts.push(l.among("已连接", "已連線", "Connected"));
    }
    if device.paired {
        parts.push(l.among("已配对", "已配對", "Paired"));
    }
    if device.trusted {
        parts.push(l.among("已信任", "已信任", "Trusted"));
    }
    if parts.is_empty() {
        parts.push(l.among("未配对", "未配對", "Not paired"));
    }
    parts.join(" · ")
}

/// The states the list puts after a device, when it has any worth showing.
/// They are a tag rather than a separate line so a row stays the height its
/// name and address need.
fn bluetooth_tag(l: Lang, device: &crate::app::BluetoothDevice) -> Option<&'static str> {
    match (device.connected, device.paired, device.trusted) {
        (false, false, false) => None,
        (true, true, true) => Some(l.among("已连接·已配对·已信任", "已連線·已配對·已信任", "Connected·Paired·Trusted")),
        (true, true, false) => Some(l.among("已连接·已配对", "已連線·已配對", "Connected·Paired")),
        (true, false, true) => Some(l.among("已连接·已信任", "已連線·已信任", "Connected·Trusted")),
        (true, false, false) => Some(l.among("已连接", "已連線", "Connected")),
        (false, true, true) => Some(l.among("已配对·已信任", "已配對·已信任", "Paired·Trusted")),
        (false, true, false) => Some(l.among("已配对", "已配對", "Paired")),
        (false, false, true) => Some(l.among("已信任", "已信任", "Trusted")),
    }
}

pub fn cellular(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let m = &t.m;
    let top = m.content_top;
    let sim_on = matches!(s.cellular, Cellular::On(_) | Cellular::Starting | Cellular::Stopping);
    let data_on = s.cellular_data_on;
    let mut out = Vec::new();
    let link = &s.cellular_link;
    let sim_name = |i: usize| -> String {
        let operator = link.operator[i].trim();
        if operator.is_empty() { format!("SIM {}", i + 1) } else { format!("{operator}{}", i + 1) }
    };
    let sim_number = |i: usize| -> String {
        if !s.sim_enabled[i] {
            l.among("已停用", "已停用", "Disabled").to_string()
        } else if !link.present[i] {
            l.among("等待 SIM 状态", "等待 SIM 狀態", "Waiting for SIM state").to_string()
        } else if link.number[i].is_empty() {
            l.among("号码未读取", "號碼未讀取", "Number unavailable").to_string()
        } else {
            link.number[i].clone()
        }
    };

    // Two SIM cards side by side, as the stock mobile-network page shows
    // them: the slot badge, the carrier with its slot number and the number
    // read from the SIM.
    let card_gap = m.dp(12.0);
    let card_w = (m.w as f32 - m.margin * 2.0 - card_gap) / 2.0;
    let card_h = m.dp(124.0);
    for i in 0..2 {
        let x = m.margin + i as f32 * (card_w + card_gap);
        let y = top;
        c.fill_round_rect(x, y, card_w, card_h, m.card_radius, t.pal.card);
        let badge = m.dp(30.0);
        let bx = x + m.dp(18.0);
        let by = y + m.dp(18.0);
        c.fill_round_rect(bx, by, badge, badge, m.dp(8.0), if i == 0 { GREEN } else { BLUE });
        c.text_center(&f.value, &(i + 1).to_string(), bx + badge / 2.0, by + badge / 2.0, m.dp(17.0), Rgba::rgb(255, 255, 255));
        let name = sim_name(i);
        let number = sim_number(i);
        c.text_top(&f.heading, &name, x + m.dp(18.0), y + m.dp(60.0), m.row_title_px, t.pal.text, Some(card_w - m.dp(36.0)));
        c.text_top(&f.body, &number, x + m.dp(18.0), y + m.dp(88.0), m.sub_px, t.pal.subtitle, Some(card_w - m.dp(36.0)));
    }
    let mut y = top + card_h;

    // The stock SIM info page's "启用" is per SIM.  These switches power the
    // two SIM slots independently; the baseband master and mobile data are the
    // two other, separate controls.
    let sim_rows = [
        Row::new(l.among("SIM 1 启用", "SIM 1 啟用", "SIM 1 enabled")).trail(Trail::Switch(s.sim_enabled[0])),
        Row::new(l.among("SIM 2 启用", "SIM 2 啟用", "SIM 2 enabled")).trail(Trail::Switch(s.sim_enabled[1])),
    ];
    let sims = widgets::list(&mut c, t, f, y + m.card_gap, &sim_rows);
    out.extend(hits(&sims.rows, &[Action::CellularSimToggle(1), Action::CellularSimToggle(2)]));
    y = sims.bottom;
    let baseband = widgets::list(&mut c, t, f, y + m.card_gap, &[
        Row::new(l.among("基带启用", "基帶啟用", "Baseband enabled")).trail(Trail::Switch(sim_on)),
    ]);
    out.extend(hits(&baseband.rows, &[Action::CellularToggle]));
    y = baseband.bottom;

    // The reference's default-data row: a choice, not two independent
    // data switches. Tapping it moves the one default data SIM to the other.
    let selected = if s.cellular_data[1] { 1 } else if s.cellular_data[0] { 0 } else { usize::MAX };
    let current = if s.cellular_data_switching {
        // The stock page keeps the new SIM's name off the row while the data
        // path is being switched and shows this state instead.
        l.among("正在切换…", "正在切換…", "Switching…").to_string()
    } else if selected < 2 {
        sim_name(selected)
    } else {
        l.among("未选择", "未選擇", "Not selected").to_string()
    };
    let default = widgets::list(&mut c, t, f, y + m.card_gap, &[
        Row::new(l.among("默认上网", "預設上網", "Default data")).trail(Trail::Choice(&current)),
    ]);
    let data_row = default.rows[0];
    out.extend(hits(&default.rows, &[Action::CellularChooseData]));
    y = default.bottom;

    let switch = widgets::list(&mut c, t, f, y + m.card_gap, &[
        Row::new(l.among("移动数据", "移動數據", "Mobile data")).trail(Trail::Switch(data_on)),
    ]);
    out.extend(hits(&switch.rows, &[Action::CellularDataSwitch]));
    y = switch.bottom;

    let status = if s.cellular_data_switching {
        l.among("正在切换数据…", "正在切換資料…", "Switching data…").to_string()
    } else {
        match &s.cellular {
            Cellular::Off => l.among("基带已关闭。打开后才会启动 modem。", "基帶已關閉。開啟後才會啟動 modem。", "Baseband is off. The modem starts only when it is turned on.").to_string(),
            Cellular::Starting if data_on => l.among("正在启动 modem 和数据连接…", "正在啟動 modem 和資料連線…", "Starting the modem and the data connection…").to_string(),
            Cellular::Starting => l.among("正在启动 modem…", "正在啟動 modem…", "Starting the modem…").to_string(),
            Cellular::On(_report) if !s.sim_enabled[0] && !s.sim_enabled[1] => {
                l.among("两张 SIM 卡都已停用。", "兩張 SIM 卡都已停用。", "Both SIM cards are disabled.").to_string()
            }
            Cellular::On(_report) if s.cellular_link.connected => {
                let link = &s.cellular_link;
                let i = (link.data_sim.saturating_sub(1) as usize).min(1);
                let route = if link.address.is_empty() { String::new() } else { format!(" · {}", link.address) };
                let source = if link.ril { "RIL/DSI" } else { "QMI" };
                l.among(
                    format!("已连接（{source}）：{} {} {}{}", link.technology[i], link.operator[i], route, ""),
                    format!("已連線（{source}）：{} {} {}{}", link.technology[i], link.operator[i], route, ""),
                    format!("Connected ({source}): {} {}{}", link.technology[i], link.operator[i], route),
                )
            }
            Cellular::On(_report) if s.cellular_link.data_on && !s.cellular_link.connected => {
                l.among("数据未连接，信号仍可用。", "資料未連線，訊號仍可用。", "Data is not connected; signal remains.").to_string()
            }
            Cellular::On(_report) if !s.cellular_link.data_on && s.cellular_link.present[0] => {
                l.among("数据已关闭，已启用的 SIM 信号仍显示。", "資料已關閉，已啟用的 SIM 訊號仍顯示。", "Data is off; enabled SIMs keep their signal.").to_string()
            }
            Cellular::On(_report) => String::new(),
            Cellular::Stopping => l.among("正在停止…", "正在停止…", "Stopping…").to_string(),
            Cellular::Failed(why) => l.among(format!("启动失败：{why}"), format!("啟動失敗：{why}"), format!("Could not start: {why}")),
        }
    };
    if !status.is_empty() {
        y = widgets::footnote(&mut c, t, f, y, &status);
    }
    if let Some(ms) = s.cellular_startup_ms {
        let timing = if s.cellular_data_on {
            l.among(
                format!("基带数据用时 {ms} 毫秒（从数据分区打开到数据就绪）。"),
                format!("基帶數據用時 {ms} 毫秒（從資料分割區開啟到資料就緒）。"),
                format!("Cellular data took {ms} ms (data partition open to data ready)."),
            )
        } else {
            l.among(
                format!("基带就绪用时 {ms} 毫秒（从数据分区打开到基带就绪）。"),
                format!("基帶就緒用時 {ms} 毫秒（從資料分割區開啟到基帶就緒）。"),
                format!("Baseband took {ms} ms (data partition open to baseband ready)."),
            )
        };
        y = widgets::footnote(&mut c, t, f, y, &timing);
        if let Some(worker) = s.cellular_worker_ms {
            let total = l.among(
                format!("从 worker 开始共 {worker} 毫秒（含等待数据分区）。"),
                format!("從 worker 開始共 {worker} 毫秒（含等待資料分割區）。"),
                format!("{worker} ms from worker start (including the data partition wait)."),
            );
            y = widgets::footnote(&mut c, t, f, y, &total);
        }
    }
    if !matches!(s.data, Data::Open) {
        y = widgets::footnote(
            &mut c,
            t,
            f,
            y,
            l.among(
                "数据分区尚未打开：modem 仍可测试，但 feature map、MCFG 和基带文件需要 /data。",
                "資料分割區尚未開啟：modem 仍可測試，但 feature map、MCFG 和基帶檔案需要 /data。",
                "The data partition is not open: the modem can still be tested, but the feature map, MCFG and baseband files need /data.",
            ),
        );
    }
    if s.cellular_choosing {
        // The default-data chooser opens over the row, as the stock page's
        // does, with the two SIM badges and the chosen one ticked.
        out.clear();
        out.push(Hit { rect: Rect::new(0.0, 0.0, m.w as f32, m.h as f32), action: Action::CloseChoices });
        let mut names = [sim_name(0), sim_name(1)];
        for i in 0..2 {
            if !s.sim_enabled[i] {
                names[i].push_str(l.among("（已停用）", "（已停用）", " (disabled)"));
            }
        }
        let chosen = if s.cellular_data[0] { Some(0) } else if s.cellular_data[1] { Some(1) } else { None };
        let held = match s.held {
            Some(Action::CellularPickData(1)) => Some(0),
            Some(Action::CellularPickData(2)) => Some(1),
            _ => None,
        };
        let choices = widgets::sim_choices(&mut c, t, f, data_row, &names, chosen, held);
        out.extend(hits(&choices, &[Action::CellularPickData(1), Action::CellularPickData(2)]));
    }
    let title = l.among("移动数据", "移動數據", "Mobile data");
    Frame::new(t, fit(c, t, y), out, title, top)
}

/// The tasks under way, each opening its own page: work begun on a page
/// that was left while it ran is found again here.
pub fn tasks(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let note = l.among(
        "每个任务在自己的页里继续；这一页只是入口。",
        "每個任務在自己的頁裡繼續；這一頁只是入口。",
        "Each task carries on in its own page; this page only leads to them.",
    );
    let mut y = widgets::footnote(&mut c, t, f, top, note);
    let running = crate::app::running_tasks(s);
    let details: Vec<String> = running.iter().map(|task| task_detail(*task, s, l)).collect();
    if running.is_empty() {
        let row = Row::new(l.among("现在没有正在进行的任务", "現在沒有正在進行的任務", "Nothing is under way now")).trail(Trail::None);
        y = widgets::list(&mut c, t, f, y + t.m.card_gap, &[row]).bottom;
    } else {
        let rows: Vec<Row> = running
            .iter()
            .zip(&details)
            .map(|(task, detail)| Row::new(task.title(l)).icon(task_color(*task), task_icon(*task)).subtitle(detail.as_str()).trail(Trail::Arrow))
            .collect();
        let list = widgets::list(&mut c, t, f, y + t.m.card_gap, &rows);
        let opens: Vec<Action> = running.iter().map(|task| Action::Open(task.screen())).collect();
        out.extend(hits(&list.rows, &opens));
        y = list.bottom;
    }
    // How the last install, or the last erasing rescue asked for, ended:
    // kept once its page is left, so it can be read here.
    if let Some((title, detail, color)) = last_install(s, l) {
        let below = widgets::section(&mut c, t, f, y + t.m.card_gap, l.among("上一次", "上一次", "Last time"));
        let row = Row::new(&title).icon(color, Icon::Install).subtitle(&detail).trail(Trail::Arrow);
        let list = widgets::list(&mut c, t, f, below, &[row]);
        out.extend(hits(&list.rows, &[Action::Open(Screen::Installing)]));
        y = list.bottom;
    }
    let title = l.among("任务", "任務", "Tasks");
    let _ = y;
    Frame::new(t, c, out, title, top)
}

/// What a task is doing now, as its row says.
fn task_detail(task: Task, s: &State, l: Lang) -> String {
    match task {
        Task::Install => match &s.install {
            Install::Starting => l.pick(texts::installing::GETTING_READY).into(),
            Install::Opening => l.pick(texts::installing::OPENING_DATA).into(),
            Install::Locked(_) => l.pick(texts::installing::CANT_READ_YET).into(),
            Install::Waiting => l.pick(texts::installing::WAITING).into(),
            Install::Checking { stage: Some(Stage::Signature { done, total }), .. } => texts::installing::read(l, percent(share(*done, *total))),
            Install::Checking { .. } => l.pick(texts::installing::VERIFYING_SIGNATURE).into(),
            Install::Updating { stage, .. } => update_stage(l, stage.as_ref()).0,
            Install::Systeming { stage, .. } => system_stage(l, stage.as_ref()).0,
            Install::Scripting { stage, .. } => script_stage(l, stage.as_ref(), &s.script_output).0.to_string(),
            Install::Flashing { partition, stage } => match stage {
                Some(Stage::Flashing { done, total }) => {
                    format!("{partition} · {}", texts::common::share_done(l, percent(share(*done, *total))))
                }
                Some(Stage::Resizing) => l.among("调整分区大小", "調整分割區大小", "Resizing the partition").to_string(),
                _ => l.among("准备写入分区", "準備寫入分割區", "Getting the partition ready").to_string(),
            },
            Install::Wiping => l.among("清除数据", "清除資料", "Erasing user data").to_string(),
            _ => String::new(),
        },
        Task::Backup | Task::Restore => match s.backup_job.as_ref() {
            Some(job) => match job.at {
                Some(at) => {
                    let (over, _) = job_progress(job, &at);
                    let part = job.plan.get(at.item).map(|(name, _)| name.as_str()).unwrap_or_default();
                    format!("{part} · {}", texts::common::share_done(l, percent(over)))
                }
                None => l.among("准备中", "準備中", "Getting ready").to_string(),
            },
            None => String::new(),
        },
        Task::Partition => match s.part_work.as_ref() {
            Some(work) => {
                let total = work.items.len();
                let done = work
                    .items
                    .iter()
                    .filter(|(_, state)| !matches!(state, ItemState::Waiting | ItemState::Working))
                    .count();
                format!("{} · {done}/{total}", l.among("分区", "分割區", "Partitions"))
            }
            None => String::new(),
        },
        Task::Files => match s.job.as_ref() {
            Some(job) => {
                let what = match &job.task {
                    FileTask::Copy { .. } => l.among("复制", "複製", "Copying"),
                    FileTask::Move { .. } => l.among("移动", "移動", "Moving"),
                    FileTask::Delete { .. } => l.among("删除", "刪除", "Deleting"),
                    FileTask::Compress { .. } => l.among("压缩", "壓縮", "Compressing"),
                };
                match job.progress {
                    Some(((done, of), _)) => format!("{what} · {}", texts::common::share_done(l, percent(share(done, of)))),
                    None => what.to_string(),
                }
            }
            None => String::new(),
        },
        Task::Relabel => match s.relabel.as_ref() {
            Some(job) => format!("{} · {}/{}", l.among("文件", "檔案", "Files"), job.checked, job.total),
            None => String::new(),
        },
        Task::Skyward => match s.skyward_job.as_ref().and_then(|job| Some((job.stage?, job.rate, job.from.as_str()))) {
            Some((SkywardStage::Download(progress), rate, from)) => downloaded(l, progress, rate, from).1,
            Some((SkywardStage::Write { done, total }, _, _)) => texts::common::share_done(l, percent(share(done, total))),
            None => l.among("准备中", "準備中", "Getting ready").to_string(),
        },
    }
}

/// How the last install or erasing ended, where one stands.
fn last_install(s: &State, l: Lang) -> Option<(String, String, Rgba)> {
    match &s.install {
        Install::Finished { outcome, damage } => {
            let done = matches!(outcome, Outcome::Installed { .. } | Outcome::Flashed { .. } | Outcome::Ran { .. } | Outcome::SystemInstalled { .. });
            let title = match done {
                true => l.among("上次安装完成", "上次安裝完成", "The last install finished"),
                false => l.among("上次安装没有完成", "上次安裝沒有完成", "The last install did not finish"),
            };
            let detail = match damage {
                Some(Damage::System) => l.among("系统可能已经写坏", "系統可能已經寫壞", "The system may have been left half-written").to_string(),
                Some(Damage::Partition(partition)) => {
                    l.among("分区可能写了一半", "分割區可能寫了一半", "The partition may have been left half-written").to_string() + &format!(" · {partition}")
                }
                Some(Damage::Script) => l.among("脚本可能已经写过分区", "腳本可能已經寫過分割區", "The install script may have written a partition").to_string(),
                None => String::new(),
            };
            let detail = match done {
                true if detail.is_empty() => l.among("可以重启到系统", "可以重啟到系統", "The phone can start the system").to_string(),
                _ => detail,
            };
            Some((title.to_string(), detail, if done { GREEN } else { RED }))
        }
        Install::Wiped(Ok(())) => Some((
            l.among("上次清除完成", "上次清除完成", "The last erase finished").to_string(),
            l.among("数据分区已清空", "資料分割區已清空", "The data partition was erased").to_string(),
            GREEN,
        )),
        Install::Wiped(Err(_)) => Some((
            l.among("上次清除没有完成", "上次清除沒有完成", "The last erase did not finish").to_string(),
            String::new(),
            RED,
        )),
        _ => None,
    }
}

/// The colour a task's row carries.
fn task_color(task: Task) -> Rgba {
    match task {
        Task::Install => GREEN,
        Task::Backup => BLUE,
        Task::Restore => ORANGE,
        Task::Partition => PURPLE,
        Task::Files => SLATE,
        Task::Relabel => RED,
        Task::Skyward => GREEN,
    }
}

/// The icon a task's row carries.
fn task_icon(task: Task) -> Icon {
    match task {
        Task::Install => Icon::Install,
        Task::Backup => Icon::Backup,
        Task::Restore => Icon::Restore,
        Task::Partition => Icon::Mount,
        Task::Files => Icon::Folder,
        Task::Relabel => Icon::Shield,
        Task::Skyward => Icon::Globe,
    }
}

/// Partition management: ways into flashing a partition image, reading one
/// out, filesystems and mounts, then the partitions themselves.
pub fn partitions(cx: &Ctx) -> Frame {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let rows = [
        Row::new(l.pick(texts::partition::FLASH)).icon(GREEN, Icon::Install).subtitle(l.pick(texts::partition::FLASH_NOTE)),
        Row::new(l.pick(texts::partition::FILESYSTEM)).icon(RED, Icon::Mount).subtitle(l.pick(texts::partition::FILESYSTEM_NOTE)),
        Row::new(l.among("镜像备份", "映像備份", "Image backup")).icon(BLUE, Icon::Backup),
    ];
    let list = widgets::list(&mut c, t, f, top, &rows);
    out.extend(hits(&list.rows, &[
        Action::Open(Screen::Install),
        Action::Open(Screen::Filesystems),
        Action::Open(Screen::ImageBackup),
    ]));
    let bottom = list.bottom;
    Frame::new(t, fit(c, t, bottom), out, l.pick(texts::page::PARTITION_MANAGEMENT), top)
}

/// One partition being copied out: how far it has come, and a way to stop it
/// or to put the page away once it has ended.
pub fn part_export(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let Some(job) = &s.part_export else {
        return Frame::new(t, { let mut c = long_page(cx); let y = widgets::paragraph(&mut c, t, f, t.m.content_top, l.pick(texts::partition::NOTHING)); fit(c, t, y) }, Vec::new(), l.pick(texts::page::PARTITION_MANAGEMENT), t.m.content_top);
    };
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let (title, detail, done) = match &job.end {
        None => {
            let done = if job.total == 0 { 0.0 } else { job.done as f32 / job.total as f32 };
            (l.pick(texts::partition::EXPORTING).to_string(), format!("{} · {}", job.name, fmt::bytes(job.done)), Some(done))
        }
        Some(Ok(bytes)) => (l.pick(texts::partition::EXPORTED).to_string(), format!("{} · {}", job.path, fmt::bytes(*bytes)), Some(1.0)),
        Some(Err(why)) => (l.pick(texts::partition::EXPORT_FAILED).to_string(), why.clone(), None),
    };
    let y = widgets::progress_card(&mut c, t, f, top, &title, &detail, done);
    let label = l.pick(if job.end.is_some() { texts::common::DONE } else { texts::common::STOP });
    let row = widgets::list(&mut c, t, f, y + t.m.dp(16.0), &[Row::new(label).trail(Trail::None)]);
    out.push(Hit {
        rect: row.rows[0],
        action: if job.end.is_some() { Action::CloseExport } else { Action::StopExport },
    });
    Frame::new(t, fit(c, t, row.bottom), out, l.pick(texts::page::PARTITION_MANAGEMENT), top)
}

/// The USB drive: whether one is in, what it holds, and the ways to its
/// files or out of the port.
pub fn usb_page(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let state = match &s.usb_drive {
        Some(UsbDrive::Shown) => l.pick(texts::usb::CONNECTED),
        Some(UsbDrive::Unreadable(_)) => l.pick(texts::usb::UNREADABLE),
        None => l.pick(texts::usb::UNPLUGGED),
    };
    let mut y = widgets::list(&mut c, t, f, top, &[
        Row::new(l.pick(texts::usb::TITLE)).icon(BLUE, Icon::UsbDrive).subtitle(state),
    ]).bottom;
    match &s.usb_drive {
        None => {
            y = widgets::footnote(&mut c, t, f, y, l.pick(texts::usb::PLUG));
        }
        Some(UsbDrive::Unreadable(why)) => {
            y = widgets::footnote(&mut c, t, f, y, why);
            y = widgets::footnote(&mut c, t, f, y, l.pick(texts::usb::FORMAT));
        }
        Some(UsbDrive::Shown) => {
            let rows = [
                Row::new(l.pick(texts::usb::OPEN_FILES)).icon(BLUE, Icon::Folder),
                Row::new(l.pick(texts::usb::EJECT)).icon(ORANGE, Icon::UsbDrive).subtitle(l.pick(texts::usb::EJECT_NOTE)),
            ];
            let list = widgets::list(&mut c, t, f, y, &rows);
            out.extend(hits(&list.rows, &[Action::OpenUsbFiles, Action::EjectUsb]));
            y = list.bottom;
        }
    }
    let scan = widgets::list(&mut c, t, f, y, &[
        Row::new(l.pick(texts::usb::REFRESH)).icon(SLATE, Icon::Restore).trail(Trail::None),
    ]);
    out.extend(hits(&scan.rows, &[Action::ScanUsb]));
    y = scan.bottom;
    Frame::new(t, fit(c, t, y), out, l.pick(texts::page::USB_MANAGEMENT), top)
}

/// Verified boot: the checks of the slot the phone runs from, a second
/// confirmation before one is turned off, and the path to the vbmeta copies.
pub fn avb(cx: &Ctx) -> Frame {
    use skyward_install::commands::avbctl::Check;
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let mut out = Vec::new();
    let mut y = top;
    let state = match &s.avb {
        Some(Ok(state)) => Some(state),
        Some(Err(why)) => {
            y = widgets::footnote(&mut c, t, f, y, why);
            None
        }
        None => {
            y = widgets::footnote(
                &mut c,
                t,
                f,
                y,
                l.among("正在读取 vbmeta", "正在讀取 vbmeta", "Reading vbmeta"),
            );
            None
        }
    };
    if state.is_some_and(|state| !state.unlocked) {
        y = widgets::footnote(
            &mut c,
            t,
            f,
            y,
            l.among(
                "未确认 Bootloader 已解锁，禁止修改。",
                "未確認 Bootloader 已解鎖，禁止修改。",
                "Bootloader unlock is not confirmed. Changes are blocked.",
            ),
        );
        return Frame::new(t, fit(c, t, y), out, l.pick(texts::page::AVB), top);
    }
    // The second confirmation stands in the page's place: what turning a
    // check off means, which check it is, and the one swipe that writes it.
    if let (true, Some((_, check, _))) = (s.avb_confirming, &s.avb_pending) {
        let name = match check {
            Check::Verification => l.among("启动验证", "啟動驗證", "Boot verification"),
            Check::Verity => "dm-verity",
        };
        let heading = l.among(
            format!("关闭 {name}？"),
            format!("關閉 {name}？"),
            format!("Turn off {name}?"),
        );
        y = widgets::section_first(&mut c, t, f, y, &heading);
        y = widgets::paragraph(
            &mut c,
            t,
            f,
            y,
            l.among(
                "关闭后，这台手机的引导器不再校验将要启动的系统。引导器已解锁时，任何未经手机自身密钥签名的系统都会照常启动——这是安装第三方系统的必要一步，也是这台手机从此不再能确认自己启动的是什么。",
                "關閉後，這台手機的引導器不再驗證即將啟動的系統。引導器已解鎖時，任何未經手機自身金鑰簽署的系統都會照常啟動——這是安裝第三方系統的必要一步，也是這台手機從此不再能確認自己啟動的是什麼。",
                "With this off, the phone's bootloader no longer checks the system it is about to start. On a phone whose bootloader is unlocked, any system at all will start, whether or not it was signed with this phone's own keys. It is what installing a third-party system needs, and it is also this phone no longer being able to tell what it is starting.",
            ),
        );
        y = widgets::footnote(
            &mut c,
            t,
            f,
            y,
            l.among(
                "只写入当前槽位 vbmeta 的 4 个标志字节，写入前原镜像会备份，写入后会读回校验。重启后生效。",
                "只寫入目前槽位 vbmeta 的 4 個旗標位元組，寫入前原映像檔會備份，寫入後會讀回驗證。重新啟動後生效。",
                "Only the 4 flag bytes of this slot's vbmeta are written; the image as it was is kept first, and what was written is read back. It takes effect from the next start.",
            ),
        );
        let (label, danger) = confirm_label(Confirm::AvbDisable, s);
        let track = widgets::confirm(&mut c, t, f, y + t.m.dp(28.0), label, danger, s.confirm);
        out.push(Hit { rect: track, action: Action::Confirm(Confirm::AvbDisable) });
        y = track.y + track.h;
        let back = widgets::button(&mut c, t, f, y + t.m.dp(12.0), l.among("返回", "返回", "Go back"));
        out.push(Hit { rect: back, action: Action::CancelAvb });
        y = back.y + back.h;
        return Frame::new(t, fit(c, t, y), out, l.pick(texts::page::AVB), top);
    }
    if let Some(state) = state {
        let target = if state.suffix.is_empty() {
            "vbmeta".to_string()
        } else {
            format!("vbmeta{}", state.suffix)
        };
        y = widgets::info_card(
            &mut c,
            t,
            f,
            y,
            &[
                (l.among("目标分区", "目標分割區", "Target partition"), target),
                (
                    "Bootloader",
                    l.pick(texts::specs::UNLOCKED).to_string(),
                ),
            ],
        );
        let rows: Vec<Row> = [
            (
                Check::Verification,
                l.pick(texts::avb::VERIFICATION),
                l.among("引导器校验各分区的签名", "引導器驗證各分割區的簽章", "The bootloader checks each partition's signature"),
            ),
            (
                Check::Verity,
                l.pick(texts::avb::VERITY),
                l.among("读取时逐块校验分区内容", "讀取時逐塊驗證分割區內容", "Each block is checked as it is read"),
            ),
        ]
        .iter()
        .map(|(check, label, what)| {
            let disabled = match &s.avb_pending {
                Some((_, pending, want)) if pending == check => !*want,
                _ => state.disabled(*check),
            };
            Row::new(label).subtitle(what).trail(Trail::Switch(!disabled))
        })
        .collect();
        let list = widgets::list(&mut c, t, f, y + t.m.card_gap, &rows);
        out.extend(hits(
            &list.rows,
            &[Action::AvbToggle(Check::Verification), Action::AvbToggle(Check::Verity)],
        ));
        y = list.bottom;
        y = widgets::footnote(
            &mut c,
            t,
            f,
            y,
            l.among(
                "关闭后，安装了非官方系统的手机才能正常启动。改动只写入当前槽位的 vbmeta，重启后生效；写入前原镜像会备份到 /tmp，并可在「vbmeta 备份」中留一份长期副本。",
                "停用後，安裝了非官方系統的手機才能正常啟動。變更只寫入目前槽位的 vbmeta，重新啟動後生效；寫入前原映像檔會備份到 /tmp，並可在「vbmeta 備份」中留一份長期副本。",
                "Turning these off is what lets a phone start a system that was not signed with its own keys. Only this slot's vbmeta is written, from the next start; the image as it was is kept in /tmp, and a lasting copy can be kept under vbmeta copies.",
            ),
        );
        let keep = widgets::list(
            &mut c,
            t,
            f,
            y + t.m.card_gap,
            &[Row::new(l.among(
                "vbmeta 备份与写回",
                "vbmeta 備份與寫回",
                "vbmeta copies and writing one back",
            ))
            .trail(Trail::None)],
        );
        out.extend(hits(&keep.rows, &[Action::Open(Screen::Vbmeta)]));
        y = keep.bottom;
        if let Some((_, check, want)) = &s.avb_pending {
            let name = match check {
                Check::Verification => l.among("启动验证", "啟動驗證", "Boot verification"),
                Check::Verity => "dm-verity",
            };
            let said = match want {
                true => l.among(format!("将关闭 {name}"), format!("將停用 {name}"), format!("Turn off {name}")),
                false => l.among(format!("将开启 {name}"), format!("將啟用 {name}"), format!("Turn on {name}")),
            };
            y = widgets::footnote(&mut c, t, f, y, &said);
            if *want {
                let ask = l.among("继续关闭…", "繼續關閉…", "Continue turning it off…");
                let next = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(ask).trail(Trail::None)]);
                out.extend(hits(&next.rows, &[Action::AvbConfirmOpen]));
                y = next.bottom;
            } else {
                let (label, danger) = confirm_label(Confirm::Avb, s);
                let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
                out.push(Hit { rect: track, action: Action::Confirm(Confirm::Avb) });
                y = track.y + track.h;
            }
            let cancel = widgets::button(&mut c, t, f, y + t.m.dp(12.0), l.among("取消", "取消", "Cancel"));
            out.push(Hit { rect: cancel, action: Action::CancelAvb });
            y = cancel.y + cancel.h;
        }
        if let Some(notice) = &s.avb_notice {
            y = widgets::footnote(&mut c, t, f, y, notice);
        }
    }
    Frame::new(t, fit(c, t, y), out, l.pick(texts::page::AVB), top)
}

/// The slots' vbmeta copies, keeping one, and writing one back after the
/// rollback index says it may be.
pub fn vbmeta(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let title = l.among("vbmeta 备份", "vbmeta 備份", "vbmeta copies");
    let mut y = widgets::section_first(
        &mut c,
        t,
        f,
        top,
        l.among("当前 vbmeta", "目前 vbmeta", "This slot's vbmeta"),
    );
    match &s.avb {
        Some(Ok(state)) => {
            let target = if state.suffix.is_empty() {
                "vbmeta".to_string()
            } else {
                format!("vbmeta{}", state.suffix)
            };
            y = widgets::info_card(
                &mut c,
                t,
                f,
                y,
                &[
                    (l.among("目标分区", "目標分割區", "Target partition"), target),
                    (l.among("标志", "旗標", "Flags"), format!("0x{:08x}", state.flags)),
                ],
            );
        }
        Some(Err(why)) => y = widgets::footnote(&mut c, t, f, y, why),
        None => {
            y = widgets::footnote(
                &mut c,
                t,
                f,
                y,
                l.among("正在读取 vbmeta", "正在讀取 vbmeta", "Reading vbmeta"),
            )
        }
    }
    y = widgets::section(&mut c, t, f, y, l.among("备份", "備份", "Copies kept"));
    let copies = match &s.vbmeta_copies {
        Some(Ok(copies)) => Some(copies),
        Some(Err(why)) => {
            let said = l.among(
                format!("无法读取备份目录：{why}"),
                format!("無法讀取備份目錄：{why}"),
                format!("The copies can't be read: {why}"),
            );
            y = widgets::footnote(&mut c, t, f, y, &said);
            None
        }
        None => None,
    };
    if let Some(copies) = copies {
        if copies.is_empty() {
            y = widgets::footnote(
                &mut c,
                t,
                f,
                y,
                l.among(
                    "还没有留过副本，没有可写回的。",
                    "還沒有留過副本，沒有可寫回的。",
                    "No copy has been kept yet, so there is nothing to write back.",
                ),
            );
        } else {
            let chosen = s.vbmeta_pending.as_ref();
            let said: Vec<(String, String)> = copies
                .iter()
                .map(|copy| {
                    let when = fmt::datetime(l, copy.made, s.zone());
                    let slot = match copy.suffix.as_str() {
                        "" => l.among("单槽位", "單槽位", "one slot").to_string(),
                        suffix => {
                            let slot = suffix.trim_start_matches('_').to_uppercase();
                            l.among(format!("{slot} 槽"), format!("{slot} 槽"), format!("slot {slot}"))
                        }
                    };
                    let title = format!("{when} · {slot}");
                    let sub = match &copy.rollback {
                        Ok(rollback) => {
                            let index = rollback.highest();
                            match rollback.chained() {
                                true => l.among(
                                    format!("回滚索引 {index}，另有链式分区"),
                                    format!("回滾索引 {index}，另有鏈式分割區"),
                                    format!("Rollback index {index}, with chained partitions"),
                                ),
                                false => l.among(
                                    format!("回滚索引 {index}"),
                                    format!("回滾索引 {index}"),
                                    format!("Rollback index {index}"),
                                ),
                            }
                        }
                        Err(why) => l.among(
                            format!("无法读取：{why}"),
                            format!("無法讀取：{why}"),
                            format!("Can't be read: {why}"),
                        ),
                    };
                    (title, sub)
                })
                .collect();
            let rows: Vec<Row> = said
                .iter()
                .zip(copies)
                .map(|((title, sub), copy)| {
                    let picked = chosen.is_some_and(|p| p.name == copy.name && p.place == copy.place);
                    Row::new(title).icon(GREEN, Icon::Backup).subtitle(sub).trail(Trail::Check(picked))
                })
                .collect();
            let list = widgets::list(&mut c, t, f, y, &rows);
            let picks: Vec<Action> = (0..copies.len()).map(Action::VbmetaRestore).collect();
            out.extend(hits(&list.rows, &picks));
            y = list.bottom;
        }
    }
    y = widgets::section(&mut c, t, f, y, l.among("留一份副本", "留一份副本", "Keep a copy"));
    let mut keeping: Vec<Row> = Vec::new();
    let mut keeping_hits: Vec<Action> = Vec::new();
    if s.data.storage_open() {
        keeping.push(Row::new(place_name(l, Place::Storage)).trail(Trail::None));
        keeping_hits.push(Action::VbmetaBackup(Place::Storage));
    }
    if s.usb_drive.is_some() {
        keeping.push(Row::new(place_name(l, Place::UsbDrive)).trail(Trail::None));
        keeping_hits.push(Action::VbmetaBackup(Place::UsbDrive));
    }
    if keeping.is_empty() {
        y = widgets::footnote(
            &mut c,
            t,
            f,
            y,
            l.among(
                "内部存储尚未打开，无法留副本；请先在「解密」中打开 data 分区。",
                "內部儲存空間尚未開啟，無法留副本；請先在「解密」中開啟 data 分割區。",
                "Internal storage is not open, so a copy can't be kept. Open the data partition in Decrypt first.",
            ),
        );
    } else {
        let save = widgets::list(&mut c, t, f, y, &keeping);
        out.extend(hits(&save.rows, &keeping_hits));
        y = save.bottom;
    }
    let find = widgets::list(
        &mut c,
        t,
        f,
        y + t.m.card_gap,
        &[Row::new(l.pick(texts::wlan::REFRESH)).trail(Trail::None)],
    );
    out.extend(hits(&find.rows, &[Action::FindVbmeta]));
    y = find.bottom;
    y = widgets::footnote(
        &mut c,
        t,
        f,
        y,
        l.among(
            "写回前会比对回滚索引：副本的索引低于手机现在的值时会拒绝写回，因为写回它正是让手机无法开机的原因。相同或更高则写回。",
            "寫回前會比對回滾索引：副本的索引低於手機目前的值時會拒絕寫回，因為寫回它正是讓手機無法開機的原因。相同或更高則寫回。",
            "A copy is written back only if its rollback index is not below the one the phone holds now: writing an older one back is what stops a phone starting. An equal or higher index is written.",
        ),
    );
    if let Some(copy) = &s.vbmeta_pending {
        let name = copy.name.as_str();
        let what = match &copy.rollback {
            Ok(rollback) => {
                let index = rollback.highest();
                l.among(
                    format!("将把 {name} 写回当前槽位的 vbmeta（索引 {index}）。写回前会重读分区现在的索引再判断一次。"),
                    format!("將把 {name} 寫回目前槽位的 vbmeta（索引 {index}）。寫回前會重讀分割區目前的索引再判斷一次。"),
                    format!("{name} will be written back into this slot's vbmeta (index {index}). The slot's own index is read again before it is judged."),
                )
            }
            Err(why) => l.among(
                format!("{name} 无法读取，不能写回：{why}"),
                format!("{name} 無法讀取，不能寫回：{why}"),
                format!("{name} can't be read, so it can't be written back: {why}"),
            ),
        };
        y = widgets::footnote(&mut c, t, f, y, &what);
        if copy.rollback.is_ok() {
            let (label, danger) = confirm_label(Confirm::VbmetaRestore, s);
            let track = widgets::confirm(&mut c, t, f, y + t.m.dp(28.0), label, danger, s.confirm);
            out.push(Hit { rect: track, action: Action::Confirm(Confirm::VbmetaRestore) });
            y = track.y + track.h;
        }
    }
    if let Some(notice) = &s.vbmeta_notice {
        y = widgets::footnote(&mut c, t, f, y, notice);
    }
    Frame::new(t, fit(c, t, y), out, title, top)
}

/// Giving the data partition's files the SELinux labels the installed
/// system's rules give them: what it does, and a swipe to start it; then
/// how far it has come, a way to stop it, and how it ended.
pub fn relabel(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let title = l.pick(texts::page::RELABEL);
    let Some(job) = &s.relabel else {
        let mut y = widgets::paragraph(&mut c, t, f, top, l.pick(texts::relabel::WHAT));
        let note = match s.data {
            Data::Open | Data::Locked { .. } => None,
            Data::Erased => Some(texts::relabel::DATA_ERASED),
            Data::Closed | Data::Opening | Data::Failed(_) => Some(texts::relabel::OPEN_FIRST),
        };
        if let Some(note) = note {
            y = widgets::footnote(&mut c, t, f, y, l.pick(note));
        }
        let (label, danger) = confirm_label(Confirm::Relabel, cx.state);
        let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
        out.push(Hit { rect: track, action: Action::Confirm(Confirm::Relabel) });
        return Frame::new(t, c, out, title, top);
    };
    let repair = Verb::of(&crate::app::PartKind::Repair);
    let heading = match &job.outcome {
        None => repair.going(l),
        Some(JobEnd::Done) => repair.complete(l),
        Some(JobEnd::Stopped) => l.pick(texts::common::STOPPED).into(),
        Some(JobEnd::Failed(_)) => repair.failed(l),
    };
    let detail = match (job.total, job.checked) {
        (0, _) if job.outcome.is_none() => l.pick(texts::installing::GETTING_READY).to_string(),
        (total, checked) => texts::relabel::checked(l, checked, total),
    };
    let y = widgets::progress_card(&mut c, t, f, top, &heading, &detail, Some(share(job.checked, job.total)));
    match &job.outcome {
        None => {
            let label = l.pick(if job.stopping { texts::common::STOPPING } else { texts::common::STOP });
            let stop = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(label).trail(Trail::None)]);
            if !job.stopping {
                out.extend(hits(&stop.rows, &[Action::StopRelabel]));
            }
        }
        Some(end) => {
            let changed = job.changed;
            let note = match end {
                JobEnd::Done if changed == 0 => l.pick(texts::relabel::NOTHING_NEEDED).to_string(),
                JobEnd::Done => texts::relabel::changed(l, changed),
                JobEnd::Stopped => texts::relabel::stopped(l, changed),
                JobEnd::Failed(why) => texts::relabel::failed(l, why),
            };
            let y = widgets::footnote(&mut c, t, f, y, &note);
            let finish = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(l.pick(texts::common::DONE)).trail(Trail::None)]);
            out.extend(hits(&finish.rows, &[Action::Back]));
        }
    }
    Frame::new(t, c, out, title, top)
}

/// The partitions whose filesystems can be repaired or made afresh as
/// another, each with what it holds and its size.
pub fn filesystems(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::mount::PARTITIONS));
    let bottom = match &s.filesystems {
        None => widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::filesystems::READING)).trail(Trail::None)]).bottom,
        Some(Err(why)) => {
            let y = widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::mount::UNREADABLE)).trail(Trail::None)]).bottom;
            widgets::footnote(&mut c, t, f, y, why)
        }
        Some(Ok(rows)) if rows.is_empty() => widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::filesystems::NONE)).trail(Trail::None)]).bottom,
        Some(Ok(rows)) => {
            let subs: Vec<String> = rows.iter().map(|r| format!("{} · {}", fs_held(l, r, &s.data), fmt::bytes(r.size))).collect();
            let shown: Vec<Row> = rows.iter().zip(&subs).map(|(r, sub)| Row::new(&r.name).subtitle(sub)).collect();
            let list = widgets::list(&mut c, t, f, y, &shown);
            out.extend(hits(&list.rows, &(0..rows.len()).map(Action::OpenFilesystem).collect::<Vec<_>>()));
            widgets::footnote(&mut c, t, f, list.bottom, l.pick(texts::filesystems::NOTE))
        }
    };
    Frame::new(t, fit(c, t, bottom), out, l.pick(texts::page::FILESYSTEMS), top)
}

/// What a partition holds, as its row and page name it: the data
/// partition's is read only once it is open, and until then the row says
/// where it stands, as the home page does.
fn fs_held(l: Lang, row: &FsRow, data: &Data) -> String {
    match (&row.filesystem, row.name == DATA_PARTITION) {
        (Some(filesystem), _) => filesystem.clone(),
        (None, true) => fmt::data(l, data).into(),
        (None, false) => l.pick(texts::filesystems::UNRECOGNIZED).into(),
    }
}

/// One partition: what it holds, what can be done to it, and a swipe to do
/// what is chosen.
pub fn filesystem(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let Some(Ok(rows)) = &s.filesystems else { unreachable!("a partition's page opens from the list read") };
    let row = &rows[s.fs_chosen];
    let data = row.name == DATA_PARTITION;
    let facts = [
        (l.pick(texts::filesystems::MOUNT_POINT), row.mount_point.clone()),
        (l.pick(texts::filesystems::FILESYSTEM), fs_held(l, row, &s.data)),
        (l.pick(texts::common::SIZE), fmt::bytes(row.size)),
    ];
    let y = widgets::info_card(&mut c, t, f, top, &facts);
    let y = widgets::section(&mut c, t, f, y, l.pick(texts::common::ACTIONS));
    let chosen = |action: &FsAction| s.fs_action == *action;
    let remakes: Vec<String> = row.others.iter().map(|fs| texts::filesystems::change_to(l, fs)).collect();
    let made: Vec<String> = row.others.iter().map(|_| remade(row, s)).collect();
    let repair = Row::new(l.pick(texts::filesystems::REPAIR))
        .subtitle(l.pick(texts::filesystems::REPAIR_NOTE))
        .trail(Trail::Check(chosen(&FsAction::Repair)));
    let mut shown = vec![repair];
    let mut actions = vec![Action::ChooseFs(FsChoice::Repair)];
    for (k, fs) in row.others.iter().enumerate() {
        shown.push(Row::new(&remakes[k]).subtitle(&made[k]).trail(Trail::Check(chosen(&FsAction::Remake(fs.clone())))));
        actions.push(Action::ChooseFs(FsChoice::Remake(k)));
    }
    let list = widgets::list(&mut c, t, f, y, &shown);
    out.extend(hits(&list.rows, &actions));
    let mut y = list.bottom;
    if row.others.is_empty() {
        y = widgets::footnote(&mut c, t, f, y, l.pick(texts::filesystems::CANT_CHANGE));
    }
    if data {
        y = widgets::footnote(&mut c, t, f, y, l.pick(texts::filesystems::DATA_CLOSES));
    }
    if !row.others.is_empty() {
        y = widgets::footnote(&mut c, t, f, y, l.pick(texts::filesystems::CANT_UNDO));
    }
    let (label, danger) = confirm_label(Confirm::Filesystem, s);
    let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
    out.push(Hit { rect: track, action: Action::Confirm(Confirm::Filesystem) });
    Frame::new(t, fit(c, t, track.y + track.h), out, partition_title(l, &row.name), top)
}

/// The title of the page of a partition the filesystem page lists.
fn partition_title(l: Lang, name: &str) -> &'static str {
    l.pick(match name {
        DATA_PARTITION => texts::wipe::part::DATA,
        "metadata" => texts::wipe::part::METADATA,
        "cache" => texts::wipe::part::CACHE,
        _ => texts::flash::PARTITION,
    })
}

/// What making `row` afresh as another filesystem erases: the data
/// partition goes as a factory reset goes, with /metadata and the cache
/// partition beside it.
fn remade(row: &FsRow, s: &State) -> String {
    match (row.name == DATA_PARTITION, s.cache_partition) {
        (true, true) => s.lang.pick(texts::filesystems::FORMATS_DATA_AND_CACHE).into(),
        (true, false) => s.lang.pick(texts::filesystems::FORMATS_DATA).into(),
        (false, _) => texts::filesystems::formats(s.lang, &row.name),
    }
}

/// Work on whole partitions: each partition and where it stands, what the
/// program said of the last, and once it has ended, how. What the system
/// asked for leaves on its own once it went through every partition, and
/// offers where to go otherwise; what the user chose goes back to its page.
pub fn part_work(cx: &Ctx) -> Frame {
    use crate::app::{ItemEnd, ItemState, PartKind};
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let work = s.part_work.as_ref().expect("the page of partition work shows work");
    let mut c = long_page(cx);
    let (mut out, mut rows) = (Vec::new(), None);
    let top = t.m.content_top;
    let verb = Verb::of(&work.kind);
    // Work on one partition fails; work through several may get partway.
    let (title, several) = match &work.kind {
        PartKind::Disable => (texts::parts::title::WIPE, true),
        PartKind::Unshare => (texts::parts::title::UNSHARE, true),
        PartKind::Repair => (texts::parts::title::REPAIR, false),
        PartKind::Remake(_) => (texts::parts::title::FORMAT, false),
    };
    let failed = |state: &ItemState| matches!(state, ItemState::Ended(ItemEnd::Failed(_)));
    let short = matches!(work.outcome, Some(Err(_))) || work.items.iter().any(|(_, state)| failed(state));
    let heading = match (&work.outcome, short, several) {
        (None, _, _) => verb.going(l),
        (Some(_), false, _) => verb.complete(l),
        (Some(_), true, true) => verb.incomplete(l),
        (Some(_), true, false) => verb.failed(l),
    };
    let mut y = widgets::section_first(&mut c, t, f, top, &heading);
    if !work.items.is_empty() {
        let states: Vec<String> = work
            .items
            .iter()
            .map(|(_, state)| match state {
                ItemState::Waiting if work.outcome.is_some() => verb.not_done(l),
                ItemState::Waiting => l.pick(texts::common::WAITING).into(),
                ItemState::Working => verb.going(l),
                ItemState::Ended(end) => fmt::item_end(l, end, verb),
            })
            .collect();
        let held: Vec<Option<&str>> = work
            .items
            .iter()
            .map(|(_, state)| match state {
                ItemState::Ended(ItemEnd::NotShared(fs)) if !fs.is_empty() => Some(fs.as_str()),
                _ => None,
            })
            .collect();
        let shown: Vec<Row> = work
            .items
            .iter()
            .zip(&states)
            .zip(&held)
            .map(|(((name, _), state), held)| {
                let row = Row::new(name).trail(Trail::Text(state));
                match held {
                    Some(fs) => row.subtitle(fs),
                    None => row,
                }
            })
            .collect();
        y = widgets::list(&mut c, t, f, y, &shown).bottom;
    }
    let leaving = match s.asked.shutdown_after {
        true => texts::parts::leaving::POWER_OFF,
        false => texts::parts::leaving::REBOOT,
    };
    let mut notes: Vec<String> = Vec::new();
    match &work.outcome {
        None if work.asked => notes.push(l.pick(leaving).into()),
        None => notes.push(verb.hold_on(l)),
        Some(Err(stop)) => {
            let (what, detail) = fmt::part_stop(l, stop, &cx.info.codename);
            notes.push(what);
            notes.extend(detail);
        }
        Some(Ok(())) => {}
    }
    for (name, state) in &work.items {
        if let ItemState::Ended(ItemEnd::Failed(Some(why))) = state {
            notes.push(texts::common::with_reason(l, verb.failed_on(l, name), why));
        }
    }
    for note in &notes {
        y = widgets::footnote(&mut c, t, f, y, note);
    }
    if let (true, Some(reason)) = (work.asked, &s.asked.reason) {
        y = widgets::info_card(&mut c, t, f, y + t.m.dp(12.0), &[(l.pick(texts::installing::REASON), reason.clone())]);
    }
    match (&work.outcome, work.asked) {
        (None, _) => {}
        (Some(_), true) if !short => {}
        // The system's work ran without the slot's partitions, which going
        // on in the recovery brings up first, as leaving fastboot does.
        (Some(_), true) => {
            let below = widgets::section(&mut c, t, f, y, l.pick(texts::common::ACTIONS));
            let rows: Vec<Row> = AFTERWARDS.iter().map(|&(title, _)| Row::new(l.pick(title)).trail(Trail::None)).collect();
            let actions = AFTERWARDS.map(|(_, action)| if action == Action::Dismiss { Action::EnterRecovery } else { action });
            let choices = widgets::list(&mut c, t, f, below, &rows);
            out.extend(hits(&choices.rows, &actions));
            y = choices.bottom;
        }
        (Some(_), false) => {
            let finish = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(l.pick(texts::common::DONE)).trail(Trail::None)]);
            out.extend(hits(&finish.rows, &[Action::Back]));
            y = finish.bottom;
        }
    }
    if !work.output.is_empty() {
        let below = widgets::section(&mut c, t, f, y, l.pick(texts::parts::OUTPUT));
        rows = Some(Rows { edges: widgets::output_edges(&c, t, f, below, &work.output), action: None, cols: None, cells: None });
        y = below;
    }
    // Work carries on when its page is left; what the system asked for
    // leaves on its own, and has no way back.
    let back = !work.asked;
    Frame { rows, back, ..Frame::new(t, fit(c, t, y), out, l.pick(title), top) }
}

/// The system on the phone now; the newest system the phone maker's
/// server knows, and downloading its full package to install it; and
/// where an update the system installed stands, merging it into the slot it
/// went to: how far a merge under way has come, and a swipe to merge one
/// that waits there for the system to start it.
pub fn update(cx: &Ctx) -> Frame {
    let (t, f, s, i, l) = (cx.t, cx.f, cx.state, cx.info, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let mut out = Vec::new();
    if let Standing::Merging(done) = s.update {
        let share = done as f32;
        let detail = texts::common::share_done(l, percent(share));
        let y = widgets::progress_card(&mut c, t, f, top, l.pick(texts::snapshot::MERGING), &detail, Some(share));
        let y = widgets::footnote(&mut c, t, f, y, l.pick(texts::update::MERGING_NOTE));
        return Frame::new(t, fit(c, t, y), out, l.pick(texts::page::UPDATE), top);
    }
    let mut y = top;
    if let Some(v) = &i.os_version {
        y = widgets::section_first(&mut c, t, f, y, l.pick(texts::common::THIS_PHONE));
        y = widgets::info_card(&mut c, t, f, y, &[(l.pick(texts::update::CURRENT_VERSION), v.clone())]);
    }
    if s.update_server {
        let online_update = l.pick(texts::update::ONLINE);
        y = if y == top { widgets::section_first(&mut c, t, f, y, online_update) } else { widgets::section(&mut c, t, f, y, online_update) };
        y = online(&mut c, cx, y, &mut out);
    }
    let next = match &s.boot_slots {
        Some(Ok(slots)) => Some(slots.active),
        _ => None,
    };
    let (title, detail) = fmt::update(l, &s.update, next);
    let color = match s.update {
        Standing::None => SLATE,
        Standing::Merged => GREEN,
        Standing::Failed(_) | Standing::Unknown => RED,
        _ => ORANGE,
    };
    let mut row = Row::new(title).icon(color, Icon::Layers).trail(Trail::None);
    if let Some(detail) = &detail {
        row = row.subtitle(detail);
    }
    let merging = l.pick(texts::update::MERGING);
    y = if y == top { widgets::section_first(&mut c, t, f, y, merging) } else { widgets::section(&mut c, t, f, y, merging) };
    y = widgets::list(&mut c, t, f, y, &[row]).bottom;
    if s.update == Standing::Waiting {
        let (label, danger) = confirm_label(Confirm::Merge, cx.state);
        let track = widgets::confirm(&mut c, t, f, y + t.m.dp(28.0), label, danger, s.confirm);
        out.push(Hit { rect: track, action: Action::Confirm(Confirm::Merge) });
        y = widgets::footnote(&mut c, t, f, track.y + track.h, l.pick(texts::update::CANT_GO_BACK));
    }
    Frame::new(t, fit(c, t, y), out, l.pick(texts::page::UPDATE), top)
}

/// Asking the update server for the newest system, then its full package:
/// downloading it, how far that has come, and installing it once it is
/// whole; then what to note before installing it.
fn online(c: &mut Canvas, cx: &Ctx, y: f32, out: &mut Vec<Hit>) -> f32 {
    let (t, f, s, i, l) = (cx.t, cx.f, cx.state, cx.info, cx.state.lang);
    let release = match &s.check {
        Check::Asking => return widgets::list(c, t, f, y, &[Row::new(l.pick(texts::update::CHECKING)).trail(Trail::None)]).bottom,
        Check::Answered(Some(r)) => r,
        other => {
            let mut row = Row::new(l.pick(texts::update::CHECK));
            if !s.online() {
                row = row.subtitle(l.pick(texts::update::WLAN_FIRST));
            }
            let check = widgets::list(c, t, f, y, &[row]);
            out.extend(hits(&check.rows, &[Action::CheckUpdate]));
            return match other {
                Check::Failed(why) => widgets::footnote(c, t, f, check.bottom, &fmt::unanswered(l, why)),
                Check::Answered(None) => widgets::footnote(c, t, f, check.bottom, l.pick(texts::update::NONE_KNOWN)),
                _ => check.bottom,
            };
        }
    };
    let newer = i.os_version.as_deref() != Some(release.version.as_str());
    let title = if newer { texts::update::new_version_named(l, &release.version) } else { l.pick(texts::update::UP_TO_DATE).to_string() };
    let size = match release.length {
        Some(length) => fmt::file_size(length),
        None => fmt::package_size(&release.size),
    };
    let package = texts::update::full_package(l, size);
    let mut y = widgets::list(c, t, f, y, &[Row::new(&title).icon(GREEN, Icon::Layers).subtitle(&package).trail(Trail::None)]).bottom;
    match (&s.download, s.have) {
        (Some(job), _) if job.outcome.is_none() => {
            let (heading, detail, share) = match job.progress {
                None => (l.pick(texts::installing::GETTING_READY), String::new(), None),
                Some(p) => downloaded(l, p, job.rate, ""),
            };
            y = widgets::progress_card(c, t, f, y + t.m.card_gap, heading, &detail, share);
            let label = l.pick(if job.stopping { texts::update::PAUSING } else { texts::update::PAUSE });
            let stop = widgets::list(c, t, f, y + t.m.card_gap, &[Row::new(label).trail(Trail::None)]);
            if !job.stopping {
                out.extend(hits(&stop.rows, &[Action::StopDownload]));
            }
            y = stop.bottom;
        }
        (_, Have::Whole(_)) => {
            let row = Row::new(l.pick(texts::page::INSTALL)).subtitle(l.pick(texts::update::DOWNLOADED_TO_STORAGE));
            let install = widgets::list(c, t, f, y + t.m.card_gap, &[row]);
            out.extend(hits(&install.rows, &[Action::InstallDownloaded]));
            y = install.bottom;
        }
        (job, have) => {
            match job.as_ref().and_then(|j| j.outcome.as_ref()) {
                Some(DownloadEnd::Failed(why)) => y = widgets::footnote(c, t, f, y, &fmt::download_failure(l, why)),
                Some(DownloadEnd::Stopped) => y = widgets::footnote(c, t, f, y, l.pick(texts::update::PAUSED)),
                _ => {}
            }
            let title = match have {
                Have::Part(_) => l.pick(texts::update::RESUME),
                // The newest system is this one already: the same package
                // again is still worth offering, for a written-over
                // recovery or a slot that was swapped.
                _ if !newer => l.pick(texts::skyward_update::DOWNLOAD_AND_UPDATE),
                _ => l.pick(texts::update::DOWNLOAD),
            };
            let had = match have {
                Have::Part(done) => Some(texts::update::downloaded(l, fmt::file_size(done))),
                _ => None,
            };
            let sub = if !s.data.storage_open() {
                Some(l.pick(texts::decrypt::NEEDED))
            } else if !s.online() {
                Some(l.pick(texts::update::WLAN_FIRST))
            } else {
                had.as_deref()
            };
            let row = Row::new(title);
            let download = widgets::list(c, t, f, y + t.m.card_gap, &[sub.map_or(row, |sub| row.subtitle(sub))]);
            out.extend(hits(&download.rows, &[Action::Download]));
            y = download.bottom;
        }
    }
    let saved = texts::update::saved_in(l, DOWNLOADS);
    let points = [l.pick(texts::update::KEEPS_DATA), saved.as_str(), l.pick(texts::update::RESUMABLE), l.pick(texts::update::OPTIMIZES)];
    widgets::notes(c, t, f, y + t.m.card_gap, l.pick(texts::common::NOTES), &points)
}

/// What a progress card says of a download, and the share of it done:
/// what an earlier download left being checked, or the rest coming at
/// `rate` bytes a second.
fn downloaded(l: Lang, progress: Progress, rate: u64, from: &str) -> (&'static str, String, Option<f32>) {
    match progress {
        Progress::Checking { done, total } => (l.pick(texts::update::CHECKING_PART), format!("{} / {}", fmt::file_size(done), fmt::file_size(total)), Some(share(done, total))),
        Progress::Downloading { done, total } => {
            let detail = match from.is_empty() {
                true => format!("{} / {} · {}/s", fmt::file_size(done), fmt::file_size(total), fmt::file_size(rate)),
                false => format!("{} / {} · {}/s · {}", fmt::file_size(done), fmt::file_size(total), fmt::file_size(rate), from),
            };
            (l.pick(texts::update::DOWNLOADING), detail, Some(share(done, total)))
        }
    }
}

/// Skyward's own update: the build running now; Skyward's newest release
/// on GitHub, and updating to it; then what to note before updating.
pub fn skyward_update(cx: &Ctx) -> Frame {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let mut out = Vec::new();
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::common::THIS_PHONE));
    let current = match build_number() {
        Some(build) => format!("{VERSION} · r{build}"),
        None => VERSION.to_string(),
    };
    let y = widgets::info_card(&mut c, t, f, y, &[(l.pick(texts::update::CURRENT_VERSION), current)]);
    let y = widgets::section(&mut c, t, f, y, l.pick(texts::update::ONLINE));
    let y = skyward_online(&mut c, cx, y, &mut out);
    let points = [l.pick(texts::skyward_update::FROM_GITHUB), l.pick(texts::skyward_update::BOTH_SLOTS), l.pick(texts::skyward_update::REBOOT_TO_USE)];
    let y = widgets::notes(&mut c, t, f, y + t.m.card_gap, l.pick(texts::common::NOTES), &points);
    Frame::new(t, fit(c, t, y), out, l.pick(texts::page::SKYWARD_UPDATE), top)
}

/// Asking GitHub for Skyward's newest release, then updating to it: its
/// build for the phone downloaded and written into the recovery partitions,
/// how far that has come, and how it ended.
fn skyward_online(c: &mut Canvas, cx: &Ctx, y: f32, out: &mut Vec<Hit>) -> f32 {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let gap = t.m.card_gap;
    let newest = match &s.skyward_check {
        SkywardCheck::Asking => return widgets::list(c, t, f, y, &[Row::new(l.pick(texts::update::CHECKING)).trail(Trail::None)]).bottom,
        SkywardCheck::Answered(n) => n,
        other => {
            let mut row = Row::new(l.pick(texts::update::CHECK));
            if !s.skyward_online() {
                row = row.subtitle(l.pick(texts::update::NETWORK_FIRST));
            }
            let check = widgets::list(c, t, f, y, &[row]);
            out.extend(hits(&check.rows, &[Action::CheckSkyward]));
            return match other {
                SkywardCheck::Failed(why) => widgets::footnote(c, t, f, check.bottom, &fmt::unanswered(l, why)),
                _ => check.bottom,
            };
        }
    };
    let version = &newest.version;
    let (title, detail) = match (newest.newer, &newest.build) {
        (true, Some(build)) => (texts::update::new_version_named(l, version), texts::skyward_update::package(l, fmt::file_size(build.size))),
        (true, None) => (texts::update::new_version_named(l, version), l.pick(texts::skyward_update::NO_PACKAGE).to_string()),
        (false, _) => (l.pick(texts::update::UP_TO_DATE).to_string(), texts::skyward_update::newest_is(l, version)),
    };
    let y = widgets::list(c, t, f, y, &[Row::new(&title).icon(GREEN, Icon::Install).subtitle(&detail).trail(Trail::None)]).bottom;
    if !newest.newer || newest.build.is_none() {
        return y;
    }
    match &s.skyward_job {
        Some(job) if job.outcome.is_none() => {
            let (heading, detail, share) = match job.stage {
                None => (l.pick(texts::installing::GETTING_READY), String::new(), None),
                Some(SkywardStage::Download(p)) => downloaded(l, p, job.rate, &job.from),
                Some(SkywardStage::Write { done, total }) => {
                    let part = share(done, total);
                    (l.pick(texts::skyward_update::WRITING), texts::common::share_done(l, percent(part)), Some(part))
                }
            };
            let y = widgets::progress_card(c, t, f, y + gap, heading, &detail, share);
            if matches!(job.stage, Some(SkywardStage::Write { .. })) {
                return widgets::footnote(c, t, f, y, l.pick(texts::skyward_update::KEEP_POWER));
            }
            let stop = widgets::list(c, t, f, y + gap, &[Row::new(l.pick(if job.stopping { texts::common::STOPPING } else { texts::common::STOP })).trail(Trail::None)]);
            if !job.stopping {
                out.extend(hits(&stop.rows, &[Action::StopSkywardUpdate]));
            }
            stop.bottom
        }
        Some(SkywardJob { outcome: Some(SkywardEnd::Updated(slots)), .. }) => {
            let detail = match slots.as_slice() {
                [slot] => texts::skyward_update::in_one(l, version, slot.letter()),
                [a, b] => texts::skyward_update::in_two(l, version, a.letter(), b.letter()),
                other => unreachable!("a phone has two slots, and Skyward went into {other:?}"),
            };
            let y = widgets::list(c, t, f, y + gap, &[standing(l.pick(texts::skyward_update::SUCCEEDED), GREEN, Icon::Install, &detail)]).bottom;
            let restart = widgets::list(c, t, f, y + gap, &[Row::new(l.pick(texts::installed::REBOOT_TO_RECOVERY)).icon(ORANGE, Icon::Power)]);
            out.extend(hits(&restart.rows, &[Action::RebootTo(Target::Recovery)]));
            restart.bottom
        }
        job => {
            let mut y = y;
            match job.as_ref().and_then(|j| j.outcome.as_ref()) {
                Some(SkywardEnd::Stopped) => y = widgets::footnote(c, t, f, y, l.pick(texts::skyward_update::STOPPED)),
                Some(SkywardEnd::Download(why)) => y = widgets::footnote(c, t, f, y, &fmt::skyward_download_failure(l, why)),
                Some(SkywardEnd::NotWritten(why)) => {
                    y = widgets::footnote(c, t, f, y, l.pick(texts::skyward_update::NOT_WRITTEN));
                    y = widgets::footnote(c, t, f, y, why);
                }
                Some(SkywardEnd::WriteFailed(slots, why)) => {
                    let warning = match slots.as_slice() {
                        [slot] => texts::skyward_update::partly_one(l, slot.letter()),
                        [a, b] => texts::skyward_update::partly_two(l, a.letter(), b.letter()),
                        other => unreachable!("a phone has two slots, and Skyward was written to {other:?}"),
                    };
                    y = widgets::footnote(c, t, f, y, &warning);
                    y = widgets::footnote(c, t, f, y, why);
                }
                Some(SkywardEnd::Updated(_)) => unreachable!("an update that went in shows how it did"),
                None => {}
            }
            let mut row = Row::new(l.pick(texts::skyward_update::DOWNLOAD_AND_UPDATE));
            if !s.skyward_online() {
                row = row.subtitle(l.pick(texts::update::NETWORK_FIRST));
            }
            let update = widgets::list(c, t, f, y + gap, &[row]);
            out.extend(hits(&update.rows, &[Action::UpdateSkyward]));
            update.bottom
        }
    }
}

/// The WLAN switch; then the network chosen and how joining it goes, and
/// the networks in range, strongest first.
pub fn wlan(cx: &Ctx) -> Frame {
    let (t, l) = (cx.t, cx.state.lang);
    // A dense place can report more networks than three screens hold; the
    // page is laid out again at the height it takes when that happens, so
    // its last rows stay reachable.
    let (canvas, out, bottom) = wlan_page(cx, t.m.h * 3);
    let need = fitted(t, bottom);
    let (canvas, out) = if need > canvas.h {
        let (canvas, out, _) = wlan_page(cx, need);
        (canvas, out)
    } else {
        (canvas, out)
    };
    Frame::new(t, canvas.crop_height(need), out, l.pick(texts::page::WLAN), t.m.content_top)
}

fn wlan_page(cx: &Ctx, height: u32) -> (Canvas, Vec<Hit>, f32) {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let w = s.wlan.as_ref().expect("the WLAN page shows on a phone whose WLAN is brought up");
    let mut c = sheet(cx, height, t.pal.bg);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let on = !matches!(w.power, Power::Off | Power::Failed(_));
    let switch = widgets::list(&mut c, t, f, top, &[
        Row::new(l.pick(texts::page::WLAN)).trail(Trail::Switch(on)),
        Row::new(l.pick(texts::page::AUTO_CONNECT)).trail(Trail::Switch(s.wlan_auto)),
        Row::new(l.pick(texts::page::REMEMBER_WIFI)).trail(Trail::Switch(s.wlan_remember)),
    ]);
    out.extend(hits(&switch.rows, &[
        Action::Toggle(Switch::Wlan),
        Action::Toggle(Switch::WlanAuto),
        Action::Toggle(Switch::WlanRemember),
    ]));
    let mut y = switch.bottom;
    // The address page, and which of the two it is using.
    let manual = widgets::list(
        &mut c,
        t,
        f,
        y + t.m.card_gap,
        &[Row::new(l.pick(texts::wlan::MANUAL_IP)).trail(Trail::Value(l.pick(if s.static_on {
            texts::wlan::MANUAL_IP_ON
        } else {
            texts::wlan::MANUAL_IP_OFF
        })))],
    );
    out.extend(hits(&manual.rows, &[Action::OpenWlanStatic]));
    y = manual.bottom;
    match &w.power {
        Power::Off => y = widgets::footnote(&mut c, t, f, y, l.pick(texts::wlan::TURN_ON_NOTE)),
        Power::Failed(why) => y = widgets::footnote(&mut c, t, f, y, &texts::wlan::cant_turn_on(l, why)),
        Power::Starting => y = widgets::footnote(&mut c, t, f, y, l.pick(texts::wlan::TURNING_ON_WLAN)),
        Power::On => {
            let locked = |s: Security| !matches!(s, Security::Open | Security::Owe);
            // The network chosen stands out in the accent, as the stock
            // page shows the one it is on.
            if let Some(j) = &w.joined {
                let found = w.networks.iter().find(|n| n.ssid == j.ssid);
                let (signal, bands) = match (&j.stage, found) {
                    (Joining::Connected(link), found) => (Some(link.signal), found.map_or(Bands::of(link.frequency), |n| n.bands)),
                    (_, Some(n)) => (Some(n.signal), n.bands),
                    (_, None) => (None, Bands::default()),
                };
                let tag = fmt::band_tag(bands);
                let mut row = Row::new(&j.name).fan(signal.map_or(0, fmt::signal_level)).subtitle(fmt::joining(l, &j.stage));
                row = row.trail(Trail::Network { locked: locked(j.security) });
                if let Some(tag) = &tag {
                    row = row.tag(tag);
                }
                let joined = widgets::list_toned(&mut c, t, f, y + t.m.card_gap, &[row], &Tone::lit(t));
                out.extend(hits(&joined.rows, &[Action::OpenJoined]));
                out.push(Hit { rect: widgets::round_button(t, joined.rows[0]), action: Action::OpenJoined });
                y = joined.bottom;
                if let Joining::Connected(link) = &j.stage
                    && let Some(note) = link.reach.as_ref().and_then(|r| fmt::reach(l, r))
                {
                    y = widgets::footnote(&mut c, t, f, y, &note);
                }
            }
            // The networks the phone saved but a scan does not show, such as
            // a hidden one: they answer when named, so they are offered here.
            let known: Vec<(usize, &Known)> = w
                .saved
                .iter()
                .enumerate()
                .filter(|(_, k)| {
                    w.joined.as_ref().is_none_or(|j| j.ssid != k.ssid) && !w.networks.iter().any(|n| n.ssid == k.ssid)
                })
                .collect();
            if !known.is_empty() {
                let mut section = widgets::section(&mut c, t, f, y, l.pick(texts::wlan::SAVED_NETWORKS));
                let rows: Vec<Row> = known
                    .iter()
                    .map(|(_, k)| {
                        Row::new(&k.name)
                            .subtitle(l.pick(texts::wlan::SAVED))
                            .trail(Trail::Network { locked: !matches!(k.security, Security::Open | Security::Owe) })
                    })
                    .collect();
                let list = widgets::list(&mut c, t, f, section, &rows);
                let acts: Vec<Action> = known.iter().map(|(i, _)| Action::JoinSaved(*i)).collect();
                out.extend(hits(&list.rows, &acts));
                section = list.bottom + t.m.card_gap;
                y = section;
            }
            let others: Vec<(usize, &Network)> =
                w.networks.iter().enumerate().filter(|(_, n)| w.joined.as_ref().is_none_or(|j| j.ssid != n.ssid)).collect();
            let (below, rescan) = widgets::section_action(&mut c, t, f, y, l.pick(texts::wlan::NEARBY), l.pick(texts::wlan::REFRESH));
            out.push(Hit { rect: rescan, action: Action::Rescan });
            y = below;
            if others.is_empty() {
                y = widgets::footnote(&mut c, t, f, y - t.m.dp(10.0), l.pick(texts::wlan::LOOKING)) + t.m.card_gap;
            }
            let tags: Vec<Option<String>> = others.iter().map(|(_, n)| fmt::band_tag(n.bands)).collect();
            let mut rows: Vec<Row> = others
                .iter()
                .zip(&tags)
                .map(|((_, n), tag)| {
                    let row = Row::new(&n.name).fan(fmt::signal_level(n.signal)).trail(Trail::Network { locked: locked(n.security) });
                    match tag {
                        Some(tag) => row.tag(tag),
                        None => row,
                    }
                })
                .collect();
            // The list ends with adding a network by hand, as the stock one
            // does.
            rows.push(Row::new(l.pick(texts::wlan::ADD_NETWORK)).tint(t.pal.accent).trail(Trail::None));
            let list = widgets::list(&mut c, t, f, y, &rows);
            let mut picks: Vec<Action> = others.iter().map(|(k, _)| Action::JoinNetwork(*k)).collect();
            picks.push(Action::AddNetwork);
            out.extend(hits(&list.rows, &picks));
            // The round buttons come after the rows they sit on, and a touch
            // finds the last control under it.
            for (rect, (k, _)) in list.rows.iter().zip(&others) {
                out.push(Hit { rect: widgets::round_button(t, *rect), action: Action::NetworkDetails(*k) });
            }
            y = list.bottom;
        }
    }
    (c, out, y)
}

/// The password of the network chosen: its name, what is typed, a switch
/// to show it, and the keyboard.
pub fn wlan_password(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let network = s.joining.as_ref().expect("the password page is for a network");
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let field_top = widgets::section_first(&mut c, t, f, top, &network.name);
    let shown = if s.show_password { s.password.clone() } else { "•".repeat(s.password.chars().count()) };
    let typed = typing_text(s, &shown, s.typing);
    let (y, caret) = widgets::text_field(&mut c, t, f, field_top, &typed);
    let show = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(l.pick(texts::wlan::SHOW_PASSWORD)).trail(Trail::Switch(s.show_password))]);
    out.extend(hits(&show.rows, &[Action::Toggle(Switch::ShowPassword)]));
    keyboard_hits(&mut c, t, f, s, l.pick(texts::wlan::CONNECT), &mut out);
    Frame { caret: Some(caret), text_field: Some(Rect::new(t.m.margin, field_top, t.m.w as f32 - t.m.margin * 2.0, t.m.dp(56.0))), ..Frame::new(t, c, out, l.pick(texts::wlan::ENTER_PASSWORD), top) }
}

/// A network added by hand: its name, how it is protected, its password
/// where it takes one with the switch that shows it, and the keyboard,
/// which types into the field touched. The protections open over the page
/// from their row, which alone then answers a touch.
pub fn wlan_add(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let a = s.adding.as_ref().expect("the page adds a network");
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = m.content_top;
    let field = |y: f32| Rect::new(m.margin, y, m.w as f32 - m.margin * 2.0, m.dp(56.0));
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::wlan::NETWORK_NAME));
    let name_active = s.typing && a.field == Field::Name;
    let name_typed = typing_text(s, &a.name, name_active);
    let (below, mut caret) = widgets::text_field(&mut c, t, f, y, &name_typed);
    let mut text_field = name_active.then(|| field(y));
    out.push(Hit { rect: field(y), action: Action::TypeInto(Field::Name) });
    // Held down while its list is open, as the stock row stays.
    let tone = if a.choosing { Tone::page(&t.pressed()) } else { Tone::page(t) };
    let protection = [Row::new(l.pick(texts::wlan::SECURITY_TITLE)).trail(Trail::Choice(fmt::security(l, a.security)))];
    let security = widgets::list_toned(&mut c, t, f, below + m.card_gap, &protection, &tone);
    out.extend(hits(&security.rows, &[Action::ChooseSecurity]));
    if a.security.password() {
        let y = widgets::section(&mut c, t, f, security.bottom, l.pick(texts::wlan::PASSWORD));
        let shown = if s.show_password { s.password.clone() } else { "•".repeat(s.password.chars().count()) };
        let pass_active = s.typing && a.field == Field::Password;
        let pass_typed = typing_text(s, &shown, pass_active);
        let (below, typed) = widgets::text_field(&mut c, t, f, y, &pass_typed);
        out.push(Hit { rect: field(y), action: Action::TypeInto(Field::Password) });
        if a.field == Field::Password {
            caret = typed;
        }
        if pass_active {
            text_field = Some(field(y));
        }
        let show = widgets::list(&mut c, t, f, below + m.card_gap, &[Row::new(l.pick(texts::wlan::SHOW_PASSWORD)).trail(Trail::Switch(s.show_password))]);
        out.extend(hits(&show.rows, &[Action::Toggle(Switch::ShowPassword)]));
    }
    keyboard_hits(&mut c, t, f, s, l.pick(texts::wlan::CONNECT), &mut out);
    if !a.choosing {
        return Frame { caret: Some(caret), text_field, ..Frame::new(t, c, out, l.pick(texts::wlan::ADD_NETWORK), top) };
    }
    // A touch anywhere off the list closes it.
    out.clear();
    out.push(Hit { rect: Rect::new(0.0, 0.0, m.w as f32, m.h as f32), action: Action::CloseChoices });
    let names = ADDABLE.map(|p| fmt::security(l, p));
    let chosen = ADDABLE.iter().position(|&p| p == a.security);
    let held = ADDABLE.iter().position(|&p| s.held == Some(Action::PickSecurity(p)));
    let list = widgets::choices(&mut c, t, f, security.rows[0], &names, chosen, held);
    out.extend(hits(&list, &ADDABLE.map(Action::PickSecurity)));
    Frame::new(t, c, out, l.pick(texts::wlan::ADD_NETWORK), top)
}

/// The address given by hand: the address, mask, gateway and DNS in four
/// fields, two to a row, and the choice between this address and DHCP.
pub fn wlan_static(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = m.content_top;
    let gap = m.dp(10.0);
    let cw = (m.w as f32 - m.margin * 2.0 - gap) / 2.0;
    let label_h = m.dp(20.0);
    let mut caret = None;
    let mut text_field = None;
    let cells: [(Field, &'static str, &str); 4] = [
        (Field::Address, l.pick(texts::wlan::ADDRESS), &s.static_ip.address),
        (Field::Mask, l.pick(texts::wlan::MASK), &s.static_ip.mask),
        (Field::Gateway, l.pick(texts::wlan::GATEWAY), &s.static_ip.gateway),
        (Field::Dns, l.pick(texts::wlan::DNS), &s.static_ip.dns),
    ];
    let mut rows_bottom = top;
    for pair in cells.chunks(2) {
        let y = rows_bottom + label_h;
        for (k, (kind, label, value)) in pair.iter().enumerate() {
            let x = m.margin + k as f32 * (cw + gap);
            c.text_top(&f.label, label, x + m.inner, rows_bottom, m.label_px, t.pal.section, None);
            let active = s.typing && s.static_field == *kind;
            let typed_text = typing_text(s, value, active);
            let (_, typed) = widgets::text_field_in(&mut c, t, f, x, y, cw, &typed_text);
            if s.static_field == *kind {
                caret = Some(typed);
            }
            if active {
                text_field = Some(Rect::new(x, y, cw, m.dp(56.0)));
            }
            out.push(Hit { rect: Rect::new(x, y, cw, m.dp(56.0)), action: Action::TypeInto(*kind) });
        }
        rows_bottom = y + m.dp(56.0) + gap;
    }
    // One of the two is in use; touching the other changes to it, and
    // touching the one in use does nothing.
    let rows = [
        Row::new(l.pick(texts::wlan::USE_MANUAL)).trail(Trail::Check(s.static_on)),
        Row::new(l.pick(texts::wlan::MANUAL_IP_OFF)).trail(Trail::Check(!s.static_on)),
    ];
    let list = widgets::list(&mut c, t, f, rows_bottom + m.dp(2.0), &rows);
    out.extend(hits(&list.rows, &[Action::ApplyStatic, Action::UseDhcp]));
    widgets::footnote(&mut c, t, f, list.bottom, l.pick(texts::wlan::MANUAL_IP_NOTE));
    keyboard_hits(&mut c, t, f, s, l.pick(texts::wlan::APPLY), &mut out);
    Frame { caret, text_field, ..Frame::new(t, c, out, l.pick(texts::wlan::MANUAL_IP), top) }
}

/// A network's details, in the stock page's grid: for the one chosen, how
/// joining it goes and what it gave, and forgetting it; for any other, how
/// strong and how protected it is.
pub fn wlan_network(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let network = s.details.as_ref().expect("the details page is of a network");
    let joined = s.wlan.as_ref().and_then(|w| w.joined.as_ref()).filter(|j| j.ssid == network.ssid);
    let y = widgets::section_first(&mut c, t, f, top, &network.name);
    let detail = |icon, title, value: String| Detail { icon, title, value };
    let security = detail(Outline::Shield, l.pick(texts::wlan::SECURITY_TITLE), fmt::security(l, network.security).to_string());
    let signal = l.pick(texts::wlan::SIGNAL_STRENGTH);
    let title = l.pick(texts::wlan::DETAILS);
    let Some(j) = joined else {
        let items = [
            detail(Outline::Wifi, l.pick(texts::wlan::BANDS), fmt::bands(l, network.bands)),
            detail(Outline::Signal, signal, fmt::signal(l, network.signal).to_string()),
            security,
        ];
        let y = widgets::detail_grid(&mut c, t, f, y, &items);
        return Frame::new(t, fit(c, t, y), out, title, top);
    };
    let mut items = vec![detail(Outline::Info, l.pick(texts::wlan::STATUS), fmt::joining(l, &j.stage).to_string())];
    match &j.stage {
        Joining::Connected(link) => {
            if let Some(n) = link.generation {
                items.push(detail(Outline::Wifi, l.pick(texts::wlan::STANDARD), fmt::generation(l, n)));
            }
            if let Some(speed) = link.speed {
                items.push(detail(Outline::Speed, l.pick(texts::wlan::LINK_SPEED), format!("{speed} Mbps")));
            }
            items.push(detail(Outline::Signal, signal, fmt::signal(l, link.signal).to_string()));
            items.push(security);
            items.push(detail(Outline::Address, l.pick(texts::wlan::IP_ADDRESS), link.address.to_string()));
            items.push(detail(Outline::Mask, l.pick(texts::wlan::SUBNET_MASK), link.mask.to_string()));
            if let Some(router) = link.router {
                items.push(detail(Outline::Router, l.pick(texts::wlan::ROUTER), router.to_string()));
            }
        }
        _ => {
            items.push(detail(Outline::Signal, signal, fmt::signal(l, network.signal).to_string()));
            items.push(security);
        }
    }
    let y = widgets::detail_grid(&mut c, t, f, y, &items);
    let forget = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(l.pick(texts::wlan::FORGET)).tint(t.pal.danger).trail(Trail::None)]);
    out.extend(hits(&forget.rows, &[Action::LeaveNetwork]));
    Frame::new(t, fit(c, t, forget.bottom), out, title, top)
}

/// The file manager, every entry of the folder shown, folders first.
pub fn files(cx: &Ctx) -> Frame {
    file_page(cx, false)
}

/// The USB drive's files, browsed as the OTG page: the same file manager
/// under the drive's own title.
pub fn files_otg(cx: &Ctx) -> Frame {
    file_page(cx, true)
}

fn file_page(cx: &Ctx, otg: bool) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    // An entry picked to copy or move goes to the folder shown, from the
    // bar held at the bottom.
    let dock = if s.file_multi {
        let labels = [
            l.among("全选", "全選", "All"),
            l.among("复制", "複製", "Copy"),
            l.among("移动", "移動", "Move"),
            l.among("压缩", "壓縮", "Compress"),
            l.among("删除", "刪除", "Delete"),
        ];
        let (canvas, rects) = widgets::dock_bar(t, f, files::page(t), &labels);
        Some(Dock {
            canvas,
            hits: hits(
                &rects,
                &[
                    Action::FileSelectAll,
                    Action::ClipSelected(FileOp::Copy),
                    Action::ClipSelected(FileOp::Move),
                    Action::CompressSelected,
                    Action::DeleteSelected,
                ],
            ),
        })
    } else {
        s.clip.as_ref().map(|clip| {
            let go = l.pick(match clip.op {
                FileOp::Copy => texts::files::COPY_HERE,
                FileOp::Move => texts::files::MOVE_HERE,
            });
            let (canvas, rects) = widgets::dock_bar(t, f, files::page(t), &[l.pick(texts::common::CANCEL), go]);
            Dock { canvas, hits: hits(&rects, &[Action::Unpick, Action::Paste]) }
        })
    };
    let button = Some(if s.serve_picking {
        (widgets::Glyph::Done, Action::ServeUseHere)
    } else if s.wallpaper_picking {
        (widgets::Glyph::Done, Action::WallpaperUseHere)
    } else {
        (widgets::Glyph::Terminal, Action::TerminalHere)
    });
    let root = l.pick(texts::files::ROOT);
    // The drive's folder is empty on purpose: it is the drive that is not
    // there, not a folder with nothing in it.
    let absent = if s.files.path == "/mnt/usb" {
        match &s.usb_drive {
            None => Some((l.pick(texts::choose::NO_USB_DRIVE), l.pick(texts::choose::CONNECT_USB_DRIVE))),
            Some(UsbDrive::Unreadable(_)) => Some((l.pick(texts::usb_drive::UNREADABLE), l.pick(texts::choose::CONNECT_USB_DRIVE))),
            Some(UsbDrive::Shown) => None,
        }
    } else {
        None
    };
    let title = if otg { l.among("U 盘", "USB 隨身碟", "USB drive") } else { l.pick(texts::page::FILES) };
    let tools = !s.serve_picking && !s.wallpaper_picking;
    let menu = s.file_menu.map(|kind| file_menu(t, f, s, kind, true));
    Frame { dock, button, menu, ..listing(cx, &s.files, root, "", absent, l.pick(texts::files::NONE), Action::OpenEntry, title, tools, false) }
}

/// A place's folders and the files in them that can be installed, to
/// choose one. A USB drive's page waits for one to be plugged in, and the
/// drive's files show as soon as it is.
pub fn choose(cx: &Ctx, place: Place) -> Frame {
    let (s, l) = (cx.state, cx.state.lang);
    let unreadable;
    let absent = match (place, &s.usb_drive) {
        (Place::UsbDrive, None) => Some((l.pick(texts::choose::NO_USB_DRIVE), l.pick(texts::choose::CONNECT_USB_DRIVE))),
        (Place::UsbDrive, Some(UsbDrive::Unreadable(why))) => {
            unreadable = texts::choose::usb_drive_format(l, why);
            Some((l.pick(texts::usb_drive::UNREADABLE), unreadable.as_str()))
        }
        _ => None,
    };
    let empty = l.pick(texts::choose::NONE);
    let title = l.pick(texts::choose::TITLE);
    let mut frame = listing(cx, s.folder(Screen::Choose(place)), place_name(l, place), place_root(place), absent, empty, Action::ChooseEntry, title, false, true);
    frame.menu = s.file_menu.filter(|kind| matches!(kind, FileMenu::Sort)).map(|kind| file_menu(cx.t, cx.f, s, kind, false));
    frame
}

pub fn choose_ko(cx: &Ctx, place: Place) -> Frame {
    let (s, l) = (cx.state, cx.state.lang);
    let unreadable;
    let absent = match (place, &s.usb_drive) {
        (Place::UsbDrive, None) => Some((l.pick(texts::choose::NO_USB_DRIVE), l.pick(texts::choose::CONNECT_USB_DRIVE))),
        (Place::UsbDrive, Some(UsbDrive::Unreadable(why))) => {
            unreadable = texts::choose::usb_drive_format(l, why);
            Some((l.pick(texts::usb_drive::UNREADABLE), unreadable.as_str()))
        }
        _ => None,
    };
    let empty = l.pick(texts::choose::NONE);
    let mut frame = listing(
        cx,
        s.folder(Screen::ChooseKo(place)),
        place_name(l, place),
        place_root(place),
        absent,
        empty,
        Action::ChooseKoEntry,
        l.pick(texts::kernel_su::LOCAL_MODULE),
        false,
        true,
    );
    frame.menu = s.file_menu.filter(|kind| matches!(kind, FileMenu::Sort)).map(|kind| file_menu(cx.t, cx.f, s, kind, false));
    frame
}

/// A folder laid out as the stock file manager lays one out: the path as
/// capsules from `top`, held under the bar once scrolled there, then the
/// entries in one list on the plain page, each row drawn as it scrolls into
/// view and touched for `action`. In place of the list, `absent` says why
/// nothing of the folder can be shown, and `empty` that it holds nothing.
#[allow(clippy::too_many_arguments)]
fn listing(
    cx: &Ctx,
    folder: &Folder,
    top: &str,
    root: &str,
    absent: Option<(&str, &str)>,
    empty: &str,
    action: fn(usize) -> Action,
    title: &'static str,
    tools: bool,
    picker: bool,
) -> Frame {
    let (t, f) = (cx.t, cx.f);
    let bg = files::page(t);
    let mut c = sheet(cx, t.m.h, bg);
    let mut chips = Vec::new();
    // Where the list shown stands, by its full path: a chooser's folder is
    // kept from the top of the phone, as the chips hold it.
    let shown = if folder.path.starts_with('/') || root.is_empty() {
        folder.path.clone()
    } else {
        format!("{}/{}", root.trim_end_matches('/'), folder.path)
    };
    files::chips(&mut c, t, f, cx.state, &shown, &mut chips, tools, picker);
    let compact = tools || picker;
    let list_top = if compact { files::tools_rows_top(t) } else { files::rows_top(t) };
    if compact {
        let l = cx.state.lang;
        let m = &t.m;
        c.text(
            &f.value,
            &shown,
            files::side(t),
            list_top - m.dp(44.0),
            m.dp(10.5),
            t.pal.subtitle,
            Some(m.w as f32 - files::side(t) * 2.0),
        );
        let mut parts: Vec<String> = Vec::new();
        if let Ok(entries) = &folder.entries {
            parts.push(texts::files::line::items(l, entries.len() as u64));
        }
        if let Some(free) = folder.free {
            parts.push(format!("{} {}", fmt::gb(free), l.among("可用", "可用", "free")));
        }
        if !parts.is_empty() {
            let px = m.dp(10.5);
            let y = list_top - m.dp(4.0);
            let (left, right) = (&parts[0], parts.get(1));
            c.text(&f.value, left, files::side(t), y, px, t.pal.subtitle, None);
            if let Some(right) = right {
                let w = c.text_width(&f.value, right, px);
                c.text(&f.value, right, m.w as f32 - files::side(t) - w, y, px, t.pal.subtitle, None);
            }
        }
    }
    let action = if cx.state.file_multi && !picker { Action::FileSelect } else { action };
    let rows = match (absent, &folder.entries) {
        (Some((note, why)), _) => {
            files::note_at(&mut c, t, f, note, Some(why), list_top);
            None
        }
        (None, Err(why)) => {
            files::note_at(&mut c, t, f, cx.state.lang.pick(texts::files::UNREADABLE), Some(why), list_top);
            None
        }
        (None, Ok(entries)) if entries.is_empty() => {
            files::note_at(&mut c, t, f, empty, None, list_top);
            None
        }
        (None, Ok(entries)) => {
            let order = files::order(cx.state, entries);
            let shown: Vec<_> = order.iter().map(|&k| entries[k].clone()).collect();
            Some(if tools && !picker && cx.state.file_grid { files::grid_rows_at(t, &shown, action, list_top) } else { files::rows_at(t, f, &shown, action, list_top) })
        }
    };
    let (strip_top, skip) = match root.is_empty() {
        true => (top.to_string(), 0),
        false => files::root_of(cx.state.lang, &shown),
    };
    let pinned = if compact { None } else { Some(files::strip(t, f, &strip_top, &shown, skip)) };
    Frame { bg, rows, pinned, hits: chips, ..Frame::new(t, c, Vec::new(), title, files::strip_top(t)) }
}

/// Row `i` of the page's long list over the whole of `c`, sized for it,
/// drawn as the row comes into view.
pub fn row(screen: Screen, cx: &Ctx, i: usize, c: &mut Canvas) {
    match screen {
        Screen::Files | Screen::Choose(_) => {
            let folder = cx.state.folder(screen);
            let entries = folder.entries.as_ref().expect("a folder listed draws its rows");
            let order = files::order(cx.state, entries);
            if screen == Screen::Files && cx.state.file_grid && !cx.state.serve_picking && !cx.state.wallpaper_picking {
                files::grid_row(c, cx.t, cx.f, cx.state, entries, &order, i);
                return;
            }
            let entry = &entries[order.get(i).copied().unwrap_or(i)];
            let check = (cx.state.file_multi && screen == Screen::Files).then(|| {
                let path = std::path::Path::new(&folder.path).join(&entry.name).to_string_lossy().into_owned();
                cx.state.file_selected.contains(&path)
            });
            files::row(c, cx.t, cx.f, cx.state.lang, entry, folder.listed, cx.state.zone(), check);
        }
        Screen::Bluetooth => {
            let devices = &cx.state.bluetooth_devices;
            let listing = devices.len().max(1);
            if i < listing {
                if devices.is_empty() {
                    let l = cx.state.lang;
                    let row = Row::new(l.among("没有发现设备", "沒有發現裝置", "No devices found")).trail(Trail::None);
                    widgets::card_row(c, cx.t, cx.f, &row, true, true);
                } else {
                    let row = bluetooth_device_row(&devices[i], cx.state.lang, cx.t.pal.accent);
                    widgets::card_row(c, cx.t, cx.f, &row, i == 0, i + 1 == listing);
                }
            } else {
                c.clear(cx.t.pal.bg);
                widgets::footnote(
                    c,
                    cx.t,
                    cx.f,
                    0.0,
                    cx.state.lang.among(
                        "点按未配对的设备开始配对；已配对的设备可以打开设备页。若耳机已配对其他手机，请长按耳机进入配对模式后再扫描。",
                        "點按未配對的裝置開始配對；已配對的裝置可以開啟裝置頁。若耳機已配對其他手機，請長按耳機進入配對模式後再掃描。",
                        "Tap an unpaired device to pair it; a paired device opens its page. If the headset is paired with another phone, enter pairing mode before scanning.",
                    ),
                );
            }
        }
        Screen::Installing => widgets::output_row(c, cx.t, cx.f, &cx.state.script_output, i),
        Screen::PartWork => {
            let work = cx.state.part_work.as_ref().expect("the page of partition work shows work");
            widgets::output_row(c, cx.t, cx.f, &work.output, i)
        }
        other => unreachable!("{other:?} draws no list row by row"),
    }
}

/// One entry of a folder, a file or a folder: what it is, and what can be
/// done with it. Deleting asks first, with a swipe.
pub fn file_info(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let e = s.file.as_ref().expect("the file page shows an entry");
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let folder = matches!(e.kind, FileKind::Folder { .. });
    let mut facts = vec![
        (l.pick(texts::files::NAME), e.name.clone()),
        (l.pick(texts::common::LOCATION), Path::new(&s.files.path).join(&e.name).to_string_lossy().into_owned()),
    ];
    let holds = l.pick(texts::files::HOLDS);
    match &e.kind {
        FileKind::Link { target, .. } => facts.push((l.pick(texts::files::POINTS_TO), target.clone())),
        FileKind::Folder { items: Some(n) } => facts.push((holds, texts::files::line::items(l, *n as u64))),
        FileKind::Folder { items: None } => facts.push((holds, l.pick(texts::common::UNREADABLE).to_string())),
        FileKind::File | FileKind::Special => facts.push((l.pick(texts::common::SIZE), texts::files::size(l, e.size, fmt::file_size(e.size)))),
    }
    facts.push((l.pick(texts::files::MODIFIED), fmt::datetime(l, e.modified, s.zone())));
    facts.push((l.pick(texts::files::PERMISSIONS), texts::files::owned_by(l, fmt::mode(e.mode), e.uid, e.gid)));
    let y = widgets::info_card(&mut c, t, f, top, &facts);
    let mut rows = Vec::new();
    let mut acts = Vec::new();
    // Images are flashed; packages and zips that install themselves are
    // installed.
    if installs(e) {
        let image = Path::new(&e.name).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("img"));
        rows.push(Row::new(l.pick(if image { texts::files::FLASH } else { texts::page::INSTALL })));
        acts.push(Action::InstallEntry);
    }
    if e.kind == FileKind::File && Path::new(&e.name).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) {
        rows.push(Row::new(l.pick(texts::modules::INSTALL_ZIP)));
        acts.push(Action::InstallAsModule);
    }
    if e.kind == FileKind::File {
        rows.push(Row::new(l.pick(texts::files::EDIT)));
        acts.push(Action::EditEntry);
    }
    rows.extend([Row::new(l.pick(texts::files::COPY)), Row::new(l.pick(texts::files::MOVE_TO)), Row::new(l.pick(texts::files::RENAME))]);
    acts.extend([Action::PickEntry(FileOp::Copy), Action::PickEntry(FileOp::Move), Action::RenameEntry]);
    // One step to the drive in the port, or back to the phone from it.
    let on_drive = s.files.path.starts_with("/mnt/usb");
    if on_drive {
        rows.extend([
            Row::new(l.among("复制到手机", "複製到手機", "Copy to phone")).icon(BLUE, Icon::Phone),
            Row::new(l.among("移动到手机", "移動到手機", "Move to phone")).icon(BLUE, Icon::Phone),
        ]);
        acts.extend([Action::ToPhone(FileOp::Copy), Action::ToPhone(FileOp::Move)]);
    } else if matches!(s.usb_drive, Some(UsbDrive::Shown)) {
        rows.extend([
            Row::new(l.among("复制到 U 盘", "複製到 USB", "Copy to drive")).icon(BLUE, Icon::UsbDrive),
            Row::new(l.among("移动到 U 盘", "移動到 USB", "Move to drive")).icon(BLUE, Icon::UsbDrive),
        ]);
        acts.extend([Action::ToDrive(FileOp::Copy), Action::ToDrive(FileOp::Move)]);
    }
    // A link's own permissions mean nothing; its target is changed where
    // it is.
    if !matches!(e.kind, FileKind::Link { .. }) {
        rows.push(Row::new(l.pick(texts::files::CHANGE_PERMISSIONS)));
        acts.push(Action::OpenPermissions);
    }
    rows.push(Row::new(l.pick(texts::files::DELETE)).tint(t.pal.danger).trail(Trail::None));
    acts.push(Action::AskDelete);
    let actions = widgets::list(&mut c, t, f, y + t.m.card_gap, &rows);
    let mut out = hits(&actions.rows, &acts);
    let mut bottom = actions.bottom;
    if s.asking_delete {
        let what = match folder {
            true => texts::files::ask_delete_folder(l, &e.name),
            false => texts::files::ask_delete(l, &e.name),
        };
        let y = widgets::footnote(&mut c, t, f, actions.bottom, &what);
        let (label, danger) = confirm_label(Confirm::DeleteEntry, cx.state);
        let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
        out.push(Hit { rect: track, action: Action::Confirm(Confirm::DeleteEntry) });
        bottom = track.y + track.h;
    }
    let title = l.pick(if folder { texts::files::FOLDER_INFO } else { texts::files::FILE_INFO });
    Frame::new(t, fit(c, t, bottom), out, title, top)
}

/// The permission bits of the entry the file page shows, a switch each that
/// takes effect at once: reading, writing and running for its owner, its
/// group and everyone else, then the set-ID and sticky bits.
pub fn permissions(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let e = s.file.as_ref().expect("the permissions page shows an entry");
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let mode = e.mode & 0o7777;
    let bits = fmt::mode(e.mode);
    use texts::files::mode as said;
    let facts = [(l.pick(texts::files::NAME), e.name.clone()), (l.pick(texts::files::PERMISSIONS), said::bits(l, bits, format!("{mode:04o}")))];
    let mut y = widgets::info_card(&mut c, t, f, top, &facts);
    let mut out = Vec::new();
    let classes = [(said::OWNER, 6), (said::GROUP, 3), (said::OTHERS, 0)];
    let (read, write, run) = (l.pick(said::READ), l.pick(said::WRITE), l.pick(said::EXECUTE));
    let groups = classes.map(|(title, shift)| (l.pick(title), [(read, 4 << shift), (write, 2 << shift), (run, 1 << shift)]));
    let special = (l.pick(said::SPECIAL), [("SUID", 0o4000), ("SGID", 0o2000), (l.pick(said::STICKY), 0o1000)]);
    for (title, bits) in groups.into_iter().chain([special]) {
        y = widgets::section(&mut c, t, f, y, title);
        let rows = bits.map(|(name, bit)| Row::new(name).trail(Trail::Switch(mode & bit != 0)));
        let list = widgets::list(&mut c, t, f, y, &rows);
        out.extend(hits(&list.rows, &bits.map(|(_, bit)| Action::ModeBit(bit))));
        y = list.bottom;
    }
    Frame::new(t, fit(c, t, y), out, l.pick(texts::files::CHANGE_PERMISSIONS), top)
}

/// A new name for the entry the file page shows, typed on the keyboard.
pub fn rename(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let (y, caret) = widgets::text_field(&mut c, t, f, top, &s.new_name);
    widgets::footnote(&mut c, t, f, y, l.pick(texts::files::RENAME_NOTE));
    keyboard_hits(&mut c, t, f, s, l.pick(texts::common::DONE), &mut out);
    Frame { caret: Some(caret), ..Frame::new(t, c, out, l.pick(texts::files::RENAME), top) }
}

/// The name of a folder to make in the folder the file manager shows,
/// typed on the keyboard as an entry's new name is.
pub fn new_folder(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let (y, caret) = widgets::text_field(&mut c, t, f, top, &s.new_name);
    widgets::footnote(&mut c, t, f, y, l.pick(texts::files::NEW_FOLDER_NOTE));
    keyboard_hits(&mut c, t, f, s, l.pick(texts::common::DONE), &mut out);
    Frame { caret: Some(caret), ..Frame::new(t, c, out, l.pick(texts::files::NEW_FOLDER), top) }
}

/// The name of a file to make in the folder the file manager shows and
/// open in the editor, typed on the keyboard as a new folder's is.
pub fn new_file(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let (y, caret) = widgets::text_field(&mut c, t, f, top, &s.new_name);
    widgets::footnote(&mut c, t, f, y, l.pick(texts::files::NEW_FILE_NOTE));
    keyboard_hits(&mut c, t, f, s, l.pick(texts::common::DONE), &mut out);
    Frame { caret: Some(caret), ..Frame::new(t, c, out, l.pick(texts::files::NEW_FILE), top) }
}

/// The sheet the file manager's create and sort controls open, laid over
/// the page: a rounded card from the bottom, with its choices as rows.
fn file_menu(t: &Theme, f: &Fonts, s: &State, kind: FileMenu, show_grid: bool) -> Menu {
    let l = s.lang;
    let sort = s.file_sort;
    let mut rows: Vec<(String, Action, bool)> = Vec::new();
    let title = match kind {
        FileMenu::Create => {
            rows.push((l.pick(texts::files::NEW_FOLDER).to_string(), Action::NewFolder, false));
            rows.push((l.pick(texts::files::NEW_FILE).to_string(), Action::NewFile, false));
            l.among("创建", "建立", "Create")
        }
        FileMenu::Sort => {
            for (value, name) in [
                (FileSort::Name, l.among("名称", "名稱", "Name")),
                (FileSort::Size, l.among("大小", "大小", "Size")),
                (FileSort::Changed, l.among("修改时间", "修改時間", "Modified")),
                (FileSort::Type, l.among("类型", "類型", "Type")),
            ] {
                rows.push((name.to_string(), Action::FileSortPick(value), sort == value));
            }
            rows.push((
                if s.file_desc { l.among("降序 ↓", "降序 ↓", "Down ↓") } else { l.among("升序 ↑", "升序 ↑", "Up ↑") }.to_string(),
                Action::FileOrder,
                false,
            ));
            rows.push((
                if s.file_dirs_first { l.among("文件夹置顶", "資料夾置頂", "Folders first") } else { l.among("混合排列", "混合排列", "Mixed") }.to_string(),
                Action::FileDirs,
                false,
            ));
            if show_grid {
                rows.push((
                    if s.file_grid { l.among("列表视图", "清單檢視", "List view") } else { l.among("网格视图", "網格檢視", "Grid view") }.to_string(),
                    Action::FileView,
                    false,
                ));
            }
            l.among("对文件进行排序", "對檔案進行排序", "Sort files")
        }
    };
    let m = &t.m;
    let pad = m.dp(18.0);
    let gap = m.dp(7.0);
    let row_h = m.dp(50.0);
    let title_h = m.dp(30.0);
    let sheet_w = m.w as f32 - m.dp(24.0);
    let sheet_h = pad * 2.0 + title_h + m.dp(10.0) + rows.len() as f32 * (row_h + gap) - gap;
    let (x, y) = ((m.w as f32 - sheet_w) / 2.0, m.h as f32 - sheet_h - m.dp(8.0));
    let mut c = Canvas::new(m.w, m.h);
    c.fill_rect(0.0, 0.0, m.w as f32, m.h as f32, Rgba::rgb(0, 0, 0).with_alpha(120));
    c.shadow_round_rect(x, y, sheet_w, sheet_h, m.dp(22.0), m.dp(12.0), t.pal.shadow);
    c.fill_round_rect(x, y, sheet_w, sheet_h, m.dp(22.0), t.pal.popup);
    let close = Rect::new(x + sheet_w - pad - m.dp(34.0), y + pad - m.dp(4.0), m.dp(34.0), m.dp(34.0));
    c.text_top(&f.heading, title, x + pad, y + pad, m.dp(21.0), t.pal.text, Some(sheet_w - pad * 2.0 - m.dp(40.0)));
    widgets::cancel_button(&mut c, t, close);
    let mut out = vec![Hit { rect: close, action: Action::CloseFileMenu }];
    let mut ry = y + pad + title_h + m.dp(10.0);
    for (name, action, chosen) in rows {
        let r = Rect::new(x + pad, ry, sheet_w - pad * 2.0, row_h);
        c.fill_round_rect(r.x, r.y, r.w, r.h, m.dp(15.0), if chosen { t.pal.badge } else { t.pal.search });
        c.text_vc(&f.heading, &name, r.x + m.dp(16.0), r.y + r.h / 2.0, m.dp(17.0), if chosen { t.pal.accent } else { t.pal.text }, Some(r.w - m.dp(48.0)));
        if chosen {
            let (cx, cy) = (r.x + r.w - m.dp(22.0), r.y + r.h / 2.0);
            c.line(cx - m.dp(6.0), cy, cx - m.dp(1.0), cy + m.dp(5.0), m.dp(2.4), t.pal.accent);
            c.line(cx - m.dp(1.0), cy + m.dp(5.0), cx + m.dp(7.0), cy - m.dp(5.0), m.dp(2.4), t.pal.accent);
        }
        out.push(Hit { rect: r, action });
        ry += row_h + gap;
    }
    Menu { canvas: c, at: (0, 0), hits: out, outside_closes: true }
}

pub fn clash(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let (clip, into, _) = s.clash.as_ref().expect("the clash page shows a clash");
    let name = clip
        .paths
        .first()
        .map_or_else(String::new, |p| Path::new(p).file_name().map_or_else(|| p.clone(), |n| n.to_string_lossy().into_owned()));
    use texts::files::clash as said;
    let skip = l.pick(match clip.op {
        FileOp::Copy => said::SKIP_COPY,
        FileOp::Move => said::SKIP_MOVE,
    });
    let mut c = page(cx);
    let top = t.m.content_top;
    let y = widgets::paragraph(&mut c, t, f, top, &said::there(l, into, name));
    let choices = widgets::list(&mut c, t, f, y + t.m.dp(12.0), &[
        Row::new(l.pick(said::REPLACE)).subtitle(l.pick(said::REPLACE_NOTE)),
        Row::new(l.pick(said::SKIP)).subtitle(skip),
        Row::new(l.pick(said::KEEP_BOTH)).subtitle(l.pick(said::KEEP_BOTH_NOTE)),
    ]);
    let out = hits(&choices.rows, &[
        Action::Resolve(ClashChoice::Replace),
        Action::Resolve(ClashChoice::Skip),
        Action::Resolve(ClashChoice::KeepBoth),
    ]);
    Frame::new(t, c, out, l.pick(said::TITLE), top)
}

/// Copying, moving or deleting: how far it has come and a way to stop it,
/// then, if it did not finish, why.
pub fn file_job(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let job = s.job.as_ref().expect("the job page shows work on files");
    let path = match &job.task {
        FileTask::Copy { paths, .. } | FileTask::Move { paths, .. } | FileTask::Delete { paths } => {
            paths.first().cloned().unwrap_or_default()
        }
        FileTask::Compress { into, .. } => into.clone(),
    };
    use texts::files::job as said;
    let name = Path::new(&path).file_name().map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
    let share = |(done, total): (u64, u64)| if total == 0 { 0.0 } else { done as f32 / total as f32 };
    // The bar stays while the work measures, so that the button under it
    // does not move. Deleting, and copying entries that hold no bytes, is
    // counted in entries.
    let (detail, done) = match (job.progress, &job.task) {
        (None, _) => (l.pick(texts::installing::GETTING_READY).to_string(), 0.0),
        (Some((bytes, _)), FileTask::Copy { .. }) if bytes.1 > 0 => (said::copied_of(l, fmt::file_size(bytes.0), fmt::file_size(bytes.1)), share(bytes)),
        (Some((bytes, _)), FileTask::Move { .. }) if bytes.1 > 0 => (said::moved_of(l, fmt::file_size(bytes.0), fmt::file_size(bytes.1)), share(bytes)),
        (Some((_, entries)), FileTask::Copy { .. }) => (said::copied_items(l, entries.0, entries.1), share(entries)),
        (Some((_, entries)), FileTask::Move { .. }) => (said::moved_items(l, entries.0, entries.1), share(entries)),
        (Some((_, entries)), FileTask::Delete { .. }) => (said::deleted_items(l, entries.0, entries.1), share(entries)),
        (Some((bytes, _)), FileTask::Compress { .. }) if bytes.1 > 0 => {
            let what = l.among("压缩", "壓縮", "Compressing");
            (format!("{what} · {}", texts::common::share_done(l, percent(share(bytes)))), share(bytes))
        }
        (Some((_, entries)), FileTask::Compress { .. }) => {
            let what = l.among("压缩", "壓縮", "Compressing");
            (format!("{what} · {}", texts::common::share_done(l, percent(share(entries)))), share(entries))
        }
    };
    let mut c = page(cx);
    let top = t.m.content_top;
    let y = widgets::progress_card(&mut c, t, f, top, &name, &detail, Some(done));
    let mut out = Vec::new();
    match &job.outcome {
        None => {
            let label = l.pick(if job.stopping { texts::common::STOPPING } else { texts::common::STOP });
            let stop = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(label).trail(Trail::None)]);
            if !job.stopping {
                out.extend(hits(&stop.rows, &[Action::StopJob]));
            }
        }
        Some(end) => {
            let why = match (end, &job.task) {
                (JobEnd::Stopped, FileTask::Copy { .. }) => l.pick(said::COPY_STOPPED).to_string(),
                (JobEnd::Stopped, FileTask::Move { .. }) => l.pick(said::MOVE_STOPPED).to_string(),
                (JobEnd::Stopped, FileTask::Delete { .. }) => l.pick(said::DELETE_STOPPED).to_string(),
                (JobEnd::Failed(why), FileTask::Copy { .. }) => said::copy_failed(l, why),
                (JobEnd::Failed(why), FileTask::Move { .. }) => said::move_failed(l, why),
                (JobEnd::Failed(why), FileTask::Delete { .. }) => said::delete_failed(l, why),
                (JobEnd::Stopped, FileTask::Compress { .. }) => l.among("压缩已停止", "壓縮已停止", "Compression stopped").to_string(),
                (JobEnd::Failed(why), FileTask::Compress { .. }) => {
                    l.among(format!("压缩失败：{why}"), format!("壓縮失敗：{why}"), format!("Compression failed: {why}")).to_string()
                }
                (JobEnd::Done, _) => unreachable!("work done leaves its page"),
            };
            let y = widgets::footnote(&mut c, t, f, y, &why);
            let finish = widgets::list(&mut c, t, f, y + t.m.card_gap, &[Row::new(l.pick(texts::common::DONE)).trail(Trail::None)]);
            out.extend(hits(&finish.rows, &[Action::Back]));
        }
    }
    let title = match (&job.task, job.outcome.is_none()) {
        (FileTask::Copy { .. }, true) => l.pick(said::COPYING),
        (FileTask::Copy { .. }, false) => l.pick(said::COPY_INCOMPLETE),
        (FileTask::Move { .. }, true) => l.pick(said::MOVING),
        (FileTask::Move { .. }, false) => l.pick(said::MOVE_INCOMPLETE),
        (FileTask::Delete { .. }, true) => l.pick(said::DELETING),
        (FileTask::Delete { .. }, false) => l.pick(said::DELETE_INCOMPLETE),
        (FileTask::Compress { .. }, true) => l.among("正在压缩", "正在壓縮", "Compressing"),
        (FileTask::Compress { .. }, false) => l.among("压缩未完成", "壓縮未完成", "Compression incomplete"),
    };
    Frame::new(t, c, out, title, top)
}

/// A shell on a terminal: the screen it writes, the keys a phone keyboard
/// lacks, and the keyboard, every key of which goes to the shell.
pub fn terminal(cx: &Ctx) -> Frame {
    let (t, f, s) = (cx.t, cx.f, cx.state);
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    keyboard_hits(&mut c, t, f, s, s.lang.pick(texts::keyboard::ENTER), &mut out);
    let l = term::layout(t, f, top);
    term::draw(&mut c, t, f, &l, cx.term);
    let held = cx.term.is_some_and(|term| term.ctrl);
    let keys = term::keys(&mut c, t, f, &l, &term::TERM_KEYS, held);
    out.extend(keys.into_iter().map(|(rect, key)| Hit { rect, action: Action::TermKey(key) }));
    Frame { scrollback: Some((l.card, l.pitch)), ..Frame::new(t, c, out, s.lang.pick(texts::page::TERMINAL), top) }
}

/// A text file being read or edited: its name in the bar, where it is and
/// where the cursor stands, and its lines wrapped on a card beside their
/// numbers. A tap on the text brings up the keyboard under the editor's
/// own keys; the bar that finds and replaces, or the one that goes to a
/// line, takes those keys' place. The round button opens a list of what
/// else can be done, and once the text is changed, the one beside it
/// saves it.
pub fn editor(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let ed = s.editor.as_ref().expect("the editor page shows a file");
    let mut c = page(cx);
    let mut out = Vec::new();
    let under = ed.under();
    if under != Under::Nothing {
        let enter = match &ed.bar {
            None => texts::keyboard::NEW_LINE,
            Some(editor::Bar::Find { field: editor::Field::Query, .. }) => texts::editor::NEXT,
            Some(editor::Bar::Find { field: editor::Field::With, .. }) => texts::editor::REPLACE,
            Some(editor::Bar::Goto { .. }) => texts::editor::GO,
        };
        keyboard_hits(&mut c, t, f, s, l.pick(enter), &mut out);
    }
    let lay = editor::layout(t, editor::cell(t, f), under);
    let held: Vec<EditPart> = s.held.iter().filter_map(|action| if let Action::Edit(part) = action { Some(*part) } else { None }).collect();
    let look = editor::Look { lang: l, held: &held, clip: s.text_clip.is_some() };
    let drawn = editor::draw(&mut c, t, f, &lay, ed, &look);
    out.extend(drawn.parts.into_iter().map(|(rect, part)| Hit { rect, action: Action::Edit(part) }));
    let fields: Vec<(Action, widgets::TextBox)> = drawn
        .fields
        .into_iter()
        .map(|(field, text)| (field.map_or(Action::Caret, |field| Action::Edit(EditPart::Do(EditAct::Into(field)))), text))
        .collect();
    out.extend(fields.iter().filter(|(action, _)| *action == Action::Caret).map(|(action, text)| Hit { rect: text.rect, action: *action }));
    let button = Some((widgets::Glyph::More, Action::Edit(EditPart::Do(EditAct::Menu))));
    let second = ed.changed().then_some((widgets::Glyph::Done, Action::SaveText));
    let menu = ed.menu.then(|| editor_menu(t, f, s));
    let title = editor::name(&ed.path).to_string();
    Frame { header: false, scrollback: Some((lay.card, lay.pitch)), caret: drawn.caret, fields, button, second, menu, ..Frame::new(t, c, out, title, 0.0) }
}

/// The list open under the editor's round button: what else can be done
/// with the text, the choice a finger holds darkened.
pub fn editor_menu(t: &Theme, f: &Fonts, s: &State) -> Menu {
    let l = s.lang;
    let items: Vec<Action> = s.editor_menu_items().into_iter().map(|act| Action::Edit(EditPart::Do(act))).collect();
    let names: Vec<&str> = s
        .editor_menu_items()
        .into_iter()
        .map(|act| match act {
            EditAct::Find => l.pick(texts::editor::FIND_AND_REPLACE),
            EditAct::Goto => l.pick(texts::editor::GO_TO_LINE),
            EditAct::SelectAll => l.pick(texts::editor::SELECT_ALL),
            EditAct::Paste => l.pick(texts::editor::PASTE),
            other => unreachable!("{other:?} is not in the editor's list"),
        })
        .collect();
    let held = items.iter().position(|item| s.held == Some(*item));
    let (canvas, at, rects) = widgets::button_menu(t, f, 0, &names, held);
    Menu { canvas, at, hits: hits(&rects, &items), outside_closes: true }
}

/// The file the editor shows has changes not saved and is about to be
/// left: which file, and whether to save them first. Going back keeps
/// editing.
pub fn unsaved(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let ed = s.editor.as_ref().expect("the page asks about the file the editor shows");
    let mut c = page(cx);
    let top = t.m.content_top;
    let y = widgets::paragraph(&mut c, t, f, top, &texts::editor::unsaved(l, editor::name(&ed.path)));
    use texts::editor as said;
    let rows = [(said::SAVE, said::SAVE_NOTE), (said::DISCARD, said::DISCARD_NOTE)].map(|(title, note)| Row::new(l.pick(title)).subtitle(l.pick(note)));
    let list = widgets::list(&mut c, t, f, y + t.m.dp(12.0), &rows);
    let out = hits(&list.rows, &[Action::LeaveEditor { save: true }, Action::LeaveEditor { save: false }]);
    Frame::new(t, c, out, l.pick(said::UNSAVED_TITLE), top)
}

/// The languages the pages speak, each named in itself, to speak another.
pub fn language(cx: &Ctx) -> Frame {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let rows: Vec<Row> = Lang::ALL.iter().map(|&k| Row::new(k.name()).trail(Trail::Check(k == l))).collect();
    let list = widgets::list(&mut c, t, f, top, &rows);
    let out = hits(&list.rows, &Lang::ALL.map(Action::Language));
    Frame::new(t, fit(c, t, list.bottom), out, l.pick(texts::page::LANGUAGE), top)
}

/// The time zone the status bar's clock and the times on the pages keep.
/// On a phone whose installed system's zone is known, a switch follows it
/// and tells which it is; a phone with no system, or one that has set no
/// zone, shows none. Under it a zone is chosen from a part of the world,
/// whose row names the zone kept while that is one of its own.
pub fn time_zone(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let y = match &s.system_zone {
        Some(zone) => {
            let name = listed(&zone.name).map_or(zone.name.as_str(), |at| l.pick(TIME_ZONES[at].name));
            let system = format!("{} · {name}", fmt::utc_offset(s.now, &zone.rules));
            let follow = Row::new(l.pick(texts::time_zone::FOLLOW_SYSTEM)).subtitle(&system).trail(Trail::Switch(s.follow_system_zone));
            let follow = widgets::list(&mut c, t, f, top, &[follow]);
            out.extend(hits(&follow.rows, &[Action::Toggle(Switch::SystemTimeZone)]));
            widgets::section(&mut c, t, f, follow.bottom, l.pick(texts::time_zone::CHOOSE))
        }
        None => top,
    };
    let kept = s.zone_listed();
    let rows = Region::ALL.map(|region| {
        let row = Row::new(l.pick(region.name()));
        match kept.filter(|&at| TIME_ZONES[at].region == Some(region)) {
            Some(at) => row.trail(Trail::Value(l.pick(TIME_ZONES[at].name))),
            None => row,
        }
    });
    let regions = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(&regions.rows, &Region::ALL.map(|region| Action::Open(Screen::TimeZones(region)))));
    let utc = listed(UTC).expect("UTC is a zone listed");
    let offset = fmt::utc_offset(s.now, fmt::rules(utc));
    let universal = Row::new(l.pick(TIME_ZONES[utc].name)).subtitle(&offset).trail(Trail::Check(kept == Some(utc)));
    let universal = widgets::list(&mut c, t, f, regions.bottom + t.m.card_gap, &[universal]);
    out.extend(hits(&universal.rows, &[Action::TimeZone(utc)]));
    let bottom = widgets::footnote(&mut c, t, f, universal.bottom, l.pick(texts::time_zone::NOTE));
    Frame::new(t, fit(c, t, bottom), out, l.pick(texts::page::TIME_ZONE), top)
}

/// The time zones of one part of the world, from the one furthest behind
/// UTC now to the one furthest ahead, each with how far that is and the
/// cities it is known by.
pub fn time_zones(cx: &Ctx, region: Region) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let mut zones: Vec<usize> = (0..TIME_ZONES.len()).filter(|&at| TIME_ZONES[at].region == Some(region)).collect();
    zones.sort_by_key(|&at| fmt::utc_offset_seconds(s.now, fmt::rules(at)));
    let lines: Vec<String> = zones.iter().map(|&at| format!("{} · {}", fmt::utc_offset(s.now, fmt::rules(at)), l.pick(TIME_ZONES[at].cities))).collect();
    let kept = s.zone_listed();
    let rows: Vec<Row> = zones.iter().zip(&lines).map(|(&at, line)| Row::new(l.pick(TIME_ZONES[at].name)).subtitle(line).trail(Trail::Check(kept == Some(at)))).collect();
    let list = widgets::list(&mut c, t, f, top, &rows);
    let picks: Vec<Action> = zones.iter().map(|&at| Action::TimeZone(at)).collect();
    Frame::new(t, fit(c, t, list.bottom), hits(&list.rows, &picks), l.pick(region.name()), top)
}

/// Saving the logs, as a bug report asks for them.
pub fn logs(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    // The export button sits below the lists; the page has to be longer than
    // the sheet and trimmed to its content so it can be scrolled to.
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::logs::CONTENTS));
    let offered = s.logs_offered();
    let mut rows = Vec::new();
    let mut ticks = Vec::new();
    for (k, log) in LOGS.iter().enumerate().filter(|(_, log)| offered.contains(log)) {
        let (name, note) = match log {
            Log::Recovery => (l.among("恢复日志", "復原日誌", "Recovery log"), l.among("恢复自己的日志，含上次安装 update_engine 和脚本写的。", "復原自己的日誌，含上次安裝 update_engine 和腳本寫的。", "The recovery's own, with what update_engine and the install script wrote.")),
            Log::Kernel => (l.among("内核日志", "核心日誌", "Kernel log"), l.among("这次启动以来的内核消息。", "這次啟動以來的核心訊息。", "The kernel's messages since this start.")),
            Log::System => (l.among("系统日志", "系統日誌", "System log"), l.among("手机自己的程序这次启动以来写的日志。", "手機自己的程式這次啟動以來寫的日誌。", "What the phone's own programs logged since this start.")),
            Log::LastStart => (l.among("上次启动", "上次啟動", "Last start"), l.among("内核上次重启前留在内存里的消息。", "核心上次重啟前留在記憶體裡的訊息。", "What the kernel kept in memory across the last restart.")),
        };
        rows.push(Row::new(name).subtitle(note).trail(Trail::Check(s.logs[k])));
        ticks.push(Action::LogPart(k));
    }
    let parts = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(&parts.rows, &ticks));
    let y = widgets::section(&mut c, t, f, parts.bottom, l.pick(texts::logs::SAVE_TO));
    let storage = l.pick(match cx.state.data.storage_open() {
        true => texts::logs::FOLDER,
        false => texts::decrypt::NEEDED,
    });
    let places = widgets::list(&mut c, t, f, y, &[
        Row::new(l.pick(texts::logs::TEMPORARY)).subtitle(l.pick(texts::logs::TEMPORARY_NOTE)).trail(Trail::Check(s.logs_to == 0)),
        Row::new(place_name(l, Place::Storage)).subtitle(storage).trail(Trail::Check(s.logs_to == 1)),
    ]);
    out.extend(hits(&places.rows, &[Action::LogsTo(0), Action::LogsTo(1)]));
    let y = widgets::footnote(&mut c, t, f, places.bottom, l.pick(texts::logs::NOTE));
    let export = widgets::button(&mut c, t, f, y + t.m.dp(24.0), l.pick(texts::logs::EXPORT));
    out.push(Hit { rect: export, action: Action::ExportLogs });
    Frame::new(t, fit(c, t, export.y + export.h), out, l.pick(texts::page::LOGS), top)
}

/// The words the licence gives for a program's notice, which every
/// language but English reads its own rendering ahead of.
const LICENSE_ORIGINAL: &str = "Skyward\nCopyright (C) 2026 Kirk Lin\n\n\
This program is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version.\n\n\
This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License for more details.\n\n\
You should have received a copy of the GNU General Public License along with this program. If not, see <https://www.gnu.org/licenses/>.";

/// Skyward's own licence.
pub fn license(cx: &Ctx) -> Frame {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let y = widgets::info_card(&mut c, t, f, top, &[(l.pick(texts::license::TERMS_TITLE), l.pick(texts::license::TERMS).to_string())]);
    let bottom = match l.pick(texts::license::ORIGINAL_ALONE) {
        true => widgets::paragraph(&mut c, t, f, y + t.m.dp(4.0), LICENSE_ORIGINAL),
        false => {
            let y = widgets::paragraph(&mut c, t, f, y + t.m.dp(4.0), l.pick(texts::license::NOTICE));
            let y = widgets::section(&mut c, t, f, y, l.pick(texts::license::ORIGINAL));
            widgets::paragraph(&mut c, t, f, y - t.m.dp(16.0), LICENSE_ORIGINAL)
        }
    };
    Frame::new(t, fit(c, t, bottom), Vec::new(), l.pick(texts::page::LICENSE), top)
}

/// The monospaced typeface's licence, which names the copyright holders on
/// its first lines; the image carries the same file beside the font.
const MONO_LICENSE: &str = include_str!("../../../resources/fonts/KirkMono-OFL.txt");

/// The typefaces, as they name themselves, and the terms each is used under.
pub fn font_license(cx: &Ctx) -> Frame {
    let (t, f, l) = (cx.t, cx.f, cx.state.lang);
    let mut c = long_page(cx);
    let top = t.m.content_top;
    let (typeface, version, copyright) = (l.pick(texts::fonts::TYPEFACE), l.pick(texts::fonts::VERSION), l.pick(texts::fonts::COPYRIGHT));
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::fonts::INTERFACE_TEXT));
    let y = widgets::info_card(&mut c, t, f, y, &[
        (typeface, f.info.family.clone()),
        (version, f.info.version.clone()),
        (copyright, f.info.copyright.clone().expect("MiSans names its copyright holder")),
    ]);
    let y = widgets::paragraph(&mut c, t, f, y + t.m.dp(4.0), l.pick(texts::fonts::MISANS));
    let y = widgets::section(&mut c, t, f, y, l.pick(texts::fonts::TERMINAL_TEXT));
    let holders: Vec<&str> = MONO_LICENSE.lines().take_while(|l| l.starts_with("Copyright")).collect();
    let y = widgets::info_card(&mut c, t, f, y, &[
        (typeface, f.mono_info.family.clone()),
        (version, f.mono_info.version.clone()),
        (copyright, holders.join("\n")),
        (l.pick(texts::license::TERMS_TITLE), l.pick(texts::fonts::OFL).to_string()),
    ]);
    let y = widgets::paragraph(&mut c, t, f, y + t.m.dp(4.0), l.pick(texts::fonts::MONO));
    let y = widgets::section(&mut c, t, f, y, l.among("Emoji", "Emoji", "Emoji"));
    let y = widgets::paragraph(
        &mut c,
        t,
        f,
        y,
        l.among(
            "名字里的 emoji 使用 Google 的 Noto Color Emoji 与 Noto Color Emoji Flags 字体，依据 SIL 开源字体许可证 1.1 版随 Skyward 附带，字体文件未经修改。许可证全文位于 /skyward/NotoColorEmoji-OFL.txt，也可在 openfontlicense.org 查看。",
            "名字裡的 emoji 使用 Google 的 Noto Color Emoji 與 Noto Color Emoji Flags 字型，依 SIL 開源字型授權 1.1 版隨 Skyward 附帶，字型檔案未經修改。授權全文位於 /skyward/NotoColorEmoji-OFL.txt，也可在 openfontlicense.org 查看。",
            "Emoji in names use Google's Noto Color Emoji and Noto Color Emoji Flags, bundled with Skyward unmodified under the SIL Open Font License 1.1. The full licence is at /skyward/NotoColorEmoji-OFL.txt, and at openfontlicense.org.",
        ),
    );
    Frame::new(t, fit(c, t, y), Vec::new(), l.pick(texts::page::FONTS), top)
}

/// Which slot the phone starts from next, as the boot control holds it,
/// and what it holds of each; picking the other and swiping switches.
/// While an update is in flight the slot stays as the update set it.
pub fn slot(cx: &Ctx) -> Frame {
    let (t, f, s, i, l) = (cx.t, cx.f, cx.state, cx.info, cx.state.lang);
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let title = l.pick(texts::slot::BOOT_SLOT);
    let Some(current) = i.slot else {
        widgets::list(&mut c, t, f, top, &[Row::new(l.pick(texts::slot::NO_SLOTS)).trail(Trail::None)]);
        return Frame::new(t, c, out, title, top);
    };
    let slots = match &s.boot_slots {
        Some(Ok(slots)) => *slots,
        Some(Err(why)) => {
            let list = widgets::list(&mut c, t, f, top, &[Row::new(l.pick(texts::slot::UNREADABLE)).trail(Trail::None)]);
            widgets::footnote(&mut c, t, f, list.bottom, why);
            return Frame::new(t, c, out, title, top);
        }
        None => return Frame::new(t, c, out, title, top),
    };
    let chosen = s.next_slot.unwrap_or(slots.active);
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::reboot::NEXT_BOOT));
    let titles = [Slot::A, Slot::B].map(|slot| texts::slot::named(l, slot.letter()));
    let subs = [Slot::A, Slot::B].map(|slot| {
        let k = slot.number() as usize;
        l.pick(match (slot == current, slots.bootable[k], slots.successful[k]) {
            (true, false, _) => texts::slot::RUNNING_UNBOOTABLE,
            (true, true, false) => texts::slot::RUNNING_UNSTARTED,
            (true, true, true) => texts::slot::RUNNING,
            (false, false, _) => texts::slot::OTHER_UNBOOTABLE,
            (false, true, false) => texts::slot::OTHER_UNSTARTED,
            (false, true, true) => texts::slot::OTHER,
        })
    });
    let rows: Vec<Row> =
        [Slot::A, Slot::B].iter().enumerate().map(|(k, &slot)| Row::new(&titles[k]).subtitle(subs[k]).trail(Trail::Check(slot == chosen))).collect();
    let list = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(&list.rows, &[Slot::A, Slot::B].map(Action::PickSlot)));
    if let Some(note) = fmt::snapshot_slot_note(l, &i.snapshot) {
        widgets::footnote(&mut c, t, f, list.bottom, note);
        return Frame::new(t, c, out, title, top);
    }
    let y = widgets::footnote(&mut c, t, f, list.bottom, l.pick(texts::slot::SWITCH_NOTE));
    let (label, danger) = confirm_label(Confirm::Slot, cx.state);
    let track = widgets::confirm(&mut c, t, f, y + t.m.dp(24.0), label, danger, s.confirm);
    out.push(Hit { rect: track, action: Action::Confirm(Confirm::Slot) });
    Frame::new(t, c, out, title, top)
}

/// The two systems as big cards one over the other, laid out as the boot
/// slot page lays out its slots: the main system, in the phone's own
/// partitions, and the second, whose files lie in the data partition, or
/// the place to install one, the one that starts next checked. Picking the
/// other and swiping writes its boot images into the slot that starts
/// next, and restarts into it. Under them, the second system, and removing
/// it.
pub fn systems(cx: &Ctx) -> Frame {
    let (t, f, s, i, l) = (cx.t, cx.f, cx.state, cx.info, cx.state.lang);
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let title = l.pick(texts::page::DUAL_BOOT);
    // While the boot partitions are written, or the second system removed,
    // the page only says so: of a switch the system asked for, perhaps
    // before the systems are read.
    if let Some(work) = s.systems_work {
        let (heading, detail) = match work {
            SystemsWork::Switching(to) => {
                let name = match (&s.systems, to) {
                    (Some(Ok(systems)), Who::Installed) => Some(systems.installed.name.as_str()),
                    (Some(Ok(systems)), Who::Other) => systems.other.as_ref().map(|o| o.name.as_str()),
                    _ => None,
                };
                let heading = match name {
                    Some(name) => texts::systems::switching_to(l, name),
                    None => l.pick(texts::systems::SWITCHING).to_string(),
                };
                (heading, l.pick(texts::systems::WRITING_BOOT_IMAGES))
            }
            SystemsWork::Removing => (l.pick(texts::systems::REMOVING).to_string(), l.pick(texts::systems::GIVING_ROOM_BACK)),
        };
        let y = widgets::progress_card(&mut c, t, f, top, &heading, detail, None);
        let y = widgets::footnote(&mut c, t, f, y, l.pick(texts::systems::KEEP_POWER));
        return Frame::new(t, fit(c, t, y), out, title, top);
    }
    let systems = match &s.systems {
        Some(Ok(systems)) => systems,
        Some(Err(why)) => {
            let list = widgets::list(&mut c, t, f, top, &[Row::new(l.pick(texts::systems::UNREADABLE)).trail(Trail::None)]);
            let y = widgets::footnote(&mut c, t, f, list.bottom, why);
            return Frame::new(t, fit(c, t, y), out, title, top);
        }
        None => return Frame::new(t, fit(c, t, top), out, title, top),
    };
    let starts = starting(systems);
    let chosen = s.system_pick.unwrap_or(starts);
    let second_role = l.pick(texts::systems::SECOND);
    // Boot partitions that hold a second system's image nothing is kept of
    // start neither system the page knows.
    let main = SystemCard {
        role: l.pick(texts::systems::MAIN),
        name: &systems.installed.name,
        detail: systems.installed.version.as_deref().unwrap_or_default(),
        mark: SystemMark::Check(chosen == Who::Installed && systems.held != Held::Unrecorded),
    };
    let second = match &systems.other {
        Some(other) => SystemCard { role: second_role, name: &other.name, detail: &other.version, mark: SystemMark::Check(chosen == Who::Other) },
        None => SystemCard {
            role: second_role,
            name: l.pick(texts::systems::INSTALL),
            detail: l.pick(texts::systems::CHOOSE_PACKAGE),
            mark: SystemMark::Opens,
        },
    };
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::reboot::NEXT_BOOT));
    let shown = widgets::system_cards(&mut c, t, f, y, &[main, second]);
    let second_opens = match systems.other {
        Some(_) => Action::PickSystem(Who::Other),
        None => Action::Open(Screen::Install),
    };
    out.extend(hits(&shown.rows, &[Action::PickSystem(Who::Installed), second_opens]));
    let mut y = shown.bottom + t.m.dp(12.0);
    if let Some(why) = &s.system_notice {
        y = widgets::info_card(&mut c, t, f, y, &[(l.pick(texts::systems::SECOND_FAILED), why.clone())]);
    }
    if chosen != starts {
        match (chosen, fmt::snapshot_system_note(l, &i.snapshot)) {
            (Who::Other, Some(note)) => y = widgets::footnote(&mut c, t, f, y, note),
            _ => {
                let (label, danger) = confirm_label(Confirm::SwitchSystem, s);
                let track = widgets::confirm(&mut c, t, f, y + t.m.dp(12.0), label, danger, s.confirm);
                out.push(Hit { rect: track, action: Action::Confirm(Confirm::SwitchSystem) });
                y = track.y + track.h;
            }
        }
    }
    y = widgets::footnote(&mut c, t, f, y, l.pick(texts::systems::WHAT));
    match systems.held {
        Held::Recorded => {}
        Held::Rewritten => y = widgets::footnote(&mut c, t, f, y, l.pick(texts::systems::REWRITTEN)),
        Held::Unrecorded => y = widgets::footnote(&mut c, t, f, y, l.pick(texts::systems::UNRECORDED)),
    }
    if systems.other.is_some() && systems.changed {
        y = widgets::footnote(&mut c, t, f, y, l.pick(texts::systems::CHANGED));
    }
    if let Some(other) = &systems.other {
        y = widgets::section(&mut c, t, f, y, second_role);
        let size = fmt::bytes(other.size);
        let facts = widgets::list(&mut c, t, f, y, &[Row::new(l.pick(texts::systems::SPACE_USED)).trail(Trail::Text(&size))]);
        let mounted = matches!(s.data, Data::Open | Data::Locked { .. });
        let remove = Row::new(l.pick(texts::systems::REMOVE)).tint(t.pal.danger);
        let (remove, act) = match mounted {
            true => (remove.trail(Trail::None), Action::AskDelete),
            false => (remove.subtitle(l.pick(texts::decrypt::NEEDED)), Action::Open(Screen::Decrypt)),
        };
        let removing = widgets::list(&mut c, t, f, facts.bottom + t.m.card_gap, &[remove]);
        out.extend(hits(&removing.rows, &[act]));
        y = removing.bottom;
        if s.asking_delete && mounted {
            let ask = l.pick(match starts {
                Who::Other => texts::systems::ASK_REMOVE_RUNNING,
                Who::Installed => texts::systems::ASK_REMOVE,
            });
            let y2 = widgets::footnote(&mut c, t, f, y, ask);
            let (label, danger) = confirm_label(Confirm::RemoveSystem, s);
            let track = widgets::confirm(&mut c, t, f, y2 + t.m.dp(24.0), label, danger, s.confirm);
            out.push(Hit { rect: track, action: Action::Confirm(Confirm::RemoveSystem) });
            y = track.y + track.h;
        }
    }
    Frame::new(t, fit(c, t, y), out, title, top)
}

/// The phone's own fastbootd serving the computer: whether it runs, how far
/// the computer has the port, and where to go from here, chosen with the
/// keys and lit where they are.
pub fn fastboot(cx: &Ctx) -> Frame {
    let (t, f, s, i, l) = (cx.t, cx.f, cx.state, cx.info, cx.state.lang);
    let mut c = page(cx);
    let top = t.m.content_top;
    let running = l.pick(if s.fastboot.running { texts::fastboot::RUNNING } else { texts::fastboot::NOT_RUNNING });
    let link = l.pick(match s.fastboot.link {
        UsbLink::Connected => texts::fastboot::CONNECTED,
        UsbLink::Connecting => texts::fastboot::CONNECTING,
        UsbLink::Unplugged => texts::fastboot::NO_COMPUTER,
    });
    let slot = i.slot.map(|s| s.letter());
    let mut facts = vec![
        Row::new("fastbootd").trail(Trail::Text(running)),
        Row::new("USB").trail(Trail::Text(link)),
        Row::new(l.pick(texts::specs::CODENAME)).trail(Trail::Text(&i.codename)),
    ];
    if let Some(letter) = slot {
        facts.push(Row::new(l.pick(texts::slot::CURRENT)).trail(Trail::Text(letter)));
    }
    let y = widgets::section_first(&mut c, t, f, top, l.pick(texts::fastboot::STATUS));
    let state = widgets::list(&mut c, t, f, y, &facts);
    let y = widgets::footnote(&mut c, t, f, state.bottom, l.pick(texts::fastboot::NOTE));
    let y = widgets::section(&mut c, t, f, y, l.pick(texts::fastboot::LEAVE));
    let rows: Vec<Row> = FASTBOOT_CHOICES.iter().map(|&(title, _)| Row::new(l.pick(title)).trail(Trail::None)).collect();
    let choices = widgets::list(&mut c, t, f, y, &rows);
    let actions: Vec<Action> = FASTBOOT_CHOICES.iter().map(|&(_, action)| action).collect();
    let out = hits(&choices.rows, &actions);
    widgets::footnote(&mut c, t, f, choices.bottom, l.pick(texts::fastboot::KEYS));
    Frame { back: false, ..Frame::new(t, c, out, "Fastboot", top) }
}

/// Where to go once what the system asked for has stopped or cannot be
/// done, in the order the pages list them.
const AFTERWARDS: [(Text, Action); 3] = [
    (texts::installed::REBOOT_TO_SYSTEM, Action::RebootTo(Target::System)),
    (texts::afterwards::ENTER_RECOVERY, Action::Dismiss),
    (texts::reboot::target::POWER_OFF, Action::RebootTo(Target::PowerOff)),
];

/// The list of [`AFTERWARDS`] at `y`, and where it ends. Work the user
/// chose in the recovery goes back to its home page, rather than into it.
fn afterwards(c: &mut Canvas, t: &Theme, f: &Fonts, l: Lang, y: f32, asked: bool, out: &mut Vec<Hit>) -> f32 {
    let rows: Vec<Row> = AFTERWARDS
        .iter()
        .map(|&(title, action)| Row::new(l.pick(if action == Action::Dismiss && !asked { texts::afterwards::BACK_HOME } else { title })).trail(Trail::None))
        .collect();
    let choices = widgets::list(c, t, f, y, &rows);
    out.extend(hits(&choices.rows, &AFTERWARDS.map(|(_, action)| action)));
    choices.bottom
}

/// Erasing: each part and how far it has come, and once erasing has
/// stopped, why. What the system asked for leaves on its own once it is
/// done, and offers where to go only if it stops; what the user chose
/// offers where to go once it ends either way.
pub fn erase(cx: &Ctx) -> Frame {
    use std::cmp::Ordering;
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let e = &s.erase;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let failed = matches!(e.outcome, Some(Err(_)));
    // Only a part that went wrong was under way; whatever else stopped
    // erasing stopped it before any part began.
    let begun = !failed || matches!(e.outcome, Some(Err(EraseStop::Failed(..))));
    let heading = l.pick(match &e.outcome {
        None => texts::wipe::WIPING,
        Some(Ok(())) => texts::wipe::WIPED,
        Some(Err(_)) => texts::wipe::INCOMPLETE,
    });
    let mut y = widgets::section_first(&mut c, t, f, top, heading);
    if !e.parts.is_empty() {
        let states: Vec<String> = (0..e.parts.len())
            .map(|k| match (k.cmp(&e.done), failed) {
                (Ordering::Less, _) => match e.sizes[k] {
                    Some(bytes @ 1..) => texts::wipe::wiped_size(l, fmt::bytes(bytes)),
                    _ => l.pick(texts::wipe::WIPED).into(),
                },
                (Ordering::Equal, false) => match e.progress {
                    Some((done, total)) if total > 0 => texts::wipe::wiping_share(l, percent(share(done, total))),
                    _ => l.pick(texts::wipe::WIPING).into(),
                },
                (Ordering::Equal, true) if begun => l.pick(texts::common::UNFINISHED).into(),
                (Ordering::Greater, false) => l.pick(texts::common::WAITING).into(),
                (Ordering::Equal | Ordering::Greater, true) => l.pick(texts::wipe::NOT_WIPED).into(),
            })
            .collect();
        // With only the backups kept, what goes of internal storage is the
        // rest of it.
        let name = |part: Part| match (part, e.keep) {
            (Part::Storage, Keep::Backups) => l.pick(texts::wipe::part::STORAGE_REST),
            _ => fmt::part(l, part),
        };
        let rows: Vec<Row> = e.parts.iter().zip(&states).map(|(&part, state)| Row::new(name(part)).trail(Trail::Text(state))).collect();
        y = widgets::list(&mut c, t, f, y, &rows).bottom;
    }
    let keeping = e.reset && e.keep != Keep::Nothing;
    let leaving = l.pick(if s.asked.shutdown_after { texts::parts::leaving::POWER_OFF } else { texts::parts::leaving::REBOOT });
    let notes: Vec<String> = match (&e.outcome, e.asked, e.reset) {
        (Some(Err(stop)), _, _) => {
            let (what, detail) = fmt::erase_stop(l, stop);
            std::iter::once(what).chain(detail).collect()
        }
        (_, true, true) if keeping => vec![l.pick(texts::reset::AFTER_KEEPING).into(), leaving.into()],
        (_, true, true) => {
            let leaving = match s.asked.shutdown_after {
                true => texts::erase::ALL_THEN_POWER_OFF,
                false => texts::erase::ALL_THEN_REBOOT,
            };
            vec![l.pick(leaving).into()]
        }
        (_, true, false) => vec![leaving.into()],
        (None, false, _) => vec![l.pick(texts::wipe::KEEP_POWER).into()],
        (Some(Ok(())), false, true) if keeping => vec![l.pick(texts::reset::AFTER_KEEPING).into()],
        (Some(Ok(())), false, true) => vec![l.pick(texts::erase::MADE_ANEW).into()],
        (Some(Ok(())), false, false) => Vec::new(),
    };
    // A reset that kept files tells what it left, once it is through.
    if let (true, Some(Ok(()))) = (keeping, &e.outcome) {
        let below = widgets::section(&mut c, t, f, y, l.pick(texts::reset::KEPT));
        y = reset_rows(&mut c, t, f, below, &reset_keeps(s, e.keep, e.keep_systems));
    }
    for note in &notes {
        y = widgets::footnote(&mut c, t, f, y, note);
    }
    if let (true, Some(reason)) = (e.asked, &s.asked.reason) {
        y = widgets::info_card(&mut c, t, f, y + t.m.dp(12.0), &[(l.pick(texts::installing::REASON), reason.clone())]);
    }
    if failed || (!e.asked && e.outcome.is_some()) {
        let below = widgets::section(&mut c, t, f, y, l.pick(texts::common::ACTIONS));
        y = afterwards(&mut c, t, f, l, below, e.asked, &mut out);
    }
    let title = l.pick(match (e.reset, e.asked) {
        (true, _) => texts::wipe::RESET,
        (false, true) => texts::erase::WIPE_CACHE,
        (false, false) => texts::page::WIPE,
    });
    Frame { back: false, ..Frame::new(t, fit(c, t, y), out, title, top) }
}

/// The system could not start Android and asks whether to erase all user
/// data: start it again, look around the recovery first, or go on to the
/// factory reset page.
pub fn cant_start(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let mut y = widgets::paragraph(&mut c, t, f, top, l.pick(texts::cant_start::WHAT));
    if let Some(reason) = &s.asked.reason {
        y = widgets::info_card(&mut c, t, f, y + t.m.dp(12.0), &[(l.pick(texts::installing::REASON), reason.clone())]);
    }
    y = widgets::section(&mut c, t, f, y, l.pick(texts::common::ACTIONS));
    let rows = [
        Row::new(l.pick(texts::common::TRY_AGAIN)).subtitle(l.pick(texts::cant_start::STARTS_AGAIN)).trail(Trail::None),
        Row::new(l.pick(texts::afterwards::ENTER_RECOVERY)).subtitle(l.pick(texts::cant_start::WIPES_NOTHING)).trail(Trail::None),
        Row::new(l.pick(texts::wipe::RESET)).subtitle(l.pick(texts::wipe::RESET_SUB)),
    ];
    let choices = widgets::list(&mut c, t, f, y, &rows);
    out.extend(hits(&choices.rows, &[Action::RebootTo(Target::System), Action::Dismiss, Action::Open(Screen::FactoryReset)]));
    Frame { back: false, ..Frame::new(t, c, out, l.pick(texts::cant_start::TITLE), top) }
}

/// Something the system asked of the recovery that it does not do: what
/// was asked, and where to go instead.
pub fn unhandled(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let mut c = page(cx);
    let mut out = Vec::new();
    let top = t.m.content_top;
    let mut items = vec![(l.pick(texts::unhandled::REQUEST), s.asked.unhandled.clone().unwrap_or_default())];
    if let Some(reason) = &s.asked.reason {
        items.push((l.pick(texts::installing::REASON), reason.clone()));
    }
    let y = widgets::info_card(&mut c, t, f, top, &items);
    let y = widgets::footnote(&mut c, t, f, y, l.pick(texts::unhandled::NOTE));
    let y = widgets::section(&mut c, t, f, y, l.pick(texts::common::ACTIONS));
    afterwards(&mut c, t, f, l, y, true, &mut out);
    Frame { back: false, ..Frame::new(t, c, out, l.pick(texts::unhandled::TITLE), top) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::BackupRefusal;

    fn job(restore: bool, checks: bool) -> BackupJob {
        let plan = vec![("boot".into(), 200), ("system".into(), 800)];
        BackupJob { restore, place: Place::Storage, checks, plan, at: None, outcome: None, stopping: false }
    }

    fn at(item: usize, done: u64, of: u64, checking: bool) -> BackupAt {
        BackupAt { item, done, of, checking }
    }

    #[test]
    fn a_script_shows_its_last_line_until_skyward_goes_back() {
        let said = ["- Flashing boot".to_string(), "  ".to_string()];
        let l = Lang::Hans;
        assert_eq!(script_stage(l, None, &[]), ("正在运行安装脚本", None));
        assert_eq!(script_stage(Lang::En, None, &[]), ("Running the install script", None));
        assert_eq!(script_stage(l, Some(&Stage::Script { thousandths: 250 }), &said), ("- Flashing boot", Some(0.25)), "past a blank line");
        assert_eq!(script_stage(l, Some(&Stage::Reflashing { done: 1, total: 4 }), &said), ("正在重新刷入 Skyward", Some(0.25)));
        assert_eq!(update_stage(Lang::En, Some(&Stage::Reflashing { done: 3, total: 4 })), ("Flashing Skyward again".to_string(), Some(0.75)));
        assert_eq!(update_stage(Lang::Hant, Some(&Stage::Writing { done: 1, total: 4 })).0, "第 1 步，共 3 步：寫入新系統 25%");
    }

    #[test]
    fn a_backup_checks_its_parts_last_and_a_restore_first() {
        // Halfway through writing system, 600 of the 1000 bytes: the first
        // of two passes, then the second.
        assert_eq!(job_progress(&job(false, true), &at(1, 400, 800, false)), (0.3, 600));
        assert_eq!(job_progress(&job(false, true), &at(1, 400, 800, true)), (0.8, 600));
        assert_eq!(job_progress(&job(false, false), &at(1, 400, 800, false)), (0.6, 600), "without a check, writing is all");
        assert_eq!(job_progress(&job(true, true), &at(0, 100, 200, true)), (0.05, 100));
        assert_eq!(job_progress(&job(true, true), &at(0, 100, 200, false)), (0.55, 100));
    }

    #[test]
    fn each_part_says_where_it_stands() {
        let states = |j: &BackupJob| (0..2).map(|k| part_state(Lang::Hans, j, k)).collect::<Vec<_>>();
        let mut b = job(false, true);
        assert_eq!(states(&b), ["等待中", "等待中"]);
        b.at = Some(at(1, 400, 800, false));
        assert_eq!(states(&b), ["已备份", "正在备份 50%"]);
        b.at = Some(at(0, 50, 200, true));
        assert_eq!(states(&b), ["正在校验 25%", "已备份"]);
        b.outcome = Some(BackupEnd::Failed("the backup does not hold what was stored".into()));
        assert_eq!(states(&b), ["未完成", "未校验"]);
        b.outcome = Some(BackupEnd::Saved("20261021-141639".into()));
        assert_eq!(states(&b), ["已校验", "已校验"]);
        let mut r = job(true, true);
        r.at = Some(at(1, 0, 800, true));
        assert_eq!(states(&r), ["已校验", "正在校验 0%"]);
        r.at = Some(at(0, 200, 400, false));
        assert_eq!(states(&r), ["正在恢复 50%", "已校验"]);
        r.outcome = Some(BackupEnd::Failed("write /dev/block/by-name/boot_b".into()));
        assert_eq!(states(&r), ["未完成", "未恢复"]);
        r.at = None;
        r.outcome = Some(BackupEnd::Refused(BackupRefusal::OlderAndroid { was: "17".into(), now: "16".into() }));
        assert_eq!(states(&r), ["未开始", "未开始"]);
    }

    #[test]
    fn each_part_says_where_it_stands_in_the_language() {
        let mut b = job(false, true);
        b.at = Some(at(1, 400, 800, false));
        assert_eq!((0..2).map(|k| part_state(Lang::En, &b, k)).collect::<Vec<_>>(), ["Backed up", "Backing up 50%"]);
        let mut r = job(true, true);
        r.at = Some(at(0, 200, 400, false));
        assert_eq!((0..2).map(|k| part_state(Lang::Hant, &r, k)).collect::<Vec<_>>(), ["正在還原 50%", "已驗證"]);
    }
    #[test]
    fn an_application_row_uses_the_apks_own_icon() {
        let mut app = crate::app::AppRow {
            package: "com.example.one".into(),
            label: "Example".into(),
            dir: "/data/app/com.example.one".into(),
            size: 1,
            installed: 0,
            updated: 0,
            system: false,
            disabled: false,
            icon: None,
        };
        assert!(app_row(&app, PURPLE).image.is_none(), "without an icon the row keeps the Layers tile");
        app.icon = Some(crate::appicon::AppIcon { side: 1, rgba: vec![230, 40, 40, 255] });
        assert!(app_row(&app, PURPLE).image.is_some(), "the app's own icon is drawn when it has one");
    }

}

/// Draw one layer of a mountain silhouette: trapezoids under each line segment.
fn wallpaper_ridge_layer(c: &mut Canvas, x0: f32, y0: f32, w: f32, h: f32, pts: &[(f32, f32)], base: f32, fill: Rgba, edge: Rgba, thick: f32) {
    for p in pts.windows(2) {
        let (ax, ay) = (x0 + p[0].0 * w, y0 + p[0].1 * h);
        let (bx, by) = (x0 + p[1].0 * w, y0 + p[1].1 * h);
        c.fill_convex(&[(ax, ay), (bx, by), (bx, base), (ax, base)], fill);
        c.line(ax, ay, bx, by, thick, edge);
    }
    if base < y0 + h {
        c.fill_rect(x0, base, w, y0 + h - base, fill);
    }
}

/// The home page's wallpaper at the screen's size: the base and art of the
/// chosen preset. The home page paints it behind its scrolling cards.
pub fn paint_wallpaper(c: &mut Canvas, t: &Theme, which: u8) {
    if which == 0 {
        return;
    }
    let w = t.m.w as f32;
    let h = t.m.h as f32;
    let accent = t.pal.accent;
    let thick = t.m.dp(1.0);
    match which {
        1 => {
            c.fill_rect(0.0, 0.0, w, h, Rgba::rgb(0x0b, 0x14, 0x20));
            for i in 0..28u32 {
                let sx = w * (((i * 37) % 97) as f32 + 0.5) / 97.0;
                let sy = t.m.dp(4.0) + t.m.dp(62.0) * (((i * 53) % 89) as f32 / 89.0);
                c.fill_circle(sx, sy, t.m.dp(0.5) + t.m.dp(0.4) * (i % 2) as f32, mix(Rgba::rgb(0x0b, 0x14, 0x20), Rgba::rgb(255, 255, 255), 0.32));
            }
            c.fill_circle(w * 0.80, h * 0.047, t.m.dp(22.0), mix(accent, Rgba::rgb(255, 255, 255), 0.08));
            let far = Rgba::rgb(0x39, 0x50, 0x66);
            let mid = Rgba::rgb(0x22, 0x32, 0x47);
            let near = Rgba::rgb(0x0a, 0x10, 0x17);
            wallpaper_ridge_layer(c, 0.0, 0.0, w, h, &[(0.0, 0.64), (0.10, 0.50), (0.20, 0.60), (0.33, 0.39), (0.43, 0.57), (0.55, 0.48), (0.68, 0.65), (0.79, 0.55), (0.90, 0.64), (1.0, 0.57)], h * 0.64, far, mix(far, accent, 0.42), thick);
            wallpaper_ridge_layer(c, 0.0, 0.0, w, h, &[(0.0, 0.77), (0.15, 0.63), (0.27, 0.73), (0.39, 0.55), (0.51, 0.74), (0.63, 0.62), (0.78, 0.79), (0.92, 0.68), (1.0, 0.74)], h * 0.77, mid, mix(mid, accent, 0.32), thick);
            wallpaper_ridge_layer(c, 0.0, 0.0, w, h, &[(0.0, 0.88), (0.14, 0.77), (0.28, 0.88), (0.42, 0.76), (0.58, 0.92), (0.72, 0.80), (0.87, 0.92), (1.0, 0.82)], h * 0.88, near, mix(near, accent, 0.43), thick);
        }
        2 => {
            c.fill_rect(0.0, 0.0, w, h, Rgba::rgb(0x0b, 0x0d, 0x14));
            let cx = w * 0.70;
            let cy = h * 0.045;
            for (i, k) in [0.17f32, 0.29, 0.42, 0.56, 0.71].iter().enumerate() {
                let r = w * *k;
                c.stroke_circle(cx, cy, r, t.m.dp(1.0), mix(Rgba::rgb(0x2b, 0x30, 0x40), accent, i as f32 * 0.12));
            }
            c.fill_circle(cx - w * 0.42, cy + w * 0.42, t.m.dp(4.0), accent);
            c.fill_circle(cx + w * 0.56, cy + w * 0.56, t.m.dp(4.0), Rgba::rgb(0x6e, 0xa8, 0xff));
            c.fill_circle(cx, cy, t.m.dp(7.0), mix(accent, Rgba::rgb(255, 255, 255), 0.12));
        }
        3 => {
            let bg = Rgba::rgb(0x0b, 0x0b, 0x0d);
            c.fill_rect(0.0, 0.0, w, h, bg);
            let step = t.m.dp(20.0);
            let mut j = 0i32;
            let mut y = step * 0.5;
            while y < h {
                let mut i = 0i32;
                let mut x = step * 0.5;
                while x < w {
                    let t01 = 0.25 + 0.55 * (i as f32 / (w / step)) * (j as f32 / (h / step));
                    let r = t.m.dp(0.8) + t.m.dp(0.6) * t01;
                    let col = if (i * 17 + j * 31) % 43 == 0 { accent } else { mix(bg, Rgba::rgb(0xd1, 0xd7, 0xe0), 0.10 + t01 * 0.16) };
                    c.fill_circle(x, y, r, col);
                    i += 1;
                    x += step;
                }
                j += 1;
                y += step;
            }
        }
        _ => {}
    }
}

/// Small sample of a wallpaper for its choice card, inside the given box.
fn paint_wallpaper_sample(c: &mut Canvas, t: &Theme, x: f32, y: f32, w: f32, h: f32, which: u8) {
    let thick = t.m.dp(0.67);
    match which {
        1 => {
            c.fill_rect(x, y, w, h, Rgba::rgb(0x0b, 0x14, 0x20));
            c.fill_circle(x + w * 0.78, y + h * 0.35, h * 0.15, t.pal.accent);
            wallpaper_ridge_layer(c, x, y, w, h, &[(0.0, 0.62), (0.12, 0.42), (0.25, 0.62), (0.38, 0.34), (0.50, 0.60), (0.65, 0.48), (0.78, 0.68), (0.90, 0.55), (1.0, 0.68)], y + h * 0.75, Rgba::rgb(0x39, 0x50, 0x66), mix(Rgba::rgb(0x39, 0x50, 0x66), t.pal.accent, 0.42), thick);
            wallpaper_ridge_layer(c, x, y, w, h, &[(0.0, 0.82), (0.16, 0.68), (0.30, 0.82), (0.46, 0.64), (0.62, 0.86), (0.78, 0.72), (0.92, 0.86), (1.0, 0.80)], y + h * 0.94, Rgba::rgb(0x1a, 0x28, 0x37), mix(Rgba::rgb(0x1a, 0x28, 0x37), t.pal.accent, 0.36), thick);
        }
        2 => {
            c.fill_rect(x, y, w, h, Rgba::rgb(0x0b, 0x0d, 0x14));
            let cx = x + w * 0.65;
            let cy = y + h * 0.5;
            for (i, k) in [0.17f32, 0.29, 0.42, 0.56].iter().enumerate() {
                c.stroke_circle(cx, cy, h * *k, thick, mix(Rgba::rgb(0x2b, 0x30, 0x40), t.pal.accent, i as f32 * 0.14));
            }
            c.fill_circle(cx + h * 0.29 * 0.86, cy - h * 0.29 * 0.5, h * 0.035, t.pal.accent);
            c.fill_circle(cx, cy, h * 0.04, mix(t.pal.accent, Rgba::rgb(255, 255, 255), 0.12));
        }
        3 => {
            c.fill_rect(x, y, w, h, Rgba::rgb(0x0b, 0x0b, 0x0d));
            let step = (h / 8.0).max(t.m.dp(3.0));
            let mut yy = y + step * 0.5;
            let mut j = 0;
            while yy < y + h {
                let mut xx = x + step * 0.5;
                let mut i = 0;
                while xx < x + w {
                    let col = if (i + j * 3) % 23 == 0 { t.pal.accent } else { mix(Rgba::rgb(0x0b, 0x0b, 0x0d), Rgba::rgb(0xd1, 0xd7, 0xe0), 0.16 + ((i + j) % 5) as f32 * 0.03) };
                    c.fill_circle(xx, yy, (h * 0.008).max(1.1), col);
                    i += 1; xx += step;
                }
                j += 1; yy += step;
            }
        }
        _ => {
            c.fill_rect(x, y, w, h, Rgba::rgb(0, 0, 0));
            c.line(x + w * 0.38, y + h * 0.4, x + w * 0.62, y + h * 0.6, thick * 2.0, Rgba::rgb(0x3a, 0x3d, 0x44));
            c.line(x + w * 0.62, y + h * 0.4, x + w * 0.38, y + h * 0.6, thick * 2.0, Rgba::rgb(0x3a, 0x3d, 0x44));
        }
    }
}

/// The Wallpaper page: four presets, in the same graphite cards as the theme page.
pub fn home_wallpaper(cx: &Ctx) -> Frame {
    let (t, f, s, l) = (cx.t, cx.f, cx.state, cx.state.lang);
    let m = &t.m;
    let mut c = long_page(cx);
    let mut out = Vec::new();
    let top = m.content_top;
    let gap = m.dp(12.0);
    let w = (m.w as f32 - m.margin * 2.0 - gap) / 2.0;
    let h = m.dp(146.0);
    let names = [texts::home_wallpaper::NONE, texts::home_wallpaper::RIDGE, texts::home_wallpaper::ORBIT, texts::home_wallpaper::DOTS];
    for (i, name) in names.iter().enumerate() {
        let x = m.margin + (i % 2) as f32 * (w + gap);
        let y = top + (i / 2) as f32 * (h + gap);
        c.fill_round_rect(x, y, w, h, m.dp(22.0), t.pal.card);
        paint_wallpaper_sample(&mut c, t, x + m.dp(10.0), y + m.dp(10.0), w - m.dp(20.0), h - m.dp(56.0), i as u8);
        c.text_top(&f.heading, l.pick(*name), x + m.dp(16.0), y + h - m.dp(37.0), m.row_title_px, t.pal.text, Some(w - m.dp(32.0)));
        if s.wallpaper == i as u8 {
            c.stroke_round_rect(x + 1.0, y + 1.0, w - 2.0, h - 2.0, m.dp(21.0), m.dp(2.0), t.pal.accent);
        }
        out.push(Hit { rect: Rect::new(x, y, w, h), action: Action::HomeWallpaper(i as u8) });
    }
    let bottom = top + 2.0 * (h + gap) - gap;
    let note = widgets::footnote(&mut c, t, f, bottom + m.dp(6.0), l.pick(texts::home_wallpaper::NOTE));
    Frame::new(t, c.crop_height(fitted(t, note)), out, l.pick(texts::page::HOME_WALLPAPER), top)
}
