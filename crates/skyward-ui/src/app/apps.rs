//! The applications the data partition holds and the ones the system came
//! with, as the app pages list them.

use super::*;

/// One application, as the pages list it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppRow {
    pub package: String,
    /// The name the APK gives itself, or the package where it gives none.
    pub label: String,
    pub dir: String,
    pub size: u64,
    pub installed: i64,
    pub updated: i64,
    pub system: bool,
    pub disabled: bool,
    pub icon: Option<crate::appicon::AppIcon>,
}

impl AppRow {
    /// The short name the row shows: the name the APK gives itself, or the
    /// package where it gives none.
    pub fn label(&self) -> &str {
        &self.label
    }
}

/// The install and update times `/data/system/packages.xml` records for
/// each package, in Unix seconds: `first-install-time` and
/// `last-update-time` where a build writes the long names, or the package
/// manager's older hexadecimal `it` and `ut`, which are milliseconds.
pub fn install_times(xml: &str) -> std::collections::BTreeMap<String, (i64, i64)> {
    let mut out = std::collections::BTreeMap::new();
    for chunk in xml.split("<package ").skip(1) {
        let Some(end) = chunk.find('>') else { continue };
        let head = &chunk[..end];
        let field = |name: &str| -> Option<&str> {
            let at = head.find(&format!("{name}=\""))?;
            let rest = &head[at + name.len() + 2..];
            let close = rest.find('"')?;
            Some(&rest[..close])
        };
        let Some(name) = field("name") else { continue };
        let first = field("first-install-time")
            .and_then(parse_time)
            .filter(|v| *v > 0)
            .or_else(|| field("it").and_then(parse_hex))
            .unwrap_or(0);
        let last = field("last-update-time")
            .and_then(parse_time)
            .filter(|v| *v > 0)
            .or_else(|| field("ut").and_then(parse_hex))
            .unwrap_or(0);
        out.insert(name.to_string(), (seconds(first), seconds(last)));
    }
    out
}

fn seconds(value: i64) -> i64 {
    if value > 100_000_000_000 {
        value / 1000
    } else {
        value
    }
}

fn parse_time(value: &str) -> Option<i64> {
    value.parse::<i64>().ok().or_else(|| parse_hex(value))
}

fn parse_hex(value: &str) -> Option<i64> {
    i64::from_str_radix(value.strip_prefix("0x").unwrap_or(value), 16).ok()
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
    fn package_times_are_read_in_seconds() {
        let xml = r#"<packages>
            <package name="com.example.one" it="18f2c1a4c11" ut="18f2c1a4c11" />
            <package name="com.example.two" first-install-time="1763000000000" last-update-time="1763100000000" />
            <package name="com.example.three" />
        </packages>"#;
        let times = install_times(xml);
        assert_eq!(times["com.example.one"], (0x18f2c1a4c11 / 1000, 0x18f2c1a4c11 / 1000));
        assert_eq!(times["com.example.two"], (1_763_000_000, 1_763_100_000));
        assert_eq!(times["com.example.three"], (0, 0));
    }

    #[test]
    fn the_application_list_can_scroll_to_its_last_app() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::DataApps, W, H, PPD);
        let rows: Vec<AppRow> = (0..24)
            .map(|k| AppRow {
                package: format!("com.example.long.package.name.{k}"),
                label: format!("Application {k}"),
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
