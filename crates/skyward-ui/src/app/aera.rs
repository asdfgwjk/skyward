//! AERA plugin packages as the pages show them: what a scan found, and the
//! switches that say whether packages are read and whether unofficial
//! signatures are accepted.

use super::*;

/// The kind of thing an AERA package carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AeraKind {
    Ui,
    Browser,
    RetroArch,
    Gallery,
    Telegram,
    Font,
    Unsupported,
}

/// One package a scan accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AeraPlugin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub kind: AeraKind,
    /// The manifest carried the official signature.
    pub official: bool,
}

/// What a scan of the plugin directory found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AeraCatalog {
    pub plugins: Vec<AeraPlugin>,
    /// Packages that could not be read or were not trusted.
    pub rejected: usize,
    /// Of those, the ones refused for an untrusted signature.
    pub rejected_unsigned: usize,
    /// More files were present than the scan read.
    pub truncated: bool,
}

impl App {
    /// The AERA packages read for the plugin page, if a scan has finished.
    pub fn aera_catalog(&self) -> Option<&Result<AeraCatalog, String>> {
        self.state.aera_catalog.as_ref()
    }

    /// The AERA packages read, as the page shows them.
    pub fn set_aera_catalog(&mut self, catalog: Result<AeraCatalog, String>) {
        self.state.aera_catalog = Some(catalog);
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn enabling_aera_asks_for_a_scan_and_disabling_drops_the_old_one() {
        let mut app = App::new(Screen::AeraSettings, W, H, PPD);
        app.state.data = Data::Open;
        assert_eq!(app.act(Action::Toggle(Switch::AeraPlugins), 0), vec![Effect::ScanAera]);
        assert!(app.state.allow_aera_plugins);
        app.set_aera_catalog(Ok(AeraCatalog::default()));
        assert_eq!(app.act(Action::Toggle(Switch::AeraPlugins), 0), Vec::<Effect>::new());
        assert!(!app.state.allow_aera_plugins);
        assert!(app.state.aera_catalog.is_none());
    }

    #[test]
    fn unofficial_signatures_need_aera_enabled_and_data_open_to_scan() {
        let mut app = App::new(Screen::AeraSettings, W, H, PPD);
        app.state.data = Data::Open;
        assert!(app.act(Action::Toggle(Switch::UnofficialAeraPlugins), 0).is_empty(), "AERA is off");
        app.state.allow_aera_plugins = true;
        assert_eq!(app.act(Action::Toggle(Switch::UnofficialAeraPlugins), 0), vec![Effect::ScanAera]);
        app.state.data = Data::Locked { user: 0, keys: Keys::Digits, checking: false };
        assert!(app.act(Action::Toggle(Switch::UnofficialAeraPlugins), 0).is_empty(), "the owner's storage is not open");
    }

    #[test]
    fn opening_the_page_asks_for_a_scan_when_it_can() {
        let mut app = App::new(Screen::Settings, W, H, PPD);
        app.state.allow_aera_plugins = true;
        app.state.data = Data::Open;
        app.push(Screen::AeraSettings);
        assert_eq!(app.arrive(), vec![Effect::ScanAera]);
        app.state.data = Data::Closed;
        assert!(app.arrive().is_empty());
        app.state.allow_aera_plugins = false;
        assert!(app.arrive().is_empty());
    }

    #[test]
    fn the_settings_page_opens_the_aera_page() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Settings, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::AeraSettings));
        assert_eq!(app.screen(), Screen::AeraSettings);
    }

    #[test]
    fn the_plugin_page_shows_the_switches_and_the_scan_result() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::AeraSettings, W, H, PPD);
        app.state.allow_aera_plugins = true;
        app.state.data = Data::Open;
        app.set_aera_catalog(Ok(AeraCatalog {
            plugins: vec![AeraPlugin {
                id: "example".into(),
                name: "Example".into(),
                version: "1.0".into(),
                description: String::new(),
                kind: AeraKind::Ui,
                official: true,
            }],
            rejected: 1,
            rejected_unsigned: 0,
            truncated: false,
        }));
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::Toggle(Switch::AeraPlugins)));
        assert!(frame.hits.iter().any(|hit| hit.action == Action::Toggle(Switch::UnofficialAeraPlugins)));
        assert!(frame.hits.iter().any(|hit| hit.action == Action::ScanAera));
    }

    #[test]
    fn the_catalog_can_be_set_and_cleared() {
        let mut app = App::new(Screen::AeraSettings, W, H, PPD);
        app.set_aera_catalog(Err("no storage".into()));
        assert!(matches!(app.aera_catalog(), Some(Err(message)) if message == "no storage"));
        app.set_aera_catalog(Ok(AeraCatalog::default()));
        assert!(matches!(app.aera_catalog(), Some(Ok(catalog)) if catalog.plugins.is_empty()));
    }
}
