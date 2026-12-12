//! The wallpaper the installed system keeps, read for the lock screen: it is
//! sampled down to a small canvas, blurred, and laid under the clock.

use crate::canvas::Canvas;
use std::io::Cursor;

/// Where the installed system keeps the wallpaper of each user.
const CANDIDATES: [&str; 4] = [
    "/data/system/users/0/wallpaper",
    "/data/system/users/0/wallpaper_orig",
    "/data/media/0/Android/data/com.android.systemui/files/wallpaper",
    "/data/system/users/0/wallpaper_lock",
];

/// How many pixels across the sample the wallpaper is taken at.
const SAMPLE_W: u32 = 54;

/// The backdrop made last, by its size and blur: reading and blurring the
/// picture again for every frame of the clock would be slow.
struct Kept {
    picture: Option<String>,
    w: u32,
    h: u32,
    key: u32,
    canvas: Canvas,
}

static KEPT: std::sync::Mutex<Option<Kept>> = std::sync::Mutex::new(None);

/// The lock screen's backdrop, `w` × `h`, the wallpaper blurred more the
/// larger `blur` is from 0 to 1. `picture` is the one taken from the
/// wallpaper folder, where one was; otherwise the installed system's is
/// read.
pub fn backdrop(picture: Option<&str>, w: u32, h: u32, blur: f32) -> Option<Canvas> {
    let key = (blur.clamp(0.0, 1.0) * 100.0).round() as u32;
    let chosen = picture.map(str::to_string);
    if let Ok(kept) = KEPT.lock()
        && let Some(kept) = &*kept
        && (kept.w, kept.h, kept.key) == (w, h, key)
        && kept.picture == chosen
    {
        return Some(kept.canvas.clone());
    }
    let made = backdrop_made(chosen.as_deref(), w, h, blur)?;
    if let Ok(mut kept) = KEPT.lock() {
        *kept = Some(Kept { picture: chosen, w, h, key, canvas: made.clone() });
    }
    Some(made)
}

fn backdrop_made(picture: Option<&str>, w: u32, h: u32, blur: f32) -> Option<Canvas> {
    let bytes = picture
        .and_then(|at| std::fs::read(at).ok())
        .or_else(|| CANDIDATES.iter().find_map(|at| std::fs::read(at).ok()))?;
    let (sw, sh, rgb) = decode(&bytes)?;
    let sample_h = (SAMPLE_W as f32 * h as f32 / w as f32).round().max(8.0) as u32;
    let small = sample(&rgb, sw, sh, SAMPLE_W, sample_h);
    let radius = (1.0 + blur.clamp(0.0, 1.0) * 10.0).round() as u32;
    let blurred = box_blur(&small, SAMPLE_W, sample_h, radius);
    Some(upscale(&blurred, SAMPLE_W, sample_h, w, h))
}

/// The picture's size and its pixels as RGB.
fn decode(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.starts_with(&[0xff, 0xd8]) {
        let mut decoder = jpeg_decoder::Decoder::new(Cursor::new(bytes));
        let pixels = decoder.decode().ok()?;
        let info = decoder.info()?;
        let rgb = match info.pixel_format {
            jpeg_decoder::PixelFormat::RGB24 => pixels,
            jpeg_decoder::PixelFormat::L8 => pixels.iter().flat_map(|&g| [g, g, g]).collect(),
            _ => return None,
        };
        return Some((info.width as u32, info.height as u32, rgb));
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        let decoder = png::Decoder::new(Cursor::new(bytes));
        let mut reader = decoder.read_info().ok()?;
        let mut pixels = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut pixels).ok()?;
        let rgb = match info.color_type {
            png::ColorType::Rgb => pixels[..info.buffer_size()].to_vec(),
            png::ColorType::Rgba | png::ColorType::GrayscaleAlpha => pixels[..info.buffer_size()]
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|&[r, g, b, _]| [r, g, b])
                .collect(),
            png::ColorType::Grayscale => pixels[..info.buffer_size()].iter().flat_map(|&g| [g, g, g]).collect(),
            png::ColorType::Indexed => return None,
        };
        return Some((info.width, info.height, rgb));
    }
    None
}

/// The picture taken at `w` × `h`, each sample the colour of the area it
/// covers.
fn sample(rgb: &[u8], sw: u32, sh: u32, w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        for x in 0..w {
            let sx = (x * sw / w).min(sw.saturating_sub(1)) as usize;
            let sy = (y * sh / h).min(sh.saturating_sub(1)) as usize;
            let at = (sy * sw as usize + sx) * 3;
            out.extend_from_slice(&rgb[at..at + 3]);
        }
    }
    out
}

/// A box blur, `radius` pixels each way, run over rows and columns.
fn box_blur(rgb: &[u8], w: u32, h: u32, radius: u32) -> Vec<u8> {
    if radius == 0 {
        return rgb.to_vec();
    }
    let (mut out, mut back) = (rgb.to_vec(), rgb.to_vec());
    for _ in 0..2 {
        for y in 0..h {
            for x in 0..w {
                let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
                for dx in -(radius as i32)..=radius as i32 {
                    let sx = (x as i32 + dx).clamp(0, w as i32 - 1) as u32;
                    let at = ((y * w + sx) * 3) as usize;
                    r += back[at] as u32;
                    g += back[at + 1] as u32;
                    b += back[at + 2] as u32;
                    n += 1;
                }
                let at = ((y * w + x) * 3) as usize;
                out[at] = (r / n) as u8;
                out[at + 1] = (g / n) as u8;
                out[at + 2] = (b / n) as u8;
            }
        }
        back.copy_from_slice(&out);
        for x in 0..w {
            for y in 0..h {
                let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
                for dy in -(radius as i32)..=radius as i32 {
                    let sy = (y as i32 + dy).clamp(0, h as i32 - 1) as u32;
                    let at = ((sy * w + x) * 3) as usize;
                    r += back[at] as u32;
                    g += back[at + 1] as u32;
                    b += back[at + 2] as u32;
                    n += 1;
                }
                let at = ((y * w + x) * 3) as usize;
                out[at] = (r / n) as u8;
                out[at + 1] = (g / n) as u8;
                out[at + 2] = (b / n) as u8;
            }
        }
        back.copy_from_slice(&out);
    }
    out
}

/// The sample laid over the whole screen, each pixel taking the sample's
/// under it.
fn upscale(rgb: &[u8], w: u32, h: u32, into_w: u32, into_h: u32) -> Canvas {
    let mut c = Canvas::new(into_w, into_h);
    let scale_x = w as f32 / into_w as f32;
    let scale_y = h as f32 / into_h as f32;
    for y in 0..into_h {
        let sy = ((y as f32 * scale_y) as u32).min(h - 1) as usize;
        for x in 0..into_w {
            let sx = ((x as f32 * scale_x) as u32).min(w - 1) as usize;
            let at = (sy * w as usize + sx) * 3;
            let to = ((y * into_w + x) * 4) as usize;
            c.data[to] = rgb[at];
            c.data[to + 1] = rgb[at + 1];
            c.data[to + 2] = rgb[at + 2];
            c.data[to + 3] = 0xff;
        }
    }
    c
}
