//! Copying a partition out into an image file, a chunk at a time, so the
//! page stays alive while a whole super partition goes by.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

/// How much is read and written at once.
const CHUNK: usize = 1 << 20;
/// How often progress is sent, in bytes.
const TELL: u64 = 1 << 20;

pub enum Event {
    Progress { done: u64, total: u64 },
    Done { bytes: u64 },
    Stopped,
    Failed(String),
}


/// The block device a partition's name reaches: its by-name link, the
/// mapper's, or the dm device whose own name it is. A logical partition has
/// no by-name link until the kernel's mapper names it.
fn device(name: &str) -> std::io::Result<PathBuf> {
    let suffix = skyward_sys::prop("ro.boot.slot_suffix").unwrap_or_default();
    let names = [name.to_string(), format!("{name}{suffix}")];
    for base in ["/dev/block/by-name", "/dev/block/mapper"] {
        for n in &names {
            let path = PathBuf::from(base).join(n);
            if path.exists() {
                return Ok(path);
            }
        }
    }
    for entry in fs::read_dir("/sys/block")? {
        let entry = entry?;
        let node = entry.file_name().to_string_lossy().into_owned();
        if !node.starts_with("dm-") {
            continue;
        }
        let named = entry.path().join("dm/name");
        let Ok(actual) = fs::read_to_string(&named) else { continue };
        let actual = actual.trim();
        if names.iter().any(|n| n == actual) {
            return Ok(PathBuf::from("/dev/block").join(&node));
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("no block device named {name} is here")))
}

pub struct Exporter {
    stop: Arc<AtomicBool>,
    events: Receiver<Event>,
}

impl Exporter {
    pub fn start(name: String, path: PathBuf) -> std::io::Result<Self> {
        let from = device(&name)?;
        let source = File::open(&from)?;
        let total = source.metadata()?.len();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut target = File::create(&path)?;
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, events) = mpsc::channel();
        let flag = stop.clone();
        std::thread::spawn(move || {
            let mut source = source;
            let mut buffer = vec![0u8; CHUNK];
            let mut done = 0u64;
            let mut told = 0u64;
            let _ = tx.send(Event::Progress { done: 0, total });
            loop {
                if flag.load(Ordering::Relaxed) {
                    let _ = fs::remove_file(&path);
                    let _ = tx.send(Event::Stopped);
                    return;
                }
                match source.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(n) => {
                        if let Err(e) = target.write_all(&buffer[..n]) {
                            let _ = tx.send(Event::Failed(format!("write {}: {e}", path.display())));
                            return;
                        }
                        done += n as u64;
                        if done - told >= TELL {
                            told = done;
                            if tx.send(Event::Progress { done, total }).is_err() {
                                return;
                            }
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Event::Failed(format!("read {}: {e}", from.display())));
                        return;
                    }
                }
            }
            if let Err(e) = target.sync_all() {
                let _ = tx.send(Event::Failed(format!("sync {}: {e}", path.display())));
                return;
            }
            let _ = tx.send(Event::Done { bytes: done });
        });
        Ok(Self { stop, events })
    }

    pub fn poll(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// One image the card's Skyward folder keeps, named for the partition it
/// came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImageCopy {
    pub partition: String,
    pub path: String,
    pub bytes: u64,
}

/// The images the recovery has written out, by partition.
pub fn images() -> Vec<ImageCopy> {
    let dir = "/data/media/0/Skyward/partitions";
    let mut out = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "img") {
                let partition = path.file_stem().map(|stem| stem.to_string_lossy().to_string()).unwrap_or_default();
                let bytes = entry.metadata().map(|meta| meta.len()).unwrap_or(0);
                out.push(ImageCopy { partition, path: path.display().to_string(), bytes });
            }
        }
    }
    out.sort_by(|a, b| a.partition.cmp(&b.partition));
    out
}

/// Writing an image back into the partition it names, a chunk at a time.
pub struct Restorer {
    stop: Arc<AtomicBool>,
    events: Receiver<Event>,
}

impl Restorer {
    pub fn start(image: PathBuf, name: String) -> std::io::Result<Self> {
        let device = device(&name)?;
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, events) = mpsc::channel();
        let flag = stop.clone();
        std::thread::Builder::new().name("restore".into()).spawn(move || {
            let result = write_image(&image, &device, &flag, &tx);
            if let Err(why) = result {
                let _ = tx.send(Event::Failed(why));
            }
        })?;
        Ok(Restorer { stop, events })
    }

    pub fn poll(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn write_image(image: &std::path::Path, device: &std::path::Path, stop: &AtomicBool, tell: &mpsc::Sender<Event>) -> Result<(), String> {
    let total = fs::metadata(image).map(|meta| meta.len()).map_err(|e| format!("{e:#}"))?;
    let mut src = File::open(image).map_err(|e| format!("{e:#}"))?;
    let mut dst = OpenOptions::new().write(true).open(device).map_err(|e| format!("{e:#}"))?;
    let mut buf = vec![0u8; CHUNK];
    let mut done = 0u64;
    loop {
        if stop.load(Ordering::Relaxed) {
            let _ = tell.send(Event::Stopped);
            return Ok(());
        }
        let n = src.read(&mut buf).map_err(|e| format!("{e:#}"))?;
        if n == 0 {
            break;
        }
        dst.write_all(&buf[..n]).map_err(|e| format!("{e:#}"))?;
        done += n as u64;
        if done % TELL < n as u64 {
            let _ = tell.send(Event::Progress { done, total });
        }
    }
    dst.sync_all().map_err(|e| format!("{e:#}"))?;
    let _ = tell.send(Event::Done { bytes: done });
    Ok(())
}
