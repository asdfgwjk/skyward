//! The experimental cellular page's state, as the runtime reports it.

use super::*;

impl App {
    /// The baseband experiment finished starting, or why it could not.
    pub fn cellular_done(&mut self, result: Result<String, String>, now: u64) {
        let l = self.state.lang;
        self.state.cellular_link = CellularLink::default();
        match result {
            Ok(report) => {
                self.state.cellular = Cellular::On(report);
                self.say(l.among("基带已启动", "基帶已啟動", "Baseband started"), now);
            }
            Err(why) => {
                self.state.cellular = Cellular::Failed(why);
                self.say(l.among("基带启动失败", "基帶啟動失敗", "The baseband did not start"), now);
            }
        }
        self.refresh();
    }

    /// Take the direct QMI helper's latest link and signal reading.
    pub fn cellular_link(&mut self, link: Option<CellularLink>) {
        let link = link.unwrap_or_default();
        if self.state.cellular_link != link {
            self.state.cellular_link = link;
            self.refresh();
        }
    }

    /// The baseband experiment was stopped.
    pub fn cellular_stopped(&mut self, now: u64) {
        self.state.cellular = Cellular::Off;
        self.state.cellular_link = CellularLink::default();
        let l = self.state.lang;
        self.say(l.among("基带已停止", "基帶已停止", "Baseband stopped"), now);
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use crate::app::testing::*;
    use crate::app::*;

    #[test]
    fn the_cellular_switch_starts_and_stops_the_baseband() {
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        assert_eq!(app.state.cellular, Cellular::Off);
        let fx = app.act(Action::CellularToggle, 0);
        assert!(matches!(fx.as_slice(), [Effect::Cellular(true)]));
        assert_eq!(app.state.cellular, Cellular::Starting);

        // A second touch while the baseband starts is not a stop.
        assert!(app.act(Action::CellularToggle, 0).is_empty());
        assert_eq!(app.state.cellular, Cellular::Starting);

        app.cellular_done(Ok("modem running; nicmd 10".into()), 0);
        assert_eq!(app.state.cellular, Cellular::On("modem running; nicmd 10".into()));

        let fx = app.act(Action::CellularToggle, 0);
        assert!(matches!(fx.as_slice(), [Effect::Cellular(false)]));
        assert_eq!(app.state.cellular, Cellular::Stopping);
        app.cellular_stopped(0);
        assert_eq!(app.state.cellular, Cellular::Off);
    }

    #[test]
    fn the_cells_bars_reach_the_status_bar_while_the_link_is_up() {
        let (_, info) = (fonts(), info());
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        app.cellular_done(Ok("modem running".into()), 0);
        assert_eq!(app.bar("12:00", &info).cell, Some(0), "the SIM icon waits for the link bars");
        app.cellular_link(Some(CellularLink {
            connected: true,
            bars: Some(3),
            technology: "5G".into(),
            operator: "CMCC".into(),
            ..Default::default()
        }));
        assert_eq!(app.bar("12:00", &info).cell, Some(3));
        app.cellular_stopped(0);
        assert_eq!(app.bar("12:00", &info).cell, None);
    }

    #[test]
    fn the_cellular_page_offers_its_switch_and_its_logs() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::CellularToggle));
        assert!(frame.hits.iter().any(|hit| hit.action == Action::Open(Screen::Logs)));
    }

    #[test]
    fn a_failed_baseband_can_be_tried_again() {
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        app.act(Action::CellularToggle, 0);
        app.cellular_done(Err("no modem".into()), 0);
        assert_eq!(app.state.cellular, Cellular::Failed("no modem".into()));
        let fx = app.act(Action::CellularToggle, 0);
        assert!(matches!(fx.as_slice(), [Effect::Cellular(true)]));
        assert_eq!(app.state.cellular, Cellular::Starting);
    }
}
