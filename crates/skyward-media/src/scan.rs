//! The internal-storage media library AERA's scene walks: the same roots,
//! suffixes, depth, limit and order.

use std::fs;
use std::path::{Path, PathBuf};

pub const SCAN_ROOTS: [&str; 5] = ["/sdcard/Music", "/sdcard/Movies", "/sdcard/Download", "/sdcard/DCIM", "/sdcard/AERA"];
pub const MAX_FILES: usize = 400;
pub const MAX_DEPTH: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaFile {
    pub path: String,
    pub name: String,
    pub video: bool,
}

fn supported(name: &str) -> Option<bool> {
    let dot = name.rfind('.')?;
    let suffix = name[dot..].to_ascii_lowercase();
    let video = matches!(suffix.as_str(), ".mp4" | ".mkv" | ".webm" | ".mov");
    (video || matches!(suffix.as_str(), ".mp3" | ".flac" | ".wav" | ".m4a" | ".aac" | ".ogg" | ".opus")).then_some(video)
}

fn walk(directory: &Path, depth: usize, output: &mut Vec<MediaFile>) {
    if depth > MAX_DEPTH || output.len() >= MAX_FILES {
        return;
    }
    let Ok(entries) = fs::read_dir(directory) else { return };
    for entry in entries.flatten() {
        if output.len() >= MAX_FILES {
            break;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.is_empty() || name.starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(metadata) = fs::symlink_metadata(&path) else { continue };
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.is_dir() {
            walk(&path, depth + 1, output);
        } else if metadata.is_file()
            && let Some(video) = supported(&name)
        {
            output.push(MediaFile {
                path: path.to_string_lossy().into_owned(),
                name: name.into_owned(),
                video,
            });
        }
    }
}

/// Scan `roots`, deepest file first, for the audio and video files AERA
/// Media lists. Missing roots are skipped; symlinks and hidden names are
/// not followed.
pub fn scan_in(roots: &[PathBuf]) -> Vec<MediaFile> {
    let mut files = Vec::new();
    for root in roots {
        walk(root, 0, &mut files);
        if files.len() >= MAX_FILES {
            break;
        }
    }
    files.sort_by(|a, b| b.path.cmp(&a.path));
    files.truncate(MAX_FILES);
    files
}

/// Scan the phone's internal storage, as the AERA Media scene does.
pub fn scan_media() -> Vec<MediaFile> {
    scan_in(&SCAN_ROOTS.iter().map(PathBuf::from).collect::<Vec<_>>())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch(path: &Path) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, b"x").unwrap();
    }

    #[test]
    fn suffixes_are_case_insensitive_and_limit_to_audio_and_video() {
        for (name, video) in [
            ("a.MP3", false),
            ("a.flac", false),
            ("a.wav", false),
            ("a.m4a", false),
            ("a.aac", false),
            ("a.ogg", false),
            ("a.opus", false),
            ("a.mp4", true),
            ("a.MKV", true),
            ("a.webm", true),
            ("a.mov", true),
        ] {
            assert_eq!(supported(name), Some(video), "{name}");
        }
        assert_eq!(supported("a.txt"), None);
        assert_eq!(supported("a"), None);
        assert_eq!(supported("a.jpg"), None);
    }

    #[test]
    fn scan_skips_hidden_symlinks_and_sorts_descending() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Music");
        touch(&root.join("b.mp3"));
        touch(&root.join("a.flac"));
        touch(&root.join(".hidden.mp3"));
        touch(&root.join("sub/c.mp4"));
        touch(&root.join("sub/notes.txt"));
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("b.mp3"), root.join("link.mp3")).unwrap();
        let files = scan_in(&[root]);
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        assert!(paths[0].ends_with("/sub/c.mp4"), "{paths:?}");
        assert_eq!(paths.len(), 3);
        assert!(paths.iter().all(|p| !p.contains(".hidden") && !p.ends_with("link.mp3")));
        assert_eq!(files.iter().find(|f| f.path.ends_with("c.mp4")).unwrap().video, true);
    }

    #[test]
    fn scan_stops_at_400_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Music");
        fs::create_dir_all(&root).unwrap();
        for i in 0..450 {
            fs::write(root.join(format!("{i:03}.mp3")), b"x").unwrap();
        }
        assert_eq!(scan_in(&[root]).len(), MAX_FILES);
    }
}
