//! The browser page: the address it is on, what the engine draws there, and
//! how far the engine has come to drawing it.
//!
//! The engine itself runs in the runtime (`crates/skyward/src/browser.rs`)
//! and the page keeps only what it shows. [`WebTold`] is the one door the
//! runtime tells the page through, and [`WebOut`] the one it is asked
//! through, so the page can be worked in a test without a phone, a runtime
//! package or a GPU.

use super::*;

/// The page the browser starts on when nothing else has been asked for.
/// It is fuxi's default, the browser the engine's first build was made for.
pub const HOME: &str = "https://www.bing.com";

/// The engine's frame: this many pixels across and down, `B, G, R, A` a
/// pixel, as the engine writes it. The logical page is 360 by 700, a third
/// of each, so the frame is drawn shrunk into the room the page has.
pub const FRAME_WIDTH: u32 = 1080;
pub const FRAME_HEIGHT: u32 = 2100;
/// The engine's logical view: the page's own points, which touches are sent
/// in and which its frame is a third of.
pub const PAGE_WIDTH: i16 = 360;
pub const PAGE_HEIGHT: i16 = 700;
/// The one finger the page sends: the engine's touch ids are its own, and
/// a single finger is enough for a recovery.
pub const WEB_TOUCH: u8 = 0;

/// How far the browser has come: the runtime package on the phone, the
/// engine running from it, or what stopped either.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum WebStanding {
    /// Nobody has asked for the browser yet.
    #[default]
    Idle,
    /// The runtime package is on its way: `done` of `total` bytes, when the
    /// size is known.
    Fetching { done: u64, total: Option<u64> },
    /// The runtime package is whole, and is being unpacked and checked
    /// against the digest this build was made for.
    Unpacking,
    /// The runtime is in place and the engine is being started from it.
    Prepared,
    /// The engine is running, and the page it shows has come this far.
    Running { progress: u8 },
    /// The engine ran and was closed, or stopped by itself. The page shows
    /// why, when it said.
    Stopped(String),
    /// The runtime could not be fetched and unpacked, or the engine could
    /// not be started.
    Failed(String),
}

impl WebStanding {
    /// Whether the runtime is being fetched or unpacked.
    pub fn fetching(&self) -> bool {
        matches!(self, WebStanding::Fetching { .. } | WebStanding::Unpacking)
    }
}

/// Where the keys write while the browser's keyboard is up: nowhere, the
/// address bar, or the field the page put its own keys up for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WebFocus {
    #[default]
    None,
    Address,
    Page,
}

/// What the browser's menu or one of its saved lists has open over the
/// page. Only one can be open at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WebPanel {
    #[default]
    None,
    Menu,
    Bookmarks,
    History,
}

/// How many saved addresses one page of a browser list shows.
pub const WEB_LIST_ROWS: usize = 6;
/// How many bookmarks the browser keeps.
pub const WEB_BOOKMARKS_MAX: usize = 100;
/// How many addresses the browser remembers visiting.
pub const WEB_HISTORY_MAX: usize = 200;

/// The browser's share of the page's state.
#[derive(Clone, Debug, PartialEq)]
pub struct Web {
    /// What the address bar holds, and what the next load asks for.
    pub url: String,
    /// The address the engine last reported, which the bar shows unless the
    /// user is typing on it.
    pub uri: String,
    /// The address last loaded, or last asked for: a reload opens it when
    /// WebKit's own reload does nothing.
    pub loaded: String,
    /// The addresses behind and ahead of the one loaded. They keep the
    /// browser's back and forward buttons working after a load error has
    /// left the engine's own history empty.
    pub back: Vec<String>,
    pub forward: Vec<String>,
    /// How far the browser has come.
    pub stage: WebStanding,
    /// Whether the keys are up for the address bar.
    pub keyboard: bool,
    /// Why the keys are up: the engine's keyboard purpose, which a future
    /// build may use to draw a numeric or a password keyboard.
    pub purpose: u8,
    pub can_back: bool,
    pub can_forward: bool,
    /// What the engine last refused, shown beside the page.
    pub error: Option<String>,
    /// Whether the compact bar is over the page: it slides away when the
    /// page is touched, as the browser the engine was built for does.
    pub bar: bool,
    /// The engine's downloads, newest last: the browser this page copies
    /// lists them over the page, and what is still coming can be called off.
    pub downloads: Vec<WebDownload>,
    /// Where the keys write while they are up.
    pub focus: WebFocus,
    /// The address bar still holds the address it was given, so the first
    /// key typed takes it away rather than adding to it.
    pub fresh: bool,
    /// The list of the engine's downloads is open over the page.
    pub downloads_open: bool,
    /// What the browser's menu or one of its saved lists shows over the
    /// page, if anything.
    pub panel: WebPanel,
    /// Which page of a longer saved list is shown.
    pub panel_page: usize,
    /// The addresses saved, newest first.
    pub bookmarks: Vec<String>,
    /// The addresses visited, newest first.
    pub history: Vec<String>,
}

/// One of the engine's downloads, as the page lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebDownload {
    pub id: u32,
    pub name: String,
    /// How far it has come, 0 to 100.
    pub percent: u8,
    pub total_kib: u64,
    pub got_kib: u64,
    /// Still coming, so that it can be called off.
    pub running: bool,
}

impl Default for Web {
    fn default() -> Self {
        Web {
            url: HOME.to_string(),
            uri: HOME.to_string(),
            loaded: HOME.to_string(),
            back: Vec::new(),
            forward: Vec::new(),
            stage: WebStanding::Idle,
            keyboard: false,
            purpose: 0,
            can_back: false,
            can_forward: false,
            error: None,
            bar: true,
            downloads: Vec::new(),
            focus: WebFocus::None,
            fresh: false,
            downloads_open: false,
            panel: WebPanel::None,
            panel_page: 0,
            bookmarks: Vec::new(),
            history: Vec::new(),
        }
    }
}

/// One frame of the engine's screen, as it came in: `B, G, R, A` a pixel,
/// `FRAME_WIDTH` by `FRAME_HEIGHT` of them.
#[derive(Clone, Debug, PartialEq)]
pub struct WebFrame {
    /// Which frame it is, in the engine's count: a frame already drawn is
    /// never drawn again.
    pub sequence: u32,
    pub pixels: Vec<u8>,
}

/// What the runtime tells the page about the browser.
#[derive(Clone, Debug, PartialEq)]
pub enum WebTold {
    /// How far the runtime, and then the engine, has come.
    Stage(WebStanding),
    /// A new frame to draw.
    Frame(WebFrame),
    /// Where the page is and whether it can go back or forward.
    Status { progress: u8, can_back: bool, can_forward: bool, uri: String },
    /// The engine failed at something, in its own words.
    Error(String),
    /// The engine wants the keys shown, or taken away.
    Keyboard { show: bool, purpose: u8 },
    /// The engine ended, with the reason it gave if it gave one.
    Closed(Option<String>),
}

/// What the page asks the runtime to tell the engine. It is the page's own
/// name for the engine's outbound messages, so the UI crate needs no
/// dependency on the browser crate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WebOut {
    /// Load `url`, a full address.
    Open(String),
    Back,
    Forward,
    Reload,
    Stop,
    /// A finger went down on the engine's picture, at `x`, `y` of its 360
    /// by 700 logical page.
    TouchDown { x: i16, y: i16, id: u8 },
    /// The finger moved there.
    TouchMove { x: i16, y: i16, id: u8 },
    /// The finger came up there.
    TouchUp { x: i16, y: i16, id: u8 },
    /// Call off the download of this id.
    CancelDownload(u32),
    /// A key of the screen's own keyboard, to the field the page put its
    /// keys up for: a letter, or what `\\r`, `\\x08` and the space are.
    Key(char),
    /// Close the engine, and let the runtime keep what it was showing.
    Close,
}

impl App {
    /// What the runtime told the page.
    pub fn web_told(&mut self, told: WebTold) {
        match told {
            WebTold::Stage(stage) => self.web_stage(stage),
            WebTold::Frame(frame) => self.web_frame(frame),
            WebTold::Status { progress, can_back, can_forward, uri } => {
                self.web_status(progress, can_back, can_forward, uri)
            }
            WebTold::Error(why) => self.web_error(why),
            WebTold::Keyboard { show, purpose } => self.web_keyboard(show, purpose),
            WebTold::Closed(reason) => self.web_closed(reason),
        }
    }

    /// How far the runtime, and then the engine, has come.
    pub fn web_stage(&mut self, stage: WebStanding) {
        self.state.web.stage = stage;
        self.refresh();
    }

    /// The runtime is in place: the engine is being started from it.
    pub fn web_preparing(&mut self) {
        self.state.web.stage = WebStanding::Prepared;
        self.refresh();
    }

    /// The engine is running, with nothing loaded yet.
    pub fn web_ready(&mut self) {
        self.state.web.stage = WebStanding::Running { progress: 0 };
        self.state.web.error = None;
        self.refresh();
    }

    /// The engine's news of one of its downloads: listed while it is there,
    /// updated as it comes, and kept when it ends.
    pub fn web_download(&mut self, id: u32, name: String, percent: u8, total_kib: u64, got_kib: u64, running: bool) {
        let entry = WebDownload { id, name, percent, total_kib, got_kib, running };
        match self.state.web.downloads.iter_mut().find(|download| download.id == id) {
            Some(shown) => *shown = entry,
            None => self.state.web.downloads.push(entry),
        }
        while self.state.web.downloads.len() > 4 {
            self.state.web.downloads.remove(0);
        }
        self.refresh();
    }

    /// Where the engine's page is, and whether it can go back or forward.
    pub fn web_status(&mut self, progress: u8, can_back: bool, can_forward: bool, uri: String) {
        self.state.web.stage = WebStanding::Running { progress };
        self.state.web.can_back = can_back;
        self.state.web.can_forward = can_forward;
        // An address the engine reports is a page loaded: a later error is
        // over, and the address is one a reload can open and history can
        // return to.
        if uri.starts_with("http://") || uri.starts_with("https://") {
            self.state.web.error = None;
            if self.state.web.loaded != uri {
                let previous = std::mem::replace(&mut self.state.web.loaded, uri.clone());
                if !previous.is_empty() {
                    self.state.web.back.push(previous);
                }
                self.state.web.forward.clear();
            }
        }
        self.state.web.uri = uri.clone();
        self.remember_web_visit(&uri);
        // The bar follows the engine, except while a finger is on it: what
        // is typed there is the next address, not this one.
        if self.state.web.focus != WebFocus::Address {
            self.state.web.url = uri;
            self.state.web.fresh = false;
        }
        self.refresh();
    }

    /// The engine failed at something, in its own words. The page keeps
    /// running: the next load may well work. WebKit reports the hand-off to
    /// the download manager as "Frame load interrupted"; that is not a
    /// failure and is not shown as one.
    pub fn web_error(&mut self, why: String) {
        if why == "Frame load interrupted" {
            return;
        }
        self.state.web.error = Some(why);
        self.refresh();
    }

    /// The page put its own keys up, or took them away: the screen's keys
    /// follow, and what they write goes to the page rather than the bar.
    pub fn web_keyboard(&mut self, show: bool, purpose: u8) {
        if show {
            self.state.web.focus = WebFocus::Page;
            self.state.web.keyboard = true;
            self.state.web.purpose = purpose;
            self.state.web.bar = true;
            // The page's keys are the screen's: they do not edit a text field.
            self.state.typing = false;
            self.state.composing.clear();
        } else if self.state.web.focus == WebFocus::Page {
            self.state.web.focus = WebFocus::None;
            self.state.web.keyboard = false;
            self.state.composing.clear();
        }
        self.refresh();
    }

    /// The keys' own button took them away, whichever field asked for them.
    pub fn web_keys_off(&mut self) {
        if self.state.web.keyboard {
            self.state.web.keyboard = false;
            self.state.web.focus = WebFocus::None;
            self.state.typing = false;
            self.state.composing.clear();
            self.refresh();
        }
    }

    /// The address bar was touched: the keys come up for it, and the
    /// address it holds is taken away by the first key typed.
    pub fn web_address(&mut self) {
        self.state.web.panel = WebPanel::None;
        self.state.web.panel_page = 0;
        self.state.web.focus = WebFocus::Address;
        self.state.web.keyboard = true;
        self.state.web.fresh = true;
        self.state.web.bar = true;
        self.state.layer = Layer::Letters;
        self.state.typing = true;
        self.state.caret = self.state.web.url.chars().count();
        self.state.composing.clear();
        self.refresh();
    }

    /// The keys wrote `ch` into the page's own field.
    /// Show or hide the compact bar over the page.
    pub fn web_bar(&mut self, show: bool) {
        if self.state.web.bar != show {
            self.state.web.bar = show;
            self.refresh();
        }
    }

    /// The engine ended, with the reason it gave if it gave one.
    pub fn web_closed(&mut self, reason: Option<String>) {
        self.state.web.stage = WebStanding::Stopped(reason.unwrap_or_default());
        self.state.web.panel = WebPanel::None;
        self.state.web.panel_page = 0;
        self.state.web.keyboard = false;
        self.state.typing = false;
        self.state.composing.clear();
        // The worker that carried them is gone; nothing still runs.
        for download in &mut self.state.web.downloads {
            download.running = false;
        }
        self.web_frame = None;
        // The fingers the page held are gone with it.
        self.web_fingers = [None; 2];
        self.refresh();
    }

    /// The runtime could not be fetched and unpacked, or the engine could
    /// not be started: the page says why, and offers to try again.
    pub fn web_failed(&mut self, why: String) {
        self.state.web.stage = WebStanding::Failed(why);
        self.state.web.keyboard = false;
        self.state.typing = false;
        self.state.composing.clear();
        self.web_frame = None;
        self.web_fingers = [None; 2];
        self.refresh();
    }

    /// One frame of the engine's screen, to draw when the page next does.
    /// A frame of the engine's screen, copied into the buffer the page
    /// keeps, so a frame does not make and drop a buffer of its own every
    /// time the engine draws one.
    pub fn web_frame_copied(&mut self, sequence: u32, pixels: &[u8]) {
        let want = (FRAME_WIDTH * FRAME_HEIGHT * 4) as usize;
        if pixels.len() != want {
            self.state.web.error = Some(format!("the engine sent a frame of {} bytes, not {want}", pixels.len()));
            self.refresh();
            return;
        }
        match &mut self.web_frame {
            Some(frame) if frame.pixels.len() == want => {
                frame.sequence = sequence;
                frame.pixels.copy_from_slice(pixels);
            }
            _ => self.web_frame = Some(WebFrame { sequence, pixels: pixels.to_vec() }),
        }
        // The page draws the engine's picture into its own canvas, so a
        // frame is not on the panel until the page is drawn again.
        self.refresh();
    }

    pub fn web_frame(&mut self, frame: WebFrame) {
        let want = (FRAME_WIDTH * FRAME_HEIGHT * 4) as usize;
        if frame.pixels.len() != want {
            self.state.web.error = Some(format!(
                "the engine sent a frame of {} bytes, not {want}",
                frame.pixels.len()
            ));
            self.refresh();
            return;
        }
        self.web_frame = Some(frame);
        self.refresh();
    }

    /// Remember a page the engine loaded, newest first, once.
    fn remember_web_visit(&mut self, uri: &str) {
        if !(uri.starts_with("http://") || uri.starts_with("https://")) {
            return;
        }
        let list = &mut self.state.web.history;
        if list.first().map(String::as_str) == Some(uri) {
            return;
        }
        if let Some(at) = list.iter().position(|url| url == uri) {
            list.remove(at);
        }
        list.insert(0, uri.to_string());
        list.truncate(WEB_HISTORY_MAX);
    }

    /// Open or put away the browser's own menu. It covers the downloads
    /// list, since only one sheet stands over the page at a time.
    pub(super) fn web_menu(&mut self) {
        self.state.web.downloads_open = false;
        self.state.web.panel = if self.state.web.panel == WebPanel::Menu { WebPanel::None } else { WebPanel::Menu };
        self.state.web.panel_page = 0;
        self.refresh();
    }

    /// Put away whatever sheet the browser has open over its page.
    pub(super) fn web_panel_close(&mut self) {
        self.state.web.panel = WebPanel::None;
        self.state.web.panel_page = 0;
        self.refresh();
    }

    /// Show one of the browser's saved lists, or its menu.
    pub(super) fn web_panel(&mut self, panel: WebPanel) {
        self.state.web.downloads_open = false;
        self.state.web.panel = panel;
        self.state.web.panel_page = 0;
        self.refresh();
    }

    /// Show another page of the saved list open now.
    pub(super) fn web_panel_page(&mut self, page: usize) {
        self.state.web.panel_page = page;
        self.refresh();
    }

    /// Put the downloads list up or away; it is the page's only sheet.
    pub(super) fn web_downloads(&mut self) {
        self.state.web.downloads_open = !self.state.web.downloads_open;
        if self.state.web.downloads_open {
            self.state.web.panel = WebPanel::None;
            self.state.web.panel_page = 0;
        }
        self.refresh();
    }

    /// Open the browser's home page.
    pub(super) fn web_home(&mut self) -> Vec<Effect> {
        self.state.web.panel = WebPanel::None;
        self.state.web.panel_page = 0;
        self.state.web.downloads_open = false;
        self.open_web_address(HOME.to_string())
    }

    /// Add the page shown to the bookmarks, or take it out again.
    pub(super) fn web_toggle_bookmark(&mut self) {
        let uri = self.state.web.uri.clone();
        if !(uri.starts_with("http://") || uri.starts_with("https://")) {
            return;
        }
        let list = &mut self.state.web.bookmarks;
        if let Some(at) = list.iter().position(|url| url == &uri) {
            list.remove(at);
        } else {
            list.insert(0, uri);
            list.truncate(WEB_BOOKMARKS_MAX);
        }
        self.state.web.panel = WebPanel::None;
        self.state.web.panel_page = 0;
        self.refresh();
    }

    /// Open the entry at `at` of the bookmarks or history list shown.
    pub(super) fn web_open_saved(&mut self, at: usize) -> Vec<Effect> {
        let url = match self.state.web.panel {
            WebPanel::Bookmarks => self.state.web.bookmarks.get(at).cloned(),
            WebPanel::History => self.state.web.history.get(at).cloned(),
            _ => None,
        };
        let Some(url) = url else { return Vec::new() };
        self.state.web.panel = WebPanel::None;
        self.state.web.panel_page = 0;
        self.state.web.downloads_open = false;
        self.open_web_address(url)
    }

    /// Take one bookmark out of the saved list.
    pub(super) fn web_remove_bookmark(&mut self, at: usize) {
        if at < self.state.web.bookmarks.len() {
            self.state.web.bookmarks.remove(at);
            let rows = WEB_LIST_ROWS;
            let pages = self.state.web.bookmarks.len().div_ceil(rows).max(1);
            self.state.web.panel_page = self.state.web.panel_page.min(pages - 1);
            self.refresh();
        }
    }

    /// Forget every address the browser remembers visiting.
    pub(super) fn web_clear_history(&mut self) {
        self.state.web.history.clear();
        self.state.web.panel_page = 0;
        self.refresh();
    }

    /// Load what is typed in the address bar. The address is taken as typed
    /// when it names a scheme, and as `https://` otherwise, the way the
    /// download page takes one.
    pub(super) fn web_go(&mut self, now: u64) -> Vec<Effect> {
        let l = self.state.lang;
        let mut url = self.state.web.url.trim().to_string();
        if url.is_empty() {
            self.say(l.pick3(["请输入网址", "請輸入網址", "Enter an address"]), now);
            return Vec::new();
        }
        if !url.contains("://") {
            url = format!("https://{url}");
        }
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            self.say(
                l.pick3(["只能打开 http 或 https 网址", "只能開啟 http 或 https 網址", "Only http or https addresses open"]),
                now,
            );
            return Vec::new();
        }
        self.open_web_address(url)
    }

    /// Ask the engine for `url`, and show it in the bar from here on. The
    /// runtime is brought up too when no engine is running: a page that
    /// failed to start, or was closed, opens the address typed into it.
    fn open_web_address(&mut self, url: String) -> Vec<Effect> {
        let restart = !matches!(
            self.state.web.stage,
            WebStanding::Running { .. }
                | WebStanding::Fetching { .. }
                | WebStanding::Unpacking
                | WebStanding::Prepared
        );
        let previous = std::mem::replace(&mut self.state.web.loaded, url.clone());
        if !previous.is_empty() && previous != url {
            self.state.web.back.push(previous);
        }
        self.state.web.forward.clear();
        self.state.web.url = url.clone();
        self.state.web.uri = url.clone();
        self.state.web.keyboard = false;
        self.state.web.focus = WebFocus::None;
        self.state.web.fresh = false;
        self.state.typing = false;
        self.state.composing.clear();
        self.state.web.error = None;
        if restart && self.state.web.stage == WebStanding::Idle {
            self.state.web.stage = WebStanding::Prepared;
        }
        self.refresh();
        let mut fx = vec![Effect::WebSend(WebOut::Open(url.clone()))];
        if restart {
            fx.push(Effect::WebStart { url });
        }
        fx
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;
    use crate::widgets::Cap;

    #[test]
    fn a_browser_starts_on_the_home_page_and_the_engine_keeps_it_in_step() {
        let mut app = App::new(Screen::Web, W, H, PPD);
        assert_eq!(app.state.web.url, HOME);
        assert_eq!(app.state.web.stage, WebStanding::Idle);

        app.web_told(WebTold::Status {
            progress: 30,
            can_back: true,
            can_forward: false,
            uri: "https://example.com/a".into(),
        });
        assert_eq!(app.state.web.stage, WebStanding::Running { progress: 30 });
        assert!(app.state.web.can_back);
        assert_eq!(app.state.web.uri, "https://example.com/a");
        assert_eq!(app.state.web.url, "https://example.com/a", "the bar follows the engine");

        // While the keys are up the bar holds what is being typed, and the
        // engine's next answer does not take it away.
        app.state.web.keyboard = true;
        app.state.web.focus = WebFocus::Address;
        app.web_told(WebTold::Status {
            progress: 100,
            can_back: true,
            can_forward: true,
            uri: "https://example.com/b".into(),
        });
        assert_eq!(app.state.web.url, "https://example.com/a");
        assert_eq!(app.state.web.uri, "https://example.com/b");
        assert!(app.state.web.can_forward);
    }

    #[test]
    fn a_failed_runtime_and_a_closed_engine_are_both_said_on_the_page() {
        let mut app = App::new(Screen::Web, W, H, PPD);
        app.web_told(WebTold::Stage(WebStanding::Failed("no route to the host".into())));
        assert!(matches!(app.state.web.stage, WebStanding::Failed(ref why) if why.contains("no route")));

        app.web_ready();
        app.web_frame(WebFrame { sequence: 1, pixels: vec![0; (FRAME_WIDTH * FRAME_HEIGHT * 4) as usize] });
        assert!(app.web_frame.is_some());
        app.web_told(WebTold::Closed(Some("the worker stopped".into())));
        assert!(matches!(app.state.web.stage, WebStanding::Stopped(ref why) if why.contains("worker")));
        assert!(app.web_frame.is_none(), "a closed engine leaves no frame behind");
        assert!(!app.state.web.keyboard);
    }

    #[test]
    fn a_failed_browser_offers_a_retry_and_asks_again() {
        let (f, i) = (crate::app::testing::fonts(), crate::app::testing::info());
        let mut app = App::new(Screen::Web, crate::app::testing::W, crate::app::testing::H, crate::app::testing::PPD);
        app.web_failed("network gave no DNS server".into());
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|h| h.action == Action::WebRetry));
        let fx = app.act(Action::WebRetry, 0);
        assert!(fx.iter().any(|fx| matches!(fx, Effect::WebStart { .. })));
    }

    #[test]
    fn opening_the_browser_screen_starts_the_runtime() {
        let mut app = App::new(Screen::Home, W, H, PPD);
        let fx = app.act(Action::Open(Screen::Web), 0);
        assert_eq!(app.screen(), Screen::Web);
        assert!(fx.iter().any(|fx| matches!(fx, Effect::WebStart { .. })), "the browser runtime is asked for");
    }

    #[test]
    fn the_home_page_offers_the_browser() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.act(Action::HomeGroup(HomeGroupId::Section(1)), 0);
        let frame = app.frame(&f, &i);
        let menu = frame.menu.as_ref().expect("the tools group opens as a pop-up");
        assert!(
            menu.hits.iter().any(|h| h.action == Action::HomeGroupPick(Entry::Browser)),
            "the browser entry is in the tools pop-up"
        );
    }

    #[test]
    fn the_address_bar_and_the_page_both_take_the_screen_keyboard() {
        let mut app = App::new(Screen::Web, W, H, PPD);
        app.web_address();
        app.act(Action::Type(Cap::Char('a')), 0);
        assert_eq!(app.state.web.url, "a", "the first key takes the old address away");

        app.state.web.focus = WebFocus::Page;
        app.state.web.keyboard = true;
        app.state.typing = false;
        app.state.chinese = false;
        let fx = app.act(Action::Type(Cap::Char('x')), 0);
        assert!(matches!(fx.as_slice(), [Effect::WebSend(WebOut::Key('x'))]), "page keys go to the engine");

        app.state.chinese = true;
        app.state.composing.clear();
        app.act(Action::Type(Cap::Char('n')), 0);
        assert_eq!(app.state.composing, "n");
        let fx = app.act(Action::ImePick(0), 0);
        assert!(fx.iter().any(|fx| matches!(fx, Effect::WebSend(WebOut::Key(_)))), "a picked word goes to the page");
        assert!(app.state.composing.is_empty());
    }

    #[test]
    fn the_engine_frame_reaches_the_browser_page() {
        let (f, i) = (crate::app::testing::fonts(), crate::app::testing::info());
        let mut app = App::new(Screen::Web, crate::app::testing::W, crate::app::testing::H, crate::app::testing::PPD);
        app.state.web.stage = WebStanding::Running { progress: 100 };
        let mut pixels = vec![0u8; (FRAME_WIDTH * FRAME_HEIGHT * 4) as usize];
        for px in pixels.as_chunks_mut::<4>().0 {
            *px = [0x10, 0x20, 0x30, 0xff];
        }
        app.web_frame = Some(WebFrame { sequence: 1, pixels });
        let frame = app.frame(&f, &i);
        assert!(
            frame
                .canvas
                .data
                .as_chunks::<4>()
                .0
                .iter()
                .any(|px| px[0] == 0x30 && px[1] == 0x20 && px[2] == 0x10 && px[3] == 0xff),
            "the engine's picture is drawn on the page"
        );
    }

    #[test]
    fn a_reload_opens_the_address_loaded_when_webkit_reload_does_nothing() {
        let mut app = App::new(Screen::Web, W, H, PPD);
        app.web_told(WebTold::Status {
            progress: 100,
            can_back: false,
            can_forward: false,
            uri: "https://example.com/a".into(),
        });
        assert_eq!(
            app.act(Action::WebReload, 0),
            vec![Effect::WebSend(WebOut::Open("https://example.com/a".into()))],
            "the worker is asked to open the URL instead of relying on its Reload action"
        );
        // With nothing loaded yet the worker's own reload is all there is.
        app.state.web.loaded.clear();
        app.state.web.uri.clear();
        app.state.web.url.clear();
        assert_eq!(app.act(Action::WebReload, 0), vec![Effect::WebSend(WebOut::Reload)]);
    }

    #[test]
    fn a_download_handoff_is_not_reported_as_a_page_error() {
        let mut app = App::new(Screen::Web, W, H, PPD);
        app.web_told(WebTold::Error("Frame load interrupted".into()));
        assert_eq!(app.state.web.error, None, "the hand-off to a download is not a failure");
        app.web_told(WebTold::Error("the page could not be loaded".into()));
        assert_eq!(app.state.web.error.as_deref(), Some("the page could not be loaded"));
        app.web_told(WebTold::Status {
            progress: 100,
            can_back: false,
            can_forward: false,
            uri: "https://example.com/again".into(),
        });
        assert_eq!(app.state.web.error, None, "a later status clears the error");
    }

    #[test]
    fn loaded_urls_keep_back_and_forward_working_after_an_error() {
        let mut app = App::new(Screen::Web, W, H, PPD);
        let status = |app: &mut App, uri: &str| {
            app.web_told(WebTold::Status {
                progress: 100,
                can_back: false,
                can_forward: false,
                uri: uri.into(),
            });
        };
        status(&mut app, HOME);
        assert!(app.state.web.back.is_empty() && app.state.web.forward.is_empty());
        status(&mut app, "https://example.com/a");
        status(&mut app, "https://example.com/b");
        assert_eq!(app.state.web.loaded, "https://example.com/b");
        assert_eq!(app.state.web.back, [HOME, "https://example.com/a"]);

        // Even after the engine reported an error, our own stack can step
        // back and forward without its history.
        app.web_told(WebTold::Error("the page could not be loaded".into()));
        assert_eq!(app.act(Action::WebBack, 0), vec![Effect::WebSend(WebOut::Open("https://example.com/a".into()))]);
        assert_eq!(app.state.web.back, [HOME]);
        assert_eq!(app.state.web.forward, ["https://example.com/b"]);
        assert_eq!(app.act(Action::WebForward, 0), vec![Effect::WebSend(WebOut::Open("https://example.com/b".into()))]);
        assert_eq!(app.state.web.back, [HOME, "https://example.com/a"]);
        assert!(app.state.web.forward.is_empty());

        // With no address of our own left, the worker's history answers.
        app.state.web.back.clear();
        assert_eq!(app.act(Action::WebBack, 0), vec![Effect::WebSend(WebOut::Back)]);
        app.state.web.forward.clear();
        assert_eq!(app.act(Action::WebForward, 0), vec![Effect::WebSend(WebOut::Forward)]);
    }

    #[test]
    fn closing_the_engine_marks_its_downloads_stopped() {
        let mut app = App::new(Screen::Web, W, H, PPD);
        app.web_download(7, "thing.zip".into(), 40, 100, 40, true);
        app.web_told(WebTold::Closed(None));
        assert_eq!(app.state.web.downloads.len(), 1, "the row stays for the record");
        assert!(!app.state.web.downloads[0].running, "and no longer claims to be downloading");
    }

    #[test]
    fn closing_the_browser_asks_the_runtime_to_close_its_worker() {
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.act(Action::Open(Screen::Web), 0);
        assert_eq!(app.screen(), Screen::Web);
        let fx = app.act(Action::WebClose, 0);
        assert_eq!(app.screen(), Screen::Home);
        assert!(fx.contains(&Effect::WebClose), "the runtime is told to close the engine");
    }

    #[test]
    fn an_address_without_a_scheme_is_taken_as_https() {
        let mut app = App::new(Screen::Web, W, H, PPD);
        // An engine already running only needs the address.
        app.state.web.stage = WebStanding::Running { progress: 100 };
        app.state.web.url = " example.com/a ".into();
        let fx = app.web_go(0);
        assert_eq!(fx, vec![Effect::WebSend(WebOut::Open("https://example.com/a".into()))]);
        assert!(!app.state.web.keyboard);
        assert_eq!(app.state.web.uri, "https://example.com/a");
    }

    #[test]
    fn an_address_typed_into_a_dead_page_brings_the_runtime_up() {
        let mut app = App::new(Screen::Web, W, H, PPD);
        app.state.web.stage = WebStanding::Failed("no route to the host".into());
        app.state.web.url = "example.com/b".into();
        let fx = app.web_go(0);
        let at = "https://example.com/b";
        assert_eq!(fx, vec![Effect::WebSend(WebOut::Open(at.into())), Effect::WebStart { url: at.into() }]);
    }

    #[test]
    fn the_browser_menu_saves_lists_and_opens_them() {
        let mut app = App::new(Screen::Web, W, H, PPD);
        app.web_status(100, false, false, "https://example.com/a".into());
        app.act(Action::WebBookmark, 0);
        assert_eq!(app.state.web.bookmarks, ["https://example.com/a"], "the page shown is saved");
        assert_eq!(app.state.web.history, ["https://example.com/a"], "the page shown is remembered");
        app.web_status(100, true, false, "https://example.org/b".into());
        assert_eq!(app.state.web.history, ["https://example.org/b", "https://example.com/a"]);
        app.web_status(100, true, true, "https://example.com/a".into());
        assert_eq!(
            app.state.web.history,
            ["https://example.com/a", "https://example.org/b"],
            "the page is remembered once, newest first"
        );
        app.act(Action::WebBookmark, 0);
        assert!(app.state.web.bookmarks.is_empty(), "saving the page again takes it out");
        app.act(Action::WebMenu, 0);
        assert_eq!(app.state.web.panel, WebPanel::Menu);
        app.act(Action::WebBookmarks, 0);
        assert_eq!(app.state.web.panel, WebPanel::Bookmarks);
        app.act(Action::WebHistory, 0);
        assert_eq!(app.state.web.panel, WebPanel::History);
        let fx = app.act(Action::WebSaved(1), 0);
        assert_eq!(app.state.web.panel, WebPanel::None, "opening an entry puts the list away");
        assert_eq!(app.state.web.uri, "https://example.org/b");
        assert!(fx.contains(&Effect::WebSend(WebOut::Open("https://example.org/b".into()))));
        app.act(Action::WebHistory, 0);
        app.act(Action::WebHistoryClear, 0);
        assert!(app.state.web.history.is_empty(), "the history's clear button forgets every address");
        assert_eq!(app.state.web.panel, WebPanel::History, "and leaves the list it cleared showing");
    }

    #[test]
    fn the_browser_menu_and_lists_draw_their_controls() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Web, W, H, PPD);
        app.state.web.bookmarks = vec!["https://example.com/a".into(), "https://example.org/b".into()];
        app.state.web.history = vec!["https://example.net/c".into()];
        app.state.web.uri = "https://example.com/a".into();
        let hits = |app: &mut App, f: &crate::font::Fonts, i: &skyward_info::DeviceInfo| -> Vec<Action> {
            app.frame(f, i).hits.iter().map(|hit| hit.action).collect()
        };
        assert!(hits(&mut app, &f, &i).contains(&Action::WebMenu), "the bar carries the menu button");
        app.act(Action::WebMenu, 0);
        let shown = hits(&mut app, &f, &i);
        assert!(shown.contains(&Action::WebBookmark), "the open page can be saved");
        assert!(shown.contains(&Action::WebBookmarks));
        assert!(shown.contains(&Action::WebHistory));
        assert!(shown.contains(&Action::WebPanelClose));
        app.act(Action::WebBookmarks, 0);
        let shown = hits(&mut app, &f, &i);
        assert_eq!(shown.iter().filter(|a| matches!(a, Action::WebSaved(_))).count(), 2);
        assert_eq!(shown.iter().filter(|a| matches!(a, Action::WebBookmarkRemove(_))).count(), 2);
        app.act(Action::WebBookmarkRemove(0), 0);
        assert_eq!(app.state.web.bookmarks, ["https://example.org/b"]);
        app.act(Action::WebHistory, 0);
        assert!(hits(&mut app, &f, &i).contains(&Action::WebHistoryClear), "history has a clear button");
    }

    #[test]
    fn the_browser_lists_are_kept_between_starts() {
        let mut app = App::new(Screen::Web, W, H, PPD);
        app.state.web.bookmarks = vec!["https://example.com/a".into(), "file:///not-web".into()];
        app.state.web.history = vec!["https://example.org/b".into()];
        let kept = crate::settings::Settings::of(&app.state);
        let read = crate::settings::Settings::read(&kept.text()).unwrap();
        let mut back = App::new(Screen::Web, W, H, PPD);
        read.apply(&mut back.state);
        assert_eq!(back.state.web.bookmarks, ["https://example.com/a"], "only web addresses are kept");
        assert_eq!(back.state.web.history, ["https://example.org/b"]);
    }

}
