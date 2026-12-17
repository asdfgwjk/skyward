//! What a module's own APK calls itself: the label its manifest gives the
//! application, which is what the phone shows in place of a package name.
//!
//! An APK holds its manifest and its resources in Android's own binary
//! forms, a chunked XML whose strings sit in a pool and a table of the
//! strings its resource ids name, so both are read here in as much as a
//! label takes: the start of the `application` element, and the one string
//! the label names. An APK that is gone, or holds what this cannot make
//! sense of, has no label rather than an error, since a module with its
//! package name alone is still worth listing.

use std::io::Read;
use std::path::Path;

/// The two files of an APK a label is in.
const MANIFEST: &str = "AndroidManifest.xml";
const RESOURCES: &str = "resources.arsc";

/// The namespace the manifest's own attributes, `android:label` among them,
/// are in.
const ANDROID: &str = "http://schemas.android.com/apk/res/android";

/// The resource id `android:label` is given, which a manifest names it by
/// where its pooled name is not read.
const LABEL: u32 = 0x0101_0001;

/// The chunks of the two files, by the number each begins with.
const XML: u16 = 0x0003;
const POOL: u16 = 0x0001;
const IDS: u16 = 0x0180;
const ELEMENT: u16 = 0x0102;
const TABLE: u16 = 0x0002;
const PACKAGE: u16 = 0x0200;
const TYPE: u16 = 0x0201;

/// The kinds of value a label is given as.
const STRING: u8 = 0x03;
const REFERENCE: u8 = 0x01;

/// The longest a label is taken to be: a name, rather than whatever a string
/// read from the wrong place runs on into.
const MAX_LABEL: usize = 64;

/// The label the APK at `path` gives its application, where it gives one
/// that can be read: the manifest's own string, or the resource it names,
/// resolved through the APK's table of them.
pub fn label(path: &Path) -> Option<String> {
    let mut apk = zip::ZipArchive::new(std::fs::File::open(path).ok()?).ok()?;
    let mut manifest = Vec::new();
    apk.by_name(MANIFEST)
        .ok()?
        .read_to_end(&mut manifest)
        .ok()?;
    let label = match given(&manifest)? {
        Given::Text(text) => Some(text),
        Given::Resource(id) => {
            let mut table = Vec::new();
            apk.by_name(RESOURCES).ok()?.read_to_end(&mut table).ok()?;
            resource(&table, id)
        }
    };
    // Words of none, or words no name is made of, are no name to show in
    // place of the package's.
    label.filter(|label| plausible(label))
}

/// Whether `label` is a name the application could be shown under: some words,
/// none of them control characters, and not longer than a name.
fn plausible(label: &str) -> bool {
    !label.is_empty() && label.chars().count() <= MAX_LABEL && !label.chars().any(char::is_control)
}

/// What the manifest gives the application as a label: a string of its own,
/// or the id of a resource of the APK's.
enum Given {
    Text(String),
    Resource(u32),
}

/// The label the manifest at `manifest` puts on the `application` element.
fn given(manifest: &[u8]) -> Option<Given> {
    if u16_at(manifest, 0)? != XML {
        return None;
    }
    let mut pool = None;
    let mut ids: &[u8] = &[];
    let mut found = None;
    for (kind, chunk) in Chunks::of(manifest, u16_at(manifest, 2)? as usize) {
        match kind {
            POOL => pool = Pool::of(chunk),
            IDS => ids = chunk.get(u16_at(chunk, 2)? as usize..)?,
            ELEMENT if found.is_none() => {
                found = pool.as_ref().and_then(|pool| element(chunk, pool, ids))
            }
            _ => {}
        }
    }
    found
}

/// The label the start-element chunk `chunk` names, where it is the
/// application's and names one.
fn element(chunk: &[u8], pool: &Pool, ids: &[u8]) -> Option<Given> {
    // The node's own header, before the element's fields and its attributes.
    let header = u16_at(chunk, 2)? as usize;
    if pool.get(u32_at(chunk, header + 4)?)? != "application" {
        return None;
    }
    let start = header + u16_at(chunk, header + 8)? as usize;
    let width = u16_at(chunk, header + 10)? as usize;
    let count = u16_at(chunk, header + 12)? as usize;
    for k in 0..count {
        let at = start + k * width;
        if pool.get(u32_at(chunk, at)?).as_deref() != Some(ANDROID) {
            continue;
        }
        let name = u32_at(chunk, at + 4)?;
        let named = pool.get(name).is_some_and(|name| name == "label");
        if !named && u32_at(ids, 4 * name as usize) != Some(LABEL) {
            continue;
        }
        return value(chunk, at + 12, pool);
    }
    None
}

/// The value of the attribute whose typed value begins at `at`: the string
/// it names, or else the resource it names.
fn value(chunk: &[u8], at: usize, pool: &Pool) -> Option<Given> {
    let kind = *chunk.get(at + 3)?;
    let data = u32_at(chunk, at + 4)?;
    match kind {
        STRING => pool.get(data).map(Given::Text),
        REFERENCE => Some(Given::Resource(data)),
        _ => None,
    }
}

/// The string the table at `table` holds for the resource `id`.
fn resource(table: &[u8], id: u32) -> Option<String> {
    if u16_at(table, 0)? != TABLE {
        return None;
    }
    let mut strings = None;
    for (kind, chunk) in Chunks::of(table, u16_at(table, 2)? as usize) {
        match kind {
            POOL if strings.is_none() => strings = Pool::of(chunk),
            PACKAGE => {
                let Some(strings) = strings.as_ref() else {
                    continue;
                };
                if let Some(found) = package(chunk, strings, id) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

/// The string the package chunk `chunk` holds for `id`, where the id is one
/// of its own: the entry for it in the type it names, in the default
/// configuration where there is one, and otherwise in the first there is.
fn package(chunk: &[u8], strings: &Pool, id: u32) -> Option<String> {
    if u32_at(chunk, 8)? != id >> 24 {
        return None;
    }
    let header = u16_at(chunk, 2)? as usize;
    let type_id = ((id >> 16) & 0xff) as u8;
    let entry = (id & 0xffff) as usize;
    let mut first = None;
    for (kind, chunk) in Chunks::of(chunk, header) {
        if kind != TYPE {
            continue;
        }
        let Some(found) = entry_string(chunk, type_id, entry, strings) else {
            continue;
        };
        if unlocalised(chunk) {
            return Some(found);
        }
        first.get_or_insert(found);
    }
    first
}

/// The string the type chunk `chunk` holds for `entry`, where the chunk is
/// the one for `type_id` and holds a string there.
fn entry_string(chunk: &[u8], type_id: u8, entry: usize, strings: &Pool) -> Option<String> {
    if *chunk.get(8)? != type_id {
        return None;
    }
    // A sparse or a narrowed table writes its offsets another way, which
    // this does not read.
    if *chunk.get(9)? != 0 {
        return None;
    }
    let header = u16_at(chunk, 2)? as usize;
    if entry >= u32_at(chunk, 12)? as usize {
        return None;
    }
    let offset = u32_at(chunk, header + 4 * entry)?;
    if offset == u32::MAX {
        return None;
    }
    let at = (u32_at(chunk, 16)? as usize).checked_add(offset as usize)?;
    // A complex entry is a map, and a compact one keeps its value where
    // this does not look: neither is a string here.
    if u16_at(chunk, at + 2)? & !0x0002 != 0 {
        return None;
    }
    let at = at.checked_add(u16_at(chunk, at)? as usize)?;
    match *chunk.get(at + 3)? {
        STRING => strings.get(u32_at(chunk, at + 4)?),
        _ => None,
    }
}

/// Whether the type chunk `chunk` carries the configuration with no locale,
/// whose language and country are both blank.
fn unlocalised(chunk: &[u8]) -> bool {
    chunk
        .get(28..32)
        .is_some_and(|locale| locale.iter().all(|&b| b == 0))
}

/// A pool of strings, one read where it is asked for rather than all at
/// once: a table of resources holds thousands, and a label is one of them.
struct Pool<'a> {
    chunk: &'a [u8],
    /// Where the offsets of the strings begin, and their own bytes after.
    offsets: usize,
    from: usize,
    count: u32,
    utf8: bool,
}

impl<'a> Pool<'a> {
    /// The pool the chunk `chunk` holds, where it holds one this can walk.
    fn of(chunk: &'a [u8]) -> Option<Pool<'a>> {
        if u16_at(chunk, 0)? != POOL {
            return None;
        }
        let offsets = u16_at(chunk, 2)? as usize;
        let count = u32_at(chunk, 8)?;
        let utf8 = u32_at(chunk, 16)? & 0x100 != 0;
        let from = u32_at(chunk, 20)? as usize;
        let end = offsets.checked_add((count as usize).checked_mul(4)?)?;
        if end > from || from > chunk.len() {
            return None;
        }
        Some(Pool {
            chunk,
            offsets,
            from,
            count,
            utf8,
        })
    }

    /// The string at `index`, where the pool holds one there.
    fn get(&self, index: u32) -> Option<String> {
        if index >= self.count {
            return None;
        }
        let mut at = self
            .from
            .checked_add(u32_at(self.chunk, self.offsets + 4 * index as usize)? as usize)?;
        match self.utf8 {
            // A pool of UTF-8 counts its letters first and its bytes second.
            true => {
                length8(self.chunk, &mut at)?;
                let bytes = length8(self.chunk, &mut at)?;
                let text = self.chunk.get(at..at.checked_add(bytes)?)?;
                std::str::from_utf8(text).ok().map(str::to_string)
            }
            // A pool of UTF-16 counts units, and writes them as they are.
            false => {
                let count = length16(self.chunk, &mut at)?;
                let text = self.chunk.get(at..at.checked_add(2 * count)?)?;
                let units: Vec<u16> = text
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|u| u16::from_le_bytes([u[0], u[1]]))
                    .collect();
                String::from_utf16(&units).ok()
            }
        }
    }
}

/// The length a string of a pool of UTF-8 writes before its own bytes: one
/// byte, or two where the first says it takes two.
fn length8(b: &[u8], at: &mut usize) -> Option<usize> {
    let first = *b.get(*at)? as usize;
    *at += 1;
    if first & 0x80 == 0 {
        return Some(first);
    }
    let second = *b.get(*at)? as usize;
    *at += 1;
    Some(((first & 0x7f) << 8) | second)
}

/// The length a string of a pool of UTF-16 writes before its own units: one
/// word, or two where the first says it takes two.
fn length16(b: &[u8], at: &mut usize) -> Option<usize> {
    let first = u16_at(b, *at)?;
    *at += 2;
    if first & 0x8000 == 0 {
        return Some(first as usize);
    }
    let second = u16_at(b, *at)?;
    *at += 2;
    Some((((first & 0x7fff) as usize) << 16) | second as usize)
}

/// The chunks of one of the two files, taken one at a time: a chunk whose
/// size runs past the file ends them, since nothing after it can be placed.
struct Chunks<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Chunks<'a> {
    fn of(bytes: &'a [u8], at: usize) -> Chunks<'a> {
        Chunks { bytes, at }
    }
}

impl<'a> Iterator for Chunks<'a> {
    type Item = (u16, &'a [u8]);

    fn next(&mut self) -> Option<(u16, &'a [u8])> {
        let kind = u16_at(self.bytes, self.at)?;
        let size = u32_at(self.bytes, self.at + 4)? as usize;
        // A chunk shorter than the header it begins with is one no walk can
        // step over.
        if size < 8 {
            return None;
        }
        let end = self.at.checked_add(size)?;
        let chunk = self.bytes.get(self.at..end)?;
        self.at = end;
        Some((kind, chunk))
    }
}

/// Two bytes of `b` at `at`, little-endian, as the format writes them.
fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(
        b.get(at..at.checked_add(2)?)?.try_into().ok()?,
    ))
}

/// Four bytes of `b` at `at`, little-endian, as the format writes them.
fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        b.get(at..at.checked_add(4)?)?.try_into().ok()?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::path::PathBuf;

    /// A chunk of `kind` whose header runs to `header` bytes, holding `body`
    /// after the eight bytes every chunk begins with.
    fn chunk(kind: u16, header: u16, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(&header.to_le_bytes());
        out.extend_from_slice(&((8 + body.len()) as u32).to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    /// A length as a pool of UTF-8 writes it: one byte, or two where the
    /// first says it takes two.
    fn length8(n: usize) -> Vec<u8> {
        match n > 0x7f {
            true => [(((n >> 8) as u8) | 0x80), n as u8].to_vec(),
            false => vec![n as u8],
        }
    }

    /// A length as a pool of UTF-16 writes it: one word, or two where the
    /// first says it takes two.
    fn length16(n: usize) -> Vec<u8> {
        match n > 0x7fff {
            true => [
                (((n >> 16) as u16) | 0x8000).to_le_bytes(),
                (n as u16).to_le_bytes(),
            ]
            .concat(),
            false => (n as u16).to_le_bytes().to_vec(),
        }
    }

    /// A pool of `strings`, counted and written the way `utf8` says.
    fn pool(strings: &[&str], utf8: bool) -> Vec<u8> {
        let mut data: Vec<u8> = Vec::new();
        let mut offsets: Vec<u32> = Vec::new();
        for string in strings {
            offsets.push(data.len() as u32);
            match utf8 {
                true => {
                    data.extend_from_slice(&length8(string.chars().count()));
                    data.extend_from_slice(&length8(string.len()));
                    data.extend_from_slice(string.as_bytes());
                    data.push(0);
                }
                false => {
                    let units: Vec<u16> = string.encode_utf16().collect();
                    data.extend_from_slice(&length16(units.len()));
                    for unit in units {
                        data.extend_from_slice(&unit.to_le_bytes());
                    }
                    data.extend_from_slice(&0u16.to_le_bytes());
                }
            }
        }
        while data.len() % 4 != 0 {
            data.push(0);
        }
        let mut body = Vec::new();
        body.extend_from_slice(&(strings.len() as u32).to_le_bytes());
        body.extend_from_slice(&0u32.to_le_bytes());
        body.extend_from_slice(&(u32::from(utf8) << 8).to_le_bytes());
        body.extend_from_slice(&((28 + 4 * strings.len()) as u32).to_le_bytes());
        body.extend_from_slice(&0u32.to_le_bytes());
        for offset in offsets {
            body.extend_from_slice(&offset.to_le_bytes());
        }
        body.extend_from_slice(&data);
        chunk(POOL, 28, &body)
    }

    /// A manifest whose `application` element gives the attribute pooled as
    /// `name` the value of `kind` with `data`, in a pool of `utf8` or of
    /// UTF-16.
    fn manifest(utf8: bool, name: &str, text: &str, kind: u8, data: u32) -> Vec<u8> {
        // The attribute's name comes first, so the map of ids names it
        // there, and the label's own text is added last for the case that
        // needs one.
        let pool = pool(&[name, "application", ANDROID, text], utf8);
        let ids = chunk(IDS, 8, &LABEL.to_le_bytes());
        let mut body = Vec::new();
        body.extend_from_slice(&1u32.to_le_bytes());
        body.extend_from_slice(&u32::MAX.to_le_bytes());
        body.extend_from_slice(&u32::MAX.to_le_bytes());
        body.extend_from_slice(&1u32.to_le_bytes());
        body.extend_from_slice(&20u16.to_le_bytes());
        body.extend_from_slice(&20u16.to_le_bytes());
        body.extend_from_slice(&1u16.to_le_bytes());
        for _ in 0..3 {
            body.extend_from_slice(&0u16.to_le_bytes());
        }
        body.extend_from_slice(&2u32.to_le_bytes());
        body.extend_from_slice(&0u32.to_le_bytes());
        body.extend_from_slice(&u32::MAX.to_le_bytes());
        body.extend_from_slice(&8u16.to_le_bytes());
        body.push(0);
        body.push(kind);
        body.extend_from_slice(&data.to_le_bytes());
        let element = chunk(ELEMENT, 16, &body);
        document(&[pool, ids, element])
    }

    /// The file the chunks are, under the chunk that holds them all.
    fn document(chunks: &[Vec<u8>]) -> Vec<u8> {
        chunk(XML, 8, &chunks.concat())
    }

    /// A table of one package, whose first string resource holds `text`.
    fn table(text: &str) -> Vec<u8> {
        let values = pool(&[text], true);
        let types = pool(&["string"], true);
        let keys = pool(&["label"], true);
        let mut config = vec![0u8; 64];
        config[..4].copy_from_slice(&64u32.to_le_bytes());
        let mut entry = Vec::new();
        entry.extend_from_slice(&8u16.to_le_bytes());
        entry.extend_from_slice(&0u16.to_le_bytes());
        entry.extend_from_slice(&0u32.to_le_bytes());
        entry.extend_from_slice(&8u16.to_le_bytes());
        entry.push(0);
        entry.push(STRING);
        entry.extend_from_slice(&0u32.to_le_bytes());
        let mut typed = Vec::new();
        typed.push(1);
        typed.push(0);
        typed.extend_from_slice(&0u16.to_le_bytes());
        typed.extend_from_slice(&1u32.to_le_bytes());
        typed.extend_from_slice(&88u32.to_le_bytes());
        typed.extend_from_slice(&config);
        typed.extend_from_slice(&0u32.to_le_bytes());
        typed.extend_from_slice(&entry);
        let typed = chunk(TYPE, 84, &typed);
        let mut body = Vec::new();
        body.extend_from_slice(&0x7fu32.to_le_bytes());
        let mut name = vec![0u8; 256];
        for (at, unit) in "com.example".encode_utf16().enumerate() {
            name[2 * at..2 * at + 2].copy_from_slice(&unit.to_le_bytes());
        }
        body.extend_from_slice(&name);
        body.extend_from_slice(&288u32.to_le_bytes());
        body.extend_from_slice(&1u32.to_le_bytes());
        body.extend_from_slice(&((288 + types.len()) as u32).to_le_bytes());
        body.extend_from_slice(&1u32.to_le_bytes());
        body.extend_from_slice(&0u32.to_le_bytes());
        body.extend_from_slice(&types);
        body.extend_from_slice(&keys);
        body.extend_from_slice(&typed);
        let package = chunk(PACKAGE, 288, &body);
        let mut body = Vec::new();
        body.extend_from_slice(&1u32.to_le_bytes());
        body.extend_from_slice(&values);
        body.extend_from_slice(&package);
        chunk(TABLE, 12, &body)
    }

    /// The APK `files` make, in a folder of its own, held for the test's
    /// copy of it.
    fn apk(files: &[(&str, &[u8])]) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("base.apk");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
        for (name, bytes) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap();
        (dir, path)
    }

    #[test]
    fn a_label_given_as_a_string_is_the_modules_name() {
        let manifest = manifest(false, "label", "Sample Module", STRING, 3);
        let (_d, path) = apk(&[(MANIFEST, &manifest)]);
        assert_eq!(
            label(&path).as_deref(),
            Some("Sample Module"),
            "a string of the manifest's own"
        );
    }

    #[test]
    fn a_label_given_as_a_resource_is_read_through_the_table() {
        let manifest = manifest(true, "label", "", REFERENCE, 0x7f01_0000);
        let table = table("Resolved");
        let (_d, path) = apk(&[(MANIFEST, &manifest), (RESOURCES, &table)]);
        assert_eq!(
            label(&path).as_deref(),
            Some("Resolved"),
            "the string the table holds for that id"
        );
    }

    #[test]
    fn a_label_whose_name_the_pool_does_not_hold_is_read_by_its_id() {
        let manifest = manifest(true, "", "", REFERENCE, 0x7f01_0000);
        let table = table("Mapped");
        let (_d, path) = apk(&[(MANIFEST, &manifest), (RESOURCES, &table)]);
        assert_eq!(
            label(&path).as_deref(),
            Some("Mapped"),
            "the id the manifest's own map gives it"
        );
    }

    #[test]
    fn a_label_with_no_words_in_it_is_no_label() {
        let manifest = manifest(false, "label", "", STRING, 3);
        let (_d, path) = apk(&[(MANIFEST, &manifest)]);
        assert_eq!(
            label(&path),
            None,
            "nothing to show in place of the package"
        );
    }

    #[test]
    fn an_apk_that_is_gone_has_no_label() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(label(&dir.path().join("base.apk")), None);
    }

    #[test]
    fn a_label_of_wide_letters_is_read_through_its_bytes() {
        let text = "模块".repeat(MAX_LABEL / 2);
        let manifest = manifest(true, "label", "", REFERENCE, 0x7f01_0000);
        let table = table(&text);
        let (_d, path) = apk(&[(MANIFEST, &manifest), (RESOURCES, &table)]);
        assert_eq!(
            label(&path).as_deref(),
            Some(text.as_str()),
            "a string of more bytes than letters"
        );
    }

    #[test]
    fn an_implausible_label_is_no_label() {
        let control = manifest(false, "label", "Bad\u{7}Name", STRING, 3);
        let (_d, path) = apk(&[(MANIFEST, &control)]);
        assert_eq!(label(&path), None, "control characters are no name");
        let long = manifest(true, "label", &"A".repeat(MAX_LABEL + 1), STRING, 3);
        let (_d, path) = apk(&[(MANIFEST, &long)]);
        assert_eq!(label(&path), None, "more words than a name is long");
    }

    #[test]
    fn an_apk_whose_manifest_is_no_manifest_has_no_label() {
        let (_d, path) = apk(&[(MANIFEST, b"not a compiled manifest")]);
        assert_eq!(label(&path), None, "no label rather than an error");
    }
}
