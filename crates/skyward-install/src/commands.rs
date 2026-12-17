//! The commands install scripts written for other recoveries run that a
//! stock recovery does not carry: 7za, which takes a partition image out of
//! the zip the script came in, and zstd, which decompresses it on its way to
//! the partition; avbctl, which turns off verified boot's checks before a
//! script writes a system that would not pass them, and resetprop, which
//! reads the phone's properties and sets them; and unzip, as the stock
//! recovery's own but pouring out what `-p` takes as it reads it. The
//! ramdisk links each to the recovery service binary, which runs the one it
//! is started as. Unlike a copy of a command a script brings along, built
//! against libraries each phone's recovery carries in a version of its
//! own, these need none of them.

use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) mod avbctl;
mod resetprop;
mod sevenzip;
mod unzip;
mod zstandard;

/// How much is read and written at a time: a whole partition image may go
/// through a command.
const CHUNK: usize = 1 << 20;

/// The time the commands have spent reading and writing, in nanoseconds,
/// and the bytes that went through them: where a pipeline's minutes go is
/// the slow side of it.
static READ_NANOS: AtomicU64 = AtomicU64::new(0);
static WRITE_NANOS: AtomicU64 = AtomicU64::new(0);
static COPIED: AtomicU64 = AtomicU64::new(0);

/// What the commands have spent reading and writing so far, in seconds,
/// and how many bytes went through them.
pub fn spent() -> (f64, f64, u64) {
    (
        READ_NANOS.load(Ordering::Relaxed) as f64 / 1e9,
        WRITE_NANOS.load(Ordering::Relaxed) as f64 / 1e9,
        COPIED.load(Ordering::Relaxed),
    )
}

/// What a command reads and writes besides the files it names.
struct Io<'a> {
    input: &'a mut dyn Read,
    output: &'a mut dyn Write,
    errors: &'a mut dyn Write,
}

/// A command: its arguments, without its name, to the status it ends with.
type Command = fn(&[OsString], &mut Io) -> i32;

/// The command a program started as `name` is, if it is one of them.
fn command(name: &OsStr) -> Option<Command> {
    match name.to_str()? {
        "7za" => Some(sevenzip::run),
        "avbctl" => Some(avbctl::run),
        "resetprop" => Some(resetprop::run),
        "unzip" => Some(unzip::run),
        "zstd" => Some(zstandard::run),
        _ => None,
    }
}

/// Run the command this program was started as, `name`, with `args`, and
/// give the status it ends with; none when `name` is not one of them.
pub fn run(name: &OsStr, args: &[OsString]) -> Option<i32> {
    let command = command(name)?;
    // The pipe a command writes into is given all the room it may have: the
    // reader takes it in the blocks it was told to write in, and a block's
    // worth of the package can be there for it to take at once.
    let room = std::fs::read_to_string("/proc/sys/fs/pipe-max-size")
        .ok()
        .and_then(|size| size.trim().parse::<i32>().ok())
        .unwrap_or(1 << 20);
    unsafe {
        libc::fcntl(1, libc::F_SETPIPE_SZ, (1 << 20).min(room));
    }
    // As with the programs these stand in for, writing to a pipe whose
    // reader has gone ends the command.
    unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL) };
    let (stdin, stdout, stderr) = (io::stdin(), io::stdout(), io::stderr());
    let (mut input, mut output, mut errors) = (stdin.lock(), stdout.lock(), stderr.lock());
    // A block device as the output is written raw: the bytes go to the
    // device a whole megabyte at a time, the page cache out of the way, so
    // a partition's write is the device's own pace and not the writeback's.
    if let Some(mut direct) = Direct::open() {
        let mut io = Io { input: &mut input, output: &mut direct, errors: &mut errors };
        let code = command(args, &mut io);
        let _ = direct.flush();
        return Some(code);
    }
    Some(command(args, &mut Io { input: &mut input, output: &mut output, errors: &mut errors }))
}

/// Whether the command's output went straight to a block device, raw.
static DIRECT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Whether the command's output is written raw to a block device.
pub fn direct() -> bool {
    DIRECT.load(Ordering::Relaxed)
}

/// A block device a command writes into, held raw: whole megabytes go
/// straight to the device, and what is left at the end goes as it is.
struct Direct {
    file: std::fs::File,
    raw: Vec<u8>,
    base: usize,
    filled: usize,
}

impl Direct {
    /// A block device on stdout, held raw; none where stdout is not one, or
    /// where the device will not take raw writes.
    fn open() -> Option<Direct> {
        use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
        let path = std::fs::read_link("/proc/self/fd/1").ok()?;
        if !std::fs::metadata(&path).ok()?.file_type().is_block_device() {
            return None;
        }
        let file = std::fs::OpenOptions::new().write(true).custom_flags(libc::O_DIRECT).open(&path).ok()?;
        let raw = vec![0u8; CHUNK + 4096];
        let base = raw.as_ptr().align_offset(4096);
        if base + CHUNK > raw.len() {
            return None;
        }
        DIRECT.store(true, Ordering::Relaxed);
        Some(Direct { file, raw, base, filled: 0 })
    }
}

impl Write for Direct {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut taken = 0;
        while taken < buf.len() {
            let room = CHUNK - self.filled;
            let n = room.min(buf.len() - taken).min(self.raw.len() - self.base - self.filled);
            self.raw[self.base + self.filled..self.base + self.filled + n].copy_from_slice(&buf[taken..taken + n]);
            self.filled += n;
            taken += n;
            if self.filled == CHUNK {
                self.file.write_all(&self.raw[self.base..self.base + CHUNK])?;
                self.filled = 0;
            }
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.filled > 0 {
            let mut out = io::stdout().lock();
            out.write_all(&self.raw[self.base..self.base + self.filled])?;
            out.flush()?;
            self.filled = 0;
        }
        Ok(())
    }
}

impl Drop for Direct {
    fn drop(&mut self) {
        let _ = self.flush();
    }
}

/// Where copying stopped.
#[derive(Debug)]
pub(crate) enum Failed {
    Reading(io::Error),
    Writing(io::Error),
}

/// Copy what is left of `from` to `to`, giving how much there was.
fn copy(from: &mut dyn Read, to: &mut dyn Write) -> Result<u64, Failed> {
    let mut chunk = vec![0; CHUNK];
    let mut copied = 0;
    loop {
        let at = std::time::Instant::now();
        let read = match from.read(&mut chunk) {
            Ok(0) => return Ok(copied),
            Ok(read) => read,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                READ_NANOS.fetch_add(at.elapsed().as_nanos() as u64, Ordering::Relaxed);
                continue;
            }
            Err(e) => {
                READ_NANOS.fetch_add(at.elapsed().as_nanos() as u64, Ordering::Relaxed);
                return Err(Failed::Reading(e));
            }
        };
        READ_NANOS.fetch_add(at.elapsed().as_nanos() as u64, Ordering::Relaxed);
        let at = std::time::Instant::now();
        to.write_all(&chunk[..read]).map_err(Failed::Writing)?;
        WRITE_NANOS.fetch_add(at.elapsed().as_nanos() as u64, Ordering::Relaxed);
        COPIED.fetch_add(read as u64, Ordering::Relaxed);
        copied += read as u64;
    }
}

/// Copy what is left of `from` to `to`, giving how much there was, the next
/// block read while the one before goes out: a pipe whose reader takes each
/// block slowly leaves the writing waiting on it, and the block after would
/// have to wait for that reading too; the two going on at once take the time
/// of the slower side alone.
pub(crate) fn copy_piped<R: Read + Send>(from: &mut R, to: &mut dyn Write) -> Result<u64, Failed> {
    enum Said {
        Block(Vec<u8>, usize),
        Stopped(io::Error),
    }
    let (full, filled) = std::sync::mpsc::sync_channel::<Said>(3);
    let (back, emptied) = std::sync::mpsc::sync_channel::<Vec<u8>>(4);
    for _ in 0..4 {
        let _ = back.send(vec![0u8; CHUNK]);
    }
    std::thread::scope(|scope| {
        scope.spawn(move || loop {
            let mut buf = match emptied.recv() {
                Ok(buf) => buf,
                Err(_) => return,
            };
            let at = std::time::Instant::now();
            match from.read(&mut buf) {
                Ok(0) => return,
                Ok(read) => {
                    READ_NANOS.fetch_add(at.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    if full.send(Said::Block(buf, read)).is_err() {
                        return;
                    }
                }
                Err(e) => {
                    READ_NANOS.fetch_add(at.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    let _ = full.send(Said::Stopped(e));
                    return;
                }
            }
        });
        let result = (|| -> Result<u64, Failed> {
            let mut copied = 0u64;
            for said in filled {
                match said {
                    Said::Stopped(e) => return Err(Failed::Reading(e)),
                    Said::Block(buf, read) => {
                        let at = std::time::Instant::now();
                        to.write_all(&buf[..read]).map_err(Failed::Writing)?;
                        WRITE_NANOS.fetch_add(at.elapsed().as_nanos() as u64, Ordering::Relaxed);
                        COPIED.fetch_add(read as u64, Ordering::Relaxed);
                        copied += read as u64;
                        let _ = back.send(buf);
                    }
                }
            }
            Ok(copied)
        })();
        drop(back);
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn every_command_the_ramdisk_links_is_one_this_binary_runs() {
        for link in skyward_config::ramdisk::COMMANDS {
            let name = Path::new(link).file_name().expect("a link has a name");
            assert!(command(name).is_some(), "{link}");
        }
        assert!(command(OsStr::new("recovery")).is_none());
        assert!(command(OsStr::new("zipinfo")).is_none(), "the stock recovery's own answers to that name");
    }
}
