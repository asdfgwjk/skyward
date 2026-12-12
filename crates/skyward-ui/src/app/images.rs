//! The images the card keeps of its partitions: writing one back, and
//! letting one go.

use super::*;

/// One image kept, named for the partition it came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageCopy {
    pub partition: String,
    pub path: String,
    pub bytes: u64,
}

impl App {
    pub fn set_images(&mut self, result: Result<Vec<ImageCopy>, String>) {
        self.state.image_copies = Some(result);
        self.refresh();
    }

    pub fn choose_image(&mut self, at: usize) {
        self.state.image_pick = Some(at);
        self.refresh();
    }

    pub fn image_restore_began(&mut self, partition: String, path: String, total: u64) {
        self.state.image_restore = Some(PartExport { name: partition, path, done: 0, total, end: None });
        self.open(Screen::ImageRestore);
        self.refresh();
    }

    pub fn image_restore_progress(&mut self, done: u64, total: u64) {
        if let Some(job) = &mut self.state.image_restore {
            job.done = done;
            job.total = total;
            self.dirty = true;
        }
    }

    pub fn image_restore_ended(&mut self, end: Result<u64, String>) {
        if let Some(job) = &mut self.state.image_restore {
            job.end = Some(end);
            self.dirty = true;
        }
    }

    pub fn image_deleted(&mut self, result: Result<(), String>, now: u64) {
        match result {
            Ok(()) => {
                self.state.image_pick = None;
                self.state.image_copies = None;
                self.say("镜像已删除", now);
            }
            Err(why) => self.say(&why, now),
        }
        self.refresh();
    }
}
