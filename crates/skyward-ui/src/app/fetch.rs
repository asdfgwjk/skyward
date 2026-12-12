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
}
