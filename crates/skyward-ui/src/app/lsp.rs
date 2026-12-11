//! The modules LSPosed loads, as its own configuration names them: the
//! package each is installed from, and whether the next start loads it.
//!
//! LSPosed keeps that in a database under `/data/adb/lspd/config`, which its
//! daemon reads at each start. A recovery is where a module that keeps the
//! system from starting is dealt with, so this turns one over where the
//! daemon reads it and writes nothing else. Nothing here runs a module.

use super::*;

impl App {
    /// The modules as LSPosed's own configuration names them.
    pub fn lsp_read(&mut self, modules: Vec<LspModule>) {
        self.state.lsp = modules;
        self.refresh();
    }

    /// Turn the module at `at` on or off.
    pub(super) fn lsp_toggle(&mut self, at: usize) -> Vec<Effect> {
        let Some(module) = self.state.lsp.get(at).cloned() else { return Vec::new() };
        let enabled = !module.enabled;
        self.state.lsp[at].enabled = enabled;
        self.refresh();
        vec![Effect::LspEnable { package: module.package, enabled }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::{fonts, info, tap, H, PPD, W};

    fn two() -> Vec<LspModule> {
        vec![
            LspModule { package: "com.example.alpha".into(), enabled: true },
            LspModule { package: "com.example.beta".into(), enabled: false },
        ]
    }

    #[test]
    fn a_module_turns_over_and_the_effect_names_it() {
        let mut app = App::new(Screen::Modules, W, H, PPD);
        app.lsp_read(two());
        let effects = tap(&mut app, &fonts(), &info(), Action::LspToggle(0));
        assert_eq!(effects, [Effect::LspEnable { package: "com.example.alpha".into(), enabled: false }]);
        assert!(!app.state.lsp[0].enabled, "the page shows it off at once");
        assert!(!app.state.lsp[1].enabled, "and the other is left as it was");
    }

    #[test]
    fn the_list_is_shown_only_where_lsposed_has_modules() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Modules, W, H, PPD);
        assert!(app.frame(&f, &i).hits.iter().all(|h| !matches!(h.action, Action::LspToggle(_))), "no list, no switch");
        app.lsp_read(two());
        assert!(app.frame(&f, &i).hits.iter().any(|h| matches!(h.action, Action::LspToggle(_))), "a list, its switches");
    }
}
