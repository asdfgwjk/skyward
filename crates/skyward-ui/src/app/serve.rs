//! The wireless file transfer: a folder offered to the network over HTTP,
//! as the page shows it.

use super::*;

/// How the file service stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Serving {
    #[default]
    Off,
    /// Serving `root`, reachable at `at`.
    Running { root: String, at: String },
    Failed(String),
}

impl App {
    pub fn serve_started(&mut self, root: String, at: String) {
        self.state.serve = Serving::Running { root, at };
        self.refresh();
    }

    pub fn serve_failed(&mut self, why: String) {
        self.state.serve = Serving::Failed(why);
        self.refresh();
    }

    pub fn serve_stopped(&mut self) {
        self.state.serve = Serving::Off;
        self.refresh();
    }
}
