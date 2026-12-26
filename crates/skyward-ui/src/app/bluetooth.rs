//! The Bluetooth pairing page: what its scan and pair requests answer.

use super::*;

impl App {
    /// A scan or an action replaces the device list with freshly queried
    /// rows. Keep what the last status learnt about the remote's PBAP/MAP
    /// services for addresses that were already known.
    fn keep_bluetooth_services(&self, devices: &mut [BluetoothDevice]) {
        for device in devices {
            let known = self
                .state
                .bluetooth_devices
                .iter()
                .find(|known| known.address == device.address)
                .or_else(|| self.state.bluetooth_connected.iter().find(|known| known.address == device.address));
            if let Some(known) = known {
                device.contacts = known.contacts;
                device.messages = known.messages;
            }
        }
    }

    /// The devices the pairing page's last scan found, or the ones already
    /// known when the page opened.
    pub fn set_bluetooth_devices(&mut self, mut devices: Vec<BluetoothDevice>, now: u64) {
        self.keep_bluetooth_services(&mut devices);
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
        mut devices: Vec<BluetoothDevice>,
        now: u64,
    ) {
        self.keep_bluetooth_services(&mut devices);
        self.state.bluetooth_pairing = false;
        self.state.bluetooth_devices = devices;
        self.state.bluetooth_error = result.as_ref().err().cloned();
        self.clear_bluetooth_prompt(now);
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

    /// The BlueZ pairing agent asked for a PIN, a passkey, or a yes/no
    /// confirmation. Open the page that takes the answer.
    pub fn bluetooth_pair_prompt(&mut self, name: String, prompt: BluetoothPrompt) {
        let input = matches!(prompt, BluetoothPrompt::Pin | BluetoothPrompt::Passkey);
        if input {
            self.state.new_name.clear();
            self.state.caret = 0;
            self.state.layer = if matches!(prompt, BluetoothPrompt::Passkey) { Layer::Digits } else { Layer::Letters };
        }
        self.state.bluetooth_prompt = Some(prompt);
        self.state.bluetooth_prompt_name = name;
        let target = if input { Screen::BluetoothPromptInput } else { Screen::BluetoothPrompt };
        if self.screen() == target {
            self.refresh();
        } else {
            self.open(target);
        }
    }

    /// Close the pairing prompt page, if it is open.
    pub(super) fn clear_bluetooth_prompt(&mut self, now: u64) {
        self.state.bluetooth_prompt = None;
        self.state.bluetooth_prompt_name.clear();
        if matches!(self.screen(), Screen::BluetoothPrompt | Screen::BluetoothPromptInput) {
            self.state.typing = false;
            self.back(now);
        }
    }

    /// Answer a yes/no confirmation from the pairing agent.
    pub(super) fn bluetooth_prompt_confirm(&mut self, yes: bool, now: u64) -> Vec<Effect> {
        if !matches!(self.state.bluetooth_prompt, Some(BluetoothPrompt::Confirm(_) | BluetoothPrompt::Authorize)) {
            return Vec::new();
        }
        self.bluetooth_pair_answer(if yes { "yes".into() } else { "no".into() }, now)
    }

    /// Refuse the prompt that is open.
    pub(super) fn bluetooth_prompt_cancel(&mut self, now: u64) -> Vec<Effect> {
        if self.state.bluetooth_prompt.is_none() {
            return Vec::new();
        }
        self.bluetooth_pair_answer("no".into(), now)
    }

    /// Take the PIN or passkey typed on the prompt's input page.
    pub(super) fn bluetooth_prompt_submit(&mut self, now: u64) -> Vec<Effect> {
        let Some(prompt) = self.state.bluetooth_prompt.clone() else { return Vec::new() };
        let answer = self.state.new_name.trim().to_string();
        match prompt {
            BluetoothPrompt::Pin if answer.is_empty() => {
                self.say(self.state.lang.among("请输入 PIN 码。", "請輸入 PIN 碼。", "Enter the PIN code."), now);
                return Vec::new();
            }
            BluetoothPrompt::Passkey => {
                if answer.is_empty() || !answer.bytes().all(|b| b.is_ascii_digit()) || answer.parse::<u32>().map_or(true, |n| n > 999_999) {
                    self.say(self.state.lang.among("请输入 0 到 999999 的数字配对码。", "請輸入 0 到 999999 的數字配對碼。", "Enter a passkey from 0 to 999999."), now);
                    return Vec::new();
                }
            }
            BluetoothPrompt::Confirm(_) | BluetoothPrompt::Authorize => return Vec::new(),
            BluetoothPrompt::Pin => {}
        }
        self.bluetooth_pair_answer(answer, now)
    }

    fn bluetooth_pair_answer(&mut self, answer: String, now: u64) -> Vec<Effect> {
        self.clear_bluetooth_prompt(now);
        vec![Effect::BluetoothPairAnswer { answer }]
    }

    /// Keep what the background query found: the connected devices, whether
    /// any offers audio, and the audio device's battery, volume and mute
    /// state. A reply that arrives after Bluetooth went off is dropped.
    pub fn set_bluetooth_status(
        &mut self,
        connected: Vec<BluetoothDevice>,
        battery: Option<u8>,
        audio: bool,
        volume: Option<u8>,
        muted: bool,
        media: Option<String>,
    ) {
        let connected = if self.state.bluetooth_on { connected } else { Vec::new() };
        let battery = battery.filter(|_| self.state.bluetooth_on).map(|level| level.min(100));
        let audio = audio && self.state.bluetooth_on;
        let volume = volume.filter(|_| audio).map(|level| level.min(100) as f32 / 100.0);
        let muted = muted && audio;
        let media = media.filter(|_| audio);
        let before = (
            self.state.bluetooth_connected.clone(),
            self.state.bluetooth_battery,
            self.state.bluetooth_audio,
            self.state.bluetooth_volume,
            self.state.bluetooth_muted,
            self.state.bluetooth_media.clone(),
            self.state.bluetooth_devices.clone(),
        );
        let known = self.state.bluetooth_devices.clone();
        for device in &mut self.state.bluetooth_devices {
            match connected.iter().find(|c| c.address == device.address) {
                Some(found) => {
                    device.connected = found.connected;
                    device.paired = found.paired;
                    device.trusted = found.trusted;
                    device.contacts = found.contacts;
                    device.messages = found.messages;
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
        self.state.bluetooth_audio = audio;
        self.state.bluetooth_volume = volume;
        self.state.bluetooth_muted = muted;
        self.state.bluetooth_media = media;
        if before
            != (
                self.state.bluetooth_connected.clone(),
                self.state.bluetooth_battery,
                self.state.bluetooth_audio,
                self.state.bluetooth_volume,
                self.state.bluetooth_muted,
                self.state.bluetooth_media.clone(),
                self.state.bluetooth_devices.clone(),
            )
        {
            self.refresh();
        }
    }

    /// Remember the audio device to connect again after a start.
    pub fn set_bluetooth_last(&mut self, address: Option<String>) {
        if let Some(address) = address
            && self.state.bluetooth_last.as_deref() != Some(address.as_str())
        {
            self.state.bluetooth_last = Some(address);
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
        if matches!(job, BluetoothJob::Connect) {
            self.state.bluetooth_last = Some(device.address.clone());
        }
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

    /// The files OBEX Object Push received, as the page shows them.
    pub fn set_bluetooth_files(&mut self, files: Result<Vec<BluetoothFile>, String>) {
        self.state.bluetooth_files = Some(files);
        if self.screen() == Screen::BluetoothFiles {
            self.refresh();
        }
    }

    /// Begin a file to send over OBEX Object Push, choosing it from internal
    /// storage.
    pub(super) fn bluetooth_send_start(&mut self, now: u64) -> Vec<Effect> {
        if !self.can_act_on_bluetooth() || self.state.bluetooth_sending {
            return Vec::new();
        }
        let Some(device) = self.opened_bluetooth_device().cloned() else { return Vec::new() };
        if !self.state.data.storage_open() {
            self.say(self.state.lang.among("请先打开数据分区。", "請先開啟資料分區。", "Open the data partition first."), now);
            return Vec::new();
        }
        self.state.bluetooth_send_to = Some(device.address);
        self.state.bluetooth_sending = false;
        let screen = Screen::Choose(Place::Storage);
        self.state.folder_mut(screen).reset("/sdcard");
        self.open(screen);
        vec![Effect::ReadPlace(Place::Storage, "/sdcard".into())]
    }

    /// The OBEX send finished. Success or failure, the chooser closes; a
    /// failure is shown as a message.
    pub fn bluetooth_send_done(&mut self, result: Result<(), String>, now: u64) {
        self.state.bluetooth_sending = false;
        let l = self.state.lang;
        let text = match result {
            Ok(()) => l.among("蓝牙文件发送完成。", "藍牙檔案傳送完成。", "The Bluetooth file was sent.").to_string(),
            Err(why) => l.among(format!("蓝牙文件发送失败：{why}"), format!("藍牙檔案傳送失敗：{why}"), format!("The Bluetooth file was not sent: {why}")),
        };
        self.report(&text, now);
        if self.screen() == Screen::Choose(Place::Storage) {
            // Leaving a nested folder with Back would climb instead of
            // closing the chooser, so put its folder at the root first.
            self.state.folder_mut(Screen::Choose(Place::Storage)).reset("/sdcard");
            self.state.bluetooth_send_to = None;
            self.back(now);
        } else {
            self.state.bluetooth_send_to = None;
        }
        self.refresh();
    }

    /// Read the files OBEX Object Push received again.
    pub(super) fn bluetooth_refresh_files(&mut self) -> Vec<Effect> {
        if !self.state.data.storage_open() {
            return Vec::new();
        }
        vec![Effect::ReadBluetoothFiles]
    }

    /// Read the phone's contacts over PBAP and open the page that lists
    /// them.
    pub(super) fn bluetooth_read_contacts(&mut self, now: u64) -> Vec<Effect> {
        if !self.can_act_on_bluetooth() {
            return Vec::new();
        }
        let Some(address) = self.state.bluetooth_selected.clone() else {
            self.say(self.state.lang.among("请先打开一个蓝牙设备。", "請先開啟一個藍牙裝置。", "Open a Bluetooth device first."), now);
            return Vec::new();
        };
        self.state.bluetooth_contacts = None;
        if self.screen() != Screen::BluetoothContacts {
            self.open(Screen::BluetoothContacts);
        }
        vec![Effect::ReadBluetoothContacts { address }]
    }

    /// Read the phone's messages over MAP and open the page that lists them.
    pub(super) fn bluetooth_read_messages(&mut self, now: u64) -> Vec<Effect> {
        if !self.can_act_on_bluetooth() {
            return Vec::new();
        }
        let Some(address) = self.state.bluetooth_selected.clone() else {
            self.say(self.state.lang.among("请先打开一个蓝牙设备。", "請先開啟一個藍牙裝置。", "Open a Bluetooth device first."), now);
            return Vec::new();
        };
        self.state.bluetooth_messages = None;
        if self.screen() != Screen::BluetoothMessages {
            self.open(Screen::BluetoothMessages);
        }
        vec![Effect::ReadBluetoothMessages { address }]
    }

    /// Keep what the PBAP/MAP helper returned.
    pub fn set_bluetooth_contacts(&mut self, result: Result<Vec<String>, String>) {
        self.state.bluetooth_contacts = Some(result);
        if self.screen() == Screen::BluetoothContacts {
            self.refresh();
        }
    }

    pub fn set_bluetooth_messages(&mut self, result: Result<Vec<String>, String>) {
        self.state.bluetooth_messages = Some(result);
        if self.screen() == Screen::BluetoothMessages {
            self.refresh();
        }
    }

    /// Open the page listing the received files.
    pub(super) fn bluetooth_open_files(&mut self, now: u64) -> Vec<Effect> {
        if !self.state.data.storage_open() {
            self.say(self.state.lang.among("请先打开数据分区。", "請先開啟資料分區。", "Open the data partition first."), now);
            return Vec::new();
        }
        self.state.bluetooth_files = None;
        self.open(Screen::BluetoothFiles);
        vec![Effect::ReadBluetoothFiles]
    }

    /// A volume or mute command finished. A failure is kept for the page to
    /// show; success leaves the optimistic value until the next status query.
    pub fn bluetooth_audio_done(&mut self, result: Result<(), String>, now: u64) {
        if let Err(why) = result {
            self.state.bluetooth_error = Some(why.clone());
            let text = self.state.lang.among(
                format!("蓝牙音频操作失败：{why}"),
                format!("藍牙音訊操作失敗：{why}"),
                format!("Bluetooth audio operation failed: {why}"),
            );
            self.report(&text, now);
        }
        if self.screen() == Screen::Bluetooth {
            self.refresh();
        }
    }

    /// The worker answered connect, disconnect, forget or rename.
    pub fn bluetooth_device_done(
        &mut self,
        address: String,
        name: String,
        job: BluetoothJob,
        result: Result<(), String>,
        mut devices: Vec<BluetoothDevice>,
        now: u64,
    ) {
        self.keep_bluetooth_services(&mut devices);
        self.state.bluetooth_acting = false;
        self.state.bluetooth_devices = devices;
        self.state.bluetooth_error = result.as_ref().err().cloned();
        let l = self.state.lang;
        if result.is_ok()
            && matches!(job, BluetoothJob::Forget)
            && self.state.bluetooth_last.as_deref() == Some(address.as_str())
        {
            self.state.bluetooth_last = None;
        }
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

    /// Ask for the current device states without starting another scan.
    pub(super) fn bluetooth_refresh(&mut self) -> Vec<Effect> {
        if !self.state.bluetooth_on || self.state.bluetooth_busy || self.state.bluetooth_scanning || self.state.bluetooth_pairing || self.state.bluetooth_acting {
            return Vec::new();
        }
        self.state.bluetooth_error = None;
        vec![Effect::BluetoothRefresh]
    }

    /// Turn the connected audio device's mute switch over.
    pub(super) fn bluetooth_mute(&mut self) -> Vec<Effect> {
        if !self.can_act_on_bluetooth() || !self.state.bluetooth_audio {
            return Vec::new();
        }
        let muted = !self.state.bluetooth_muted;
        self.state.bluetooth_muted = muted;
        self.state.bluetooth_error = None;
        self.refresh();
        vec![Effect::BluetoothMute { muted }]
    }

    /// Ask the remote AVRCP player to play, pause, or skip.
    pub(super) fn bluetooth_media_action(&mut self, action: BluetoothMediaAction) -> Vec<Effect> {
        if !self.can_act_on_bluetooth() || self.state.bluetooth_media.is_none() {
            return Vec::new();
        }
        vec![Effect::BluetoothMedia { action }]
    }

    /// A remote media command finished, with the playback state that followed.
    pub fn bluetooth_media_done(&mut self, result: Result<(), String>, media: Option<String>, now: u64) {
        self.state.bluetooth_media = media.filter(|_| self.state.bluetooth_on && self.state.bluetooth_audio);
        if let Err(why) = result {
            self.state.bluetooth_error = Some(why.clone());
            let l = self.state.lang;
            self.report(&l.among(format!("蓝牙媒体控制失败：{why}"), format!("藍牙媒體控制失敗：{why}"), format!("Bluetooth media control failed: {why}")), now);
        }
        if self.screen() == Screen::Bluetooth {
            self.refresh();
        }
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
        BluetoothDevice {
            name: name.into(),
            address: address.into(),
            paired: false,
            trusted: false,
            connected: false,
            contacts: false,
            messages: false,
        }
    }

    fn known(name: &str, address: &str) -> BluetoothDevice {
        BluetoothDevice {
            name: name.into(),
            address: address.into(),
            paired: true,
            trusted: true,
            connected: false,
            contacts: true,
            messages: true,
        }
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
    fn connecting_and_forgetting_keep_the_last_device() {
        let mut app = App::new(Screen::Bluetooth, W, H, PPD);
        app.state.bluetooth_on = true;
        app.set_bluetooth_devices(vec![known("Phone", "AA:BB:CC:DD:EE:FF")], 0);
        app.act(Action::BluetoothTap(0), 0);
        app.act(Action::BluetoothConnect, 0);
        assert_eq!(app.state.bluetooth_last.as_deref(), Some("AA:BB:CC:DD:EE:FF"));
        app.set_bluetooth_last(Some("11:22:33:44:55:66".into()));
        assert_eq!(app.state.bluetooth_last.as_deref(), Some("11:22:33:44:55:66"));
        app.bluetooth_device_done("11:22:33:44:55:66".into(), "Headset".into(), BluetoothJob::Forget, Ok(()), Vec::new(), 0);
        assert_eq!(app.state.bluetooth_last, None, "a forgotten device is not reconnected");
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
    fn the_bluetooth_cards_have_a_gap_and_device_rows_have_whole_edges() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.act(Action::Open(Screen::Bluetooth), 0);
        app.state.bluetooth_on = true;
        let devices = (0..12).map(|n| device(&format!("D{n}"), &format!("AA:BB:CC:DD:EE:{:02X}", n))).collect();
        app.set_bluetooth_devices(devices, 0);
        let gap = app.theme().m.card_gap;
        let frame = app.frame(&f, &i);
        let power = frame.hits.iter().find(|h| h.action == Action::Toggle(Switch::Bluetooth)).expect("the Bluetooth switch").rect;
        let refresh = frame.hits.iter().find(|h| h.action == Action::BluetoothRefresh).expect("the refresh row").rect;
        assert!(refresh.y >= power.y + power.h + gap - 0.01, "the switch and refresh cards have the standard gap");
        let edges = frame.rows.as_ref().expect("the device list scrolls by rows").edges.clone();
        assert!(edges.iter().all(|edge| edge.fract() == 0.0), "virtual row edges stay on whole pixels: {edges:?}");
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
        app.set_bluetooth_status(vec![connected.clone()], Some(72), true, Some(72), false, None);
        assert_eq!(app.state.bluetooth_connected, vec![connected]);
        assert!(app.state.bluetooth_devices[0].connected);
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        let frame = app.frame.as_ref().expect("the page made a frame");
        assert!(frame.hits.iter().any(|hit| hit.action == Action::BluetoothTap(0)), "the connected card opens the device page");
    }

    #[test]
    fn connected_audio_shows_its_volume_and_mute() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Bluetooth, W, H, PPD);
        app.state.bluetooth_on = true;
        let connected = BluetoothDevice { connected: true, ..known("Phone", "AA:BB:CC:DD:EE:FF") };
        app.set_bluetooth_devices(vec![known("Phone", "AA:BB:CC:DD:EE:FF")], 0);
        app.set_bluetooth_status(vec![connected], Some(72), true, Some(60), false, None);
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        let frame = app.frame.as_ref().expect("the page made a frame");
        assert!(frame.hits.iter().any(|hit| hit.action == Action::Slider(Slider::BluetoothVolume)));
        assert!(frame.hits.iter().any(|hit| hit.action == Action::BluetoothMute));
    }

    #[test]
    fn a_pairing_confirmation_answers_yes_or_no() {
        let mut app = App::new(Screen::Bluetooth, W, H, PPD);
        app.state.bluetooth_on = true;
        app.state.bluetooth_pairing = true;
        app.bluetooth_pair_prompt("Phone".into(), BluetoothPrompt::Confirm(123456));
        assert_eq!(app.screen(), Screen::BluetoothPrompt);
        assert_eq!(app.act(Action::BluetoothPromptConfirm(true), 0), vec![Effect::BluetoothPairAnswer { answer: "yes".into() }]);
        assert_eq!(app.screen(), Screen::Bluetooth);
        app.bluetooth_pair_prompt("Phone".into(), BluetoothPrompt::Authorize);
        assert_eq!(app.act(Action::BluetoothPromptConfirm(false), 0), vec![Effect::BluetoothPairAnswer { answer: "no".into() }]);
    }

    #[test]
    fn a_pairing_pin_is_typed_and_returned() {
        let mut app = App::new(Screen::Bluetooth, W, H, PPD);
        app.state.bluetooth_on = true;
        app.state.bluetooth_pairing = true;
        app.bluetooth_pair_prompt("Phone".into(), BluetoothPrompt::Pin);
        assert_eq!(app.screen(), Screen::BluetoothPromptInput);
        app.state.new_name = "1234".into();
        assert_eq!(app.act(Action::Type(Cap::Enter), 0), vec![Effect::BluetoothPairAnswer { answer: "1234".into() }]);
        assert_eq!(app.screen(), Screen::Bluetooth);
    }

    #[test]
    fn a_pairing_prompt_can_be_refused_with_back() {
        let mut app = App::new(Screen::Bluetooth, W, H, PPD);
        app.state.bluetooth_on = true;
        app.state.bluetooth_pairing = true;
        app.bluetooth_pair_prompt("Phone".into(), BluetoothPrompt::Passkey);
        assert_eq!(app.act(Action::Back, 0), vec![Effect::BluetoothPairAnswer { answer: "no".into() }]);
    }

    #[test]
    fn sending_a_file_opens_the_chooser_in_send_mode() {
        let mut app = App::new(Screen::Bluetooth, W, H, PPD);
        app.state.bluetooth_on = true;
        app.state.data = Data::Open;
        app.set_bluetooth_devices(vec![known("Phone", "AA:BB:CC:DD:EE:FF")], 0);
        app.act(Action::BluetoothTap(0), 0);
        assert_eq!(app.screen(), Screen::BluetoothDevice);
        assert_eq!(
            app.act(Action::BluetoothSendFile, 0),
            vec![Effect::ReadPlace(Place::Storage, "/sdcard".into())]
        );
        assert_eq!(app.screen(), Screen::Choose(Place::Storage));
        assert_eq!(app.state.bluetooth_send_to.as_deref(), Some("AA:BB:CC:DD:EE:FF"));
    }

    #[test]
    fn contacts_and_messages_open_their_pages_from_a_device() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Bluetooth, W, H, PPD);
        app.state.bluetooth_on = true;
        app.set_bluetooth_devices(vec![known("Phone", "AA:BB:CC:DD:EE:FF")], 0);
        app.act(Action::BluetoothTap(0), 0);
        assert_eq!(app.screen(), Screen::BluetoothDevice);
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        let frame = app.frame.as_ref().expect("the page made a frame");
        assert!(frame.hits.iter().any(|hit| hit.action == Action::BluetoothReadContacts));
        assert!(frame.hits.iter().any(|hit| hit.action == Action::BluetoothReadMessages));
        assert_eq!(
            app.act(Action::BluetoothReadContacts, 0),
            vec![Effect::ReadBluetoothContacts { address: "AA:BB:CC:DD:EE:FF".into() }]
        );
        assert_eq!(app.screen(), Screen::BluetoothContacts);
        assert!(app.state.bluetooth_contacts.is_none());
        app.set_bluetooth_contacts(Ok(vec!["Alice\t1.vcf".into(), "Bob\t2.vcf".into()]));
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);

        app.back(0);
        assert_eq!(app.act(Action::BluetoothReadMessages, 0), vec![Effect::ReadBluetoothMessages { address: "AA:BB:CC:DD:EE:FF".into() }]);
        assert_eq!(app.screen(), Screen::BluetoothMessages);
        app.set_bluetooth_messages(Ok(vec!["/telecom/msg/inbox\t/org/bluez/obex/client/session1/message1\tHello\tAlice\t2026-01-01T10:00:00".into()]));
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
    }

    #[test]
    fn a_headset_without_pbap_or_map_does_not_offer_those_entries() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Bluetooth, W, H, PPD);
        app.state.bluetooth_on = true;
        let mut headset = known("Baseus Bass BP1 Pro", "7C:AF:A0:C6:23:81");
        headset.contacts = false;
        headset.messages = false;
        app.set_bluetooth_devices(vec![headset], 0);
        app.act(Action::BluetoothTap(0), 0);
        assert_eq!(app.screen(), Screen::BluetoothDevice);
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        let frame = app.frame.as_ref().expect("the page made a frame");
        assert!(
            frame.hits.iter().any(|hit| hit.action == Action::BluetoothConnect),
            "connecting and the other actions stay"
        );
        assert!(!frame.hits.iter().any(|hit| hit.action == Action::BluetoothReadContacts));
        assert!(!frame.hits.iter().any(|hit| hit.action == Action::BluetoothReadMessages));
    }

    #[test]
    fn a_rescan_keeps_the_services_known_for_a_phone() {
        let mut app = App::new(Screen::Bluetooth, W, H, PPD);
        app.state.bluetooth_on = true;
        app.set_bluetooth_devices(vec![known("Phone", "AA:BB:CC:DD:EE:FF")], 0);
        let mut fresh = device("Phone", "AA:BB:CC:DD:EE:FF");
        fresh.paired = true;
        fresh.trusted = true;
        app.set_bluetooth_devices(vec![fresh], 1);
        assert!(app.state.bluetooth_devices[0].contacts);
        assert!(app.state.bluetooth_devices[0].messages);
    }

    #[test]
    fn remote_avrcp_controls_play_pause_and_skip() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Bluetooth, W, H, PPD);
        app.state.bluetooth_on = true;
        let connected = BluetoothDevice { connected: true, ..known("Phone", "AA:BB:CC:DD:EE:FF") };
        app.set_bluetooth_devices(vec![known("Phone", "AA:BB:CC:DD:EE:FF")], 0);
        app.set_bluetooth_status(vec![connected], None, true, None, false, Some("playing".into()));
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 0);
        let frame = app.frame.as_ref().expect("the page made a frame");
        assert!(frame.hits.iter().any(|hit| hit.action == Action::BluetoothMedia(BluetoothMediaAction::Pause)));
        assert!(frame.hits.iter().any(|hit| hit.action == Action::BluetoothMedia(BluetoothMediaAction::Next)));
        assert_eq!(
            app.act(Action::BluetoothMedia(BluetoothMediaAction::Pause), 0),
            vec![Effect::BluetoothMedia { action: BluetoothMediaAction::Pause }]
        );
    }

    #[test]
    fn the_status_bar_shows_bluetooth_and_its_battery() {
        let mut app = App::new(Screen::Home, W, H, PPD);
        let info = info();
        assert_eq!(app.bar("12:00", &info).bluetooth, None, "off");
        app.state.bluetooth_on = true;
        assert_eq!(app.bar("12:00", &info).bluetooth, Some(BluetoothMark::On), "on");
        app.set_bluetooth_status(vec![BluetoothDevice { connected: true, ..known("Phone", "AA:BB:CC:DD:EE:FF") }], Some(72), true, Some(72), false, None);
        assert_eq!(app.bar("12:00", &info).bluetooth, Some(BluetoothMark::Battery(72)));
        app.set_bluetooth_status(vec![BluetoothDevice { connected: true, ..known("Phone", "AA:BB:CC:DD:EE:FF") }], None, true, Some(40), false, None);
        assert_eq!(app.bar("12:00", &info).bluetooth, Some(BluetoothMark::Connected));
        app.state.bluetooth_on = false;
        app.set_bluetooth_status(vec![known("Phone", "AA:BB:CC:DD:EE:FF")], Some(72), false, None, false, None);
        assert_eq!(app.bar("12:00", &info).bluetooth, None, "a late query is dropped");
    }

}
