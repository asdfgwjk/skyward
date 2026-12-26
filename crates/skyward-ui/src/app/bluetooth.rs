//! The Bluetooth pairing page: what its scan and pair requests answer.

use super::*;

impl App {
    /// The devices the pairing page's last scan found, or the ones already
    /// known when the page opened.
    pub fn set_bluetooth_devices(&mut self, devices: Vec<BluetoothDevice>, now: u64) {
        self.state.bluetooth_devices = devices;
        self.state.bluetooth_scanning = false;
        self.state.bluetooth_error = None;
        let _ = now;
        if self.screen() == Screen::Bluetooth {
            self.refresh();
        }
    }

    /// The scan did not run, or did not finish.
    pub fn bluetooth_scan_failed(&mut self, why: String, now: u64) {
        self.state.bluetooth_scanning = false;
        self.state.bluetooth_error = Some(why.clone());
        self.report(&self.state.lang.among(
            format!("蓝牙扫描失败：{why}"),
            format!("藍牙掃描失敗：{why}"),
            format!("Bluetooth scan failed: {why}"),
        ), now);
        if self.screen() == Screen::Bluetooth {
            self.refresh();
        }
    }

    /// The device `name` was paired (and, where the device took the
    /// connection, connected), or pairing did not go through.
    pub fn bluetooth_pair_done(
        &mut self,
        name: String,
        result: Result<bool, String>,
        devices: Vec<BluetoothDevice>,
        now: u64,
    ) {
        self.state.bluetooth_pairing = false;
        self.state.bluetooth_devices = devices;
        self.state.bluetooth_error = result.as_ref().err().cloned();
        let l = self.state.lang;
        let text = match result {
            Ok(true) => l.among(
                format!("蓝牙已配对并连接：{name}"),
                format!("藍牙已配對並連線：{name}"),
                format!("Bluetooth paired and connected: {name}"),
            ),
            Ok(false) => l.among(
                format!("蓝牙已配对：{name}"),
                format!("藍牙已配對：{name}"),
                format!("Bluetooth paired: {name}"),
            ),
            Err(why) => l.among(
                format!("蓝牙配对失败：{why}"),
                format!("藍牙配對失敗：{why}"),
                format!("Bluetooth pairing failed: {why}"),
            ),
        };
        self.report(&text, now);
        if self.screen() == Screen::Bluetooth {
            self.refresh();
        }
    }

    /// Keep the connected device's battery from the background query. A
    /// value that arrives after Bluetooth went off is dropped.
    pub fn set_bluetooth_battery(&mut self, battery: Option<u8>) {
        let battery = battery.filter(|_| self.state.bluetooth_on);
        if self.state.bluetooth_battery != battery {
            self.state.bluetooth_battery = battery.map(|level| level.min(100));
            self.refresh();
        }
    }

    /// Begin the page's scan, unless Bluetooth is off or another request is
    /// already waiting.
    pub(super) fn bluetooth_scan(&mut self) -> Vec<Effect> {
        if !self.state.bluetooth_on || self.state.bluetooth_busy || self.state.bluetooth_scanning || self.state.bluetooth_pairing {
            return Vec::new();
        }
        self.state.bluetooth_scanning = true;
        self.state.bluetooth_error = None;
        self.refresh();
        vec![Effect::BluetoothScan]
    }

    /// Pair (and, if it accepts, connect) the device at `at`.
    pub(super) fn bluetooth_pair(&mut self, at: usize) -> Vec<Effect> {
        if !self.state.bluetooth_on || self.state.bluetooth_busy || self.state.bluetooth_scanning || self.state.bluetooth_pairing {
            return Vec::new();
        }
        let Some(device) = self.state.bluetooth_devices.get(at).cloned() else { return Vec::new() };
        self.state.bluetooth_pairing = true;
        self.state.bluetooth_error = None;
        self.refresh();
        vec![Effect::BluetoothPair { address: device.address, name: device.name }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    fn device(name: &str, address: &str) -> BluetoothDevice {
        BluetoothDevice { name: name.into(), address: address.into() }
    }

    #[test]
    fn the_control_center_tile_opens_the_pairing_page() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Control, W, H, PPD);
        assert_eq!(tap_at(&mut app, &f, &i, Action::Open(Screen::Bluetooth), 0), vec![]);
        assert_eq!(app.screen(), Screen::Bluetooth);
    }

    #[test]
    fn opening_the_page_scans_when_bluetooth_is_on() {
        let mut app = App::new(Screen::Control, W, H, PPD);
        app.state.bluetooth_on = true;
        assert_eq!(app.act(Action::Open(Screen::Bluetooth), 0), vec![Effect::BluetoothScan]);
        assert!(app.state.bluetooth_scanning);
        app.set_bluetooth_devices(vec![device("Phone", "AA:BB:CC:DD:EE:FF")], 1000);
        assert!(!app.state.bluetooth_scanning);
        assert_eq!(app.screen(), Screen::Bluetooth);
    }

    #[test]
    fn a_device_tap_asks_to_pair_it() {
        let mut app = App::new(Screen::Bluetooth, W, H, PPD);
        app.state.bluetooth_on = true;
        app.set_bluetooth_devices(vec![device("Phone", "AA:BB:CC:DD:EE:FF")], 0);
        assert_eq!(
            app.act(Action::BluetoothPair(0), 1000),
            vec![Effect::BluetoothPair { address: "AA:BB:CC:DD:EE:FF".into(), name: "Phone".into() }]
        );
        assert!(app.state.bluetooth_pairing);
    }

    #[test]
    fn scan_and_pair_do_nothing_while_bluetooth_is_off() {
        let mut app = App::new(Screen::Bluetooth, W, H, PPD);
        assert!(app.act(Action::BluetoothScan, 0).is_empty());
        assert!(app.act(Action::BluetoothPair(0), 0).is_empty());
        assert!(!app.state.bluetooth_scanning && !app.state.bluetooth_pairing);
    }
    #[test]
    fn a_long_device_list_keeps_every_device_in_the_scroll() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Bluetooth, W, H, PPD);
        app.state.bluetooth_on = true;
        let devices = (0..120)
            .map(|n| device(&format!("Device {n:03}"), &format!("AA:BB:CC:DD:EE:{:02X}", n % 256)))
            .collect();
        app.set_bluetooth_devices(devices, 0);
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        let frame = app.frame.as_ref().expect("the page made a frame");
        let rows = frame.rows.as_ref().expect("the device list scrolls by rows");
        assert_eq!(rows.count(), 121, "120 devices and the hint under them");
        assert!(rows.bottom() > H as f32 * 3.0, "the list is longer than the old three-screen canvas: {}", rows.bottom());
        assert_eq!(frame.rows.as_ref().unwrap().action.expect("rows answer touch")(119), Action::BluetoothPair(119));
    }

    #[test]
    fn the_status_bar_shows_bluetooth_and_its_battery() {
        let mut app = App::new(Screen::Home, W, H, PPD);
        let info = info();
        assert_eq!(app.bar("12:00", &info).bluetooth, None, "off");
        app.state.bluetooth_on = true;
        assert_eq!(app.bar("12:00", &info).bluetooth, Some(BluetoothMark::On), "on");
        app.set_bluetooth_battery(Some(72));
        assert_eq!(app.bar("12:00", &info).bluetooth, Some(BluetoothMark::Battery(72)));
        app.state.bluetooth_on = false;
        app.set_bluetooth_battery(Some(72));
        assert_eq!(app.bar("12:00", &info).bluetooth, None, "a late query is dropped");
    }

}
