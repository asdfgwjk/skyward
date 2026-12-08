//! Copying a partition out into an image file, a chunk at a time, so the
//! page stays alive while a whole super partition goes by.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;

/// How much is read and written at once.
const CHUNK: usize = 1 << 20;
/// How often progress is sent, in bytes.
const TELL: u64 = 8 << 20;

pub enum Event {
    Progress { done: u64, total: u64 },
    Done { bytes: u64 },
    Stopped,
    Failed(String),
}

pub struct Exporter {
    stop: Arc<AtomicBool>,
    events: Receiver<Event>,
}

impl Exporter {
    pub fn start(name: String, path: PathBuf) -> std::io::Result<Self> {
        let from = PathBuf::from(skyward_block::BY_NAME).join(&name);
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
