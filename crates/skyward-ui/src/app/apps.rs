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
    pub icon: Option<crate::appicon::AppIcon>,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn the_application_list_can_scroll_to_its_last_app() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::DataApps, W, H, PPD);
        let rows: Vec<AppRow> = (0..24)
            .map(|k| AppRow {
                package: format!("com.example.long.package.name.{k}"),
                dir: format!("/data/app/~~{}==/com.example.long.package.name.{k}-{}==/base.apk", "a".repeat(64), "b".repeat(64)),
                size: 1_000_000,
                installed: 0,
                updated: 0,
                system: false,
                disabled: false,
                icon: None,
            })
            .collect();
        app.set_apps(false, Ok(rows));
        let t = app.theme();
        let fr = app.frame(&f, &i);
        assert!(fr.rows.is_some(), "the app rows are drawn a row at a time");
        assert!(fr.hits.iter().any(|h| h.action == Action::Open(Screen::SystemApps)), "the system apps switch is on the page");
        let height = fr.height(&t);
        let last = fr
            .hits
            .iter()
            .rev()
            .find(|h| matches!(h.action, Action::OpenDataApp(_)))
            .expect("the app rows");
        assert!(last.rect.y > t.m.h as f32, "the list is taller than a screen");
        assert!(
            last.rect.y + last.rect.h <= height,
            "the page reaches the last app: last at {}, page {height}",
            last.rect.y + last.rect.h
        );
    }
}
