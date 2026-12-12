//! Screen recording: what is being recorded, how it is recorded, and how
//! long it has run.

use super::*;

/// The recording's settings and how the take stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    pub on: bool,
    /// Whether the take under way is paused.
    pub paused: bool,
    pub elapsed: String,
    pub file: String,
    pub spec: String,
    pub scale: usize,
    pub quality: usize,
    pub fps: usize,
    pub format: usize,
    /// When the take began, in monotonic milliseconds.
    pub since: u64,
}

impl Default for Record {
    fn default() -> Self {
        // Half the panel, mid quality, 30 frames a second, AVI.
        Record { on: false, paused: false, elapsed: "00:00".into(), file: String::new(), spec: String::new(), scale: 2, quality: 1, fps: 1, format: 0, since: 0 }
    }
}

/// Which setting a tap on the record page changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordSetting {
    Scale,
    Quality,
    Fps,
    Format,
}

impl App {
    pub fn record_started(&mut self, file: String, spec: String, now: u64) {
        let r = &mut self.state.record;
        r.on = true;
        r.paused = false;
        r.elapsed = "00:00".into();
        r.file = file;
        r.spec = spec;
        r.since = now;
        self.refresh();
    }

    pub fn record_stopped(&mut self, file: String, secs: u64, now: u64) {
        let _ = now;
        let r = &mut self.state.record;
        r.on = false;
        r.file = file;
        r.elapsed = format!("{:02}:{:02}", secs / 60, secs % 60);
        self.refresh();
    }

    pub fn record_failed(&mut self, why: &str, now: u64) {
        self.state.record.on = false;
        self.say(why, now);
        self.refresh();
    }

    /// Keep the take's length up to date; true when the page changed.
    pub fn record_tick(&mut self, now: u64) -> bool {
        let r = &mut self.state.record;
        if !r.on {
            return false;
        }
        let secs = now.saturating_sub(r.since) / 1000;
        let elapsed = format!("{:02}:{:02}", secs / 60, secs % 60);
        if elapsed == r.elapsed {
            return false;
        }
        r.elapsed = elapsed;
        true
    }

    /// Step one of the recording's settings; while a take runs they stay.
    pub fn record_setting(&mut self, which: RecordSetting) {
        let r = &mut self.state.record;
        if r.on {
            return;
        }
        match which {
            RecordSetting::Scale => r.scale = (r.scale + 1) % crate::record::SCALES.len(),
            RecordSetting::Quality => r.quality = (r.quality + 1) % crate::record::QUALITIES.len(),
            RecordSetting::Fps => r.fps = (r.fps + 1) % crate::record::RATES.len(),
            RecordSetting::Format => r.format = (r.format + 1) % 2,
        }
        self.refresh();
    }
}
