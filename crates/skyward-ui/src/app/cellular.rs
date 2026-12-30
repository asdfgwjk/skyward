//! The experimental cellular page's state, as the runtime reports it.

use super::*;

/// The operator name and number of each SIM are stable while the user
/// switches which SIM carries data. Keep them while the baseband restarts;
/// the live link will replace them when it reports a different SIM.
fn keep_sim_identity(link: &CellularLink) -> CellularLink {
    CellularLink {
        present: link.present,
        operator: link.operator.clone(),
        number: link.number.clone(),
        ..CellularLink::default()
    }
}

/// Fill a fresh link's not-yet-read SIM fields from the previous one. A
/// different operator starts a new identity, so an old number is not put
/// under a new carrier.
fn merge_sim_identity(mut link: CellularLink, previous: &CellularLink) -> CellularLink {
    for i in 0..2 {
        if !link.present[i] {
            continue;
        }
        let same_operator = link.operator[i].trim().is_empty()
            || previous.operator[i].trim().is_empty()
            || link.operator[i].trim() == previous.operator[i].trim();
        if link.operator[i].trim().is_empty() {
            link.operator[i] = previous.operator[i].clone();
        }
        if link.number[i].is_empty() && same_operator {
            link.number[i] = previous.number[i].clone();
        }
    }
    link
}

impl App {
    /// The runtime is starting (or restarting) the baseband, without showing
    /// the switch as stopped.  The signal reading stays standing: a baseband
    /// start or fallback must not blink the bars out of the status bar.
    pub fn cellular_starting(&mut self) {
        if !matches!(self.state.cellular, Cellular::Starting) {
            self.state.cellular = Cellular::Starting;
            self.state.cellular_startup_ms = None;
            self.state.cellular_worker_ms = None;
            self.refresh();
        }
    }

    /// A data-only operation (data on/off or moving the data SIM) finished;
    /// the SIM/baseband stayed on, so only the switching mark goes away.
    pub fn cellular_data_done(&mut self) {
        if self.state.cellular_data_switching {
            self.state.cellular_data_switching = false;
            self.refresh();
        }
    }

    /// The baseband experiment finished starting, or why it could not.
    pub fn cellular_done(&mut self, result: Result<String, String>, now: u64) {
        let l = self.state.lang;
        let data_switch = self.state.cellular_data_switching;
        self.state.cellular_data_switching = false;
        match result {
            Ok(report) => {
                // The status files were read while the baseband started. Keep
                // the last signal mark: finishing a switch or a data-path
                // handover must not blink the bars out of the status bar.
                if let Some(ms) = report
                    .rsplit("startup_ms=")
                    .next()
                    .filter(|tail| *tail != report.as_str())
                    .and_then(|tail| tail.split(';').next())
                    .and_then(|digits| digits.trim().parse::<u64>().ok())
                {
                    self.state.cellular_startup_ms = Some(ms);
                }
                if let Some(ms) = report
                    .rsplit("worker_ms=")
                    .next()
                    .filter(|tail| *tail != report.as_str())
                    .and_then(|tail| tail.split(';').next())
                    .and_then(|digits| digits.trim().parse::<u64>().ok())
                {
                    self.state.cellular_worker_ms = Some(ms);
                }
                self.state.cellular = Cellular::On(report);
                if !data_switch {
                    self.say(l.among("基带已启动", "基帶已啟動", "Baseband started"), now);
                }
            }
            Err(why) => {
                self.state.cellular = Cellular::Failed(why);
                self.state.cellular_link = keep_sim_identity(&self.state.cellular_link);
                self.say(l.among("基带启动失败", "基帶啟動失敗", "The baseband did not start"), now);
            }
        }
        self.refresh();
    }

    /// Take the latest cellular traffic measurement, sampled by the runtime.
    pub fn set_cellular_traffic(&mut self, traffic: Traffic) {
        if self.state.cellular_traffic != traffic {
            self.state.cellular_traffic = traffic;
            self.refresh();
        }
    }

    /// Take the direct QMI helper's latest link and signal reading.
    pub fn cellular_link(&mut self, link: Option<CellularLink>) {
        let previous = self.state.cellular_link.clone();
        let mut link = match link {
            Some(link) => merge_sim_identity(link, &previous),
            None => keep_sim_identity(&previous),
        };
        // While the data SIM is being moved, the QMI helper is paused and the
        // old RIL holder has exited: both status sources can be empty for the
        // few seconds the handover takes.  Keep the last signal reading on
        // the bar so the 5G label and both SIMs' bars do not blank out during
        // the switch.  The same holds for a transient missing QMI reading
        // while the baseband is still alive and the SIM is enabled.
        let live = matches!(self.state.cellular, Cellular::On(_) | Cellular::Starting | Cellular::Stopping);
        let switching = self.state.cellular_data_switching;
        if live || switching {
            for i in 0..2 {
                // A powered-down or removed SIM must not keep stale bars.
                let keep = self.state.sim_enabled[i] && (link.present[i] || switching);
                if !keep {
                    continue;
                }
                if link.bars[i].is_none() {
                    link.bars[i] = previous.bars[i];
                }
                if link.signal_dbm[i].is_none() {
                    link.signal_dbm[i] = previous.signal_dbm[i];
                }
                if link.present[i] == false {
                    link.present[i] = previous.present[i];
                }
                if link.technology[i].is_empty() {
                    link.technology[i] = previous.technology[i].clone();
                }
            }
        }
        if previous != link {
            self.state.cellular_link = link;
            self.refresh();
        }
    }

    /// The baseband experiment was stopped.
    pub fn cellular_stopped(&mut self, now: u64) {
        self.state.cellular = Cellular::Off;
        self.state.cellular_startup_ms = None;
        self.state.cellular_worker_ms = None;
        self.state.cellular_data_switching = false;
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
    fn a_data_switch_keeps_the_known_sim_names_and_numbers() {
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        app.cellular_done(Ok("modem running".into()), 0);
        app.cellular_link(Some(CellularLink {
            connected: true,
            data_sim: 1,
            data_on: true,
            present: [true, true],
            operator: ["中国移动".into(), "中国移动".into()],
            number: ["18897347078".into(), "18775848270".into()],
            ..Default::default()
        }));
        app.cellular_starting();
        let link = &app.state.cellular_link;
        assert_eq!(link.operator, ["中国移动", "中国移动"]);
        assert_eq!(link.number, ["18897347078", "18775848270"]);
        assert!(link.present[0] && link.present[1]);
        assert!(link.connected, "the signal mark stays standing while the baseband restarts");

        // No status file while the baseband is restarting: the names stay.
        app.cellular_link(None);
        assert_eq!(app.state.cellular_link.operator, ["中国移动", "中国移动"]);
        assert_eq!(app.state.cellular_link.number, ["18897347078", "18775848270"]);

        // A fresh link that has read the operator but not yet its number
        // inherits the number for the same carrier.
        app.cellular_done(Ok("modem running".into()), 0);
        app.cellular_link(Some(CellularLink {
            present: [true, true],
            operator: ["中国移动".into(), "中国移动".into()],
            ..Default::default()
        }));
        assert_eq!(app.state.cellular_link.number, ["18897347078", "18775848270"]);

        // A different carrier replaces the identity instead of showing the
        // old SIM's number under the new name.
        app.cellular_link(Some(CellularLink {
            present: [true, true],
            operator: ["中国联通".into(), "中国移动".into()],
            ..Default::default()
        }));
        assert_eq!(app.state.cellular_link.operator, ["中国联通", "中国移动"]);
        assert_eq!(app.state.cellular_link.number, ["", "18775848270"]);

        app.cellular_stopped(0);
        assert_eq!(app.state.cellular_link, CellularLink::default());
    }

    #[test]
    fn the_cells_bars_reach_the_status_bar_while_the_link_is_up() {
        let (_, info) = (fonts(), info());
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        app.cellular_done(Ok("modem running".into()), 0);
        assert_eq!(
            app.bar("12:00", &info).cell,
            Some(crate::widgets::CellMark { bars: 0, second: Some(0), label: None }),
            "the SIM icon waits for the link bars"
        );
        app.cellular_link(Some(CellularLink {
            connected: true,
            data_sim: 1,
            data_on: true,
            present: [true, true],
            bars: [Some(3), Some(4)],
            technology: ["5G".into(), "4G".into()],
            operator: ["CMCC".into(), "CMCC".into()],
            ..Default::default()
        }));
        assert_eq!(
            app.bar("12:00", &info).cell,
            Some(crate::widgets::CellMark { bars: 3, second: Some(4), label: Some("5G") })
        );
        app.cellular_stopped(0);
        assert_eq!(app.bar("12:00", &info).cell, None);
    }

    #[test]
    fn cellular_speed_shows_when_cellular_carries_the_data() {
        let (_, info) = (fonts(), info());
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        app.cellular_done(Ok("modem running".into()), 0);
        app.cellular_link(Some(CellularLink {
            connected: true,
            present: [true, true],
            bars: [Some(3), Some(4)],
            ..Default::default()
        }));
        app.set_cellular_traffic(skyward_net::wlan::Traffic { rx: 42_000, tx: 0 });
        assert_eq!(app.bar("12:00", &info).cell_speed, Some(("41.0".into(), "KB/s")));
        // With Wi-Fi joined the status bar uses the Wi-Fi speed instead.
        app.set_wlan(connected("Skyward"));
        let bar = app.bar("12:00", &info);
        assert_eq!(bar.cell_speed, None);
        assert!(bar.wlan.is_some());
    }

    #[test]
    fn finishing_a_switch_keeps_the_signal_mark_already_read() {
        let (_, info) = (fonts(), info());
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        app.cellular_done(Ok("modem running".into()), 0);
        app.cellular_link(Some(CellularLink {
            connected: true,
            data_sim: 1,
            data_on: true,
            present: [true, true],
            bars: [Some(4), Some(3)],
            technology: ["5G".into(), "4G".into()],
            ..Default::default()
        }));
        app.cellular_done(Ok("modem running".into()), 0);
        assert_eq!(
            app.bar("12:00", &info).cell,
            Some(crate::widgets::CellMark { bars: 4, second: Some(3), label: Some("5G") }),
            "the handover finished with the mark that was already in the bar"
        );
    }

    #[test]
    fn the_signal_mark_shows_the_compact_network_type_or_roaming_r() {
        let (_, info) = (fonts(), info());
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        app.cellular_done(Ok("modem running".into()), 0);
        app.cellular_link(Some(CellularLink {
            connected: true,
            present: [true, true],
            bars: [Some(4), Some(3)],
            technology: ["4G".into(), "5G".into()],
            ..Default::default()
        }));
        assert_eq!(app.bar("12:00", &info).cell.unwrap().label, Some("4G"));
        // With Wi-Fi joined ColorOS hides the cellular type mark.
        app.set_wlan(connected("Skyward"));
        assert_eq!(app.bar("12:00", &info).cell.unwrap().label, None);
        // Roaming R still shows when the data call is down.
        app.cellular_link(Some(CellularLink {
            present: [true, true],
            bars: [Some(2), Some(0)],
            roaming: [true, false],
            ..Default::default()
        }));
        assert_eq!(app.bar("12:00", &info).cell.unwrap().label, Some("R"));
        // The next reading is registered on the home network: the R goes,
        // even though the link is still live and the bars may be carried.
        app.cellular_link(Some(CellularLink {
            connected: true,
            present: [true, true],
            bars: [Some(4), Some(3)],
            technology: ["5G".into(), "5G".into()],
            roaming: [false, false],
            ..Default::default()
        }));
        assert_eq!(
            app.bar("12:00", &info).cell.unwrap().label,
            None,
            "the R is gone; with Wi-Fi joined the network type stays hidden"
        );
    }

    #[test]
    fn the_5g_type_shows_without_an_active_data_call() {
        let (_, info) = (fonts(), info());
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        app.cellular_done(Ok("modem running".into()), 0);
        app.cellular_link(Some(CellularLink {
            present: [true, true],
            bars: [Some(3), Some(4)],
            technology: ["5G".into(), "4G".into()],
            ..Default::default()
        }));
        assert_eq!(app.bar("12:00", &info).cell.unwrap().label, Some("5G"));
    }

    #[test]
    fn the_large_bars_follow_the_data_sim_and_the_other_sim_is_dots() {
        let (_, info) = (fonts(), info());
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        app.cellular_done(Ok("modem running".into()), 0);
        app.cellular_link(Some(CellularLink {
            connected: true,
            data_sim: 1,
            data_on: true,
            present: [true, true],
            bars: [Some(3), Some(4)],
            ..Default::default()
        }));
        assert_eq!(
            app.bar("12:00", &info).cell,
            Some(crate::widgets::CellMark { bars: 3, second: Some(4), label: None })
        );
        // Choosing SIM 2 for the default data swaps which SIM gets the large bars.
        let _ = app.act(Action::CellularPickData(2), 0);
        assert_eq!(
            app.bar("12:00", &info).cell,
            Some(crate::widgets::CellMark { bars: 4, second: Some(3), label: None })
        );
    }

    #[test]
    fn sim_enable_data_enable_and_the_default_data_sim_are_separate() {
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        app.cellular_done(Ok("modem running".into()), 0);
        assert_eq!(app.state.cellular, Cellular::On("modem running".into()));
        assert_eq!(app.state.cellular_data, [true, false]);
        assert!(app.state.cellular_data_on);

        // Turning mobile data off leaves the baseband/SIM state on and keeps
        // the default-data choice.
        let fx = app.act(Action::CellularDataSwitch, 0);
        assert!(matches!(fx.as_slice(), [Effect::CellularData]));
        assert!(!app.state.cellular_data_on);
        assert_eq!(app.state.cellular_data, [true, false]);
        assert_eq!(app.state.cellular, Cellular::On("modem running".into()));
        assert!(app.state.cellular_data_switching);
        app.cellular_data_done();
        assert!(!app.state.cellular_data_switching);

        // Choosing SIM 2 while data is off only records the choice; it does
        // not start data or touch the SIM enable.
        let fx = app.act(Action::CellularPickData(2), 0);
        assert!(fx.is_empty());
        assert_eq!(app.state.cellular_data, [false, true]);
        assert!(!app.state.cellular_data_on);
        assert!(!app.state.cellular_data_switching);
        assert_eq!(app.state.cellular, Cellular::On("modem running".into()));

        // Turning data on now uses the remembered SIM 2, and choosing SIM 1
        // while data is on asks for a data-only switch.
        let fx = app.act(Action::CellularDataSwitch, 0);
        assert!(matches!(fx.as_slice(), [Effect::CellularData]));
        assert!(app.state.cellular_data_on);
        app.cellular_data_done();
        let fx = app.act(Action::CellularPickData(1), 0);
        assert!(matches!(fx.as_slice(), [Effect::CellularData]));
        assert_eq!(app.state.cellular_data, [true, false]);
        assert_eq!(app.state.cellular, Cellular::On("modem running".into()));

        // The SIM-card switch turns the baseband off/on, not mobile data.
        let fx = app.act(Action::CellularToggle, 0);
        assert!(matches!(fx.as_slice(), [Effect::Cellular(false)]));
        assert!(app.state.cellular_data_on);
        app.cellular_stopped(0);
        let fx = app.act(Action::CellularToggle, 0);
        assert!(matches!(fx.as_slice(), [Effect::Cellular(true)]));
        assert_eq!(app.state.cellular, Cellular::Starting);
        assert!(app.state.cellular_data_on);
    }

    #[test]
    fn each_sim_has_its_own_enable_and_disabling_the_data_sim_stops_data() {
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        app.cellular_done(Ok("modem running".into()), 0);
        assert_eq!(app.state.sim_enabled, [true, true]);

        // Disabling the non-data SIM does not touch data or the other SIM.
        let fx = app.act(Action::CellularSimToggle(2), 0);
        assert_eq!(app.state.sim_enabled, [true, false]);
        assert!(matches!(fx.as_slice(), [Effect::CellularSim { sim: 2, on: false }]));
        assert!(app.state.cellular_data_on);
        assert_eq!(app.state.cellular_data, [true, false]);
        assert_eq!(app.state.cellular, Cellular::On("modem running".into()));

        // Enabling it again is a slot-only power request.
        let fx = app.act(Action::CellularSimToggle(2), 0);
        assert_eq!(app.state.sim_enabled, [true, true]);
        assert!(matches!(fx.as_slice(), [Effect::CellularSim { sim: 2, on: true }]));

        // Disabling the SIM that carries data turns mobile data off and asks
        // for the data path to be taken down before the slot is powered off.
        let fx = app.act(Action::CellularSimToggle(1), 0);
        assert_eq!(app.state.sim_enabled, [false, true]);
        assert!(!app.state.cellular_data_on);
        assert!(matches!(fx.as_slice(), [Effect::CellularData, Effect::CellularSim { sim: 1, on: false }]));
        assert_eq!(app.state.cellular, Cellular::On("modem running".into()));

        // Data cannot be turned back on for a disabled default-data SIM, and
        // the disabled SIM cannot be picked for data.
        let _ = app.cellular_data_done();
        assert!(app.act(Action::CellularDataSwitch, 0).is_empty());
        assert!(!app.state.cellular_data_on);
        assert!(app.act(Action::CellularPickData(1), 0).is_empty());
        assert_eq!(app.state.cellular_data, [true, false]);
        assert!(!app.state.cellular_choosing);
    }

    #[test]
    fn the_status_bar_skips_a_disabled_slot() {
        let (_, info) = (fonts(), info());
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        app.cellular_done(Ok("modem running".into()), 0);
        app.cellular_link(Some(CellularLink {
            connected: true,
            data_sim: 1,
            data_on: true,
            present: [true, true],
            bars: [Some(3), Some(4)],
            technology: ["5G".into(), "4G".into()],
            ..Default::default()
        }));
        assert_eq!(
            app.bar("12:00", &info).cell,
            Some(crate::widgets::CellMark { bars: 3, second: Some(4), label: Some("5G") })
        );
        // With SIM 1 disabled the large bars fall to SIM 2 and SIM 1's dots
        // disappear.
        let _ = app.act(Action::CellularSimToggle(1), 0);
        assert_eq!(
            app.bar("12:00", &info).cell,
            Some(crate::widgets::CellMark { bars: 4, second: None, label: Some("4G") })
        );
        // Both disabled: no cellular mark at all.
        let _ = app.act(Action::CellularSimToggle(2), 0);
        assert_eq!(app.bar("12:00", &info).cell, None);
    }

    #[test]
    fn the_signal_bars_stay_while_the_data_sim_is_being_switched() {
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        app.cellular_done(Ok("modem running".into()), 0);
        app.cellular_link(Some(CellularLink {
            connected: true,
            data_sim: 1,
            data_on: true,
            present: [true, true],
            bars: [Some(4), Some(3)],
            signal_dbm: [Some(-80), Some(-90)],
            technology: ["5G".into(), "5G".into()],
            roaming: [false, false],
            ..Default::default()
        }));
        app.state.cellular_data_switching = true;
        app.cellular_link(None);
        let link = &app.state.cellular_link;
        assert_eq!(link.bars, [Some(4), Some(3)]);
        assert_eq!(link.technology, ["5G", "5G"]);
        assert_eq!(link.signal_dbm, [Some(-80), Some(-90)]);
        assert!(link.present[0] && link.present[1]);
        // After the switch flag is gone a transient missing reading still
        // keeps the enabled SIMs' bars; a disabled SIM does not.
        app.cellular_data_done();
        app.cellular_link(None);
        assert_eq!(app.state.cellular_link.bars, [Some(4), Some(3)]);
        app.state.sim_enabled = [false, false];
        app.cellular_link(None);
        assert_eq!(app.state.cellular_link.bars, [None, None]);
    }

    #[test]
    fn mobile_data_can_be_set_while_the_sim_cards_are_off() {
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        assert_eq!(app.state.cellular, Cellular::Off);
        let fx = app.act(Action::CellularDataSwitch, 0);
        assert!(fx.is_empty(), "there is no baseband to change yet");
        assert!(!app.state.cellular_data_on);
        assert!(!app.state.cellular_data_switching);
        assert_eq!(app.state.cellular, Cellular::Off);
    }

    #[test]
    fn the_cellular_page_offers_the_switch_and_a_default_data_choice() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::CellularToggle));
        assert!(frame.hits.iter().any(|hit| hit.action == Action::CellularSimToggle(1)));
        assert!(frame.hits.iter().any(|hit| hit.action == Action::CellularSimToggle(2)));
        assert!(frame.hits.iter().any(|hit| hit.action == Action::CellularDataSwitch));
        assert!(frame.hits.iter().any(|hit| hit.action == Action::CellularChooseData));
        assert!(!frame.hits.iter().any(|hit| hit.action == Action::Open(Screen::Logs)), "the cellular page no longer carries the report/logs block");
    }

    #[test]
    fn the_default_data_chooser_opens_as_a_list_and_closes() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Cellular, &f, &i);
        app.cellular_done(Ok("modem running".into()), 0);
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::CellularChooseData));

        let _ = app.act(Action::CellularChooseData, 0);
        assert!(app.state.cellular_choosing);
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::CloseChoices));
        assert!(frame.hits.iter().any(|hit| hit.action == Action::CellularPickData(1)));
        assert!(frame.hits.iter().any(|hit| hit.action == Action::CellularPickData(2)));

        // Back closes the chooser without leaving the page.
        let _ = app.act(Action::Back, 0);
        assert!(!app.state.cellular_choosing);
        assert_eq!(app.screen(), Screen::Cellular);

        let _ = app.act(Action::CellularChooseData, 0);
        let fx = app.act(Action::CellularPickData(2), 0);
        assert!(matches!(fx.as_slice(), [Effect::CellularData]));
        assert_eq!(app.state.cellular_data, [false, true]);
        assert!(!app.state.cellular_choosing);
    }

    #[test]
    fn the_baseband_start_time_is_kept_from_the_worker_report() {
        let mut app = App::new(Screen::Cellular, W, H, PPD);
        app.cellular_starting();
        app.cellular_done(Ok("modem running; startup_ms=1234; worker_ms=5678".into()), 0);
        assert_eq!(app.state.cellular_startup_ms, Some(1234));
        assert_eq!(app.state.cellular_worker_ms, Some(5678));
        // A data switch carries no start time; the last baseband start keeps
        // its reading instead of making the row disappear.
        app.cellular_done(Ok("modem running".into()), 0);
        assert_eq!(app.state.cellular_startup_ms, Some(1234));
        assert_eq!(app.state.cellular_worker_ms, Some(5678));
        app.cellular_stopped(0);
        assert_eq!(app.state.cellular_startup_ms, None);
        assert_eq!(app.state.cellular_worker_ms, None);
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
