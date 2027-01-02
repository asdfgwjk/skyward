//! The recovery's pages as one machine: what it holds, what touches, keys
//! and the clock do to it, and what it asks of the runtime in return. Each
//! page's own types, methods and tests are in the module named for it.

use crate::canvas::{Canvas, Run};
use crate::charge;
use crate::color::Rgba;
use crate::editor::{self, EditAct, EditKey, EditPart, Editor, Under};
use crate::files::{self, FileType};
use crate::fling::{Fling, Tracker};
use crate::fmt;
use crate::focus::{self, Group, Spot, Stop};
use crate::font::Fonts;
use crate::geom::Rect;
use crate::glow::{self, GlowClock};
use crate::lang::{same, Lang, Text};
use crate::motion::{self, Spring};
use crate::pages::{self, Band, Ctx};
use crate::sprite::{Blurs, Sprite};
use crate::search;
use crate::settings::Settings;
use crate::term::{self, Term, TermKey};
use crate::texts;
use crate::theme::Theme;
use crate::widgets::{self, Bar, BluetoothMark, Bolt, Cap, CellMark, Layer, WlanMark};
use std::net::Ipv4Addr;
use skyward_info::DeviceInfo;
use skyward_install::commands::avbctl;
use skyward_install::{Event, ImageKind, Outcome, Place as FlashPlace, Reflash, Refusal, Stage, Target as FlashTarget};
use skyward_net::download::{Failure, Progress};
use skyward_net::github::{Build, Newest};
use skyward_net::release::{Release, Unanswered};
use skyward_net::supplicant::Security;
use skyward_net::wlan::{Joined, Network, Power, Stage as Joining, Traffic, Wlan};
use skyward_systems::{Other, Overview, Who};
pub use skyward_vab::vbmeta::Rollback;
use skyward_vab::{BootSlots, Hold, Slot, SnapshotState, Standing};

mod act;
mod avb;
mod partition;
pub use avb::VbmetaCopy;
pub use partition::{PartExport, PartRow};
mod control_panel;
mod backup;
mod bluetooth;
mod cellular;
mod browser;
pub use browser::*;
mod media;
pub use media::*;
mod decrypt;
mod draw;
mod editing;
mod entry;
mod filesystem;
mod frame;
mod input;
mod install;
mod kernel_su;
mod keys;
mod lock_slide;
mod manager_install;
mod lsp;
mod manager;
mod modules;
mod mount;
mod nav;
mod notice_text;
mod power;
mod power_menu;
mod popup;
mod prefs;
mod reboot;
mod relabel;
mod tasks;
mod scroll;
mod skyward;
mod state;
mod systems;
mod split;
mod terminal;
#[cfg(test)]
mod testing;
mod update;
mod wipe;
mod apps;
mod fetch;
mod images;
mod home;
mod serve;
mod look;
mod wlan;

pub use backup::*;
pub use apps::*;
pub use fetch::*;
pub use images::*;
pub use home::*;
pub use serve::*;
pub use decrypt::*;
pub use entry::*;
pub use filesystem::*;
pub use frame::*;
pub use install::*;
pub use kernel_su::*;
pub use manager::*;
pub use modules::*;
pub use mount::*;
use power_menu::POWER_MENU_MS;
pub use prefs::*;
pub use reboot::*;
pub use relabel::*;
pub use tasks::*;
pub use skyward::*;
pub use state::*;
pub use systems::*;
pub use terminal::*;
pub use update::*;
pub use wipe::*;
pub use wlan::*;

/// The pages that stand whole: the root pages, the browser's own pages, the
/// control shade and the search page. Every other page above the root is a
/// bottom sheet.
pub(crate) fn sheet_screen(screen: Screen) -> bool {
    !matches!(
        screen,
        Screen::Home
            | Screen::Lock
            | Screen::Decrypt
            | Screen::BrowserPage
            | Screen::Media
            | Screen::MediaViewer
            | Screen::BrowserDownloads
            | Screen::BrowserBookmarks
            | Screen::BrowserHistory
            | Screen::BrowserSettings
            | Screen::Control
            | Screen::Search
    )
}

/// The pages of the recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Decrypt,
    /// The page saying the data partition is open, shown as a pop-up.
    DecryptStatus,
    Home,
    Settings,
    /// The lock screen's wallpaper: a folder of pictures and the one taken.
    Wallpaper,
    /// The wallpaper behind the home page: none or one of the built-in ones.
    HomeWallpaper,
    /// The four themes, their accent colour and the automatic switches.
    Theme,
    /// The wireless file transfer: a folder offered to the network.
    Serve,
    /// Downloading one file from an address typed in.
    Fetch,
    /// The applications the data partition holds.
    DataApps,
    /// The applications the system came with.
    SystemApps,
    /// One application's own page.
    AppInfo,
    /// The AERA browser page: its address bar, the page it draws, and the
    /// keys it is typed with.
    BrowserPage,
    /// The AERA Media library: the tiles of the phone's audio and video.
    Media,
    /// A video or audio item of the AERA Media library, playing full screen.
    MediaViewer,
    /// What the AERA browser downloaded, and how far each download came.
    BrowserDownloads,
    /// The addresses the browser saved as bookmarks.
    BrowserBookmarks,
    /// The addresses the browser visited.
    BrowserHistory,
    /// The browser's default zoom.
    BrowserSettings,
    /// The images kept of the partitions, to write back or delete.
    ImageBackup,
    /// The USB drive's files, browsed as the OTG page.
    FilesOtg,
    /// Writing one of those images back.
    ImageRestore,
    /// The tiles that open the pages the control center holds.
    Control,
    /// The page that chooses which tiles the control center holds, and in
    /// which order.
    Tiles,
    /// The lock screen the recovery opens on: the time, the date, the
    /// battery, and a swipe up to the page that opens the data partition.
    Lock,
    /// The AERA-style lock screen editor: its clock, date, wallpaper and
    /// behaviour, under a preview.
    LockSettings,
    /// The owner's words, edited on a page of their own so the keyboard
    /// has room.
    LockOwner,
    /// The AERA screen lock's question: unlock, set, change or remove.
    LockCredential,
    /// The root the phone runs, and the provider that can patch its boot.
    Root,
    /// KernelSU's patch details: KMI, local module, online fetch, restore
    /// and the swipe that writes it.
    KernelSu,
    /// The KMI KernelSU's module can be written for.
    KernelSuKmi,
    /// The kernel module KernelSU writes: the built-in one, or a `.ko`.
    KernelSuModule,
    /// The modules the phone's root manager keeps in its data partition.
    Modules,
    /// One module, and what to do with it.
    ModuleInfo,
    /// The modules LSPosed loads, as its own configuration names them.
    Lsp,
    Reboot,
    Wipe,
    /// A factory reset: what it leaves of internal storage, what it erases
    /// and what stays.
    FactoryReset,
    /// Mounting and unmounting the slot's partitions.
    Mount,
    Install,
    /// A place's folders and the files in them that can be installed, to
    /// choose one.
    Choose(Place),
    /// A place's folders and the files in them that can be a kernel module.
    ChooseKo(Place),
    /// Installing a package, which the computer sends with `adb sideload`
    /// or which is a file chosen in a place, and how it went.
    Installing,
    About,
    Specs,
    /// How long the screen stays on with nothing touched.
    ScreenOff,
    /// Finding a feature or partition by name, typed on the screen's own
    /// keyboard.
    Search,
    Backup,
    /// The backups found, to restore one.
    Restore,
    /// One backup, and what to restore from it.
    RestoreBackup,
    /// Backing up or restoring under way, and how it ended.
    BackupJob,
    /// The page that names and notes a backup.
    BackupName,
    /// Tools for the experienced: files, a terminal, the logs.
    Advanced,
    /// The tasks under way, each on its own page: an install, a backup, work
    /// on a partition. A task carries on when its page is left, and this
    /// page is how it is found again.
    Tasks,
    Files,
    /// One file, and what can be done with it.
    FileInfo,
    /// The permission bits of the entry the file page shows, a switch each.
    Permissions,
    /// A text file, read, changed on the screen's keyboard and saved.
    Editor,
    /// The file the editor shows has changes not saved, and is about to
    /// be left: whether to save them first is the user's to choose.
    Unsaved,
    Terminal,
    /// Giving the data partition's files the SELinux labels the installed
    /// system's rules give them: what it does and a swipe to start, then
    /// how far it has come and how it ended.
    Relabel,
    /// The partitions whose filesystems can be repaired or made afresh as
    /// another.
    Filesystems,
    /// One of them: what it holds, and what to do to it, with a swipe to
    /// do it.
    Filesystem,
    /// Verified boot: the checks of the slot the phone runs from, and
    /// turning one on or off.
    Avb,
    /// The vbmeta image of the slot the phone runs from: the copies kept of
    /// it, making one, and putting one back.
    Vbmeta,
    /// Partition management: the ways into flashing, filesystems and
    /// mounts, and the partitions themselves.
    Partitions,
    /// One partition being copied out into an image.
    PartExport,
    /// The USB drive: whether one is in, and what may be done with it.
    Usb,
    /// Work on whole partitions under way, and how it ended: the
    /// filesystem page's, or what the system asked for before the recovery
    /// started.
    PartWork,
    Language,
    /// Whether the clock keeps the installed system's time zone, and the
    /// parts of the world to choose one from.
    TimeZone,
    /// The time zones of one part of the world.
    TimeZones(Region),
    /// Saving the logs, as a bug report asks for them.
    Logs,
    /// Where an update the system installed stands, and merging it into
    /// the slot it went to.
    Update,
    /// Skyward's newest release, and updating to it: its build for the
    /// phone downloaded and written into the recovery partitions.
    SkywardUpdate,
    /// Skyward's own licence.
    License,
    /// The interface typeface and the terms it is used under.
    FontLicense,
    /// Which slot the phone starts from next.
    Slot,
    /// The installed system and the one Skyward installed beside it: which
    /// of them starts, switching between them, and taking the other away.
    Systems,
    /// The phone's own fastbootd serving the computer's fastboot, and where
    /// to go from it. Its only page, worked with the keys: the partitions
    /// the touchscreen runs from are left out while fastbootd rewrites
    /// super.
    Fastboot,
    /// Erasing what the system asked to erase before the recovery started,
    /// all user data or the cache alone: how far it has come, and where to
    /// go if it stops.
    Erase,
    /// The system could not start Android and asks whether to erase all
    /// user data, which may be what keeps it from starting.
    CantStart,
    /// Something the system asked of the recovery that it does not do.
    Unhandled,
    /// A new name for the entry the file page shows, typed on the screen's
    /// keyboard.
    Rename,
    /// The name of a folder to make in the folder the file manager shows,
    /// typed on the screen's keyboard.
    NewFolder,
    /// The name of a file to make there and open in the editor, typed on
    /// the screen's keyboard.
    NewFile,
    /// The folder an entry is copied or moved to already holds that name;
    /// what to do is the user's to choose.
    Clash,
    /// Copying, moving or deleting under way, and how it ended.
    FileJob,
    /// The WLAN switch, the network chosen and how joining it goes, and
    /// the networks in range.
    Wlan,
    /// The password of the network chosen, typed on the screen's keyboard.
    WlanPassword,
    /// The network joined, and the address and the rest it gave.
    WlanNetwork,
    /// A network added by hand: its name, how it is protected and its
    /// password, typed on the screen's keyboard.
    WlanAdd,
    /// The address given by hand: the address, mask, gateway and DNS,
    /// typed on the screen's keyboard.
    WlanStatic,
    /// The experimental cellular page: its switch and what the baseband did.
    Cellular,
    /// The Bluetooth pairing page: its switch, the scan and the devices.
    Bluetooth,
    /// One Bluetooth device's state and what can be done with it.
    BluetoothDevice,
    /// A new name for the Bluetooth device whose page is open.
    BluetoothRename,
    /// A confirmation from the Bluetooth pairing agent, with the passkey to
    /// compare when it gives one.
    BluetoothPrompt,
    /// The PIN or passkey the Bluetooth pairing agent asked for.
    BluetoothPromptInput,
}

/// How the file manager orders its list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileSort {
    Name,
    Size,
    Changed,
    Type,
}

/// The sheet a file manager's control opens: making an entry, or choosing
/// how the folder is ordered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileMenu {
    Create,
    Sort,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirm {
    Reboot,
    /// Restart to emergency download, which the reboot page asks for apart
    /// from every other place it restarts to.
    Edl,
    Wipe,
    Flash,
    Backup,
    Restore,
    /// Start next from the slot chosen on the slot page.
    Slot,
    /// Carry out the factory reset its page has set.
    FactoryReset,
    /// Delete the entry the file page shows.
    DeleteEntry,
    /// Delete the entries picked on the file page.
    DeleteEntries,
    /// Delete the backup the restore page shows.
    DeleteBackup,
    /// Install the update that waits to be agreed to.
    Install,
    /// Install an update that erases all user data after it.
    InstallWipe,
    /// Run the install script of the zip that waits to be agreed to.
    RunScript,
    /// Merge the update that waits in the slot the phone runs from.
    Merge,
    /// Give the data partition's files the SELinux labels the installed
    /// system's rules give them.
    Relabel,
    /// Do to the partition the filesystem page shows what it chose.
    Filesystem,
    /// Change one AVB check on the slot the phone runs from.
    Avb,
    /// Turn a check off, after the page's second confirmation.
    AvbDisable,
    /// Write a kept vbmeta copy back into the running slot.
    VbmetaRestore,
    /// Switch to the system picked on the systems page, and restart into
    /// it.
    SwitchSystem,
    /// Take the other system away.
    RemoveSystem,
    /// Install the system the installer holds with the room chosen.
    InstallSystem,
    /// Write the selected KernelSU module into the selected slot.
    KernelSu,
    /// Take the application the app page shows away.
    AppRemove,
    /// Forget the Bluetooth device whose page is open.
    BluetoothForget,
}

/// What the Bluetooth device page asked its worker to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BluetoothJob {
    Connect,
    Disconnect,
    Forget,
    Rename,
}

/// What the remote AVRCP media player can be asked to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BluetoothMediaAction {
    Play,
    Pause,
    Next,
    Previous,
}

/// A prompt the BlueZ pairing agent raised: a legacy PIN, a passkey, or a
/// yes/no question with the passkey the phone shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BluetoothPrompt {
    Pin,
    Passkey,
    Confirm(u32),
    Authorize,
}

/// What the direct QMI helper last reported about the two SIMs and the data
/// link. A SIM's fields are indexed 0 and 1 for SIM 1 and SIM 2.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CellularLink {
    pub connected: bool,
    /// The SIM currently carrying data, 1 or 2.
    pub data_sim: u8,
    pub data_on: bool,
    /// Whether the modem reports a SIM in each slot.
    pub present: [bool; 2],
    /// Four bars for each SIM. `None` means no valid measurement, not zero.
    pub bars: [Option<u8>; 2],
    pub signal_dbm: [Option<i32>; 2],
    pub technology: [String; 2],
    pub operator: [String; 2],
    /// The subscriber numbers QMI read from each SIM, when the carrier
    /// provisioned them. Empty when unavailable.
    pub number: [String; 2],
    /// Whether each SIM is registered on a roaming network.
    pub roaming: [bool; 2],
    pub address: String,
    pub gateway: String,
    pub dns: String,
    /// Whether this link came through qcrild's RIL/DSI setupDataCall
    /// rather than the direct QMI helper.
    pub ril: bool,
}

/// The experimental cellular switch: off until the user starts the baseband.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Cellular {
    #[default]
    Off,
    Starting,
    /// The baseband and the programs that use it are up, with what was started.
    On(String),
    Stopping,
    Failed(String),
}

/// What a control does when touched.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Open(Screen),
    /// Leave the decrypt page for the page it was opened from; the page
    /// the recovery started on, for the home page without keeping it
    /// behind.
    Skip,
    /// Try opening the data partition again, after it did not open.
    OpenData,
    Back,
    /// Close the page in front without climbing inside a file list.
    ExitPage,
    /// Open the AERA Media item at this place in the library.
    MediaOpen(usize),
    /// Play or pause the AERA Media item whose viewer is open.
    MediaToggle,
    /// Show the player's controls after they hid themselves.
    MediaChrome,
    /// The player's timeline was touched; the drag that follows seeks it.
    MediaSeek,
    /// A notification of the control center, touched to close its delete
    /// button.
    NoticeRow(usize),
    /// Delete the control center's notification at this place.
    NoticeDelete(usize),
    /// Remove all the control center's notifications.
    ClearNotices,
    Theme {
        dark: bool,
    },
    /// Choose one of the four themes.
    PickTheme(crate::theme::ThemeKind),
    Toggle(Switch),
    RebootTarget(usize),
    /// Start or stop the experimental cellular baseband.
    CellularToggle,
    /// Turn one SIM card on or off; 1 for SIM 1, 2 for SIM 2.
    CellularSimToggle(u8),
    /// Turn mobile data on or off, independently of the SIM cards and of
    /// which SIM is the default-data SIM.
    CellularDataSwitch,
    /// Open or close the default-data SIM chooser.
    CellularChooseData,
    /// Choose one SIM as the default data SIM.
    CellularPickData(u8),
    /// Choose or leave out what the wipe page erases.
    WipeItem(Wipe),
    /// Choose what a factory reset leaves of internal storage.
    ResetKeep(Keep),
    /// A slider's track: touching or dragging it sets the slider's level.
    Slider(Slider),
    /// Mount or unmount the mount page's partition at this index.
    MountToggle(usize),
    /// A swipe-to-confirm track; dragging the knob to the far end confirms.
    Confirm(Confirm),
    /// The pattern grid on the unlock page.
    Pattern,
    /// Write Chinese, or the Latin letters typed.
    ImeToggle,
    /// Take the candidate at that place of those the pinyin typed offers.
    ImePick(usize),
    /// Show or hide the tile at that place in [`crate::pages::TILES`].
    ToggleTile(usize),
    /// Give the tile at that place in [`crate::pages::TILES`] the next
    /// colour of the palette.
    TileColor(usize),
    /// Open the wallpaper page, reading its folder.
    OpenWallpaper,
    /// The wallpaper behind the home page: 0 none, 1 ridge, 2 orbit, 3 dots.
    HomeWallpaper(u8),
    /// Take the installed system's wallpaper again, dropping the chosen one.
    WallpaperSystem,
    /// Choose the lock-screen editor's tab.
    LockTab(usize),
    /// Pick the lock clock's shape, position, colour or size.
    LockClock(usize),
    LockClockPlace(usize),
    LockClockColour(usize),
    LockClockRgb([u8; 3]),
    /// Pick the lock date's style, colour or position.
    LockDateStyle(usize),
    LockDateColour(usize),
    LockDatePlace(usize),
    /// Slider, swipe up, or hold to unlock.
    LockUnlock(usize),
    /// None or fade when the lock goes away.
    LockAnimation(usize),
    /// Put the lock editor's open tab back as it starts.
    LockReset,
    /// Open the AERA screen lock's credential page for this action.
    LockAsk(crate::lock::LockAskKind),
    /// Submit the AERA screen lock's current question.
    LockAskSubmit,
    /// Turn the AERA screen lock's fingerprint unlock on or off.
    LockFingerprint,
    /// Turn fingerprint scanning on the always-on clock on or off.
    LockAodFingerprint,
    /// Take the wallpaper at that place in the folder's list.
    WallpaperPick(usize),
    /// Turn the wallpaper page to another page of the pictures.
    WallpaperPage(usize),
    /// Open one of the home page's groups as a pop-up.
    HomeGroup(HomeGroupId),
    /// Take one entry out of the open pop-up.
    HomeGroupPick(Entry),
    /// Close the home page's open pop-up.
    HomeGroupClose,
    /// Open one of the background pages the recent-page cards show.
    RecentPick(usize),
    /// Close every background page and put the recent-page cards away.
    RecentClear,
    /// Take this accent colour, or the theme's own where none is given.
    Accent(Option<(u8, u8, u8)>),
    /// Start or stop offering the transfer folder to the network.
    ServeToggle,
    /// Start downloading the address in the field, or stop the download.
    FetchStart,
    FetchStop,
    /// Take the link from /sdcard/Download/link.txt.
    FetchFromFile,
    /// Choose the folder the transfer offers in the file manager, and take
    /// the folder shown there.
    ServePick,
    FileStorage(usize),
    FileSort,
    FileOrder,
    FileDirs,
    FileMulti,
    FileSelect(usize),
    FileSelectAll,
    ClipSelected(FileOp),
    DeleteSelected,
    WallpaperPickFolder,
    WallpaperUseHere,
    ServeUseHere,
    /// Copy or move the entry shown to the USB drive, or back to the phone.
    ToDrive(FileOp),
    ToPhone(FileOp),
    /// Open a row of the user applications, or of the system's.
    OpenDataApp(usize),
    OpenSystemApp(usize),
    /// Turn the user applications' page to another screen of them.
    AppPage(usize),
    /// Turn the system applications' page to another screen of them.
    SysPage(usize),
    /// Open the search page looking through the applications.
    SearchApps,
    /// Take the application's APK out, remove it, or queue its state.
    AppExport,
    AppRemove,
    AppToggle,
    /// Choose an image, write it back, or delete it.
    PickImage(usize),
    RestoreImage,
    DeleteImage,
    StopRestore,
    /// Light the torch LED or put it out.
    Torch,
    /// Take the screen as it is into the gallery's screenshots.
    Shot,
    /// Turn the panel off at once, as the power key does.
    Sleep,
    /// Start receiving a package over USB.
    Sideload,
    /// Send the image to one of the partitions it fits.
    FlashPartition(usize),
    /// Send the image to these slots.
    FlashSlots(Pick),
    /// Leave the recovery for this target at once.
    RebootTo(Target),
    /// Stop fastboot and bring the recovery's own pages up, without
    /// restarting.
    EnterRecovery,
    /// Leave what the system asked of the recovery for the recovery's own
    /// pages.
    Dismiss,
    /// Keep the screen on for this choice in [`SCREEN_OFF`].
    ScreenOff(usize),
    /// Keep the time zone at this place in [`TIME_ZONES`].
    TimeZone(usize),
    /// Speak this language.
    Language(Lang),
    /// Tick or untick a part of the backup, by its place in
    /// [`BACKUP_PARTS`].
    BackupPart(usize),
    /// Send the backup to this place.
    BackupTo(Place),
    /// Open a backup found, by its place in the list, to restore it.
    OpenBackup(usize),
    /// Tick or untick a part of the backup being restored.
    RestorePart(usize),
    /// Stop backing up, or checking a backup before it is restored.
    StopBackup,
    /// Tick or untick a log to export: the recovery's, the kernel's.
    LogPart(usize),
    /// Save the logs to the temporary folder, or to internal storage.
    LogsTo(usize),
    /// Save the logs ticked where they are to go.
    ExportLogs,
    /// Pick this slot to start next; a swipe then switches to it.
    PickSlot(Slot),
    /// Pick this system to start next; a swipe then switches to it.
    PickSystem(Who),
    /// Give the root of the system being installed the size at this place
    /// in those offered.
    SystemSize(usize),
    /// A key of the on-screen keyboard.
    Type(Cap),
    /// A touch on a text field: put its caret where the finger is.
    Caret,
    /// A key of the terminal's row above the keyboard.
    TermKey(TermKey),
    /// A part of the editor page: a key of its rows above the keyboard, a
    /// handle of the selection, or another of its controls.
    Edit(EditPart),
    /// Empty the search field.
    ClearSearch,
    /// Leave the search, by the round button beside its field.
    CloseSearch,
    /// Open the file manager's entry at this place in the folder: a folder
    /// to look in, a text file to edit, or what can be done with any other.
    OpenEntry(usize),
    /// Open the terminal in the folder the file manager shows.
    TerminalHere,
    /// Open the entry at this place in a place's folder: a folder to look
    /// in, or the file to install.
    ChooseEntry(usize),
    /// Go up to the folder this many levels below the top of the list
    /// shown, by its place in the path shown over the list.
    OpenAncestor(usize),
    /// Pick the entry the file page shows to copy or move, and look for
    /// where it goes.
    PickEntry(FileOp),
    /// Open the list of what can be done in the folder the file manager
    /// shows, under the round button that opens it.
    OpenFolderMenu,
    /// Open the folder listing's sort choice.
    OpenSortMenu,
    /// Order the folder listing by this field, from the sort choice.
    FileSortPick(FileSort),
    /// Read the folder shown again.
    FileRefresh,
    /// Show the folder's entries as a grid or as a list.
    FileView,
    /// Pick up the entries ticked to make an archive of them.
    CompressSelected,
    /// Choose the root provider the Root manager patches with.
    PickRootProvider(usize),
    /// Choose the slot the Root manager patches.
    PickRootSlot(usize),
    /// Patch the selected slot, or wait for a second tap first.
    RootPatch,
    /// Search the folder the file manager shows.
    FileSearch,
    /// Close the file manager's create or sort sheet.
    CloseFileMenu,
    /// Open the entry at this place in the current folder from a search
    /// result, leaving the search first.
    OpenFoundEntry(usize),
    /// Have the file manager's entries ticked, to copy, move or delete
    /// several at once.
    TickEntries,
    /// Open the page a folder to make in the folder shown is named on.
    NewFolder,
    /// Open the page a file to make in the folder shown is named on.
    NewFile,
    /// Tick the entry at this place in the folder, or take its tick away.
    TickEntry(usize),
    /// Clear the PIN or password typed on the decrypt page.
    ClearCode,
    /// Tick every entry of the folder, or none once all are.
    TickAll,
    /// Pick the entries ticked to copy or move, and look for where they
    /// go.
    PickTicked(FileOp),
    /// Open the page that asks before the entries ticked are deleted.
    DeleteTicked,
    /// Copy or move the entries picked into the folder shown.
    Paste,
    /// Put the entry picked down again.
    Unpick,
    /// Give the entry the file page shows a new name.
    RenameEntry,
    /// Open the file the file page shows to edit it.
    EditEntry,
    /// Install the file the file page shows.
    InstallEntry,
    /// Write the file the editor page shows as it now stands.
    SaveText,
    /// Leave the file the editor shows with its changes not saved: after
    /// saving them, or without them.
    LeaveEditor { save: bool },
    /// Open the page of the permissions of the entry the file page shows.
    OpenPermissions,
    /// Turn this permission bit of the entry the file page shows on or off.
    ModeBit(u32),
    /// Ask to delete the entry the file page shows, or the backup the
    /// restore page shows; a swipe then confirms.
    AskDelete,
    /// How to go on when a name is taken where an entry goes.
    Resolve(ClashChoice),
    /// Stop giving the data partition's files their labels.
    StopRelabel,
    /// Open the page of the filesystem page's partition at this place.
    OpenFilesystem(usize),
    /// Ask to turn one AVB check on or off; a second call on the same
    /// check takes the request back.
    AvbToggle(avbctl::Check),
    /// Take back a request to change vbmeta.
    CancelAvb,
    /// Open the second confirmation for turning a check off.
    AvbConfirmOpen,
    /// Keep the running slot's vbmeta image in `Place`'s Skyward folder.
    VbmetaBackup(Place),
    /// Put the copy at this place in the list of those found back into the
    /// slot's vbmeta, once the rollback index says it may be.
    VbmetaRestore(usize),
    /// Look again for the copies of vbmeta kept in the places that can be
    /// read.
    FindVbmeta,
    /// Ask which partition to copy out, then copy it.
    ChooseExport,
    ExportPartition(usize),
    StopExport,
    CloseExport,
    OpenUsbFiles,
    EjectUsb,
    ScanUsb,
    /// Choose what to do to the partition that page shows.
    ChooseFs(FsChoice),
    /// Stop copying, moving or deleting.
    StopJob,
    /// Join the network at this place in the list of those in range, or
    /// open the page of the one joined.
    JoinNetwork(usize),
    JoinSaved(usize),
    /// Open the details of the network at this place in the list of those
    /// in range.
    NetworkDetails(usize),
    /// The network chosen: its password again once refused, its details
    /// otherwise.
    OpenJoined,
    /// Leave the network joined, and forget it.
    LeaveNetwork,
    /// Look for the networks in range again.
    Rescan,
    /// Look for Bluetooth devices, and pair one of them.
    BluetoothScan,
    /// Ask BlueZ for the current devices without starting a scan.
    BluetoothRefresh,
    /// Turn the connected audio device's mute switch over.
    BluetoothMute,
    /// Pair the device at this place in the pairing page's list.
    BluetoothPair(usize),
    /// Touch a Bluetooth device: pair it, or open the page of one already
    /// known.
    BluetoothTap(usize),
    /// Connect or disconnect the Bluetooth device whose page is open.
    BluetoothConnect,
    BluetoothDisconnect,
    /// Rename the Bluetooth device whose page is open.
    BluetoothRename,
    /// Answer a yes/no Bluetooth pairing confirmation.
    BluetoothPromptConfirm(bool),
    /// Refuse the pairing prompt that is open.
    BluetoothPromptCancel,
    /// Ask the remote AVRCP media player to play, pause, or skip.
    BluetoothMedia(BluetoothMediaAction),
    /// Open the page that adds a network by hand.
    AddNetwork,
    /// Open the page that sets the address by hand.
    OpenWlanStatic,
    /// Take the address given by hand, and stop asking DHCP.
    ApplyStatic,
    /// Ask DHCP for the address again.
    UseDhcp,
    /// Type into this field of the page that adds a network.
    TypeInto(Field),
    /// Type the name or note of a backup on its page.
    TypeIntoBackup(BackupField),
    /// Keep the name and note typed for the backup.
    SaveNaming,
    /// Choose what a factory reset keeps.
    Keep(Keep),
    /// Open the protections a network added by hand can have.
    ChooseSecurity,
    /// Take this protection, and close the list.
    PickSecurity(Security),
    /// Close the list open over the page, choosing nothing.
    CloseChoices,
    /// Ask the update server for the newest system.
    CheckUpdate,
    /// Download the newest system's full package, or carry on downloading
    /// it.
    Download,
    StopDownload,
    /// Install the full package downloaded.
    InstallDownloaded,
    /// Ask GitHub for Skyward's newest release.
    CheckSkyward,
    /// Download the newest release's build for the phone and write it into
    /// the recovery partitions.
    UpdateSkyward,
    /// Stop downloading the build.
    StopSkywardUpdate,
    /// Write the stock boot image back where KernelSU's record says it
    /// came from.
    RestoreKernelSu,
    /// Install the saved root manager APK on the next Android boot.
    RootManagerInstall,
    /// Download the selected provider's manager APK and install it on the
    /// next Android boot.
    RootManagerDownload,
    /// Remove the installed root manager app on the next Android boot.
    RootManagerRemove,
    /// Choose the KMI at this place in the list KernelSU offers.
    KernelSuKmi(usize),
    /// Write the kernel module KernelSU ships, rather than one chosen.
    KernelSuModuleBuiltIn,
    /// Choose the file at this place in a place's folder as the kernel
    /// module to write.
    ChooseKoEntry(usize),
    /// Open the module at this place in the list.
    ModuleOpen(usize),
    /// Turn the module at this place on or off.
    ModuleToggle(usize),
    /// Switch every module that can be switched off, as a rescue.
    ModuleDisableAll,
    /// Turn the LSPosed module at this place in the list on or off.
    LspToggle(usize),
    /// Mark the module at this place to be removed at the next start, or
    /// keep it.
    ModuleRemove(usize),
    /// Ask every module's update feed for a newer version.
    ModulesCheckUpdates,
    /// Ask the chosen root provider's release page for its newest tag.
    CheckRootUpdates,
    /// Choose the file at this place in a place's folder as the kernel
    /// module to write.
    /// Install the file the file page shows as a root module.
    InstallAsModule,
    /// Take the power menu's row at this place.
    PowerMenu,
    /// Put the power menu away from its close button.
    PowerMenuClose,
    PowerChoose(usize),
    /// Take the power menu's confirmation row at this place.
    PowerAnswer(usize),
    /// The browser's back and forward, its reload, its address bar, and the
    /// keys a page is typed into it with.
    BrowserBack,
    BrowserForward,
    BrowserReload,
    BrowserEditUrl,
    BrowserKeyboard,
    /// Try the browser's runtime again, after it did not start.
    BrowserPageRetry,
    /// A touch on the page the browser draws, which is passed to it.
    BrowserViewport,
    /// Stop this download.
    BrowserCancelDownload(u32),
    /// Take the downloads that have ended off the list.
    BrowserClearDownloads,
    /// Open the folder the browser saves what it downloads into.
    BrowserOpenDownloadsDir,
    /// Open or close the browser's menu.
    BrowserMenu,
    /// Close the browser from its toolbar, whatever its history can do.
    BrowserExit,
    /// Go to the browser's built-in home page.
    BrowserHome,
    /// Add the page shown to the bookmarks, or take it out.
    BrowserToggleBookmark,
    /// Open the bookmark at this place.
    BrowserOpenBookmark(usize),
    /// Open the history entry at this place.
    BrowserOpenHistory(usize),
    /// Take the bookmark at this place out.
    BrowserRemoveBookmark(usize),
    /// Forget every visited address.
    BrowserClearHistory,
    /// Forget every bookmark.
    BrowserClearBookmarks,
    /// Raise the browser's default page zoom one step.
    BrowserZoomIn,
    /// Lower the browser's default page zoom one step.
    BrowserZoomOut,
    /// Let the second finger of a pinch reach the page, or not.
    BrowserPinchToggle,
    /// A control whose work is not wired up yet; touching it says so.
    Unavailable(&'static str),
}

/// One finger, in screen pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Down(f32, f32),
    Move(f32, f32),
    Up,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Power,
    VolumeUp,
    VolumeDown,
    Back,
}

/// Where a screenshot went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shot {
    /// Into the gallery's screenshots, in the owner's shared storage.
    Album,
    /// Into the recovery's own memory, to go into the gallery's once the
    /// owner's storage opens.
    Held,
}

/// An interaction with its own haptic waveform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HapticScene {
    Click,
    Key,
    Back,
    Switch,
    Slider,
    LongPress,
    ScreenOff,
}

/// Work the runtime carries out on the UI's behalf.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Reboot(Target),
    /// Read the wallpaper folder, telling what it holds.
    ReadWallpaper,
    /// Offer `root` to the network, or stop offering it.
    ServeFiles { on: bool, root: String },
    /// Download `url` into the download folder.
    FetchUrl(String),
    /// Stop the download under way.
    StopFetch,
    /// List the applications the data partition holds, or the system's.
    ReadApps { system: bool },
    /// Copy this application's APK out.
    ExportApk { dir: String, package: String },
    /// Remove this user application.
    RemoveApp { dir: String, package: String },
    /// Queue this application to be disabled or enabled.
    ToggleApp { package: String, disable: bool },
    /// List the images the card keeps.
    ReadImages,
    /// Write `image` back into `partition`.
    RestoreImage { image: String, partition: String },
    /// Delete the image at `path`.
    DeleteImage { path: String },
    /// Stop writing the image back.
    StopRestore,
    /// Start or stop the experimental cellular baseband.
    Cellular(bool),
    /// Light the torch LED or put it out.
    Torch(bool),
    /// Power the experimental Bluetooth controller on or off.
    Bluetooth(bool),
    /// Look for Bluetooth devices, and pair one of them.
    BluetoothScan,
    /// Ask BlueZ for the current device states without scanning.
    BluetoothRefresh,
    /// Set the connected audio device's volume, from 0 to 100.
    BluetoothVolume { percent: u8 },
    /// Set the speaker stream's volume, from 0 to 100. The bridge scales the
    /// samples in proportion to it.
    LocalVolume { percent: u8 },
    /// Mute or unmute the connected audio device.
    BluetoothMute { muted: bool },
    BluetoothPair { address: String, name: String },
    BluetoothConnect { address: String, name: String },
    BluetoothDisconnect { address: String, name: String },
    BluetoothForget { address: String, name: String },
    BluetoothRename { address: String, name: String, alias: String },
    /// Answer the pairing agent with a PIN, passkey, or yes/no.
    BluetoothPairAnswer { answer: String },
    /// Control the remote AVRCP media player.
    BluetoothMedia { action: BluetoothMediaAction },
    /// Apply a SIM data switch after the app changed it.
    CellularData,
    /// Power one SIM card slot on or off while the baseband runs.
    CellularSim { sim: u8, on: bool },
    /// How the WLAN joins and keeps what it joins with.
    WlanSettings { auto_join: bool, remember: bool },
    /// The address given by hand, which the WLAN takes instead of DHCP's.
    WlanStatic { address: Ipv4Addr, mask: Ipv4Addr, gateway: Ipv4Addr, dns: Vec<Ipv4Addr> },
    /// Ask DHCP for an address again.
    WlanDhcp,
    /// A short tap of the vibration motor.
    Haptic,
    /// Feedback for a specific interaction on phones with a haptic profile.
    HapticScene(HapticScene),
    /// Feedback as the power key turns the screen off.
    Ticks,
    /// Save what the panel shows as a picture: into the gallery's
    /// screenshots in the owner's shared storage where `storage` says it is
    /// open, and otherwise held until it is, telling how it went with
    /// [`App::screenshot_saved`].
    Screenshot { storage: bool },
    /// Offer internal storage to a computer over USB, or stop.
    FileTransfer(bool),
    /// Raise the charger's current limit, or put it back as it was.
    FastCharge(bool),
    /// Give a computer connected over USB a root shell over adb, or stop.
    Adb(bool),
    /// Start receiving a package over USB.
    Sideload,
    /// Take the password the lock screen kept away.
    ForgetPassword,
    /// Start installing the file at this path from the top of a place,
    /// telling how it goes as [`Effect::Sideload`] does.
    InstallFile(Place, String),
    /// Start installing the file at this full path, opened in the file
    /// manager, telling how it goes as [`Effect::Sideload`] does.
    InstallPath(String),
    /// Write the image the installer holds to `partition`, which lies in
    /// `place`, in the slots `pick` means there.
    Flash { partition: String, place: FlashPlace, pick: Pick },
    /// Read what the phone runs and the root providers' payloads offer, as
    /// the Root manager opens, telling it with [`App::set_kernel_su`].
    ReadKernelSu,
    /// Write the built-in KernelSU payload into the selected slot.
    InstallKernelSu { kmi: String, module: Option<String>, slot: Option<skyward_vab::Slot> },
    /// Write the stock boot image KernelSU replaced back.
    RestoreKernelSu,
    /// Download the selected provider's manager APK for installation on the
    /// next Android boot.
    FetchRootManager { channel: usize },
    /// Read the modules the phone's root manager keeps, telling them with
    /// [`App::set_modules`].
    ReadModules,
    /// Ask the chosen root provider's release page for its newest tag.
    CheckRootUpdates { channel: usize },
    /// Ask the modules' update feeds for newer versions, telling the app
    /// with [`App::modules_checked`].
    CheckModuleUpdates,
    /// Read the modules LSPosed loads, telling them with [`App::lsp_read`]
    /// or why they could not be read with [`App::lsp_failed`].
    ReadLsp,
    /// Turn the LSPosed module `package` on or off in its own configuration.
    LspEnable { package: String, enabled: bool },
    /// Turn the module with this id on or off.
    ModuleSwitch { id: String, on: bool },
    /// Mark the module with this id to be removed, or keep it.
    ModuleRemove { id: String, on: bool },
    /// Install the module zip at this path through the phone's root
    /// manager.
    ModuleInstall { path: String },
    /// Stop waiting for the computer, for where an image goes, or for an
    /// update to be agreed to.
    Cancel,
    /// Read the slot's partitions for the mount page, which has just opened.
    ReadMounts,
    /// Read what the boot control holds of the slots, telling it with
    /// [`App::set_boot_slots`].
    ReadSlots,
    /// Have the bootloader start this slot next, telling how it went with
    /// [`App::slot_switched`].
    SetSlot(Slot),
    /// Read the systems for the systems page, telling them with
    /// [`App::set_systems`].
    ReadSystems,
    /// Write this system's boot set into the boot partitions and restart
    /// into it, telling of a switch that did not go with
    /// [`App::systems_work_failed`].
    SwitchSystem(Who),
    /// Take the other system away, telling how it went with
    /// [`App::set_systems`] or [`App::systems_work_failed`].
    RemoveSystem,
    /// Install the system the installer holds with a root of `size` bytes.
    InstallSystem { size: u64 },
    /// Mount the slot's partition with this base name, such as `system`.
    Mount(String),
    /// Unmount the slot's partition with this base name.
    Unmount(String),
    /// List the folder at this path for the file manager.
    ReadDir(String),
    /// List the folder at this path from the top of a place, to choose a
    /// file to install in, telling what it holds with [`App::set_place`].
    ReadPlace(Place, String),
    /// List a folder of a place for choosing a kernel module.
    ReadKoPlace(Place, String),
    /// Open the data partition as far as it opens with nothing a user
    /// knows, telling what waits with [`App::data_waiting`] or why it did
    /// not open with [`App::data_failed`].
    OpenData,
    /// Open the own files of `user` with what they entered at their screen
    /// lock, telling what still waits with [`App::data_waiting`] or why it
    /// did not open with [`App::unlock_failed`]; a wait the phone's secure
    /// hardware told the length of is kept, and told again with
    /// [`App::held_off`] as the recovery starts and as the phone wakes.
    Unlock { user: u32, code: String },
    /// Hand the USB port back from fastboot to adb, bring up what the
    /// recovery runs from the slot's partitions, then show its pages with
    /// [`App::enter_recovery`].
    EnterRecovery,
    /// Carry out a factory reset that leaves `keep` of internal storage
    /// and, with `systems`, the second system, telling how it goes with
    /// [`App::erase_at`] and [`App::erase_ended`].
    FactoryReset { keep: Keep, systems: bool },
    /// Erase what the wipe page has chosen, [`Wipe::All`] as a factory
    /// reset does, telling how it goes with [`App::erase_at`],
    /// [`App::erase_progress`] and [`App::erase_ended`].
    Wipe(Vec<Wipe>),
    /// Measure what each part of the data partition takes and tell which
    /// update holds a factory reset back, with [`App::wipe_measured`],
    /// [`App::wipe_others`], [`App::wipe_modules`] and
    /// [`App::reset_held`].
    MeasureWipe,
    /// Start the AERA Media runtime and scan the library.
    StartMedia,
    /// Leave AERA Media, stopping its runtime and player.
    StopMedia,
    /// What the AERA Media player is asked to do.
    MediaCommand(MediaCmd),
    /// Start the AERA browser: its runtime checked, downloaded and unpacked,
    /// then its page brought up.
    StartBrowser,
    /// Leave the AERA browser, stopping it and its downloads.
    StopBrowser,
    /// What the AERA browser is asked to do with the page it shows.
    BrowserCommand(BrowserCmd),
    /// Install the update held for the user to agree to.
    Install,
    /// Forget what the system asked of the recovery, so that the next start
    /// goes where its reboot reason says.
    Dismiss,
    /// Start a shell for the terminal page in this folder, on a screen of
    /// the size [`App::term_size`] gives, telling of it with
    /// [`App::term_started`].
    StartShell(String),
    /// Have the terminal page's shell go to this folder if it waits for a
    /// command; one running a command is left to it, and [`App::report`]
    /// says so.
    ShellTo(String),
    /// Send these bytes to the shell, as typed.
    TermInput(Vec<u8>),
    /// Copy or move an entry into a folder; with no choice made yet, a name
    /// taken there is told with [`App::file_clash`] instead of going on.
    Paste { op: FileOp, paths: Vec<String>, into: String, clash: Option<ClashChoice> },
    /// Give an entry a new name; how it went comes back with
    /// [`App::renamed`].
    Rename { path: String, name: String },
    /// Make a folder of this name in the folder `into`; how it went comes
    /// back with [`App::folder_made`], after the folder is listed again.
    MakeFolder { into: String, name: String },
    /// Make an empty file of this name in the folder `into`; how it went
    /// comes back with [`App::file_made`], after the folder is listed
    /// again.
    MakeFile { into: String, name: String },
    /// Give an entry these permission bits; how it went comes back with
    /// [`App::mode_set`].
    SetMode { path: String, mode: u32 },
    /// Read the file at this path to edit it, as much as
    /// [`editor::MAX_BYTES`] and one byte more, telling what it holds with
    /// [`App::text_opened`].
    OpenText(String),
    /// Write `bytes` as the contents of the file at `path`, which keeps
    /// what it has beside them; how it went comes back with
    /// [`App::text_saved`].
    SaveText { path: String, bytes: Vec<u8> },
    /// Delete entries, folders whole.
    Delete(Vec<String>),
    /// Make a zip archive of these paths at `into`.
    Compress { paths: Vec<String>, into: String },
    /// Fetch the selected provider's latest release and patch `slot`.
    InstallKernelSuLatestOn { kmi: String, module: Option<String>, channel: usize, slot: Option<skyward_vab::Slot> },
    /// Stop the work on files under way.
    StopJob,
    /// Give the data partition's files the SELinux labels the installed
    /// system's rules give them, telling how it goes with
    /// [`App::relabel_started`], [`App::relabel_progress`] and
    /// [`App::relabel_ended`].
    Relabel,
    /// Stop giving the data partition's files their labels.
    StopRelabel,
    /// Read the partitions for the filesystem page, which has just opened,
    /// telling them with [`App::set_filesystems`].
    ReadFilesystems,
    /// Read the AVB checks of the slot the phone runs from, telling the
    /// page with `App::avb_read`.
    ReadAvb,
    /// Change one AVB check, having confirmed that the slot still holds
    /// what the page showed.
    SetAvb {
        expected: avbctl::State,
        check: avbctl::Check,
        disabled: bool,
    },
    /// Keep the running slot's vbmeta image as a copy in `place`.
    VbmetaBackup {
        place: Place,
    },
    /// Write the vbmeta copy at `name` in `place` back into the running
    /// slot's vbmeta.
    VbmetaRestore {
        place: Place,
        name: String,
    },
    /// Look for the vbmeta copies kept in the places that can be read,
    /// telling what is found with `App::set_vbmeta_copies`.
    FindVbmeta {
        storage: bool,
        usb: bool,
    },
    ReadPartitions,
    ExportPartition(String),
    StopExport,
    EjectUsb,
    ScanUsb,
    /// Do `action` to the filesystem page's partition by its name, telling
    /// how it goes with [`App::part_work_started`], [`App::part_listed`],
    /// [`App::part_at`], [`App::part_ended`] and [`App::part_work_ended`];
    /// making the data partition afresh as another filesystem is a factory
    /// reset, which tells as erasing tells.
    Filesystem { name: String, action: FsAction },
    /// Save the logs chosen, the recovery's own and the kernel's, into a
    /// folder of their own in internal storage or the temporary folder,
    /// saying where with [`App::report`].
    ExportLogs { recovery: bool, kernel: bool, system: bool, last_start: bool, storage: bool },
    /// Back up the parts ticked, by their place in [`BACKUP_PARTS`], into
    /// a folder of their own in `place`, telling how it goes with
    /// [`App::backup_started`], [`App::backup_plan`], [`App::backup_at`]
    /// and [`App::backup_ended`].
    Backup { parts: [bool; 5], place: Place, compress: bool, verify: bool },
    /// Restore the parts ticked of the backup in the folder `name` of
    /// `place`, telling how it goes as a backup does.
    Restore { place: Place, name: String, parts: [bool; 5] },
    /// Look for backups in the places that can be read, telling what is
    /// found with [`App::set_backups`].
    FindBackups { storage: bool, usb: bool },
    /// What the phone measures of what wiping frees.
    /// Which of the logs the phone has now.
    ReadLogSources,
    /// Name and note a backup, in its folder.
    NameBackup { folder: String, name: Option<String>, note: Option<String> },
    /// Delete the backup in the folder `name` of `place`, telling how it
    /// went with [`App::backup_deleted`].
    DeleteBackup { place: Place, name: String },
    /// Stop the backup under way, or the check before a restore.
    StopBackup,
    /// Read where the update stands, telling it with [`App::set_update`].
    ReadUpdate,
    /// Turn the WLAN on or off; how it stands comes back with
    /// [`App::set_wlan`].
    Wlan(bool),
    ScanWlan,
    JoinWlan { ssid: Vec<u8>, name: String, security: Security, password: Secret },
    JoinSaved(Vec<u8>),
    LeaveWlan,
    /// Ask the update server for the newest system, telling what it
    /// answered with [`App::update_checked`].
    CheckUpdate,
    /// Download `release`'s full package into [`DOWNLOADS`], telling how it
    /// goes with [`App::download_progress`] and [`App::download_ended`].
    Download(Release),
    StopDownload,
    /// Ask GitHub for Skyward's newest release, telling what it answered
    /// with [`App::skyward_checked`].
    CheckSkyward,
    /// Download `build` and write it into the recovery partitions, telling
    /// how it goes with [`App::skyward_progress`] and
    /// [`App::skyward_ended`].
    UpdateSkyward(Build),
    StopSkywardUpdate,
    /// Merge the update that waits in the slot the phone runs from,
    /// telling how it goes with [`App::set_update`].
    Merge,
}

/// A sideways drag on the pinyin candidate bar: where it started, which
/// scroll it began from, how far it could go, and whether it has moved far
/// enough to take over from a candidate tap.
#[derive(Clone, Copy)]
struct ImeSwipe {
    start_x: f32,
    start_y: f32,
    scroll: i32,
    max: i32,
    moved: bool,
}

/// How long the stack takes to settle on a card after the finger lifts.
const RECENTS_SLIDE_MS: u64 = 280;

/// A sideways drag on the recent-page stack: where it started, where the
/// stack was then, and whether it has gone far enough to be a drag rather
/// than a tap.
#[derive(Clone, Copy)]
struct RecentsSwipe {
    start_x: f32,
    start_y: f32,
    pos: f32,
    moved: bool,
}

/// The stack settling on the card nearest where the finger let it go.
#[derive(Clone, Copy)]
struct RecentsSlide {
    from: f32,
    to: f32,
    at: u64,
}

enum Drag {
    Idle,
    /// Finger down and not yet past the touch slop. `edge` is set when the
    /// press began at a screen edge (true for the left one).
    /// `at` is when it came down: held long enough over an entry of the file
    /// manager, it opens what can be done with that entry.
    Press { x: f32, y: f32, action: Option<Action>, edge: Option<bool>, at: u64 },
    /// A press held long enough to have done its work; nothing it does
    /// counts until it lifts.
    Held,
    /// A tile of the control center's chooser being dragged down or up its
    /// rows, by the place the pages list its tile in.
    Tiles { tile: usize },
    /// A finger on a control center notification, before it has moved far
    /// enough to be a left swap or the list scrolling.
    Notice { index: usize, x0: f32, y0: f32, scroll0: f32, decided: bool },
    /// A finger scrolling the control center's notifications.
    NoticeScroll { y0: f32, scroll0: f32 },
    Scroll { last: f32 },
    /// Swiping in from a screen edge, the finger now `x` across; the cue
    /// keeps to height `cy`, set by where the swipe began. Past the
    /// threshold, lifting goes back.
    Edge { start: f32, from_left: bool, armed: bool, x: f32, cy: f32 },
    Slider(Slider, Rect),
    Confirm { which: Confirm, track: Rect, grab: f32 },
    /// Dragging over the page the browser draws: the rectangle it fills,
    /// and where the finger last was in the page's own coordinates.
    BrowserView { rect: Rect, last: (i32, i32) },
    /// A finger on the media player's timeline, and the timeline's track.
    MediaSeek { track: Rect },
    /// Scrolling a terminal's screen back through what the shell wrote, or
    /// the editor's text, `carry` being the part of a row not yet scrolled.
    History { last: f32, carry: f32, pitch: f32 },
    /// Moving an end of the editor's selection by its handle: how far the
    /// finger is from the middle of the row's end it holds, where the
    /// finger is on the page, and when the text next scrolls under a
    /// finger held past the card's first or last row.
    Handle { off: (f32, f32), at: (f32, f32), next: u64 },
    /// Dragging the mark that shows how far down its text the editor's
    /// view stands, held `grab` below the mark's top.
    Thumb { grab: f32 },
    Pattern,
    /// A finger that landed just after the panel lit; nothing it does
    /// counts until it lifts.
    Waking,
    /// The control center's panel dragged up by a finger that came down at
    /// `y0`: it follows the finger and goes or comes back when let go.
    ControlPanel { y0: f32 },
}

/// Where the keys are on a page.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Focus {
    /// Nowhere yet: the first control in view lights once the keys work
    /// the page.
    Unset,
    /// On no control, none showing where the keys scrolled the page.
    Off,
    /// On this control, as it was when the page was last drawn.
    On(Spot),
}

/// Which pane of a split view currently holds hardware-key focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pane {
    Sidebar,
    Detail,
}

/// A button held down, and what holding it does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    /// A volume key, moving the light down the page or up it, and again at
    /// `next`.
    Volume { down: bool, next: u64 },
    /// The power key on the control lit in `pane`, from `at`, which it works
    /// as it comes up; held long enough over an entry of the file manager, it
    /// opens what can be done with the entry, as a long press does.
    Power { pane: Pane, spot: Spot, at: u64 },
    /// The power key on a swipe-to-confirm control, whose knob slides along
    /// its track at `track` from `at` while the key is held; let go once
    /// it has slid far enough, the control confirms.
    Slide { which: Confirm, track: Rect, at: u64 },
    /// Done with: nothing more comes of it until it is let go.
    Spent,
}

const TOAST_MS: u64 = 2000;
/// How long the Bluetooth volume bar stays on screen after a volume key.
const VOLUME_HUD_MS: u64 = 1500;
/// How long a text field's cursor shows and then hides, as the stock
/// fields blink it.
const BLINK_MS: u64 = 500;
/// The spring the home page's search bar moves to the search page's field
/// on, and back: critically damped, fitted to frames of the stock settings
/// on a Xiaomi 17 Ultra.
const MORPH_PERIOD: f32 = 0.292;
/// Along the move, from 0 at the home page to 1 at the search page: where
/// the large title has faded away, and the stretch over which the button
/// leaving the search comes in.
const MORPH_TITLE_GONE: f32 = 0.6;
const MORPH_CANCEL: (f32, f32) = (0.45, 0.95);
/// How blurred that button is as it starts to show, in dp.
const MORPH_CANCEL_BLUR_DP: f32 = 8.0;
/// When what the search page shows under its field comes in after the move
/// starts, and how long it takes, in ms.
const MORPH_BODY_MS: (u64, u64) = (380, 120);
/// A row a finger lands on starts darkening this long after, as the stock
/// settings' rows do; a finger moving on before then scrolls the page, and
/// the row never shows pressed.
const ROW_PRESS_DELAY_MS: u64 = 90;
/// The spring a row held down darkens on, and fades back on once let go:
/// critically damped, fitted to frames of the stock settings on a Xiaomi
/// 17 Ultra.
const ROW_PRESS_PERIOD: f32 = 0.18;
/// A row let go before it showed pressed shows pressed from the lift this
/// long, as Android shows a quick tap.
const QUICK_TAP_MS: u64 = 64;
/// A page opening slides in on a critically damped spring of this period,
/// set off already moving this fast, in screen widths a second; a page
/// going back slides off on a spring of this period, from rest. Both fitted
/// to frames of the stock settings on a Xiaomi 17 Ultra.
const OPEN_PERIOD: f32 = 0.37;
const OPEN_SPEED: f32 = 2.94;
const BACK_PERIOD: f32 = 0.393;
/// A page opened from the home pop-up folds back into its tile: the page
/// becomes a card, then the tile's icon settles into the card's place.
const SHRINK_MS: u64 = 750;
const SHRINK_CARD_MS: u64 = 300;
const SHRINK_CARD_SCALE: f32 = 0.52;
const SHRINK_PAGE_FADES_FROM: u64 = 230;
const SHRINK_PAGE_FADES_FOR: u64 = 230;
const SHRINK_ICON_STARTS: u64 = 230;
const SHRINK_ICON_FADES_FOR: u64 = 165;
const SHRINK_ICON_MS: u64 = 520;
const SHRINK_ICON_SCALE: f32 = 3.0;
/// While a page in front covers it wholly, the page behind stands this far
/// left, in screen widths, darkened this much.
const BEHIND_SHIFT: f32 = 0.25;
const BEHIND_DIM: f32 = 0.47;
/// The most lines of what an install script shows that its page keeps,
/// the latest; the log keeps them all.
const SCRIPT_LINES: usize = 500;
/// How much of a sheet page's top the status-bar band hides, in dp: the
/// page's own status-bar padding, which the sheet does not need.
pub const SHEET_TOP_DP: f32 = 60.0;
/// The round of a sheet page's top corners, in dp.
pub const SHEET_RADIUS_DP: f32 = 18.0;
/// The pop-up card the home "More tools" group opens: its padding, header,
/// gap under the header, and the height its eight rows of tiles need.
pub const CARD_PAD_DP: f32 = 16.0;
pub const CARD_HEADER_DP: f32 = 40.0;
pub const CARD_TOP_GAP_DP: f32 = 10.0;
pub const CARD_HEIGHT_DP: f32 = 632.0;
pub const CARD_CLOSE_DP: f32 = 36.0;
/// The control center's notifications, shaped like its device card: the
/// height of each, the gap between them, and the width the delete button
/// takes on the right when a row is swept open.
pub const NOTICE_CARD_DP: f32 = 74.0;
pub const NOTICE_GAP_DP: f32 = 11.0;
pub const NOTICE_DELETE_DP: f32 = 64.0;
/// How many saved addresses the browser keeps, newest first.
pub const BROWSER_BOOKMARKS_MAX: usize = 100;
/// How many visited addresses the browser keeps, newest first.
pub const BROWSER_HISTORY_MAX: usize = 200;
/// How long a finger rests on an entry, or on the editor's text, before
/// it counts as held, as the system's long press does.
const LONG_PRESS_MS: u64 = 400;
/// A second tap on the editor's text this soon after the first, and this
/// near it, selects the word there.
const DOUBLE_TAP_MS: u64 = 300;
const DOUBLE_TAP_DP: f32 = 16.0;
/// How often the editor's text scrolls a row under a handle of the
/// selection held past the card's first or last row.
const HANDLE_SCROLL_MS: u64 = 60;
/// A finger lifted slower than this, in dp per second, leaves the page
/// where it is.
const MIN_FLING_DP: f32 = 50.0;
/// The fastest a page starts gliding, in dp per second.
const MAX_FLING_DP: f32 = 8000.0;
/// Scroll, in dp, over which a large title fades out.
const TITLE_FADE_DP: f32 = 20.0;
/// Blur, in dp, of a title faded out completely.
const TITLE_BLUR_DP: f32 = 25.0 / 3.0;
/// A search bar folding away: its icon and words fade out over the first
/// this many dp of the fold, then the bar over as many more, gone however
/// faint once its foot reaches its top. A page let go with the bar folded
/// this share of the way or further settles folded, and unfolded short of
/// it, on a critically damped spring of this period set off from rest.
/// Fitted to frames of the stock settings on a Xiaomi 17 Ultra.
const FOLD_FADE_DP: f32 = 26.0;
const FOLD_SETTLE: f32 = 0.5;
const FOLD_PERIOD: f32 = 0.354;
/// How far, in dp, a swipe from an edge has to come in to go back.
const BACK_SWIPE_DP: f32 = 56.0;
/// How close to the bottom edge a swipe-up gesture has to start, in dp.
const BOTTOM_GESTURE_EDGE_DP: f32 = 24.0;
/// How far a bottom-edge swipe-up has to travel, in dp.
const BOTTOM_GESTURE_SWIPE_DP: f32 = 64.0;
/// The back cue sits this far, in dp, above where the finger came down,
/// and stays at that height however the finger then wanders.
const CUE_LIFT_DP: f32 = 9.0;
/// On the About page, where the wordmark's area ends, in dp from the top:
/// the version has faded out by the time it passes under the bar.
const ABOUT_LOGO_DP: f32 = 160.0;
/// Scroll, in dp, over which the wordmark then shrinks and fades.
const ABOUT_LOGO_FADE_DP: f32 = 40.0;
/// Scroll, in dp, over which the About page's field fades out; the field's
/// discs sit in the band this far below the bar.
const ABOUT_FIELD_DP: f32 = 389.0;
/// The field is worked out every this many pixels and filled in between.
const FIELD_CELL: usize = 24;
/// Beside the list of pages the field rises out of the page colour over
/// this much of its pane's width, the list being of that colour.
const FIELD_RISE: f32 = 0.3;
/// Before the panel goes off it stays dim this long, in milliseconds, or
/// a fifth of the screen-off time when that is shorter.
const DIM_MS: u64 = 7000;
/// The dim level is this much below the brightness set, no brighter than
/// the ceiling, and never under the slider's floor unless the brightness
/// set is.
const DIM_DROP: f32 = 0.04;
const DIM_CEILING: f32 = 0.2;
/// The lowest brightness the slider sets.
const MIN_BRIGHTNESS: f32 = 0.02;
/// How much of a slider's span a volume key moves it.
const SLIDER_STEP: f32 = 0.1;
/// The speaker's full range. The audio bridge applies the same ceiling to a
/// value left in its file, and scales every level below it proportionally.
const LOCAL_VOLUME_MAX: f32 = 1.0;
/// Where both sliders start: one step of the keys from their left end.
pub const SLIDER_START: f32 = SLIDER_STEP;
/// While the backlight eases, it steps once a frame of a 120 Hz panel.
const BACKLIGHT_STEP_MS: u64 = 8;
/// Just after the panel lights, a touch or key only keeps it awake: the
/// second tap of a wake habit, or the hand reaching for a phone whose
/// screen an install just lit, should not act. Android's double-tap window.
const WAKE_GUARD_MS: u64 = 400;
/// A volume key held this long moves the light again, then once every
/// [`REPEAT_MS`], as the system repeats a key held.
const REPEAT_DELAY_MS: u64 = 400;
const REPEAT_MS: u64 = 50;
/// The power key and volume down pressed within this long of each other
/// take a screenshot, as the system's key combination does; the first of
/// the two waits this long, or until it is let go, before it does what it
/// does alone.
const CHORD_MS: u64 = 150;
/// How far along its track the knob of a swipe-to-confirm control has to
/// be let go to confirm.
const SLID: f32 = 0.9;
/// How long the power key held takes the knob the whole way along.
const SLIDE_MS: u64 = 700;
/// The response, in seconds, of the spring the page scrolls on to show
/// the control the keys moved to.
const SEEK_PERIOD: f32 = 0.35;
/// How strongly the light tints the control the keys are on, and the one
/// the power key is held down on.
const LIGHT_ALPHA: u8 = 36;
const LIGHT_HELD_ALPHA: u8 = 72;
/// How far past the screen, in screens, a long list keeps its rows drawn.
const NEAR_SCREENS: f32 = 0.5;

/// How the screen's content goes dark as the panel goes off, and comes up
/// as it lights, as the phone's own system moves it: to black in 365 ms
/// slowing as the cube of the time left, from black over 520 ms slowing as
/// its square.
const DARKEN: Ease = Ease::Out(365, 3);
const BRIGHTEN: Ease = Ease::Out(520, 2);
/// The charging screen comes over the page as the phone's own does, over
/// 420 ms slowing as the square of the time left, shows this long from
/// when the cable went in, and goes in 300 ms.
const CHARGE_SHOW: Ease = Ease::Out(420, 2);
const CHARGE_HIDE: Ease = Ease::Out(300, 2);
const CHARGE_MS: u64 = 4000;

/// How a part of the screen eases between shown and hidden.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ease {
    /// A critically damped spring of this period, in seconds.
    Spring(f32),
    /// A straight run over this many milliseconds.
    Linear(u64),
    /// A run over this many milliseconds that slows to a stop, what is
    /// left of the way going as this power of the time left.
    Out(u64, i32),
}

impl Ease {
    fn progress(self, ms: u64) -> f32 {
        match self {
            Ease::Spring(period) => motion::settle(ms, period),
            Ease::Linear(span) => (ms as f32 / span as f32).min(1.0),
            Ease::Out(span, power) => 1.0 - (1.0 - (ms as f32 / span as f32).min(1.0)).powi(power),
        }
    }
}

/// The charging screen: when the cable went in, how far it shows over the
/// page, and whether the panel was dark then and goes dark again after.
struct Charging {
    since: u64,
    shown: Fade,
    dark_after: bool,
}

/// A part of the screen fading in or out: where it is headed, since when,
/// how far in it was then, and how it eases each way.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fade {
    on: bool,
    since: u64,
    from: f32,
    show: Ease,
    hide: Ease,
}

impl Fade {
    fn hidden(show: Ease, hide: Ease) -> Fade {
        Fade { on: false, since: 0, from: 0.0, show, hide }
    }

    fn shown(show: Ease, hide: Ease) -> Fade {
        Fade { on: true, since: 0, from: 1.0, show, hide }
    }

    /// How far in, 0 to 1, at `now`.
    fn level(&self, now: u64) -> f32 {
        let (target, ease) = if self.on { (1.0, self.show) } else { (0.0, self.hide) };
        self.from + (target - self.from) * ease.progress(now.saturating_sub(self.since))
    }

    /// Show or hide it at once, with no fade.
    fn snap(&mut self, on: bool) {
        self.on = on;
        self.from = if on { 1.0 } else { 0.0 };
        self.since = 0;
    }

    fn set(&mut self, on: bool, now: u64) {
        if on != self.on {
            self.from = self.level(now);
            self.since = now;
            self.on = on;
        }
    }

    /// Stand fully in or out at once.
    fn jump(&mut self, on: bool) {
        self.on = on;
        self.from = if on { 1.0 } else { 0.0 };
    }

    fn moving(&self, now: u64) -> bool {
        self.level(now) != if self.on { 1.0 } else { 0.0 }
    }
}

/// How the bar's title comes and goes: sharpening in on a spring and
/// blurring away on a quicker one, or on the About page, fading in a
/// straight line together with the bar.
fn title_fade(hero: bool) -> Fade {
    if hero {
        Fade::hidden(Ease::Linear(150), Ease::Linear(150))
    } else {
        Fade::hidden(Ease::Spring(0.3), Ease::Spring(0.15))
    }
}

fn bar_fade(hero: bool) -> Fade {
    if hero {
        Fade::hidden(Ease::Linear(150), Ease::Linear(150))
    } else {
        Fade::hidden(Ease::Linear(100), Ease::Linear(100))
    }
}

/// The panel at full brightness: it dims over half a second and comes
/// back quickly when touched.
fn full_brightness() -> Fade {
    Fade::shown(Ease::Linear(150), Ease::Linear(500))
}

/// The level the panel dims to shortly before it goes off, for the
/// brightness set.
fn dim_level(full: f32) -> f32 {
    (full - DIM_DROP).clamp(MIN_BRIGHTNESS, DIM_CEILING).min(full)
}

/// How long the panel stays dim before going off, for a screen-off time.
fn dim_span(after: u64) -> u64 {
    DIM_MS.min(after / 5)
}

/// Where a pinned strip shows on a page scrolled to `offset`: with the page,
/// or just under the bar once the page has carried it that far.
fn pinned_top(t: &Theme, p: &Pinned, offset: f32) -> f32 {
    (p.top - offset).max(widgets::bar_bottom(t))
}

/// Whether `r` reaches into the band of the screen from `top` to `bottom`.
fn within(r: Rect, (top, bottom): (f32, f32)) -> bool {
    r.y < bottom && r.y + r.h > top
}

/// Lay the sprite `blurs` keeps, moved by (`dx`, `dy`), in `color` at
/// `level` of its strength, blurred by `blur` pixels.
fn draw_faded(out: &mut Canvas, blurs: &mut Blurs, dx: f32, dy: f32, color: Rgba, level: f32, blur: f32) {
    if level > 0.0 {
        blurs.get(blur).draw(out, dx, dy, color, level);
    }
}

/// The home page's search bar moving up to become the search page's
/// field, or back down, as the stock settings move it: the home page's
/// content goes at once on the way up and comes along under the bar on
/// the way down; the large title fades and blurs as it goes up with the
/// bar; the button leaving the search fades and sharpens in; the keyboard
/// rises with the bar; and what the search page shows under its field
/// comes in last.
struct Morph {
    /// Up to the search page.
    into: bool,
    /// How far along it is, from 0 at the home page to 1 at the search
    /// page, as a spring in thousandths settling on the end it goes to.
    spring: Spring,
    start: u64,
    /// How far the home page was scrolled, where its bar stood.
    scroll: f32,
    /// The search page's keyboard, and where it rests.
    keyboard: Option<(Canvas, i32)>,
    /// What the search page shows between its field and the keyboard, and
    /// where.
    body: Option<(Canvas, i32)>,
    /// The home page's large title, and the button's disc and cross.
    title: Option<Blurs>,
    cancel: Option<(Blurs, Blurs)>,
}

impl Morph {
    /// How far along it is at `now`, and whether it has settled.
    fn at(&self, now: u64) -> (f32, bool) {
        let (x, done) = self.spring.at(now);
        (if self.into { 1.0 } else { 0.0 } + x / 1000.0, done)
    }
}

/// A row of the page under a finger, darkening behind its words and icon:
/// where it lies on the page, when it starts darkening, and when it starts
/// fading back.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RowPress {
    rect: Rect,
    rise: u64,
    fall: Option<u64>,
}

impl RowPress {
    /// How dark the row is at `now`, from 0 to 1.
    fn level(&self, now: u64) -> f32 {
        if now < self.rise {
            return 0.0;
        }
        let up = |t: u64| motion::settle(t - self.rise, ROW_PRESS_PERIOD);
        match self.fall {
            Some(fall) if now >= fall => up(fall) * (1.0 - motion::settle(now - fall, ROW_PRESS_PERIOD)),
            _ => up(now),
        }
    }

    /// Whether it has faded back after being let go.
    fn gone(&self, now: u64) -> bool {
        self.fall.is_some_and(|fall| now >= fall && motion::settle(now - fall, ROW_PRESS_PERIOD) == 1.0)
    }

    /// Whether it is darkening or fading back at `now`.
    fn changing(&self, now: u64) -> bool {
        let dark = self.fall.is_none() && now >= self.rise && motion::settle(now - self.rise, ROW_PRESS_PERIOD) == 1.0;
        now >= self.rise && !dark && !self.gone(now)
    }

    /// The finger lifted at `now`: a row that had not shown pressed yet
    /// shows it a moment.
    fn lift(&mut self, now: u64) {
        if now < self.rise {
            self.rise = now;
            self.fall = Some(now + QUICK_TAP_MS);
        } else {
            self.fall = Some(now);
        }
    }
}

/// How a page showed on a frame: how far scrolled, and how far past an end
/// with that; how far its bar and the bar's title had come in; where the
/// keys' light was; whether the cursor showed; how dark the row a finger
/// held was; and the button a finger held.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    scroll: f32,
    offset: f32,
    bar: f32,
    title: f32,
    light: Option<(Group, Rect, f32, Rgba)>,
    caret: bool,
    row: f32,
    pressing: Option<Action>,
}

/// A page sliding over another as it opens or goes back, as the stock
/// settings slide them. A page opened comes in from the right edge over
/// the page it opens from, which shifts a quarter of the way left and
/// darkens; going back, the page left slides off to the right over the
/// page gone back to, which comes back from the left and brightens. The
/// page in front has its left corners rounded as the screen's are.
struct Turn {
    /// Going back: the page in front is the page left; else the page
    /// opened.
    back: bool,
    /// The page left, as it last showed.
    left: Canvas,
    /// How far from the left edge the page in front stands, in thousandths
    /// of the screen's width, as a spring settling where it goes; set off
    /// on the first frame of the slide.
    spring: Option<Spring>,
    /// This page arrives from or leaves to the bottom, as a sheet, rather
    /// than sliding from the right.
    vertical: bool,
}

/// The theme the page's own top-right buttons take in the card header: the
/// first sits just left of the close button and the rest stand left of it.
pub(super) fn card_button_theme(t: &Theme, card: &Card) -> Theme {
    let mut bt = *t;
    let close_left = card.w as f32 - card.pad - card.close;
    let first = close_left - t.m.dp(25.0);
    let offset = bt.m.back_x + bt.m.back_w / 2.0 + bt.m.dp(1.55);
    bt.m.w = (first + offset).round().max(0.0) as u32;
    bt.m.back_cy = card.header_cy();
    bt
}

impl App {
    /// Where the page card's close X and its own top-right buttons are on
    /// the screen, and what each does. They lie above the page itself.
    pub(super) fn card_header_hits(&self) -> Vec<(crate::geom::Rect, Action)> {
        let Some(card) = self.sheet_card() else { return Vec::new() };
        let t = self.theme();
        let bt = card_button_theme(&t, &card);
        let close_left = card.w as f32 - card.pad - card.close;
        let close_action = match self.screen() {
            Screen::Files | Screen::FilesOtg | Screen::Choose(_) | Screen::ChooseKo(_) => Action::ExitPage,
            _ => Action::Back,
        };
        let mut hits = vec![(
            crate::geom::Rect::new(
                card.x as f32 + close_left,
                card.y as f32 + card.pad,
                card.close,
                card.close,
            ),
            close_action,
        )];
        if let Some(frame) = self.frame.as_ref() {
            for (place, _, action) in frame.buttons() {
                let (cx, cy, r) = widgets::button_disc(&bt, place);
                let r = r + t.m.dp(4.0);
                hits.push((
                    crate::geom::Rect::new(card.x as f32 + cx - r, card.y as f32 + cy - r, r * 2.0, r * 2.0),
                    action,
                ));
            }
        }
        hits
    }
}

/// Where a page opened from the home pop-up returns to: the tile's icon
/// and, if one was read, that icon's pixels.
struct PopupReturn {
    /// The icon's square on the screen, in pixels.
    target: Rect,
    icon: Option<Canvas>,
}

/// A page folding back into the home pop-up tile it came from.
struct Shrink {
    /// The page as it last showed.
    page: Canvas,
    /// The destination icon and its pixels.
    target: Rect,
    icon: Option<Canvas>,
    /// When the first frame of the fold was asked for.
    start: u64,
    /// How far up the page had already been pulled when the fold began.
    lifted: f32,
}

/// Whether a control is a row: as wide as the cards it lies on.
fn row_wide(t: &Theme, r: Rect) -> bool {
    let m = &t.m;
    (r.x - m.margin).abs() < 0.5 && (r.w - (m.w as f32 - m.margin * 2.0)).abs() < 0.5
}

/// The whole pixels of the page's `canvas` a held row's `rect` covers:
/// left, top, width and height.
fn row_part(r: Rect, canvas: &Canvas) -> (u32, u32, u32, u32) {
    let (x0, y0) = (r.x.floor().max(0.0) as u32, r.y.floor().max(0.0) as u32);
    let (x1, y1) = (((r.x + r.w).ceil() as u32).min(canvas.w), ((r.y + r.h).ceil() as u32).min(canvas.h));
    // Resetting a section can take rows away above the one held down, or
    // scroll a long sheet so that the held row is off the canvas. Its rect
    // then ends before it starts; clamp instead of wrapping to a huge band.
    (x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0))
}

/// The keyboard at the foot of a typing page's `frame`, and where it rests.
fn keyboard_strip(t: &Theme, frame: &Frame) -> (Canvas, i32) {
    let top = (t.m.h as f32 - widgets::keyboard_height(t)).floor() as i32;
    let mut strip = Canvas::new(frame.canvas.w, (frame.canvas.h as i32 - top).max(0) as u32);
    strip.put_rows(&frame.canvas, top, frame.canvas.h as i32, 0);
    (strip, top)
}

/// The pop-up card in the middle of the panel: its screen rectangle and
/// the geometry a page laid out inside it uses.
#[derive(Clone, Copy, Debug)]
pub(super) struct Card {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    /// Card-local padding and header, and where the body starts.
    pub pad: f32,
    pub header: f32,
    pub body_top: f32,
    pub close: f32,
    pub radius: f32,
}

impl Card {
    pub fn rect(&self) -> crate::geom::Rect {
        crate::geom::Rect::new(self.x as f32, self.y as f32, self.w as f32, self.h as f32)
    }
    pub fn header_cy(&self) -> f32 {
        self.pad + self.header / 2.0
    }
}

pub struct App {
    pub state: State,
    /// The theme whose colours the frames and cached art were drawn with.
    theme_now: Option<crate::theme::ThemeKind>,
    detailed_haptics: bool,
    slider_haptic: Option<(u8, u64)>,
    /// The pages open, the one shown last: each with how far it is
    /// scrolled and where the keys are on it.
    stack: Vec<(Screen, f32, Focus)>,
    frame: Option<Frame>,
    /// The controls of the page drawn, in the order the keys go through
    /// them.
    spots: Option<Vec<Spot>>,
    /// The keys are working the pages: the control they are on is lit. A
    /// touch puts the light out, and a volume key brings it back.
    keys: bool,
    /// The button held down, and what holding it does.
    button: Option<(Key, Press)>,
    /// The first of the power key and volume down gone down, waiting for
    /// the other to take a screenshot, and when it went down.
    chord: Option<(Key, u64)>,
    /// The power menu the power key opens, and the rows it last drew.
    power_menu: Option<power_menu::PowerMenu>,
    power_hits: Vec<Hit>,
    /// The softened copy of the page the power menu stands on, made once
    /// while it stands.
    power_blur: Option<Canvas>,
    /// The page the lock lies over, at the scroll it had, and its drawn
    /// canvas; the lock's own offset, the finger dragging it, and the slide
    /// carrying it once the finger lets go.
    lock_under: Option<(Screen, f32)>,
    lock_under_canvas: Option<Canvas>,
    /// The page the control center's panel lies over, at its scroll, and its
    /// drawn canvas.
    control_under: Option<(Screen, f32)>,
    control_under_canvas: Option<Canvas>,
    /// The page under the control center, blurred once for its glass.
    control_under_blurred: Option<Canvas>,
    /// How far up the panel has been dragged, the finger that last moved it,
    /// and the slide carrying it once the finger lets go.
    control_away: f32,
    /// How many rows of the panel the pull from the status bar has brought
    /// down: the screen's height once it is fully down.
    control_reveal: f32,
    control_last: Option<(u64, f32)>,
    control_slide: Option<control_panel::PanelSlide>,
    lock_away: f32,
    lock_drag: Option<f32>,
    lock_last: Option<(u64, f32)>,
    lock_slide: Option<lock_slide::LockSlide>,
    lock_hold: Option<lock_slide::LockHold>,
    lock_fade: Option<lock_slide::LockFade>,
    lock_alpha: f32,
    /// The page scrolling of its own accord, to show the control the keys
    /// moved to or to fold its search bar whole or not at all: where it
    /// comes to rest, and the spring taking it there.
    seek: Option<(f32, Spring)>,
    /// A swipe-to-confirm control whose knob the power key moved, to draw
    /// again with the page.
    knob: Option<(Confirm, Rect)>,
    /// The slider lit takes the volume keys, until the power key lets it
    /// go.
    adjusting: bool,
    /// How tall the page was when last drawn: one being drawn again, as
    /// work under way tells how far it has come, scrolls as far meanwhile.
    height: f32,
    /// The rows of the page's long list drawn so far, by their place in it;
    /// those far off screen are let go, their canvases kept spare for the
    /// next rows to be drawn on.
    drawn: Vec<(usize, Canvas)>,
    spare: Vec<Canvas>,
    /// The current page's large and bar titles, for their words and the
    /// theme, with their blurred versions as they are needed. A page can
    /// change its title in place, as work on files does once it ends.
    titles: Option<((String, bool), Blurs, Blurs)>,
    /// The icon and words of the current page's folding search bar, for
    /// its words and the theme.
    search_words: Option<((&'static str, bool), Canvas)>,
    /// The `<` chip for the theme (dark or not), and where it goes.
    chip: Option<(bool, Canvas, i32, i32)>,
    /// The chip behind the round button at the right end of the bar, as
    /// for `<`.
    button_chip: Option<(bool, Canvas, i32, i32)>,
    /// The folder the terminal page's shell last started in, where Enter
    /// starts it again once it has ended.
    shell_folder: String,
    /// How wide a cell of the editor's text is, measured as a file opens.
    text_cell: f32,
    /// When and where on the page the editor's text was last tapped, and
    /// the row and column of the text there: a second tap there soon
    /// after selects the word.
    last_tap: Option<(u64, f32, f32, usize, f32)>,
    /// The file the editor shows is being saved to be left: once it is
    /// written, its page goes.
    leaving_saved: bool,
    /// The About page field's dither, made for the screen once.
    dither: Option<glow::Dither>,
    toast: Option<(String, u64)>,
    /// Until when the volume bar stays up after a volume key.
    volume_hud_until: Option<u64>,
    /// Whether that bar is the speaker's rather than the headset's.
    volume_hud_speaker: bool,
    /// Whether the speaker currently has an output stream.
    local_audio: bool,
    /// The speaker volume the volume keys set, 0..[`LOCAL_VOLUME_MAX`]. AERA
    /// starts at 30%.
    local_volume: f32,
    /// When a pattern the secure hardware turned down, still showing on
    /// the decrypt page's grid, is wiped from it.
    pattern_wipe: Option<u64>,
    drag: Drag,
    /// A finger that came down in the bottom edge, and whether the gesture
    /// it may make is the home one (from the home page or its pop-up) or
    /// the page-to-home one. It goes when the finger lifts or swipes far
    /// enough.
    bottom_gesture: Option<(f32, bool)>,
    /// A finger on the pinyin candidate bar, if it may scroll it.
    ime_swipe: Option<ImeSwipe>,
    /// A finger on the recent-page stack, if it may turn a card.
    recents_swipe: Option<RecentsSwipe>,
    /// The stack sliding on to the card its finger chose.
    recents_slide: Option<RecentsSlide>,
    /// The field of the editor's bar a finger is on, if it is putting the
    /// caret there.
    field: Option<widgets::TextBox>,
    tracker: Tracker,
    /// The page gliding on after a flick.
    fling: Option<Fling>,
    /// A terminal's screen or the editor's text gliding on after a flick:
    /// the glide, a row's height, and how many rows it has scrolled so far.
    glide: Option<(Fling, f32, isize)>,
    /// How far a dragging finger has pulled the page past an end:
    /// negative past the top, positive past the bottom.
    pull: f32,
    /// The page springing back after being pulled or thrown past an end.
    bounce: Option<Spring>,
    /// The back cue shrinking away after a swipe that did not go back:
    /// its edge, where it sits, and its depth.
    cue: Option<(bool, f32, Spring)>,
    title: Fade,
    bar: Fade,
    /// A page was put up, or the file manager's folder changed: once it is
    /// rendered, the bar and its title stand as its scroll has them,
    /// without easing in or out.
    snap: bool,
    /// The control of the page that touching does this to comes into view
    /// once the page is rendered: there at once, as a folder just made
    /// does in the folder listed again, or easing there from the time
    /// given, as the control does that a page grown longer under a finger
    /// has put past the screen's end.
    bring: Option<(Action, Option<u64>)>,
    /// The About page's moving field, while that page shows.
    glow: Option<GlowClock>,
    /// The terminal page's shell, from when it is first opened; it goes on
    /// while other pages show.
    term: Option<Term>,
    display_on: bool,
    /// The screen is off to ordinary work and shows the low always-on clock.
    ambient: bool,
    /// When the screen was last touched or a key pressed; set on the first
    /// tick, so the time before the UI started does not count.
    active: Option<u64>,
    /// When the panel last lit from dark, for the brief guard that keeps a
    /// stray touch or key from acting on a page just put up.
    woke_at: Option<u64>,
    /// The panel at full brightness, or easing to the dim level it takes
    /// shortly before going off.
    bright: Fade,
    /// The screen's content against black: it goes dark as the panel goes
    /// off, under the backlight held then, and comes up as the panel lights.
    curtain: Fade,
    darkening: Option<f32>,
    /// The charging screen, from when a cable goes in until it has gone,
    /// with the level and what the charger does drawn for it, and the
    /// screen it is drawn on while it comes or goes over the page.
    charging: Option<Charging>,
    charge_art: Option<charge::Art>,
    charge_canvas: Option<Canvas>,
    /// While a text field's cursor is up: the page, how many edits had
    /// been typed, and when it came up whole on them. It shows for the
    /// first half of each blink from then on, so it is whole again at each
    /// edit and on each page it comes up on.
    blink: Option<(Screen, u64, u64)>,
    /// Edits typed into any text field so far.
    edits: u64,
    /// Whether the frame last composed showed the cursor.
    caret_shown: bool,
    /// The home page's search bar on its way to the search page's field,
    /// or back.
    morph: Option<Morph>,
    /// The row a finger holds down, or let go of while it fades back, and
    /// the part of the page it lies on as drawn and as drawn held down.
    row_press: Option<RowPress>,
    /// A finger held on a control center tile, and whether that hold has
    /// already turned the panel into its editing.
    tile_hold: Option<(u64, f32, f32)>,
    tile_held: bool,
    row_art: Option<(Canvas, Canvas)>,
    /// How the page showed on the last frame, while it can be drawn so
    /// again: until it is rendered anew.
    shown: Option<View>,
    /// A page sliding in over the page left, or off over the page gone
    /// back to.
    turn: Option<Turn>,
    /// The home pop-up tile a page opened from it returns to, kept for as
    /// long as that pop-up stays open.
    home_return: Option<PopupReturn>,
    /// A page folding back into that tile while the pop-up stays open.
    shrink: Option<Shrink>,
    /// While a page slides: the page shown drawn on its own, and how it
    /// showed, to slide it again as it was while it shows the same.
    layer: Option<(View, Canvas)>,
    /// Bands of rows of the page drawn that show what has changed since,
    /// to draw again.
    stale: Vec<(u32, u32)>,
    /// How many columns from the left edge of the page's rows drawn are
    /// drawn; a page opened is drawn across as it slides in.
    cols: u32,
    /// The canvas the last page left was drawn on, to draw the next on.
    backdrop: Option<Canvas>,
    /// The top strip of the page under the first sheet page in the stack,
    /// behind the sheet's rounded top and its status-bar band.
    sheet_under: Option<Canvas>,
    /// The whole page under the first card sheet, dimmed behind it.
    sheet_base: Option<Canvas>,
    /// Where the finger touching a card page is: in its body, its header,
    /// or outside it.
    sheet_body_touch: bool,
    sheet_header_touch: bool,
    sheet_outside_touch: bool,
    sheet_edge_touch: bool,
    /// Split-pane state, when the panel is wide enough for a sidebar.
    split: Option<split::Split>,
    /// How round the screen's corners are, in pixels.
    corners: f32,
    dirty: bool,
    w: u32,
    h: u32,
    px_per_dp: f32,
}

impl App {
    pub fn enable_detailed_haptics(&mut self) {
        self.detailed_haptics = true;
    }

    pub fn new(start: Screen, w: u32, h: u32, px_per_dp: f32) -> Self {
        let split = crate::theme::is_split(w, h, px_per_dp).then(|| split::Split::new(w, h, px_per_dp));
        let stack = if split.is_some() && start == Screen::Home {
            vec![(Screen::Home, 0.0, Focus::Unset), (Screen::About, 0.0, Focus::Unset)]
        } else {
            vec![(start, 0.0, Focus::Unset)]
        };
        let hero = false;
        App {
            state: State::default(),
            theme_now: None,
            detailed_haptics: false,
            slider_haptic: None,
            stack,
            frame: None,
            spots: None,
            // The touchscreen may run from the partitions fastboot leaves
            // out, so its page starts worked with the keys.
            keys: start == Screen::Fastboot,
            button: None,
            chord: None,
            power_menu: None,
            power_hits: Vec::new(),
            power_blur: None,
            lock_under: None,
            lock_under_canvas: None,
            control_under: None,
            control_under_canvas: None,
            control_under_blurred: None,
            control_away: 0.0,
            control_reveal: 0.0,
            control_last: None,
            control_slide: None,
            lock_away: 0.0,
            lock_drag: None,
            lock_last: None,
            lock_slide: None,
            lock_hold: None,
            lock_fade: None,
            lock_alpha: 1.0,
            seek: None,
            knob: None,
            adjusting: false,
            height: 0.0,
            drawn: Vec::new(),
            spare: Vec::new(),
            titles: None,
            search_words: None,
            chip: None,
            button_chip: None,
            shell_folder: "/".into(),
            text_cell: 0.0,
            last_tap: None,
            leaving_saved: false,
            dither: None,
            toast: None,
            volume_hud_until: None,
            volume_hud_speaker: false,
            local_audio: false,
            local_volume: 0.30,
            pattern_wipe: None,
            drag: Drag::Idle,
            bottom_gesture: None,
            ime_swipe: None,
            recents_swipe: None,
            recents_slide: None,
            field: None,
            tracker: Tracker::default(),
            fling: None,
            glide: None,
            pull: 0.0,
            bounce: None,
            cue: None,
            title: title_fade(hero),
            bar: bar_fade(hero),
            snap: false,
            bring: None,
            glow: None,
            term: None,
            display_on: true,
            ambient: false,
            active: None,
            woke_at: None,
            bright: full_brightness(),
            curtain: Fade::shown(BRIGHTEN, DARKEN),
            darkening: None,
            charging: None,
            charge_art: None,
            charge_canvas: None,
            blink: None,
            edits: 0,
            caret_shown: false,
            morph: None,
            row_press: None,
            tile_hold: None,
            tile_held: false,
            row_art: None,
            shown: None,
            turn: None,
            home_return: None,
            shrink: None,
            layer: None,
            stale: Vec::new(),
            cols: 0,
            backdrop: None,
            sheet_under: None,
            sheet_base: None,
            sheet_body_touch: false,
            sheet_header_touch: false,
            sheet_outside_touch: false,
            sheet_edge_touch: false,
            split,
            corners: 0.0,
            dirty: true,
            w,
            h,
            px_per_dp,
        }
    }

    /// Whether the UI is currently presenting the split view.
    pub(super) fn split_active(&self) -> bool {
        self.split.is_some() && self.stack[0].0 == Screen::Home
    }

    /// Width of the active detail page canvas (`detail_w` in split view, `self.w` otherwise).
    pub(super) fn pane_w(&self) -> u32 {
        if let Some(card) = self.sheet_card() {
            return card.w;
        }
        match &self.split {
            Some(sp) if self.stack[0].0 == Screen::Home => sp.detail_w,
            _ => self.w,
        }
    }

    /// The height a page is laid out in: the card's height for a sheet.
    pub(super) fn page_h(&self) -> u32 {
        self.sheet_card().map_or(self.h, |card| card.h)
    }

    /// The card a page above the root is drawn in, if it is a sheet. The
    /// split view keeps its own full-height detail pane.
    pub(super) fn sheet_card(&self) -> Option<Card> {
        if self.split_active() || !self.is_sheet() {
            return None;
        }
        let t = self.full_theme();
        let m = &t.m;
        let w = ((m.w as f32 - 2.0 * m.margin).min(m.dp(560.0))).round().max(0.0) as u32;
        let h = m.dp(CARD_HEIGHT_DP).min((m.h as f32 - 2.0 * m.margin).max(0.0)).round().max(0.0) as u32;
        if w == 0 || h == 0 {
            return None;
        }
        let x = ((m.w as f32 - w as f32) / 2.0).round() as i32;
        let y = ((m.h as f32 - h as f32) / 2.0).round() as i32;
        let pad = m.dp(CARD_PAD_DP);
        let header = m.dp(CARD_HEADER_DP);
        let body_top = pad + header + m.dp(CARD_TOP_GAP_DP);
        Some(Card {
            x,
            y,
            w,
            h,
            pad,
            header,
            body_top,
            close: m.dp(CARD_CLOSE_DP),
            radius: m.card_radius,
        })
    }

    /// How far in from its left edge, in pixels, the About page's field
    /// rises out of the page colour: beside the list of pages, a part of
    /// its pane; on a page that fills the screen, not at all.
    pub(super) fn field_rise(&self) -> usize {
        match &self.split {
            Some(sp) if self.split_active() => (sp.detail_w as f32 * FIELD_RISE).round() as usize,
            _ => 0,
        }
    }

    /// Minimum stack depth in the current layout mode (`2` in split view, `1` otherwise).
    pub(super) fn min_stack(&self) -> usize {
        if self.split_active() { 2 } else { 1 }
    }

    /// Whether an edge-swipe back gesture can leave the current page, put
    /// away the home page's open pop-up or the background task cards.
    pub(super) fn can_edge_back(&self) -> bool {
        self.stack.len() > self.min_stack()
            || (self.split_active() && self.screen() == Screen::Search)
            || (self.screen() == Screen::Home && (self.state.home_group.is_some() || self.state.recents_open))
    }

    /// Drop width-dependent rendering caches when switching between fullscreen and split view.
    pub(super) fn reset_split_caches(&mut self) {
        self.dither = None;
        self.backdrop = None;
        self.layer = None;
        self.turn = None;
        self.shrink = None;
        self.drawn.clear();
        self.spare.clear();
        self.chip = None;
        self.button_chip = None;
        self.titles = None;
        self.search_words = None;
    }

    /// Transition to the root recovery view (`[Home, About]` on split, `[Home]` on phone).
    /// The lock screen is done once the data partition is open: the page
    /// behind it becomes the home page, so leaving the page that opened the
    /// data goes home rather than back to a lock that has nothing to lock.
    /// Open `screen` at once over the page shown, with nothing sliding
    /// across: the page that opens it draws what it reveals itself, as the
    /// control center does under a finger.
    /// Close the page opened over another at once, back to the page under it.
    pub fn close_over(&mut self) {
        if self.screen() == Screen::Control && self.stack.len() > 1 {
            self.stack.pop();
            self.clear_control();
            self.settle_page();
            self.refresh();
        }
    }

    pub fn open_over(&mut self, screen: Screen) {
        if self.screen() == screen {
            return;
        }
        if screen == Screen::Control {
            self.arm_control();
        }
        self.stack.push((screen, 0.0, Focus::Unset));
        self.settle_page();
        self.refresh();
    }

    pub fn data_opened(&mut self) {
        if !matches!(self.state.data, Data::Open | Data::Erased) {
            return;
        }
        // The lock screen over the unlock page is done with once what it
        // locks is open. One raised over a page that is already open — the
        // lock that comes back when the panel lights — is not: a late word
        // that the data opened must not take it away.
        let unlock_first = self.stack.len() == 1 && self.stack[0].0 == Screen::Decrypt;
        let lock_over_decrypt = self
            .stack
            .iter()
            .enumerate()
            .any(|(at, (screen, ..))| *screen == Screen::Lock && at > 0 && self.stack[at - 1].0 == Screen::Decrypt);
        if !unlock_first && !lock_over_decrypt {
            return;
        }
        // With the AERA screen lock set, what opens below it does not open
        // the lock: the page that was the unlock page becomes home, and
        // the lock (and a credential question above it) stays.
        let protected = self.state.lock_credential.is_some() && self.stack.iter().any(|(screen, ..)| *screen == Screen::Lock);
        if protected && lock_over_decrypt {
            if let Some((screen, ..)) = self.stack.first_mut()
                && *screen == Screen::Decrypt
            {
                *screen = Screen::Home;
            }
            self.lock_under = Some((Screen::Home, 0.0));
            self.lock_under_canvas = None;
            return;
        }
        self.stack.clear();
        self.stack.push((Screen::Home, 0.0, Focus::Unset));
        self.clear_lock();
        self.settle_page();
        self.refresh();
    }

    /// The lock screen sits over the page that opens the data partition, so
    /// that a swipe up shows that page at once rather than opening another.
    pub fn show_lock(&mut self) {
        if self.screen() == Screen::Decrypt && !self.stack.iter().any(|(screen, ..)| *screen == Screen::Lock) {
            self.arm_lock();
            self.push(Screen::Lock);
        }
    }

    /// The panel was lit again with the power key: the lock screen comes
    /// back over the page that was showing, and a swipe up shows that page
    /// again, as the phone's own lock does. The control center still closes
    /// to home; the page that opens the data partition keeps its password
    /// page under the lock.
    pub(super) fn lock_on_wake(&mut self) {
        if self.screen() == Screen::Lock {
            self.lock_away = 0.0;
            self.lock_drag = None;
            self.lock_slide = None;
            self.lock_hold = None;
            self.lock_fade = None;
            self.lock_alpha = 1.0;
            self.state.lock_progress = 0.0;
            return;
        }
        if self.screen() == Screen::LockCredential
            && self.state.lock_ask.as_ref().is_some_and(|ask| ask.kind == crate::lock::LockAskKind::Verify)
        {
            // The credential page is the lock screen's own gate; it stays
            // where it is when the panel comes back.
            return;
        }
        if self.screen() == Screen::Control {
            self.go_home();
        }
        self.arm_lock();
        self.push(Screen::Lock);
    }

    pub(super) fn go_home(&mut self) {
        self.state.recents_open = false;
        self.state.recents_from_page = false;
        self.state.resumed_from_recents = false;
        if self.split.is_some() {
            let outgoing = (!self.split_active()).then(|| self.snapshot_turn(true)).flatten();
            let sp = self.split.as_mut().expect("checked above");
            sp.stop_motion();
            sp.invalidate_frame();
            sp.active = Some(Screen::About);
            sp.before_search = None;
            sp.scroll = 0.0;
            sp.key_pane = Pane::Sidebar;
            sp.turn = outgoing;
            sp.snap = true;
            self.stack = vec![(Screen::Home, 0.0, Focus::Unset), (Screen::About, 0.0, Focus::Unset)];
            self.reset_split_caches();
        } else {
            self.stack = vec![(Screen::Home, 0.0, Focus::Unset)];
        }
        self.clear_control();
        self.settle_page();
        self.refresh();
    }

    /// The screen's corners are rounded to `radius` pixels: so are the
    /// leading corners of a page sliding over another.
    pub fn set_screen_corners(&mut self, radius: f32) {
        self.corners = radius;
    }

    /// The theme the settings choose, before the system's dark mode and
    /// the clock's hour have their say.
    pub fn resolved_theme(&self) -> crate::theme::ThemeKind {
        if self.state.night_theme {
            let hour = crate::fmt::hour(self.state.now, self.state.zone());
            if (7..19).contains(&hour) {
                crate::theme::ThemeKind::Dawn
            } else {
                crate::theme::ThemeKind::Obsidian
            }
        } else if self.state.follow_system_theme {
            if self.state.system_dark.unwrap_or(false) {
                crate::theme::ThemeKind::Obsidian
            } else {
                crate::theme::ThemeKind::Dawn
            }
        } else {
            self.state.theme
        }
    }

    /// A theme at a width, with the accent the pages were given, if one was.
    pub(super) fn themed(&self, w: u32, h: u32, px_per_dp: f32) -> Theme {
        let mut t = Theme::of(self.resolved_theme(), w, h, px_per_dp);
        if let Some((r, g, b)) = self.state.accent {
            t.pal.accent = crate::color::Rgba::rgb(r, g, b);
        }
        let opacity = self.state.card_opacity.clamp(0.0, 1.0);
        if opacity < 1.0 {
            t.pal.card = t.pal.card.with_alpha((t.pal.card.a as f32 * opacity).round() as u8);
            t.hero.card = t.hero.card.with_alpha((t.hero.card.a as f32 * opacity).round() as u8);
        }
        t
    }

    /// Put the keys' light out, as a touch on the glass does.
    pub(super) fn keys_off(&mut self) {
        if self.keys {
            self.keys = false;
            self.adjusting = false;
            self.dirty = true;
        }
    }

    /// Whether an overlay above the pages owns the panel: the power menu,
    /// the charging screen, the lock or the control center over a page.
    pub fn overlay_open(&self, _now: u64) -> bool {
        self.power_menu.is_some()
            || self.charge_shown()
            || self.screen() == Screen::Lock
            || (self.screen() == Screen::Control && self.control_under.is_some())
    }

    pub fn theme(&self) -> Theme {
        let mut t = self.themed(self.pane_w(), self.page_h(), self.px_per_dp);
        if let Some(card) = self.sheet_card() {
            t.m.sheet = true;
            t.m.margin = card.pad;
            t.m.bottom_margin = card.pad;
            t.m.title_x = card.pad;
            t.m.title_top = card.pad;
            t.m.title_px = t.m.dp(21.0);
            t.m.back_cy = card.header_cy();
            t.m.content_top = card.body_top;
            // The page cards stand on the same white card the home pop-up
            // uses; their cards take its grey.
            t.pal.bg = t.pal.popup;
            t.pal.card = t.pal.search;
        }
        t
    }

    /// The chosen theme, the installed system's dark mode or the hour has
    /// changed it. Clear what was drawn with the old colours and draw again.
    pub(crate) fn settle_theme(&mut self) {
        let kind = self.resolved_theme();
        if self.theme_now == Some(kind) {
            return;
        }
        self.theme_now = Some(kind);
        self.state.dark = kind.dark();
        self.chip = None;
        self.button_chip = None;
        self.titles = None;
        self.search_words = None;
        self.dither = None;
        self.refresh();
    }

    /// The installed system's dark mode was read, or could not be: follow it
    /// when the theme is set to.
    pub fn set_system_dark(&mut self, dark: Option<bool>) {
        if self.state.system_dark != dark {
            self.state.system_dark = dark;
            if self.state.follow_system_theme {
                self.settle_theme();
            }
        }
    }

    pub fn screen(&self) -> Screen {
        self.top().0
    }

    fn top(&self) -> &(Screen, f32, Focus) {
        self.stack.last().expect("the page stack always holds a page")
    }

    fn top_mut(&mut self) -> &mut (Screen, f32, Focus) {
        self.stack.last_mut().expect("the page stack always holds a page")
    }

    /// Whether the panel needs a new frame since the last call.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// When time next has to pass through [`App::tick`]: at once while
    /// something on the lit screen moves on its own, a frame on while the
    /// backlight eases, else when a shown message should disappear or the
    /// panel should dim or go off.
    pub fn deadline(&self, now: u64) -> Option<u64> {
        let sliding = matches!(self.button, Some((_, Press::Slide { .. }))) && self.state.confirm < 1.0;
        let spinning = self.display_on && self.screen() == Screen::Decrypt && matches!(self.state.data, Data::Closed | Data::Opening);
        let moving = self.display_on
            && (spinning
                || self.fling.is_some()
                || self.glide.is_some()
                || self.bounce.is_some()
                || self.seek.is_some()
                || self.recents_slide.is_some()
                || sliding
                || self.cue.is_some()
                || self.title.moving(now)
                || self.bar.moving(now)
                || self.morph.is_some()
                || self.turn.is_some()
                || self.shrink.is_some()
                || self.lock_slide.is_some()
                || self.lock_hold.is_some()
                || self.lock_fade.is_some()
                || self.power_menu_moving(now)
                || self.control_slide.is_some()
                || self.row_press.is_some_and(|p| p.changing(now) || p.gone(now))
                || self.glowing());
        // The content going dark or coming up, and the charging screen's
        // tide, move a frame at a time while the panel is lit.
        let lit = self.panel(now).is_some();
        if moving || (lit && (self.curtain.moving(now) || self.charging.is_some())) {
            return Some(0);
        }
        let darkens = self.row_press.map(|p| p.rise).filter(|&rise| rise > now);
        let easing = self.bright.moving(now).then_some(now + BACKLIGHT_STEP_MS);
        let held = match self.drag {
            Drag::Press { action: Some(Action::OpenEntry(_)), at, .. } => Some(at + LONG_PRESS_MS),
            Drag::Press { action: None, at, .. } if self.screen() == Screen::Editor => Some(at + LONG_PRESS_MS),
            Drag::Handle { at, off, next } if self.handle_past(off, at).is_some() => Some(next),
            _ => None,
        };
        let repeat = match self.button {
            Some((_, Press::Volume { next, .. })) => Some(next),
            Some((_, Press::Power { spot: Spot { stop: Stop::Hit(Action::OpenEntry(_)), .. }, at, .. })) => Some(at + LONG_PRESS_MS),
            _ => None,
        };
        let blink = self.blink_at(now).filter(|_| self.display_on).map(|(_, next)| next);
        // The power key waits for volume down as long as any key does, and
        // only then waits on for the power menu; a volume key alone waits
        // out its pairing and does what it does.
        if self.lock_slide.is_some() || self.control_slide.is_some() || self.power_menu_moving(now) {
            return Some(0);
        }
        let chord = self.chord.map(|(key, at)| {
            let pair = at + CHORD_MS;
            if key == Key::Power && !self.keys && now >= pair { at + POWER_MENU_MS } else { pair }
        });
        let sidebar = self.split.as_ref().filter(|_| self.split_active()).and_then(|sp| sp.has_deadline(now));
        [
            self.toast.as_ref().map(|t| t.1),
            self.volume_hud_until,
            easing,
            self.idle_due(),
            held,
            repeat,
            blink,
            darkens,
            chord,
            sidebar,
            self.lock_deadline(),
        ]
            .into_iter()
            .flatten()
            .min()
    }

    /// Whether a text field's cursor shows at `now`, and when it next turns;
    /// `None` while no cursor is up.
    fn blink_at(&self, now: u64) -> Option<(bool, u64)> {
        let (_, _, since) = self.blink?;
        let n = now.saturating_sub(since) / BLINK_MS;
        Some((n.is_multiple_of(2), since + (n + 1) * BLINK_MS))
    }

    /// When sitting idle next changes the lit panel: when it dims, or once
    /// it is dimming, when it goes off.
    fn idle_due(&self) -> Option<u64> {
        let (active, after) = (self.active?, SCREEN_OFF[self.state.screen_off]?);
        if !self.display_on {
            return None;
        }
        Some(if self.bright.on { active + after - dim_span(after) } else { active + after })
    }

    /// Where the tile under the point goes when it is held: its own page
    /// and whether that page opens the default-data chooser over it. The
    /// mobile-data tile opens the chooser directly; holding it is how the
    /// data SIM is switched, while a tap toggles data and leaves the
    /// baseband alone.
    fn tile_page_at(&self, x: f32, y: f32) -> Option<(Screen, bool)> {
        let frame = self.frame.as_ref()?;
        let hit = frame.hits.iter().find(|hit| hit.rect.contains(x, y))?;
        match hit.action {
            Action::Open(screen) => Some((screen, false)),
            Action::Toggle(Switch::Wlan) => Some((Screen::Wlan, false)),
            Action::Toggle(Switch::Bluetooth) => Some((Screen::Bluetooth, false)),
            Action::Toggle(Switch::FileTransfer) => Some((Screen::Serve, false)),
            Action::CellularDataSwitch => Some((Screen::Cellular, true)),
            Action::Sleep => Some((Screen::ScreenOff, false)),
            _ => None,
        }
    }

    /// Let time pass: the panel dims and goes off once left alone long
    /// enough, a gliding page moves on, a page past its end springs back,
    /// the bar and its title follow the scroll, and a message past its
    /// deadline goes away.
    pub fn tick(&mut self, now: u64) -> Vec<Effect> {
        self.tick_with_fonts(now, None)
    }

    /// Like [`App::tick`], with the fonts the overlay needs so a moving
    /// recent-page stack can redraw itself without leaving the page frame.
    pub fn tick_with(&mut self, now: u64, f: &Fonts) -> Vec<Effect> {
        self.tick_with_fonts(now, Some(f))
    }

    fn tick_with_fonts(&mut self, now: u64, f: Option<&Fonts>) -> Vec<Effect> {
        let mut fx = Vec::new();
        if let Some(slide) = self.recents_slide {
            if !self.state.recents_open {
                self.recents_slide = None;
            } else {
                let along = ((now.saturating_sub(slide.at)) as f32 / RECENTS_SLIDE_MS as f32).clamp(0.0, 1.0);
                let eased = 1.0 - (1.0 - along).powi(3);
                self.state.recents_pos = slide.from + (slide.to - slide.from) * eased;
                if along >= 1.0 {
                    self.state.recents_pos = slide.to;
                    self.state.recents_focus = slide.to.round().max(0.0) as usize;
                    self.recents_slide = None;
                }
                if let Some(f) = f {
                    self.refresh_recents_overlay(f);
                } else {
                    self.refresh();
                }
            }
        }
        if let Some((at, x, y)) = self.tile_hold
            && now >= at + 550
            && self.screen() == Screen::Control
        {
            self.tile_hold = None;
            self.tile_held = true;
            self.dirty = true;
            // Held, a tile opens the page it stands for; one with no page
            // of its own stays as it is. The mobile-data tile also opens
            // the SIM chooser over that page.
            if let Some((page, choosing)) = self.tile_page_at(x, y) {
                fx.push(Effect::Haptic);
                fx.extend(self.act(Action::Open(page), now));
                if choosing {
                    fx.extend(self.act(Action::CellularChooseData, now));
                }
            }
        }
        if self.lock_tick(now) {
            self.dirty = true;
        }
        if self.control_tick(now) {
            self.dirty = true;
        }
        // The power key held on opens the power menu; a volume key waiting
        // for its partner, left alone, does what it does alone. A power key
        // let go before then turns the panel off, as a short press does.
        if let Some((key, at)) = self.chord {
            if key == Key::Power {
                if !self.keys && now >= at + POWER_MENU_MS {
                    self.chord = None;
                    fx.extend(self.show_power_menu(now));
                } else if self.keys && now >= at + CHORD_MS {
                    fx.extend(self.let_chord_go(now));
                }
            } else if now >= at + CHORD_MS {
                fx.extend(self.let_chord_go(now));
            }
        }
        // An entry of the file manager held long enough, under a finger or
        // the power key, opens what can be done with it, a folder as much as
        // a file, with a tap of the motor.
        if let Drag::Press { action: Some(Action::OpenEntry(i)), at, .. } = self.drag
            && now >= at + LONG_PRESS_MS
        {
            self.drag = Drag::Held;
            fx.extend(self.held_entry(i));
        }
        // The editor's text held long enough has the word under the finger
        // selected, with a tap of the motor.
        if let Drag::Press { action: None, x, y, at, .. } = self.drag
            && self.screen() == Screen::Editor
            && now >= at + LONG_PRESS_MS
        {
            self.drag = Drag::Held;
            fx.extend(self.held_text(x, y));
        }
        // A handle of the selection held past the card's first or last row
        // scrolls the text under it, a row at a time.
        if let Drag::Handle { off, at, next } = self.drag
            && now >= next
            && let Some(rows) = self.handle_past(off, at)
        {
            self.drag = Drag::Handle { off, at, next: now + HANDLE_SCROLL_MS };
            self.pull_handle(rows, off, at);
        }
        if let Some((key, Press::Power { spot: Spot { stop: Stop::Hit(Action::OpenEntry(i)), .. }, at, .. })) = self.button
            && now >= at + LONG_PRESS_MS
        {
            self.button = Some((key, Press::Spent));
            fx.extend(self.held_entry(i));
        }
        let active = *self.active.get_or_insert(now);
        if let (true, Some(after)) = (self.display_on, SCREEN_OFF[self.state.screen_off]) {
            let idle = now.saturating_sub(active);
            if idle >= after {
                fx.extend(self.sleep(now));
            } else if idle >= after - dim_span(after) {
                self.bright.set(false, now);
            }
        }
        // The charging screen goes once it has shown long enough: on a
        // panel lit for it, with the panel, else for the page.
        if self.display_on && self.charging.as_ref().is_some_and(|c| c.shown.on && now >= c.since + CHARGE_MS) {
            let c = self.charging.as_mut().expect("the charging screen shows");
            if c.dark_after {
                fx.extend(self.sleep(now));
            } else {
                c.shown.set(false, now);
            }
        }
        if self.charging.as_ref().is_some_and(|c| !c.shown.on && !c.shown.moving(now)) {
            self.end_charging();
        }
        // Once the content is dark, the panel is off, and what showed goes
        // with it.
        if !self.display_on && self.darkening.is_some() && self.curtain.level(now) <= 0.0 {
            self.darkening = None;
            self.end_charging();
        }
        if self.curtain.moving(now) || self.charging.is_some() {
            self.dirty = true;
        }
        if self.toast.as_ref().is_some_and(|m| now >= m.1) {
            self.toast = None;
            self.dirty = true;
        }
        if self.volume_hud_until.is_some_and(|until| now >= until) {
            self.volume_hud_until = None;
            self.dirty = true;
        }
        self.tick_lock(now);
        if self.blink_at(now).is_some_and(|(on, _)| on != self.caret_shown) || self.morph.is_some() || self.turn.is_some() || self.shrink.is_some() {
            self.dirty = true;
        }
        if let Some(p) = self.row_press {
            if p.gone(now) {
                self.row_press = None;
                self.row_art = None;
                self.dirty = true;
            } else if p.changing(now) {
                self.dirty = true;
            }
        }
        let max = self.max_scroll();
        let mut s = self.top().1;
        if scroll::tick(&mut s, &mut self.fling, &mut self.bounce, &mut self.seek, self.frame.as_ref(), max, now) {
            self.top_mut().1 = s;
            self.dirty = true;
        }
        if let Some((glide, pitch, scrolled)) = self.glide {
            let (y, done) = glide.at(now);
            let rows = (y / pitch).trunc() as isize;
            if rows != scrolled {
                self.scroll_rows(rows - scrolled);
            }
            self.glide = if done { None } else { Some((glide, pitch, rows)) };
        }
        // The power key held on a swipe-to-confirm control slides its knob.
        if let Some((_, Press::Slide { which, track, at })) = self.button {
            let along = (now.saturating_sub(at) as f32 / SLIDE_MS as f32).min(1.0);
            if along != self.state.confirm {
                self.state.confirm = along;
                self.knob = Some((which, track));
                self.dirty = true;
            }
        }
        // A volume key held moves the light on and on, once the page it
        // last moved on has been drawn.
        if let Some((key, Press::Volume { down, next })) = self.button
            && now >= next
            && self.pane_frame(self.focus_pane()).is_some()
        {
            self.button = Some((key, Press::Volume { down, next: now + REPEAT_MS }));
            fx.extend(self.volume(down, now));
        }
        if let Some((_, _, s)) = self.cue {
            self.dirty = true;
            if s.at(now).1 {
                self.cue = None;
            }
        }
        if self.frame.as_ref().is_some_and(|frame| frame.hero.is_some()) {
            let look = self.theme().hero.glow;
            match &mut self.glow {
                Some(g) if std::ptr::eq(g.look(), look) => g.advance(now),
                _ => self.glow = Some(GlowClock::new(look, now)),
            }
            if self.glowing() {
                self.dirty = true;
            }
        }
        self.follow_scroll(now);
        if self.split_active() {
            self.tick_sidebar(now);
        }
        fx.extend(self.media_tick(now));
        fx
    }

    /// Whether the About page's field is on screen, moving.
    fn glowing(&self) -> bool {
        self.glow.is_some() && self.display_on && self.top().1 < self.theme().m.dp(ABOUT_FIELD_DP)
    }

    /// Whether the bar's title and the bar belong over the rendered page
    /// where it is scrolled: the title once the large one has faded, the bar
    /// once the content slides under it. On the About page both come once
    /// the version has faded out.
    fn bar_wanted(&self) -> Option<(bool, bool)> {
        let t = self.theme();
        scroll::bar_wanted(self.frame.as_ref(), self.top().1, &t)
    }

    /// Bring the bar and its title in or out as the page scrolls.
    fn follow_scroll(&mut self, now: u64) {
        let Some((title, bar)) = self.bar_wanted() else { return };
        self.title.set(title, now);
        self.bar.set(bar, now);
        if self.title.moving(now) || self.bar.moving(now) {
            self.dirty = true;
        }
    }

    /// How far past its end the page shows at `now`: negative past the
    /// top, positive past the bottom.
    fn overscroll(&self, now: u64) -> f32 {
        scroll::overscroll(self.pull, self.bounce, self.page_h(), now)
    }

    /// Something laid over the page changed (the clock): compose again.
    pub fn redraw(&mut self) {
        self.dirty = true;
    }

    /// The settings the pages show, as they are kept between starts.
    pub fn settings(&self) -> Settings {
        Settings::of(&self.state)
    }

    /// Take the settings `kept` from the starts before, and speak the
    /// language chosen then, or else the one the system `named`, or else
    /// the one the pages last spoke.
    pub fn take_settings(&mut self, kept: Option<&Settings>, named: Option<Lang>) {
        if let Some(kept) = kept {
            kept.apply(&mut self.state);
        }
        if !self.state.language_chosen
            && let Some(lang) = named.or(kept.and_then(Settings::spoken))
        {
            self.state.lang = lang;
        }
        self.refresh();
    }

    /// The recent-page stack moved under a finger or its slide: redraw only
    /// the stack over the page frame already drawn. The page underneath and
    /// its cached previews stay as they were.
    pub(super) fn refresh_recents_overlay(&mut self, f: &Fonts) {
        if self.state.recents_open {
            let t = self.full_theme();
            let l = self.state.lang;
            if let Some(frame) = self.frame.as_mut() {
                frame.menu = Some(crate::pages::recents_menu(&t, f, &self.state, l));
            }
        }
        self.dirty = true;
    }

    /// The page's readings changed (battery, storage): render it again.
    pub fn refresh(&mut self) {
        self.state.recents_cards.clear();
        self.frame = None;
        self.stale.clear();
        self.spots = None;
        self.knob = None;
        self.row_art = None;
        self.shown = None;
        self.layer = None;
        self.spare.extend(self.drawn.drain(..).map(|(_, c)| c));
        if let Some(sp) = &mut self.split {
            sp.invalidate_frame();
        }
        self.dirty = true;
    }

    /// What the page shows changed only in rows `first..end`: draw those
    /// again, and the rest stays as drawn.
    fn refresh_rows(&mut self, first: u32, end: u32) {
        if self.frame.is_none() {
            return;
        }
        self.stale.push((first, end));
        self.spots = None;
        self.shown = None;
        self.layer = None;
        self.dirty = true;
    }
}
