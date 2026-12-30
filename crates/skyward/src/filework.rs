//! Copying, moving, deleting and relabeling on a thread of its own, telling
//! the screen how far it has come.

use crate::relabel;
use anyhow::{Context, Result};
use skyward_files::{Cancelled, Clash, Ownership, Progress, Relabeling};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::fd::RawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// The most often how far the work has come is told.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

pub enum Task {
    Copy { from: Vec<PathBuf>, into: PathBuf, clash: Clash, ownership: Ownership },
    Move { from: Vec<PathBuf>, into: PathBuf, clash: Clash, ownership: Ownership },
    Delete { paths: Vec<PathBuf> },
    /// Make a zip archive of these paths at `into`.
    Compress { paths: Vec<PathBuf>, into: PathBuf },
    /// Give the data partition's files the labels the rules in `rules`
    /// give them.
    Relabel { rules: Vec<PathBuf> },
}

#[derive(Clone)]
pub enum End {
    Done,
    /// Stopped as asked.
    Stopped,
    Failed(String),
}

#[derive(Clone)]
pub enum Event {
    Progress(Progress),
    Relabeling(Relabeling),
    Ended(End),
}

pub struct Worker {
    cancel: Arc<AtomicBool>,
    /// The screen lets it go once the work has ended.
    worker: skyward_sys::worker::Worker<Event>,
}

impl Worker {
    pub fn start(task: Task) -> Result<Worker> {
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let worker = skyward_sys::worker::Worker::start("files", move |tell| {
            let mut told = Instant::now() - PROGRESS_EVERY;
            let mut last = None;
            let mut report = |event: Event| {
                if told.elapsed() >= PROGRESS_EVERY {
                    told = Instant::now();
                    tell.tell(event.clone());
                }
                last = Some(event);
            };
            let mut progress = |p: Progress| report(Event::Progress(p));
            let ended = match task {
                Task::Copy { from, into, clash, ownership } => skyward_files::copy(&from, &into, clash, ownership, &stop, &mut progress),
                Task::Move { from, into, clash, ownership } => {
                    skyward_files::move_into(&from, &into, clash, ownership, &stop, &mut progress)
                }
                Task::Delete { paths } => skyward_files::delete(&paths, &stop, &mut progress),
                Task::Compress { paths, into } => compress(&paths, &into, &stop, &mut progress),
                Task::Relabel { rules } => relabel::run(&rules, &stop, &mut |r| report(Event::Relabeling(r))),
            };
            // Work that stops or fails shows how far it came in the end.
            if let Some(event) = last {
                tell.tell(event);
            }
            tell.tell(Event::Ended(match ended {
                Ok(()) => End::Done,
                Err(e) if e.is::<Cancelled>() => End::Stopped,
                Err(e) => End::Failed(format!("{e:#}")),
            }));
        })?;
        Ok(Worker { cancel, worker })
    }

    /// Readable while events wait.
    pub fn fd(&self) -> RawFd {
        self.worker.fd()
    }

    /// The events since the last call.
    pub fn events(&self) -> Vec<Event> {
        self.worker.events()
    }

    /// Ask the work to stop; it does between two chunks of a file.
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

/// The entries a compression will write, counted without writing: bytes,
/// entries, and the files to zip. Symbolic links and special files are
/// left out, as they are not ordinary entries of an archive.
fn archive_measure(paths: &[PathBuf], stop: &AtomicBool) -> Result<(u64, u64)> {
    fn walk(path: &Path, stop: &AtomicBool, bytes: &mut u64, entries: &mut u64) -> Result<()> {
        if stop.load(Ordering::Relaxed) {
            return Err(Cancelled.into());
        }
        let meta = fs::symlink_metadata(path).with_context(|| format!("look at {}", path.display()))?;
        if meta.file_type().is_dir() {
            *entries += 1;
            for entry in fs::read_dir(path).with_context(|| format!("read {}", path.display()))? {
                walk(&entry.with_context(|| format!("read {}", path.display()))?.path(), stop, bytes, entries)?;
            }
        } else if meta.file_type().is_file() {
            *bytes = bytes.saturating_add(meta.len());
            *entries += 1;
        }
        Ok(())
    }
    let (mut bytes, mut entries) = (0, 0);
    for path in paths {
        walk(path, stop, &mut bytes, &mut entries)?;
    }
    Ok((bytes, entries))
}

/// Write one path, and the files under it, into the archive under `name`.
#[allow(clippy::too_many_arguments)]
fn archive_add(
    zip: &mut ZipWriter<File>,
    path: &Path,
    name: &str,
    stop: &AtomicBool,
    totals: (u64, u64),
    done: &mut (u64, u64, u64),
    progress: &mut dyn FnMut(Progress),
) -> Result<()> {
    if stop.load(Ordering::Relaxed) {
        return Err(Cancelled.into());
    }
    let meta = fs::symlink_metadata(path).with_context(|| format!("look at {}", path.display()))?;
    if meta.file_type().is_dir() {
        let options = SimpleFileOptions::default().unix_permissions((meta.mode() & 0o777) | 0o040_000);
        zip.add_directory(format!("{name}/"), options).with_context(|| format!("archive {}", name))?;
        done.1 += 1;
        progress(Progress { bytes: done.0, total_bytes: totals.0, entries: done.1, total_entries: totals.1, finished: done.2 });
        for entry in fs::read_dir(path).with_context(|| format!("read {}", path.display()))? {
            let entry = entry.with_context(|| format!("read {}", path.display()))?;
            let child = entry.file_name().to_string_lossy().into_owned();
            archive_add(zip, &entry.path(), &format!("{name}/{child}"), stop, totals, done, progress)?;
        }
    } else if meta.file_type().is_file() {
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .large_file(meta.len() > u32::MAX as u64)
            .unix_permissions(meta.mode() & 0o777);
        zip.start_file(name, options).with_context(|| format!("archive {}", name))?;
        let mut from = File::open(path).with_context(|| format!("open {}", path.display()))?;
        let mut buf = [0u8; 64 * 1024];
        loop {
            if stop.load(Ordering::Relaxed) {
                return Err(Cancelled.into());
            }
            let read = from.read(&mut buf).with_context(|| format!("read {}", path.display()))?;
            if read == 0 {
                break;
            }
            zip.write_all(&buf[..read]).with_context(|| format!("write {}", name))?;
            done.0 += read as u64;
            progress(Progress { bytes: done.0, total_bytes: totals.0, entries: done.1, total_entries: totals.1, finished: done.2 });
        }
        done.1 += 1;
        done.2 += 1;
        progress(Progress { bytes: done.0, total_bytes: totals.0, entries: done.1, total_entries: totals.1, finished: done.2 });
    }
    Ok(())
}

/// Zip `paths` into `into`, removing a partial archive if it does not finish.
fn compress(paths: &[PathBuf], into: &Path, stop: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Result<()> {
    let totals = archive_measure(paths, stop)?;
    let made = (|| -> Result<()> {
        let file = OpenOptions::new().write(true).create_new(true).open(into).with_context(|| format!("make {}", into.display()))?;
        let mut zip = ZipWriter::new(file);
        let mut done = (0u64, 0u64, 0u64);
        for path in paths {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
            archive_add(&mut zip, path, &name, stop, totals, &mut done, progress)?;
        }
        zip.finish().with_context(|| format!("finish {}", into.display()))?;
        Ok(())
    })();
    if made.is_err() {
        let _ = fs::remove_file(into);
    }
    made
}
