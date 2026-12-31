//! Root provider status and writing: what the phone runs, the KMI a
//! provider's module was built for, and writing it into boot or init_boot.

use super::*;

/// One module the recovery can write, as the page lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KmiRow {
    /// `android<release>-<kernel>`, as KernelSU names it.
    pub id: String,
    pub android: u8,
    pub kernel: String,
    /// The partition it goes into by default.
    pub target: String,
}

/// What the boot image the phone starts from is patched with, as the image
/// itself says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BootKind {
    Stock,
    KernelSu,
    Magisk,
}

/// One slot's boot partition, as the root manager offers it to patch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotRow {
    /// The slot's letter, as the phone names it: `A` or `B`.
    pub slot: String,
    /// The partition this KMI patches: `init_boot` or `boot`.
    pub target: String,
    /// What that partition holds now.
    pub boot: Option<BootKind>,
}

/// One root provider's manager APK, as Android and the recovery's saved
/// files show it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagerRow {
    pub provider: String,
    /// The manager package Android would list.
    pub package: String,
    /// The manager app is installed in Android.
    pub installed: bool,
    /// The manager APK the recovery saved for this provider, to install on
    /// the next Android boot.
    pub saved: Option<String>,
    /// The installed manager's own version, with its package version code.
    pub version: Option<String>,
}

/// What the phone and KernelSU's payloads say before anything is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KernelSuStatus {
    /// KernelSU's userspace was found in the data partition.
    pub installed: bool,
    /// The kernel running the recovery already carries KernelSU itself,
    /// so there is no boot image to patch.
    pub built_in: bool,
    /// The stock image this recovery wrote KernelSU over is still there.
    pub has_backup: bool,
    /// What the boot image the phone starts from holds now.
    pub boot: Option<BootKind>,
    /// Magisk is installed beside the root providers; writing a root
    /// provider would put two roots on the same boot.
    pub magisk_installed: bool,
    /// The partition the record's backup came from.
    pub backup_target: Option<String>,
    pub version: Option<String>,
    /// The bootloader lets its boot images be written.
    pub unlocked: bool,
    /// The slot whose boot image is written, where the phone has slots.
    pub slot: Option<String>,
    /// The row the kernel's own version picks, where it picks one.
    pub default: Option<usize>,
    pub kmis: Vec<KmiRow>,
    /// The manager Android has installed, its package's own name, where one
    /// of the known providers' managers is there.
    pub provider: Option<String>,
    /// The manager APK the last write kept in internal storage.
    pub manager: Option<String>,
    /// Each selectable provider's manager app, in provider order.
    pub managers: Vec<ManagerRow>,
    /// Both slots, with what each boot image holds.
    pub slots: Vec<SlotRow>,
}

impl KernelSuStatus {
    /// The provider of the root that is actually on the phone, for the
    /// status card.  `selected` is the provider chosen for the next patch,
    /// which may be the other one; it is the fallback only when no installed
    /// manager reveals the current provider.
    pub fn current_provider<'a>(&'a self, selected: &'a str) -> &'a str {
        self.provider.as_deref().unwrap_or(selected)
    }
}

/// How far writing KernelSU has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KernelSuStage {
    Preparing,
    Patching,
    BackingUp,
    Writing,
    Checking,
}

/// How writing KernelSU ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KernelSuEnd {
    Installed { target: String, backup: String, manager: String },
    Restored { target: String },
    Failed(String),
}

/// Writing KernelSU, or how it last ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KernelSuJob {
    pub stage: KernelSuStage,
    pub outcome: Option<KernelSuEnd>,
    /// The latest release's version, once it has been downloaded.
    pub fetched: Option<String>,
}

impl KernelSuStage {
    pub fn done(self) -> bool {
        matches!(self, KernelSuStage::Checking)
    }
}

impl App {
    /// What the phone and KernelSU's payloads say, when a job updates it.
    pub fn set_kernel_su(&mut self, status: Result<KernelSuStatus, String>) {
        self.apply_kernel_su(status, false);
    }

    /// What the phone says when the Root page opens.  The picker returns to
    /// the installed manager, so the next patch method starts in step with
    /// the Root that is actually on the phone.
    pub fn set_kernel_su_opening(&mut self, status: Result<KernelSuStatus, String>) {
        self.apply_kernel_su(status, true);
    }

    fn apply_kernel_su(&mut self, status: Result<KernelSuStatus, String>, opening: bool) {
        let first_read = !matches!(self.state.kernel_su, Some(Ok(_)));
        if let Ok(s) = &status {
            if opening || first_read {
                match s.provider.as_deref() {
                    Some("FinaSU") => self.state.root_provider = 1,
                    Some("SukiSU Ultra") => self.state.root_provider = 2,
                    _ => {}
                }
            }
            if self.state.kernel_su_kmi.is_none() {
                self.state.kernel_su_kmi = s.default;
            }
        }
        self.state.kernel_su = Some(status);
        self.refresh();
    }

    /// The KMI the KernelSU popup writes.
    pub fn set_kernel_su_kmi(&mut self, at: usize) {
        if self.state.kernel_su.as_ref().is_some_and(|r| r.as_ref().is_ok_and(|s| at < s.kmis.len())) {
            self.state.kernel_su_kmi = Some(at);
            self.refresh();
        }
    }

    /// Writing KernelSU has begun.
    pub fn kernel_su_started(&mut self) {
        self.state.kernel_su_job = Some(KernelSuJob { stage: KernelSuStage::Preparing, outcome: None, fetched: None });
        self.refresh();
    }

    /// How far writing KernelSU has come.
    pub fn kernel_su_progress(&mut self, stage: KernelSuStage) {
        let job = self.state.kernel_su_job.get_or_insert(KernelSuJob { stage, outcome: None, fetched: None });
        if job.outcome.is_none() {
            job.stage = stage;
            self.refresh();
        }
    }

    /// The latest release has been downloaded; the page and the toast say
    /// which version is being written.
    pub fn kernel_su_fetched(&mut self, version: String, now: u64) {
        if let Some(job) = &mut self.state.kernel_su_job {
            job.fetched = Some(version.clone());
        }
        let name = self.root_provider_name();
        let said = format!(
            "{} {version}",
            self.state.lang.among(
                format!("已下载最新{name}"),
                format!("已下載最新{name}"),
                format!("Downloaded the latest {name}"),
            )
        );
        self.report(&said, now);
        self.refresh();
    }

    /// Writing KernelSU ended, and the page says how.
    pub fn kernel_su_ended(&mut self, end: KernelSuEnd, now: u64) {
        let job = self.state.kernel_su_job.get_or_insert(KernelSuJob { stage: KernelSuStage::Checking, outcome: None, fetched: None });
        job.outcome = Some(end);
        self.wake(now);
        self.refresh();
    }

    /// The phone cannot leave while KernelSU is being written.
    pub fn report_kernel_su_busy(&mut self, now: u64) {
        let name = self.root_provider_name();
        let said = self.state.lang.among(
            format!("正在写入{name}，请等待完成。"),
            format!("正在寫入{name}，請等待完成。"),
            format!("{name} is being written; wait for it to finish."),
        );
        self.report(&said, now);
    }

    /// The phone cannot leave while an update's snapshots are merging.
    pub fn report_merging(&mut self, now: u64) {
        let said = self.state.lang.pick(texts::update::MERGING);
        self.report(said, now);
    }

    /// The provider the Root page currently uses for a write.  The picker is
    /// free to choose either provider for the next patch.
    pub fn root_provider_name(&self) -> &'static str {
        if self.state.root_provider == 1 { "FinaSU" } else { "SukiSU Ultra" }
    }

    /// The provider the root on the phone actually came from.  The patch
    /// card describes this root, while the picker above it chooses the
    /// provider for the next write; the manager card below follows the
    /// picker.  With no manager installed the actual provider cannot be
    /// told apart from the choice.
    pub fn root_status_provider_name(&self) -> &str {
        let selected = self.root_provider_name();
        self.state
            .kernel_su
            .as_ref()
            .and_then(|status| status.as_ref().ok())
            .map_or(selected, |status| status.current_provider(selected))
    }

    /// The selected provider's manager row.
    pub fn root_manager(&self) -> Option<&ManagerRow> {
        let status = self.state.kernel_su.as_ref()?.as_ref().ok()?;
        let name = self.root_provider_name();
        status.managers.iter().find(|manager| manager.provider == name)
    }

    /// The KMI the page would write.
    pub fn kernel_su_kmi(&self) -> Option<&KmiRow> {
        let status = self.state.kernel_su.as_ref()?.as_ref().ok()?;
        let at = self.state.kernel_su_kmi.or(status.default)?;
        status.kmis.get(at)
    }

    /// The selected provider's manager was downloaded: stage its install for
    /// the next Android boot, or say how it failed.
    pub fn root_manager_fetched(&mut self, result: Result<String, String>, now: u64) {
        let l = self.state.lang;
        self.state.root_manager_fetching = false;
        match result {
            Ok(path) => match super::manager_install::stage(&path, false) {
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
            },
            Err(why) => self.report(
                &l.among(
                    format!("下载管理器失败：{why}"),
                    format!("下載管理器失敗：{why}"),
                    format!("Could not download the manager: {why}"),
                ),
                now,
            ),
        }
        self.refresh();
    }

    /// The provider's newest online tag was asked for: say it, and whether
    /// The provider's newest online tag was asked for: say it, and whether
    /// the installed provider is already that version.
    pub fn root_checked(&mut self, result: Result<String, String>, now: u64) {
        let l = self.state.lang;
        let said = match result {
            Ok(tag) => {
                let installed = self.state.kernel_su.as_ref().and_then(|r| r.as_ref().ok()).and_then(|st| st.version.clone());
                if installed.as_deref() == Some(tag.as_str()) {
                    l.among(format!("已是最新版本：{tag}"), format!("已是最新版本：{tag}"), format!("Already the newest version: {tag}"))
                } else {
                    l.among(format!("在线最新版本：{tag}"), format!("線上最新版本：{tag}"), format!("Newest online version: {tag}"))
                }
            }
            Err(why) => why,
        };
        self.say(&said, now);
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;
    use crate::app::{Data, Effect};

    fn status() -> KernelSuStatus {
        KernelSuStatus {
            installed: false,
            built_in: false,
            has_backup: false,
            boot: Some(BootKind::Stock),
            magisk_installed: false,
            backup_target: None,
            version: None,
            unlocked: true,
            slot: Some("B".into()),
            default: Some(1),
            kmis: vec![
                KmiRow { id: "android13-5.10".into(), android: 13, kernel: "5.10".into(), target: "boot".into() },
                KmiRow { id: "android17-6.18".into(), android: 17, kernel: "6.18".into(), target: "init_boot".into() },
            ],
            provider: None,
            manager: None,
            managers: vec![
                ManagerRow { provider: "FinaSU".into(), package: "me.yuki.fina".into(), installed: false, saved: None, version: None },
                ManagerRow { provider: "SukiSU Ultra".into(), package: "com.sukisu.ultra".into(), installed: false, saved: None, version: None },
            ],
            slots: Vec::new(),
        }
    }

    #[test]
    fn the_root_page_offers_manager_install_or_removal_as_the_manager_stands() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Root, W, H, PPD);
        let mut st = status();
        st.managers[0].saved = Some("/sdcard/Download/Skyward/FinaSU.apk".into());
        st.managers[0].installed = true;
        app.set_kernel_su(Ok(st));
        app.state.data = Data::Open;
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::RootManagerRemove), "an installed manager offers removal");
        assert!(!frame.hits.iter().any(|hit| hit.action == Action::RootManagerInstall), "an installed manager is not offered for install again");

        let mut st = status();
        st.managers[0].saved = Some("/sdcard/Download/Skyward/FinaSU.apk".into());
        app.set_kernel_su(Ok(st));
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::RootManagerInstall), "a saved APK is offered while no manager is installed");
        assert!(!frame.hits.iter().any(|hit| hit.action == Action::RootManagerRemove));

        let st = status();
        app.set_kernel_su(Ok(st));
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::RootManagerDownload), "a missing manager is offered for download");
        assert!(!frame.hits.iter().any(|hit| hit.action == Action::RootManagerRemove));
    }

    #[test]
    fn the_root_page_offers_only_fina_su_and_suki_su_ultra() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Root, W, H, PPD);
        app.set_kernel_su(Ok(status()));
        app.state.data = Data::Open;
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::PickRootProvider(1)), "FinaSU is offered");
        assert!(frame.hits.iter().any(|hit| hit.action == Action::PickRootProvider(2)), "SukiSU Ultra is offered");
        assert!(!frame.hits.iter().any(|hit| hit.action == Action::PickRootProvider(0)), "KernelSU is no longer offered");
        assert!(!frame.hits.iter().any(|hit| hit.action == Action::PickRootProvider(3)), "BakaSU is no longer offered");

        let mut st = status();
        st.provider = Some("BakaSU".into());
        st.manager = Some("/sdcard/Download/Skyward/BakaSU.apk".into());
        app.set_kernel_su(Ok(st));
        assert_eq!(app.state.root_provider, 1, "an unsupported installed manager falls back to FinaSU");
        let frame = app.frame(&f, &i);
        assert!(!frame.hits.iter().any(|hit| hit.action == Action::RootManagerRemove), "BakaSU's manager card is gone");
        assert!(!frame.hits.iter().any(|hit| hit.action == Action::RootManagerInstall), "no install action for an unsupported manager");

        let mut st = status();
        st.provider = Some("KernelSU".into());
        st.manager = Some("/sdcard/Download/Skyward/KernelSU.apk".into());
        app.set_kernel_su(Ok(st));
        assert_eq!(app.state.root_provider, 1, "a KernelSU manager falls back to FinaSU");
        let frame = app.frame(&f, &i);
        assert!(!frame.hits.iter().any(|hit| hit.action == Action::RootManagerRemove), "KernelSU's manager card is gone");
        assert!(!frame.hits.iter().any(|hit| hit.action == Action::RootManagerInstall), "no install action for KernelSU's saved APK");
    }

    #[test]
    fn the_provider_choice_stays_free_when_fina_su_is_installed() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Root, W, H, PPD);
        let mut st = status();
        st.managers[0].installed = true;
        st.managers[0].saved = Some("/sdcard/Download/Skyward/FinaSU.apk".into());
        app.set_kernel_su(Ok(st));
        app.state.data = Data::Open;
        app.state.root_provider = 2;
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::PickRootProvider(2)), "SukiSU stays selectable while FinaSU is installed");
        assert!(frame.hits.iter().any(|hit| hit.action == Action::PickRootProvider(1)), "FinaSU remains selectable");
        app.act(Action::PickRootProvider(2), 0);
        assert_eq!(app.state.root_provider, 2, "the selected provider is kept");
    }

    #[test]
    fn the_manager_card_follows_the_selected_provider() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Root, W, H, PPD);
        let mut st = status();
        st.managers[1].installed = true;
        st.managers[1].saved = Some("/sdcard/Download/Skyward/SukiSU.apk".into());
        st.provider = Some("SukiSU Ultra".into());
        app.set_kernel_su(Ok(st));
        app.state.data = Data::Open;
        app.act(Action::PickRootProvider(2), 0);
        assert!(app.frame(&f, &i).hits.iter().any(|hit| hit.action == Action::RootManagerRemove), "the SukiSU card is shown");
        app.act(Action::PickRootProvider(1), 0);
        assert_eq!(app.state.root_provider, 1);
        let frame = app.frame(&f, &i);
        assert!(!frame.hits.iter().any(|hit| hit.action == Action::RootManagerRemove), "the installed SukiSU manager is not shown under FinaSU");
        assert!(frame.hits.iter().any(|hit| hit.action == Action::PickRootProvider(2)), "the other provider remains selectable");
        assert!(frame.hits.iter().any(|hit| hit.action == Action::RootManagerDownload), "FinaSU's missing manager offers download");
    }

    #[test]
    fn the_status_card_keeps_the_installed_provider_while_the_picker_changes() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Root, W, H, PPD);
        let mut st = status();
        st.built_in = true;
        st.installed = true;
        st.provider = Some("FinaSU".into());
        st.version = Some("2.2.2 (uapi: 7) (33475)".into());
        st.managers[0].installed = true;
        st.managers[0].saved = Some("/sdcard/Download/Skyward/FinaSU.apk".into());
        app.set_kernel_su(Ok(st));
        app.state.data = Data::Open;
        assert_eq!(app.root_status_provider_name(), "FinaSU", "the card names the root that is on the phone");
        app.act(Action::PickRootProvider(2), 0);
        assert_eq!(app.root_provider_name(), "SukiSU Ultra", "the picker chooses the next patch provider");
        assert_eq!(app.root_status_provider_name(), "FinaSU", "the status card does not relabel the installed root");
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::RootManagerDownload), "the selected provider's missing manager is still offered");
    }

    #[test]
    fn the_picker_starts_at_the_installed_manager_and_keeps_a_later_choice() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Root, W, H, PPD);
        let mut st = status();
        st.managers[1].installed = true;
        st.provider = Some("SukiSU Ultra".into());
        app.set_kernel_su(Ok(st));
        app.state.data = Data::Open;
        assert_eq!(app.state.root_provider, 2, "the picker starts at the installed SukiSU Ultra manager");
        app.act(Action::PickRootProvider(1), 0);
        assert_eq!(app.state.root_provider, 1, "the user can still choose FinaSU");
        let mut st = status();
        st.provider = Some("SukiSU Ultra".into());
        app.set_kernel_su(Ok(st));
        assert_eq!(app.state.root_provider, 1, "a later status read does not take the user's choice away");
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::PickRootProvider(2)), "the other provider remains selectable");
    }

    #[test]
    fn opening_the_root_page_returns_the_picker_to_the_installed_manager() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Root, W, H, PPD);
        let mut st = status();
        st.managers[0].installed = true;
        st.provider = Some("FinaSU".into());
        app.set_kernel_su(Ok(st));
        app.state.data = Data::Open;
        app.act(Action::PickRootProvider(2), 0);
        assert_eq!(app.state.root_provider, 2, "a choice is free");
        let mut st = status();
        st.managers[0].installed = true;
        st.provider = Some("FinaSU".into());
        app.set_kernel_su_opening(Ok(st));
        assert_eq!(app.state.root_provider, 1, "opening the page returns to the installed FinaSU");
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::PickRootProvider(2)), "SukiSU Ultra is still offered");
    }

    #[test]
    fn the_root_manager_patches_the_provider_and_slot_chosen_on_its_popup() {
        let mut app = App::new(Screen::Root, W, H, PPD);
        let mut st = status();
        st.unlocked = true;
        st.slots = vec![
            SlotRow { slot: "A".into(), target: "init_boot".into(), boot: Some(BootKind::Stock) },
            SlotRow { slot: "B".into(), target: "init_boot".into(), boot: Some(BootKind::Stock) },
        ];
        app.set_kernel_su(Ok(st));
        app.state.data = Data::Open;
        assert_eq!(app.state.root_provider, 1, "no installed manager leaves FinaSU chosen");
        app.act(Action::PickRootProvider(2), 0);
        app.act(Action::PickRootSlot(1), 0);
        assert_eq!((app.state.root_provider, app.state.root_slot), (2, Some(skyward_vab::Slot::B)));
        let fx = app.confirmed(Confirm::KernelSu, 0);
        assert_eq!(
            fx,
            vec![Effect::InstallKernelSuLatestOn {
                kmi: "android17-6.18".into(),
                module: None,
                channel: 2,
                slot: Some(skyward_vab::Slot::B),
            }]
        );
        assert!(app.state.kernel_su_job.is_some());
    }

    #[test]
    fn writing_reports_its_stages_and_end_without_losing_them() {
        let mut app = App::new(Screen::Root, W, H, PPD);
        app.kernel_su_started();
        app.kernel_su_progress(KernelSuStage::Patching);
        assert_eq!(app.state.kernel_su_job.as_ref().unwrap().stage, KernelSuStage::Patching);
        app.kernel_su_ended(
            KernelSuEnd::Installed {
                target: "init_boot".into(),
                backup: "/data/media/0/Skyward/root/a.img".into(),
                manager: "/sdcard/Download/Skyward/KernelSU.apk".into(),
            },
            0,
        );
        assert!(matches!(app.state.kernel_su_job.as_ref().unwrap().outcome, Some(KernelSuEnd::Installed { .. })));
    }

    #[test]
    fn the_root_page_asks_the_runtime_to_check_its_provider_online() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Root, W, H, PPD);
        app.set_kernel_su(Ok(status()));
        app.state.data = Data::Open;
        app.state.root_provider = 2;
        assert_eq!(app.act(Action::CheckRootUpdates, 0), vec![Effect::CheckRootUpdates { channel: 2 }]);
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::CheckRootUpdates), "the root page offers an online check");
    }


    #[test]
    fn a_built_in_kernel_shows_the_aera_patch_card_without_offering_a_patch() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Root, W, H, PPD);
        let mut st = status();
        st.built_in = true;
        st.has_backup = true;
        st.boot = Some(BootKind::KernelSu);
        st.provider = Some("FinaSU".into());
        st.manager = Some("/sdcard/Download/Skyward/FinaSU.apk".into());
        st.version = Some("2.2.2 (uapi: 7) (32772)".into());
        let mut slot = status();
        slot.slots = vec![
            SlotRow { slot: "A".into(), target: "init_boot".into(), boot: Some(BootKind::KernelSu) },
            SlotRow { slot: "B".into(), target: "init_boot".into(), boot: Some(BootKind::KernelSu) },
        ];
        st.slots = slot.slots;
        app.set_kernel_su(Ok(st));
        app.state.data = Data::Open;
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::CheckRootUpdates), "the patch card still checks online");
        assert!(frame.hits.iter().any(|hit| hit.action == Action::RestoreKernelSu), "the patch card still restores a backup");
        assert!(!frame.hits.iter().any(|hit| hit.action == Action::RootPatch), "a built-in kernel is not offered a patch");
    }

    #[test]
    fn a_magisk_root_blocks_the_provider_patch() {
        let mut app = App::new(Screen::Root, W, H, PPD);
        let mut st = status();
        st.magisk_installed = true;
        app.set_kernel_su(Ok(st));
        app.state.data = Data::Open;
        assert!(app.confirmed(Confirm::KernelSu, 0).is_empty(), "a Magisk root is not patched over");
        assert!(app.state.kernel_su_job.is_none(), "no root write starts");
    }

    #[test]
    fn a_built_in_provider_does_not_block_a_different_chosen_provider() {
        let mut app = App::new(Screen::Root, W, H, PPD);
        let mut st = status();
        st.built_in = true;
        st.installed = true;
        st.provider = Some("FinaSU".into());
        st.unlocked = true;
        app.set_kernel_su(Ok(st));
        app.state.data = Data::Open;
        assert!(app.confirmed(Confirm::KernelSu, 0).is_empty(), "the built-in FinaSU still blocks patching FinaSU over itself");
        app.act(Action::PickRootProvider(2), 0);
        let fx = app.confirmed(Confirm::KernelSu, 0);
        assert_eq!(
            fx,
            vec![Effect::InstallKernelSuLatestOn {
                kmi: "android17-6.18".into(),
                module: None,
                channel: 2,
                slot: None,
            }],
            "a different selected provider may be written over the built-in one"
        );
        assert!(app.state.kernel_su_job.is_some());
    }

    #[test]
    fn the_root_status_opens_the_kernelsu_popup_with_kmi_online_and_confirm() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Root, W, H, PPD);
        let mut st = status();
        st.has_backup = true;
        st.backup_target = Some("init_boot".into());
        app.set_kernel_su(Ok(st));
        app.state.data = Data::Open;
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::Open(Screen::KernelSu)), "the patch status opens the details popup");
        assert!(frame.hits.iter().any(|hit| hit.action == Action::RestoreKernelSu), "the stock backup is restored from the patch card");
        tap(&mut app, &f, &i, Action::Open(Screen::KernelSu));
        assert_eq!(app.screen(), Screen::KernelSu);
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::Open(Screen::KernelSuKmi)), "KMI is shown");
        assert!(frame.hits.iter().any(|hit| hit.action == Action::Toggle(Switch::KernelSuOnline)), "the online fetch is shown");
        assert!(frame.hits.iter().any(|hit| hit.action == Action::Confirm(Confirm::KernelSu)), "the patch slide is shown");
        tap(&mut app, &f, &i, Action::Open(Screen::KernelSuKmi));
        assert_eq!(app.screen(), Screen::KernelSuKmi);
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::Open(Screen::KernelSuModule)), "the kernel module is shown under KMI");
        tap(&mut app, &f, &i, Action::KernelSuKmi(1));
        assert_eq!((app.screen(), app.state.kernel_su_kmi), (Screen::KernelSu, Some(1)));
        tap(&mut app, &f, &i, Action::Open(Screen::KernelSuKmi));
        tap(&mut app, &f, &i, Action::Open(Screen::KernelSuModule));
        assert_eq!(app.screen(), Screen::KernelSuModule);
        tap(&mut app, &f, &i, Action::KernelSuModuleBuiltIn);
        assert_eq!((app.screen(), app.state.kernel_su_ko.as_deref()), (Screen::KernelSuModule, None));
    }

    #[test]
    fn the_patch_popup_is_named_for_the_selected_provider() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Root, W, H, PPD);
        let mut st = status();
        st.provider = Some("FinaSU".into());
        st.built_in = true;
        st.installed = true;
        st.managers[0].installed = true;
        st.managers[0].version = Some("v2.2.3 (33475)".into());
        app.set_kernel_su(Ok(st));
        app.state.data = Data::Open;
        app.act(Action::PickRootProvider(2), 0);
        tap(&mut app, &f, &i, Action::Open(Screen::KernelSu));
        assert_eq!(app.screen(), Screen::KernelSu);
        assert_eq!(app.frame(&f, &i).title.as_ref(), "SukiSU Ultra", "the patch popup names the provider it will patch");
    }

    #[test]
    fn the_online_switch_picks_the_bundled_kernelsu_payload() {
        let mut app = App::new(Screen::Root, W, H, PPD);
        let mut st = status();
        st.unlocked = true;
        app.set_kernel_su(Ok(st));
        app.state.data = Data::Open;
        app.state.root_provider = 2;
        app.state.kernel_su_online = false;
        let fx = app.confirmed(Confirm::KernelSu, 0);
        assert_eq!(fx, vec![Effect::InstallKernelSu { kmi: "android17-6.18".into(), module: None, slot: None }]);
    }

    #[test]
    fn a_missing_manager_asks_the_runtime_to_download_the_selected_providers_apk() {
        let mut app = App::new(Screen::Root, W, H, PPD);
        app.set_kernel_su(Ok(status()));
        app.state.data = Data::Open;
        app.state.root_provider = 2;
        assert_eq!(app.act(Action::RootManagerDownload, 0), vec![Effect::FetchRootManager { channel: 2 }]);
        assert!(app.state.root_manager_fetching);
    }

    #[test]
    fn the_root_sheet_has_room_for_all_its_modules_and_footer() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, 1272, 2800, 3.0);
        tap(&mut app, &f, &i, Action::Open(Screen::Root));
        let mut st = status();
        st.built_in = true;
        st.has_backup = true;
        st.boot = Some(BootKind::KernelSu);
        st.provider = Some("FinaSU".into());
        st.managers[0].installed = true;
        st.managers[0].saved = Some("/sdcard/x.apk".into());
        st.version = Some("2.2.2".into());
        st.slots = vec![
            SlotRow { slot: "A".into(), target: "init_boot".into(), boot: Some(BootKind::KernelSu) },
            SlotRow { slot: "B".into(), target: "init_boot".into(), boot: Some(BootKind::KernelSu) },
        ];
        app.set_kernel_su(Ok(st));
        app.set_modules(Ok((0..8)
            .map(|k| crate::app::ModuleRow {
                id: format!("m{k}"),
                name: format!("Module {k}"),
                note: "v1.0 · author".into(),
                about: "does a thing".into(),
                enabled: true,
                removing: false,
                pending: false,
                editable: true,
            })
            .collect()));
        let t = app.theme();
        let frame = app.frame(&f, &i);
        assert!(frame.canvas.h > t.m.h * 3, "root content can exceed three sheet heights; the page must grow past that");
        let footer = frame
            .hits
            .iter()
            .filter(|hit| hit.action == Action::Open(Screen::Lsp))
            .map(|hit| hit.rect.y + hit.rect.h)
            .fold(0.0, f32::max);
        assert!(footer > 0.0, "the LSPosed row moved into the root manager");
        assert!(footer <= frame.canvas.h as f32, "the LSPosed row is inside the page and can be scrolled to");
    }

}
