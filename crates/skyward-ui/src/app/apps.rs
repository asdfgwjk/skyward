//! The applications the data partition holds and the ones the system came
//! with, as the app pages list them.

use super::*;

/// One application, as the pages list it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppRow {
    pub package: String,
    pub dir: String,
    pub size: u64,
    pub installed: i64,
    pub updated: i64,
    pub system: bool,
    pub disabled: bool,
}

impl AppRow {
    /// The short name the row shows: the package, which is what the pages
    /// can read without opening the APK.
    pub fn label(&self) -> &str {
        &self.package
    }
}

impl App {
    pub fn set_apps(&mut self, system: bool, result: Result<Vec<AppRow>, String>) {
        if system {
            self.state.system_apps = Some(result);
        } else {
            self.state.data_apps = Some(result);
        }
        self.refresh();
    }

    pub fn app_opened(&mut self, app: AppRow) {
        self.state.app_open = Some(app);
        self.state.app_armed = false;
        self.refresh();
    }

    pub fn app_closed(&mut self) {
        self.state.app_open = None;
        self.state.app_armed = false;
        self.refresh();
    }

    pub fn app_exported(&mut self, result: Result<String, String>, now: u64) {
        match result {
            Ok(path) => self.say(&format!("APK 已导出到 {path}"), now),
            Err(why) => self.say(&why, now),
        }
    }

    pub fn app_removed(&mut self, result: Result<(), String>, now: u64) {
        let l = self.state.lang;
        match result {
            Ok(()) => {
                self.state.app_open = None;
                self.state.data_apps = None;
                self.say(l.among("已卸载", "已卸載", "Uninstalled"), now);
            }
            Err(why) => self.say(&format!("{}：{why}", l.among("卸载失败", "卸載失敗", "Couldn't uninstall")), now),
        }
        self.refresh();
    }

    pub fn app_toggled(&mut self, result: Result<(), String>, now: u64) {
        match result {
            Ok(()) => {
                self.state.app_open = None;
                self.state.data_apps = None;
                self.state.system_apps = None;
                self.say("已排队，安装系统重启后生效", now);
            }
            Err(why) => self.say(&why, now),
        }
        self.refresh();
    }
}
