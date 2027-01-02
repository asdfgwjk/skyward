//! The browser page: runtime preparation state, URL input, touch forwarding, and frame updates.

use super::*;
use std::sync::Arc;

pub const VIEW_WIDTH: i32 = 360;
pub const VIEW_HEIGHT: i32 = 700;
pub const FRAME_WIDTH: u32 = 1080;
pub const FRAME_HEIGHT: u32 = 2100;
/// The browser's start page, served by the recovery on loopback for the
/// AERA browser's home button.
pub const BROWSER_HOME_URL: &str = "http://127.0.0.1:38999/start.html";
/// The steps the browser settings page offers for the default page zoom.
pub const BROWSER_ZOOM_STEPS: [u32; 8] = [50, 75, 100, 125, 150, 200, 250, 300];

/// The GStreamer/WebKit error strings that reach the browser's page and
/// notifications, in the two Chinese forms. Other languages keep the
/// runtime's own words.
fn known_browser_error(lower: &str) -> Option<(&'static str, &'static str)> {
    if lower.contains("load request cancelled") {
        Some(("加载请求已取消", "載入要求已取消"))
    } else if lower.contains("frame load interrupted") {
        Some(("页面加载已中断", "頁面載入已中斷"))
    } else if lower.contains("browser process stopped")
        || lower.contains("web process")
        || lower.contains("network process")
    {
        Some(("浏览器进程已停止", "瀏覽器程序已停止"))
    } else if lower.contains("timed out") || lower.contains("timeout") {
        Some(("请求超时", "請求逾時"))
    } else if lower.contains("certificate") || lower.contains("ssl") || lower.contains("tls") {
        Some(("安全证书错误", "安全憑證錯誤"))
    } else if lower.contains("not responding") {
        Some(("服务器无响应", "伺服器沒有回應"))
    } else if lower.contains("could not connect")
        || lower.contains("couldn't connect")
        || lower.contains("connection")
        || lower.contains("network")
        || lower.contains("server")
        || lower.contains("dns")
    {
        Some(("网络连接失败", "網路連線失敗"))
    } else if lower.contains("blocked by") {
        Some(("页面已被拦截", "頁面已被攔截"))
    } else if lower.contains("not found") {
        Some(("页面不存在", "頁面不存在"))
    } else if lower.contains("can’t be shown") || lower.contains("can't be shown") {
        Some(("无法打开该网址", "無法開啟此網址"))
    } else if lower.contains("cancel") {
        Some(("加载已取消", "載入已取消"))
    } else if lower.contains("load failed") || lower.contains("loading failed") || lower.contains("unable to load") {
        Some(("页面加载失败", "頁面載入失敗"))
    } else if lower.contains("failed") || lower.contains("error") || lower.contains("unable") || lower.contains("interrupted") {
        Some(("页面加载失败", "頁面載入失敗"))
    } else {
        None
    }
}

fn chinese_or_original(lang: Lang, hans: &'static str, hant: &'static str, original: &str) -> String {
    match lang {
        Lang::Hans => hans.to_string(),
        Lang::Hant => hant.to_string(),
        _ => original.to_string(),
    }
}

/// A page load error shown to the reader: its technical cause stays in the
/// kernel log, while the browser notification is Chinese in Chinese.
fn browser_load_error(lang: Lang, error: &str) -> String {
    if !matches!(lang, Lang::Hans | Lang::Hant) {
        return error.to_string();
    }
    let lower = error.to_ascii_lowercase();
    let (hans, hant) = known_browser_error(&lower).unwrap_or(("页面加载失败", "頁面載入失敗"));
    chinese_or_original(lang, hans, hant, error)
}

fn browser_start_error(lang: Lang, error: &str) -> String {
    if !matches!(lang, Lang::Hans | Lang::Hant) {
        return error.to_string();
    }
    let lower = error.to_ascii_lowercase();
    let (hans, hant) = known_browser_error(&lower).unwrap_or(("无法启动浏览器", "無法啟動瀏覽器"));
    chinese_or_original(lang, hans, hant, error)
}

fn browser_download_error(lang: Lang, error: &str) -> String {
    if !matches!(lang, Lang::Hans | Lang::Hant) {
        return error.to_string();
    }
    let lower = error.to_ascii_lowercase();
    let (hans, hant) = if lower.contains("cancel") {
        ("已取消", "已取消")
    } else if lower.contains("timed out") || lower.contains("timeout") {
        ("请求超时", "請求逾時")
    } else if lower.contains("certificate") || lower.contains("ssl") || lower.contains("tls") {
        ("安全证书错误", "安全憑證錯誤")
    } else if lower.contains("not found") {
        ("文件不存在", "檔案不存在")
    } else if lower.contains("network") || lower.contains("connection") || lower.contains("server") || lower.contains("dns") {
        ("网络连接失败", "網路連線失敗")
    } else if lower.contains("http") {
        ("服务器返回错误", "伺服器回傳錯誤")
    } else if lower.contains("failed") || lower.contains("error") || lower.contains("unable") {
        ("下载未能完成", "下載未能完成")
    } else {
        ("未知错误", "未知錯誤")
    };
    chinese_or_original(lang, hans, hant, error)
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum BrowserPhase {
    #[default]
    Idle,
    Checking,
    Downloading { done: u64, total: u64 },
    Unpacking { done: u64, total: u64 },
    Starting,
    Ready,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowserCmd {
    Open(String),
    Back,
    Forward,
    Reload,
    Stop,
    TouchDown(i32, i32),
    TouchMove(i32, i32),
    TouchUp(i32, i32),
    Key(u32),
    CancelDownload(u32),
    SetZoom(u32),
    /// A second finger of a pinch, by its pointer number.
    FingerDown(u32, i32, i32),
    FingerMove(u32, i32, i32),
    FingerUp(u32, i32, i32),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowserDownloadStatus {
    Downloading,
    Finished,
    Failed(String),
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrowserDownload {
    pub id: u32,
    pub name: String,
    pub percent: u8,
    pub received_kib: u64,
    pub total_kib: u64,
    pub status: BrowserDownloadStatus,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct BrowserState {
    pub phase: BrowserPhase,
    pub url: String,
    pub url_draft: String,
    pub editing_url: bool,
    pub web_keyboard: bool,
    pub progress: u8,
    pub can_back: bool,
    pub can_forward: bool,
    pub error: Option<String>,
    pub frame: Option<Arc<Vec<u8>>>,
    pub downloads: Vec<BrowserDownload>,
    /// Whether the browser's bottom-sheet menu stands over the page.
    pub menu: bool,
}

impl BrowserState {
    pub fn reset_session(&mut self) {
        self.phase = BrowserPhase::Idle;
        self.url.clear();
        self.url_draft.clear();
        self.editing_url = false;
        self.web_keyboard = false;
        self.progress = 0;
        self.can_back = false;
        self.can_forward = false;
        self.error = None;
        self.frame = None;
        self.menu = false;
        for d in &mut self.downloads {
            if matches!(d.status, BrowserDownloadStatus::Downloading) {
                d.status = BrowserDownloadStatus::Cancelled;
            }
        }
    }

    pub fn active_downloads(&self) -> usize {
        self.downloads.iter().filter(|d| matches!(d.status, BrowserDownloadStatus::Downloading)).count()
    }

    pub fn has_clearable_downloads(&self) -> bool {
        self.downloads.iter().any(|d| !matches!(d.status, BrowserDownloadStatus::Downloading))
    }

    pub fn keyboard_open(&self) -> bool {
        self.editing_url || self.web_keyboard
    }
}

/// Map a screen pixel `(x, y)` inside the browser viewport `rect` (whose full unclipped
/// height for a 1080:2100 page is `full_h`) to WPE logical `(0..360, 0..700)`.
pub(super) fn map_viewport_point(rect: Rect, full_h: f32, x: f32, y: f32) -> (i32, i32) {
    let nx = ((x - rect.x) / rect.w.max(1.0)).clamp(0.0, 0.999);
    let ny = ((y - rect.y) / full_h.max(1.0)).clamp(0.0, 0.999);
    ((nx * VIEW_WIDTH as f32) as i32, (ny * VIEW_HEIGHT as f32) as i32)
}

/// What the address bar asks for, as the old browser did: a URL made whole,
/// or a Baidu search for words that are not a host. AERA's own address check
/// only takes URLs, so search terms are turned into one here.
pub(super) fn browser_address(raw: &str) -> Option<String> {
    let text = raw.trim();
    if text.is_empty() {
        return None;
    }
    if text == "aera://start" || text == "aera://test" {
        return Some(text.to_string());
    }
    if text.chars().any(char::is_whitespace) {
        return Some(browser_search_url(text));
    }
    if let Some((scheme, _)) = text.split_once("://") {
        if matches!(scheme, "http" | "https" | "aera") {
            return Some(text.to_string());
        }
        return Some(browser_search_url(text));
    }
    let host = text.split(['/', '?', '#']).next().unwrap_or("");
    let host_name = host.split(':').next().unwrap_or("");
    let looks_like_host = !host_name.is_empty()
        && host_name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
        && (host_name.contains('.') || host_name == "localhost")
        && !host_name.starts_with('.')
        && !host_name.ends_with('.');
    if looks_like_host {
        let scheme = if host_name == "localhost" { "http" } else { "https" };
        return Some(format!("{scheme}://{text}"));
    }
    Some(browser_search_url(text))
}

fn browser_search_url(text: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::from("https://www.baidu.com/s?wd=");
    for byte in text.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(*byte as char);
        } else if *byte == b' ' {
            out.push('+');
        } else {
            out.push('%');
            out.push(HEX[(byte >> 4) as usize] as char);
            out.push(HEX[(byte & 0x0f) as usize] as char);
        }
    }
    out
}

/// Map a screen point to the page's logical viewport, or `None` when it is
/// not over the page. Used for the second finger of a pinch.
pub fn browser_viewport_point(t: &crate::theme::Theme, x: f32, y: f32) -> Option<(i32, i32)> {
    let m = &t.m;
    if x < 0.0 || x >= m.w as f32 {
        return None;
    }
    let view_y = crate::pages::browser_view_y(t);
    let full_h = (m.w as f32 * FRAME_HEIGHT as f32 / FRAME_WIDTH as f32).round();
    if y < view_y || y >= (view_y + full_h).min(m.h as f32) {
        return None;
    }
    let nx = (x / m.w as f32).clamp(0.0, 0.999);
    let ny = ((y - view_y) / full_h).clamp(0.0, 0.999);
    Some(((nx * VIEW_WIDTH as f32) as i32, (ny * VIEW_HEIGHT as f32) as i32))
}

impl App {
    pub fn browser_phase(&mut self, phase: BrowserPhase) {
        self.state.browser.phase = phase;
        if self.screen() == Screen::BrowserPage {
            self.refresh();
        }
    }

    pub fn browser_status(&mut self, progress: u8, can_back: bool, can_forward: bool, uri: String, error: Option<String>, now: u64) {
        let error = error.map(|error| browser_load_error(self.state.lang, &error));
        if let Some(error) = &error {
            self.report(error, now);
        }
        let visit = (error.is_none() && (uri.starts_with("http://") || uri.starts_with("https://"))).then(|| uri.clone());
        let b = &mut self.state.browser;
        b.phase = BrowserPhase::Ready;
        if error.is_none() {
            b.progress = progress;
            b.can_back = can_back;
            b.can_forward = can_forward;
        }
        if !uri.is_empty() {
            b.url = uri;
            if !b.editing_url {
                b.url_draft = b.url.clone();
            }
        }
        b.error = error;
        if let Some(uri) = visit {
            self.remember_browser_visit(&uri);
        }
        if self.screen() == Screen::BrowserPage {
            self.refresh();
        }
    }

    /// Put a visited web address at the front of the history, as the old
    /// browser did: only HTTP(S), no consecutive duplicate, kept in order.
    fn remember_browser_visit(&mut self, uri: &str) {
        let history = &mut self.state.browser_history;
        if history.first().map(String::as_str) == Some(uri) {
            return;
        }
        if let Some(at) = history.iter().position(|url| url == uri) {
            history.remove(at);
        }
        history.insert(0, uri.to_string());
        history.truncate(BROWSER_HISTORY_MAX);
    }

    /// Open an address in the running browser and keep the address bar in
    /// step. The worker reports the final URL again when it starts loading.
    pub(super) fn browser_open_url(&mut self, url: String) -> Vec<Effect> {
        let b = &mut self.state.browser;
        b.menu = false;
        b.error = None;
        b.url = url.clone();
        b.url_draft = url.clone();
        self.refresh();
        vec![Effect::BrowserCommand(BrowserCmd::Open(url))]
    }

    /// Put the page shown into the bookmarks, or take it out if it is there.
    pub(super) fn browser_toggle_bookmark(&mut self) {
        let uri = self.state.browser.url.clone();
        if !(uri.starts_with("http://") || uri.starts_with("https://")) {
            return;
        }
        let list = &mut self.state.browser_bookmarks;
        if let Some(at) = list.iter().position(|url| url == &uri) {
            list.remove(at);
        } else {
            list.insert(0, uri);
            list.truncate(BROWSER_BOOKMARKS_MAX);
        }
        self.state.browser.menu = false;
        self.refresh();
    }

    pub fn browser_frame(&mut self, rgba: Arc<Vec<u8>>) -> Option<Arc<Vec<u8>>> {
        let b = &mut self.state.browser;
        let was_ready = matches!(b.phase, BrowserPhase::Ready) && b.frame.is_some();
        let kb_open = b.keyboard_open();
        let menu_open = b.menu;
        b.phase = BrowserPhase::Ready;
        let old = b.frame.replace(rgba);
        if self.screen() == Screen::BrowserPage && !menu_open {
            if was_ready && !kb_open && self.frame.is_some() {
                let t = self.theme();
                let view_y = crate::pages::browser_view_y(&t) as u32;
                let full_h = (t.m.w as f32 * FRAME_HEIGHT as f32 / FRAME_WIDTH as f32).round() as u32;
                let end = (view_y + full_h).min(self.h);
                if end > view_y {
                    self.refresh_rows(view_y, end);
                } else {
                    self.refresh();
                }
            } else {
                self.refresh();
            }
        }
        old
    }

    pub fn browser_keyboard(&mut self, show: bool) {
        self.state.browser.web_keyboard = show;
        if show {
            self.state.browser.editing_url = false;
            self.state.layer = Layer::Letters;
        }
        if self.screen() == Screen::BrowserPage {
            self.refresh();
        }
    }

    pub fn browser_failed(&mut self, why: String) {
        let why = browser_start_error(self.state.lang, &why);
        self.state.browser.phase = BrowserPhase::Failed(why);
        if self.screen() == Screen::BrowserPage {
            self.refresh();
        }
    }

    fn refresh_download_views(&mut self) {
        match self.screen() {
            Screen::BrowserDownloads => self.refresh(),
            Screen::BrowserPage if self.frame.is_some() => {
                let t = self.theme();
                let top_end = (crate::pages::browser_view_y(&t) as u32).min(self.h);
                self.refresh_rows(0, top_end);
            }
            Screen::BrowserPage => self.refresh(),
            _ => {}
        }
    }

    fn upsert_download(&mut self, id: u32, fallback_name: &str) -> &mut BrowserDownload {
        if let Some(pos) = self.state.browser.downloads.iter().position(|d| d.id == id) {
            let item = &mut self.state.browser.downloads[pos];
            if !fallback_name.is_empty() && (item.name.is_empty() || item.name == fallback_name) {
                item.name = fallback_name.to_string();
            }
            return &mut self.state.browser.downloads[pos];
        }
        self.state.browser.downloads.insert(
            0,
            BrowserDownload {
                id,
                name: fallback_name.to_string(),
                percent: 0,
                received_kib: 0,
                total_kib: 0,
                status: BrowserDownloadStatus::Downloading,
            },
        );
        &mut self.state.browser.downloads[0]
    }

    pub fn browser_download_started(&mut self, id: u32, name: &str, now: u64) {
        let entry = self.upsert_download(id, name);
        entry.name = name.to_string();
        entry.percent = 0;
        entry.received_kib = 0;
        entry.total_kib = 0;
        entry.status = BrowserDownloadStatus::Downloading;
        self.refresh_download_views();
        self.say(&texts::browser::download_started(self.state.lang, name), now);
    }

    pub fn browser_download_progress(&mut self, id: u32, name: &str, percent: u8, received_kib: u64, total_kib: u64) {
        let entry = self.upsert_download(id, name);
        let pct = percent.min(100);
        entry.percent = pct;
        entry.received_kib = received_kib;
        entry.total_kib = total_kib;
        if !name.is_empty() && entry.name.is_empty() {
            entry.name = name.to_string();
        }
        if self.screen() == Screen::BrowserDownloads {
            self.refresh();
        }
    }

    pub fn browser_download_finished(&mut self, id: u32, name: &str, now: u64) {
        let display = {
            let entry = self.upsert_download(id, name);
            if !name.is_empty() {
                entry.name = name.to_string();
            }
            entry.percent = 100;
            if entry.total_kib == 0 {
                entry.total_kib = entry.received_kib;
            }
            entry.status = BrowserDownloadStatus::Finished;
            entry.name.clone()
        };
        self.refresh_download_views();
        self.say(&texts::browser::download_finished(self.state.lang, &display), now);
    }

    pub fn browser_download_failed(&mut self, id: u32, error: &str, now: u64) {
        let error = browser_download_error(self.state.lang, error);
        let entry = self.upsert_download(id, "");
        entry.status = BrowserDownloadStatus::Failed(error.clone());
        self.refresh_download_views();
        self.say(&texts::browser::download_failed(self.state.lang, &error), now);
    }

    pub fn browser_download_cancelled(&mut self, id: u32, name: &str, now: u64) {
        let display = {
            let entry = self.upsert_download(id, name);
            if !name.is_empty() && entry.name.is_empty() {
                entry.name = name.to_string();
            }
            entry.status = BrowserDownloadStatus::Cancelled;
            entry.name.clone()
        };
        self.refresh_download_views();
        self.say(&texts::browser::download_cancelled(self.state.lang, &display), now);
    }

    pub(super) fn browser_typed(&mut self, cap: Cap) -> Vec<Effect> {
        match cap {
            Cap::Shift => self.state.layer = if self.state.layer == Layer::Shifted { Layer::Letters } else { Layer::Shifted },
            Cap::Show(layer) => self.state.layer = layer,
            _ => {}
        }
        let shifted = self.state.layer == Layer::Shifted;
        if shifted && matches!(cap, Cap::Char(_)) {
            self.state.layer = Layer::Letters;
        }
        if self.state.browser.editing_url {
            match cap {
                Cap::Char(ch) => {
                    self.state.browser.url_draft.push(ch);
                    self.refresh();
                }
                Cap::Backspace => {
                    self.state.browser.url_draft.pop();
                    self.refresh();
                }
                Cap::Enter => {
                    let typed = self.state.browser.url_draft.trim().to_string();
                    self.state.browser.editing_url = false;
                    self.refresh();
                    if let Some(url) = browser_address(&typed) {
                        return vec![Effect::BrowserCommand(BrowserCmd::Open(url))];
                    }
                }
                _ => self.refresh(),
            }
            return Vec::new();
        }
        self.refresh();
        if !self.state.browser.web_keyboard {
            return Vec::new();
        }
        let code = match cap {
            Cap::Char(ch) => Some(ch as u32),
            Cap::Backspace => Some(8),
            Cap::Enter => Some(13),
            _ => None,
        };
        code.map(|k| vec![Effect::BrowserCommand(BrowserCmd::Key(k))]).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;
    use crate::app::Touch;

    #[test]
    fn browser_opens_from_home_below_wlan_and_forwards_url_and_keys() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.wlan = Some(Wlan::default());

        let fr = app.whole_frame(&f, &i);
        assert!(fr.hits.iter().any(|h| h.action == Action::Open(Screen::Wlan)), "the WLAN tile is on Home");
        assert!(
            fr.hits.iter().any(|h| h.action == Action::Open(Screen::BrowserPage)),
            "the Browser tile is on Home"
        );

        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::BrowserPage)), vec![Effect::StartBrowser]);
        assert_eq!(app.screen(), Screen::BrowserPage);

        assert!(tap(&mut app, &f, &i, Action::BrowserEditUrl).is_empty());
        assert!(app.state.browser.editing_url);
        for ch in "example.com".chars() {
            assert!(tap(&mut app, &f, &i, Action::Type(Cap::Char(ch))).is_empty());
        }
        assert_eq!(
            tap(&mut app, &f, &i, Action::Type(Cap::Enter)),
            vec![Effect::BrowserCommand(BrowserCmd::Open("https://example.com".into()))]
        );
        assert!(!app.state.browser.editing_url);

        assert!(tap(&mut app, &f, &i, Action::BrowserKeyboard).is_empty());
        assert_eq!(
            tap(&mut app, &f, &i, Action::Type(Cap::Char('a'))),
            vec![Effect::BrowserCommand(BrowserCmd::Key('a' as u32))]
        );

        assert_eq!(tap(&mut app, &f, &i, Action::BrowserExit), vec![Effect::StopBrowser]);
        assert_eq!(app.screen(), Screen::Home);
    }

    #[test]
    fn viewport_touch_maps_linearly_to_wpe_logical_coords() {
        let rect = Rect::new(0.0, 200.0, 1080.0, 1800.0);
        let full_h = 2100.0;
        assert_eq!(map_viewport_point(rect, full_h, 0.0, 200.0), (0, 0));
        assert_eq!(map_viewport_point(rect, full_h, 540.0, 1250.0), (180, 350));
    }

    #[test]
    fn subsequent_browser_frames_refresh_viewport_band_only_and_recycle_previous() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::BrowserPage, W, H, PPD);
        let frame1 = Arc::new(vec![0x11u8; (FRAME_WIDTH * FRAME_HEIGHT * 4) as usize]);
        assert!(app.browser_frame(frame1.clone()).is_none());
        let mut screen = Canvas::new(W, H);
        app.compose(&mut screen, &f, &i, "12:00", 0);

        let frame2 = Arc::new(vec![0x42u8; (FRAME_WIDTH * FRAME_HEIGHT * 4) as usize]);
        let prev = app.browser_frame(frame2).expect("returns replaced frame");
        assert!(Arc::ptr_eq(&prev, &frame1));
        assert!(app.frame.is_some(), "keeps toolbar cached in existing frame");
        assert!(!app.stale.is_empty(), "marks only viewport band stale");

        app.compose(&mut screen, &f, &i, "12:00", 16);
        let t = app.theme();
        let vy = crate::pages::browser_view_y(&t) as u32;
        assert_eq!(screen.data[((vy + 10) * W * 4) as usize], 0x42);
    }

    #[test]
    fn browser_downloads_tracks_progress_cancel_clear_and_keeps_session_alive() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.wlan = Some(Wlan::default());
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::BrowserPage)), vec![Effect::StartBrowser]);

        app.browser_download_started(7, "rom.zip", 10);
        app.browser_download_progress(7, "rom.zip", 42, 420, 1000);
        assert_eq!(app.state.browser.active_downloads(), 1);
        assert_eq!(app.state.browser.downloads[0].percent, 42);

        // Opening Download Manager from Browser leaves the browser running in the background.
        assert!(tap(&mut app, &f, &i, Action::Open(Screen::BrowserDownloads)).is_empty());
        assert_eq!(app.screen(), Screen::BrowserDownloads);

        let fr = app.whole_frame(&f, &i);
        assert!(fr.hits.iter().any(|h| h.action == Action::BrowserCancelDownload(7)));
        assert_eq!(
            tap(&mut app, &f, &i, Action::BrowserCancelDownload(7)),
            vec![Effect::BrowserCommand(BrowserCmd::CancelDownload(7))]
        );
        app.browser_download_cancelled(7, "rom.zip", 20);
        assert_eq!(app.state.browser.active_downloads(), 0);
        assert_eq!(app.state.browser.downloads[0].status, BrowserDownloadStatus::Cancelled);

        app.browser_download_started(8, "boot.img", 30);
        app.browser_download_finished(8, "boot.img", 40);
        app.browser_download_started(9, "active.bin", 50);
        assert!(app.state.browser.has_clearable_downloads());
        assert!(tap(&mut app, &f, &i, Action::BrowserClearDownloads).is_empty());
        assert_eq!(app.state.browser.downloads.len(), 1);
        assert_eq!(app.state.browser.downloads[0].id, 9);

        // Back from BrowserDownloads returns to Browser without resetting its state.
        app.state.browser.phase = BrowserPhase::Ready;
        tap_back(&mut app, &f, &i, 60);
        assert_eq!(app.screen(), Screen::BrowserPage);
        assert_eq!(app.state.browser.phase, BrowserPhase::Ready);
    }

    fn ready_browser(f: &Fonts, i: &DeviceInfo) -> App {
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.wlan = Some(Wlan::default());
        assert_eq!(tap(&mut app, f, i, Action::Open(Screen::BrowserPage)), vec![Effect::StartBrowser]);
        app.state.browser.phase = BrowserPhase::Ready;
        app.state.browser.url = "https://example.com".into();
        app.state.browser.url_draft = app.state.browser.url.clone();
        app
    }

    #[test]
    fn browser_errors_are_chinese_in_the_chinese_ui() {
        let (f, i) = (fonts(), info());
        let mut app = ready_browser(&f, &i);
        app.state.lang = Lang::Hans;
        app.browser_status(0, false, false, String::new(), Some("Load request cancelled".into()), 0);
        assert_eq!(app.state.notices[0].text, "加载请求已取消");
        assert_eq!(app.state.browser.error.as_deref(), Some("加载请求已取消"));
        app.browser_status(0, false, false, String::new(), Some("Some unknown load problem".into()), 1);
        assert_eq!(app.state.notices[0].text, "页面加载失败");
        app.browser_download_failed(7, "The request timed out.", 2);
        assert_eq!(app.state.notices[0].text, "下载失败：请求超时");
        app.browser_failed("Browser process stopped.".into());
        assert_eq!(app.state.browser.phase, BrowserPhase::Failed("浏览器进程已停止".into()));
        app.state.lang = Lang::Hant;
        app.browser_status(0, false, false, String::new(), Some("Load request cancelled".into()), 3);
        assert_eq!(app.state.notices[0].text, "載入要求已取消");
        app.state.lang = Lang::En;
        app.browser_status(0, false, false, String::new(), Some("Load request cancelled".into()), 4);
        assert_eq!(app.state.notices[0].text, "Load request cancelled");
    }

    #[test]
    fn browser_menu_bookmarks_history_and_saved_pages_follow_the_wpe_browser() {
        let (f, i) = (fonts(), info());
        let mut app = ready_browser(&f, &i);

        // The menu's bookmark row toggles the page shown, then closes the sheet.
        assert!(tap(&mut app, &f, &i, Action::BrowserMenu).is_empty());
        let fr = app.whole_frame(&f, &i);
        assert!(fr.menu.is_some(), "the browser menu stands over the page");
        assert!(tap(&mut app, &f, &i, Action::BrowserToggleBookmark).is_empty());
        assert_eq!(app.state.browser_bookmarks, ["https://example.com"]);
        assert!(!app.state.browser.menu);

        app.browser_status(0, false, false, "https://example.org/path".into(), None, 0);
        assert_eq!(app.state.browser_history[0], "https://example.org/path");

        // The saved lists are full pages and a bookmark loads and returns to the browser.
        assert!(tap(&mut app, &f, &i, Action::BrowserMenu).is_empty());
        assert!(tap(&mut app, &f, &i, Action::Open(Screen::BrowserBookmarks)).is_empty());
        assert_eq!(app.screen(), Screen::BrowserBookmarks);
        assert_eq!(
            tap(&mut app, &f, &i, Action::BrowserOpenBookmark(0)),
            vec![Effect::BrowserCommand(BrowserCmd::Open("https://example.com".into()))]
        );
        assert_eq!(app.screen(), Screen::BrowserPage);

        assert!(tap(&mut app, &f, &i, Action::BrowserMenu).is_empty());
        assert!(tap(&mut app, &f, &i, Action::Open(Screen::BrowserHistory)).is_empty());
        assert_eq!(app.screen(), Screen::BrowserHistory);
        assert_eq!(
            tap(&mut app, &f, &i, Action::BrowserOpenHistory(0)),
            vec![Effect::BrowserCommand(BrowserCmd::Open("https://example.org/path".into()))]
        );
        assert_eq!(app.screen(), Screen::BrowserPage);

        // A bookmark can be taken out of its list.
        assert!(tap(&mut app, &f, &i, Action::BrowserMenu).is_empty());
        assert!(tap(&mut app, &f, &i, Action::Open(Screen::BrowserBookmarks)).is_empty());
        app.state.browser_bookmarks.push("https://example.com/two".into());
        app.refresh();
        assert!(tap(&mut app, &f, &i, Action::BrowserRemoveBookmark(0)).is_empty());
        assert_eq!(app.state.browser_bookmarks, ["https://example.com/two"]);
    }

    #[test]
    fn the_browser_menu_closes_on_an_outside_touch_and_with_back() {
        let (f, i) = (fonts(), info());
        let mut app = ready_browser(&f, &i);
        assert!(tap(&mut app, &f, &i, Action::BrowserMenu).is_empty());
        assert!(app.state.browser.menu);
        // Compose the sheet before touching it, as the loop does next tick.
        let _ = app.whole_frame(&f, &i);
        // The top of the page is under the scrim, not a menu row.
        app.touch(Touch::Down(W as f32 / 2.0, 80.0), &f, 0);
        app.touch(Touch::Up, &f, 0);
        assert!(!app.state.browser.menu, "a touch outside closes the sheet");

        assert!(tap(&mut app, &f, &i, Action::BrowserMenu).is_empty());
        assert!(app.state.browser.menu);
        assert!(app.act(Action::Back, 0).is_empty());
        assert_eq!(app.screen(), Screen::BrowserPage, "Back closes the sheet before the page");
        assert!(!app.state.browser.menu);
    }

    #[test]
    fn bottom_edge_swipe_backgrounds_the_browser_without_stopping_it() {
        let (f, i) = (fonts(), info());
        let mut app = ready_browser(&f, &i);
        let x = W as f32 / 2.0;
        let y = H as f32 - app.theme().m.dp(12.0);
        app.touch(Touch::Down(x, y), &f, 0);
        app.touch(Touch::Move(x, y - app.theme().m.dp(80.0)), &f, 16);
        app.touch(Touch::Up, &f, 16);
        assert_eq!(app.screen(), Screen::Home);
        assert_eq!(app.state.browser.phase, BrowserPhase::Ready);
        assert!(app.state.recents_open, "the swipe brings up the background cards");
        assert_eq!(app.state.recents.first().map(|recent| recent.screen), Some(Screen::BrowserPage));
        // Opening the browser again resumes the page instead of starting it over.
        assert!(tap(&mut app, &f, &i, Action::Open(Screen::BrowserPage)).is_empty());
        assert_eq!(app.screen(), Screen::BrowserPage);
    }

    #[test]
    fn back_from_the_cards_returns_to_the_running_browser() {
        let (f, i) = (fonts(), info());
        let mut app = ready_browser(&f, &i);
        let x = W as f32 / 2.0;
        let y = H as f32 - app.theme().m.dp(12.0);
        app.touch(Touch::Down(x, y), &f, 0);
        app.touch(Touch::Move(x, y - app.theme().m.dp(80.0)), &f, 16);
        app.touch(Touch::Up, &f, 16);
        assert!(app.state.recents_open);
        app.act(Action::Back, 32);
        assert_eq!(app.screen(), Screen::BrowserPage);
        assert!(!app.state.recents_open);
        assert!(app.state.recents.is_empty(), "the page in front is no longer in the cards");
        assert_eq!(app.state.browser.phase, BrowserPhase::Ready);
        let effects = app.act(Action::Back, 48);
        assert_eq!(app.screen(), Screen::Home);
        assert!(!app.state.recents_open);
        assert_eq!(app.state.recents.first().map(|recent| recent.screen), Some(Screen::BrowserPage), "the resumed browser stays in the cards");
        assert!(!effects.iter().any(|effect| matches!(effect, Effect::StopBrowser)), "the browser keeps running: {effects:?}");
        assert_eq!(app.state.browser.phase, BrowserPhase::Ready);
    }

    #[test]
    fn a_normal_counter_back_still_stops_the_browser() {
        let (f, i) = (fonts(), info());
        let mut app = ready_browser(&f, &i);
        let effects = app.act(Action::Back, 0);
        assert!(effects.contains(&Effect::StopBrowser), "a page that was not kept running closes: {effects:?}");
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.state.recents.is_empty());
    }

    #[test]
    fn a_browser_opened_from_the_popup_is_kept_without_an_up_swipe() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.wlan = Some(Wlan::default());
        app.act(Action::HomeGroup(HomeGroupId::Section(1)), 0);
        let _ = app.frame(&f, &i);
        let effects = tap(&mut app, &f, &i, Action::HomeGroupPick(Entry::Browser));
        assert!(effects.contains(&Effect::StartBrowser), "{effects:?}");
        assert_eq!(app.screen(), Screen::BrowserPage);
        app.state.browser.phase = BrowserPhase::Ready;
        let effects = app.act(Action::Back, 1000);
        assert_eq!(app.screen(), Screen::Home);
        assert_eq!(app.state.recents.first().map(|recent| recent.screen), Some(Screen::BrowserPage), "the pop-up browser is already a background task");
        assert!(!effects.iter().any(|effect| matches!(effect, Effect::StopBrowser)), "the browser keeps running: {effects:?}");
        assert_eq!(app.state.browser.phase, BrowserPhase::Ready);
        assert!(app.state.home_group.is_some(), "the pop-up remains under the browser");
    }

    #[test]
    fn clearing_the_cards_stops_a_background_browser() {
        let (f, i) = (fonts(), info());
        let mut app = ready_browser(&f, &i);
        let x = W as f32 / 2.0;
        let y = H as f32 - app.theme().m.dp(12.0);
        app.touch(Touch::Down(x, y), &f, 0);
        app.touch(Touch::Move(x, y - app.theme().m.dp(80.0)), &f, 16);
        app.touch(Touch::Up, &f, 16);
        assert!(app.state.recents_open);
        let effects = tap(&mut app, &f, &i, Action::RecentClear);
        assert!(effects.contains(&Effect::StopBrowser), "{effects:?}");
        assert_eq!(app.state.browser.phase, BrowserPhase::Idle);
        assert!(app.state.recents.is_empty());
        assert!(!app.state.recents_open);
    }

    #[test]
    fn browser_menu_opens_settings_and_changes_the_zoom() {
        let (f, i) = (fonts(), info());
        let mut app = ready_browser(&f, &i);
        assert!(tap(&mut app, &f, &i, Action::BrowserMenu).is_empty());
        assert!(tap(&mut app, &f, &i, Action::Open(Screen::BrowserSettings)).is_empty());
        assert_eq!(app.screen(), Screen::BrowserSettings);
        assert_eq!(
            tap(&mut app, &f, &i, Action::BrowserZoomIn),
            vec![Effect::BrowserCommand(BrowserCmd::SetZoom(125))]
        );
        assert_eq!(app.state.browser_zoom_percent, 125);
        assert_eq!(
            tap(&mut app, &f, &i, Action::BrowserZoomOut),
            vec![Effect::BrowserCommand(BrowserCmd::SetZoom(100))]
        );
        assert_eq!(app.state.browser_zoom_percent, 100);
        assert!(tap(&mut app, &f, &i, Action::BrowserPinchToggle).is_empty());
        assert!(!app.state.browser_pinch);
        assert!(tap(&mut app, &f, &i, Action::BrowserPinchToggle).is_empty());
        assert!(app.state.browser_pinch);
    }

    #[test]
    fn a_second_finger_maps_only_onto_the_browser_page() {
        let (f, i) = (fonts(), info());
        let app = ready_browser(&f, &i);
        let t = app.theme();
        let top = crate::pages::browser_view_y(&t);
        assert_eq!(browser_viewport_point(&t, 0.0, top), Some((0, 0)));
        assert_eq!(browser_viewport_point(&t, 0.0, top - 1.0), None);
        assert_eq!(browser_viewport_point(&t, -1.0, top + 10.0), None);
        let w = t.m.w as f32;
        let hidden = (top + w * FRAME_HEIGHT as f32 / FRAME_WIDTH as f32).min(t.m.h as f32);
        assert_eq!(browser_viewport_point(&t, 0.0, hidden), None);
    }

    #[test]
    fn browser_address_makes_urls_and_searches_like_the_wpe_browser() {
        assert_eq!(browser_address("example.com"), Some("https://example.com".into()));
        assert_eq!(browser_address("127.0.0.1:38999/start.html"), Some("https://127.0.0.1:38999/start.html".into()));
        assert_eq!(browser_address("localhost:8080/x"), Some("http://localhost:8080/x".into()));
        assert_eq!(browser_address("aera://start"), Some("aera://start".into()));
        assert_eq!(browser_address("https://example.org/a b"), Some("https://www.baidu.com/s?wd=https%3A%2F%2Fexample.org%2Fa+b".into()));
        assert_eq!(browser_address("你好"), Some("https://www.baidu.com/s?wd=%E4%BD%A0%E5%A5%BD".into()));
        assert_eq!(browser_address("  "), None);
    }

    #[test]
    fn browser_home_opens_the_wpe_start_page() {
        let (f, i) = (fonts(), info());
        let mut app = ready_browser(&f, &i);
        assert!(tap(&mut app, &f, &i, Action::BrowserMenu).is_empty());
        assert_eq!(
            tap(&mut app, &f, &i, Action::BrowserHome),
            vec![Effect::BrowserCommand(BrowserCmd::Open(BROWSER_HOME_URL.into()))]
        );
        assert!(!app.state.browser.menu);
    }

    #[test]
    fn a_card_page_stands_over_the_dimmed_page_below() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.wlan = Some(Wlan::default());
        let mut home = Canvas::new(W, H);
        app.compose(&mut home, &f, &i, "12:00", 0);
        tap(&mut app, &f, &i, Action::Open(Screen::Settings));
        assert_eq!(app.screen(), Screen::Settings);
        let card = app.sheet_card().expect("a page over Home is a card");
        let mut out = Canvas::new(W, H);
        app.compose(&mut out, &f, &i, "12:00", 0);
        let keep = (135.0f32 / 255.0 * 256.0).round() as u32;
        let t = app.full_theme();
        let (x, y) = (W / 2, card.y as u32 - t.m.dp(20.0) as u32);
        let at = |c: &Canvas| c.data[((y * W + x) * 4) as usize] as u32;
        assert_eq!(at(&out), (at(&home) * keep) >> 8, "the page under the card is dimmed once");
        // The close button in the header puts it away.
        let (x, y) = app
            .card_header_hits()
            .into_iter()
            .find(|(_, action)| *action == Action::Back)
            .expect("the card has its close button")
            .0
            .centre();
        app.touch(Touch::Down(x, y), &f, 0);
        app.touch(Touch::Up, &f, 0);
        assert_eq!(app.screen(), Screen::Home);
    }

    #[test]
    fn a_card_page_uses_the_more_tools_card_geometry() {
        let (f, i) = (fonts(), info());
        let mut home = App::new(Screen::Home, W, H, PPD);
        home.act(Action::HomeGroup(crate::app::HomeGroupId::More), 0);
        let frame = home.frame(&f, &i);
        let menu = frame.menu.as_ref().expect("More tools opens its card");
        let tools = menu
            .hits
            .iter()
            .find(|h| h.action == Action::HomeGroup(crate::app::HomeGroupId::More))
            .expect("the card's own area")
            .rect;
        let mut app = App::new(Screen::Home, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::Settings));
        let card = app.sheet_card().expect("a page over Home is a card");
        assert_eq!(card.rect(), tools, "pages use the home pop-up's card");
    }

    #[test]
    fn browser_back_gesture_goes_through_history_before_exiting() {
        let (f, i) = (fonts(), info());
        let mut app = ready_browser(&f, &i);
        app.state.browser.can_back = true;
        assert_eq!(app.act(Action::Back, 0), vec![Effect::BrowserCommand(BrowserCmd::Back)]);
        assert_eq!(app.screen(), Screen::BrowserPage, "history back keeps the browser open");
        app.state.browser.web_keyboard = true;
        assert!(app.act(Action::Back, 0).is_empty());
        assert!(!app.state.browser.web_keyboard, "back closes the page keyboard before history");
        assert_eq!(app.screen(), Screen::BrowserPage);
        app.state.browser.can_back = false;
        assert_eq!(tap(&mut app, &f, &i, Action::BrowserExit), vec![Effect::StopBrowser]);
        assert_eq!(app.screen(), Screen::Home, "the close button still stops the browser");
    }
}
