//! The AERA Media player's pages: the library, the viewing state, the
//! thumbnail scheduler, and what events from the media worker change.

use crate::theme::Theme;
use std::sync::Arc;

use super::*;

/// A media file the worker's scene lists, as its scan returns it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MediaFile {
    pub path: String,
    pub name: String,
    pub video: bool,
}

/// How far the media runtime and player have come.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum MediaPhase {
    #[default]
    Idle,
    /// Internal storage has not been unlocked yet.
    Locked,
    Checking,
    Downloading { done: u64, total: u64 },
    Unpacking { done: u64, total: u64 },
    Starting,
    Ready,
    Failed(String),
}

/// What the media player is asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MediaCmd {
    Open(String),
    Play,
    Pause,
    SeekRelative(i64),
    Thumbnail { path: String, token: u32 },
}

/// A video's lazy preview.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct MediaThumb {
    pub image: Option<Arc<Vec<u8>>>,
    pub width: u32,
    pub height: u32,
    pub pending: bool,
    pub failed: bool,
}

/// One tile of the library.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaItem {
    pub path: String,
    pub name: String,
    pub video: bool,
    pub thumb: Option<MediaThumb>,
}

/// A thumbnail asked for and not yet delivered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThumbRequest {
    pub index: usize,
    pub token: u32,
    pub start: u64,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct MediaState {
    pub phase: MediaPhase,
    pub items: Vec<MediaItem>,
    /// Whether the library scan has answered, so an empty list is final.
    pub scanned: bool,
    /// The item whose viewer is open, by its place in `items`.
    pub current: Option<usize>,
    pub frame: Option<Arc<Vec<u8>>>,
    pub frame_width: u32,
    pub frame_height: u32,
    pub playing: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub chrome_visible: bool,
    pub chrome_until: u64,
    pub seeking: bool,
    pub seek_ms: i64,
    pub error: Option<String>,
    pub thumb_pending: Option<ThumbRequest>,
}

impl MediaState {
    pub fn reset_session(&mut self) {
        *self = Self::default();
    }

    pub fn reset_viewer(&mut self) {
        self.current = None;
        self.frame = None;
        self.frame_width = 0;
        self.frame_height = 0;
        self.playing = false;
        self.position_ms = 0;
        self.duration_ms = 0;
        self.chrome_visible = false;
        self.chrome_until = 0;
        self.seeking = false;
        self.seek_ms = 0;
        self.error = None;
    }

    pub fn item(&self, index: usize) -> Option<&MediaItem> {
        self.items.get(index)
    }
}

/// The grid every part of the media page lays out from: two columns on a
/// phone, four on a landscape panel, with tiles the width of AERA's own.
pub struct MediaGrid {
    pub top: f32,
    pub x: f32,
    pub width: f32,
    pub columns: usize,
    pub gap: f32,
    pub tile_w: f32,
    pub tile_h: f32,
    pub row_stride: f32,
    pub inset: f32,
    pub caption_h: f32,
}

impl MediaGrid {
    pub fn tile(&self, index: usize) -> Rect {
        let column = index % self.columns;
        let row = index / self.columns;
        Rect::new(
            self.x + column as f32 * (self.tile_w + self.gap),
            self.top + row as f32 * self.row_stride,
            self.tile_w,
            self.tile_h,
        )
    }

    pub fn preview(&self, index: usize) -> Rect {
        let tile = self.tile(index);
        Rect::new(tile.x + self.inset, tile.y + self.inset, tile.w - self.inset * 2.0, tile.h - self.inset * 2.0)
    }

    pub fn caption(&self, index: usize) -> Rect {
        let preview = self.preview(index);
        Rect::new(preview.x + self.inset, preview.y + preview.h - self.caption_h, preview.w - self.inset * 2.0, self.caption_h)
    }

    pub fn rows(&self, count: usize) -> usize {
        count.div_ceil(self.columns.max(1))
    }

    pub fn bottom(&self, count: usize) -> f32 {
        if count == 0 {
            self.top
        } else {
            self.top + self.rows(count) as f32 * self.row_stride
        }
    }
}

/// Where the library's grid starts and how its tiles are sized.
pub fn media_grid(t: &Theme) -> MediaGrid {
    let m = &t.m;
    let landscape = m.w > m.h;
    let columns = if landscape { 4 } else { 2 };
    let x = m.margin;
    let width = (m.w as f32 - x * 2.0).max(m.dp(80.0));
    let gap = m.dp(12.0);
    let tile_w = (width - gap * (columns as f32 - 1.0)).max(m.dp(40.0)) / columns as f32;
    let tile_h = (tile_w * 0.68).max(m.dp(96.0));
    MediaGrid {
        top: m.content_top + m.dp(58.0),
        x,
        width,
        columns,
        gap,
        tile_w,
        tile_h,
        row_stride: tile_h + gap,
        inset: m.dp(5.0),
        caption_h: m.dp(24.0),
    }
}

impl App {
    pub(super) fn media_cancel_thumbnail(&mut self) {
        if let Some(request) = self.state.media.thumb_pending.take()
            && let Some(item) = self.state.media.items.get_mut(request.index)
            && let Some(thumb) = &mut item.thumb
        {
            thumb.pending = false;
        }
    }

    pub fn media_phase(&mut self, phase: MediaPhase) {
        self.state.media.phase = phase;
        self.refresh();
    }

    pub fn media_library(&mut self, files: Vec<MediaFile>) {
        self.state.media.items = files
            .into_iter()
            .map(|file| MediaItem {
                path: file.path,
                name: file.name,
                video: file.video,
                thumb: file.video.then(MediaThumb::default),
            })
            .collect();
        self.state.media.scanned = true;
        self.state.media.thumb_pending = None;
        self.refresh();
    }

    pub fn media_frame(&mut self, pixels: Arc<Vec<u8>>, width: u32, height: u32) {
        let media = &mut self.state.media;
        media.frame = Some(pixels);
        media.frame_width = width;
        media.frame_height = height;
        if self.screen() == Screen::MediaViewer {
            self.refresh();
        }
    }

    pub fn media_thumbnail(&mut self, token: u32, pixels: Arc<Vec<u8>>, width: u32, height: u32) {
        let Some(request) = self.state.media.thumb_pending.clone() else { return };
        if request.token != token {
            return;
        }
        self.state.media.thumb_pending = None;
        let Some(item) = self.state.media.items.get_mut(request.index) else { return };
        let Some(thumb) = &mut item.thumb else { return };
        thumb.image = Some(pixels);
        thumb.width = width;
        thumb.height = height;
        thumb.pending = false;
        if self.screen() == Screen::Media {
            self.refresh();
        }
    }

    pub fn media_status(&mut self, playing: bool, position_ms: i64, duration_ms: i64) {
        let media = &mut self.state.media;
        media.playing = playing;
        media.position_ms = position_ms.max(0);
        media.duration_ms = duration_ms.max(0);
        if self.screen() == Screen::MediaViewer {
            self.refresh();
        }
    }

    pub fn media_error(&mut self, why: String) {
        let media = &mut self.state.media;
        media.error = Some(why);
        media.playing = false;
        if self.screen() == Screen::MediaViewer {
            self.refresh();
        }
    }

    pub fn media_failed(&mut self, why: String) {
        self.state.media.phase = MediaPhase::Failed(why);
        self.state.media.playing = false;
        self.refresh();
    }

    fn media_seek_target(&self, track: Rect, x: f32) -> i64 {
        let media = &self.state.media;
        if media.duration_ms <= 0 || track.w <= 0.0 {
            return 0;
        }
        let fraction = ((x - track.x) / track.w).clamp(0.0, 1.0);
        (media.duration_ms as f32 * fraction).round() as i64
    }

    pub(super) fn media_seek_start(&mut self, track: Rect, x: f32, now: u64) {
        if self.state.media.current.is_none() {
            return;
        }
        self.state.media.seeking = true;
        self.state.media.seek_ms = self.media_seek_target(track, x);
        self.state.media.chrome_visible = true;
        self.state.media.chrome_until = now + 1000;
        self.refresh();
    }

    pub(super) fn media_seek_move(&mut self, track: Rect, x: f32) {
        if !self.state.media.seeking {
            return;
        }
        self.state.media.seek_ms = self.media_seek_target(track, x);
        self.refresh();
    }

    pub(super) fn media_seek_end(&mut self, now: u64) -> Option<Effect> {
        if !self.state.media.seeking {
            return None;
        }
        let media = &mut self.state.media;
        media.seeking = false;
        let target = media.seek_ms;
        media.seek_ms = 0;
        media.chrome_visible = true;
        media.chrome_until = now + 1000;
        let delta = target - media.position_ms;
        let seconds = (delta as f64 / 1000.0).round() as i64;
        self.refresh();
        (seconds != 0).then_some(Effect::MediaCommand(MediaCmd::SeekRelative(seconds)))
    }

    /// Ask for one visible video's preview at a time. Preview memory stays
    /// bounded to the rows near the viewport, and a stalled request is put
    /// aside after AERA's 4.5 seconds.
    pub(super) fn media_tick(&mut self, now: u64) -> Vec<Effect> {
        let mut fx = Vec::new();
        if self.screen() == Screen::MediaViewer {
            let media = &mut self.state.media;
            if media.chrome_visible && !media.seeking && now >= media.chrome_until {
                media.chrome_visible = false;
                self.dirty = true;
            }
            return fx;
        }
        if self.screen() != Screen::Media {
            return fx;
        }
        if self.state.data.storage_open()
            && matches!(self.state.media.phase, MediaPhase::Idle | MediaPhase::Locked)
        {
            self.state.media.phase = MediaPhase::Checking;
            self.refresh();
            fx.push(Effect::StartMedia);
            return fx;
        }
        if self.state.media.phase != MediaPhase::Ready || self.state.media.items.is_empty() {
            return fx;
        }

        let t = self.theme();
        let grid = media_grid(&t);
        let view_top = self.top().1;
        let view_bottom = view_top + t.m.h as f32;
        let keep = grid.row_stride * 2.0;
        let mut dirty = false;

        // Let go of previews that are well clear of the viewport.
        for (index, item) in self.state.media.items.iter_mut().enumerate() {
            let Some(thumb) = &mut item.thumb else { continue };
            if thumb.image.is_some() {
                let tile = grid.tile(index);
                if tile.y + tile.h < view_top - keep || tile.y > view_bottom + keep {
                    thumb.image = None;
                    thumb.width = 0;
                    thumb.height = 0;
                    dirty = true;
                }
            }
        }
        if dirty {
            self.dirty = true;
        }

        if let Some(request) = self.state.media.thumb_pending.clone() {
            if now < request.start + 4500 {
                return fx;
            }
            self.state.media.thumb_pending = None;
            if let Some(item) = self.state.media.items.get_mut(request.index)
                && let Some(thumb) = &mut item.thumb
            {
                thumb.pending = false;
                thumb.failed = true;
            }
            self.dirty = true;
        }

        let margin = grid.row_stride;
        let center = view_top + (view_bottom - view_top) / 2.0;
        let mut best: Option<(usize, f32)> = None;
        for (index, item) in self.state.media.items.iter().enumerate() {
            if !item.video {
                continue;
            }
            let Some(thumb) = &item.thumb else { continue };
            if thumb.image.is_some() || thumb.pending || thumb.failed {
                continue;
            }
            let tile = grid.tile(index);
            if tile.y + tile.h < view_top - margin || tile.y > view_bottom + margin {
                continue;
            }
            let distance = ((tile.y + tile.h / 2.0) - center).abs();
            if best.is_none_or(|(_, at)| distance < at) {
                best = Some((index, distance));
            }
        }
        if let Some((index, _)) = best {
            let token = (index as u32) + 1;
            let Some(item) = self.state.media.items.get_mut(index) else { return fx };
            if let Some(thumb) = &mut item.thumb {
                thumb.pending = true;
            }
            self.state.media.thumb_pending = Some(ThumbRequest { index, token, start: now });
            fx.push(Effect::MediaCommand(MediaCmd::Thumbnail { path: item.path.clone(), token }));
        }
        fx
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    fn video(name: &str) -> MediaItem {
        MediaItem { path: format!("/sdcard/Movies/{name}"), name: name.into(), video: true, thumb: Some(MediaThumb::default()) }
    }

    fn audio(name: &str) -> MediaItem {
        MediaItem { path: format!("/sdcard/Music/{name}"), name: name.into(), video: false, thumb: None }
    }

    #[test]
    fn home_shortcut_opens_the_library_and_starts_the_media_worker() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        assert!(app.whole_frame(&f, &i).hits.iter().any(|h| h.action == Action::Open(Screen::Media)));
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::Media)), vec![Effect::StartMedia]);
        assert_eq!(app.screen(), Screen::Media);
        assert_eq!(app.state.media.phase, MediaPhase::Checking);
    }

    #[test]
    fn locked_storage_shows_the_library_locked_and_starts_when_it_opens() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Closed;
        assert!(tap(&mut app, &f, &i, Action::Open(Screen::Media)).is_empty());
        assert_eq!(app.screen(), Screen::Media);
        assert_eq!(app.state.media.phase, MediaPhase::Locked);
        app.state.data = Data::Open;
        let fx = app.tick(1000);
        assert!(fx.contains(&Effect::StartMedia), "{fx:?}");
        assert_eq!(app.state.media.phase, MediaPhase::Checking);
    }

    #[test]
    fn opening_an_item_and_back_pause_without_stopping_the_library() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::Media)), vec![Effect::StartMedia]);
        app.media_phase(MediaPhase::Ready);
        app.media_library(vec![MediaFile { path: "/sdcard/Movies/clip.mp4".into(), name: "clip.mp4".into(), video: true }]);
        assert_eq!(
            tap(&mut app, &f, &i, Action::MediaOpen(0)),
            vec![Effect::MediaCommand(MediaCmd::Open("/sdcard/Movies/clip.mp4".into()))]
        );
        assert_eq!(app.screen(), Screen::MediaViewer);
        assert_eq!(app.state.media.current, Some(0));
        let fx = tap(&mut app, &f, &i, Action::Back);
        assert!(fx.contains(&Effect::MediaCommand(MediaCmd::Pause)), "{fx:?}");
        assert!(!fx.contains(&Effect::StopMedia));
        assert_eq!(app.screen(), Screen::Media);
        let fx = app.back(1200);
        assert!(fx.contains(&Effect::StopMedia), "{fx:?}");
        assert_eq!(app.screen(), Screen::Home);
        assert_eq!(app.state.media.phase, MediaPhase::Idle);
    }

    #[test]
    fn thumbnails_are_one_at_a_time_nearest_visible_and_time_out() {
        let mut app = App::new(Screen::Media, W, H, PPD);
        app.state.data = Data::Open;
        app.state.media.phase = MediaPhase::Ready;
        app.state.media.scanned = true;
        app.state.media.items = vec![
            video("a.mp4"),
            audio("b.flac"),
            video("c.mp4"),
            video("d.mp4"),
        ];
        // The middle row's video is nearest the viewport's centre, so it is
        // the first preview asked for, as in AERA's scene.
        let fx = app.media_tick(1000);
        assert_eq!(fx, vec![Effect::MediaCommand(MediaCmd::Thumbnail { path: "/sdcard/Movies/c.mp4".into(), token: 3 })]);
        app.media_thumbnail(3, Arc::new(vec![0; 4]), 1, 1);
        assert!(app.state.media.items[2].thumb.as_ref().unwrap().image.is_some());
        let fx = app.media_tick(2000);
        assert_eq!(fx, vec![Effect::MediaCommand(MediaCmd::Thumbnail { path: "/sdcard/Movies/d.mp4".into(), token: 4 })]);
        let fx = app.media_tick(6500);
        assert!(app.state.media.items[3].thumb.as_ref().unwrap().failed);
        assert_eq!(fx, vec![Effect::MediaCommand(MediaCmd::Thumbnail { path: "/sdcard/Movies/a.mp4".into(), token: 1 })]);
        assert_eq!(app.state.media.thumb_pending.unwrap().index, 0);
    }

    #[test]
    fn dragging_the_timeline_seeks_relative_to_where_playback_was() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::MediaViewer, W, H, PPD);
        app.state.data = Data::Open;
        app.state.media.phase = MediaPhase::Ready;
        app.state.media.scanned = true;
        app.state.media.items = vec![video("clip.mp4")];
        app.state.media.current = Some(0);
        app.state.media.duration_ms = 100_000;
        app.state.media.position_ms = 20_000;
        app.state.media.chrome_visible = true;
        app.state.media.chrome_until = 10_000;
        app.frame(&f, &i);
        let hit = app.state.media.chrome_visible.then(|| app.frame(&f, &i).hits.iter().find(|h| h.action == Action::MediaSeek).map(|h| h.rect)).flatten();
        let rect = hit.expect("the timeline is on the player");
        let y = rect.y + rect.h / 2.0;
        let x = rect.x + rect.w * 0.75;
        app.touch(Touch::Down(x, y), &f, 1000);
        app.touch(Touch::Move(x, y), &f, 1010);
        let fx = app.touch(Touch::Up, &f, 1020);
        assert!(fx.contains(&Effect::MediaCommand(MediaCmd::SeekRelative(55))), "{fx:?}");
        assert!(!app.state.media.seeking);
    }
}
