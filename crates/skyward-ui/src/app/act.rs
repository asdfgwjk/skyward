//! What a control does once it is tapped, typed on or swiped.

use super::*;

impl App {
    /// Carry out a tapped control.
    pub(super) fn act(&mut self, action: Action, now: u64) -> Vec<Effect> {
        let l = self.state.lang;
        // A patch armed on the Root page is for the next tap there and
        // nowhere else: any other control takes it back first.
        if self.state.root_patch_armed && action != Action::RootPatch {
            self.state.root_patch_armed = false;
        }
        match action {
            // The baseband experiment is started only when asked, and its
            // switch does nothing while the runtime is working on it.
            Action::CellularToggle => match &self.state.cellular {
                Cellular::Off | Cellular::Failed(_) => {
                    self.state.cellular = Cellular::Starting;
                    self.state.cellular_data_switching = false;
                    self.refresh();
                    return vec![Effect::Cellular(true)];
                }
                Cellular::On(_) => {
                    self.state.cellular = Cellular::Stopping;
                    self.state.cellular_data_switching = false;
                    self.refresh();
                    return vec![Effect::Cellular(false)];
                }
                Cellular::Starting | Cellular::Stopping => {}
            },
            Action::CellularSimToggle(sim) if (1..=2).contains(&sim) => {
                let index = (sim - 1) as usize;
                let on = !self.state.sim_enabled[index];
                self.state.sim_enabled[index] = on;
                let live = matches!(self.state.cellular, Cellular::On(_) | Cellular::Starting | Cellular::Stopping);
                let data_sim = if self.state.cellular_data[1] { 1 } else { 0 };
                // The data call cannot stay on a card that is being powered
                // down.  Turn mobile data off with it; the data switch remains
                // a separate setting and the user can choose the other card.
                let stop_data = !on && index == data_sim && self.state.cellular_data_on;
                if stop_data {
                    self.state.cellular_data_on = false;
                    if live {
                        self.state.cellular_data_switching = true;
                    }
                }
                self.refresh();
                let mut effects = Vec::new();
                if stop_data && live {
                    effects.push(Effect::CellularData);
                }
                if live {
                    effects.push(Effect::CellularSim { sim, on });
                }
                return effects;
            }
            Action::CellularSimToggle(_) => {}
            Action::CellularDataSwitch => {
                let selected = if self.state.cellular_data[1] { 1 } else { 0 };
                if !self.state.cellular_data_on && !self.state.sim_enabled[selected] {
                    self.refresh();
                    return vec![];
                }
                self.state.cellular_data_on = !self.state.cellular_data_on;
                let live = matches!(self.state.cellular, Cellular::On(_) | Cellular::Starting | Cellular::Stopping);
                if live {
                    self.state.cellular_data_switching = true;
                }
                self.refresh();
                if live {
                    return vec![Effect::CellularData];
                }
            }
            Action::CellularChooseData => {
                self.state.cellular_choosing = true;
                self.row_press = None;
                self.row_art = None;
                self.refresh();
            }
            Action::CellularPickData(sim) if (1..=2).contains(&sim) => {
                self.state.cellular_choosing = false;
                let index = (sim - 1) as usize;
                if !self.state.sim_enabled[index] {
                    self.refresh();
                    return vec![];
                }
                if !self.state.cellular_data[index] {
                    self.state.cellular_data = [false, false];
                    self.state.cellular_data[index] = true;
                    // Choosing the default-data SIM is not turning mobile data
                    // on.  With data already on, move the live call; with data
                    // off, only remember the choice for the next turn-on.
                    let live = matches!(self.state.cellular, Cellular::On(_) | Cellular::Starting | Cellular::Stopping);
                    if self.state.cellular_data_on && live {
                        self.state.cellular_data_switching = true;
                        self.refresh();
                        return vec![Effect::CellularData];
                    }
                }
                self.refresh();
            }
            Action::CellularPickData(_) => {}
            Action::NoticeRow(index) => {
                if self.state.notice_open == Some(index) {
                    self.state.notice_open = None;
                    self.refresh();
                }
                return Vec::new();
            }
            Action::NoticeDelete(index) => {
                if index < self.state.notices.len() {
                    self.state.notices.remove(index);
                    self.state.notice_open = None;
                    if self.state.notices.is_empty() {
                        self.toast = None;
                    }
                    self.refresh();
                }
                return Vec::new();
            }
            Action::ClearNotices => {
                if !self.state.notices.is_empty() {
                    self.state.notices.clear();
                    self.state.notice_open = None;
                    self.state.notice_scroll = 0.0;
                    self.toast = None;
                    self.refresh();
                }
                return Vec::new();
            }
            Action::PowerMenuClose => {
                self.close_power_menu();
                return Vec::new();
            }
            Action::PowerMenu => {
                if self.screen() == Screen::Control {
                    self.stack.pop();
                    self.clear_control();
                    self.settle_page();
                    self.refresh();
                }
                return self.show_power_menu(now);
            }
            Action::Open(s) if s == Screen::Control && self.screen() != Screen::Control => {
                self.arm_control();
                self.stack.push((s, 0.0, Focus::Unset));
                self.settle_page();
                self.refresh();
                return self.arrive_at(s);
            }
            Action::Open(s) => {
                let s = if s == Screen::Decrypt && self.state.data == Data::Open { Screen::DecryptStatus } else { s };
                if self.screen() == Screen::BrowserPage {
                    self.state.browser.menu = false;
                }
                match s {
                    Screen::Modules => {
                        self.state.modules = None;
                        self.state.module_at = None;
                    }
                    Screen::Root => self.state.root_patch_armed = false,
                    Screen::LockSettings => self.state.lock_tab = 0,
                    _ => {}
                }
                if s == Screen::Search && self.screen() == Screen::Home {
                    // The home page looks through everything, whatever page
                    // the field was last opened from.
                    self.state.search_scope = SearchScope::Features;
                }
                if s == Screen::Search
                    && self.screen() == Screen::Home
                    && !self.split_active()
                    && self.frame.as_ref().is_some_and(|fr| fr.fold.is_some())
                {
                    // The bar moves up from where it stands unfolded: a
                    // page easing there for the keys gets there at once.
                    // The madrid home has no search bar, so it uses the
                    // ordinary page opening instead.
                    if let Some((rest, _)) = self.seek.take() {
                        self.top_mut().1 = rest;
                    }
                    self.start_morph(true, now);
                    self.push(s);
                } else {
                    self.open(s);
                }
                return self.arrive_at(s);
            }
            Action::OpenData => return self.open_data(),
            Action::Skip => {
                if self.stack.len() > self.min_stack() {
                    self.leave(true);
                    self.stack.pop();
                    self.settle_page();
                    self.refresh();
                } else if self.split_active() {
                    self.leave(true);
                    *self.top_mut() = (Screen::About, 0.0, Focus::Unset);
                    self.settle_page();
                    self.refresh();
                } else {
                    if self.split.is_none() {
                        self.leave(true);
                    }
                    self.go_home();
                }
            }
            // A lock with the AERA screen lock set does not open: its
            // swipe asks for the credential first.
            Action::Back if self.screen() == Screen::Lock && self.state.lock_credential.is_some() => {
                self.open_lock_ask(crate::lock::LockAskKind::Verify);
                return Vec::new();
            }
            // The lock screen and the control center come and go at once,
            // over the page under them, with no slide across.
            Action::Back if matches!(self.screen(), Screen::Lock | Screen::Control) && self.stack.len() > 1 => {
                let lock = self.screen() == Screen::Lock;
                let control = self.screen() == Screen::Control;
                self.stack.pop();
                if lock {
                    self.clear_lock();
                }
                if control {
                    self.clear_control();
                }
                self.settle_page();
                self.refresh();
                return Vec::new();
            }
            // The file manager's multi-select ends before the page does.
            Action::Back if self.screen() == Screen::Files && self.state.file_multi => {
                self.state.file_multi = false;
                self.state.file_selected.clear();
                self.state.file_delete_armed = false;
                self.refresh();
                return Vec::new();
            }
            // Where a field's keypad is up, going back puts it away first,
            // as a system's own keypad does, and leaves the page on the
            // next go.
            Action::Back if self.state.typing => {
                self.state.typing = false;
                self.refresh();
                return Vec::new();
            }
            // Leaving the credential page takes its question with it.
            Action::Back if self.screen() == Screen::LockCredential => {
                self.state.lock_ask = None;
                return self.back(now);
            }
            Action::Back
                if self.state.bluetooth_prompt.is_some()
                    && matches!(self.screen(), Screen::BluetoothPrompt | Screen::BluetoothPromptInput) =>
            {
                return self.bluetooth_prompt_cancel(now);
            }
            Action::Back | Action::CloseSearch => return self.back(now),
            Action::ExitPage => {
                self.state.file_menu = None;
                if self.screen() == Screen::Files {
                    self.state.file_multi = false;
                    self.state.file_selected.clear();
                    self.state.file_delete_armed = false;
                }
                return self.exit_page(now);
            }
            Action::Theme { dark } => {
                let kind = if dark {
                    crate::theme::ThemeKind::Obsidian
                } else {
                    crate::theme::ThemeKind::Dawn
                };
                if self.state.theme != kind {
                    self.state.theme = kind;
                    self.settle_theme();
                }
            }
            Action::PickTheme(kind) => {
                if self.state.theme != kind || self.state.accent.is_some() {
                    self.state.theme = kind;
                    self.state.accent = None;
                    self.settle_theme();
                }
            }
            // The switch moves at once; the runtime then tells how the WLAN
            // came up, or went off.
            Action::Toggle(Switch::Wlan) => {
                let w = self.state.wlan.as_mut().expect("the WLAN switch shows on a phone whose WLAN is brought up");
                let on = matches!(w.power, Power::Off | Power::Failed(_));
                self.state.wlan_on = on;
                *w = Wlan { power: if on { Power::Starting } else { Power::Off }, ..Wlan::default() };
                self.refresh();
                return vec![Effect::Wlan(on)];
            }
            // The zone the system's gave the clock stays as the one chosen,
            // where it is one the pages list.
            Action::Toggle(Switch::SystemTimeZone) => {
                if self.state.follow_system_zone
                    && let Some(at) = self.state.zone_listed()
                {
                    self.state.time_zone = at;
                }
                self.state.follow_system_zone.toggle();
                self.refresh();
            }
            // The controller switch moves at once; the runtime then says
            // whether the controller came up.
            Action::Toggle(Switch::Bluetooth) => {
                if self.state.bluetooth_busy {
                    return Vec::new();
                }
                let on = !self.state.bluetooth_on;
                self.state.bluetooth_on = on;
                self.state.bluetooth_busy = true;
                self.refresh();
                return vec![Effect::Bluetooth(on)];
            }
            Action::Toggle(switch) => {
                let on = match switch {
                    Switch::Vibrate => &mut self.state.vibrate,
                    Switch::FileTransfer => &mut self.state.file_transfer,
                    Switch::FastCharge => &mut self.state.fast_charge,
                    Switch::Adb => &mut self.state.adb,
                    Switch::Compress => &mut self.state.compress,
                    Switch::Verify => &mut self.state.verify,
                    Switch::Signature => &mut self.state.check_signature,
                    Switch::MergeAfter => &mut self.state.merge_after,
                    Switch::KeepRecovery => &mut self.state.keep_recovery,
                    Switch::DisableAvb => &mut self.state.disable_avb,
                    Switch::ShowPassword => &mut self.state.show_password,
                    Switch::DoubleTap => &mut self.state.double_tap,
                    Switch::RememberPassword => &mut self.state.remember_password,
                    Switch::WlanAuto => &mut self.state.wlan_auto,
                    Switch::WlanRemember => &mut self.state.wlan_remember,
                    Switch::KeepBackups => &mut self.state.keep_backups,
                    Switch::FollowSystemTheme => &mut self.state.follow_system_theme,
                    Switch::NightTheme => &mut self.state.night_theme,
                    Switch::LockAod => &mut self.state.lock_skin.aod,
                    Switch::KernelSuOnline => &mut self.state.kernel_su_online,
                    Switch::KeepSystems => &mut self.state.keep_systems,
                    Switch::Wlan | Switch::Bluetooth | Switch::SystemTimeZone => {
                        unreachable!("the switch is turned above")
                    }
                };
                *on = !*on;
                let now_on = *on;
                self.refresh();
                match switch {
                    Switch::FileTransfer => return vec![Effect::FileTransfer(now_on)],
                    Switch::Adb => return vec![Effect::Adb(now_on)],
                    _ => {}
                }
                if switch == Switch::FastCharge {
                    return vec![Effect::FastCharge(now_on)];
                }
                if matches!(switch, Switch::WlanAuto | Switch::WlanRemember) {
                    return vec![Effect::WlanSettings { auto_join: self.state.wlan_auto, remember: self.state.wlan_remember }];
                }
                if switch == Switch::RememberPassword && !now_on {
                    return vec![Effect::ForgetPassword];
                }
            }
            Action::OpenUsbFiles => {
                self.state.files_before_usb = Some(self.state.files.path.clone());
                self.state.files = Folder::new("/mnt/usb");
                self.open(Screen::FilesOtg);
                return vec![Effect::ReadDir("/mnt/usb".into())];
            }
            Action::EjectUsb => return vec![Effect::EjectUsb],
            Action::ScanUsb => return vec![Effect::ScanUsb],
            Action::ChooseExport => {
                self.choose_partition();
                return Vec::new();
            }
            Action::ExportPartition(at) => return self.export_partition(at),
            Action::StopExport => return vec![Effect::StopExport],
            Action::CloseExport => {
                self.close_export();
                return self.act(Action::Back, now);
            }
            Action::AvbToggle(check) => {
                if let Some(Ok(state)) = self.state.avb.clone()
                    && state.unlocked
                {
                    self.state.avb_pending = match &self.state.avb_pending {
                        Some((_, pending, _)) if *pending == check => None,
                        _ => Some((state.clone(), check, !state.disabled(check))),
                    };
                    self.state.avb_notice = None;
                    self.state.confirm = 0.0;
                    self.refresh();
                }
            }
            Action::CancelAvb => {
                self.state.avb_pending = None;
                self.state.avb_confirming = false;
                self.state.confirm = 0.0;
                self.refresh();
            }
            Action::AvbConfirmOpen => {
                if matches!(self.state.avb_pending, Some((_, _, true))) {
                    self.state.avb_confirming = true;
                    self.state.confirm = 0.0;
                    self.refresh();
                } else {
                    self.say(
                        l.among("没有要关闭的校验", "沒有要關閉的驗證", "There is no check to turn off"),
                        now,
                    );
                }
            }
            Action::VbmetaBackup(place) => {
                self.state.vbmeta_notice = None;
                return vec![Effect::VbmetaBackup { place }];
            }
            Action::VbmetaRestore(i) => {
                let found = match &self.state.vbmeta_copies {
                    Some(Ok(copies)) => copies.get(i).cloned(),
                    _ => None,
                };
                match found {
                    Some(copy) => {
                        self.state.vbmeta_pending = Some(copy);
                        self.state.vbmeta_notice = None;
                        self.state.confirm = 0.0;
                        self.refresh();
                    }
                    None => self.say(
                        l.among("没有这个备份", "沒有這個備份", "That copy is not here"),
                        now,
                    ),
                }
            }
            Action::FindVbmeta => {
                self.state.vbmeta_copies = None;
                self.refresh();
                return vec![Effect::FindVbmeta {
                    storage: self.state.data.storage_open(),
                    usb: self.state.usb_drive.is_some(),
                }];
            }
            Action::ToggleTile(i) => {
                let id = crate::pages::TILES[i].id;
                match self.state.tiles.iter().position(|tile| tile == id) {
                    Some(at) => {
                        self.state.tiles.remove(at);
                    }
                    None => self.state.tiles.push(id.to_string()),
                }
                self.refresh();
            }
            Action::TileColor(i) => {
                let id = crate::pages::TILES[i].id;
                let next = self
                    .state
                    .tile_colors
                    .iter()
                    .find_map(|entry| {
                        let (who, at) = entry.split_once(':')?;
                        (who == id).then(|| at.parse::<usize>().ok()).flatten()
                    })
                    .map_or(0, |at| (at + 1) % crate::pages::TILE_COLORS.len());
                self.state.tile_colors.retain(|entry| entry.split_once(':').is_none_or(|(who, _)| who != id));
                self.state.tile_colors.push(format!("{id}:{next}"));
                self.refresh();
            }
            Action::OpenWallpaper => {
                self.state.layer = Layer::Letters;
                self.open(Screen::Wallpaper);
                return vec![Effect::ReadWallpaper];
            }
            Action::WallpaperSystem => {
                self.state.wallpaper_file = None;
                self.refresh();
            }
            Action::WallpaperPick(k) => {
                if let Some(path) = self.state.wallpaper_files.get(k) {
                    self.state.wallpaper_file = Some(path.clone());
                    self.refresh();
                }
            }
            Action::WallpaperPage(page) => {
                self.state.wallpaper_page = page;
                self.refresh();
            }
            Action::ServeToggle => {
                let root = self.state.serve_dir.trim().to_string();
                return match &self.state.serve {
                    Serving::Running { .. } => vec![Effect::ServeFiles { on: false, root: String::new() }],
                    _ => vec![Effect::ServeFiles { on: true, root }],
                };
            }
            Action::OpenDataApp(at) => {
                if let Some(Ok(list)) = &self.state.data_apps
                    && let Some(app) = list.get(at)
                {
                    let app = app.clone();
                    self.app_opened(app);
                    self.open(Screen::AppInfo);
                }
            }
            Action::OpenSystemApp(at) => {
                if let Some(Ok(list)) = &self.state.system_apps
                    && let Some(app) = list.get(at)
                {
                    let app = app.clone();
                    self.app_opened(app);
                    self.open(Screen::AppInfo);
                }
            }
            Action::AppPage(to) => {
                self.state.app_page = to;
                self.refresh();
                return Vec::new();
            }
            Action::SysPage(to) => {
                self.state.sys_page = to;
                self.refresh();
                return Vec::new();
            }
            Action::SearchApps => {
                self.state.search_scope = SearchScope::Apps;
                self.state.search.clear();
                return self.act(Action::Open(Screen::Search), now);
            }
            Action::AppExport => {
                if let Some(app) = &self.state.app_open {
                    return vec![Effect::ExportApk { dir: app.dir.clone(), package: app.package.clone() }];
                }
            }
            Action::AppToggle => {
                if let Some(app) = &self.state.app_open {
                    return vec![Effect::ToggleApp { package: app.package.clone(), disable: !app.disabled }];
                }
            }
            Action::AppRemove => match &self.state.app_open {
                Some(app) if app.system => self.say(l.among("系统应用不能这样删除。", "系統應用不能這樣刪除。", "A system application cannot be removed this way."), now),
                Some(app) if !self.state.app_armed => {
                    self.state.app_armed = true;
                    self.refresh();
                }
                Some(app) => {
                    let (dir, package) = (app.dir.clone(), app.package.clone());
                    return vec![Effect::RemoveApp { dir, package }];
                }
                None => {}
            },
            Action::Torch => {
                self.state.torch = !self.state.torch;
                self.refresh();
                return vec![Effect::Torch(self.state.torch)];
            }
            Action::PickImage(at) => self.choose_image(at),
            Action::RestoreImage => {
                if let Some(Ok(list)) = &self.state.image_copies
                    && let Some(Some(copy)) = self.state.image_pick.and_then(|at| list.get(at)).map(Some)
                {
                    return vec![Effect::RestoreImage { image: copy.path.clone(), partition: copy.partition.clone() }];
                }
            }
            Action::DeleteImage => {
                if let Some(Ok(list)) = &self.state.image_copies
                    && let Some(copy) = self.state.image_pick.and_then(|at| list.get(at))
                {
                    return vec![Effect::DeleteImage { path: copy.path.clone() }];
                }
            }
            Action::StopRestore => return vec![Effect::StopRestore],
            Action::FileStorage(k) => {
                let root = match k {
                    0 => "/",
                    1 => "/sdcard",
                    2 => crate::files::SD_CARD,
                    _ => "/mnt/usb",
                };
                self.state.file_multi = false;
                self.state.file_selected.clear();
                // The list on the page shown moves to the storage named: the
                // chooser's own folder, not the file manager's behind it.
                let screen = self.screen();
                match screen {
                    Screen::Files => {
                        self.state.files = Folder::new(root);
                        return vec![Effect::ReadDir(root.into())];
                    }
                    Screen::Choose(place) => {
                        self.state.folder_mut(screen).reset(root);
                        return vec![Effect::ReadPlace(place, root.into())];
                    }
                    Screen::ChooseKo(place) => {
                        self.state.folder_mut(screen).reset(root);
                        return vec![Effect::ReadKoPlace(place, root.into())];
                    }
                    other => unreachable!("{other:?} lists no storage"),
                }
            }
            Action::FileSort => {
                self.state.file_sort_set = true;
                self.state.file_sort = match self.state.file_sort {
                    FileSort::Name => FileSort::Size,
                    FileSort::Size => FileSort::Changed,
                    FileSort::Changed => FileSort::Type,
                    FileSort::Type => FileSort::Name,
                };
                self.state.file_selected.clear();
                self.refresh();
                return Vec::new();
            }
            Action::FileOrder => {
                self.state.file_sort_set = true;
                self.state.file_desc = !self.state.file_desc;
                self.refresh();
                return Vec::new();
            }
            Action::FileDirs => {
                self.state.file_sort_set = true;
                self.state.file_dirs_first = !self.state.file_dirs_first;
                self.refresh();
                return Vec::new();
            }
            Action::FileMulti => {
                self.state.file_multi = !self.state.file_multi;
                self.state.file_selected.clear();
                self.state.file_delete_armed = false;
                self.refresh();
                return Vec::new();
            }
            Action::FileSelect(i) => {
                let order = match &self.state.files.entries {
                    Ok(entries) => crate::files::order(&self.state, entries),
                    Err(_) => Vec::new(),
                };
                if let Some(entry) = order.get(i).and_then(|&at| self.state.files.entries.as_ref().ok().and_then(|e| e.get(at))) {
                    let path = std::path::Path::new(&self.state.files.path).join(&entry.name).to_string_lossy().into_owned();
                    if let Some(at) = self.state.file_selected.iter().position(|p| p == &path) {
                        self.state.file_selected.remove(at);
                    } else {
                        self.state.file_selected.push(path);
                    }
                    self.state.file_delete_armed = false;
                    self.refresh();
                }
                return Vec::new();
            }
            Action::FileSelectAll => {
                let all: Vec<String> = match &self.state.files.entries {
                    Ok(entries) => crate::files::order(&self.state, entries)
                        .iter()
                        .map(|&at| std::path::Path::new(&self.state.files.path).join(&entries[at].name).to_string_lossy().into_owned())
                        .collect(),
                    Err(_) => Vec::new(),
                };
                if self.state.file_selected.len() == all.len() {
                    self.state.file_selected.clear();
                } else {
                    self.state.file_selected = all;
                }
                self.refresh();
                return Vec::new();
            }
            Action::ClipSelected(op) => {
                if self.state.file_selected.is_empty() {
                    self.say(l.among("先选几个文件", "先選幾個檔案", "Pick some files first"), now);
                    return Vec::new();
                }
                let paths = std::mem::take(&mut self.state.file_selected);
                self.state.file_multi = false;
                self.state.clip = Some(Clip { op, paths });
                self.refresh();
                return Vec::new();
            }
            Action::DeleteSelected => {
                if self.state.file_selected.is_empty() {
                    self.say(l.among("先选几个文件", "先選幾個檔案", "Pick some files first"), now);
                    return Vec::new();
                }
                if !self.state.file_delete_armed {
                    self.state.file_delete_armed = true;
                    self.say(l.among("再点一次「删除」确认", "再點一次「刪除」確認", "Tap delete again to confirm"), now);
                    return Vec::new();
                }
                let paths = std::mem::take(&mut self.state.file_selected);
                self.state.file_multi = false;
                self.state.file_delete_armed = false;
                self.refresh();
                return vec![Effect::Delete(paths)];
            }
            Action::ServePick => {
                self.state.serve_picking = true;
                let folder = self.state.serve_dir.trim().to_string();
                self.state.files = Folder::new(&folder);
                self.open(Screen::Files);
                return vec![Effect::ReadDir(folder)];
            }
            Action::ServeUseHere => {
                let folder = self.state.files.path.clone();
                let was = matches!(self.state.serve, Serving::Running { .. });
                self.state.serve_dir = folder.clone();
                self.state.serve_picking = false;
                // The file manager was opened from the transfer page: leave
                // it for the page under it rather than climbing its folders.
                let mut fx = Vec::new();
                if !self.try_leave(Screen::Files, false, now, &mut fx, false) {
                    return fx;
                }
                self.leave(true);
                self.stack.pop();
                self.settle_page();
                self.refresh();
                if was {
                    fx.push(Effect::ServeFiles { on: true, root: folder });
                }
                return fx;
            }
            Action::WallpaperPickFolder => {
                self.state.wallpaper_picking = true;
                let folder = match self.state.wallpaper_dir.trim() {
                    "" => "/sdcard".to_string(),
                    dir => dir.to_string(),
                };
                self.state.files = Folder::new(&folder);
                self.open(Screen::Files);
                return vec![Effect::ReadDir(folder)];
            }
            Action::WallpaperUseHere => {
                let folder = self.state.files.path.clone();
                self.state.wallpaper_dir = folder;
                self.state.wallpaper_picking = false;
                // The file manager was opened from the wallpaper page: leave
                // it for the page under it rather than climbing its folders.
                let mut fx = Vec::new();
                if !self.try_leave(Screen::Files, false, now, &mut fx, false) {
                    return fx;
                }
                self.leave(true);
                self.stack.pop();
                self.settle_page();
                self.refresh();
                fx.push(Effect::ReadWallpaper);
                return fx;
            }
            Action::ToDrive(op) | Action::ToPhone(op) => {
                let to_drive = matches!(action, Action::ToDrive(_));
                if to_drive && !matches!(self.state.usb_drive, Some(UsbDrive::Shown)) {
                    self.say(l.among("请先连接 U 盘", "請先連接 USB 隨身碟", "Connect a USB drive first"), now);
                    return Vec::new();
                }
                let Some(entry) = &self.state.file else { return Vec::new() };
                let path = std::path::Path::new(&self.state.files.path).join(&entry.name).to_string_lossy().into_owned();
                self.state.clip = Some(Clip { op, paths: vec![path] });
                if to_drive {
                    self.state.files_before_usb.get_or_insert_with(|| self.state.files.path.clone());
                    self.state.files = Folder::new("/mnt/usb");
                    self.open(Screen::FilesOtg);
                    return vec![Effect::ReadDir("/mnt/usb".into())];
                }
                let back = self.state.files_before_usb.take().unwrap_or_else(|| "/data/media/0".into());
                self.state.files = Folder::new(&back);
                self.open(Screen::Files);
                return vec![Effect::ReadDir(back)];
            }
            Action::FetchFromFile => {
                let at = "/sdcard/Download/link.txt";
                match std::fs::read_to_string(at) {
                    Ok(text) => self.fetch_link_from(&text, now),
                    Err(e) => self.say(&format!("{e:#}"), now),
                }
            }
            Action::FetchStart => {
                let url = self.state.fetch_url.trim().to_string();
                if url.is_empty() {
                    self.say(l.among("先输入一个网址。", "先輸入一個網址。", "Type an address first."), now);
                } else if !matches!(self.state.fetch, Fetch::Running { .. }) {
                    return vec![Effect::FetchUrl(url)];
                }
            }
            Action::FetchStop => {
                if matches!(self.state.fetch, Fetch::Running { .. }) {
                    return vec![Effect::StopFetch];
                }
            }
            Action::HomeWallpaper(which) => {
                let which = which.min(3);
                if self.state.wallpaper != which {
                    self.state.wallpaper = which;
                    self.refresh();
                }
            }
            Action::Accent(rgb) => {
                self.state.accent = rgb;
                self.refresh();
            }
            Action::HomeGroup(group) => {
                if match group {
                    HomeGroupId::Fixed | HomeGroupId::More => true,
                    HomeGroupId::Section(at) => at < crate::app::default_sections().len(),
                } {
                    self.forget_home_return();
                    self.state.home_group = Some(group);
                    self.refresh();
                }
            }
            Action::HomeGroupClose => {
                if self.state.home_group.take().is_some() {
                    self.forget_home_return();
                    self.refresh();
                }
            }
            Action::HomeGroupPick(entry) => {
                // The popup belongs to the home page it was opened on. A page
                // chosen from it opens with the popup still under it, and
                // going back folds the page into the tile it came from. The
                // page is also a task from the moment it opens: backing out
                // leaves it running in the task cards without a swipe up.
                self.remember_home_return(entry);
                let effects = self.act(entry.action(), now);
                if self.screen() != Screen::Home {
                    self.state.keep_on_back = true;
                }
                return effects;
            }
            Action::RecentPick(at) => {
                if let Some(recent) = self.state.recents.get(at).cloned() {
                    self.state.recents.remove(at);
                    self.state.recents_open = false;
                    self.state.recents_from_page = false;
                    self.recents_slide = None;
                    let effects = self.act(Action::Open(recent.screen), now);
                    self.state.keep_on_back = true;
                    return effects;
                }
            }
            Action::RecentClear => {
                let browser = self.state.recents.iter().any(|recent| {
                    matches!(
                        recent.screen,
                        Screen::BrowserPage
                            | Screen::BrowserDownloads
                            | Screen::BrowserBookmarks
                            | Screen::BrowserHistory
                            | Screen::BrowserSettings
                    )
                });
                let media = self.state.recents.iter().any(|recent| matches!(recent.screen, Screen::Media | Screen::MediaViewer));
                self.state.recents.clear();
                self.state.recents_open = false;
                self.state.recents_from_page = false;
                self.state.keep_on_back = false;
                self.state.recents_focus = 0;
                self.state.recents_pos = 0.0;
                self.recents_slide = None;
                self.recents_swipe = None;
                let mut fx = Vec::new();
                if browser {
                    self.state.browser.reset_session();
                    fx.push(Effect::StopBrowser);
                }
                if media {
                    self.state.media.reset_session();
                    fx.push(Effect::StopMedia);
                }
                self.refresh();
                return fx;
            }
            Action::RootManagerInstall | Action::RootManagerDownload | Action::RootManagerRemove => {
                if self.state.data != Data::Open {
                    self.say(l.among("请先打开数据分区", "請先開啟資料分割區", "Open the data partition first"), now);
                    return Vec::new();
                }
                if self.state.root_manager_fetching || self.state.kernel_su_job.as_ref().is_some_and(|j| j.outcome.is_none()) {
                    self.say(l.among("根部工作还在进行，请稍候", "根部工作還在進行，請稍候", "A root job is still running; wait for it"), now);
                    return Vec::new();
                }
                let Some(manager) = self.root_manager().cloned() else {
                    self.say(l.among("还没有读到管理器状态", "還沒有讀到管理器狀態", "The manager state has not been read yet"), now);
                    return Vec::new();
                };
                match action {
                    Action::RootManagerRemove => {
                        if !manager.installed {
                            self.say(l.among("管理器尚未安装", "管理器尚未安裝", "The manager is not installed"), now);
                            return Vec::new();
                        }
                        match super::manager_install::stage_remove(&manager.package) {
                            Ok(()) => self.say(
                                l.among(
                                    "管理器将在下一次启动 Android 后卸载",
                                    "管理器將在下一次啟動 Android 後解除安裝",
                                    "The manager will be removed when Android next boots",
                                ),
                                now,
                            ),
                            Err(why) => self.report(
                                &l.among(
                                    format!("无法安排管理器卸载：{why}"),
                                    format!("無法安排管理器解除安裝：{why}"),
                                    format!("Could not schedule the manager removal: {why}"),
                                ),
                                now,
                            ),
                        }
                    }
                    Action::RootManagerInstall => {
                        let Some(saved) = manager.saved.as_deref() else {
                            // No APK is saved: fetch the provider's own manager
                            // instead of installing another provider's file.
                            self.state.root_manager_fetching = true;
                            self.refresh();
                            return vec![Effect::FetchRootManager { channel: self.state.root_provider }];
                        };
                        match super::manager_install::stage(saved, false) {
                            Ok(()) => self.say(
                                l.among(
                                    "管理器将在下一次启动 Android 后安装",
                                    "管理器將在下一次啟動 Android 後安裝",
                                    "The manager will be installed when Android next boots",
                                ),
                                now,
                            ),
                            Err(why) => self.report(
                                &l.among(
                                    format!("无法安排管理器安装：{why}"),
                                    format!("無法安排管理器安裝：{why}"),
                                    format!("Could not schedule the manager install: {why}"),
                                ),
                                now,
                            ),
                        }
                    }
                    Action::RootManagerDownload => {
                        self.state.root_manager_fetching = true;
                        self.refresh();
                        return vec![Effect::FetchRootManager { channel: self.state.root_provider }];
                    }
                    _ => unreachable!(),
                }
                self.refresh();
                return Vec::new();
            }
            Action::KernelSuKmi(at) => {
                self.set_kernel_su_kmi(at);
                return self.back(now);
            }
            Action::KernelSuModuleBuiltIn => {
                self.state.kernel_su_ko = None;
                self.refresh();
                return Vec::new();
            }
            Action::ChooseKoEntry(i) => {
                let screen = self.screen();
                let Screen::ChooseKo(place) = screen else { unreachable!("only a place's folder is chosen into a module") };
                let folder = self.state.folder(screen);
                let order = folder.entries.as_ref().map(|entries| crate::files::order(&self.state, entries)).unwrap_or_default();
                let at = order.get(i).copied().unwrap_or(i);
                let entry = folder.entry(at).clone();
                let path = folder.inside(&entry.name);
                match entry.kind {
                    FileKind::Folder { .. } | FileKind::Link { folder: true, .. } => {
                        let scroll = self.top().1;
                        self.state.folder_mut(screen).leave(scroll);
                        return vec![Effect::ReadKoPlace(place, path)];
                    }
                    FileKind::File | FileKind::Link { folder: false, .. } => {
                        if std::path::Path::new(&entry.name).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("ko")) {
                            self.state.kernel_su_ko = Some(path);
                            return self.back(now);
                        }
                        self.say(l.pick(texts::kernel_su::NOT_KO), now);
                    }
                    FileKind::Special => unreachable!("a place lists no special files"),
                }
                return Vec::new();
            }
            Action::CheckRootUpdates => {
                if self.state.data != Data::Open {
                    self.say(l.pick(texts::kernel_su::NO_DATA), now);
                    return Vec::new();
                }
                return vec![Effect::CheckRootUpdates { channel: self.state.root_provider }];
            }
            Action::RestoreKernelSu => {
                if self.state.data != Data::Open {
                    self.say(l.pick(texts::kernel_su::NO_DATA), now);
                } else if self.state.kernel_su_job.as_ref().is_some_and(|j| j.outcome.is_none()) {
                    let name = self.root_provider_name();
                    let said = l.among(
                        format!("正在写入{name}，请等待完成。"),
                        format!("正在寫入{name}，請等待完成。"),
                        format!("{name} is being written; wait for it to finish."),
                    );
                    self.say(&said, now);
                } else {
                    self.kernel_su_started();
                    return vec![Effect::RestoreKernelSu];
                }
            }
            Action::ModuleOpen(at) => {
                if self.state.modules.as_ref().is_some_and(|r| r.as_ref().is_ok_and(|list| at < list.len())) {
                    self.open_module(at);
                    self.open(Screen::ModuleInfo);
                    return self.arrive_at(Screen::ModuleInfo);
                }
            }
            Action::ModuleToggle(at) => {
                if let Some(Ok(list)) = &self.state.modules
                    && let Some(module) = list.get(at).filter(|module| module.editable)
                {
                    return vec![Effect::ModuleSwitch { id: module.id.clone(), on: !module.enabled }];
                }
            }
            Action::LspToggle(at) => return self.lsp_toggle(at),
            Action::ModuleDisableAll => {
                if let Some(Ok(list)) = &self.state.modules {
                    return list
                        .iter()
                        .filter(|module| module.editable && module.enabled)
                        .map(|module| Effect::ModuleSwitch { id: module.id.clone(), on: false })
                        .collect();
                }
            }
            Action::LockAsk(kind) => {
                if kind != crate::lock::LockAskKind::Verify {
                    self.open_lock_ask(kind);
                }
                return Vec::new();
            }
            Action::LockAskSubmit => return self.lock_ask_submit(now),
            Action::LockFingerprint => {
                if let Some(credential) = &self.state.lock_credential {
                    let kind = if credential.fingerprint {
                        crate::lock::LockAskKind::DisableFingerprint
                    } else {
                        crate::lock::LockAskKind::EnableFingerprint
                    };
                    self.open_lock_ask(kind);
                }
                return Vec::new();
            }
            Action::LockAodFingerprint => {
                if self.state.lock_credential.as_ref().is_some_and(|credential| credential.fingerprint) {
                    self.state.lock_skin.aod_fingerprint = !self.state.lock_skin.aod_fingerprint;
                    self.refresh();
                }
                return Vec::new();
            }
            Action::LockTab(tab) => {
                if tab < 4 {
                    self.state.lock_tab = tab;
                    self.refresh();
                }
                return Vec::new();
            }
            Action::LockClock(style) => {
                self.state.lock_skin.clock = style.min(2);
                self.refresh();
                return Vec::new();
            }
            Action::LockClockPlace(place) => {
                self.state.lock_skin.clock_placement = place.min(2);
                self.refresh();
                return Vec::new();
            }
            Action::LockClockColour(colour) => {
                self.state.lock_skin.clock_colour = colour.min(2);
                self.refresh();
                return Vec::new();
            }
            Action::LockClockRgb(rgb) => {
                self.state.lock_skin.clock_rgb = rgb;
                self.state.lock_skin.clock_colour = 2;
                self.refresh();
                return Vec::new();
            }
            Action::LockDateStyle(style) => {
                self.state.lock_skin.date_style = style.min(4);
                self.refresh();
                return Vec::new();
            }
            Action::LockDateColour(colour) => {
                self.state.lock_skin.date_colour = colour.min(2);
                self.refresh();
                return Vec::new();
            }
            Action::LockDatePlace(place) => {
                self.state.lock_skin.date_placement = place.min(2);
                self.refresh();
                return Vec::new();
            }
            Action::LockUnlock(unlock) => {
                self.state.lock_skin.unlock = unlock.min(2);
                self.refresh();
                return Vec::new();
            }
            Action::LockAnimation(animation) => {
                self.state.lock_skin.animation = animation.min(1);
                self.refresh();
                return Vec::new();
            }
            Action::LockReset => {
                let defaults = crate::lock::LockSkin::default();
                match self.state.lock_tab {
                    0 => {
                        let (clock, placement, size, colour, rgb) =
                            (defaults.clock, defaults.clock_placement, defaults.clock_size, defaults.clock_colour, defaults.clock_rgb);
                        let skin = &mut self.state.lock_skin;
                        (skin.clock, skin.clock_placement, skin.clock_size, skin.clock_colour, skin.clock_rgb) =
                            (clock, placement, size, colour, rgb);
                    }
                    1 => {
                        let skin = &mut self.state.lock_skin;
                        (skin.date_style, skin.date_size, skin.date_colour, skin.date_placement) =
                            (defaults.date_style, defaults.date_size, defaults.date_colour, defaults.date_placement);
                    }
                    2 => {
                        self.state.wallpaper_file = None;
                        self.state.wallpaper_dim = 0.35;
                        self.state.wallpaper_zoom = 1.0;
                        self.state.wallpaper_pan_x = 0.5;
                        self.state.wallpaper_pan_y = 0.5;
                        self.state.lock_blur = 0.0;
                    }
                    _ => {
                        let skin = &mut self.state.lock_skin;
                        (skin.aod, skin.aod_brightness, skin.owner, skin.unlock, skin.animation) =
                            (defaults.aod, defaults.aod_brightness, defaults.owner, defaults.unlock, defaults.animation);
                    }
                }
                self.refresh();
                return Vec::new();
            }
            Action::PickRootProvider(at) => {
                if matches!(at, 1 | 2) {
                    self.state.root_provider = at;
                    self.state.root_patch_armed = false;
                    self.refresh();
                }
                return Vec::new();
            }
            Action::PickRootSlot(at) => {
                if at < 2 {
                    self.state.root_slot = Some(if at == 0 { Slot::A } else { Slot::B });
                    self.state.root_patch_armed = false;
                    self.refresh();
                }
                return Vec::new();
            }
            Action::RootPatch => {
                let armed = std::mem::take(&mut self.state.root_patch_armed);
                if !armed {
                    self.state.root_patch_armed = true;
                    self.refresh();
                    return Vec::new();
                }
                return self.root_write(now);
            }
            Action::ModuleRemove(at) => {
                if let Some(Ok(list)) = &self.state.modules
                    && let Some(module) = list.get(at).filter(|module| module.editable)
                {
                    return vec![Effect::ModuleRemove { id: module.id.clone(), on: !module.removing }];
                }
            }
            Action::ModulesCheckUpdates => {
                if self.state.data != Data::Closed {
                    return vec![Effect::CheckModuleUpdates];
                }
            }
            Action::InstallAsModule => return vec![Effect::ModuleInstall { path: self.entry_path() }],
            Action::PowerChoose(row) => return self.power_choose(row),
            Action::PowerAnswer(row) => return self.power_answer(row),
            // Taking the screen from the control center puts the center
            // away first, as the phone's own does, so the picture is of the
            // page under it.
            Action::Shot => {
                let mut fx = Vec::new();
                if self.screen() == Screen::Control {
                    fx.extend(self.act(Action::Back, now));
                }
                fx.push(Effect::Screenshot { storage: self.state.place_open(Place::Storage) });
                return fx;
            }
            // The tile turns the panel off now, as a short press of the
            // power key does; it does not go through the key's chord, which
            // has no release to end it here.
            Action::Sleep => {
                let mut fx = self.sleep(now);
                fx.push(Effect::Ticks);
                return fx;
            }
            Action::Slider(Slider::LockBlur) => {}
            Action::MountToggle(i) => {
                if self.state.mount_failure.take().is_some() {
                    self.refresh();
                }
                let row = &self.state.mounts.as_ref().expect("a partition toggled is one the page lists")[i];
                let base = row.base.clone();
                return vec![if row.mounted { Effect::Unmount(base) } else { Effect::Mount(base) }];
            }
            Action::RebootTarget(i) => {
                self.state.reboot = i;
                // What emergency download does stands above its control,
                // which the page eases on to where the screen cannot hold
                // both under the choices.
                let which = reboot_confirm(TARGETS[i]);
                if which == Confirm::Edl {
                    self.bring = Some((Action::Confirm(which), Some(now)));
                }
                self.refresh();
            }
            Action::WipeItem(item) => {
                let k = WIPES.iter().position(|&w| w == item).expect("the page offers only what it lists");
                self.state.wipe[k] = !self.state.wipe[k];
                self.refresh();
            }
            // What the reset chosen wipes and keeps shows under the
            // choices, to be read on the way down to its control.
            Action::ResetKeep(keep) => {
                self.state.reset_keep = Some(keep);
                self.refresh();
            }
            // A reset that cannot start yet says what it waits for.
            Action::Confirm(Confirm::FactoryReset) if self.reset_waits(now) => {}
            Action::Confirm(_) => self.say(l.pick(texts::toast::SLIDE_RIGHT), now),
            Action::Slider(_) | Action::Pattern => {}
            Action::Sideload => match self.state.install {
                Install::Idle | Install::Finished { .. } => {
                    self.begin_install(Install::Starting, Source::Computer, None);
                    if self.screen() == Screen::Installing {
                        self.refresh();
                    } else {
                        self.open(Screen::Installing);
                    }
                    return vec![Effect::Sideload];
                }
                _ => self.say(l.pick(INSTALL_UNFINISHED), now),
            },
            Action::FlashPartition(k) => {
                if let Install::Choosing(choice) = &mut self.state.install {
                    choice.partition = k;
                    self.refresh();
                }
            }
            Action::FlashSlots(pick) => {
                if let Install::Choosing(choice) = &mut self.state.install {
                    choice.pick = pick;
                    self.refresh();
                }
            }
            Action::SystemSize(k) => {
                if let Install::SystemChoosing(choice) = &mut self.state.install {
                    choice.size = k;
                    self.refresh();
                }
            }
            Action::PickSystem(who) => {
                if self.state.systems_work.is_none() {
                    self.state.system_pick = Some(who);
                    self.state.asking_delete = false;
                    self.state.confirm = 0.0;
                    self.refresh();
                }
            }
            Action::RebootTo(target) => {
                if self.refuses_to_leave(now) {
                    return Vec::new();
                }
                return vec![Effect::Reboot(target)];
            }
            Action::EnterRecovery => return vec![Effect::EnterRecovery],
            Action::Dismiss => {
                self.go_home();
                return vec![Effect::Dismiss];
            }
            Action::PickEntry(op) => {
                let path = self.entry_path();
                self.state.clip = Some(Clip { op, paths: vec![path] });
                return self.back(now);
            }
            // A folder cannot go inside itself, and an entry moved to the
            // folder it is in stays put: the entry stays picked for another
            // folder.
            Action::NewFolder | Action::NewFile => {
                self.state.file_menu = None;
                self.state.new_name.clear();
                self.state.layer = Layer::Letters;
                self.open(if action == Action::NewFolder { Screen::NewFolder } else { Screen::NewFile });
            }
            Action::OpenFolderMenu => {
                self.state.file_menu = Some(FileMenu::Create);
                self.refresh();
            }
            Action::OpenSortMenu => {
                self.state.file_menu = Some(FileMenu::Sort);
                self.refresh();
            }
            Action::FileSortPick(sort) => {
                self.state.file_sort_set = true;
                self.state.file_sort = sort;
                self.state.file_selected.clear();
                self.state.file_menu = None;
                self.refresh();
                return Vec::new();
            }
            Action::FileRefresh => {
                self.state.file_menu = None;
                let screen = self.screen();
                let folder = self.state.folder(screen).path.clone();
                return vec![match screen {
                    Screen::Choose(place) => Effect::ReadPlace(place, folder),
                    Screen::ChooseKo(place) => Effect::ReadKoPlace(place, folder),
                    _ => Effect::ReadDir(folder),
                }];
            }
            Action::FileView => {
                self.state.file_grid = !self.state.file_grid;
                self.state.file_menu = None;
                self.refresh();
                return Vec::new();
            }
            Action::CompressSelected => {
                if self.state.file_selected.is_empty() {
                    return Vec::new();
                }
                let paths = std::mem::take(&mut self.state.file_selected);
                let folder = self.state.files.path.clone();
                let into = archive_path(l, &folder, &paths);
                self.state.file_multi = false;
                self.state.file_delete_armed = false;
                self.refresh();
                return vec![Effect::Compress { paths, into }];
            }
            Action::FileSearch => {
                self.state.file_menu = None;
                self.state.search_scope = SearchScope::Files;
                self.state.search.clear();
                let screen = self.screen();
                let (folder, pick) = match screen {
                    Screen::Files => (Some(self.state.files.clone()), None),
                    Screen::Choose(_) | Screen::ChooseKo(_) => {
                        (Some(self.state.folder(screen).clone()), Some(screen))
                    }
                    _ => (None, None),
                };
                self.state.search_folder = folder;
                self.state.search_pick = pick;
                return self.act(Action::Open(Screen::Search), now);
            }
            Action::CloseFileMenu => {
                self.state.file_menu = None;
                self.refresh();
                return Vec::new();
            }
            Action::OpenFoundEntry(i) => {
                let pick = self.state.search_pick;
                self.state.search_pick = None;
                self.state.search_folder = None;
                let fx = self.back(now);
                let mut out = fx;
                let action = match (pick, self.screen()) {
                    (Some(screen), now) if screen == now && matches!(screen, Screen::Choose(_)) => Action::ChooseEntry(i),
                    (Some(screen), now) if screen == now && matches!(screen, Screen::ChooseKo(_)) => Action::ChooseKoEntry(i),
                    _ => Action::OpenEntry(i),
                };
                out.extend(self.act(action, now));
                return out;
            }
            Action::TickEntries | Action::TickEntry(_) | Action::TickAll | Action::PickTicked(_) | Action::DeleteTicked => {}
            Action::Paste => {
                let clip = self.state.clip.clone().expect("only a picked entry is pasted");
                let folder = std::path::Path::new(&self.state.files.path).to_path_buf();
                let fx = Vec::new();
                for path in &clip.paths {
                    let path = std::path::Path::new(path);
                    let name = path.file_name().map_or_else(|| path.to_string_lossy().into_owned(), |n| n.to_string_lossy().into_owned());
                    if folder.starts_with(path) {
                        self.say(&texts::toast::inside_itself(l, name), now);
                        return fx;
                    }
                }
                if clip.op == FileOp::Move && clip.paths.iter().all(|p| std::path::Path::new(p).parent() == Some(folder.as_path())) {
                    let name = clip.paths.first().and_then(|p| std::path::Path::new(p).file_name()).map_or(String::new(), |n| n.to_string_lossy().into_owned());
                    self.say(&texts::toast::already_there(l, name), now);
                    return fx;
                }
                return vec![Effect::Paste { op: clip.op, paths: clip.paths, into: self.state.files.path.clone(), clash: None }];
            }
            Action::Unpick => {
                self.state.clip = None;
                self.refresh();
            }
            Action::RenameEntry => {
                self.state.new_name = self.state.file.as_ref().expect("the file page shows an entry").name.clone();
                self.state.caret = self.state.new_name.chars().count();
                self.state.layer = Layer::Letters;
                self.open(Screen::Rename);
            }
            Action::EditEntry => return vec![Effect::OpenText(self.entry_path())],
            Action::InstallEntry => {
                let size = self.state.file.as_ref().expect("the file page shows an entry").size;
                return self.install_opened(self.entry_path(), size, now);
            }
            Action::SaveText | Action::LeaveEditor { save: true } => {
                self.leaving_saved = action != Action::SaveText;
                let ed = self.state.editor.as_ref().expect("the editor page shows a file");
                return vec![Effect::SaveText { path: ed.path.clone(), bytes: ed.bytes() }];
            }
            Action::LeaveEditor { save: false } => self.leave_editor(),
            Action::OpenPermissions => self.open(Screen::Permissions),
            Action::ModeBit(bit) => {
                let mode = self.state.file.as_ref().expect("the permissions page shows an entry").mode;
                return vec![Effect::SetMode { path: self.entry_path(), mode: (mode ^ bit) & 0o7777 }];
            }
            Action::AskDelete => {
                self.state.asking_delete = true;
                self.state.confirm = 0.0;
                self.refresh();
            }
            Action::Resolve(choice) => {
                let (clip, into, _) = self.state.clash.take().expect("a choice answers a clash");
                self.leave(true);
                self.stack.pop();
                self.settle_page();
                self.refresh();
                // Skipping the one entry picked leaves nothing to do.
                if choice == ClashChoice::Skip {
                    self.state.clip = None;
                    return Vec::new();
                }
                return vec![Effect::Paste { op: clip.op, paths: clip.paths, into, clash: Some(choice) }];
            }
            Action::StopJob => {
                let job = self.state.job.as_mut().expect("only work under way is stopped");
                if job.outcome.is_none() && !job.stopping {
                    job.stopping = true;
                    self.refresh();
                    return vec![Effect::StopJob];
                }
            }
            Action::StopRelabel => {
                let job = self.state.relabel.as_mut().expect("only work under way is stopped");
                if job.outcome.is_none() && !job.stopping {
                    job.stopping = true;
                    self.refresh();
                    return vec![Effect::StopRelabel];
                }
            }
            Action::OpenFilesystem(k) => {
                self.state.fs_chosen = k;
                self.state.fs_action = FsAction::Repair;
                self.open(Screen::Filesystem);
            }
            Action::ChooseFs(choice) => {
                let row = self.fs_row().expect("the page of a partition shows one that was read");
                let action = match choice {
                    FsChoice::Repair => FsAction::Repair,
                    FsChoice::Remake(k) => FsAction::Remake(row.others[k].clone()),
                };
                self.state.fs_action = action;
                self.refresh();
            }
            Action::ScreenOff(k) => {
                self.state.screen_off = k;
                self.refresh();
            }
            Action::TimeZone(k) => {
                self.state.time_zone = k;
                self.state.follow_system_zone = false;
                self.refresh();
            }
            Action::Language(l) => {
                self.state.lang = l;
                self.state.language_chosen = true;
                self.refresh();
            }
            Action::BackupPart(k) => {
                self.state.backup[k].toggle();
                self.refresh();
            }
            Action::BackupTo(place) => {
                self.state.backup_to = place;
                self.refresh();
            }
            // All a backup holds is ticked to restore at first.
            Action::OpenBackup(i) => {
                let entry = self.state.backups[i].clone();
                let parts = entry.held.as_ref().map_or([false; 5], |h| h.parts);
                self.state.restore = Some((entry, parts));
                self.state.asking_delete = false;
                self.open(Screen::RestoreBackup);
            }
            Action::RestorePart(k) => {
                let (_, parts) = self.state.restore.as_mut().expect("the restore page shows a backup");
                parts[k].toggle();
                self.refresh();
            }
            Action::StopBackup => {
                let job = self.state.backup_job.as_mut().expect("only work under way is stopped");
                if job.outcome.is_none() && !job.stopping {
                    job.stopping = true;
                    self.refresh();
                    return vec![Effect::StopBackup];
                }
            }
            Action::LogPart(k) => {
                self.state.logs[k].toggle();
                self.refresh();
            }
            Action::LogsTo(k) => {
                self.state.logs_to = k;
                self.refresh();
            }
            Action::ExportLogs => {
                let chosen = self.state.logs_chosen();
                let (recovery, kernel, system, last_start) = (
                    chosen.contains(&Log::Recovery),
                    chosen.contains(&Log::Kernel),
                    chosen.contains(&Log::System),
                    chosen.contains(&Log::LastStart),
                );
                let storage = self.state.logs_to == 1;
                if !recovery && !kernel {
                    self.say(l.pick(texts::toast::CHOOSE_LOGS), now);
                } else if storage && !self.state.data.storage_open() {
                    self.say(l.pick(DECRYPT_FIRST), now);
                } else {
                    return vec![Effect::ExportLogs { recovery, kernel, system, last_start, storage }];
                }
            }
            Action::PickSlot(slot) => {
                self.state.next_slot = Some(slot);
                self.refresh();
            }
            Action::ImeToggle => {
                self.state.chinese = !self.state.chinese;
                self.state.pinyin.enabled = self.state.chinese;
                self.state.pinyin.clear();
                self.state.composing.clear();
                self.refresh();
                return Vec::new();
            }
            Action::ImePick(k) => {
                if (self.screen() == Screen::Search || self.state.typing)
                    && let Some(word) = self.state.pinyin.take_candidate_at(k)
                {
                    self.insert_typed(&word);
                    self.state.composing = self.state.pinyin.buffer.clone();
                    self.edits += 1;
                    self.refresh_above_keyboard();
                }
                return Vec::new();
            }
            // A key let go once the screen lock takes nothing types nothing.
            Action::Type(_) if self.screen() == Screen::Decrypt && !self.lock_takes() => {}
            Action::ClearCode => {
                if self.screen() == Screen::Decrypt {
                    self.state.code.clear();
                    self.entering();
                    self.refresh();
                }
                return Vec::new();
            }
            Action::Type(cap) if self.screen() == Screen::BrowserPage => return self.browser_typed(cap),
            Action::Type(cap) if self.screen() == Screen::Terminal => return self.term_typed(cap),
            Action::Type(cap) if self.screen() == Screen::Editor => self.edit_typed(cap),
            Action::Type(cap) => return self.type_key(cap, now),
            Action::Caret => {}
            Action::Edit(part) => self.edit_part(part, now),
            Action::TermKey(key) => {
                let Some(term) = self.term.as_mut() else { return Vec::new() };
                let bytes = term.key(key);
                let running = term.running;
                self.refresh();
                if running && !bytes.is_empty() {
                    return vec![Effect::TermInput(bytes)];
                }
            }
            Action::ClearSearch => {
                self.state.search.clear();
                self.state.pinyin.clear();
                self.state.composing.clear();
                self.edits += 1;
                self.refresh();
            }
            Action::OpenEntry(i) => {
                let order = match &self.state.files.entries {
                    Ok(entries) => crate::files::order(&self.state, entries),
                    Err(_) => Vec::new(),
                };
                let at = order.get(i).copied().unwrap_or(i);
                let entry = self.state.files.entry(at).clone();
                match entry.kind {
                    FileKind::Folder { .. } | FileKind::Link { folder: true, .. } => {
                        let scroll = self.top().1;
                        self.state.files.leave(scroll);
                        return vec![Effect::ReadDir(self.state.files.inside(&entry.name))];
                    }
                    FileKind::File if matches!(files::file_type(&entry.name), FileType::Text | FileType::Code) => {
                        return vec![Effect::OpenText(self.state.files.inside(&entry.name))];
                    }
                    _ if installs(&entry) => {
                        let path = self.state.files.inside(&entry.name);
                        return self.install_opened(path, entry.size, now);
                    }
                    FileKind::File | FileKind::Link { folder: false, .. } | FileKind::Special => {
                        self.state.file = Some(entry);
                        self.open(Screen::FileInfo);
                    }
                }
            }
            // A shell already running goes to the folder; otherwise one starts
            // there.
            Action::TerminalHere => {
                let folder = self.state.files.path.clone();
                let running = self.term.as_ref().is_some_and(|term| term.running);
                self.open(Screen::Terminal);
                self.state.layer = Layer::Letters;
                if running {
                    return vec![Effect::ShellTo(folder)];
                }
                self.shell_folder = folder.clone();
                return vec![Effect::StartShell(folder)];
            }
            Action::ChooseEntry(i) => {
                let screen = self.screen();
                let Screen::Choose(place) = screen else { unreachable!("only a place's folder is chosen in") };
                let folder = self.state.folder(screen);
                let order = folder.entries.as_ref().map(|entries| crate::files::order(&self.state, entries)).unwrap_or_default();
                let at = order.get(i).copied().unwrap_or(i);
                let entry = folder.entry(at).clone();
                let path = folder.inside(&entry.name);
                match entry.kind {
                    FileKind::Folder { .. } | FileKind::Link { folder: true, .. } => {
                        let scroll = self.top().1;
                        self.state.folder_mut(screen).leave(scroll);
                        return vec![Effect::ReadPlace(place, path)];
                    }
                    FileKind::File | FileKind::Link { folder: false, .. } => {
                        return self.install_file(place, path, entry.size, now);
                    }
                    FileKind::Special => unreachable!("a place lists no special files"),
                }
            }
            Action::OpenAncestor(depth) => {
                let screen = self.screen();
                if let Some(path) = self.state.folder(screen).ancestor(depth) {
                    return vec![match screen {
                        Screen::Choose(place) => Effect::ReadPlace(place, path),
                        Screen::ChooseKo(place) => Effect::ReadKoPlace(place, path),
                        _ => Effect::ReadDir(path),
                    }];
                }
            }
            Action::JoinSaved(i) => {
                let w = self.state.wlan.as_ref().expect("networks show on a phone whose WLAN is brought up");
                let Some(saved) = w.saved.get(i) else { return Vec::new() };
                return vec![Effect::JoinSaved(saved.ssid.clone())];
            }
            Action::JoinNetwork(i) => {
                let w = self.state.wlan.as_ref().expect("networks show on a phone whose WLAN is brought up");
                // A scan may have changed the list since the page was drawn.
                let Some(network) = w.networks.get(i).cloned() else { return Vec::new() };
                if w.joined.as_ref().is_some_and(|j| j.ssid == network.ssid) {
                    return self.act(Action::OpenJoined, now);
                }
                match network.security {
                    Security::Wep => self.say(l.pick(texts::toast::WEP_UNSUPPORTED), now),
                    Security::Enterprise => self.say(l.pick(texts::toast::ENTERPRISE_UNSUPPORTED), now),
                    s if s.password() => self.ask_password(network),
                    _ => {
                        return vec![Effect::JoinWlan {
                            ssid: network.ssid,
                            name: network.name,
                            security: network.security,
                            password: Secret::default(),
                        }]
                    }
                }
            }
            Action::NetworkDetails(i) => {
                let w = self.state.wlan.as_ref().expect("networks show on a phone whose WLAN is brought up");
                let Some(network) = w.networks.get(i).cloned() else { return Vec::new() };
                self.state.details = Some(network);
                self.open(Screen::WlanNetwork);
            }
            Action::OpenJoined => {
                let w = self.state.wlan.as_ref().expect("a network is chosen on a phone whose WLAN is brought up");
                let Some(j) = w.joined.clone() else { return Vec::new() };
                // As found, where it still is; as it was chosen otherwise.
                let found = w.networks.iter().find(|n| n.ssid == j.ssid).cloned();
                let network = found.unwrap_or(Network {
                    ssid: j.ssid,
                    name: j.name,
                    signal: 0,
                    frequency: 0,
                    bands: Default::default(),
                    security: j.security,
                });
                if j.stage == Joining::WrongPassword {
                    self.ask_password(network);
                } else {
                    self.state.details = Some(network);
                    self.open(Screen::WlanNetwork);
                }
            }
            Action::LeaveNetwork => {
                let mut fx = self.back(now);
                fx.push(Effect::LeaveWlan);
                return fx;
            }
            Action::Rescan => return vec![Effect::ScanWlan],
            Action::BluetoothScan => return self.bluetooth_scan(),
            Action::BluetoothRefresh => return self.bluetooth_refresh(),
            Action::BluetoothMute => return self.bluetooth_mute(),
            Action::BluetoothMedia(action) => return self.bluetooth_media_action(action),
            Action::BluetoothPair(at) => return self.bluetooth_pair(at),
            Action::BluetoothTap(at) => return self.bluetooth_tap(at),
            Action::BluetoothConnect => return self.bluetooth_job(BluetoothJob::Connect),
            Action::BluetoothDisconnect => return self.bluetooth_job(BluetoothJob::Disconnect),
            Action::BluetoothRename => return self.bluetooth_rename_start(),
            Action::BluetoothPromptConfirm(yes) => return self.bluetooth_prompt_confirm(yes, now),
            Action::BluetoothPromptCancel => return self.bluetooth_prompt_cancel(now),
            Action::AddNetwork => {
                self.state.adding = Some(Adding { name: String::new(), security: Security::Open, field: Field::Name, choosing: false });
                self.state.password.clear();
                self.state.show_password = false;
                self.state.layer = Layer::Letters;
                self.open(Screen::WlanAdd);
            }
            // The address page, taking the address on it, and going back to
            // DHCP. Filled from the address in use so one field may be
            // changed without retyping the rest.
            Action::OpenWlanStatic => {
                if let Some(Joined { stage: Joining::Connected(link), .. }) = self.state.wlan.as_ref().and_then(|w| w.joined.as_ref()) {
                    self.state.static_ip.seed(link);
                }
                self.state.static_field = Field::Address;
                self.state.layer = Layer::Digits;
                self.open(Screen::WlanStatic);
            }
            Action::ApplyStatic => return self.apply_static(now),
            Action::UseDhcp => {
                if self.state.static_on {
                    self.state.static_on = false;
                    self.state.static_ip = Default::default();
                    self.refresh();
                    return vec![Effect::WlanDhcp];
                }
            }
            Action::TypeInto(field) => {
                match self.screen() {
                    Screen::Wallpaper
                    | Screen::Serve
                    | Screen::Fetch
                    | Screen::Modules
                    | Screen::LockSettings
                    | Screen::LockOwner
                    | Screen::LockCredential => {
                        self.state.typing = true;
                        self.state.caret = self.typing().chars().count();
                        // The keypad is drawn at the foot of the screen
                        // whatever the page holds, so the page starts from
                        // its top while it is typed into.
                        self.top_mut().1 = 0.0;
                        self.fling = None;
                    }
                    _ => {
                        if let Some(a) = self.state.adding.as_mut()
                            && a.field != field
                        {
                            a.field = field;
                        }
                    }
                }
                self.refresh();
            }
            Action::ChooseSecurity => {
                self.state.adding.as_mut().expect("the protection is on the page that adds a network").choosing = true;
                // The page draws the row held down while its list is open.
                self.row_press = None;
                self.row_art = None;
                self.refresh();
            }
            Action::PickSecurity(security) => {
                let a = self.state.adding.as_mut().expect("the protections open on the page that adds a network");
                a.security = security;
                a.choosing = false;
                // With no password to type, the keyboard types the name.
                if !security.password() {
                    a.field = Field::Name;
                }
                self.refresh();
            }
            Action::CloseChoices => {
                if let Some(a) = self.state.adding.as_mut().filter(|a| a.choosing) {
                    a.choosing = false;
                }
                self.state.cellular_choosing = false;
                self.refresh();
            }
            // Asking takes a network, which the WLAN page joins.
            Action::CheckUpdate => {
                if !self.state.online() {
                    self.open(Screen::Wlan);
                    return self.arrive_at(Screen::Wlan);
                }
                if self.state.check != Check::Asking {
                    self.state.check = Check::Asking;
                    self.refresh();
                    return vec![Effect::CheckUpdate];
                }
            }
            // The package goes to internal storage, which the decrypt page
            // opens, over a network the WLAN page joins.
            Action::Download => {
                let release = self.state.newest().expect("the download is offered for the newest system").clone();
                if !self.state.data.storage_open() {
                    self.open(Screen::Decrypt);
                    return self.arrive_at(Screen::Decrypt);
                }
                if !self.state.online() {
                    self.open(Screen::Wlan);
                    return self.arrive_at(Screen::Wlan);
                }
                if !self.state.downloading() {
                    self.state.download = Some(DownloadJob { progress: None, rate: 0, outcome: None, stopping: false });
                    self.refresh();
                    return vec![Effect::Download(release)];
                }
            }
            Action::StopDownload => {
                let job = self.state.download.as_mut().expect("only a download under way is stopped");
                if job.outcome.is_none() && !job.stopping {
                    job.stopping = true;
                    self.refresh();
                    return vec![Effect::StopDownload];
                }
            }
            Action::InstallDownloaded => {
                let name = self.state.newest().expect("the package installed is the newest system's").name.clone();
                let Have::Whole(size) = self.state.have else { unreachable!("only a whole package is offered to install") };
                return self.install_file(Place::Storage, format!("{DOWNLOADS}/{name}"), size, now);
            }
            // Asking takes a network, which the WLAN page joins.
            Action::CheckSkyward => {
                if !self.state.skyward_online() {
                    self.open(Screen::Wlan);
                    return self.arrive_at(Screen::Wlan);
                }
                if self.state.skyward_check != SkywardCheck::Asking {
                    self.state.skyward_check = SkywardCheck::Asking;
                    self.refresh();
                    return vec![Effect::CheckSkyward];
                }
            }
            // The build goes into the recovery partitions an install may
            // write too, so one waits for the other.
            Action::UpdateSkyward => {
                let build = self.state.skyward_newest().and_then(|n| n.build.clone()).expect("the update is offered for the newest release's build");
                if !self.state.skyward_online() {
                    self.open(Screen::Wlan);
                    return self.arrive_at(Screen::Wlan);
                }
                if !matches!(self.state.install, Install::Idle | Install::Finished { .. }) {
                    self.say(l.pick(INSTALL_UNFINISHED), now);
                    return Vec::new();
                }
                if !self.state.updating_skyward() {
                    self.state.skyward_job = Some(SkywardJob { stage: None, rate: 0, from: String::new(), outcome: None, stopping: false });
                    self.refresh();
                    return vec![Effect::UpdateSkyward(build)];
                }
            }
            // Only the download stops: writing, once begun, goes on to its
            // end.
            Action::StopSkywardUpdate => {
                let job = self.state.skyward_job.as_mut().expect("only an update under way is stopped");
                if job.outcome.is_none() && !job.stopping && !matches!(job.stage, Some(SkywardStage::Write { .. })) {
                    job.stopping = true;
                    self.refresh();
                    return vec![Effect::StopSkywardUpdate];
                }
            }
            Action::Keep(keep) => {
                self.state.reset_keep = Some(keep);
                self.refresh();
            }
            Action::TypeIntoBackup(field) => {
                if let Some(n) = self.state.naming.as_mut() {
                    n.field = field;
                }
                self.state.typing = true;
                self.refresh();
            }
            Action::SaveNaming => {
                let Some(n) = self.state.naming.take() else { return Vec::new() };
                let name = label(n.name.as_str());
                let note = label(n.note.as_str());
                let folder = self.state.naming_folder.take().unwrap_or_default();
                self.state.typing = false;
                if self.screen() == Screen::BackupName {
                    self.leave(true);
                    self.stack.pop();
                    self.settle_page();
                }
                return vec![Effect::NameBackup { folder, name, note }];
            }
            Action::MediaOpen(index) => {
                let Some(item) = self.state.media.items.get(index).cloned() else { return Vec::new() };
                self.media_cancel_thumbnail();
                let media = &mut self.state.media;
                media.current = Some(index);
                media.frame = None;
                media.frame_width = 0;
                media.frame_height = 0;
                media.playing = false;
                media.position_ms = 0;
                media.duration_ms = 0;
                media.chrome_visible = true;
                media.chrome_until = now + 1000;
                media.seeking = false;
                media.seek_ms = 0;
                media.error = None;
                self.open(Screen::MediaViewer);
                return vec![Effect::MediaCommand(MediaCmd::Open(item.path))];
            }
            Action::MediaToggle => {
                let Some(current) = self.state.media.current else { return Vec::new() };
                let Some(item) = self.state.media.items.get(current).cloned() else { return Vec::new() };
                let media = &mut self.state.media;
                media.chrome_visible = true;
                media.chrome_until = now + 1000;
                let open_again = media.duration_ms > 0 && media.position_ms >= media.duration_ms;
                return vec![Effect::MediaCommand(match (media.playing, open_again) {
                    (true, _) => MediaCmd::Pause,
                    (false, true) => MediaCmd::Open(item.path),
                    (false, false) => MediaCmd::Play,
                })];
            }
            Action::MediaChrome => {
                let media = &mut self.state.media;
                media.chrome_visible = true;
                media.chrome_until = now + 1000;
                self.refresh();
            }
            Action::MediaSeek => {}
            Action::BrowserBack => return vec![Effect::BrowserCommand(BrowserCmd::Back)],
            Action::BrowserForward => return vec![Effect::BrowserCommand(BrowserCmd::Forward)],
            Action::BrowserReload => {
                let loading = self.state.browser.progress > 0 && self.state.browser.progress < 100;
                return vec![Effect::BrowserCommand(if loading { BrowserCmd::Stop } else { BrowserCmd::Reload })];
            }
            Action::BrowserEditUrl => {
                let b = &mut self.state.browser;
                b.editing_url = !b.editing_url;
                if b.editing_url {
                    b.web_keyboard = false;
                    b.url_draft = b.url.clone();
                    self.state.layer = Layer::Letters;
                }
                self.refresh();
            }
            Action::BrowserKeyboard => {
                let b = &mut self.state.browser;
                b.web_keyboard = !b.web_keyboard;
                if b.web_keyboard {
                    b.editing_url = false;
                    self.state.layer = Layer::Letters;
                }
                self.refresh();
            }
            Action::BrowserPageRetry => {
                self.state.browser.reset_session();
                self.state.browser.phase = BrowserPhase::Checking;
                self.refresh();
                return vec![Effect::StartBrowser];
            }
            Action::BrowserCancelDownload(id) => {
                return vec![Effect::BrowserCommand(BrowserCmd::CancelDownload(id))];
            }
            Action::BrowserClearDownloads => {
                self.state.browser.downloads.retain(|d| matches!(d.status, BrowserDownloadStatus::Downloading));
                self.refresh();
            }
            Action::BrowserOpenDownloadsDir => {
                let target = if self.state.data.storage_open() {
                    self.state.files = Folder::new("/sdcard/Download/Skyward");
                    Screen::Files
                } else {
                    Screen::Decrypt
                };
                self.open(target);
                return self.arrive_at(target);
            }
            Action::BrowserExit => {
                if self.screen() == Screen::BrowserPage {
                    self.state.browser.reset_session();
                    if self.stack.len() > 1 {
                        self.leave(true);
                        self.stack.pop();
                        self.settle_page();
                        self.refresh();
                    }
                    return vec![Effect::StopBrowser];
                }
            }
            Action::BrowserMenu => {
                let open = {
                    let b = &mut self.state.browser;
                    b.menu = !b.menu;
                    if b.menu {
                        b.editing_url = false;
                        b.web_keyboard = false;
                    }
                    b.menu
                };
                if open {
                    self.keys_off();
                }
                self.refresh();
            }
            Action::BrowserHome => return self.browser_open_url(crate::app::BROWSER_HOME_URL.to_string()),
            Action::BrowserToggleBookmark => self.browser_toggle_bookmark(),
            Action::BrowserOpenBookmark(at) => {
                let Some(url) = self.state.browser_bookmarks.get(at).cloned() else { return Vec::new() };
                let mut fx = if self.screen() != Screen::BrowserPage { self.back(now) } else { Vec::new() };
                fx.extend(self.browser_open_url(url));
                return fx;
            }
            Action::BrowserOpenHistory(at) => {
                let Some(url) = self.state.browser_history.get(at).cloned() else { return Vec::new() };
                let mut fx = if self.screen() != Screen::BrowserPage { self.back(now) } else { Vec::new() };
                fx.extend(self.browser_open_url(url));
                return fx;
            }
            Action::BrowserRemoveBookmark(at) => {
                if at < self.state.browser_bookmarks.len() {
                    self.state.browser_bookmarks.remove(at);
                    self.refresh();
                }
            }
            Action::BrowserClearHistory => {
                self.state.browser_history.clear();
                self.refresh();
            }
            Action::BrowserClearBookmarks => {
                self.state.browser_bookmarks.clear();
                self.refresh();
            }
            Action::BrowserZoomIn | Action::BrowserZoomOut => {
                let up = matches!(action, Action::BrowserZoomIn);
                let current = self.state.browser_zoom_percent;
                let next = if up {
                    crate::app::BROWSER_ZOOM_STEPS.iter().copied().find(|zoom| *zoom > current)
                } else {
                    crate::app::BROWSER_ZOOM_STEPS.iter().rev().copied().find(|zoom| *zoom < current)
                };
                if let Some(next) = next {
                    self.state.browser_zoom_percent = next;
                    self.refresh();
                    return vec![Effect::BrowserCommand(BrowserCmd::SetZoom(next))];
                }
                self.refresh();
            }
            Action::BrowserPinchToggle => {
                self.state.browser_pinch = !self.state.browser_pinch;
                self.refresh();
            }
            // The page itself takes the finger, in the touch handling.
            Action::BrowserViewport => {}
            Action::Unavailable(text) => self.say(text, now),
        }
        Vec::new()
    }

    /// Take the address on the page, or say which field is wrong and point
    /// the keyboard at it.
    fn apply_static(&mut self, now: u64) -> Vec<Effect> {
        let l = self.state.lang;
        match self.state.static_ip.parsed() {
            Ok((address, mask, gateway, dns)) => {
                self.state.static_on = true;
                self.say(l.pick(texts::wlan::MANUAL_IP_ON), now);
                vec![Effect::WlanStatic { address, mask, gateway, dns }]
            }
            Err(bad) => {
                let (why, field) = match bad {
                    Bad::Address => (l.pick(texts::wlan::IP_INVALID), Field::Address),
                    Bad::Mask => (l.pick(texts::wlan::MASK_INVALID), Field::Mask),
                    Bad::Gateway => (l.pick(texts::wlan::GATEWAY_INVALID), Field::Gateway),
                    Bad::GatewayOutOfSubnet => (l.pick(texts::wlan::GATEWAY_SUBNET), Field::Gateway),
                    Bad::Dns => (l.pick(texts::wlan::DNS_INVALID), Field::Dns),
                };
                if self.state.static_field != field {
                    self.state.static_field = field;
                    self.refresh();
                }
                self.say(why, now);
                Vec::new()
            }
        }
    }

    /// The text the keyboard types into on this page.
    /// Put `text` at the caret and step past it.
    fn insert_typed(&mut self, text: &str) {
        let added = text.chars().count();
        let at = self.state.caret;
        let mut chars: Vec<char> = self.typing().chars().collect();
        let at = at.min(chars.len());
        chars.splice(at..at, text.chars());
        *self.typing() = chars.into_iter().collect();
        self.state.caret = at + added;
    }

    /// Take the character before the caret out, and step back over it.
    fn erase_typed(&mut self) {
        let at = self.state.caret;
        if at == 0 {
            return;
        }
        let mut chars: Vec<char> = self.typing().chars().collect();
        if at > chars.len() {
            return;
        }
        chars.remove(at - 1);
        *self.typing() = chars.into_iter().collect();
        self.state.caret = at - 1;
    }

    pub(super) fn typing(&mut self) -> &mut String {
        match self.screen() {
            Screen::Search => &mut self.state.search,
            Screen::Decrypt => &mut self.state.code,
            Screen::Rename | Screen::NewFolder | Screen::NewFile | Screen::BluetoothRename | Screen::BluetoothPromptInput => &mut self.state.new_name,
            Screen::WlanPassword => &mut self.state.password,
            Screen::WlanAdd => {
                let a = self.state.adding.as_mut().expect("the page adds a network");
                match a.field {
                    Field::Name => &mut a.name,
                    Field::Password => &mut self.state.password,
                    Field::Address
                    | Field::Mask
                    | Field::Gateway
                    | Field::Dns
                    | Field::WallpaperDir
                    | Field::ServeDir
                    | Field::FetchUrl
                    | Field::ModulesSearch
                    | Field::LockOwner
                    | Field::LockCredential => {
                        unreachable!("the network page has no address field")
                    }
                }
            }
            Screen::Wallpaper => &mut self.state.wallpaper_dir,
            Screen::Serve => &mut self.state.serve_dir,
            Screen::Fetch => &mut self.state.fetch_url,
            Screen::Modules => &mut self.state.modules_search,
            Screen::LockSettings | Screen::LockOwner => &mut self.state.lock_skin.owner,
            Screen::LockCredential => {
                &mut self.state.lock_ask.as_mut().expect("the credential page has a question").entry
            }
            Screen::WlanStatic => match self.state.static_field {
                Field::Address => &mut self.state.static_ip.address,
                Field::Mask => &mut self.state.static_ip.mask,
                Field::Gateway => &mut self.state.static_ip.gateway,
                Field::Dns => &mut self.state.static_ip.dns,
                Field::Name | Field::Password | Field::WallpaperDir | Field::ServeDir | Field::FetchUrl | Field::ModulesSearch | Field::LockOwner | Field::LockCredential => {
                    unreachable!("the address page has no name or password")
                }
            },
            s => panic!("{s:?} has no text field"),
        }
    }

    /// Redraw the part of the page above the keyboard: the pinyin being
    /// typed, its candidates and the text field they fill.
    fn refresh_above_keyboard(&mut self) {
        let t = self.theme();
        self.refresh_rows(0, (t.m.h as f32 - widgets::keyboard_height(&t)).floor() as u32);
    }

    /// Redraw just the pinyin bar above the keys.
    pub(super) fn refresh_pinyin_bar(&mut self) {
        let t = self.theme();
        let top = (t.m.h as f32 - widgets::keyboard_height(&t)).floor() as u32;
        let from = top.saturating_sub(t.m.dp(56.0).ceil() as u32);
        self.refresh_rows(from, top);
    }

    /// Redraw the pinyin bar and the active field while pinyin is typed.
    fn refresh_ime(&mut self) {
        self.refresh_pinyin_bar();
        if let Some(field) = self.frame.as_ref().and_then(|frame| frame.text_field) {
            let from = field.y.max(0.0).floor() as u32;
            let to = (field.y + field.h).ceil() as u32;
            self.refresh_rows(from, to);
        } else {
            self.refresh_above_keyboard();
        }
    }

    /// A key of the on-screen keyboard. A capital lasts one letter; return
    /// opens the first result of a search, and runs a terminal's command.
    fn type_key(&mut self, cap: Cap, now: u64) -> Vec<Effect> {
        if self.screen() == Screen::BackupName {
            if cap == Cap::Enter {
                return self.act(Action::SaveNaming, now);
            }
            if let Some(n) = self.state.naming.as_mut() {
                let line = if n.field == BackupField::Name { &mut n.name } else { &mut n.note };
                match cap {
                    Cap::Char(ch) => {
                        let ch = if self.state.layer == Layer::Shifted { ch.to_ascii_uppercase() } else { ch };
                        line.insert(ch);
                        self.edits += 1;
                    }
                    Cap::Space => {
                        line.insert(' ');
                        self.edits += 1;
                    }
                    Cap::Backspace => {
                        line.backspace();
                        self.edits += 1;
                    }
                    Cap::Shift => {
                        self.state.layer = if self.state.layer == Layer::Shifted { Layer::Letters } else { Layer::Shifted };
                    }
                    _ => {}
                }
            }
            self.refresh();
            return Vec::new();
        }
        // Typing in Chinese: the full pinyin engine keeps the letters,
        // offers its dictionary's candidates above the keyboard, and
        // commits the chosen one. A key that commits a character while
        // another one follows (a digit, Shift, a symbols layer) still takes
        // effect after the insertion.
        if self.state.chinese && (self.screen() == Screen::Search || self.state.typing) {
            let committed = crate::pinyin::pinyin_key(&mut self.state.pinyin, cap.clone(), self.state.layer);
            self.state.composing = self.state.pinyin.buffer.clone();
            match committed {
                crate::pinyin::PinyinKey::Buffered => {
                    self.edits += 1;
                    self.refresh_ime();
                    return Vec::new();
                }
                crate::pinyin::PinyinKey::Insert(word) => {
                    self.insert_typed(&word);
                    self.edits += 1;
                    if matches!(cap, Cap::Space | Cap::Enter) {
                        self.refresh_above_keyboard();
                        return Vec::new();
                    }
                }
                crate::pinyin::PinyinKey::Pass => {}
            }
        }
        let (l, layer) = (self.state.lang, self.state.layer);
        if self.screen() == Screen::Decrypt {
            self.entering();
        }
        match cap {
            Cap::Char(ch) => {
                let shifted = self.state.layer == Layer::Shifted;
                let ch = if shifted { ch.to_ascii_uppercase() } else { ch };
                self.insert_typed(&ch.to_string());
                self.edits += 1;
                if shifted {
                    self.state.layer = Layer::Letters;
                }
            }
            Cap::Space => {
                self.insert_typed(" ");
                self.edits += 1;
            }
            Cap::Backspace => {
                self.erase_typed();
                self.edits += 1;
            }
            Cap::Shift => {
                self.state.layer = if self.state.layer == Layer::Shifted { Layer::Letters } else { Layer::Shifted };
            }
            Cap::Show(layer) => self.state.layer = layer,
            Cap::Lang | Cap::Hide => {}
            Cap::Enter => match self.screen() {
                Screen::Search => match self.state.search_scope {
                    SearchScope::Features => {
                        if let Some(first) = search::find_on(&self.state.search, l, |screen| self.state.offers(screen)).first() {
                            return self.act(Action::Open(first.screen), now);
                        }
                    }
                    SearchScope::Apps => {
                        if let Some(first) = self.first_app_match(&self.state.search) {
                            return self.act(Action::OpenDataApp(first), now);
                        }
                    }
                    SearchScope::Files => {
                        if let Some(first) = self.first_file_match(&self.state.search) {
                            return self.act(Action::OpenFoundEntry(first), now);
                        }
                    }
                },
                Screen::Decrypt if self.state.code.is_empty() => self.say(l.pick(texts::toast::ENTER_LOCK), now),
                Screen::Decrypt => {
                    // The dots stay while the code is checked, as the phone
                    // shows how many digits it has; a failed try clears it.
                    let code = self.state.code.clone();
                    return self.unlock(code);
                }
                // A name the folder cannot take is turned down here, in
                // the user's words; an unchanged one leaves the page.
                Screen::Rename => {
                    let name = self.state.new_name.clone();
                    let current = &self.state.file.as_ref().expect("the file page shows an entry").name;
                    let taken = self.state.files.entries.as_ref().is_ok_and(|entries| entries.iter().any(|e| e.name == name));
                    match name.as_str() {
                        "" => self.say(l.pick(texts::toast::ENTER_NAME), now),
                        "." | ".." => self.say(l.pick(texts::toast::NAME_DOTS), now),
                        _ if name.contains('/') => self.say(l.pick(texts::toast::NAME_SLASH), now),
                        _ if name == *current => return self.back(now),
                        _ if taken => self.say_taken(now),
                        _ => return vec![Effect::Rename { path: self.entry_path(), name }],
                    }
                }
                Screen::BluetoothRename => {
                    let name = self.state.new_name.clone();
                    return self.bluetooth_rename_submit(name, now);
                }
                Screen::BluetoothPromptInput => return self.bluetooth_prompt_submit(now),
                // So is the name of a folder or a file to make, which the
                // folder shown must not list already.
                screen @ (Screen::NewFolder | Screen::NewFile) => {
                    let name = self.state.new_name.clone();
                    let taken = self.state.files.entries.as_ref().is_ok_and(|entries| entries.iter().any(|e| e.name == name));
                    let into = self.state.files.path.clone();
                    match name.as_str() {
                        "" => self.say(l.pick(texts::toast::ENTER_NAME), now),
                        "." | ".." => self.say(l.pick(texts::toast::NAME_DOTS), now),
                        _ if name.contains('/') => self.say(l.pick(texts::toast::NAME_SLASH), now),
                        _ if taken => self.say_taken(now),
                        _ if screen == Screen::NewFolder => return vec![Effect::MakeFolder { into, name }],
                        _ => return vec![Effect::MakeFile { into, name }],
                    }
                }
                // A password the network's protection cannot take is turned
                // down here; one it can goes, and the WLAN page shows how
                // joining goes.
                Screen::WlanPassword => {
                    let network = self.state.joining.clone().expect("the password page is for a network");
                    match refused(l, network.security, &self.state.password) {
                        Some(why) => self.say(why, now),
                        None => {
                            let password = Secret(std::mem::take(&mut self.state.password));
                            let mut fx = self.back(now);
                            fx.push(Effect::JoinWlan { ssid: network.ssid, name: network.name, security: network.security, password });
                            return fx;
                        }
                    }
                }
                // So is a name no network can have; the keyboard then types
                // into the field turned down.
                Screen::WlanAdd => {
                    let a = self.state.adding.as_mut().expect("the page adds a network");
                    let (field, why) = match a.name.len() {
                        0 => (Field::Name, Some(l.pick(texts::toast::ENTER_NETWORK_NAME).to_string())),
                        n if n > SSID_MAX => (Field::Name, Some(texts::toast::network_name_long(l, SSID_MAX))),
                        _ if a.security.password() => (Field::Password, refused(l, a.security, &self.state.password).map(str::to_string)),
                        _ => (Field::Name, None),
                    };
                    match why {
                        Some(why) => {
                            if a.field != field {
                                a.field = field;
                                self.refresh();
                            }
                            self.say(&why, now)
                        }
                        None => {
                            let (name, security) = (a.name.clone(), a.security);
                            let password = match security.password() {
                                true => Secret(std::mem::take(&mut self.state.password)),
                                false => Secret::default(),
                            };
                            let mut fx = self.back(now);
                            fx.push(Effect::JoinWlan { ssid: name.clone().into_bytes(), name, security, password });
                            return fx;
                        }
                    }
                }
                // The transfer page's keyboard starts the service on the
                // folder typed, or stops it where it runs, and puts itself
                // away.
                Screen::Serve => {
                    self.state.typing = false;
                    self.refresh();
                    return self.act(Action::ServeToggle, now);
                }
                // The download page's keyboard starts the download, and puts
                // itself away.
                Screen::Fetch => {
                    self.state.typing = false;
                    self.refresh();
                    return self.act(Action::FetchStart, now);
                }
                // The module list's keyboard only narrows what it lists.
                Screen::Modules => {
                    self.state.typing = false;
                    self.refresh();
                }
                // The wallpaper page's keyboard reads the folder again, and
                // puts itself away.
                Screen::Wallpaper => {
                    self.state.typing = false;
                    self.state.wallpaper_dir = self.state.wallpaper_dir.trim().to_string();
                    self.refresh();
                    return vec![Effect::ReadWallpaper];
                }
                // The owner text is kept as it is typed; Enter only puts
                // the keyboard away.
                Screen::LockOwner => {
                    self.state.typing = false;
                    self.refresh();
                }
                // The credential page's Enter submits its question.
                Screen::LockCredential => return self.lock_ask_submit(now),
                // The address page's keyboard takes the address; a field
                // that is wrong keeps the page up and points at it.
                Screen::WlanStatic => {
                    let fx = self.apply_static(now);
                    if !fx.is_empty() {
                        let mut back = self.back(now);
                        back.extend(fx);
                        return back;
                    }
                }
                other => unreachable!("{other:?} shows no keyboard"),
            },
        }
        // What is typed shows above the keyboard, which stays as it was
        // while its keys do.
        if matches!(cap, Cap::Char(_) | Cap::Space | Cap::Backspace) && self.state.layer == layer {
            let t = self.theme();
            self.refresh_rows(0, (t.m.h as f32 - widgets::keyboard_height(&t)).floor() as u32);
        } else {
            self.refresh();
        }
        Vec::new()
    }

    /// Write the selected provider into the selected slot, using the KMI,
    /// module and online choice on the KernelSU popup.
    pub(super) fn root_write(&mut self, now: u64) -> Vec<Effect> {
        let l = self.state.lang;
        let Some(status) = self.state.kernel_su.as_ref().and_then(|r| r.as_ref().ok()) else {
            self.say(l.pick(texts::kernel_su::NOT_READ), now);
            return Vec::new();
        };
        let selected = self.root_provider_name();
        let built_in = status.built_in && status.current_provider(selected) == selected;
        let (other_root, unlocked) = (status.magisk_installed, status.unlocked);
        if built_in {
            let name = status.current_provider(selected).to_string();
            let said = l.among(
                format!("此内核已内置{name}，只需安装管理器 APK。"),
                format!("此核心已內建{name}，只需安裝管理員 APK。"),
                format!("This kernel already has {name} built in; only its manager app is needed."),
            );
            self.say(&said, now);
            return Vec::new();
        }
        if other_root {
            self.say(l.pick(texts::root::OTHER_ROOT), now);
            return Vec::new();
        }
        if !unlocked {
            self.say(l.pick(texts::kernel_su::LOCKED), now);
            return Vec::new();
        }
        if self.state.data != Data::Open {
            self.say(l.pick(texts::kernel_su::NO_DATA), now);
            return Vec::new();
        }
        if self.state.kernel_su_job.as_ref().is_some_and(|j| j.outcome.is_none()) {
            let name = self.root_provider_name();
            let said = l.among(
                format!("正在写入{name}，请等待完成。"),
                format!("正在寫入{name}，請等待完成。"),
                format!("{name} is being written; wait for it to finish."),
            );
            self.say(&said, now);
            return Vec::new();
        }
        if self.state.root_manager_fetching {
            self.say(l.among("管理器还在下载，请稍候", "管理器還在下載，請稍候", "The manager is still downloading; wait for it"), now);
            return Vec::new();
        }
        let Some(kmi) = self.kernel_su_kmi().map(|k| k.id.clone()) else {
            return Vec::new();
        };
        let module = self.state.kernel_su_ko.clone();
        let slot = self.state.root_slot;
        let channel = self.state.root_provider;
        let online = self.state.kernel_su_online;
        self.kernel_su_started();
        self.refresh();
        if online {
            vec![Effect::InstallKernelSuLatestOn { kmi, module, channel, slot }]
        } else {
            vec![Effect::InstallKernelSu { kmi, module, slot }]
        }
    }

    /// Open the AERA screen lock's question page for `kind`.
    fn open_lock_ask(&mut self, kind: crate::lock::LockAskKind) {
        let existing = self.state.lock_credential.is_some();
        self.state.lock_ask = Some(crate::lock::LockAsk::new(kind, existing));
        let digits = match kind {
            crate::lock::LockAskKind::SetPin | crate::lock::LockAskKind::SetPassword if existing => self
                .state
                .lock_credential
                .as_ref()
                .map(|credential| credential.kind == crate::lock::LockKind::Pin),
            crate::lock::LockAskKind::SetPin => Some(true),
            crate::lock::LockAskKind::SetPassword => Some(false),
            crate::lock::LockAskKind::Verify
            | crate::lock::LockAskKind::Remove
            | crate::lock::LockAskKind::EnableFingerprint
            | crate::lock::LockAskKind::DisableFingerprint => self
                .state
                .lock_credential
                .as_ref()
                .map(|credential| credential.kind == crate::lock::LockKind::Pin),
        };
        if let Some(digits) = digits {
            self.state.layer = if digits { Layer::Digits } else { Layer::Letters };
        }
        self.open(Screen::LockCredential);
        self.state.typing = true;
        self.state.caret = 0;
        self.refresh();
    }

    /// Put a wrong or malformed answer on the credential page, ready to be
    /// typed again.
    /// A wrong AERA credential: wait a second for the first few attempts,
    /// then back off to five minutes, as AERA's lock security does.
    fn lock_failed(&mut self, now: u64) {
        self.state.lock_failures = self.state.lock_failures.saturating_add(1);
        let failures = self.state.lock_failures;
        let delay = if failures < 5 {
            1_000
        } else {
            (30_000u64 << failures.saturating_sub(5).saturating_div(5).min(4)).min(300_000)
        };
        self.state.lock_retry_at = now.saturating_add(delay);
    }

    fn lock_cleared(&mut self) {
        self.state.lock_failures = 0;
        self.state.lock_retry_at = 0;
    }

    fn lock_ask_refused(&mut self, mut ask: crate::lock::LockAsk, message: String) {
        ask.entry.clear();
        ask.error = Some(message);
        self.state.lock_ask = Some(ask);
        self.state.typing = true;
        self.state.caret = 0;
        self.refresh();
    }

    /// Leave the credential page after setting or removing the credential,
    /// back to the page it was opened from.
    pub(super) fn finish_lock_ask(&mut self) {
        self.state.lock_ask = None;
        self.state.typing = false;
        if self.screen() == Screen::LockCredential {
            self.stack.pop();
            if !self.stack.iter().skip(1).any(|(screen, ..)| sheet_screen(*screen)) {
                self.sheet_base = None;
            }
            self.settle_page();
        }
        self.refresh();
    }

    /// The credential was right at the lock screen: take the question and
    /// the lock away together, showing the page that was under them.
    fn unlock_from_lock_ask(&mut self, now: u64) {
        self.state.lock_ask = None;
        self.state.typing = false;
        if self.screen() == Screen::LockCredential {
            self.stack.pop();
        }
        if self.screen() == Screen::Lock {
            if self.state.lock_skin.animation == 1 && self.state.lock_skin.unlock != 1 {
                self.lock_fade = Some(crate::app::lock_slide::LockFade { at: now });
                self.lock_alpha = 1.0;
                self.lock_drag = None;
                self.lock_hold = None;
                self.lock_slide = None;
                self.state.lock_progress = 0.0;
            } else {
                self.stack.pop();
                self.clear_lock();
            }
        }
        if !self.stack.iter().skip(1).any(|(screen, ..)| sheet_screen(*screen)) {
            self.sheet_base = None;
        }
        self.settle_page();
        self.refresh();
    }

    /// The fingerprint sensor's report, from the runtime's helper.
    pub fn fingerprint_sensor(&mut self, x: i32, y: i32, radius: i32, illumination: bool) {
        let fp = &mut self.state.fingerprint;
        if (fp.x, fp.y, fp.radius, fp.illumination) != (x, y, radius, illumination) {
            fp.x = x;
            fp.y = y;
            fp.radius = radius;
            fp.illumination = illumination;
            self.redraw();
        }
    }

    /// The fingerprint session is ready to take a finger.
    pub fn fingerprint_ready(&mut self) {
        let fp = &mut self.state.fingerprint;
        if !fp.ready || fp.error.is_some() {
            fp.ready = true;
            fp.error = None;
            self.redraw();
        }
    }

    /// The fingerprint session cannot take a finger; the lock keeps its
    /// PIN/password fallback.
    pub fn fingerprint_error(&mut self, error: Option<crate::lock::FingerprintError>) {
        let fp = &mut self.state.fingerprint;
        if fp.error != error || fp.ready {
            fp.ready = false;
            fp.error = error;
            self.redraw();
        }
    }

    /// A finger was seen but did not match; the session stays open for
    /// another try.
    pub fn fingerprint_rejected(&mut self) {
        let fp = &mut self.state.fingerprint;
        if fp.error != Some(crate::lock::FingerprintError::Rejected) {
            fp.error = Some(crate::lock::FingerprintError::Rejected);
            self.redraw();
        }
    }

    /// The fingerprint sensor has stopped with the lock away.
    pub fn fingerprint_stopped(&mut self) {
        let fp = &mut self.state.fingerprint;
        if fp.ready || fp.error.is_some() {
            fp.ready = false;
            fp.error = None;
            self.redraw();
        }
    }

    /// A fingerprint that matched Android's enrollment opens the AERA lock,
    /// lighting the panel first when it was the always-on clock.
    pub fn fingerprint_unlocked(&mut self, now: u64) {
        if !self.ambient && self.screen() != Screen::Lock {
            return;
        }
        if self.ambient {
            self.wake(now);
        }
        if self.screen() == Screen::Lock {
            self.lock_cleared();
            self.unlock_from_lock_ask(now);
        } else {
            // The always-on clock lay over a page that was already open;
            // waking is all the authentication has to do.
            self.refresh();
        }
    }

    /// Submit the credential page's current step.
    fn lock_ask_submit(&mut self, now: u64) -> Vec<Effect> {
        let Some(mut ask) = self.state.lock_ask.clone() else { return Vec::new() };
        let l = self.state.lang;
        let secret = ask.entry.clone();
        let current = self.state.lock_credential.clone();
        let wrong = l.among("PIN 或密码不正确", "PIN 或密碼不正確", "Incorrect PIN or password");
        let verifies = match ask.kind {
            crate::lock::LockAskKind::Verify
            | crate::lock::LockAskKind::Remove
            | crate::lock::LockAskKind::EnableFingerprint
            | crate::lock::LockAskKind::DisableFingerprint => true,
            crate::lock::LockAskKind::SetPin | crate::lock::LockAskKind::SetPassword => ask.current(),
        };
        if verifies && now < self.state.lock_retry_at {
            let wait = (self.state.lock_retry_at - now).div_ceil(1000);
            let message = l.among(
                format!("尝试次数过多，请等待 {wait} 秒后再试"),
                format!("嘗試次數過多，請等待 {wait} 秒後再試"),
                format!("Too many attempts. Wait {wait} seconds before trying again."),
            );
            self.lock_ask_refused(ask, message);
            return Vec::new();
        }
        match ask.kind {
            crate::lock::LockAskKind::Verify => {
                if !current.as_ref().is_some_and(|credential| credential.verify(&secret)) {
                    self.lock_failed(now);
                    self.lock_ask_refused(ask, wrong.to_string());
                    return Vec::new();
                }
                self.lock_cleared();
                self.unlock_from_lock_ask(now);
            }
            crate::lock::LockAskKind::EnableFingerprint | crate::lock::LockAskKind::DisableFingerprint => {
                if !current.as_ref().is_some_and(|credential| credential.verify(&secret)) {
                    self.lock_failed(now);
                    self.lock_ask_refused(ask, wrong.to_string());
                    return Vec::new();
                }
                let enabled = ask.enables_fingerprint();
                if let Some(credential) = self.state.lock_credential.as_mut() {
                    credential.fingerprint = enabled;
                }
                if !enabled {
                    self.state.lock_skin.aod_fingerprint = false;
                }
                self.lock_cleared();
                self.say(
                    l.among(
                        if enabled { "已开启指纹解锁" } else { "已关闭指纹解锁" },
                        if enabled { "已開啟指紋解鎖" } else { "已關閉指紋解鎖" },
                        if enabled { "Fingerprint unlock enabled" } else { "Fingerprint unlock disabled" },
                    ),
                    now,
                );
                self.finish_lock_ask();
            }
            crate::lock::LockAskKind::Remove => {
                if !current.as_ref().is_some_and(|credential| credential.verify(&secret)) {
                    self.lock_failed(now);
                    self.lock_ask_refused(ask, wrong.to_string());
                    return Vec::new();
                }
                self.lock_cleared();
                self.state.lock_credential = None;
                self.state.lock_skin.aod_fingerprint = false;
                self.say(l.among("已移除 AERA 屏幕锁", "已移除 AERA 螢幕鎖", "AERA screen lock removed"), now);
                self.finish_lock_ask();
            }
            crate::lock::LockAskKind::SetPin | crate::lock::LockAskKind::SetPassword => {
                let kind = ask.new_kind().expect("a setting question has a new kind");
                if ask.current() {
                    if !current.as_ref().is_some_and(|credential| credential.verify(&secret)) {
                        self.lock_failed(now);
                        self.lock_ask_refused(ask, wrong.to_string());
                        return Vec::new();
                    }
                    self.lock_cleared();
                    ask.step = 1;
                    ask.entry.clear();
                    ask.error = None;
                    self.state.lock_ask = Some(ask);
                    self.state.typing = true;
                    self.state.caret = 0;
                    self.state.layer = if kind == crate::lock::LockKind::Pin { Layer::Digits } else { Layer::Letters };
                    self.refresh();
                    return Vec::new();
                }
                if ask.confirm() {
                    if secret != ask.pending {
                        self.lock_ask_refused(ask, l.among("两次输入不一致", "兩次輸入不一致", "The two entries do not match").to_string());
                        return Vec::new();
                    }
                    let Some(credential) = crate::lock::LockCredential::new(kind, &secret) else {
                        self.lock_ask_refused(ask, l.among("无法保存这个 AERA 屏幕锁", "無法儲存這個 AERA 螢幕鎖", "The AERA screen lock could not be saved").to_string());
                        return Vec::new();
                    };
                    self.state.lock_credential = Some(credential);
                    self.state.lock_skin.aod_fingerprint = false;
                    self.lock_cleared();
                    self.say(
                        l.among(
                            if kind == crate::lock::LockKind::Pin { "已设置 AERA PIN" } else { "已设置 AERA 密码" },
                            if kind == crate::lock::LockKind::Pin { "已設定 AERA PIN" } else { "已設定 AERA 密碼" },
                            if kind == crate::lock::LockKind::Pin { "AERA PIN set" } else { "AERA password set" },
                        ),
                        now,
                    );
                    self.finish_lock_ask();
                    return Vec::new();
                }
                if !crate::lock::LockCredential::secret_ok(kind, &secret) {
                    let message = match kind {
                        crate::lock::LockKind::Pin => l.among("PIN 必须是 4 到 16 位数字", "PIN 必須是 4 到 16 位數字", "A PIN must be 4 to 16 digits"),
                        crate::lock::LockKind::Password => l.among("密码必须是 6 到 128 个字符", "密碼必須是 6 到 128 個字元", "A password must be 6 to 128 characters"),
                    };
                    self.lock_ask_refused(ask, message.to_string());
                    return Vec::new();
                }
                ask.pending = secret;
                ask.step += 1;
                ask.entry.clear();
                ask.error = None;
                self.state.lock_ask = Some(ask);
                self.state.typing = true;
                self.state.caret = 0;
                self.state.layer = if kind == crate::lock::LockKind::Pin { Layer::Digits } else { Layer::Letters };
                self.refresh();
            }
        }
        Vec::new()
    }

    /// Whether the phone must stay put: an update whose snapshots are still
    /// merging, or a root patch being written. Refusing says why. A phone
    /// that leaves mid-merge does not start again.
    fn refuses_to_leave(&mut self, now: u64) -> bool {
        if matches!(self.state.update, Standing::Merging(_)) {
            self.report_merging(now);
            return true;
        }
        if self.state.kernel_su_job.as_ref().is_some_and(|j| j.outcome.is_none()) {
            self.report_kernel_su_busy(now);
            return true;
        }
        false
    }

    /// What a swipe-to-confirm control slid to its end does.
    pub(super) fn confirmed(&mut self, which: Confirm, now: u64) -> Vec<Effect> {
        let (l, mut fx) = (self.state.lang, Vec::new());
        match which {
            Confirm::KernelSu => fx.extend(self.root_write(now)),
            Confirm::BluetoothForget => fx.extend(self.bluetooth_job(BluetoothJob::Forget)),
            Confirm::AppRemove => match &self.state.app_open {
                Some(app) if app.system => self.say(l.among("系统应用，不能这样卸载", "系統應用程式，不能這樣卸載", "A system app: not removed here"), now),
                Some(app) => {
                    let (dir, package) = (app.dir.clone(), app.package.clone());
                    return vec![Effect::RemoveApp { dir, package }];
                }
                None => {}
            },
            Confirm::DeleteEntries => {
                let paths = std::mem::take(&mut self.state.file_selected);
                self.state.file_multi = false;
                self.refresh();
                return vec![Effect::Delete(paths)];
            }
            // Each of the reboot page's two controls restarts only to what
            // the page showed with it: a knob slid while the choice moved
            // between emergency download and the rest restarts nothing.
            Confirm::Reboot | Confirm::Edl => {
                if self.refuses_to_leave(now) {
                    return fx;
                }
                let target = TARGETS[self.state.reboot];
                if reboot_confirm(target) == which {
                    fx.push(Effect::Reboot(target));
                }
            }
            Confirm::Wipe => {
                if self.refuses_to_leave(now) {
                    return fx;
                }
                let chosen: Vec<Wipe> = WIPES.iter().zip(self.state.wipe).filter(|(_, on)| *on).map(|(&w, _)| w).collect();
                match chosen.is_empty() {
                    true => self.say(l.pick(texts::toast::CHOOSE_WIPE), now),
                    false => fx.push(Effect::Wipe(chosen)),
                }
            }
            Confirm::Install | Confirm::InstallWipe => {
                if let Install::Confirming { version, .. } = &self.state.install {
                    self.state.install = Install::Updating { version: version.clone(), stage: None, overwriting: false };
                    fx.push(Effect::Install);
                    self.refresh();
                }
            }
            Confirm::RunScript => {
                if self.state.install == Install::ConfirmingScript {
                    self.state.install = Install::Scripting { stage: None, running: false };
                    fx.push(Effect::Install);
                    self.refresh();
                }
            }
            Confirm::Backup => {
                let s = &self.state;
                let refused = if !s.backup.contains(&true) {
                    Some(texts::toast::CHOOSE_BACKUP)
                } else if (s.backup[DATA_PART] || s.backup[MEDIA_PART]) && s.data != Data::Open {
                    Some(texts::toast::DECRYPT_TO_BACK_UP)
                } else if s.place_open(s.backup_to) {
                    None
                } else {
                    Some(match (s.backup_to, &s.usb_drive) {
                        (Place::Storage, _) if s.data == Data::Erased => DATA_ERASED,
                        (Place::Storage, _) => DECRYPT_FIRST,
                        (Place::UsbDrive, Some(UsbDrive::Unreadable(_))) => USB_DRIVE_UNREADABLE,
                        (Place::UsbDrive, _) => USB_DRIVE_WANTED,
                    })
                };
                let backup = Effect::Backup { parts: s.backup, place: s.backup_to, compress: s.compress, verify: s.verify };
                match refused {
                    Some(why) => self.say(l.pick(why), now),
                    None => fx.push(backup),
                }
            }
            Confirm::Restore => {
                let (entry, parts) = self.state.restore.as_ref().expect("the restore page shows a backup");
                let restore = Effect::Restore { place: entry.place, name: entry.name.clone(), parts: *parts };
                // The files of the data partition and of internal storage go
                // back into a data partition that is open: one erased is
                // made again by the system, as it next starts.
                let files = parts[DATA_PART] || parts[MEDIA_PART];
                if !parts.contains(&true) {
                    self.say(l.pick(texts::toast::CHOOSE_RESTORE), now);
                } else if files && self.state.data == Data::Erased {
                    self.say(l.pick(texts::toast::RESTORE_ONCE_MADE), now);
                } else if files && self.state.data != Data::Open {
                    self.say(l.pick(texts::toast::DECRYPT_TO_RESTORE), now);
                } else {
                    fx.push(restore);
                }
            }
            Confirm::DeleteBackup => {
                let (entry, _) = self.state.restore.as_ref().expect("the restore page shows a backup");
                fx.push(Effect::DeleteBackup { place: entry.place, name: entry.name.clone() });
            }
            Confirm::Slot => match (&self.state.boot_slots, self.state.next_slot) {
                (Some(Ok(slots)), Some(pick)) if pick != slots.active => {
                    if slots.bootable[pick.number() as usize] {
                        fx.push(Effect::SetSlot(pick));
                    } else {
                        self.say(&texts::toast::slot_unbootable(l, pick.letter()), now);
                    }
                }
                (Some(Ok(slots)), _) => self.say(&texts::toast::slot_already_next(l, slots.active.letter()), now),
                _ => self.say(l.pick(texts::slot::UNREADABLE), now),
            },
            Confirm::FactoryReset => {
                if self.refuses_to_leave(now) {
                    return fx;
                }
                if !matches!(self.state.install, Install::Idle | Install::Finished { .. }) {
                    self.say(l.among("安装还没完成，先让它完成再重置", "安裝還沒完成，先讓它完成再重置", "An install is under way; let it finish before a reset"), now);
                    return fx;
                }
                if let (Some(keep), false) = (self.state.reset_keep, self.reset_waits(now)) {
                    fx.push(Effect::FactoryReset { keep, systems: self.state.keeps_systems() });
                }
            }
            Confirm::Merge => {
                if self.state.update == Standing::Waiting {
                    self.state.update = Standing::Merging(0.0);
                    self.refresh();
                    fx.push(Effect::Merge);
                }
            }
            Confirm::DeleteEntry => fx.push(Effect::Delete(vec![self.entry_path()])),
            Confirm::Avb => match self.state.avb_pending.take() {
                Some((expected, check, false)) => fx.push(Effect::SetAvb { expected, check, disabled: false }),
                Some((expected, check, true)) => {
                    self.state.avb_pending = Some((expected, check, true));
                    self.state.avb_confirming = true;
                    self.state.confirm = 0.0;
                    self.refresh();
                }
                None => self.say(
                    l.among("没有待确认的改动", "沒有待確認的變更", "There is no change to confirm"),
                    now,
                ),
            },
            Confirm::AvbDisable => match self.state.avb_pending.take() {
                Some((expected, check, true)) => {
                    self.state.avb_confirming = false;
                    fx.push(Effect::SetAvb { expected, check, disabled: true });
                }
                other => {
                    self.state.avb_pending = other;
                    self.state.avb_confirming = false;
                    self.say(
                        l.among("没有要关闭的校验", "沒有要關閉的驗證", "There is no check to turn off"),
                        now,
                    );
                }
            },
            Confirm::VbmetaRestore => match self.state.vbmeta_pending.take() {
                Some(copy) => fx.push(Effect::VbmetaRestore { place: copy.place, name: copy.name }),
                None => self.say(
                    l.among("没有选择要写回的备份", "沒有選擇要寫回的備份", "No copy is chosen to write back"),
                    now,
                ),
            },
            // The partition has to be open; whether its users have unlocked
            // their own files makes no difference.
            Confirm::Relabel => match self.state.data {
                Data::Open | Data::Locked { .. } => fx.push(Effect::Relabel),
                Data::Opening => self.say(l.pick(DATA_OPENING), now),
                Data::Erased => self.say(l.pick(DATA_ERASED), now),
                Data::Closed | Data::Failed(_) => self.say(l.pick(texts::toast::OPEN_DATA_FIRST), now),
            },
            // The data partition is reached through its own key whether or
            // not it is open, but not while it is being opened or erased.
            Confirm::Filesystem => {
                let row = self.fs_row().expect("the page of a partition shows one that was read");
                let data = row.name == DATA_PARTITION;
                match (&self.state.fs_action, &self.state.data) {
                    (_, Data::Opening) if data => self.say(l.pick(DATA_OPENING), now),
                    (FsAction::Repair, Data::Erased) if data => self.say(l.pick(DATA_ERASED), now),
                    (action, _) => fx.push(Effect::Filesystem { name: row.name.clone(), action: action.clone() }),
                }
            }
            Confirm::Flash => {
                if let Install::Choosing(choice) = &self.state.install {
                    let FlashTarget { name, place, .. } = choice.partitions[choice.partition].clone();
                    fx.push(Effect::Flash { partition: name.clone(), place, pick: choice.pick });
                    self.state.install = Install::Flashing { partition: name, stage: None };
                    self.refresh();
                }
            }
            Confirm::SwitchSystem => {
                if let (Some(Ok(systems)), Some(pick)) = (&self.state.systems, self.state.system_pick)
                    && pick != starting(systems)
                {
                    fx.push(Effect::SwitchSystem(pick));
                    self.state.systems_work = Some(SystemsWork::Switching(pick));
                    self.state.system_pick = None;
                    self.refresh();
                }
            }
            Confirm::RemoveSystem => {
                fx.push(Effect::RemoveSystem);
                self.state.systems_work = Some(SystemsWork::Removing);
                self.state.asking_delete = false;
                self.state.system_pick = None;
                self.refresh();
            }
            Confirm::InstallSystem => {
                if let Install::SystemChoosing(choice) = &self.state.install {
                    fx.push(Effect::InstallSystem { size: choice.sizes[choice.size] });
                    self.state.install = Install::Systeming { name: choice.name.clone(), stage: None };
                    self.refresh();
                }
            }
        }
        fx
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn search_finds_by_pinyin_typed_on_its_own_keyboard() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        type_text(&mut app, &f, &i, "bf");
        assert_eq!(app.state.search, "bf");
        let opens: Vec<Action> = app.frame(&f, &i).hits.iter().map(|h| h.action).filter(|a| matches!(a, Action::Open(_))).collect();
        assert_eq!(opens, [Action::Open(Screen::Backup)]);
        tap(&mut app, &f, &i, Action::Type(Cap::Backspace));
        assert_eq!(app.state.search, "b");
        tap(&mut app, &f, &i, Action::ClearSearch);
        assert_eq!(app.state.search, "");
        type_text(&mut app, &f, &i, "xpsj");
        tap(&mut app, &f, &i, Action::Type(Cap::Enter));
        assert_eq!(app.screen(), Screen::ScreenOff, "return opens the first result");
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::Search);
    }

    #[test]
    fn pinyin_is_shown_in_the_field_before_a_candidate_is_taken() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        app.act(Action::ImeToggle, 0);
        let frame = app.frame(&f, &i);
        let w = frame.canvas.w;
        let field = frame.text_field.expect("the search field is a text field");
        let y = field.y.floor() as u32;
        let h = field.h.ceil() as u32;
        let before = frame.canvas.crop(0, y, w, h);
        tap(&mut app, &f, &i, Action::Type(Cap::Char('z')));
        let frame = app.frame(&f, &i);
        let after = frame.canvas.crop(0, y, w, h);
        assert_ne!(before.data, after.data, "the field shows the pinyin being typed");
        assert_eq!(app.state.search, "", "a candidate has not replaced the pinyin yet");
    }

    #[test]
    fn pinyin_typing_redraws_the_part_above_the_keyboard() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        app.act(Action::ImeToggle, 0);
        app.frame(&f, &i);
        app.act(Action::Type(Cap::Char('z')), 0);
        assert!(
            !app.stale.is_empty(),
            "the candidate bar and the field above the keys are drawn again"
        );
    }

    #[test]
    fn pinyin_candidate_bar_is_drawn_again() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        app.act(Action::ImeToggle, 0);
        let t = app.theme();
        let top = t.m.h as f32 - widgets::keyboard_height(&t);
        let (y, h) = ((top - t.m.dp(52.0)).floor() as u32, t.m.dp(44.0).ceil() as u32);
        let before = app.frame(&f, &i).canvas.crop(0, y, t.m.w, h);
        tap(&mut app, &f, &i, Action::Type(Cap::Char('n')));
        tap(&mut app, &f, &i, Action::Type(Cap::Char('i')));
        let after = app.frame(&f, &i).canvas.crop(0, y, t.m.w, h);
        assert_ne!(before.data, after.data, "the typed pinyin and its candidates are drawn");
    }

    #[test]
    fn pinyin_candidates_show_as_the_keys_are_typed() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        app.act(Action::ImeToggle, 0);
        tap(&mut app, &f, &i, Action::Type(Cap::Char('n')));
        tap(&mut app, &f, &i, Action::Type(Cap::Char('i')));
        assert_eq!(app.state.composing, "ni");
        let frame = app.frame(&f, &i);
        assert!(
            frame.hits.iter().any(|h| matches!(h.action, Action::ImePick(_))),
            "the candidate bar is drawn when a whole syllable is typed"
        );
    }

    #[test]
    fn the_pinyin_candidates_slide_sideways_without_taking_one() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        app.act(Action::ImeToggle, 0);
        for ch in ['f', 'a', 'n'] {
            tap(&mut app, &f, &i, Action::Type(Cap::Char(ch)));
        }
        let _ = app.frame(&f, &i);
        let t = app.theme();
        let layout = crate::pages::pinyin_bar_layout(&t, &f, &app.state);
        assert!(layout.scroll_max > 0, "fan offers candidates beyond the bar");
        let _ = app.frame(&f, &i);
        let (x, y) = (layout.viewport.x + layout.viewport.w / 2.0, layout.viewport.y + layout.viewport.h / 2.0);
        app.touch(Touch::Down(x, y), &f, 0);
        app.touch(Touch::Move(x - t.m.dp(120.0), y + 2.0), &f, 0);
        app.touch(Touch::Up, &f, 0);
        assert!(app.state.pinyin.scroll > 0, "a left swipe brings later candidates in");
        assert_eq!(app.state.pinyin.buffer, "fan", "swiping the bar does not pick a candidate");
        assert_eq!(app.state.search, "");
    }

    #[test]
    fn the_candidate_bar_slides_inside_a_sheet_too() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Settings, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::LockSettings));
        tap(&mut app, &f, &i, Action::LockTab(3));
        tap(&mut app, &f, &i, Action::Open(Screen::LockOwner));
        tap(&mut app, &f, &i, Action::TypeInto(Field::LockOwner));
        app.act(Action::ImeToggle, 0);
        for ch in ['f', 'a', 'n'] {
            tap(&mut app, &f, &i, Action::Type(Cap::Char(ch)));
        }
        let _ = app.frame(&f, &i);
        let t = app.theme();
        let layout = crate::pages::pinyin_bar_layout(&t, &f, &app.state);
        assert!(layout.scroll_max > 0);
        let card = app.sheet_card().expect("the owner page is a sheet");
        let (x, y) = (
            card.x as f32 + layout.viewport.x + layout.viewport.w / 2.0,
            card.y as f32 + layout.viewport.y + layout.viewport.h / 2.0,
        );
        app.touch(Touch::Down(x, y), &f, 0);
        app.touch(Touch::Move(x - t.m.dp(120.0), y + 2.0), &f, 0);
        app.touch(Touch::Up, &f, 0);
        assert!(app.state.pinyin.scroll > 0);
    }

    #[test]
    fn pinyin_space_commits_the_phrase() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        app.act(Action::ImeToggle, 0);
        for ch in ['n', 'i', 'h', 'a', 'o'] {
            tap(&mut app, &f, &i, Action::Type(Cap::Char(ch)));
        }
        assert_eq!(app.state.composing, "nihao");
        tap(&mut app, &f, &i, Action::Type(Cap::Space));
        assert_eq!(app.state.search, "你好");
        assert!(app.state.composing.is_empty());
    }

    #[test]
    fn taking_one_candidate_keeps_the_next_syllable() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        app.act(Action::ImeToggle, 0);
        for ch in ['n', 'i', 'h', 'a', 'o'] {
            tap(&mut app, &f, &i, Action::Type(Cap::Char(ch)));
        }
        tap(&mut app, &f, &i, Action::ImePick(1));
        assert_eq!(app.state.search, "你");
        assert_eq!(app.state.composing, "hao");
        assert_eq!(app.state.pinyin.buffer, "hao");
    }

    #[test]
    fn the_home_without_a_search_bar_opens_search_without_the_old_morph() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        assert!(app.frame(&f, &i).fold.is_none(), "the madrid home has no search bar");
        app.act(Action::Open(Screen::Search), 1000);
        assert_eq!(app.screen(), Screen::Search);
        assert!(app.morph.is_none(), "no bar to carry up to search");
        app.frame(&f, &i);
        app.act(Action::Back, 2000);
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.morph.is_none(), "and none to carry back down");
    }

    #[test]
    fn shift_makes_one_capital_and_the_layers_switch() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        tap(&mut app, &f, &i, Action::Type(Cap::Shift));
        type_text(&mut app, &f, &i, "ab");
        assert_eq!(app.state.search, "Ab");
        tap(&mut app, &f, &i, Action::Type(Cap::Show(Layer::Digits)));
        type_text(&mut app, &f, &i, "1");
        tap(&mut app, &f, &i, Action::Type(Cap::Show(Layer::Symbols)));
        type_text(&mut app, &f, &i, "|");
        tap(&mut app, &f, &i, Action::Type(Cap::Space));
        assert_eq!(app.state.search, "Ab1| ");
        tap(&mut app, &f, &i, Action::Type(Cap::Show(Layer::Letters)));
        assert_eq!(app.state.layer, Layer::Letters);
    }

    #[test]
    fn a_key_shows_held_down_while_touched() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        let (x, y) = spot(&mut app, &f, &i, Action::Type(Cap::Char('q')));
        app.touch(Touch::Down(x, y), &f, 0);
        assert_eq!(app.state.key_held(), Some(Cap::Char('q')));
        app.touch(Touch::Up, &f, 0);
        assert_eq!(app.state.held, None);
        assert_eq!(app.state.search, "q");
    }
}

/// A fresh zip archive for `paths`, in `folder`: named after the one entry
/// when there is one, and a plain archive otherwise.
fn archive_path(l: Lang, folder: &str, paths: &[String]) -> String {
    let base = if paths.len() == 1 {
        std::path::Path::new(&paths[0])
            .file_stem()
            .and_then(|stem| stem.to_str())
            .filter(|stem| !stem.is_empty())
            .map(str::to_owned)
    } else {
        None
    }
    .unwrap_or_else(|| l.among("压缩包", "壓縮包", "Archive").to_string());
    let mut name = format!("{base}.zip");
    let mut n = 1;
    while std::path::Path::new(folder).join(&name).exists() {
        name = format!("{base} ({n}).zip");
        n += 1;
    }
    std::path::Path::new(folder).join(name).to_string_lossy().into_owned()
}
