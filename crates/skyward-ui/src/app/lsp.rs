//! The modules LSPosed loads, as its own configuration names them: the
//! package each is installed from, and whether the next start loads it.
//!
//! LSPosed keeps that in a database under `/data/adb/lspd/config`, which its
//! daemon reads at each start. A recovery is where a module that keeps the
//! system from starting is turned off, so this reads the list, asks for a
//! module to be turned over, and says why where one was not.

use super::*;

impl App {
    /// The modules as LSPosed's own configuration names them.
    pub fn lsp_read(&mut self, modules: Vec<LspModule>) {
        self.state.lsp = modules;
        self.state.lsp_note = None;
        self.refresh();
    }

    /// The modules could not be read, and why: the page says so rather than
    /// showing a list that would be out of date.
    pub fn lsp_failed(&mut self, why: String) {
        self.state.lsp.clear();
        self.state.lsp_note = Some(why);
        self.refresh();
    }

    /// Turn the module at `at` over in LSPosed's own configuration. The list
    /// waits for the write: a module is only ever shown turned over once it
    /// has been.
    pub(super) fn lsp_toggle(&self, at: usize) -> Vec<Effect> {
        let Some(module) = self.state.lsp.get(at) else {
            return Vec::new();
        };
        vec![Effect::LspEnable {
            package: module.package.clone(),
            enabled: !module.enabled,
        }]
    }

    /// The module `package` was turned over: the list says so where the row
    /// already stands, so that nothing moves under the finger that turned it.
    pub fn lsp_turned(&mut self, package: String, enabled: bool) {
        if let Some(module) = self.state.lsp.iter_mut().find(|m| m.package == package) {
            module.enabled = enabled;
        }
        self.state.lsp_note = None;
        self.refresh();
    }

    /// A module was not turned over, and why: the page says so, and the list
    /// stays as it was, since nothing was written.
    pub fn lsp_toggle_failed(&mut self, why: String) {
        self.state.lsp_note = Some(why);
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{H, PPD, W, fonts, info};

    fn two() -> Vec<LspModule> {
        vec![
            LspModule {
                package: "com.example.alpha".into(),
                label: Some("Alpha".into()),
                enabled: true,
            },
            LspModule {
                package: "com.example.beta".into(),
                label: None,
                enabled: false,
            },
            LspModule {
                package: "com.example.gamma".into(),
                label: None,
                enabled: false,
            },
        ]
    }

    #[test]
    fn the_root_manager_opens_lsposeds_list() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Root, W, H, PPD);
        let frame = app.frame(&f, &i);
        assert!(
            frame.hits.iter().any(|h| h.action == Action::Open(Screen::Lsp)),
            "the LSPosed row lives in the root manager"
        );
        let mut modules = App::new(Screen::Modules, W, H, PPD);
        let frame = modules.frame(&f, &i);
        assert!(
            !frame.hits.iter().any(|h| h.action == Action::Open(Screen::Lsp)),
            "LSPosed is moved, not repeated on the old modules page"
        );
    }

    #[test]
    fn a_failure_is_said_until_a_list_comes() {
        let mut app = App::new(Screen::Lsp, W, H, PPD);
        app.lsp_failed("the configuration could not be read".into());
        assert!(
            app.state.lsp.is_empty(),
            "no list that would be out of date"
        );
        assert_eq!(
            app.state.lsp_note.as_deref(),
            Some("the configuration could not be read")
        );
        app.lsp_read(two());
        assert!(
            app.state.lsp_note.is_none(),
            "a list that came says so no longer"
        );
        assert_eq!(app.state.lsp.len(), 3);
    }

    #[test]
    fn turning_one_over_asks_for_it_and_waits_for_the_write() {
        let mut app = App::new(Screen::Lsp, W, H, PPD);
        app.lsp_read(two());
        assert_eq!(
            app.lsp_toggle(0),
            [Effect::LspEnable {
                package: "com.example.alpha".into(),
                enabled: false
            }]
        );
        assert!(
            app.state.lsp[0].enabled,
            "a module is not turned over until it is"
        );
        assert_eq!(
            app.lsp_toggle(1),
            [Effect::LspEnable {
                package: "com.example.beta".into(),
                enabled: true
            }]
        );
        assert_eq!(
            app.lsp_toggle(2),
            [Effect::LspEnable {
                package: "com.example.gamma".into(),
                enabled: true
            }],
            "every module is switchable, which is the row it is given"
        );
        assert!(
            app.lsp_toggle(9).is_empty(),
            "but not one the list does not hold"
        );
    }

    #[test]
    fn a_turn_that_did_not_go_is_said_and_leaves_the_list_as_it_was() {
        let mut app = App::new(Screen::Lsp, W, H, PPD);
        app.lsp_read(two());
        app.lsp_toggle_failed("the configuration could not be written".into());
        assert_eq!(
            app.state.lsp.len(),
            3,
            "nothing marked turned over that was not"
        );
        assert!(app.state.lsp[0].enabled);
        assert_eq!(
            app.state.lsp_note.as_deref(),
            Some("the configuration could not be written")
        );
        app.lsp_turned("com.example.alpha".into(), false);
        assert!(
            !app.state.lsp[0].enabled,
            "the one that was turned over says so"
        );
        assert!(
            app.state.lsp_note.is_none(),
            "and what did not go before is no longer news"
        );
    }

    #[test]
    fn opening_the_page_asks_for_the_list() {
        let mut app = App::new(Screen::Home, W, H, PPD);
        assert_eq!(app.arrive_at(Screen::Lsp), [Effect::ReadLsp]);
    }
}
