//! What the pages show and the user changes, all in one place.

use super::*;

/// Something the recovery started without, as it could not be opened or
/// read: the pages come up all the same, and the home page tells of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    /// The vibration motor.
    Vibration,
    /// The panel's backlight, so its brightness stays as it is.
    Brightness,
    /// The settings kept from the starts before.
    Settings,
    /// The phone's details, but for what its configuration tells.
    Details,
}

/// What the search field is looking through: the whole of what the phone
/// offers, or the applications.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchScope {
    Features,
    Apps,
    /// The folder the file manager shows, by its entries' names.
    Files,
}

/// One of the modules LSPosed loads: the package it is installed from, what
/// its own APK calls itself where that could be read, and whether the next
/// start loads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LspModule {
    pub package: String,
    pub label: Option<String>,
    pub enabled: bool,
}

/// One notification the recovery has said, with how many times the same
/// words have come since it first did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    pub count: u32,
}

impl Notice {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), count: 1 }
    }
}

/// A Bluetooth device the pairing page lists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BluetoothDevice {
    pub name: String,
    pub address: String,
    pub paired: bool,
    pub trusted: bool,
    pub connected: bool,
}

/// A page left through the bottom-edge gesture, with the last picture it
/// drew so the background task cards can show it.
#[derive(Clone, Debug, PartialEq)]
pub struct RecentPage {
    pub screen: Screen,
    pub title: String,
    pub preview: Vec<u8>,
    pub preview_w: u32,
    pub preview_h: u32,
}

/// The preview a recent page keeps, in RGBA, and how many pages the task
/// cards hold.
pub const RECENT_PREVIEW_W: u32 = 600;
pub const RECENT_PREVIEW_H: u32 = 1320;
pub const RECENTS_MAX: usize = 16;

/// The recent-page cards drawn by the last frame. A card is expensive to fit
/// from its preview; while a drag or the slide moves the stack, only the
/// cards whose places change need to be drawn again, so their completed
/// images stay here until the page itself has to be drawn again.
#[derive(Default)]
pub struct RecentsCards {
    cards: std::cell::RefCell<Vec<(usize, crate::canvas::Canvas)>>,
    shadow: std::cell::RefCell<Option<RecentsShadow>>,
}

/// The card shadow, already shaded, in the four strips around a card of
/// one size. A Gaussian shadow around a 65% screen card is costly to work
/// out again for every moving card; the strips are made once and laid over
/// the background while the stack moves.
pub struct RecentsShadow {
    pub(crate) key: (u32, u32, u32, u32),
    pub(crate) pad: u32,
    pub(crate) top: crate::canvas::Canvas,
    pub(crate) bottom: crate::canvas::Canvas,
    pub(crate) left: crate::canvas::Canvas,
    pub(crate) right: crate::canvas::Canvas,
}

impl RecentsCards {
    pub(crate) fn borrow_mut(&self) -> std::cell::RefMut<'_, Vec<(usize, crate::canvas::Canvas)>> {
        self.cards.borrow_mut()
    }

    pub(crate) fn shadow(&self) -> std::cell::RefMut<'_, Option<RecentsShadow>> {
        self.shadow.borrow_mut()
    }

    pub(crate) fn clear(&self) {
        self.cards.borrow_mut().clear();
        self.shadow.borrow_mut().take();
    }
}

impl Clone for RecentsCards {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for RecentsCards {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RecentsCards")
    }
}

impl PartialEq for RecentsCards {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

/// Choices the pages show and the user changes, and where installing
/// stands.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// The language the pages speak.
    pub lang: Lang,
    /// The control center's tiles, by their names, in the order they are
    /// shown in: the ones chosen there, and only those.
    pub tiles: Vec<String>,
    /// The colour given to a tile, as `id:place` in the palette, where one
    /// was given.
    pub tile_colors: Vec<String>,
    /// What the recovery has said since it started, newest first, for the
    /// control center's notifications; repeated words are one entry with
    /// their count.
    pub notices: Vec<Notice>,
    /// The notification whose delete button is open, if one is.
    pub notice_open: Option<usize>,
    /// How far the notification list is scrolled down.
    pub notice_scroll: f32,
    /// The folder the lock screen's wallpaper pictures are read from, and
    /// the picture chosen from it; none is the installed system's.
    pub wallpaper_dir: String,
    pub wallpaper_file: Option<String>,
    /// The pictures found in that folder, as full paths, and what the page
    /// says where there are none.
    pub wallpaper_files: Vec<String>,
    pub wallpaper_note: Option<String>,
    /// Which page of the pictures the wallpaper page shows.
    pub wallpaper_page: usize,
    /// How the chosen wallpaper is shown: dimmed from 0 to 1, zoomed from
    /// 1 to 4, and which part of it, 0.5 centred.
    pub wallpaper_dim: f32,
    pub wallpaper_zoom: f32,
    pub wallpaper_pan_x: f32,
    pub wallpaper_pan_y: f32,
    /// The accent colour chosen, as red, green and blue; none is the
    /// theme's own.
    pub accent: Option<(u8, u8, u8)>,
    /// The theme chosen by hand.
    pub theme: crate::theme::ThemeKind,
    /// Follow the installed system's dark mode.
    pub follow_system_theme: bool,
    /// Dawn through the day and Obsidian at night, by the clock's zone.
    pub night_theme: bool,
    /// The look of the lock screen: clock, date, owner and the always-on clock.
    pub lock_skin: crate::lock::LockSkin,
    /// The lock-screen editor's tab, for this run only.
    pub lock_tab: usize,
    /// The AERA screen lock, separate from Android's own, when one is set.
    pub lock_credential: Option<crate::lock::LockCredential>,
    /// The credential page's current question, for this run only.
    pub lock_ask: Option<crate::lock::LockAsk>,
    /// The fingerprint sensor as the runtime last reported it, for this
    /// run only.
    pub fingerprint: crate::lock::Fingerprint,
    /// How far the lock's slider or hold gesture has travelled, for this
    /// run only.
    pub lock_progress: f32,
    /// Failed AERA credential checks and when the next one may be tried,
    /// for this run only.
    pub lock_failures: u32,
    pub lock_retry_at: u64,
    /// Wallpaper behind the home page: 0 none, 1 ridge, 2 orbit, 3 dots.
    pub wallpaper: u8,
    /// The installed system's dark mode, once the data partition is open
    /// and the setting was read; none until then.
    pub system_dark: Option<bool>,
    /// The wireless file transfer's service, and the folder it offers.
    pub serve: Serving,
    pub serve_dir: String,
    /// How the file manager orders its list, and which way.
    pub file_sort: FileSort,
    pub file_sort_set: bool,
    pub file_desc: bool,
    pub file_dirs_first: bool,
    /// Whether the file manager is picking several entries, and which.
    pub file_multi: bool,
    pub file_selected: Vec<String>,
    /// Whether the delete of the picked entries waits for a second tap.
    pub file_delete_armed: bool,
    /// Whether the file manager is picking the folder the transfer offers.
    pub serve_picking: bool,
    /// Whether the file manager is picking the folder the wallpaper is read from.
    pub wallpaper_picking: bool,
    /// Whether a page's text field is being typed in, which is when its
    /// keyboard shows: the wallpaper folder, the transfer folder, the
    /// download address, an application or module search, a home title.
    pub typing: bool,
    /// The next letter's place in the field, in characters.
    pub caret: usize,
    /// What the factory reset page has chosen to leave of internal
    /// storage; nothing is chosen until the user chooses.
    pub reset_keep: Option<Keep>,
    /// The backup whose name and note are being typed, where one is.
    pub naming: Option<Naming>,
    /// The folder of the backup it names.
    pub naming_folder: Option<String>,
    /// The download page's address and how the download stands.
    pub fetch: Fetch,
    pub fetch_url: String,
    /// The applications the data partition holds, and the system's, as the
    /// pages last read them; the one whose own page is open, and whether
    /// its removal is armed.
    pub data_apps: Option<Result<Vec<AppRow>, String>>,
    pub system_apps: Option<Result<Vec<AppRow>, String>>,
    pub app_open: Option<AppRow>,
    pub app_armed: bool,
    /// The screen of the user's and the system's applications each page
    /// shows.
    pub app_page: usize,
    pub sys_page: usize,
    /// What the search field is looking through.
    pub search_scope: SearchScope,
    /// The folder a file search reads: the file manager's folder, or a
    /// chooser's folder while that chooser's Search button opened it.
    pub search_folder: Option<Folder>,
    /// The chooser a file search was opened from, so a result is chosen
    /// through that chooser instead of the file manager.
    pub search_pick: Option<Screen>,
    /// The search typed on the module page.
    pub modules_search: String,
    /// The folder the file manager was in before the OTG page borrowed it,
    /// to go back to.
    pub files_before_usb: Option<String>,
    /// The folder of internal storage a kernel module to write is chosen in.
    pub ko_storage: Folder,
    /// The folder of the USB drive a kernel module to write is chosen in.
    pub ko_drive: Folder,
    /// The images kept of the partitions, the one chosen, and the one being
    /// written back.
    pub image_copies: Option<Result<Vec<ImageCopy>, String>>,
    pub image_pick: Option<usize>,
    pub image_restore: Option<PartExport>,
    /// The home group whose pop-up is open.
    pub home_group: Option<HomeGroupId>,
    /// Pages left through the bottom-edge home gesture, newest first.
    pub recents: Vec<RecentPage>,
    /// The recent-page cards are open over the home page.
    pub recents_open: bool,
    /// The cards were opened by swiping up from a page, so closing them
    /// returns to that page rather than to the pop-up under it.
    pub recents_from_page: bool,
    /// The page in front is a background task: it was opened from the home
    /// pop-up or reopened from the task cards. Leaving it puts it back into
    /// the cards and keeps it running instead of closing it.
    pub keep_on_back: bool,
    /// Which card of the stack is in front; 0 is the newest.
    pub recents_focus: usize,
    /// Where the stack is between cards while a finger or the slide is
    /// moving it; equal to `recents_focus` when it is at rest.
    pub recents_pos: f32,
    /// Fitted card images for the cards the last frame drew.
    pub(crate) recents_cards: RecentsCards,
    /// The language was chosen on the language page, now or at an earlier
    /// start, where otherwise it is the one the system names.
    pub language_chosen: bool,
    pub dark: bool,
    pub brightness: f32,
    /// How long the screen stays on with nothing touched, by its place in
    /// [`SCREEN_OFF`].
    pub screen_off: usize,
    /// The clock and the times on the pages keep the time zone the
    /// installed system is set to, where that is known.
    pub follow_system_zone: bool,
    /// The time zone chosen on its pages, by its place in [`TIME_ZONES`],
    /// which the clock keeps while the system's is not followed or not
    /// known.
    pub time_zone: usize,
    /// The time zone the installed system is set to, as far as it is
    /// known: read from the data partition once it opens, and until then
    /// the one read at an earlier start, or the one the system is built to
    /// start in.
    pub system_zone: Option<SystemZone>,
    /// The time, in Unix seconds and to the minute, at which the time zone
    /// pages tell how far each zone is from UTC.
    pub now: i64,
    /// The frame's own clock, for what moves between frames.
    pub anim: u64,
    pub vibrate: bool,
    /// Two taps on the dark panel light it again.
    pub double_tap: bool,
    /// Keep the lock screen's password for the starts that follow.
    pub remember_password: bool,
    /// The experimental cellular baseband, and how starting it went.
    pub cellular: Cellular,
    /// How long the last baseband start took, from the data partition being
    /// open to the direct QMI helper reporting its data or signal ready.
    pub cellular_startup_ms: Option<u64>,
    /// How long the same start took from the worker's first instruction,
    /// including any wait for the data partition to open.
    pub cellular_worker_ms: Option<u64>,
    /// The direct QMI helper's latest mobile-data status.
    pub cellular_link: CellularLink,
    /// How fast cellular data is moving, sampled from the rmnet interfaces.
    pub cellular_traffic: Traffic,
    /// Which SIM is the default-data SIM. Exactly one entry is true, even
    /// while mobile data is off, so choosing a SIM and turning data on/off
    /// stay independent.
    pub cellular_data: [bool; 2],
    /// Whether each SIM card is enabled.  This is the per-slot enable the
    /// stock SIM settings page shows, separate from mobile data and from the
    /// baseband master switch.
    pub sim_enabled: [bool; 2],
    /// Whether mobile data is on, independently of the SIM-card enable.
    pub cellular_data_on: bool,
    /// A data-SIM switch or data on/off is in progress; the default-data row
    /// says "Switching…" while it is.
    pub cellular_data_switching: bool,
    /// The default-data SIM chooser is open over the mobile-data page.
    pub cellular_choosing: bool,
    /// Whether the WLAN was on at the last start, and is turned on again.
    pub wlan_on: bool,
    /// The experimental Bluetooth controller is on, and the request under
    /// way while the switch waits for the answer.
    pub bluetooth_on: bool,
    pub bluetooth_busy: bool,
    /// The torch LED is lit from the control center.
    pub torch: bool,
    /// The devices the pairing page last found, and how its scan and pair
    /// requests stand.
    pub bluetooth_devices: Vec<BluetoothDevice>,
    pub bluetooth_scanning: bool,
    pub bluetooth_pairing: bool,
    pub bluetooth_error: Option<String>,
    /// The battery a connected Bluetooth audio device reports, when BlueZ
    /// has one to give.
    pub bluetooth_battery: Option<u8>,
    /// The devices BlueZ reports as connected, with their current names.
    pub bluetooth_connected: Vec<BluetoothDevice>,
    /// The device whose page is open.
    pub bluetooth_selected: Option<String>,
    /// A connect, disconnect, forget or rename request under way.
    pub bluetooth_acting: bool,
    /// The prompt the BlueZ pairing agent raised, and the device being paired.
    pub bluetooth_prompt: Option<BluetoothPrompt>,
    pub bluetooth_prompt_name: String,
    /// Whether a connected Bluetooth device offers audio, its current
    /// volume (0..1) when BlueALSA reports one, and whether it is muted.
    pub bluetooth_audio: bool,
    pub bluetooth_volume: Option<f32>,
    pub bluetooth_muted: bool,
    /// The remote AVRCP player's playback state, when BlueZ exposes one.
    pub bluetooth_media: Option<String>,
    /// The audio device connected last, to reconnect after a start.
    pub bluetooth_last: Option<String>,
    /// Whether the WLAN joins the saved networks it finds in reach.
    pub wlan_auto: bool,
    /// Whether the passwords typed for networks are kept.
    pub wlan_remember: bool,
    /// Whether the address given by hand is taken instead of DHCP's.
    pub static_on: bool,
    /// The address given by hand, as its page holds it.
    pub static_ip: crate::settings::StaticV4,
    /// Which of the address page's four fields the keyboard types into.
    pub static_field: Field,
    /// How blurred the lock screen's backdrop is, from 0 to 1.
    pub lock_blur: f32,
    /// How opaque the cards are, from 0 to 1.
    pub card_opacity: f32,
    /// The pinyin typed but not yet taken as a word, as the field shows it.
    pub composing: String,
    /// The full pinyin engine: its buffer, candidate list and swipe state.
    pub pinyin: crate::pinyin::Pinyin,
    /// Whether the keyboard writes Chinese: the pinyin typed is offered as
    /// words, and the one chosen is written.
    pub chinese: bool,
    /// What the phone runs and the root providers' payloads offer, as the
    /// Root manager last read them, or why they could not be read.
    pub kernel_su: Option<Result<KernelSuStatus, String>>,
    /// The KMI chosen to write, by its place in the list.
    pub kernel_su_kmi: Option<usize>,
    /// A local `.ko` chosen instead of the built-in module, by its path.
    pub kernel_su_ko: Option<String>,
    /// Whether the online latest release is fetched for the next write.
    pub kernel_su_online: bool,
    /// A manager APK is being downloaded for the next Android boot.
    pub root_manager_fetching: bool,
    /// Which provider the Root manager patches with: 1 FinaSU, 2 SukiSU
    /// Ultra.  The installed manager chooses one of them when it is known.
    pub root_provider: usize,
    /// The slot the Root manager patches; none means the active one.
    pub root_slot: Option<skyward_vab::Slot>,
    /// Whether the Root manager's patch button waits for its second tap.
    pub root_patch_armed: bool,
    /// Writing KernelSU, or how it last ended.
    pub kernel_su_job: Option<KernelSuJob>,
    /// The browser's saved addresses, newest first.
    pub browser_bookmarks: Vec<String>,
    /// The browser's visited addresses, newest first.
    pub browser_history: Vec<String>,
    /// The browser's default page zoom, in percent of the mobile
    /// layout's own zoom (100 is the layout as designed).
    pub browser_zoom_percent: u32,
    /// Two fingers pinch-zoom the browser page.
    pub browser_pinch: bool,
    /// The browser asks sites for their desktop layout instead of the
    /// mobile one.
    pub browser_desktop: bool,
    /// The AERA browser: how far its runtime has come, the page it shows,
    /// and what it downloaded.
    pub browser: BrowserState,
    /// The AERA Media library and player.
    pub media: MediaState,
    /// The modules the phone's root manager keeps, read when the page
    /// opens, or why they could not be read.
    pub modules: Option<Result<Vec<ModuleRow>, String>>,
    /// The module whose page is open, by its place in the list.
    pub module_at: Option<usize>,
    /// The modules LSPosed loads, as its own configuration names them.
    pub lsp: Vec<LspModule>,
    /// Why they could not be read, or why the last one turned over was not.
    pub lsp_note: Option<String>,
    /// How strongly the motor taps, from 0 at the slider's left end to 1
    /// at its right.
    pub vibration: f32,
    /// A computer connected over USB is offered internal storage.
    pub file_transfer: bool,
    /// The charger's current limit is raised while the recovery runs.
    pub fast_charge: bool,
    /// A computer connected over USB gets a root shell over adb.
    pub adb: bool,
    pub reboot: usize,
    /// What the wipe page has chosen, by place in [`WIPES`].
    pub wipe: [bool; WIPES.len()],
    /// A factory reset that keeps files leaves the second system too.
    pub keep_systems: bool,
    /// The update that holds a factory reset back, where one does.
    pub reset_hold: Option<Hold>,
    /// A factory reset that keeps files stopped once files had gone, and
    /// is still to be gone on with.
    pub reset_unfinished: bool,
    /// What the recovery started without, in the order the home page tells
    /// of it.
    pub missing: Vec<Missing>,
    /// The phone has a cache partition, which the wipe page then offers.
    pub cache_partition: bool,
    /// How many folders of its own the phone keeps logs in on the data
    /// partition, which erasing the logs takes in.
    pub phone_logs: usize,
    pub pattern: Vec<usize>,
    /// How far the swipe-to-confirm knob is dragged, 0 to 1.
    pub confirm: f32,
    pub install: Install,
    /// Where the package being installed comes from.
    pub source: Source,
    /// The name of the file being installed, when it is one on the phone.
    pub package_name: Option<String>,
    /// What the install script last run showed, its latest lines.
    pub script_output: Vec<String>,
    /// A zip's install script runs only if the zip was signed with one of
    /// the phone's update keys.
    pub check_signature: bool,
    /// An update applied from the install page is merged there and then.
    pub merge_after: bool,
    /// The phone keeps its recovery in a partition of each slot, which the
    /// install page then offers to keep Skyward in.
    pub recovery_partitions: bool,
    /// Skyward goes back into the recovery partitions an install writes
    /// over.
    pub keep_recovery: bool,
    /// How Skyward went back into the recovery partitions the install
    /// wrote over, where it did.
    pub reflash: Option<Reflash>,
    /// The mount page's partitions, as the runtime last read them, or why
    /// it could not.
    pub mounts: Result<Vec<MountRow>, String>,
    pub mount_failure: Option<MountFailure>,
    /// Which of [`BACKUP_PARTS`] a backup takes.
    pub backup: [bool; 5],
    /// Where a backup goes.
    pub backup_to: Place,
    pub compress: bool,
    pub verify: bool,
    /// The backups found, newest first, those that cannot be read last.
    pub backups: Vec<BackupEntry>,
    /// The backup the restore page shows, as it was found, and which of its
    /// parts to restore.
    pub restore: Option<(BackupEntry, [bool; 5])>,
    /// Backing up or restoring under way, or how it last ended.
    pub backup_job: Option<BackupJob>,
    /// Which logs to export, in [`LOGS`](crate::app::LOGS)'s order.
    pub logs: [bool; 4],
    /// Which of the logs that are not always there the phone has now.
    pub log_sources: LogSources,
    /// What the phone measured of what wiping frees.
    pub sizes: Sizes,
    /// Wiping internal storage leaves the backups kept in it.
    pub keep_backups: bool,
    /// Where the logs go: 0 for the temporary folder, 1 for internal
    /// storage.
    pub logs_to: usize,
    /// What the phone's boot control holds of the slots, as the runtime
    /// last read it for the slot or reboot page, or why it could not.
    pub boot_slots: Option<Result<BootSlots, String>>,
    /// The slot picked on the slot page to start next; with none picked,
    /// the page shows the one the boot control starts next.
    pub next_slot: Option<Slot>,
    /// The phone has what a second system needs: boot and init_boot
    /// partitions in both slots, which a switch writes, and recovery
    /// partitions apart from them, which keep Skyward through it.
    pub dual_boot: bool,
    /// The systems, as the runtime last read them, or why it could not;
    /// none until it has.
    pub systems: Option<Result<Overview, String>>,
    /// The system picked on the systems page to start next; with none
    /// picked, the page shows the one that starts.
    pub system_pick: Option<Who>,
    /// Work on the systems under way.
    pub systems_work: Option<SystemsWork>,
    /// Why the second system's start stopped, as its first program told
    /// it, which the systems page shows.
    pub system_notice: Option<String>,
    /// Where the data partition stands, and what is typed at the screen
    /// lock its users' own files wait on.
    pub data: Data,
    pub code: String,
    /// How the phone's secure hardware turned down the last try at that
    /// screen lock, until another is begun or the wait it asks for is
    /// over.
    pub turned_down: Option<TurnedDown>,
    /// What is typed in the search field.
    pub search: String,
    /// The on-screen keyboard's layer.
    pub layer: Layer,
    /// The key of the on-screen keyboard, or the choice of a list open over
    /// the page, a finger holds down.
    pub held: Option<Action>,
    /// The folder the file manager shows.
    pub files: Folder,
    /// The folder of internal storage a file to install is chosen in, its
    /// path from the top of the storage.
    pub storage: Folder,
    /// The USB drive plugged in, as the runtime last found it, and the
    /// folder of it a file to install is chosen in, its path from the top
    /// of the drive.
    pub usb_drive: Option<UsbDrive>,
    /// What the AVB page last read: none before its first read, and why
    /// where it could not be read.
    pub avb: Option<Result<skyward_install::commands::avbctl::State, String>>,
    /// A check the page was asked to change, with the state it was asked to
    /// change it in: the write refuses unless that is still what the slot
    /// holds.
    pub avb_pending: Option<(skyward_install::commands::avbctl::State, skyward_install::commands::avbctl::Check, bool)>,
    /// What the last write said, once it ended.
    pub avb_notice: Option<String>,
    /// A check was asked to be turned off and the page has said what that
    /// means: the second confirmation stands over the page.
    pub avb_confirming: bool,
    /// The copies of the slot's vbmeta image found in the places that can
    /// be read, as the runtime last looked for them; none until it has.
    pub vbmeta_copies: Option<Result<Vec<crate::app::VbmetaCopy>, String>>,
    /// The copy the page was asked to put back.
    pub vbmeta_pending: Option<crate::app::VbmetaCopy>,
    /// What the last save or write back of vbmeta said.
    pub vbmeta_notice: Option<String>,
    /// Turn both AVB checks off after a ROM is installed.
    pub disable_avb: bool,
    /// The partition copied out, while it is being copied and once it ends,
    /// and whether the page is asking which one to copy.
    pub partitions: Option<Result<Vec<crate::app::PartRow>, String>>,
    pub part_export: Option<crate::app::PartExport>,
    pub export_choosing: bool,
    pub drive: Folder,
    /// The entry the file page describes.
    pub file: Option<FileRow>,
    pub fastboot: Fastboot,
    pub erase: Erase,
    pub asked: Asked,
    /// The entry picked to copy or move, while a folder for it is looked
    /// for.
    pub clip: Option<Clip>,
    /// Whether the file manager's create or sort sheet is open.
    pub file_menu: Option<crate::app::FileMenu>,
    /// Whether the file manager lays its entries out as a grid.
    pub file_grid: bool,
    /// What is typed as an entry's new name, or as the name of a folder or
    /// a file to make.
    pub new_name: String,
    /// The text file the editor page shows, as typed so far.
    pub editor: Option<Editor>,
    /// The text last cut or copied in the editor, kept to put in again
    /// there or in another file.
    pub text_clip: Option<String>,
    /// Deleting the entry the file page shows, or the backup the restore
    /// page shows, was asked for; a swipe confirms it.
    pub asking_delete: bool,
    /// A copy or move waiting on what to do with the names taken where it
    /// goes, and those names.
    pub clash: Option<(Clip, String, Vec<String>)>,
    /// Work on files under way, or how it last ended.
    pub job: Option<FileJob>,
    /// Giving the data partition's files their SELinux labels under way, or
    /// how it last ended.
    pub relabel: Option<RelabelJob>,
    /// The filesystem page's partitions, as the runtime last read them, or
    /// why it could not; none until it has.
    pub filesystems: Option<Result<Vec<FsRow>, String>>,
    /// Which of them the page for one shows, and what it is to do to it:
    /// a repair, which leaves what it holds as it is, until another is
    /// chosen.
    pub fs_chosen: usize,
    pub fs_action: FsAction,
    /// Work on whole partitions under way, or how it last ended.
    pub part_work: Option<PartWork>,
    /// Where an update the system installed stands, as the runtime last
    /// read it.
    pub update: Standing,
    /// The WLAN, as the runtime last told it; none on a phone whose WLAN the
    /// recovery does not bring up.
    pub wlan: Option<Wlan>,
    /// The network the password page is for, and what is typed there.
    pub joining: Option<Network>,
    /// The network the details page is of, as it was found.
    pub details: Option<Network>,
    /// The network the page that adds one is adding.
    pub adding: Option<Adding>,
    /// The password typed on the password page or the page that adds a
    /// network, and whether it shows.
    pub password: String,
    pub show_password: bool,
    /// The phone maker's update server is known, and the update page asks
    /// it.
    pub update_server: bool,
    pub check: Check,
    pub have: Have,
    /// Downloading the newest system's full package, or how that last
    /// ended.
    pub download: Option<DownloadJob>,
    pub skyward_check: SkywardCheck,
    /// Updating Skyward, or how that last ended.
    pub skyward_job: Option<SkywardJob>,
    /// How fast data went over the network joined in the last second.
    pub traffic: Traffic,
}

impl Default for State {
    fn default() -> Self {
        State {
            lang: Lang::Hans,
            tiles: crate::pages::TILES.iter().take(15).map(|tile| tile.id.to_string()).collect(),
            tile_colors: Vec::new(),
            notices: Vec::new(),
            notice_open: None,
            notice_scroll: 0.0,
            wallpaper_dir: String::new(),
            wallpaper_file: None,
            wallpaper_files: Vec::new(),
            wallpaper_note: None,
            wallpaper_page: 0,
            wallpaper_dim: 0.35,
            wallpaper_zoom: 1.0,
            wallpaper_pan_x: 0.5,
            wallpaper_pan_y: 0.5,
            accent: None,
            theme: crate::theme::ThemeKind::Dawn,
            follow_system_theme: false,
            night_theme: false,
            lock_skin: crate::lock::LockSkin::default(),
            lock_tab: 0,
            lock_credential: None,
            lock_ask: None,
            fingerprint: crate::lock::Fingerprint::default(),
            lock_progress: 0.0,
            lock_failures: 0,
            lock_retry_at: 0,
            wallpaper: 0,
            system_dark: None,
            serve: Serving::Off,
            serve_dir: "/data/media/0".into(),
            file_sort: FileSort::Name,
            file_sort_set: false,
            file_desc: false,
            file_dirs_first: false,
            file_multi: false,
            file_selected: Vec::new(),
            file_delete_armed: false,
            serve_picking: false,
            wallpaper_picking: false,
            typing: false,
            caret: 0,
            reset_keep: None,
            naming: None,
            naming_folder: None,
            fetch: Fetch::Off,
            fetch_url: String::new(),
            data_apps: None,
            system_apps: None,
            app_open: None,
            app_armed: false,
            app_page: 0,
            sys_page: 0,
            search_scope: SearchScope::Features,
            search_folder: None,
            search_pick: None,
            modules_search: String::new(),
            files_before_usb: None,
            ko_storage: Folder::new(""),
            ko_drive: Folder::new(""),
            image_copies: None,
            image_pick: None,
            image_restore: None,
            home_group: None,
            recents: Vec::new(),
            recents_open: false,
            recents_from_page: false,
            keep_on_back: false,
            recents_focus: 0,
            recents_pos: 0.0,
            recents_cards: RecentsCards::default(),
            language_chosen: false,
            dark: false,
            brightness: SLIDER_START,
            // Two minutes.
            screen_off: 3,
            follow_system_zone: true,
            time_zone: listed(FIRST_ZONE).expect("the first zone is one listed"),
            system_zone: None,
            now: 0,
            anim: 0,
            vibrate: true,
            double_tap: true,
            remember_password: false,
            cellular: Cellular::Off,
            cellular_startup_ms: None,
            cellular_worker_ms: None,
            cellular_link: CellularLink::default(),
            cellular_data: [true, false],
            sim_enabled: [true, true],
            cellular_data_on: true,
            cellular_data_switching: false,
            cellular_choosing: false,
            wlan_on: false,
            bluetooth_on: false,
            bluetooth_busy: false,
            torch: false,
            bluetooth_devices: Vec::new(),
            bluetooth_scanning: false,
            bluetooth_pairing: false,
            bluetooth_error: None,
            bluetooth_battery: None,
            bluetooth_connected: Vec::new(),
            bluetooth_selected: None,
            bluetooth_acting: false,
            bluetooth_prompt: None,
            bluetooth_prompt_name: String::new(),
            bluetooth_audio: false,
            bluetooth_volume: None,
            bluetooth_muted: false,
            bluetooth_media: None,
            bluetooth_last: None,
            wlan_auto: true,
            wlan_remember: true,
            static_on: false,
            static_ip: crate::settings::StaticV4::default(),
            static_field: Field::Address,
            lock_blur: 0.0,
            composing: String::new(),
            pinyin: crate::pinyin::Pinyin::default(),
            chinese: false,
            card_opacity: 1.0,
            kernel_su: None,
            kernel_su_kmi: None,
            kernel_su_ko: None,
            kernel_su_online: true,
            root_manager_fetching: false,
            root_provider: 1,
            root_slot: None,
            root_patch_armed: false,
            kernel_su_job: None,
            browser_bookmarks: Vec::new(),
            browser_history: Vec::new(),
            browser_zoom_percent: 100,
            browser_pinch: true,
            browser_desktop: false,
            browser: BrowserState::default(),
            media: MediaState::default(),
            modules: None,
            module_at: None,
            lsp: Vec::new(),
            lsp_note: None,
            vibration: SLIDER_START,
            file_transfer: true,
            fast_charge: true,
            adb: true,
            reboot: 0,
            wipe: [false; WIPES.len()],
            keep_systems: true,
            reset_hold: None,
            reset_unfinished: false,
            missing: Vec::new(),
            cache_partition: false,
            phone_logs: 0,
            pattern: Vec::new(),
            confirm: 0.0,
            install: Install::Idle,
            source: Source::Computer,
            package_name: None,
            script_output: Vec::new(),
            check_signature: false,
            merge_after: true,
            recovery_partitions: false,
            keep_recovery: true,
            reflash: None,
            mounts: Ok(Vec::new()),
            mount_failure: None,
            backup: [true, true, false, false, true],
            backup_to: Place::Storage,
            compress: false,
            verify: true,
            backups: Vec::new(),
            restore: None,
            backup_job: None,
            logs: [true; 4],
            log_sources: LogSources::default(),
            sizes: Sizes::default(),
            keep_backups: true,
            logs_to: 0,
            boot_slots: None,
            next_slot: None,
            dual_boot: false,
            systems: None,
            system_pick: None,
            systems_work: None,
            system_notice: None,
            data: Data::Closed,
            code: String::new(),
            turned_down: None,
            search: String::new(),
            layer: Layer::Letters,
            held: None,
            files: Folder::new("/"),
            storage: Folder::new(""),
            usb_drive: None,
            avb: None,
            avb_pending: None,
            avb_notice: None,
            avb_confirming: false,
            vbmeta_copies: None,
            vbmeta_pending: None,
            vbmeta_notice: None,
            disable_avb: false,
            partitions: None,
            part_export: None,
            export_choosing: false,
            drive: Folder::new(""),
            file: None,
            fastboot: Fastboot { running: false, link: UsbLink::Unplugged },
            erase: Erase::default(),
            asked: Asked::default(),
            clip: None,
            file_menu: None,
            file_grid: false,
            new_name: String::new(),
            editor: None,
            text_clip: None,
            asking_delete: false,
            clash: None,
            job: None,
            relabel: None,
            filesystems: None,
            fs_chosen: 0,
            fs_action: FsAction::Repair,
            part_work: None,
            update: Standing::None,
            wlan: None,
            joining: None,
            details: None,
            adding: None,
            password: String::new(),
            show_password: false,
            update_server: false,
            check: Check::Idle,
            have: Have::Nothing,
            download: None,
            skyward_check: SkywardCheck::Idle,
            skyward_job: None,
            traffic: Traffic::default(),
            cellular_traffic: Traffic::default(),
        }
    }
}

impl State {
    /// The backups found in internal storage: how many, and the bytes
    /// those that read take.
    pub fn storage_backups(&self) -> (usize, u64) {
        let there = self.backups.iter().filter(|b| b.place == Place::Storage);
        there.fold((0, 0), |(n, bytes), b| (n + 1, bytes + b.held.as_ref().map_or(0, |h| h.size)))
    }

    /// Whether wiping internal storage leaves its backups: there are some,
    /// and the wipe page's switch keeps them.
    pub fn keeps_backups(&self) -> bool {
        self.keep_backups && self.storage_backups().0 > 0
    }

    /// The second system, where the phone holds one.
    pub fn second_system(&self) -> Option<&Other> {
        match &self.systems {
            Some(Ok(Overview { other: Some(other), .. })) => Some(other),
            _ => None,
        }
    }

    /// Whether a factory reset as the page has it set leaves the second
    /// system: there is one, files are kept, and the switch keeps it.
    pub fn keeps_systems(&self) -> bool {
        self.keep_systems && self.second_system().is_some() && matches!(self.reset_keep, Some(Keep::Storage | Keep::Backups))
    }

    /// Why the factory reset the page has set does not start yet, where
    /// anything stands in its way.
    pub fn reset_waits(&self) -> Option<ResetWaits> {
        match self.reset_keep {
            None => Some(ResetWaits::Choice),
            Some(_) if self.reset_hold.is_some() => Some(ResetWaits::Update),
            Some(Keep::Storage | Keep::Backups) if !self.data.storage_open() => Some(ResetWaits::Decrypt),
            Some(_) => None,
        }
    }

    /// The bytes wiping what the wipe page has chosen frees, as far as
    /// they are measured, and how many parts are chosen.
    pub fn wipe_chosen(&self) -> (usize, u64) {
        let chosen = WIPES.iter().zip(self.wipe).filter(|(_, on)| *on);
        chosen.fold((0, 0), |(n, bytes), (&w, _)| (n + 1, bytes + self.wipe_size(w).unwrap_or(0)))
    }

    /// The bytes wiping `w` frees, once measured: of internal storage, all
    /// but the backups that stay.
    pub fn wipe_size(&self, w: Wipe) -> Option<u64> {
        let bytes = self.sizes.of(w.part())?;
        Some(match w {
            Wipe::Media if self.keeps_backups() => bytes.saturating_sub(self.storage_backups().1),
            _ => bytes,
        })
    }

    /// The logs the page offers: the recovery's and the kernel's always,
    /// the others where the phone has them now.
    pub fn logs_offered(&self) -> Vec<Log> {
        let there = |log: &Log| match log {
            Log::Recovery | Log::Kernel => true,
            Log::System => self.log_sources.system,
            Log::LastStart => self.log_sources.kept > 0,
        };
        LOGS.into_iter().filter(there).collect()
    }

    /// The logs an export takes: those offered that are ticked.
    pub fn logs_chosen(&self) -> Vec<Log> {
        let ticked = |log: &Log| LOGS.iter().zip(self.logs).any(|(l, on)| l == log && on);
        self.logs_offered().into_iter().filter(ticked).collect()
    }

    /// The key of the on-screen keyboard a finger holds down.
    pub fn key_held(&self) -> Option<Cap> {
        match self.held {
            Some(Action::Type(cap)) => Some(cap),
            _ => None,
        }
    }

    /// The folder the list on page `screen` shows: the file manager's, or
    /// a place's to choose a file to install in.
    pub fn folder(&self, screen: Screen) -> &Folder {
        match screen {
            Screen::Files => &self.files,
            Screen::Choose(Place::Storage) => &self.storage,
            Screen::Choose(Place::UsbDrive) => &self.drive,
            Screen::ChooseKo(Place::Storage) => &self.ko_storage,
            Screen::ChooseKo(Place::UsbDrive) => &self.ko_drive,
            other => unreachable!("{other:?} lists no folder"),
        }
    }

    pub(super) fn folder_mut(&mut self, screen: Screen) -> &mut Folder {
        match screen {
            Screen::Files => &mut self.files,
            Screen::Choose(Place::Storage) => &mut self.storage,
            Screen::Choose(Place::UsbDrive) => &mut self.drive,
            Screen::ChooseKo(Place::Storage) => &mut self.ko_storage,
            Screen::ChooseKo(Place::UsbDrive) => &mut self.ko_drive,
            other => unreachable!("{other:?} lists no folder"),
        }
    }

    /// Whether the files of `place` can be read: internal storage once it
    /// is open, a USB drive once the runtime shows it.
    pub fn place_open(&self, place: Place) -> bool {
        match place {
            Place::Storage => self.data.storage_open(),
            Place::UsbDrive => self.usb_drive == Some(UsbDrive::Shown),
        }
    }

    /// Whether a network is joined and has given an address.
    pub fn online(&self) -> bool {
        matches!(&self.wlan, Some(Wlan { joined: Some(j), .. }) if matches!(j.stage, Joining::Connected(_)))
    }

    /// Whether Skyward's own update may use the network: joined to WLAN,
    /// or carrying data on the cellular link when WLAN is not joined.
    pub fn skyward_online(&self) -> bool {
        self.online() || (self.cellular_link.connected && self.cellular_link.data_on)
    }

    /// The newest system the update server told of.
    pub fn newest(&self) -> Option<&Release> {
        match &self.check {
            Check::Answered(Some(r)) => Some(r),
            _ => None,
        }
    }

    /// Whether the full package is being downloaded.
    pub fn downloading(&self) -> bool {
        self.download.as_ref().is_some_and(|d| d.outcome.is_none())
    }

    /// Skyward's newest release, as GitHub told of it.
    pub fn skyward_newest(&self) -> Option<&Newest> {
        match &self.skyward_check {
            SkywardCheck::Answered(n) => Some(n),
            _ => None,
        }
    }

    /// Whether Skyward is being updated.
    pub fn updating_skyward(&self) -> bool {
        self.skyward_job.as_ref().is_some_and(|j| j.outcome.is_none())
    }

    /// What the list open under the editor's round button offers, from
    /// the top: finding and replacing, going to a line, selecting all the
    /// text, and putting in what was cut or copied, once something was.
    pub fn editor_menu_items(&self) -> Vec<EditAct> {
        let paste = self.text_clip.is_some().then_some(EditAct::Paste);
        [EditAct::Find, EditAct::Goto, EditAct::SelectAll].into_iter().chain(paste).collect()
    }

    /// Whether the phone has the page `screen`: the WLAN page where the
    /// recovery brings the phone's WLAN up, and updating Skyward where the
    /// phone also keeps its recovery in a partition of each slot.
    pub fn offers(&self, screen: Screen) -> bool {
        match screen {
            Screen::Wlan => self.wlan.is_some(),
            Screen::SkywardUpdate => self.wlan.is_some() && self.recovery_partitions,
            Screen::Systems => self.dual_boot,
            _ => true,
        }
    }
}
