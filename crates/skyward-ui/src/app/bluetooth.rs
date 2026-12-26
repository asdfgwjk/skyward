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

    /// Keep what the background query found: the connected devices and the
    /// battery a connected audio device reports. A reply that arrives after
    /// Bluetooth went off is dropped.
    pub fn set_bluetooth_status(&mut self, connected: Vec<BluetoothDevice>, battery: Option<u8>) {
        let connected = if self.state.bluetooth_on { connected } else { Vec::new() };
        let battery = battery.filter(|_| self.state.bluetooth_on).map(|level| level.min(100));
        let before = (self.state.bluetooth_connected.clone(), self.state.bluetooth_battery, self.state.bluetooth_devices.clone());
        let known = self.state.bluetooth_devices.clone();
        for device in &mut self.state.bluetooth_devices {
            match connected.iter().find(|c| c.address == device.address) {
                Some(found) => {
                    device.connected = found.connected;
                    device.paired = found.paired;
                    device.trusted = found.trusted;
                    if !found.name.trim().is_empty() {
                        device.name = found.name.clone();
                    }
                }
                None => device.connected = false,
            }
        }
        for device in &connected {
            if !known.iter().any(|d| d.address == device.address) {
                self.state.bluetooth_devices.push(device.clone());
            }
        }
        self.state.bluetooth_connected = connected;
        self.state.bluetooth_battery = battery;
        if before != (self.state.bluetooth_connected.clone(), self.state.bluetooth_battery, self.state.bluetooth_devices.clone()) {
            self.refresh();
        }
    }

    /// The device whose page is open, looked up by address so it follows
    /// scans and renames.
    pub(super) fn opened_bluetooth_device(&self) -> Option<&BluetoothDevice> {
        let address = self.state.bluetooth_selected.as_deref()?;
        self.state.bluetooth_devices.iter().find(|d| d.address == address)
            .or_else(|| self.state.bluetooth_connected.iter().find(|d| d.address == address))
    }

    fn open_bluetooth_device(&mut self, at: usize) {
        let Some(device) = self.state.bluetooth_devices.get(at) else { return };
        self.state.bluetooth_selected = Some(device.address.clone());
        self.state.bluetooth_error = None;
        self.open(Screen::BluetoothDevice);
    }

    /// A touch on a device row: an unpaired device is paired, while one
    /// already known is opened so it can be managed.
    pub(super) fn bluetooth_tap(&mut self, at: usize) -> Vec<Effect> {
        let Some(device) = self.state.bluetooth_devices.get(at) else { return Vec::new() };
        if device.paired || device.trusted || device.connected {
            if !self.state.bluetooth_acting {
                self.open_bluetooth_device(at);
            }
            Vec::new()
        } else {
            self.bluetooth_pair(at)
        }
    }

    fn can_act_on_bluetooth(&self) -> bool {
        self.state.bluetooth_on
            && !self.state.bluetooth_busy
            && !self.state.bluetooth_scanning
            && !self.state.bluetooth_pairing
            && !self.state.bluetooth_acting
    }

    pub(super) fn bluetooth_job(&mut self, job: BluetoothJob) -> Vec<Effect> {
        if !self.can_act_on_bluetooth() {
            return Vec::new();
        }
        let Some(device) = self.opened_bluetooth_device().cloned() else { return Vec::new() };
        if matches!(job, BluetoothJob::Connect) && device.connected || matches!(job, BluetoothJob::Disconnect) && !device.connected {
            return Vec::new();
        }
        self.state.bluetooth_acting = true;
        self.state.bluetooth_error = None;
        self.refresh();
        let (address, name) = (device.address, device.name);
        vec![match job {
            BluetoothJob::Connect => Effect::BluetoothConnect { address, name },
            BluetoothJob::Disconnect => Effect::BluetoothDisconnect { address, name },
            BluetoothJob::Forget => Effect::BluetoothForget { address, name },
            BluetoothJob::Rename => unreachable!("the rename page asks for its own effect"),
        }]
    }

    /// Begin the rename of the device whose page is open.
    pub(super) fn bluetooth_rename_start(&mut self) -> Vec<Effect> {
        if !self.can_act_on_bluetooth() {
            return Vec::new();
        }
        let Some(device) = self.opened_bluetooth_device().cloned() else { return Vec::new() };
        self.state.new_name = device.name.clone();
        self.state.caret = self.state.new_name.chars().count();
        self.state.layer = Layer::Letters;
        self.open(Screen::BluetoothRename);
        Vec::new()
    }

    /// The name typed on the rename page, or why it was not sent.
    pub(super) fn bluetooth_rename_submit(&mut self, name: String, now: u64) -> Vec<Effect> {
        if !self.can_act_on_bluetooth() {
            return Vec::new();
        }
        let name = name.trim().to_string();
        if name.is_empty() {
            self.say(self.state.lang.pick(texts::toast::ENTER_NAME), now);
            return Vec::new();
        }
        let Some(device) = self.opened_bluetooth_device().cloned() else { return Vec::new() };
        if name == device.name {
            return self.back(now);
        }
        self.state.bluetooth_acting = true;
        self.state.bluetooth_error = None;
        self.refresh();
        vec![Effect::BluetoothRename { address: device.address, name: device.name, alias: name }]
    }

    /// The worker answered connect, disconnect, forget or rename.
    pub fn bluetooth_device_done(
        &mut self,
        address: String,
        name: String,
        job: BluetoothJob,
        result: Result<(), String>,
        devices: Vec<BluetoothDevice>,
        now: u64,
    ) {
        self.state.bluetooth_acting = false;
        self.state.bluetooth_devices = devices;
        self.state.bluetooth_error = result.as_ref().err().cloned();
        let l = self.state.lang;
        let text = match (job, &result) {
            (BluetoothJob::Connect, Ok(())) => l.among(format!("蓝牙已连接：{name}"), format!("藍牙已連線：{name}"), format!("Bluetooth connected: {name}")),
            (BluetoothJob::Connect, Err(why)) => l.among(format!("蓝牙连接失败：{why}"), format!("藍牙連線失敗：{why}"), format!("Bluetooth connection failed: {why}")),
            (BluetoothJob::Disconnect, Ok(())) => l.among(format!("蓝牙已断开：{name}"), format!("藍牙已中斷連線：{name}"), format!("Bluetooth disconnected: {name}")),
            (BluetoothJob::Disconnect, Err(why)) => l.among(format!("蓝牙断开失败：{why}"), format!("藍牙中斷連線失敗：{why}"), format!("Bluetooth disconnect failed: {why}")),
            (BluetoothJob::Forget, Ok(())) => l.among(format!("已忘记蓝牙设备：{name}"), format!("已忘記藍牙裝置：{name}"), format!("Bluetooth device forgotten: {name}")),
            (BluetoothJob::Forget, Err(why)) => l.among(format!("忘记蓝牙设备失败：{why}"), format!("忘記藍牙裝置失敗：{why}"), format!("Could not forget the Bluetooth device: {why}")),
            (BluetoothJob::Rename, Ok(())) => l.among(format!("蓝牙设备已重命名：{name}"), format!("藍牙裝置已重新命名：{name}"), format!("Bluetooth device renamed: {name}")),
            (BluetoothJob::Rename, Err(why)) => l.among(format!("重命名失败：{why}"), format!("重新命名失敗：{why}"), format!("Bluetooth rename failed: {why}")),
        };
        self.report(&text, now);
        if result.is_ok() {
            match job {
                BluetoothJob::Forget if self.state.bluetooth_selected.as_deref() == Some(address.as_str()) => {
                    self.state.bluetooth_connected.retain(|d| d.address != address);
                    self.state.bluetooth_selected = None;
                    if self.screen() == Screen::BluetoothDevice {
                        self.back(now);
                    }
                }
                BluetoothJob::Rename if self.screen() == Screen::BluetoothRename => {
                    self.back(now);
                }
                _ => {}
            }
        }
        self.refresh();
    }

    /// Begin the page's scan, unless Bluetooth is off or another request is
    /// already waiting.
    pub(super) fn bluetooth_scan(&mut self) -> Vec<Effect> {
        if !self.state.bluetooth_on || self.state.bluetooth_busy || self.state.bluetooth_scanning || self.state.bluetooth_pairing || self.state.bluetooth_acting {
            return Vec::new();
        }
        self.state.bluetooth_scanning = true;
        self.state.bluetooth_error = None;
        self.refresh();
        vec![Effect::BluetoothScan]
    }

    /// Pair (and, if it accepts, connect) the device at `at`.
    pub(super) fn bluetooth_pair(&mut self, at: usize) -> Vec<Effect> {
        if !self.state.bluetooth_on || self.state.bluetooth_busy || self.state.bluetooth_scanning || self.state.bluetooth_pairing || self.state.bluetooth_acting {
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
        BluetoothDevice { name: name.into(), address: address.into(), paired: false, trusted: false, connected: false }
    }

    fn known(name: &str, address: &str) -> BluetoothDevice {
        BluetoothDevice { name: name.into(), address: address.into(), paired: true, trusted: true, connected: false }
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
            app.act(Action::BluetoothTap(0), 1000),
            vec![Effect::BluetoothPair { address: "AA:BB:CC:DD:EE:FF".into(), name: "Phone".into() }]
        );
        assert!(app.state.bluetooth_pairing);
    }

    #[test]
    fn a_known_device_opens_its_page() {
        let mut app = App::new(Screen::Bluetooth, W, H, PPD);
        app.state.bluetooth_on = true;
        app.set_bluetooth_devices(vec![known("Phone", "AA:BB:CC:DD:EE:FF")], 0);
        assert!(app.act(Action::BluetoothTap(0), 1000).is_empty());
        assert_eq!(app.screen(), Screen::BluetoothDevice);
        assert_eq!(app.state.bluetooth_selected.as_deref(), Some("AA:BB:CC:DD:EE:FF"));
        assert_eq!(app.act(Action::BluetoothConnect, 2000), vec![Effect::BluetoothConnect { address: "AA:BB:CC:DD:EE:FF".into(), name: "Phone".into() }]);
        assert!(app.state.bluetooth_acting);
    }

    #[test]
    fn a_device_rename_is_typed_and_asked_for() {
        let mut app = App::new(Screen::Bluetooth, W, H, PPD);
        app.state.bluetooth_on = true;
        app.set_bluetooth_devices(vec![known("Phone", "AA:BB:CC:DD:EE:FF")], 0);
        app.act(Action::BluetoothTap(0), 0);
        assert!(app.act(Action::BluetoothRename, 0).is_empty());
        assert_eq!(app.screen(), Screen::BluetoothRename);
        assert_eq!(app.state.new_name, "Phone");
        app.state.new_name = "New Phone".into();
        assert_eq!(
            app.act(Action::Type(Cap::Enter), 1000),
            vec![Effect::BluetoothRename { address: "AA:BB:CC:DD:EE:FF".into(), name: "Phone".into(), alias: "New Phone".into() }]
        );
        assert!(app.state.bluetooth_acting);
    }

    #[test]
    fn a_device_page_forgets_on_the_slide() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Bluetooth, W, H, PPD);
        app.state.bluetooth_on = true;
        app.set_bluetooth_devices(vec![known("Phone", "AA:BB:CC:DD:EE:FF")], 0);
        app.act(Action::BluetoothTap(0), 0);
        assert_eq!(
            swipe(&mut app, &f, &i, Confirm::BluetoothForget),
            vec![Effect::BluetoothForget { address: "AA:BB:CC:DD:EE:FF".into(), name: "Phone".into() }]
        );
        assert!(app.state.bluetooth_acting);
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
        assert_eq!(frame.rows.as_ref().unwrap().action.expect("rows answer touch")(119), Action::BluetoothTap(119));
    }

    #[test]
    fn the_connected_device_is_shown_and_can_be_managed() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Bluetooth, W, H, PPD);
        app.state.bluetooth_on = true;
        let connected = BluetoothDevice { connected: true, ..known("Phone", "AA:BB:CC:DD:EE:FF") };
        app.set_bluetooth_devices(vec![known("Phone", "AA:BB:CC:DD:EE:FF")], 0);
        app.set_bluetooth_status(vec![connected.clone()], Some(72));
        assert_eq!(app.state.bluetooth_connected, vec![connected]);
        assert!(app.state.bluetooth_devices[0].connected);
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        let frame = app.frame.as_ref().expect("the page made a frame");
        assert!(frame.hits.iter().any(|hit| hit.action == Action::BluetoothTap(0)), "the connected card opens the device page");
    }

    #[test]
    fn the_status_bar_shows_bluetooth_and_its_battery() {
        let mut app = App::new(Screen::Home, W, H, PPD);
        let info = info();
        assert_eq!(app.bar("12:00", &info).bluetooth, None, "off");
        app.state.bluetooth_on = true;
        assert_eq!(app.bar("12:00", &info).bluetooth, Some(BluetoothMark::On), "on");
        app.set_bluetooth_status(vec![BluetoothDevice { connected: true, ..known("Phone", "AA:BB:CC:DD:EE:FF") }], Some(72));
        assert_eq!(app.bar("12:00", &info).bluetooth, Some(BluetoothMark::Battery(72)));
        app.state.bluetooth_on = false;
        app.set_bluetooth_status(vec![known("Phone", "AA:BB:CC:DD:EE:FF")], Some(72));
        assert_eq!(app.bar("12:00", &info).bluetooth, None, "a late query is dropped");
    }

}
