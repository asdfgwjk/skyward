//! The tasks that go on in their own pages: whether one is under way, which
//! page shows it, and how far it has come. The tasks page leads to each of
//! them, so work begun on one page can be watched — or left — from the rest
//! of the recovery.

use super::*;

/// A task under way, as the tasks page lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Task {
    /// Installing a package, an image or a second system.
    Install,
    /// Making a backup.
    Backup,
    /// Putting a backup back.
    Restore,
    /// Work on whole partitions: unsharing, repairing, remaking them.
    Partition,
    /// The file manager's copy, move or delete.
    Files,
    /// Giving the data partition's files their SELinux labels.
    Relabel,
    /// Downloading and writing a new Skyward.
    Skyward,
}

impl Task {
    /// The page the task shows on.
    pub fn screen(self) -> Screen {
        match self {
            Task::Install => Screen::Installing,
            Task::Backup | Task::Restore => Screen::BackupJob,
            Task::Partition => Screen::PartWork,
            Task::Files => Screen::FileJob,
            Task::Relabel => Screen::Relabel,
            Task::Skyward => Screen::SkywardUpdate,
        }
    }

    /// What the task is called, in the three languages the port writes its
    /// own pages in.
    pub fn title(self, l: Lang) -> &'static str {
        match self {
            Task::Install => l.among("安装", "安裝", "Installing"),
            Task::Backup => l.among("备份", "備份", "Backing up"),
            Task::Restore => l.among("恢复", "還原", "Restoring"),
            Task::Partition => l.among("分区操作", "分割區操作", "Partition work"),
            Task::Files => l.among("文件操作", "檔案操作", "File work"),
            Task::Relabel => l.among("重新标记", "重新標記", "Relabelling"),
            Task::Skyward => l.among("Skyward 更新", "Skyward 更新", "Skyward update"),
        }
    }

    /// How far the task has come, done out of all, where it can be told.
    pub fn share(self, s: &State) -> Option<f32> {
        match self {
            Task::Install => install_share(&s.install),
            Task::Backup | Task::Restore => s.backup_job.as_ref().and_then(backup_share),
            Task::Partition => s.part_work.as_ref().map(partition_share),
            Task::Files => s.job.as_ref().and_then(files_share),
            Task::Relabel => s.relabel.as_ref().map(relabel_share),
            Task::Skyward => s.skyward_job.as_ref().and_then(skyward_share),
        }
    }
}

/// How far a package going in has come, where its stage says.
fn install_share(install: &Install) -> Option<f32> {
    let stage = match install {
        Install::Checking { stage, .. }
        | Install::Updating { stage, .. }
        | Install::Flashing { stage, .. }
        | Install::Scripting { stage, .. }
        | Install::Systeming { stage, .. } => stage.as_ref()?,
        _ => return None,
    };
    Some(match stage {
        Stage::Writing { done, total }
        | Stage::Flashing { done, total }
        | Stage::Signature { done, total }
        | Stage::Reflashing { done, total }
        | Stage::Allocating { done, total }
        | Stage::Root { done, total } => share(*done, *total),
        Stage::Script { thousandths } => f32::from(*thousandths) / 1000.0,
        Stage::Verifying { index, count, .. } => {
            if *count == 0 {
                0.0
            } else {
                *index as f32 / *count as f32
            }
        }
        Stage::Finishing | Stage::Resizing | Stage::Storing => 1.0,
    })
}

/// A backup's or a restore's share of its parts, in the pass it is on.
fn backup_share(job: &BackupJob) -> Option<f32> {
    let at = job.at?;
    let total: u64 = job.plan.iter().map(|(_, n)| n).sum();
    if total == 0 {
        return Some(0.0);
    }
    let before: u64 = job.plan[..at.item.min(job.plan.len())].iter().map(|(_, n)| n).sum();
    let passed = before as f32 + share(at.done, at.of) * job.plan[at.item].1 as f32;
    let pass = if job.checks { 2.0 } else { 1.0 };
    Some((passed / (pass * total as f32)).clamp(0.0, 1.0))
}

/// How many of the partitions under work are done.
fn partition_share(work: &PartWork) -> f32 {
    if work.items.is_empty() {
        return 0.0;
    }
    let done = work.items.iter().filter(|(_, state)| !matches!(state, ItemState::Waiting | ItemState::Working)).count();
    done as f32 / work.items.len() as f32
}

/// A file job's share of the bytes it covers.
fn files_share(job: &FileJob) -> Option<f32> {
    let ((done, of), _) = job.progress?;
    Some(share(done, of))
}

/// A relabel's share of the entries looked at.
fn relabel_share(job: &RelabelJob) -> f32 {
    if job.total == 0 {
        0.0
    } else {
        (job.checked as f32 / job.total as f32).clamp(0.0, 1.0)
    }
}

/// A Skyward update's share: the download, then the write.
fn skyward_share(job: &SkywardJob) -> Option<f32> {
    match job.stage? {
        SkywardStage::Download(_) => None,
        SkywardStage::Write { done, total } => Some(share(done, total)),
    }
}

/// `done` of `of`, as a share, clamped.
fn share(done: u64, of: u64) -> f32 {
    if of == 0 { 0.0 } else { (done as f32 / of as f32).clamp(0.0, 1.0) }
}

/// The tasks under way now, in the order the tasks page lists them.
pub fn running_tasks(s: &State) -> Vec<Task> {
    let mut tasks = Vec::new();
    if install_running(&s.install) {
        tasks.push(Task::Install);
    }
    if let Some(job) = &s.backup_job
        && job.outcome.is_none()
    {
        tasks.push(if job.restore { Task::Restore } else { Task::Backup });
    }
    if s.part_work.as_ref().is_some_and(|w| w.outcome.is_none()) {
        tasks.push(Task::Partition);
    }
    if s.job.as_ref().is_some_and(|j| j.outcome.is_none()) {
        tasks.push(Task::Files);
    }
    if s.relabel.as_ref().is_some_and(|j| j.outcome.is_none()) {
        tasks.push(Task::Relabel);
    }
    if s.skyward_job.as_ref().is_some_and(|j| j.outcome.is_none()) {
        tasks.push(Task::Skyward);
    }
    tasks
}

impl App {
    /// The tasks under way now, in the order the tasks page lists them.
    pub fn tasks(&self) -> Vec<Task> {
        running_tasks(&self.state)
    }

    /// Whether a task is under way on a page that can be left while it runs.
    pub fn busy(&self) -> bool {
        !self.tasks().is_empty()
    }
}

/// Whether `install` is a package still going in: not one waiting for the
/// user, and not one that ended.
pub fn install_running(install: &Install) -> bool {
    matches!(
        install,
        Install::Starting
            | Install::Opening
            | Install::Locked(_)
            | Install::Waiting
            | Install::Checking { .. }
            | Install::Updating { .. }
            | Install::Flashing { .. }
            | Install::Scripting { .. }
            | Install::Systeming { .. }
            | Install::Wiping
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn nothing_under_way_says_so() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Advanced, W, H, PPD);
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::Tasks)), Vec::new());
        assert_eq!(app.screen(), Screen::Tasks);
        let fr = app.frame(&f, &i);
        assert!(fr.hits.is_empty(), "nothing to open");
        assert!(fr.rows.is_none(), "and no row of a task");
    }

    #[test]
    fn a_write_under_way_is_listed_and_its_page_opens_from_here() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.start_sideload();
        app.install(Event::Installing { version: None }, 0);
        app.install(Event::Progress(Stage::Writing { done: 1, total: 4 }), 0);
        // The page is left while the system is written, which goes on.
        assert_eq!(app.key(Key::Back, 1000), Vec::new());
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.busy());
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::Tasks)), Vec::new());
        assert_eq!(app.screen(), Screen::Tasks);
        assert_eq!(app.frame(&f, &i).hits.iter().filter(|h| matches!(h.action, Action::Open(Screen::Installing))).count(), 1);
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::Installing)), Vec::new());
        assert_eq!(app.screen(), Screen::Installing);
    }

    #[test]
    fn how_the_last_install_ended_waits_on_the_tasks_page() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Advanced, W, H, PPD);
        app.start_sideload();
        app.install(Event::Installing { version: None }, 0);
        app.install(Event::Finished(Outcome::Failed(skyward_install::Failure::Engine(9))), 0);
        assert_eq!(app.key(Key::Back, 1000), Vec::new(), "the end is left here, for the tasks page");
        assert_eq!(app.screen(), Screen::Advanced);
        assert!(!app.busy(), "nothing is under way");
        assert_eq!(tap_at(&mut app, &f, &i, Action::Open(Screen::Tasks), 2000), Vec::new());
        let fr = app.frame(&f, &i);
        assert!(fr.hits.iter().any(|h| h.action == Action::Open(Screen::Installing)), "the end leads back to its page");
    }

    #[test]
    fn a_task_that_ends_after_its_page_was_left_is_put_down_when_that_page_is_left() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.start_sideload();
        app.install(Event::Installing { version: None }, 0);
        app.key(Key::Back, 1000);
        assert!(app.busy());
        app.install(Event::Finished(Outcome::Installed { slot: crate::app::Slot::B, wipe: false }), 0);
        assert!(!app.busy(), "the end is not work under way");
        app.push(Screen::Tasks);
        assert_eq!(tap_at(&mut app, &f, &i, Action::Open(Screen::Installing), 2000), Vec::new());
        assert_eq!(app.screen(), Screen::Installing);
        assert_eq!(app.key(Key::Back, 1000), Vec::new(), "the tasks page, under the install's");
        assert_eq!(app.screen(), Screen::Tasks);
        app.key(Key::Back, 2000);
        assert_eq!(app.screen(), Screen::Home);
    }
}
