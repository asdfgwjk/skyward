//! The vbmeta of the slot an update went to. update_engine writes the new
//! partitions as snapshots and leaves that slot's vbmeta as it was, whose
//! verification descriptors name the partitions it replaced: nothing can
//! verify against them until the update merges, so the slot would not start
//! at all. Its verification is turned off for that first start, the bytes it
//! held are kept, and they go back once libsnapshot says the merge is done.

use crate::image;
use anyhow::{Context, Result};
use skyward_block::{BY_NAME, mount};
use skyward_sys::kmsg;
use skyward_vab::{Slot, SnapshotState, snapshot_state};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Where a vbmeta image's header keeps its flags: the `flags` field of
/// `AvbVBMetaImageHeader`, after the magic, the versions, the sizes of the
/// two blocks that follow, the algorithm, their offsets and sizes, and the
/// rollback index with the location of its copy.
const FLAGS_AT: u64 = 120;

/// `AVB_VBMETA_IMAGE_FLAGS_VERIFICATION_DISABLED`: what the boot chain reads
/// to take a vbmeta's descriptors as advisory, rather than fail the slot on
/// them.
const VERIFICATION_DISABLED: u32 = 0x2;

/// Where the recovery keeps what it puts on /metadata, which it holds
/// read-only and opens only while it writes, as it keeps the settings.
const FOLDER: &str = "/metadata/skyward";

/// Turn verification off in `slot`'s vbmeta, the slot the update went to,
/// keeping the bytes it held at /metadata/skyward/vbmeta{slot}.orig first, so
/// that a slot the update's snapshots cannot verify still starts. The slot
/// the phone runs from is never the one to pass here.
pub fn disable_verification(slot: Slot) -> Result<()> {
    with_metadata_writable(|| disable_in(Path::new(BY_NAME), Path::new(FOLDER), slot))
}

/// Put back the bytes kept of each slot's vbmeta, taking the copy away, once
/// `skyward_vab::snapshot_state` says no update waits to be merged: until
/// then a slot holds the update's snapshots, which the descriptors those
/// bytes name cannot match. Gives how many slots got them back.
pub fn restore() -> Result<usize> {
    with_metadata(|| {
        let folder = Path::new(FOLDER);
        if ![Slot::A, Slot::B]
            .into_iter()
            .any(|slot| original(folder, slot).exists())
        {
            return Ok(0);
        }
        skyward_vab::metadata_writable(true)?;
        let done = restore_in(Path::new(BY_NAME), folder, snapshot_state()?);
        let back = skyward_vab::metadata_writable(false);
        done.and_then(|done| back.map(|()| done))
    })
}

/// [`disable_verification`] among the links in `by_name` and the folder
/// `folder`. The bytes it keeps are those the partition held before anything
/// was written to it, flushed to the flash before they are moved into place.
fn disable_in(by_name: &Path, folder: &Path, slot: Slot) -> Result<()> {
    let path = device(by_name, slot);
    let mut live = fs::read(&path).with_context(|| format!("read {}", path.display()))?;
    if disabled(&live)? {
        return Ok(());
    }
    writable(slot)?;
    keep_original(folder, slot, &live)?;
    disable(&mut live)?;
    let at = FLAGS_AT as usize;
    write_at(&path, FLAGS_AT, &live[at..at + 4])?;
    let _ = kmsg(&format!(
        "vbmeta{} has verification turned off until the update merges",
        slot.suffix()
    ));
    Ok(())
}

/// [`restore`] among the links in `by_name` and the folder `folder`, with
/// `state` what libsnapshot says of the update: none of the bytes go back
/// while any slot still holds its snapshots.
fn restore_in(by_name: &Path, folder: &Path, state: SnapshotState) -> Result<usize> {
    if state != SnapshotState::None {
        return Ok(0);
    }
    let mut back = 0;
    for slot in [Slot::A, Slot::B] {
        let path = original(folder, slot);
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
        };
        writable(slot)?;
        write_at(&device(by_name, slot), 0, &bytes)?;
        fs::remove_file(&path).with_context(|| format!("remove {}", path.display()))?;
        let _ = kmsg(&format!(
            "vbmeta{} is verified again, the update merged",
            slot.suffix()
        ));
        back += 1;
    }
    Ok(back)
}

/// Keep `live`, the bytes `slot`'s vbmeta holds, at [`original`]; one kept
/// already stays as it is, since it is the bytes before any patch and `live`
/// may hold the patch already. Gives whether they were kept now.
fn keep_original(folder: &Path, slot: Slot, live: &[u8]) -> Result<bool> {
    let path = original(folder, slot);
    match fs::symlink_metadata(&path) {
        Ok(_) => return Ok(false),
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("look at {}", path.display())),
    }
    fs::create_dir_all(folder).with_context(|| format!("make {}", folder.display()))?;
    let writing = folder.join(format!("vbmeta{}.orig.new", slot.suffix()));
    let mut file = File::create(&writing).with_context(|| format!("make {}", writing.display()))?;
    file.write_all(live)
        .with_context(|| format!("write {}", writing.display()))?;
    file.sync_all()
        .with_context(|| format!("write {}", writing.display()))?;
    fs::rename(&writing, &path)
        .with_context(|| format!("move {} over {}", writing.display(), path.display()))?;
    File::open(folder)
        .and_then(|folder| folder.sync_all())
        .with_context(|| format!("write {}", folder.display()))?;
    Ok(true)
}

/// The vbmeta partition of `slot` among the links in `dir`.
fn device(dir: &Path, slot: Slot) -> PathBuf {
    dir.join(format!("vbmeta{}", slot.suffix()))
}

/// Where the bytes `slot`'s vbmeta held before verification was turned off
/// in it are kept.
fn original(folder: &Path, slot: Slot) -> PathBuf {
    folder.join(format!("vbmeta{}.orig", slot.suffix()))
}

/// The flags an AVB vbmeta image's header holds.
fn flags(header: &[u8]) -> Result<u32> {
    Ok(u32::from_le_bytes(*field(header)?))
}

/// The four bytes of `header` that are its flags.
fn field(header: &[u8]) -> Result<&[u8; 4]> {
    let at = FLAGS_AT as usize;
    header
        .get(at..at + 4)
        .and_then(|field| field.try_into().ok())
        .with_context(|| {
            format!(
                "a vbmeta of {} bytes holds no flags at {FLAGS_AT}",
                header.len()
            )
        })
}

/// Whether the header says to verify nothing.
fn disabled(header: &[u8]) -> Result<bool> {
    Ok(flags(header)? & VERIFICATION_DISABLED != 0)
}

/// Set the flag that has the boot chain verify nothing, in `header`.
fn disable(header: &mut [u8]) -> Result<()> {
    let at = FLAGS_AT as usize;
    let flags = flags(header)? | VERIFICATION_DISABLED;
    header[at..at + 4].copy_from_slice(&flags.to_le_bytes());
    Ok(())
}

/// Make the slot's blocks writable: the bootloader leaves the one the phone
/// does not run from read-only, and a write to one of them fails before it
/// reaches the flash. Hosts run the tests on plain files, which are writable
/// as they are.
#[cfg(target_os = "android")]
fn writable(slot: Slot) -> Result<()> {
    crate::run::writable(slot).map(|_| ())
}

#[cfg(not(target_os = "android"))]
fn writable(_: Slot) -> Result<()> {
    Ok(())
}

/// Write `bytes` at `at` in the block device or file `path`, flush them, and
/// drop what was cached of it, so that what is read back is the flash.
fn write_at(path: &Path, at: u64, bytes: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .with_context(|| format!("open {}", path.display()))?;
    file.seek(SeekFrom::Start(at))
        .with_context(|| format!("seek to {at} in {}", path.display()))?;
    file.write_all(bytes)
        .with_context(|| format!("write {}", path.display()))?;
    file.sync_all()
        .with_context(|| format!("flush {}", path.display()))?;
    image::drop_cache(&file).with_context(|| format!("drop the cached pages of {}", path.display()))
}

/// Do `work` on /metadata, mounted read-only for the moment where it is not
/// mounted, and taken away again after.
fn with_metadata<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    let at = Path::new("/metadata");
    if mount::is_mount_point(at)? {
        return work();
    }
    mount::mount_ro(&Path::new(BY_NAME).join("metadata"), at)?;
    let done = work();
    mount::umount(at)?;
    done
}

/// [`with_metadata`] over `work`, which writes a file there.
fn with_metadata_writable<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    with_metadata(|| {
        skyward_vab::metadata_writable(true)?;
        let done = work();
        let back = skyward_vab::metadata_writable(false);
        done.and_then(|done| back.map(|()| done))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A vbmeta image of `size` bytes with `flags`, its header laid out as
    /// AVB lays it out.
    fn vbmeta(size: usize, flags: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; size];
        bytes[..4].copy_from_slice(b"AVB0");
        bytes[4..8].copy_from_slice(&1u32.to_le_bytes());
        let at = FLAGS_AT as usize;
        bytes[at..at + 4].copy_from_slice(&flags.to_le_bytes());
        bytes
    }

    /// A directory holding the links `names`, each a vbmeta image of `size`
    /// bytes with `flags`.
    fn partitions(names: &[&str], size: usize, flags: u32) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        for name in names {
            fs::write(dir.path().join(name), vbmeta(size, flags)).unwrap();
        }
        dir
    }

    #[test]
    fn the_flags_are_the_little_endian_word_at_120() {
        let mut bytes = vbmeta(4096, 0);
        assert_eq!(flags(&bytes).unwrap(), 0);
        bytes[119] = 0xff;
        assert_eq!(
            flags(&bytes).unwrap(),
            0,
            "the bytes before them are the rollback index's"
        );
        let at = FLAGS_AT as usize;
        bytes[at..at + 4].copy_from_slice(&0x0000_0200u32.to_le_bytes());
        assert_eq!(
            flags(&bytes).unwrap(),
            0x200,
            "little endian, not 0x0002_0000"
        );
        assert!(!disabled(&bytes).unwrap());

        let before = bytes.clone();
        disable(&mut bytes).unwrap();
        assert_eq!(
            &bytes[at..at + 4],
            [0x02, 0x02, 0x00, 0x00],
            "bit 1 of the flags, and nothing else"
        );
        assert_eq!(
            &bytes[..at],
            &before[..at],
            "the header before them is as it was"
        );
        assert_eq!(&bytes[at + 4..], &before[at + 4..], "and the rest with it");
        assert!(disabled(&bytes).unwrap());
        assert_eq!(flags(&bytes).unwrap(), 0x202);

        bytes[at + 1] = 0;
        disable(&mut bytes).unwrap();
        assert_eq!(flags(&bytes).unwrap(), VERIFICATION_DISABLED);
        assert!(disabled(&bytes).unwrap(), "it is set only once");

        assert!(
            flags(&vec![0u8; FLAGS_AT as usize + 3]).is_err(),
            "a header too short to hold them"
        );
        assert!(disable(&mut vec![0u8; FLAGS_AT as usize + 3]).is_err());
    }

    #[test]
    fn the_copy_kept_is_the_bytes_before_the_patch() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path();
        let before = vbmeta(4096, 0);
        let mut patched = before.clone();
        disable(&mut patched).unwrap();

        assert!(
            keep_original(folder, Slot::B, &before).unwrap(),
            "the first install keeps them"
        );
        assert!(
            !keep_original(folder, Slot::B, &patched).unwrap(),
            "a second one keeps nothing"
        );
        assert_eq!(fs::read(original(folder, Slot::B)).unwrap(), before);
        assert!(
            !original(folder, Slot::A).exists(),
            "the slot it did not write keeps nothing"
        );
    }

    #[test]
    fn patching_a_slot_turns_its_verification_off_and_keeps_what_it_held() {
        let dir = partitions(&["vbmeta_a", "vbmeta_b"], 4096, 0);
        let folder = dir.path().join("skyward");
        let before = fs::read(dir.path().join("vbmeta_b")).unwrap();

        disable_in(dir.path(), &folder, Slot::B).unwrap();
        let live = fs::read(dir.path().join("vbmeta_b")).unwrap();
        assert_eq!(flags(&live).unwrap(), VERIFICATION_DISABLED);
        assert_eq!(
            &live[124..],
            &before[124..],
            "nothing else of it is written over"
        );
        assert_eq!(fs::read(original(&folder, Slot::B)).unwrap(), before);

        disable_in(dir.path(), &folder, Slot::B).unwrap();
        assert_eq!(
            fs::read(original(&folder, Slot::B)).unwrap(),
            before,
            "still the bytes before the first patch"
        );
        assert_eq!(
            flags(&fs::read(dir.path().join("vbmeta_b")).unwrap()).unwrap(),
            VERIFICATION_DISABLED
        );
        assert_eq!(
            fs::read(dir.path().join("vbmeta_a")).unwrap(),
            vbmeta(4096, 0),
            "the slot the phone runs from is not touched"
        );
        assert!(!original(&folder, Slot::A).exists());
    }

    #[test]
    fn a_copy_goes_back_only_once_the_update_has_merged() {
        let dir = partitions(&["vbmeta_a", "vbmeta_b"], 4096, 0);
        let folder = dir.path().join("skyward");
        let before = fs::read(dir.path().join("vbmeta_b")).unwrap();
        disable_in(dir.path(), &folder, Slot::B).unwrap();
        let patched = fs::read(dir.path().join("vbmeta_b")).unwrap();

        for state in [
            SnapshotState::Snapshotted,
            SnapshotState::Merging,
            SnapshotState::MergeFailed,
            SnapshotState::Unknown,
        ] {
            assert_eq!(
                restore_in(dir.path(), &folder, state).unwrap(),
                0,
                "{state:?}"
            );
            assert_eq!(
                fs::read(dir.path().join("vbmeta_b")).unwrap(),
                patched,
                "{state:?}"
            );
            assert!(
                original(&folder, Slot::B).exists(),
                "{state:?} leaves the copy for later"
            );
        }

        assert_eq!(
            restore_in(dir.path(), &folder, SnapshotState::None).unwrap(),
            1
        );
        assert_eq!(
            fs::read(dir.path().join("vbmeta_b")).unwrap(),
            before,
            "the bytes it held before go back"
        );
        assert!(
            !original(&folder, Slot::B).exists(),
            "and the copy is taken away"
        );
        assert_eq!(
            fs::read(dir.path().join("vbmeta_a")).unwrap(),
            vbmeta(4096, 0),
            "the slot no copy was kept of is not touched"
        );
        assert_eq!(
            restore_in(dir.path(), &folder, SnapshotState::None).unwrap(),
            0,
            "nothing is left to put back"
        );
    }
}
