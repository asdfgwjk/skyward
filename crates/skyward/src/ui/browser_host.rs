//! The WPE browser's runtime and session, as the pages' loop runs them: the
//! bundle is fetched and unpacked behind the browser prompt where it is not
//! already verified, then the launcher is opened over the pages.

use super::*;
use skyward_ui::app::Action;

/// The rows a failed WPE browser offer: try again, close, or fall back to
/// the page browser this phone had before. The last is a working browser
/// even where the PD2031 runtime's graphics stack does not fit.
fn failure_rows(again: skyward_ui::lang::Text) -> Vec<Vec<(skyward_ui::lang::Text, Action)>> {
    use skyward_ui::lang::tri;
    vec![
        vec![(again, Action::BrowserRetry), (tri("关闭", "關閉", "Close"), Action::BrowserCancel)],
        vec![(
            tri("旧浏览器", "舊瀏覽器", "Legacy browser"),
            Action::Open(skyward_ui::app::Screen::Web),
        )],
    ]
}

impl Pages<'_> {
    /// Start the WPE browser: where the bundle already stands verified it
    /// launches at once; where it does not, the bundle is downloaded and
    /// unpacked behind its prompt first, and the browser follows.
    pub(super) fn start_browser(&mut self, now: u64) -> Result<()> {
        use skyward_ui::app::Action;
        use skyward_ui::lang::{Text, tri};
        if self.wpe_browser.is_some() {
            return Ok(());
        }
        // GStreamer's downloadbuffer makes its temporary file under
        // /var/tmp, which recovery has not got. Make the folders before
        // the launcher and its WebProcess start.
        let _ = std::fs::create_dir_all("/var/tmp");
        let _ = std::fs::create_dir_all("/data/wpe/tmp");
        if let Some(w) = &self.wpe_worker {
            if w.worker.ended() {
                self.wpe_worker = None;
            } else if w.cancelling {
                self.app.report(
                    self.app.state.lang.pick(tri(
                        "正在取消 WPE 浏览器，请稍候",
                        "正在取消 WPE 瀏覽器，請稍候",
                        "Cancelling the WPE browser, please wait",
                    )),
                    now,
                );
                return Ok(());
            } else {
                return Ok(());
            }
        }
        // The marker naming this manifest's archive, with the launcher and
        // helper runnable, is the whole check: a verified bundle is never
        // downloaded again.
        if crate::wpe_test::verified(Path::new(crate::wpe_test::ROOT), &crate::wpe_test::MANIFEST) {
            crate::wpe_test::cleanup_temporary();
            self.wpe_temp_confirms = 0;
            self.launch_browser(now, None, Path::new(crate::wpe_test::ROOT).to_path_buf());
            return Ok(());
        }
        let data_ok = crate::wpe_test::data_writable();
        if !data_ok && crate::wpe_test::verified(Path::new(crate::wpe_test::TMP_ROOT), &crate::wpe_test::MANIFEST) {
            self.wpe_temp_confirms = 0;
            self.launch_browser(now, None, Path::new(crate::wpe_test::TMP_ROOT).to_path_buf());
            return Ok(());
        }
        // Downloading into the temporary folder (RAM, gone at reboot, ~51 MB
        // down and ~200 MB unpacked) needs two explicit confirmations before
        // a byte comes down.
        if !data_ok && self.wpe_temp_confirms < 2 {
            self.show_temp_confirm(now);
            return Ok(());
        }
        let temporary = !data_ok;
        self.wpe_temp_confirms = 0;
        let worker = match crate::wpe_test::Worker::start(&self.servers) {
            Ok(worker) => worker,
            Err(e) => {
                let _ = skyward_sys::kmsg(&format!("the WPE download work did not start: {e:#}"));
                self.app.report(
                    self.app.state.lang.pick(tri(
                        "WPE 浏览器启动失败",
                        "WPE 瀏覽器啟動失敗",
                        "The WPE browser did not start",
                    )),
                    now,
                );
                return Ok(());
            }
        };
        self.wpe_worker = Some(WpeWork {
            worker,
            cancelling: false,
            phase: crate::wpe_test::Phase::Checking,
            index: 0,
            total_chunks: crate::wpe_test::MANIFEST.chunks.len(),
            done: 0,
            total: 0,
            temporary,
        });
        let title: Text = tri("WPE 浏览器", "WPE 瀏覽器", "WPE browser");
        let rows: Vec<Vec<(Text, Action)>> = vec![vec![(tri("取消", "取消", "Cancel"), Action::BrowserCancel)]];
        self.app.show_browser_prompt(title, self.wpe_body(), rows, now);
        Ok(())
    }

    /// One of the two confirmations before the bundle downloads into the
    /// temporary folder: the first says what temporary means, the second
    /// asks again plainly. Cancel at either step downloads nothing.
    pub(super) fn show_temp_confirm(&mut self, now: u64) {
        use skyward_ui::app::Action;
        use skyward_ui::lang::{Text, tri};
        let lang = self.app.state.lang;
        let (title, body, yes): (Text, String, Text) = if self.wpe_temp_confirms == 0 {
            (
                tri("下载到临时文件夹？", "下載到臨時資料夾？", "Download to the temporary folder?"),
                lang.pick(tri(
                    "/data 还不能解密，浏览器包可以下载到临时文件夹（内存）里使用。\n约下载 51 MB、解压后约 200 MB 占内存，重启后消失、需重新下载；浏览器设置仍会保存。\n要继续吗？",
                    "/data 還不能解密，瀏覽器包可以下載到臨時資料夾（記憶體）裡使用。\n約下載 51 MB、解壓後約 200 MB 佔記憶體，重新啟動後消失、需重新下載；瀏覽器設定仍會儲存。\n要繼續嗎？",
                    "/data cannot be decrypted yet, so the browser bundle can download into the temporary folder (RAM).\nAbout 51 MB down and 200 MB unpacked in memory, gone at reboot; browser settings still persist.\nContinue?",
                ))
                .to_string(),
                tri("继续", "繼續", "Continue"),
            )
        } else {
            (
                tri("再次确认", "再次確認", "Confirm again"),
                lang.pick(tri(
                    "确认把浏览器包下载到临时文件夹？\n这会占用约 200 MB 内存，重启后消失。",
                    "確認把瀏覽器包下載到臨時資料夾？\n這會佔用約 200 MB 記憶體，重新啟動後消失。",
                    "Really download the browser bundle into the temporary folder?\nIt takes about 200 MB of RAM and is gone at reboot.",
                ))
                .to_string(),
                tri("确认下载", "確認下載", "Download"),
            )
        };
        let rows = vec![vec![
            (yes, Action::BrowserTempConfirm),
            (tri("取消", "取消", "Cancel"), Action::BrowserCancel),
        ]];
        self.app.show_browser_prompt(title, body, rows, now);
    }

    /// Launch the browser session on the verified bundle and put it over the
    /// pages. A launch that fails — a vendor graphics library gone, a FIFO
    /// that will not make — is said in the prompt with a retry, never faked.
    pub(super) fn launch_browser(&mut self, now: u64, start_url: Option<&str>, root: std::path::PathBuf) {
        use skyward_ui::lang::{Text, tri};
        self.app.close_browser_prompt(now);
        self.app.keys_off();
        let (w, h) = (self.screen.w, self.screen.h);
        let px_per_dp = self.cfg.display.density as f32 / 160.0;
        let prefs = crate::wpe_browser::BrowserPrefs {
            zoom_percent: self.app.state.browser_zoom_percent,
            pinch: self.app.state.browser_pinch,
            desktop: self.app.state.browser_desktop,
        };
        self.wpe_root = root.clone();
        let library = crate::wpe_browser_ui::BrowserLibrary {
            bookmarks: self.app.state.browser_bookmarks.clone(),
            history: self.app.state.browser_history.clone(),
        };
        match crate::wpe_browser_ui::Browser::launch(&root, w, h, px_per_dp, self.app.state.lang, prefs, library, start_url) {
            Ok(browser) => {
                let _ = skyward_sys::kmsg("the WPE browser session is open");
                self.wpe_browser = Some(browser);
                self.wpe_overlay = false;
                self.wpe_toast = false;
            }
            Err(e) => {
                let _ = skyward_sys::kmsg(&format!("the WPE browser did not launch: {e:#}"));
                let title: Text = tri("浏览器启动失败", "瀏覽器啟動失敗", "The browser did not start");
                let body = self.app.state.lang.among(
                    format!("WPE 浏览器没能启动：\n{e:#}\n日志：{}/run.log", root.display()),
                    format!("WPE 瀏覽器沒能啟動：\n{e:#}\n日誌：{}/run.log", root.display()),
                    format!("The WPE browser could not start:\n{e:#}\nLog: {}/run.log", root.display()),
                );
                let rows = failure_rows(tri("重试", "重試", "Retry"));
                self.app.show_browser_prompt(title, body, rows, now);
            }
        }
    }

    /// Take what the WPE browser told: choices and saved addresses it
    /// changed, a relaunch it asked for, its end, and a crash it has to
    /// report.
    pub(super) fn browser_told(&mut self, now: u64) -> Result<()> {
        use crate::wpe_browser_ui::Outcome;
        use skyward_ui::lang::{Text, tri};
        // Saved and visited addresses go into the pages' state, where the
        // settings keeper writes them out.
        if let Some(library) = self.wpe_browser.as_mut().and_then(|b| b.take_library()) {
            self.app.state.browser_bookmarks = library.bookmarks;
            self.app.state.browser_history = library.history;
        }
        // The menu's recording row asks the pages to start or stop.
        if let Some(on) = self.wpe_browser.as_mut().and_then(|b| b.take_record_toggle()) {
            let fx = if on { Effect::RecordStart } else { Effect::RecordStop };
            let _ = self.effect(fx, now)?;
        }
        // Tell the menu what the pages' recorder is doing (it may have been
        // started, paused or stopped from its own controls too).
        let (recording, paused, elapsed) =
            (self.recorder.is_some(), self.app.state.record.paused, self.app.state.record.elapsed.clone());
        if let Some(browser) = &mut self.wpe_browser {
            browser.set_recording(recording, paused, &elapsed);
        }
        // Choices changed in the browser's settings sheet go into the
        // pages' state, where the settings keeper writes them out.
        if let Some(prefs) = self.wpe_browser.as_mut().and_then(|b| b.take_prefs()) {
            self.app.state.browser_zoom_percent = prefs.zoom_percent;
            self.app.state.browser_pinch = prefs.pinch;
            self.app.state.browser_desktop = prefs.desktop;
        }
        // Zoom/desktop changed: relaunch on the same page with the new
        // choices; the launcher reads them from its environment at spawn.
        if let Some(url) = self.wpe_browser.as_mut().and_then(|b| b.take_restart()) {
            self.wpe_browser = None;
            self.wpe_overlay = false;
            self.wpe_toast = false;
            let _ = skyward_sys::kmsg("the WPE browser relaunches for new zoom/desktop choices");
            let root = self.wpe_root.clone();
            self.launch_browser(now, Some(&url), root);
            return Ok(());
        }
        let outcome = match self.wpe_browser.as_mut() {
            Some(browser) => browser.poll(now),
            None => return Ok(()),
        };
        // History can have taken the page this tick: keep it before the
        // session is dropped on close or a crash.
        if let Some(library) = self.wpe_browser.as_mut().and_then(|b| b.take_library()) {
            self.app.state.browser_bookmarks = library.bookmarks;
            self.app.state.browser_history = library.history;
        }
        match outcome {
            Outcome::Standing => {}
            Outcome::Closed => {
                self.wpe_browser = None;
                self.wpe_overlay = false;
                self.wpe_toast = false;
                let _ = skyward_sys::kmsg("the WPE browser session is closed");
                self.app.refresh();
            }
            Outcome::Crashed(why) => {
                self.wpe_browser = None;
                self.wpe_overlay = false;
                self.wpe_toast = false;
                let _ = skyward_sys::kmsg(&format!("the WPE browser crashed: {why}"));
                self.app.refresh();
                let title: Text = tri("浏览器已退出", "瀏覽器已退出", "The browser exited");
                let rows = failure_rows(tri("重新打开", "重新打開", "Reopen"));
                self.app.show_browser_prompt(title, why, rows, now);
            }
        }
        Ok(())
    }

    /// The WPE prompt's body, from the progress the work last reported.
    fn wpe_body(&self) -> String {
        use crate::wpe_test::Phase;
        use skyward_ui::lang::tri;
        let Some(w) = &self.wpe_worker else {
            return String::new();
        };
        let lang = self.app.state.lang;
        let pct = (w.done * 100).checked_div(w.total).unwrap_or(0).min(100);
        match w.phase {
            Phase::Checking => lang
                .pick(tri(
                    "正在检查 /data 和已下载的部分…",
                    "正在檢查 /data 和已下載的部分…",
                    "Checking /data and what is already downloaded…",
                ))
                .to_string(),
            Phase::Downloading => lang.among(
                format!(
                    "正在通过 WiFi 下载 WPE 浏览器包{}（已完成分块 {}/{}）\n已下载 {} / {} 字节（{}%）",
                    if w.temporary { "到临时文件夹（重启后需重新下载）" } else { "" },
                    w.index, w.total_chunks, w.done, w.total, pct
                ),
                format!(
                    "正在透過 WiFi 下載 WPE 瀏覽器包（已完成分塊 {}/{}）\n已下載 {} / {} 位元組（{}%）",
                    w.index, w.total_chunks, w.done, w.total, pct
                ),
                format!(
                    "Downloading the WPE browser bundle over WiFi ({} of {} chunks done)\n{} / {} bytes ({}%)",
                    w.index, w.total_chunks, w.done, w.total, pct
                ),
            ),
            Phase::Assembling => lang.among(
                format!("正在拼装并校验 WPE 浏览器包…\n{} / {} 字节（{}%）", w.done, w.total, pct),
                format!("正在拼裝並校驗 WPE 瀏覽器包…\n{} / {} 位元組（{}%）", w.done, w.total, pct),
                format!("Assembling and checking the WPE bundle…\n{} / {} bytes ({}%)", w.done, w.total, pct),
            ),
            Phase::Extracting => lang.among(
                format!(
                    "正在解压到{}…\n{} / {} 字节（{}%）",
                    if w.temporary { "临时文件夹" } else { "/data/wpe" },
                    w.done, w.total, pct
                ),
                format!("正在解壓到 /data/wpe…\n{} / {} 位元組（{}%）", w.done, w.total, pct),
                format!("Unpacking to /data/wpe…\n{} / {} bytes ({}%)", w.done, w.total, pct),
            ),
        }
    }

    /// Take what the WPE download work told, and act on it: rewrite the
    /// prompt as it moves, launch the browser when the bundle stands
    /// verified, and say why it could not be had when it ends any other way.
    pub(super) fn wpe_told(&mut self, now: u64) -> Result<()> {
        use crate::wpe_test::{End, Event};
        use skyward_ui::app::Action;
        use skyward_ui::lang::{Text, tri};
        let told = self.wpe_worker.as_ref().map(|w| w.worker.events()).unwrap_or_default();
        let mut ended: Option<End> = None;
        for ev in told {
            match ev {
                Event::Progress {
                    phase,
                    index,
                    total_chunks,
                    done,
                    total,
                } => {
                    if let Some(w) = self.wpe_worker.as_mut() {
                        w.phase = phase;
                        w.index = index;
                        w.total_chunks = total_chunks;
                        w.done = done;
                        w.total = total;
                    }
                    if self.app.browser_prompt_open() {
                        self.app.set_browser_prompt_body(self.wpe_body());
                    }
                }
                Event::Ended(end) => ended = Some(end),
            }
        }
        let Some(end) = ended else { return Ok(()) };
        // The work is over: the worker goes, whatever the ending, and the
        // prompt with it. Dropping the worker waits for its thread, which
        // has already told its end.
        self.wpe_worker = None;
        self.app.close_browser_prompt(now);
        let retry_rows = |again: Text| -> Vec<Vec<(Text, Action)>> { failure_rows(again) };
        match end {
            End::Ready(root) => self.launch_browser(now, None, root),
            End::Cancelled => {}
            End::NoNetwork => {
                let title: Text = tri("没有网络", "沒有網路", "No network");
                let body = self
                    .app
                    .state
                    .lang
                    .pick(tri(
                        "未连接 WiFi，无法下载 WPE 浏览器包。\n请连接 WiFi 后重试。",
                        "未連接 WiFi，無法下載 WPE 瀏覽器包。\n請連接 WiFi 後重試。",
                        "WiFi is not joined, so the WPE browser bundle cannot be downloaded.\nJoin WiFi and try again.",
                    ))
                    .to_string();
                let rows = retry_rows(tri("重试", "重試", "Retry"));
                self.app.show_browser_prompt(title, body, rows, now);
            }
            End::NoSpace { needed, free, temporary } => {
                let title: Text = tri("空间不足", "空間不足", "Not enough room");
                let needed_mb = needed / 1_000_000;
                let free_mb = free / 1_000_000;
                let body = self.app.state.lang.among(
                    if temporary {
                        format!(
                            "临时文件夹（内存）空间不足：还需要约 {needed_mb} MB，只剩约 {free_mb} MB。\n请先解密 /data，或重启释放内存后重试。"
                        )
                    } else {
                        format!(
                            "/data 空间不足：还需要约 {needed_mb} MB，只剩约 {free_mb} MB。\nWPE 浏览器包解压后约 200 MB，下载峰值超过 200 MB，请先清理空间再重试。"
                        )
                    },
                    format!(
                        "/data 空間不足：還需要約 {needed_mb} MB，只剩約 {free_mb} MB。\nWPE 瀏覽器包解壓後約 200 MB，下載峰值超過 200 MB，請先清理空間再重試。"
                    ),
                    format!(
                        "/data has too little room: about {needed_mb} MB more are needed and about {free_mb} MB are free.\nThe WPE bundle unpacks to about 200 MB and peaks past 200 MB while downloading; free some room and try again."
                    ),
                );
                let rows = retry_rows(tri("重试", "重試", "Retry"));
                self.app.show_browser_prompt(title, body, rows, now);
            }
            End::DataNotReady(why) => {
                let title: Text = tri("/data 还不能用", "/data 還不能用", "/data is not ready");
                let body = self.app.state.lang.among(
                    format!("WPE 浏览器包要放在 /data 里，但现在还不能写：\n{why}\n请先解密 /data 后重试。"),
                    format!("WPE 瀏覽器包要放在 /data 裡，但現在還不能寫：\n{why}\n請先解密 /data 後重試。"),
                    format!("The WPE bundle lives on /data, which cannot be written yet:\n{why}\nDecrypt /data and try again."),
                );
                let rows = retry_rows(tri("重试", "重試", "Retry"));
                self.app.show_browser_prompt(title, body, rows, now);
            }
            End::Failed(why) => {
                let title: Text = tri("WPE 浏览器包下载失败", "WPE 瀏覽器包下載失敗", "The WPE bundle download failed");
                let body = self.app.state.lang.among(
                    format!("WPE 浏览器包没能下载完成：\n{why}\n已下载并校验的分块会保留，重试会续传。"),
                    format!("WPE 瀏覽器包沒能下載完成：\n{why}\n已下載並校驗的分塊會保留，重試會續傳。"),
                    format!("The WPE bundle could not be downloaded:\n{why}\nVerified chunks are kept, so a retry resumes."),
                );
                let rows = retry_rows(tri("重试", "重試", "Retry"));
                self.app.show_browser_prompt(title, body, rows, now);
            }
        }
        Ok(())
    }

    /// Stop the WPE download work and put its prompt away. The worker is not
    /// dropped here: its thread may be in a network read or a launcher run,
    /// and dropping it waits for that. It goes once it tells its end.
    pub(super) fn cancel_browser_work(&mut self, now: u64) {
        self.wpe_temp_confirms = 0;
        if let Some(w) = self.wpe_worker.as_mut() {
            w.worker.stop();
            w.cancelling = true;
        }
        self.app.close_browser_prompt(now);
    }

    /// Try the WPE browser again, after a failure or a crash.
    pub(super) fn retry_browser(&mut self, now: u64) -> Result<()> {
        self.app.close_browser_prompt(now);
        self.start_browser(now)
    }
}
