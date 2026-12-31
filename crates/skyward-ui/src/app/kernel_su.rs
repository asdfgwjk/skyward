//! KernelSU's page: what the phone runs, which KMI its module was built for,
//! and writing the chosen one into boot or init_boot.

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
    /// Both slots, with what each boot image holds.
    pub slots: Vec<SlotRow>,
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
    /// Why the latest release could not be fetched, when the built-in
    /// payloads were used instead.
    pub fallback: Option<String>,
}

impl KernelSuStage {
    pub fn done(self) -> bool {
        matches!(self, KernelSuStage::Checking)
    }
}

impl App {
    /// What the phone and KernelSU's payloads say, read as the page opens.
    pub fn set_kernel_su(&mut self, status: Result<KernelSuStatus, String>) {
        if let Ok(s) = &status {
            if self.state.kernel_su_kmi.is_none() {
                self.state.kernel_su_kmi = s.default;
            }
            if let Some(provider) = s.provider.as_deref() {
                self.state.root_provider = match provider {
                    "SukiSU Ultra" => 2,
                    "FinaSU" => 1,
                    _ => 1,
                };
            }
        }
        self.state.kernel_su = Some(status);
        self.refresh();
    }

    /// Choose the KMI to write, by its place in the list.
    pub fn set_kernel_su_kmi(&mut self, at: usize) {
        if self.state.kernel_su.as_ref().is_some_and(|s| s.as_ref().is_ok_and(|s| at < s.kmis.len())) {
            self.state.kernel_su_kmi = Some(at);
            self.refresh();
        }
    }

    /// Writing KernelSU has begun.
    pub fn kernel_su_started(&mut self) {
        self.state.kernel_su_job = Some(KernelSuJob { stage: KernelSuStage::Preparing, outcome: None, fetched: None, fallback: None });
        self.refresh();
    }

    /// How far writing KernelSU has come.
    pub fn kernel_su_progress(&mut self, stage: KernelSuStage) {
        let job = self.state.kernel_su_job.get_or_insert(KernelSuJob { stage, outcome: None, fetched: None, fallback: None });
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
        let said = format!("{} {version}", self.state.lang.pick(texts::kernel_su::DOWNLOADED));
        self.report(&said, now);
        self.refresh();
    }

    /// The latest release could not be fetched; the built-in payloads are
    /// used, and both the page and the toast say why.
    pub fn kernel_su_fallback(&mut self, why: String, now: u64) {
        if let Some(job) = &mut self.state.kernel_su_job {
            job.fallback = Some(why.clone());
        }
        let said = format!("{} {why}", self.state.lang.pick(texts::kernel_su::FALLBACK));
        self.report(&said, now);
        self.refresh();
    }

    /// Writing KernelSU ended, and the page says how.
    pub fn kernel_su_ended(&mut self, end: KernelSuEnd, now: u64) {
        let job = self.state.kernel_su_job.get_or_insert(KernelSuJob { stage: KernelSuStage::Checking, outcome: None, fetched: None, fallback: None });
        job.outcome = Some(end);
        self.wake(now);
        self.refresh();
    }

    /// A root image was not written, and the toast says why.
    pub fn root_failed(&mut self, why: &str, now: u64) {
        let said = format!("{} {why}", self.state.lang.pick(texts::kernel_su::FAILED));
        self.report(&said, now);
    }

    /// The phone cannot leave while KernelSU is being written.
    pub fn report_kernel_su_busy(&mut self, now: u64) {
        let said = self.state.lang.pick(texts::kernel_su::BUSY);
        self.report(said, now);
    }

    /// The phone cannot leave while Magisk is being written.
    pub fn report_magisk_busy(&mut self, now: u64) {
        let said = self.state.lang.pick(texts::magisk::BUSY);
        self.report(said, now);
    }

    /// The phone cannot leave while an update's snapshots are merging.
    pub fn report_merging(&mut self, now: u64) {
        let said = self.state.lang.pick(texts::update::MERGING);
        self.report(said, now);
    }

    /// The KMI the page would write.
    pub fn kernel_su_kmi(&self) -> Option<&KmiRow> {
        let status = self.state.kernel_su.as_ref()?.as_ref().ok()?;
        let at = self.state.kernel_su_kmi.or(status.default)?;
        status.kmis.get(at)
    }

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
    use crate::app::{Confirm, Data, Effect};

    fn status() -> KernelSuStatus {
        KernelSuStatus {
            installed: false,
            built_in: false,
            has_backup: false,
            boot: Some(BootKind::Stock),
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
            slots: Vec::new(),
        }
    }

    #[test]
    fn the_root_page_offers_manager_install_or_removal_as_the_manager_stands() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Root, W, H, PPD);
        let mut st = status();
        st.manager = Some("/sdcard/Download/Skyward/FinaSU.apk".into());
        st.provider = Some("FinaSU".into());
        app.set_kernel_su(Ok(st));
        app.state.data = Data::Open;
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::RootManagerRemove), "an installed manager offers removal");
        assert!(!frame.hits.iter().any(|hit| hit.action == Action::RootManagerInstall), "an installed manager is not offered for install again");

        let mut st = status();
        st.manager = Some("/sdcard/Download/Skyward/FinaSU.apk".into());
        app.set_kernel_su(Ok(st));
        let frame = app.frame(&f, &i);
        assert!(frame.hits.iter().any(|hit| hit.action == Action::RootManagerInstall), "a saved APK is offered while no manager is installed");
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
    }

    #[test]
    fn the_root_manager_patches_the_provider_and_slot_chosen_after_a_second_tap() {
        let mut app = App::new(Screen::Root, W, H, PPD);
        let mut st = status();
        st.provider = Some("FinaSU".into());
        st.unlocked = true;
        st.slots = vec![
            SlotRow { slot: "A".into(), target: "init_boot".into(), boot: Some(BootKind::Stock) },
            SlotRow { slot: "B".into(), target: "init_boot".into(), boot: Some(BootKind::Stock) },
        ];
        app.set_kernel_su(Ok(st));
        app.state.data = Data::Open;
        assert_eq!(app.state.root_provider, 1, "the installed manager chooses its provider");
        app.act(Action::PickRootProvider(2), 0);
        app.act(Action::PickRootSlot(1), 0);
        assert_eq!((app.state.root_provider, app.state.root_slot), (2, Some(skyward_vab::Slot::B)));
        assert!(app.act(Action::RootPatch, 0).is_empty(), "the first tap only arms the patch");
        assert!(app.state.root_patch_armed);
        let fx = app.act(Action::RootPatch, 0);
        assert_eq!(
            fx,
            vec![Effect::InstallKernelSuLatestOn {
                kmi: "android17-6.18".into(),
                module: None,
                channel: 2,
                slot: Some(skyward_vab::Slot::B),
            }]
        );
        assert!(!app.state.root_patch_armed && app.state.kernel_su_job.is_some());
    }

    #[test]
    fn the_page_opens_on_the_kernel_s_default_and_takes_another_kmi() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::KernelSu, W, H, PPD);
        app.set_kernel_su(Ok(status()));
        assert_eq!(app.kernel_su_kmi().unwrap().id, "android17-6.18");
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::KernelSuKmi)), vec![Effect::ReadKernelSu]);
        assert_eq!(app.screen(), Screen::KernelSuKmi);
        assert!(tap(&mut app, &f, &i, Action::KernelSuKmi(0)).is_empty());
        assert_eq!(app.screen(), Screen::KernelSu);
        assert_eq!(app.kernel_su_kmi().unwrap().id, "android13-5.10");
    }

    #[test]
    fn writing_the_chosen_kmi_asks_for_it_and_locks_the_page_until_it_ends() {
        let mut app = App::new(Screen::KernelSu, W, H, PPD);
        app.set_kernel_su(Ok(status()));
        app.state.data = Data::Open;
        let fx = app.confirmed(Confirm::KernelSu, 0);
        assert_eq!(fx, vec![Effect::InstallKernelSu { kmi: "android17-6.18".into(), module: None }]);
        assert!(app.state.kernel_su_job.is_some());
        assert!(app.confirmed(Confirm::KernelSu, 0).is_empty(), "the write is not started twice");
    }

    #[test]
    fn a_chosen_local_module_goes_with_the_kmi() {
        let mut app = App::new(Screen::KernelSu, W, H, PPD);
        app.set_kernel_su(Ok(status()));
        app.state.data = Data::Open;
        app.state.kernel_su_ko = Some("/sdcard/Download/kernelsu.ko".into());
        assert_eq!(
            app.confirmed(Confirm::KernelSu, 0),
            vec![Effect::InstallKernelSu {
                kmi: "android17-6.18".into(),
                module: Some("/sdcard/Download/kernelsu.ko".into()),
            }]
        );
    }

    #[test]
    fn a_ko_is_chosen_from_a_place_and_the_built_in_one_can_be_chosen_back() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::KernelSuModule, W, H, PPD);
        app.state.data = Data::Open;
        assert_eq!(
            tap(&mut app, &f, &i, Action::Open(Screen::ChooseKo(Place::Storage))),
            vec![Effect::ReadKoPlace(Place::Storage, String::new())]
        );
        app.set_ko_place(Place::Storage, String::new(), Ok(vec![entry("kernelsu.ko", FileKind::File)]), LISTED);
        let mut c = crate::Canvas::new(W, H);
        app.compose(&mut c, &f, &i, "12:00", 0);
        assert!(tap(&mut app, &f, &i, Action::ChooseKoEntry(0)).is_empty());
        assert_eq!(app.screen(), Screen::KernelSuModule);
        assert_eq!(app.state.kernel_su_ko.as_deref(), Some("kernelsu.ko"));
        assert!(tap(&mut app, &f, &i, Action::KernelSuModuleBuiltIn).is_empty());
        assert_eq!(app.state.kernel_su_ko, None);
    }

    #[test]
    fn a_kernel_that_carries_kernel_su_is_not_written_again() {
        let mut app = App::new(Screen::KernelSu, W, H, PPD);
        let mut status = status();
        status.built_in = true;
        status.installed = true;
        app.set_kernel_su(Ok(status));
        app.state.data = Data::Open;
        assert!(app.confirmed(Confirm::KernelSu, 0).is_empty());
        assert!(app.state.kernel_su_job.is_none());
    }

    #[test]
    fn a_locked_bootloader_is_refused_before_anything_is_written() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::KernelSu, W, H, PPD);
        let mut status = status();
        status.unlocked = false;
        app.set_kernel_su(Ok(status));
        app.state.data = Data::Open;
        assert!(tap(&mut app, &f, &i, Action::Confirm(Confirm::KernelSu)).is_empty());
        assert!(app.state.kernel_su_job.is_none());
    }

    #[test]
    fn writing_reports_its_stages_and_end_without_losing_them() {
        let mut app = App::new(Screen::KernelSu, W, H, PPD);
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
    fn the_root_sheet_has_room_for_all_its_modules_and_footer() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, 1272, 2800, 3.0);
        tap(&mut app, &f, &i, Action::Open(Screen::Root));
        let mut st = status();
        st.built_in = true;
        st.has_backup = true;
        st.boot = Some(BootKind::KernelSu);
        st.provider = Some("FinaSU".into());
        st.manager = Some("/sdcard/x.apk".into());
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
        assert!(!frame.hits.iter().any(|hit| matches!(hit.action, Action::AutoRoot(_))), "the auto-patch section is gone");
        assert!(!frame.hits.iter().any(|hit| hit.action == Action::Open(Screen::KernelSu) || hit.action == Action::Open(Screen::Magisk)), "the more-root-settings section is gone");
    }

}
