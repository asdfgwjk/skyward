//! Wire protocol shared with the AERA Media worker.

use anyhow::{ensure, Result};

pub const MAGIC: u32 = 0x414d_5031;
pub const LANDSCAPE_WIDTH: u32 = 1280;
pub const LANDSCAPE_HEIGHT: u32 = 720;
pub const MAX_DIMENSION: u32 = 1280;
pub const MAX_PIXELS: u32 = LANDSCAPE_WIDTH * LANDSCAPE_HEIGHT;
pub const FRAME_BYTES: usize = (MAX_PIXELS * 4) as usize;
pub const FRAME_SLOTS: usize = 2;
pub const SHARED_BYTES: usize = FRAME_BYTES * FRAME_SLOTS;
pub const TEXT_CAP: usize = 512;

#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Open = 1,
    Play = 2,
    Pause = 3,
    SeekRelative = 4,
    Close = 5,
    Ack = 6,
    Thumbnail = 7,
    Frame = 32,
    ThumbnailFrame = 33,
    Status = 34,
    Error = 35,
    Ended = 36,
}

impl Kind {
    pub fn from_u32(v: u32) -> Option<Self> {
        Some(match v {
            1 => Self::Open,
            2 => Self::Play,
            3 => Self::Pause,
            4 => Self::SeekRelative,
            5 => Self::Close,
            6 => Self::Ack,
            7 => Self::Thumbnail,
            32 => Self::Frame,
            33 => Self::ThumbnailFrame,
            34 => Self::Status,
            35 => Self::Error,
            36 => Self::Ended,
            _ => return None,
        })
    }

    pub fn is_host(self) -> bool {
        matches!(self, Self::Open | Self::Play | Self::Pause | Self::SeekRelative | Self::Close | Self::Ack | Self::Thumbnail)
    }

    pub fn is_worker(self) -> bool {
        matches!(self, Self::Frame | Self::ThumbnailFrame | Self::Status | Self::Error | Self::Ended)
    }
}

/// Fixed-size control packet, 552 bytes, shared byte-for-byte with AERA's
/// `media_worker.cpp`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Message {
    pub magic: u32,
    pub kind: u32,
    pub sequence: u32,
    pub x: i32,
    pub y: i32,
    pub value: u32,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub text: [u8; TEXT_CAP],
}

const _: () = assert!(std::mem::size_of::<Message>() == 552);

impl Message {
    pub fn new(kind: Kind) -> Self {
        Self {
            magic: MAGIC,
            kind: kind as u32,
            sequence: 0,
            x: 0,
            y: 0,
            value: 0,
            position_ms: 0,
            duration_ms: 0,
            text: [0; TEXT_CAP],
        }
    }

    pub fn with_text(kind: Kind, text: &str) -> Result<Self> {
        let bytes = text.as_bytes();
        ensure!(bytes.len() < TEXT_CAP, "media message text exceeds {} bytes", TEXT_CAP - 1);
        let mut msg = Self::new(kind);
        msg.text[..bytes.len()].copy_from_slice(bytes);
        Ok(msg)
    }

    pub fn kind(&self) -> Option<Kind> {
        (self.magic == MAGIC).then(|| Kind::from_u32(self.kind)).flatten()
    }

    pub fn text_str(&self) -> &str {
        let len = self.text.iter().position(|&b| b == 0).unwrap_or(self.text.len());
        std::str::from_utf8(&self.text[..len]).unwrap_or_default()
    }

    pub fn as_bytes(&self) -> &[u8] {
        // SAFETY: `Message` is a `repr(C)` struct of integers and bytes with no padding.
        unsafe { std::slice::from_raw_parts((self as *const Self).cast::<u8>(), std::mem::size_of::<Self>()) }
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != std::mem::size_of::<Self>() {
            return None;
        }
        let mut msg = Self::new(Kind::Status);
        // SAFETY: `bytes.len() == size_of::<Self>()` and all bit patterns are valid for `Message`.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), (&mut msg as *mut Self).cast::<u8>(), std::mem::size_of::<Self>());
        }
        Some(msg)
    }

    pub fn is_valid(&self, from_worker: bool) -> bool {
        if self.magic != MAGIC || !self.text.contains(&0) {
            return false;
        }
        let Some(kind) = Kind::from_u32(self.kind) else {
            return false;
        };
        if from_worker {
            kind.is_worker() && match kind {
                Kind::Frame | Kind::ThumbnailFrame => frame_bytes(self.x, self.y) == Some(self.value),
                _ => true,
            }
        } else {
            kind.is_host()
        }
    }
}

pub fn frame_slot(sequence: u32) -> usize {
    sequence as usize % FRAME_SLOTS
}

/// The byte count of a valid frame, when its geometry fits a shared slot.
pub fn frame_bytes(width: i32, height: i32) -> Option<u32> {
    let (w, h) = (width as u32, height as u32);
    let bytes = w.checked_mul(h)?.checked_mul(4)?;
    (width > 0 && height > 0 && w <= MAX_DIMENSION && h <= MAX_DIMENSION && bytes <= MAX_PIXELS * 4).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_is_552_bytes_and_round_trips() {
        let mut msg = Message::with_text(Kind::Open, "/sdcard/Music/a.mp3").unwrap();
        msg.sequence = 7;
        assert_eq!(std::mem::size_of::<Message>(), 552);
        let back = Message::from_bytes(msg.as_bytes()).unwrap();
        assert_eq!(back.kind(), Some(Kind::Open));
        assert_eq!(back.sequence, 7);
        assert_eq!(back.text_str(), "/sdcard/Music/a.mp3");
    }

    #[test]
    fn direction_and_frame_geometry_are_checked() {
        assert!(Message::new(Kind::Open).is_valid(false));
        assert!(!Message::new(Kind::Open).is_valid(true));
        assert!(Message::new(Kind::Status).is_valid(true));
        let mut frame = Message::new(Kind::Frame);
        frame.x = 360;
        frame.y = 220;
        frame.value = 360 * 220 * 4;
        assert!(frame.is_valid(true));
        frame.value -= 4;
        assert!(!frame.is_valid(true));
        assert_eq!(frame_bytes(1281, 1), None);
        assert_eq!(frame_bytes(1280, 720), Some(MAX_PIXELS * 4));
        assert_eq!(frame_slot(3), 1);
    }
}
