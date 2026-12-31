//! The settings the pages keep from one start of the recovery to the next:
//! the Settings page's, the install page's options, what a backup takes and
//! where it goes, and which logs are exported where. They are kept as JSON,
//! each value as what it means, a language as its locale, a time in seconds,
//! a time zone by its name in the tz database, a part or a place by its
//! name, so a later version that lists them otherwise reads them the same.

use crate::Lang;
use crate::app::{Place, SCREEN_OFF, State, SystemZone, TIME_ZONES};
use crate::theme::ThemeKind;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// How long settings stand unchanged before they are written, so a slider
/// dragged across the page is written once, after the hand stops.
pub const WAIT_MS: u64 = 2000;

/// The parts a backup takes, by name, in the order of the backup page.
const PARTS: [&str; 5] = ["boot", "system", "data", "media", "modem"];
/// Where a backup goes, by name.
const STORAGE: &str = "storage";
const USB_DRIVE: &str = "usb_drive";
/// The logs exported, and where they go, by name, in the order of the page
/// that exports them.
const LOGS: [&str; 2] = ["recovery", "kernel"];
const LOG_PLACES: [&str; 2] = ["temporary", "storage"];

/// The settings as they are kept. A value missing is the one a recovery
/// starts with, and one this version does not know is left out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The language chosen on the language page, as a locale; none while
    /// the pages speak the one the system names.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The language the pages last spoke, as a locale, for a start that
    /// names none, as fastboot's does.
    pub spoken: Option<String>,
    /// The theme chosen by hand, by the name the appearance page keeps.
    /// Settings written before there were four themes have none, and their
    /// old `dark` choice becomes the matching Dawn or Obsidian.
    #[serde(default)]
    pub theme: Option<String>,
    /// Follow the installed system's dark mode.
    #[serde(default)]
    pub follow_system: bool,
    /// Dawn through the day and Obsidian at night.
    #[serde(default)]
    pub night_theme: bool,
    /// Wallpaper behind the home page: 0 none, 1 ridge, 2 orbit, 3 dots.
    #[serde(default)]
    pub wallpaper: u8,
    pub dark: bool,
    /// The brightness slider's place, from 0 at its left end to 1.
    pub brightness: f32,
    /// How long the screen stays on with nothing touched, in seconds; 0
    /// keeps it on.
    pub screen_off: u64,
    /// The clock keeps the time zone the installed system is set to.
    pub follow_system_time_zone: bool,
    /// The time zone chosen on its pages, by its name in the tz database.
    pub time_zone: String,
    /// The time zone the installed system was last seen set to, by its
    /// name in the tz database, for a start before the data partition
    /// opens.
    pub system_time_zone: Option<String>,
    pub vibrate: bool,
    /// Two taps on the dark panel light it again.
    pub double_tap: bool,
    /// Keep the lock screen's password for the starts that follow.
    pub remember_password: bool,
    /// Whether the WLAN was on at the last start, and is turned on again.
    pub wlan: bool,
    /// Whether the experimental Bluetooth controller was on at the last
    /// start, and is turned on again.
    #[serde(default)]
    pub bluetooth: bool,
    /// The Bluetooth audio device connected last, to connect again at a
    /// start once the controller is up.
    #[serde(default)]
    pub bluetooth_device: Option<String>,
    /// Whether the WLAN joins the saved networks it finds in reach.
    pub wlan_auto: bool,
    /// Whether the passwords typed for networks are kept.
    pub wlan_remember: bool,
    /// The address given by hand, where one is: taken instead of DHCP's.
    pub wlan_static: Option<StaticV4>,
    /// The look of the lock screen, as the AERA-style editor left it.
    #[serde(default)]
    pub lock: crate::lock::LockSkin,
    /// The AERA screen lock, independent of Android's own.
    #[serde(default)]
    pub lock_credential: Option<crate::lock::LockCredential>,
    /// How blurred the lock screen's backdrop is, from 0 to 1.
    pub lock_blur: f32,
    /// How opaque the cards are, from 0 to 1.
    #[serde(default = "one")]
    pub card_opacity: f32,
    /// The vibration slider's place, from 0 at its left end to 1.
    pub vibration: f32,
    /// A computer connected over USB is offered internal storage.
    pub file_transfer: bool,
    /// The charger's current limit is raised while the recovery runs.
    pub fast_charge: bool,
    /// A computer connected over USB gets a root shell over adb.
    pub adb: bool,
    pub install: Install,
    pub backup: Backup,
    pub logs: Logs,
    /// The recording's settings, by their place among what its page offers.
    #[serde(default = "record_scale")]
    pub record_scale: usize,
    #[serde(default = "record_quality")]
    pub record_quality: usize,
    #[serde(default = "record_fps")]
    pub record_fps: usize,
    #[serde(default)]
    pub record_format: usize,
    /// The control center's tiles, by their names, in the order they are
    /// shown in.
    #[serde(default = "every_tile")]
    pub tiles: Vec<String>,
    /// Which additions to the tile list a saved file has already been
    /// offered. Files written before the experimental Bluetooth tile have
    /// none, and get it once; a later removal is left alone.
    #[serde(default)]
    pub tile_schema: u8,
    /// The colour given to a tile, as `id:place` in the palette, where one
    /// was given.
    #[serde(default)]
    pub tile_colors: Vec<String>,
    /// The folder the lock screen's wallpaper pictures are read from.
    #[serde(default)]
    pub wallpaper_dir: String,
    /// The picture chosen from it; none is the installed system's wallpaper.
    #[serde(default)]
    pub wallpaper_file: Option<String>,
    /// How the chosen picture is shown: dimmed, zoomed, and which part.
    #[serde(default = "dim")]
    pub wallpaper_dim: f32,
    #[serde(default = "one")]
    pub wallpaper_zoom: f32,
    #[serde(default = "half")]
    pub wallpaper_pan_x: f32,
    #[serde(default = "half")]
    pub wallpaper_pan_y: f32,
    /// The accent colour chosen, as red, green and blue; none is the
    /// theme's own.
    #[serde(default)]
    pub accent: Option<[u8; 3]>,
    /// The browser's bookmarks, newest first.
    #[serde(default)]
    pub web_bookmarks: Vec<String>,
    /// The addresses the browser remembers visiting, newest first.
    #[serde(default)]
    pub web_history: Vec<String>,
    /// The browser's choices.
    #[serde(default)]
    pub browser: Browser,
}

/// The browser's choices, changed in its own settings sheet and kept
/// with the rest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Browser {
    /// Default page zoom in percent, 50..=200; 100 is the mobile layout's
    /// own zoom.
    pub zoom_percent: u32,
    /// Two fingers pinch-zoom the page.
    pub pinch: bool,
    /// Desktop layout (desktop user-agent) instead of mobile.
    pub desktop: bool,
}

impl Default for Browser {
    fn default() -> Self {
        Browser { zoom_percent: 100, pinch: true, desktop: false }
    }
}

/// Whether `text` is a Bluetooth address (`AA:BB:CC:DD:EE:FF`).
fn bluetooth_address(text: &str) -> bool {
    text.len() == 17
        && text.as_bytes().iter().enumerate().all(|(i, b)| {
            if i % 3 == 2 { *b == b':' } else { b.is_ascii_hexdigit() }
        })
}

/// How dark a wallpaper starts out, so the clock reads on it.
fn dim() -> f32 {
    0.35
}

/// One, for a setting whose first value is the whole of it.
fn record_scale() -> usize {
    2
}

fn record_quality() -> usize {
    1
}

fn record_fps() -> usize {
    1
}

fn one() -> f32 {
    1.0
}

/// A half, for a setting whose first value is the middle.
fn half() -> f32 {
    0.5
}

/// A section of the home page as its file keeps it: a name and the entries
/// The tiles every control center starts with, in the order the pages
/// offer them: the first fifteen, the rest waiting in the tile editing to
/// be added.
fn every_tile() -> Vec<String> {
    crate::pages::TILES.iter().take(15).map(|tile| tile.id.to_string()).collect()
}

/// The install page's options.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Install {
    /// A zip's install script runs only if the zip was signed with one of
    /// the phone's update keys.
    pub check_signature: bool,
    /// An update applied from the install page is merged there and then.
    pub merge_after: bool,
    /// Skyward goes back into the recovery partitions an install writes
    /// over.
    pub keep_recovery: bool,
    /// Turn both AVB checks off after a ROM is installed.
    pub disable_avb: bool,
}

/// What a backup takes and where it goes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Backup {
    /// The parts it takes: boot, system, data and modem.
    pub parts: Vec<String>,
    /// Where it goes: storage, or usb_drive.
    pub to: String,
    pub compress: bool,
    pub verify: bool,
}

/// Which logs are exported, and where.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Logs {
    /// The logs: recovery and kernel.
    pub kinds: Vec<String>,
    /// Where they go: temporary, or storage.
    pub to: String,
}

/// An IPv4 set by hand: the address, mask and gateway, and the DNS
/// servers (separated by commas or spaces; empty takes the gateway).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct StaticV4 {
    pub address: String,
    pub mask: String,
    pub gateway: String,
    pub dns: String,
}

impl Default for Settings {
    /// The settings a recovery starts with.
    fn default() -> Self {
        Settings::of(&State::default())
    }
}

impl Default for Install {
    fn default() -> Self {
        Settings::default().install
    }
}

impl Default for Backup {
    fn default() -> Self {
        Settings::default().backup
    }
}

impl Default for Logs {
    fn default() -> Self {
        Settings::default().logs
    }
}

impl Settings {
    /// The settings `state` holds.
    pub fn of(state: &State) -> Settings {
        Settings {
            language: state.language_chosen.then(|| state.lang.tag().to_string()),
            spoken: Some(state.lang.tag().to_string()),
            theme: Some(state.theme.id().to_string()),
            follow_system: state.follow_system_theme,
            night_theme: state.night_theme,
            wallpaper: state.wallpaper,
            dark: state.dark,
            brightness: state.brightness,
            screen_off: SCREEN_OFF[state.screen_off].map_or(0, |ms| ms / 1000),
            follow_system_time_zone: state.follow_system_zone,
            time_zone: TIME_ZONES[state.time_zone].tz.to_string(),
            system_time_zone: state.system_zone.as_ref().map(|zone| zone.name.clone()),
            vibrate: state.vibrate,
            double_tap: state.double_tap,
            remember_password: state.remember_password,
            wlan: state.wlan_on,
            bluetooth: state.bluetooth_on,
            bluetooth_device: state.bluetooth_last.clone(),
            wlan_auto: state.wlan_auto,
            wlan_remember: state.wlan_remember,
            wlan_static: state.static_on.then(|| state.static_ip.clone()),
            lock: state.lock_skin.clone().sanitized(),
            lock_credential: state.lock_credential.clone().filter(crate::lock::LockCredential::valid),
            lock_blur: state.lock_blur,
            card_opacity: state.card_opacity,
            vibration: state.vibration,
            file_transfer: state.file_transfer,
            fast_charge: state.fast_charge,
            adb: state.adb,
            install: Install {
                check_signature: state.check_signature,
                merge_after: state.merge_after,
                keep_recovery: state.keep_recovery,
                disable_avb: state.disable_avb,
            },
            backup: Backup {
                parts: names(&state.backup, &PARTS),
                to: match state.backup_to {
                    Place::Storage => STORAGE,
                    Place::UsbDrive => USB_DRIVE,
                }
                .to_string(),
                compress: state.compress,
                verify: state.verify,
            },
            logs: Logs { kinds: names(&state.logs, &LOGS), to: LOG_PLACES[state.logs_to].to_string() },
            record_scale: state.record.scale,
            record_quality: state.record.quality,
            record_fps: state.record.fps,
            record_format: state.record.format,
            tiles: state.tiles.clone(),
            tile_schema: 3,
            tile_colors: state.tile_colors.clone(),
            wallpaper_dir: state.wallpaper_dir.clone(),
            wallpaper_file: state.wallpaper_file.clone(),
            wallpaper_dim: state.wallpaper_dim,
            wallpaper_zoom: state.wallpaper_zoom,
            wallpaper_pan_x: state.wallpaper_pan_x,
            wallpaper_pan_y: state.wallpaper_pan_y,
            accent: state.accent.map(|(r, g, b)| [r, g, b]),
            web_bookmarks: state.browser_bookmarks.clone(),
            web_history: state.browser_history.clone(),
            browser: Browser {
                zoom_percent: state.browser_zoom_percent,
                pinch: state.browser_pinch,
                desktop: state.browser_desktop,
            },
        }
    }

    /// Read settings as [`Settings::text`] writes them.
    pub fn read(text: &str) -> Result<Settings> {
        serde_json::from_str(text).context("read the settings")
    }

    /// The settings as their file holds them.
    pub fn text(&self) -> String {
        serde_json::to_string_pretty(self).expect("settings always make JSON") + "\n"
    }

    /// The language chosen on the language page.
    pub fn chosen(&self) -> Option<Lang> {
        self.language.as_deref().and_then(|tag| Lang::for_locale(tag).ok())
    }

    /// The language the pages last spoke.
    pub fn spoken(&self) -> Option<Lang> {
        self.spoken.as_deref().and_then(|tag| Lang::for_locale(tag).ok())
    }

    /// Put the settings into `state`, each that is one the pages can show:
    /// a slider's place between its ends, a time, a time zone, a part or a
    /// place they offer. Any other stays as it is.
    pub fn apply(&self, state: &mut State) {
        if let Some(lang) = self.chosen() {
            state.lang = lang;
            state.language_chosen = true;
        }
        let theme = self
            .theme
            .as_deref()
            .and_then(ThemeKind::from_id)
            .unwrap_or(if self.dark {
                ThemeKind::Obsidian
            } else {
                ThemeKind::Dawn
            });
        state.theme = theme;
        state.follow_system_theme = self.follow_system;
        state.night_theme = self.night_theme;
        state.wallpaper = self.wallpaper.min(3);
        state.dark = theme.dark();
        if (0.0..=1.0).contains(&self.brightness) {
            state.brightness = self.brightness;
        }
        if let Some(at) = SCREEN_OFF.iter().position(|off| off.map_or(0, |ms| ms / 1000) == self.screen_off) {
            state.screen_off = at;
        }
        state.follow_system_zone = self.follow_system_time_zone;
        if let Some(at) = TIME_ZONES.iter().position(|zone| zone.tz == self.time_zone) {
            state.time_zone = at;
        }
        if let Some(zone) = self.system_time_zone.as_deref().and_then(|name| SystemZone::named(name).ok()) {
            state.system_zone = Some(zone);
        }
        let web_address = |url: &String| url.starts_with("http://") || url.starts_with("https://");
        let mut bookmarks: Vec<String> = Vec::new();
        for url in self.web_bookmarks.iter().filter(|url| web_address(url)) {
            if !bookmarks.contains(url) {
                bookmarks.push(url.clone());
                if bookmarks.len() >= crate::app::BROWSER_BOOKMARKS_MAX {
                    break;
                }
            }
        }
        state.browser_bookmarks = bookmarks;
        let mut history: Vec<String> = Vec::new();
        for url in self.web_history.iter().filter(|url| web_address(url)) {
            if !history.contains(url) {
                history.push(url.clone());
                if history.len() >= crate::app::BROWSER_HISTORY_MAX {
                    break;
                }
            }
        }
        state.browser_history = history;
        if (50..=200).contains(&self.browser.zoom_percent) {
            state.browser_zoom_percent = self.browser.zoom_percent;
        }
        state.browser_pinch = self.browser.pinch;
        state.browser_desktop = self.browser.desktop;
        state.vibrate = self.vibrate;
        state.double_tap = self.double_tap;
        state.remember_password = self.remember_password;
        state.wlan_on = self.wlan;
        state.bluetooth_on = self.bluetooth;
        state.bluetooth_last = self.bluetooth_device.clone().filter(|address| bluetooth_address(address));
        state.wlan_auto = self.wlan_auto;
        state.wlan_remember = self.wlan_remember;
        state.static_on = self.wlan_static.is_some();
        if let Some(st) = &self.wlan_static {
            state.static_ip = st.clone();
        }
        state.lock_skin = self.lock.clone().sanitized();
        state.lock_credential = self.lock_credential.clone().filter(crate::lock::LockCredential::valid);
        if (0.0..=1.0).contains(&self.lock_blur) {
            state.lock_blur = self.lock_blur;
        }
        if (0.2..=1.0).contains(&self.card_opacity) {
            state.card_opacity = self.card_opacity;
        }
        if (0.0..=1.0).contains(&self.vibration) {
            state.vibration = self.vibration;
        }
        state.file_transfer = self.file_transfer;
        state.adb = self.adb;
        state.fast_charge = self.fast_charge;
        if self.record_scale < crate::record::SCALES.len() {
            state.record.scale = self.record_scale;
        }
        if self.record_quality < crate::record::QUALITIES.len() {
            state.record.quality = self.record_quality;
        }
        if self.record_fps < crate::record::RATES.len() {
            state.record.fps = self.record_fps;
        }
        if self.record_format < 2 {
            state.record.format = self.record_format;
        }
        let mut tiles: Vec<String> = Vec::new();
        for id in &self.tiles {
            if crate::pages::TILES.iter().any(|tile| tile.id == id.as_str()) && !tiles.contains(id) {
                tiles.push(id.clone());
            }
        }
        state.tile_colors = self.tile_colors.iter().filter(|c| c.split_once(':').is_some()).cloned().collect();
        state.wallpaper_dir = self.wallpaper_dir.trim().to_string();
        state.wallpaper_file = self.wallpaper_file.clone();
        if (0.0..=1.0).contains(&self.wallpaper_dim) {
            state.wallpaper_dim = self.wallpaper_dim;
        }
        if (1.0..=4.0).contains(&self.wallpaper_zoom) {
            state.wallpaper_zoom = self.wallpaper_zoom;
        }
        if (0.0..=1.0).contains(&self.wallpaper_pan_x) {
            state.wallpaper_pan_x = self.wallpaper_pan_x;
        }
        if (0.0..=1.0).contains(&self.wallpaper_pan_y) {
            state.wallpaper_pan_y = self.wallpaper_pan_y;
        }
        state.accent = self.accent.map(|[r, g, b]| (r, g, b));
        if tiles.is_empty() {
            // A list this version does not know, such as one kept before the
            // tiles were renamed, starts again from the fifteen it starts with.
            tiles = every_tile();
        }
        // One older file gets the experimental Bluetooth tile once, in the
        // position it takes among the defaults; a later choice to remove it
        // is recorded with the schema and respected.
        if self.tile_schema < 1 && !tiles.iter().any(|id| id == "bt") {
            let at = crate::pages::TILES.iter().position(|t| t.id == "bt").unwrap_or(tiles.len());
            tiles.insert(at.min(tiles.len()), "bt".to_string());
        }
        // The Root manager tile came back after the Bluetooth tile; add it
        // once to a list kept while it was hidden, as with the Bluetooth
        // tile above.
        if self.tile_schema < 2 && !tiles.iter().any(|id| id == "root") {
            let at = crate::pages::TILES.iter().position(|t| t.id == "root").unwrap_or(tiles.len());
            tiles.insert(at.min(tiles.len()), "root".to_string());
        }
        // The torch tile arrives with the flashlight; add it once to a list
        // kept before it existed, and respect a later removal.
        if self.tile_schema < 3 && !tiles.iter().any(|id| id == "torch") {
            let at = crate::pages::TILES.iter().position(|t| t.id == "torch").unwrap_or(tiles.len());
            tiles.insert(at.min(tiles.len()), "torch".to_string());
        }
        state.tiles = tiles;
        state.check_signature = self.install.check_signature;
        state.merge_after = self.install.merge_after;
        state.keep_recovery = self.install.keep_recovery;
        state.disable_avb = self.install.disable_avb;
        state.backup = picked(&self.backup.parts, &PARTS);
        match self.backup.to.as_str() {
            STORAGE => state.backup_to = Place::Storage,
            USB_DRIVE => state.backup_to = Place::UsbDrive,
            _ => {}
        }
        state.compress = self.backup.compress;
        state.verify = self.backup.verify;
        let kept = picked(&self.logs.kinds, &LOGS);
        state.logs = [kept[0], kept[1], true, true];
        if let Some(at) = LOG_PLACES.iter().position(|place| *place == self.logs.to) {
            state.logs_to = at;
        }
    }
}

/// The names of those of `all` that are `ticked`.
fn names(ticked: &[bool], all: &[&str]) -> Vec<String> {
    all.iter().zip(ticked).filter(|&(_, &on)| on).map(|(name, _)| name.to_string()).collect()
}

/// Which of `all` the names `kept` tick.
fn picked<const N: usize>(kept: &[String], all: &[&str; N]) -> [bool; N] {
    all.map(|name| kept.iter().any(|k| k == name))
}

/// What the settings file held as the recovery started.
#[derive(Debug, Clone, PartialEq)]
pub enum Kept {
    Settings(Box<Settings>),
    /// No settings: no file, or one that does not read as settings.
    Nothing,
    /// Where the file is could not be read; it is left alone this time.
    Unreadable,
}

impl Kept {
    /// The settings the file held, if it held any.
    pub fn settings(&self) -> Option<&Settings> {
        match self {
            Kept::Settings(settings) => Some(settings),
            Kept::Nothing | Kept::Unreadable => None,
        }
    }
}

impl Kept {
    /// Whether adb is on as the settings file leaves it, which the
    /// recovery needs before its pages are up: as the settings held say,
    /// and with none held, as a recovery starts with.
    pub fn adb(&self) -> bool {
        self.settings().map_or_else(|| Settings::default().adb, |settings| settings.adb)
    }
}

/// Keeps the settings file in step with the settings the pages show:
/// what changed goes into it once it has stood unchanged for [`WAIT_MS`].
#[derive(Debug, Clone, PartialEq)]
pub struct Keeper {
    /// What the file holds; none while that is not known, when the file is
    /// left alone.
    holds: Option<Option<Settings>>,
    /// The settings the pages showed when last looked at, and since when;
    /// with no time once writing them failed, until they change.
    standing: Option<(Settings, Option<u64>)>,
}

impl Keeper {
    pub fn new(kept: &Kept) -> Keeper {
        let holds = match kept {
            Kept::Settings(settings) => Some(Some(settings.as_ref().clone())),
            Kept::Nothing => Some(None),
            Kept::Unreadable => None,
        };
        Keeper { holds, standing: None }
    }

    /// The settings to write at `now`, given those the pages `show`: none
    /// while they are what the file holds, or have stood unchanged for less
    /// than [`WAIT_MS`], or what the file holds is not known.
    pub fn due(&mut self, show: Settings, now: u64) -> Option<Settings> {
        let holds = self.holds.as_ref()?;
        if holds.as_ref() == Some(&show) {
            self.standing = None;
            return None;
        }
        match &self.standing {
            Some((stood, since)) if *stood == show => since.filter(|&since| now >= since + WAIT_MS).map(|_| show),
            _ => {
                self.standing = Some((show, Some(now)));
                None
            }
        }
    }

    /// `settings` are in the file now.
    pub fn written(&mut self, settings: Settings) {
        self.holds = Some(Some(settings));
        self.standing = None;
    }

    /// Writing the settings failed: they are written again once they change.
    pub fn failed(&mut self) {
        if let Some((_, since)) = &mut self.standing {
            *since = None;
        }
    }

    /// The place the file is kept may have been made afresh, as erasing all
    /// data makes it: the settings the pages show are written there again.
    pub fn remade(&mut self) {
        self.holds = Some(None);
        self.standing = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::listed;

    /// Where a zone is in [`TIME_ZONES`], by its name in the tz database.
    fn zone(tz: &str) -> usize {
        listed(tz).expect("a zone listed")
    }

    #[test]
    fn the_settings_go_round_through_their_file() {
        let state = State {
            lang: Lang::En,
            language_chosen: true,
            theme: crate::theme::ThemeKind::Obsidian,
            follow_system_theme: true,
            night_theme: true,
            dark: true,
            brightness: 0.7,
            screen_off: 6,
            follow_system_zone: false,
            time_zone: zone("America/New_York"),
            system_zone: Some(SystemZone::named("Asia/Kabul").unwrap()),
            vibrate: false,
            vibration: 0.4,
            file_transfer: false,
            adb: false,
            wlan_on: true,
            bluetooth_on: true,
            bluetooth_last: Some("AA:BB:CC:DD:EE:FF".into()),
            check_signature: true,
            keep_recovery: false,
            disable_avb: true,
            backup: [false, true, true, true, false],
            backup_to: Place::UsbDrive,
            compress: true,
            verify: false,
            logs: [false, true, true, true],
            logs_to: 1,
            ..State::default()
        };
        let kept = Settings::read(&Settings::of(&state).text()).unwrap();
        let mut back = State::default();
        kept.apply(&mut back);
        assert_eq!(Settings::of(&back), Settings::of(&state));
        assert_eq!(
            (back.lang, back.screen_off, back.time_zone),
            (Lang::En, 6, zone("America/New_York"))
        );
        assert!(!back.follow_system_zone && back.wlan_on);
        assert!(!back.adb && !back.file_transfer, "each of the port's switches off");
        assert!(back.disable_avb, "the AVB choice is kept");
        assert_eq!(
            back.system_zone, state.system_zone,
            "a zone of the system's that the pages do not list"
        );
    }

    #[test]
    fn the_browser_library_goes_round_through_the_file() {
        let state = State {
            browser_bookmarks: vec![
                "https://example.com/a".into(),
                "file:///not-web".into(),
                "https://example.com/a".into(),
                "http://example.org".into(),
            ],
            browser_history: vec!["https://example.org/b".into(), "javascript:void(0)".into()],
            ..State::default()
        };
        let kept = Settings::of(&state);
        let mut back = State::default();
        Settings::read(&kept.text()).unwrap().apply(&mut back);
        assert_eq!(
            back.browser_bookmarks,
            ["https://example.com/a", "http://example.org"],
            "only web addresses, once each, in the order saved"
        );
        assert_eq!(back.browser_history, ["https://example.org/b"]);
    }

    #[test]
    fn each_value_is_kept_as_what_it_means() {
        let system = Some(SystemZone::named("Europe/Rome").unwrap());
        let state = State {
            screen_off: 3,
            time_zone: zone("Asia/Hong_Kong"),
            system_zone: system,
            backup: [true, false, false, false, true],
            ..State::default()
        };
        let text = Settings::of(&state).text();
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(json["screen_off"], 120, "two minutes, in seconds");
        assert_eq!(json["time_zone"], "Asia/Hong_Kong");
        assert_eq!(
            json["follow_system_time_zone"], true,
            "the system's zone is followed until one is chosen"
        );
        assert_eq!(
            json["system_time_zone"], "Europe/Rome",
            "by the name the system gives it"
        );
        assert_eq!(
            json["backup"]["parts"],
            serde_json::json!(["boot", "modem"])
        );
        assert_eq!(json["logs"]["to"], "temporary");
        assert_eq!(json["spoken"], "zh-Hans");
        assert_eq!(json["theme"], "dawn");
        assert_eq!(json["follow_system"], false);
        assert_eq!(json["night_theme"], false);
        assert_eq!(json["dark"], false);
        assert!(
            json.get("language").is_none(),
            "no language is chosen until one is"
        );
        let never = Settings::of(&State {
            screen_off: SCREEN_OFF.len() - 1,
            ..State::default()
        });
        assert_eq!(never.screen_off, 0, "a screen that stays on");
    }

    #[test]
    fn what_a_file_leaves_out_is_what_a_recovery_starts_with() {
        let kept =
            Settings::read(r#"{ "dark": true, "backup": { "compress": true }, "colour": "blue" }"#)
                .unwrap();
        let mut state = State::default();
        kept.apply(&mut state);
        assert!(state.dark && state.compress);
        assert_eq!(
            Settings::of(&state),
            Settings {
                theme: Some("obsidian".into()),
                dark: true,
                backup: Backup {
                    compress: true,
                    ..Backup::default()
                },
                ..Settings::default()
            },
            "a settings file from before the themes keeps its dark choice as Obsidian"
        );
        assert!(!state.language_chosen);
        assert!(Settings::read("dark = true").is_err(), "not JSON");
    }



    #[test]
    fn an_old_auto_patch_choice_is_ignored() {
        let kept = Settings::read(r#"{ "auto_root": "kernelsu" }"#).unwrap();
        let mut state = State::default();
        kept.apply(&mut state);
        let json: serde_json::Value = serde_json::from_str(&kept.text()).unwrap();
        assert!(json.get("auto_root").is_none(), "the removed auto-patch setting is not written again");
        assert_eq!(Settings::read(&kept.text()).unwrap(), kept, "an old file with it still reads");
    }

    #[test]
    fn adb_is_on_until_its_switch_is_turned_off_and_kept_so() {
        assert!(State::default().adb && Settings::default().adb, "a recovery starts with adb on");
        assert!(Kept::Nothing.adb(), "with no settings kept");
        assert!(Kept::Unreadable.adb(), "and with none that could be read, when a computer may be the only way in");
        let earlier = Settings::read(r#"{ "file_transfer": false }"#).unwrap();
        assert!(Kept::Settings(Box::new(earlier)).adb(), "a file an earlier version wrote names no adb");

        let off = Settings::of(&State { adb: false, ..State::default() });
        let json: serde_json::Value = serde_json::from_str(&off.text()).unwrap();
        assert_eq!((&json["adb"], &json["file_transfer"]), (&serde_json::json!(false), &serde_json::json!(true)), "file transfer keeps its own");
        let kept = Kept::Settings(Box::new(Settings::read(&off.text()).unwrap()));
        assert!(!kept.adb(), "turned off, it is off at the next start, before the pages are up");
        let mut state = State::default();
        kept.settings().unwrap().apply(&mut state);
        assert!(!state.adb && state.file_transfer, "and the switch shows it");
    }

    #[test]
    fn bluetooth_keeps_its_power_and_last_audio_device() {
        let mut state = State::default();
        state.bluetooth_on = true;
        state.bluetooth_last = Some("7C:AF:A0:C6:23:81".into());
        let kept = Settings::read(&Settings::of(&state).text()).unwrap();
        let mut back = State::default();
        kept.apply(&mut back);
        assert!(back.bluetooth_on, "the Bluetooth controller starts again");
        assert_eq!(back.bluetooth_last.as_deref(), Some("7C:AF:A0:C6:23:81"));

        let mut bad = Settings::default();
        bad.bluetooth_device = Some("not an address".into());
        let mut state = State::default();
        bad.apply(&mut state);
        assert_eq!(state.bluetooth_last, None, "a malformed address is not kept");
    }

    #[test]
    fn the_bluetooth_tile_is_offered_to_an_old_tile_list_once() {
        let mut old = Settings::default();
        old.tiles.retain(|id| id != "bt");
        old.tile_schema = 0;
        let mut state = State::default();
        old.apply(&mut state);
        assert!(state.tiles.iter().any(|id| id == "bt"), "an older file gains the experimental tile once");

        let mut chosen = Settings::default();
        chosen.tiles.retain(|id| id != "bt");
        chosen.tile_schema = 2;
        let mut state = State::default();
        chosen.apply(&mut state);
        assert!(!state.tiles.iter().any(|id| id == "bt"), "removing it later is respected");
    }

    #[test]
    fn the_root_tile_is_offered_to_an_old_tile_list_once() {
        let mut old = Settings::default();
        old.tiles.retain(|id| id != "root");
        old.tile_schema = 1;
        let mut state = State::default();
        old.apply(&mut state);
        assert!(state.tiles.iter().any(|id| id == "root"), "an older file gains the Root tile once");

        let mut chosen = Settings::default();
        chosen.tiles.retain(|id| id != "root");
        chosen.tile_schema = 2;
        let mut state = State::default();
        chosen.apply(&mut state);
        assert!(!state.tiles.iter().any(|id| id == "root"), "removing it later is respected");
    }

    #[test]
    fn the_torch_tile_is_offered_to_an_old_tile_list_once() {
        let mut old = Settings::default();
        old.tiles.retain(|id| id != "torch");
        old.tile_schema = 2;
        let mut state = State::default();
        old.apply(&mut state);
        assert!(state.tiles.iter().any(|id| id == "torch"), "an older file gains the torch tile once");

        let mut chosen = Settings::default();
        chosen.tiles.retain(|id| id != "torch");
        chosen.tile_schema = 3;
        let mut state = State::default();
        chosen.apply(&mut state);
        assert!(!state.tiles.iter().any(|id| id == "torch"), "removing it later is respected");
    }

    #[test]
    fn values_the_pages_cannot_show_leave_the_state_as_it_is() {
        let kept = Settings {
            language: Some("not a locale".into()),
            brightness: 17.5,
            vibration: f32::NAN,
            screen_off: 7,
            time_zone: "Mars/Olympus".into(),
            system_time_zone: Some("Mars/Olympus".into()),
            backup: Backup { parts: vec!["boot".into(), "photos".into()], to: "cloud".into(), ..Backup::default() },
            logs: Logs { kinds: vec!["kernel".into()], to: "printer".into() },
            ..Settings::default()
        };
        let mut state = State::default();
        kept.apply(&mut state);
        let start = State::default();
        assert_eq!((state.brightness, state.vibration), (start.brightness, start.vibration));
        assert_eq!((state.screen_off, state.time_zone, state.backup_to, state.logs_to), (start.screen_off, start.time_zone, start.backup_to, start.logs_to));
        assert!(!state.language_chosen);
        assert_eq!(state.system_zone, None, "a zone the recovery carries no rules for");
        assert_eq!(state.backup, [true, false, false, false, false], "a part this version has not is left out");
        assert_eq!(state.logs, [false, true, true, true]);
    }

    #[test]
    fn changed_settings_are_written_once_they_have_stood_for_a_moment() {
        let mut keeper = Keeper::new(&Kept::Settings(Box::default()));
        assert_eq!(keeper.due(Settings::default(), 0), None, "what the file holds is not written again");
        let dark = Settings { dark: true, ..Settings::default() };
        assert_eq!(keeper.due(dark.clone(), 1_000), None);
        let dim = Settings { brightness: 0.5, ..dark.clone() };
        assert_eq!(keeper.due(dim.clone(), 2_500), None, "a change waits again");
        assert_eq!(keeper.due(dim.clone(), 4_000), None);
        assert_eq!(keeper.due(dim.clone(), 4_500), Some(dim.clone()), "having stood for the wait since the last change");
        keeper.written(dim.clone());
        assert_eq!(keeper.due(dim.clone(), 9_000), None, "and once");
        assert_eq!(keeper.due(Settings::default(), 9_000), None, "going back starts another wait");
        assert_eq!(keeper.due(Settings::default(), 11_000), Some(Settings::default()));
    }

    #[test]
    fn settings_that_failed_to_be_written_wait_for_the_next_change() {
        let mut keeper = Keeper::new(&Kept::Nothing);
        let dark = Settings { dark: true, ..Settings::default() };
        keeper.due(dark.clone(), 0);
        assert_eq!(keeper.due(dark.clone(), 2_000), Some(dark.clone()), "an empty file takes what the pages show");
        keeper.failed();
        assert_eq!(keeper.due(dark.clone(), 60_000), None, "not tried at every look");
        let light = Settings::default();
        keeper.due(light.clone(), 61_000);
        assert_eq!(keeper.due(light.clone(), 63_000), Some(light));
    }

    #[test]
    fn a_file_that_could_not_be_read_is_left_alone_until_its_place_is_made_afresh() {
        let mut keeper = Keeper::new(&Kept::Unreadable);
        let dark = Settings { dark: true, ..Settings::default() };
        keeper.due(dark.clone(), 0);
        assert_eq!(keeper.due(dark.clone(), 10_000), None);
        keeper.remade();
        keeper.due(dark.clone(), 10_000);
        assert_eq!(keeper.due(dark.clone(), 12_000), Some(dark.clone()));
        keeper.written(dark.clone());
        keeper.remade();
        keeper.due(dark.clone(), 20_000);
        assert_eq!(keeper.due(dark.clone(), 22_000), Some(dark), "erasing takes the file with it, so it is written again");
    }
}
