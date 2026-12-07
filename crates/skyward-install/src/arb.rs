//! Anti-rollback, the counter the phone's bootloader will not let go back.
//!
//! On OPPO and OnePlus phones the value is not in vbmeta's `rollback_index`,
//! which a recovery can read, but in the `xbl_config` partition: an ELF64
//! image whose hash table segment holds, after its common and QTI tables, the
//! OEM metadata — a major and minor version and then the ARB. A package whose
//! `xbl_config` carries a higher value than the phone's writes firmware the
//! bootloader then refuses to start, and there is no way back: the phone must
//! not be given it. A package's ARB below the phone's is what every update to
//! the same firmware carries, and is allowed.
//!
//! The format is the one `arbextract` reads.

use crate::Refusal;
use anyhow::{bail, Context, Result};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// The partition the value is kept in.
const PARTITION: &str = "xbl_config";
/// How long the payload's own header is.
const PAYLOAD_HEADER: u64 = 24;

/// The ARB a partition image carries, if it says.
pub fn of_image(image: &[u8]) -> Result<Option<u32>> {
    if image.len() < 64 || image.get(..4) != Some(b"\x7fELF") || image[4] != 2 || image[5] != 1 {
        return Ok(None);
    }
    let phoff = le64(image, 0x20)? as usize;
    let phentsize = le16(image, 0x36)? as usize;
    let phnum = le16(image, 0x38)? as usize;
    if phentsize < 56 || phoff + phnum * phentsize > image.len() {
        return Ok(None);
    }
    // The hash table is the last program header that names one and is not
    // empty.
    for index in (0..phnum).rev() {
        let at = phoff + index * phentsize;
        if le32(image, at)? != 0 {
            continue;
        }
        let offset = le64(image, at + 8)? as usize;
        let size = le64(image, at + 32)? as usize;
        if size == 0 || offset.checked_add(size).is_none_or(|end| end > image.len()) {
            continue;
        }
        if let Some(arb) = in_hash_table(&image[offset..offset + size])? {
            return Ok(Some(arb));
        }
    }
    Ok(None)
}

/// The ARB in a hash table segment: its header, then the common, QTI and OEM
/// tables it names.
fn in_hash_table(segment: &[u8]) -> Result<Option<u32>> {
    let end = segment.len().saturating_sub(36).min(0x1000);
    let mut at = 0;
    while at < end {
        let version = le32(segment, at)?;
        let common = le32(segment, at + 4)? as usize;
        let qti = le32(segment, at + 8)? as usize;
        let oem = le32(segment, at + 12)? as usize;
        let hashes = le32(segment, at + 16)? as usize;
        if (1..=10).contains(&version)
            && common <= 0x1000
            && oem <= 0x4000
            && hashes <= 0x4000
            && at + 36 + common + qti + oem <= segment.len()
        {
            // The first three words of the OEM metadata: major, minor, ARB.
            let metadata = at + 36 + common + qti;
            if metadata + 12 > segment.len() {
                return Ok(None);
            }
            return Ok(Some(le32(segment, metadata + 8)?));
        }
        at += 4;
    }
    Ok(None)
}

/// The ARB the phone carries, and none where it keeps no `xbl_config` this
/// code reads.
pub fn of_phone() -> Result<Option<u32>> {
    let by_name = Path::new(skyward_block::BY_NAME);
    for name in [PARTITION, "xbl_config_a", "xbl_config_b"] {
        let path = by_name.join(name);
        let Ok(bytes) = std::fs::read(&path) else { continue };
        if let Some(arb) = of_image(&bytes).with_context(|| format!("read the ARB in {}", path.display()))? {
            return Ok(Some(arb));
        }
    }
    Ok(None)
}

/// The ARB the `xbl_config` a package brings carries, and none where it
/// brings none this code reads.
pub fn of_package(path: &Path) -> Result<Option<u32>> {
    let mut zip = zip::ZipArchive::new(File::open(path).with_context(|| format!("open {}", path.display()))?)
        .with_context(|| format!("read {} as a zip", path.display()))?;
    let start = match zip.by_name("payload.bin") {
        Ok(payload) => payload.data_start().context("payload.bin has no data offset")?,
        Err(_) => return Ok(None),
    };
    let mut file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let (manifest, blobs) = payload_manifest(&mut file, start)?;
    let Some(partition) = partition(&manifest, PARTITION)? else { return Ok(None) };
    let mut image = vec![0u8; partition.size as usize];
    for op in &partition.ops {
        if op.kind == 6 {
            continue;
        }
        file.seek(SeekFrom::Start(blobs + op.offset)).context("seek in the package")?;
        let mut blob = vec![0u8; op.length as usize];
        file.read_exact(&mut blob).context("read an operation's data")?;
        let raw = match op.kind {
            0 => blob,
            8 => {
                let mut out = Vec::new();
                liblzma::read::XzDecoder::new(&blob[..]).read_to_end(&mut out).context("unpack an operation of the xbl_config partition")?;
                out
            }
            kind => bail!("the xbl_config partition is written with operation type {kind}, which this recovery does not unpack"),
        };
        let mut at = 0;
        for (block, count) in &op.blocks {
            let start = *block as usize * 4096;
            let size = *count as usize * 4096;
            let (Some(target), Some(source)) = (image.get_mut(start..start + size), raw.get(at..at + size)) else {
                bail!("the xbl_config partition's data does not fill its blocks")
            };
            target.copy_from_slice(source);
            at += size;
        }
    }
    of_image(&image).with_context(|| format!("read the ARB in the {PARTITION} partition of {}", path.display()))
}

/// Refuse a package that would raise the phone's ARB, which cannot be undone.
pub fn check(path: &Path) -> std::result::Result<(), Refusal> {
    let package = match of_package(path) {
        Ok(Some(arb)) => arb,
        Ok(None) => return Ok(()),
        Err(e) => {
            let _ = skyward_sys::kmsg(&format!("arb: the package's anti-rollback could not be read: {e:#}"));
            return Err(Refusal::ArbUnreadable { package: None });
        }
    };
    match of_phone() {
        Ok(Some(device)) if package > device => Err(Refusal::Arb { package, device }),
        Ok(Some(device)) => {
            let _ = skyward_sys::kmsg(&format!("arb: the package is {package} and this phone is {device}"));
            Ok(())
        }
        Ok(None) => Err(Refusal::ArbUnreadable { package: Some(package) }),
        Err(e) => {
            let _ = skyward_sys::kmsg(&format!("arb: this phone's anti-rollback could not be read: {e:#}"));
            Err(Refusal::ArbUnreadable { package: Some(package) })
        }
    }
}

struct Operation {
    kind: u64,
    offset: u64,
    length: u64,
    blocks: Vec<(u64, u64)>,
}

struct Partition {
    size: u64,
    ops: Vec<Operation>,
}

/// The payload's manifest, and where its blobs start in `file`.
fn payload_manifest(file: &mut File, payload: u64) -> Result<(Vec<u8>, u64)> {
    let mut header = [0u8; PAYLOAD_HEADER as usize];
    file.seek(SeekFrom::Start(payload)).context("seek to the payload")?;
    file.read_exact(&mut header).context("read the payload's header")?;
    if &header[..4] != b"CrAU" {
        bail!("no payload where the zip says");
    }
    let version = be64(&header, 4)?;
    let manifest_size = be64(&header, 12)?;
    let signature = if version >= 2 { be32(&header, 20)? as u64 } else { 0 };
    let mut manifest = vec![0u8; manifest_size as usize];
    file.read_exact(&mut manifest).context("read the payload's manifest")?;
    Ok((manifest, payload + PAYLOAD_HEADER + manifest_size + signature))
}

enum Value<'a> {
    Number(u64),
    Bytes(&'a [u8]),
}

fn fields(data: &[u8]) -> Result<Vec<(u64, Value<'_>)>> {
    let mut at = 0;
    let mut out = Vec::new();
    while at < data.len() {
        let key = varint(data, &mut at)?;
        let field = key >> 3;
        let value = match key & 7 {
            0 => Value::Number(varint(data, &mut at)?),
            1 => {
                let end = at + 8;
                let bytes = data.get(at..end).context("a protobuf field runs past its message")?;
                at = end;
                Value::Bytes(bytes)
            }
            2 => {
                let size = varint(data, &mut at)? as usize;
                let bytes = data.get(at..at + size).context("a protobuf field runs past its message")?;
                at += size;
                Value::Bytes(bytes)
            }
            5 => {
                let end = at + 4;
                let bytes = data.get(at..end).context("a protobuf field runs past its message")?;
                at = end;
                Value::Bytes(bytes)
            }
            wire => bail!("a protobuf field of wire type {wire}"),
        };
        out.push((field, value));
    }
    Ok(out)
}

fn varint(data: &[u8], at: &mut usize) -> Result<u64> {
    let mut value = 0u64;
    let mut shift = 0;
    loop {
        let byte = *data.get(*at).context("a protobuf varint runs past its message")?;
        *at += 1;
        value |= u64::from(byte & 0x7F) << shift;
        shift += 7;
        if byte & 0x80 == 0 {
            return Ok(value);
        }
        if shift >= 64 {
            bail!("a protobuf varint is too long");
        }
    }
}

fn numbered(fields: &[(u64, Value<'_>)], number: u64) -> Option<u64> {
    fields.iter().find(|(field, _)| *field == number).and_then(|(_, value)| match value {
        Value::Number(n) => Some(*n),
        Value::Bytes(_) => None,
    })
}

fn bytes<'a>(fields: &'a [(u64, Value<'a>)], number: u64) -> Option<&'a [u8]> {
    fields.iter().find(|(field, _)| *field == number).and_then(|(_, value)| match value {
        Value::Bytes(b) => Some(*b),
        Value::Number(_) => None,
    })
}

fn partition(manifest: &[u8], name: &str) -> Result<Option<Partition>> {
    for (field, value) in fields(manifest)? {
        if field != 13 {
            continue;
        }
        let Value::Bytes(part) = value else { continue };
        let held = fields(part)?;
        if bytes(&held, 1) != Some(name.as_bytes()) {
            continue;
        }
        let info = bytes(&held, 7).context("a partition without its size")?;
        let info = fields(info)?;
        let size = numbered(&info, 1).context("a partition without a size")?;
        let mut ops = Vec::new();
        for (field, value) in &held {
            if *field != 8 {
                continue;
            }
            let Value::Bytes(one) = value else { continue };
            let op = fields(one)?;
            let mut blocks = Vec::new();
            let mut start = 0;
            if let Some(Value::Bytes(extents)) = op.iter().find(|(field, _)| *field == 6).map(|(_, value)| value) {
                for (sub_field, value) in fields(extents)? {
                    match (sub_field, value) {
                        (1, Value::Number(n)) => start = n,
                        (2, Value::Number(n)) => blocks.push((start, n)),
                        _ => {}
                    }
                }
            }
            ops.push(Operation {
                kind: numbered(&op, 1).unwrap_or(0),
                offset: numbered(&op, 2).unwrap_or(0),
                length: numbered(&op, 3).unwrap_or(0),
                blocks,
            });
        }
        return Ok(Some(Partition { size, ops }));
    }
    Ok(None)
}

fn le16(data: &[u8], at: usize) -> Result<u16> {
    let bytes = data.get(at..at + 2).context("a header field runs past the image")?;
    Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn le32(data: &[u8], at: usize) -> Result<u32> {
    let bytes = data.get(at..at + 4).context("a header field runs past the image")?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn le64(data: &[u8], at: usize) -> Result<u64> {
    let bytes = data.get(at..at + 8).context("a header field runs past the image")?;
    Ok(u64::from_le_bytes(bytes.try_into().expect("eight bytes")))
}

fn be32(data: &[u8], at: usize) -> Result<u32> {
    let bytes = data.get(at..at + 4).context("the payload's header runs past its bytes")?;
    Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn be64(data: &[u8], at: usize) -> Result<u64> {
    let bytes = data.get(at..at + 8).context("the payload's header runs past its bytes")?;
    Ok(u64::from_be_bytes(bytes.try_into().expect("eight bytes")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An ELF64 with one PT_NULL segment holding a hash table whose OEM
    /// metadata says `arb`.
    fn image(arb: u32) -> Vec<u8> {
        let segment_offset = 120usize;
        let mut segment = vec![0u8; 36 + 8 + 12];
        segment[0..4].copy_from_slice(&1u32.to_le_bytes()); // version
        segment[4..8].copy_from_slice(&8u32.to_le_bytes()); // common table
        segment[8..12].copy_from_slice(&0u32.to_le_bytes()); // QTI table
        segment[12..16].copy_from_slice(&12u32.to_le_bytes()); // OEM metadata
        segment[16..20].copy_from_slice(&0u32.to_le_bytes()); // hash table
        segment[44..48].copy_from_slice(&1u32.to_le_bytes()); // major
        segment[48..52].copy_from_slice(&0u32.to_le_bytes()); // minor
        segment[52..56].copy_from_slice(&arb.to_le_bytes());
        let mut out = vec![0u8; segment_offset];
        out[..4].copy_from_slice(b"\x7fELF");
        out[4] = 2; // 64-bit
        out[5] = 1; // little-endian
        out[0x20..0x28].copy_from_slice(&64u64.to_le_bytes()); // program headers
        out[0x36..0x38].copy_from_slice(&56u16.to_le_bytes());
        out[0x38..0x3a].copy_from_slice(&1u16.to_le_bytes());
        let ph = 64;
        out[ph..ph + 4].copy_from_slice(&0u32.to_le_bytes()); // PT_NULL
        out[ph + 8..ph + 16].copy_from_slice(&(segment_offset as u64).to_le_bytes());
        out[ph + 32..ph + 40].copy_from_slice(&(segment.len() as u64).to_le_bytes());
        out.extend_from_slice(&segment);
        out
    }

    #[test]
    fn the_arb_is_read_from_the_oem_metadata() {
        assert_eq!(of_image(&image(0)).unwrap(), Some(0));
        assert_eq!(of_image(&image(1)).unwrap(), Some(1));
        assert_eq!(of_image(&image(7)).unwrap(), Some(7));
    }

    #[test]
    fn something_that_is_not_xbl_config_says_nothing() {
        assert_eq!(of_image(b"not an elf at all, not even close").unwrap(), None);
        assert_eq!(of_image(&[0u8; 200]).unwrap(), None);
    }
}
