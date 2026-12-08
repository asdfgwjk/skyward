//! The partition management page: ways into flashing, filesystems and
//! mounts, the partitions themselves, and copying one out into an image.

use super::*;

/// One partition the partition page lists: its name, the size of its block
/// device, and the filesystem it holds where that is known without probing
/// it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartRow {
    pub name: String,
    pub size: u64,
    pub filesystem: Option<String>,
}

/// A partition being copied out, and how it ended.
#[derive(Clone, Debug, PartialEq)]
pub struct PartExport {
    pub name: String,
    pub path: String,
    pub done: u64,
    pub total: u64,
    /// Set once the copy is over: the bytes written, or why not, or that it
    /// was stopped.
    pub end: Option<Result<u64, String>>,
}

impl App {
    /// What the runtime found when the page opened: every partition, or why
    /// it could not list them.
    pub fn set_partitions(&mut self, rows: Result<Vec<PartRow>, String>) {
        self.state.partitions = Some(rows);
        self.refresh();
    }

    /// The row that asks which partition to copy out.
    pub(super) fn choose_partition(&mut self) {
        self.state.export_choosing = true;
        self.dirty = true;
    }

    /// Copy the partition at `at` out into the card's Skyward folder.
    pub(super) fn export_partition(&mut self, at: usize) -> Vec<Effect> {
        let Some(Ok(rows)) = &self.state.partitions else { return Vec::new() };
        let Some(row) = rows.get(at) else { return Vec::new() };
        let name = row.name.clone();
        if self.state.part_export.is_some() {
            return Vec::new();
        }
        let path = format!("/sdcard/Skyward/partitions/{name}.img");
        self.state.export_choosing = false;
        self.state.part_export = Some(PartExport { name: name.clone(), path, done: 0, total: row.size, end: None });
        self.open(Screen::PartExport);
        self.refresh();
        vec![Effect::ExportPartition(name)]
    }

    pub fn part_export_progress(&mut self, done: u64, total: u64) {
        if let Some(job) = &mut self.state.part_export {
            job.done = done;
            job.total = total;
            self.dirty = true;
        }
    }

    pub fn part_export_ended(&mut self, end: Result<u64, String>) {
        if let Some(job) = &mut self.state.part_export {
            job.end = Some(end);
            self.dirty = true;
        }
    }

    pub(super) fn close_export(&mut self) {
        self.state.part_export = None;
        self.state.export_choosing = false;
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    fn row(name: &str) -> PartRow {
        PartRow { name: name.into(), size: 4096, filesystem: Some("f2fs".into()) }
    }

    #[test]
    fn choosing_a_partition_copies_it_out_and_shows_how_far_it_has_come() {
        let mut app = App::new(Screen::Partitions, W, H, PPD);
        app.state.partitions = Some(Ok(vec![row("boot_a"), row("super")]));
        app.act(Action::ChooseExport, 0);
        assert!(app.state.export_choosing);
        assert_eq!(
            app.act(Action::ExportPartition(1), 0),
            vec![Effect::ExportPartition("super".into())],
            "the partition's name goes to the copy"
        );
        assert_eq!(app.screen(), Screen::PartExport);
        assert_eq!(app.state.part_export.as_ref().map(|j| j.path.as_str()), Some("/sdcard/Skyward/partitions/super.img"));
        app.part_export_progress(2048, 4096);
        assert_eq!(app.state.part_export.as_ref().unwrap().done, 2048);
        app.part_export_ended(Ok(4096));
        assert_eq!(app.state.part_export.as_ref().unwrap().end, Some(Ok(4096)));
    }
}
