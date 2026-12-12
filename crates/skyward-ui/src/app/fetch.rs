//! Fetching one file from an address typed on the download page, as the
//! page shows how far it has come.

use super::*;

/// How the fetch stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Fetch {
    #[default]
    Off,
    Running { done: u64, total: Option<u64> },
    Done { path: String, bytes: u64 },
    Failed(String),
}

impl App {
    pub fn fetch_started(&mut self) {
        self.state.fetch = Fetch::Running { done: 0, total: None };
        self.refresh();
    }

    pub fn fetch_progress(&mut self, done: u64, total: Option<u64>) {
        let same = match self.state.fetch {
            Fetch::Running { done: was, total: was_total } => was == done && was_total == total,
            _ => false,
        };
        if same {
            return;
        }
        self.state.fetch = Fetch::Running { done, total };
        self.refresh();
    }

    pub fn fetch_ended(&mut self, result: Result<(String, u64), String>) {
        self.state.fetch = match result {
            Ok((path, bytes)) => Fetch::Done { path, bytes },
            Err(why) => Fetch::Failed(why),
        };
        self.refresh();
    }

    pub fn fetch_stopped(&mut self) {
        self.state.fetch = Fetch::Off;
        self.refresh();
    }

    /// Take the first line of `text` that holds something as the address to
    /// fetch, as the file a computer put the link in holds it.
    pub fn fetch_link_from(&mut self, text: &str, now: u64) {
        let url = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("").to_string();
        let said = match url.is_empty() {
            true => self.state.lang.among("文件里没有链接", "檔案裡沒有連結", "The file holds no link").to_string(),
            false => {
                self.state.fetch_url = url;
                self.state.lang.among("已从文件读入链接", "已從檔案讀入連結", "The link was taken from the file").to_string()
            }
        };
        self.say(&said, now);
        self.refresh();
    }
}
