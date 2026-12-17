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

/// The backdrop made last, by everything that goes into it: reading and
/// blurring the picture again for every frame of the clock would be slow.
struct Kept {
    picture: Option<String>,
    w: u32,
    h: u32,
    blur: u32,
    dim: u32,
    zoom: u32,
    pan_x: u32,
    pan_y: u32,
    bg: [u8; 3],
    canvas: Canvas,
}

static KEPT: std::sync::Mutex<Option<Kept>> = std::sync::Mutex::new(None);

/// A picture taken from a folder, as the browse page shows it.
static THUMBS: std::sync::Mutex<Vec<(String, u32, u32, Canvas)>> = std::sync::Mutex::new(Vec::new());

/// The lock screen's backdrop, `w` × `h`, the wallpaper blurred more the
/// larger `blur` is from 0 to 1, dimmed more the larger `dim` is, and
/// zoomed and panned by the rest. `picture` is the one taken from the
/// wallpaper folder, where one was; otherwise the installed system's is
/// read.
#[allow(clippy::too_many_arguments)]
pub fn backdrop(
    picture: Option<&str>,
    w: u32,
    h: u32,
    blur: f32,
    dim: f32,
    zoom: f32,
    pan_x: f32,
    pan_y: f32,
    bg: crate::color::Rgba,
) -> Option<Canvas> {
    let blur = (blur.clamp(0.0, 1.0) * 100.0).round() as u32;
    let dim = (dim.clamp(0.0, 1.0) * 100.0).round() as u32;
    let zoom = ((zoom.clamp(1.0, 4.0) - 1.0) * 100.0).round() as u32;
    let pan_x = (pan_x.clamp(0.0, 1.0) * 100.0).round() as u32;
    let pan_y = (pan_y.clamp(0.0, 1.0) * 100.0).round() as u32;
    let chosen = picture.map(str::to_string);
    let key = [bg.r, bg.g, bg.b];
    if let Ok(kept) = KEPT.lock()
        && let Some(kept) = &*kept
        && (kept.w, kept.h, kept.blur, kept.dim, kept.zoom, kept.pan_x, kept.pan_y) == (w, h, blur, dim, zoom, pan_x, pan_y)
        && kept.bg == key
        && kept.picture == chosen
    {
        return Some(kept.canvas.clone());
    }
    let made = backdrop_made(chosen.as_deref(), w, h, blur as f32 / 100.0, dim as f32 / 100.0, 1.0 + zoom as f32 / 100.0, pan_x as f32 / 100.0, pan_y as f32 / 100.0, bg)?;
    if let Ok(mut kept) = KEPT.lock() {
        *kept = Some(Kept { picture: chosen, w, h, blur, dim, zoom, pan_x, pan_y, bg: key, canvas: made.clone() });
    }
    Some(made)
}

/// How wide the backdrop's blur is, in sample pixels: none at the slider's
/// foot, the widest at its head.
fn blur_radius(blur: f32) -> u32 {
    (blur.clamp(0.0, 1.0) * 10.0).round() as u32
}

#[allow(clippy::too_many_arguments)]
fn backdrop_made(picture: Option<&str>, w: u32, h: u32, blur: f32, dim: f32, zoom: f32, pan_x: f32, pan_y: f32, bg: crate::color::Rgba) -> Option<Canvas> {
    let bytes = picture
        .and_then(|at| std::fs::read(at).ok())
        .or_else(|| CANDIDATES.iter().find_map(|at| std::fs::read(at).ok()))?;
    let (sw, sh, rgb) = decode(&bytes, bg)?;
    let (x0, y0, cw, ch) = crop(sw, sh, w, h, zoom, pan_x, pan_y);
    let radius = blur_radius(blur);
    // With the blur at its foot the picture is taken at the screen's own
    // size: a small sample, upscaled, still looks soft.
    let (sample_w, sample_h) = if radius == 0 {
        (w.max(1), h.max(1))
    } else {
        (SAMPLE_W, (SAMPLE_W as f32 * h as f32 / w as f32).round().max(8.0) as u32)
    };
    let small = sample_region(&rgb, sw, sh, x0, y0, cw, ch, sample_w, sample_h);
    let mut out = if radius == 0 {
        let mut c = Canvas::new(sample_w, sample_h);
        for (pixel, rgb) in c.data.as_chunks_mut::<4>().0.iter_mut().zip(small.as_chunks::<3>().0) {
            pixel.copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
        c
    } else {
        let blurred = box_blur(&small, sample_w, sample_h, radius);
        upscale(&blurred, sample_w, sample_h, w, h)
    };
    if dim > 0.0 {
        let keep = 1.0 - dim.clamp(0.0, 1.0);
        for px in out.data.as_chunks_mut::<4>().0 {
            for channel in &mut px[..3] {
                *channel = (*channel as f32 * keep).round() as u8;
            }
        }
    }
    Some(out)
}

/// The part of a `sw` × `sh` picture shown when it fills `w` × `h` at
/// `zoom`, moved by `pan_x` and `pan_y` from 0 to 1, as a top left corner
/// and a size.
fn crop(sw: u32, sh: u32, w: u32, h: u32, zoom: f32, pan_x: f32, pan_y: f32) -> (f32, f32, f32, f32) {
    let zoom = zoom.clamp(1.0, 4.0);
    let target = w as f32 / h as f32;
    let (base_w, base_h) = if sw as f32 / sh as f32 > target {
        (sh as f32 * target, sh as f32)
    } else {
        (sw as f32, sw as f32 / target)
    };
    let cw = base_w / zoom;
    let ch = base_h / zoom;
    let x0 = (sw as f32 - cw).max(0.0) * pan_x.clamp(0.0, 1.0);
    let y0 = (sh as f32 - ch).max(0.0) * pan_y.clamp(0.0, 1.0);
    (x0, y0, cw, ch)
}

/// A small canvas of the picture at `path`, kept for the browse page.
pub fn thumbnail(path: &str, w: u32, h: u32, bg: crate::color::Rgba) -> Option<Canvas> {
    if w == 0 || h == 0 {
        return None;
    }
    if let Ok(kept) = THUMBS.lock()
        && let Some((_, _, _, canvas)) = kept.iter().find(|(at, tw, th, _)| at == path && *tw == w && *th == h)
    {
        return Some(canvas.clone());
    }
    let bytes = std::fs::read(path).ok()?;
    let (sw, sh, rgb) = decode(&bytes, bg)?;
    // The picture fills the cell as the backdrop fills the screen: the part
    // that does fits, cut from the middle, never stretched.
    let (x0, y0, cw, ch) = crop(sw, sh, w, h, 1.0, 0.5, 0.5);
    let small = sample_region(&rgb, sw, sh, x0, y0, cw, ch, w, h);
    let mut canvas = Canvas::new(w, h);
    for (pixel, rgb) in canvas.data.as_chunks_mut::<4>().0.iter_mut().zip(small.as_chunks::<3>().0) {
        pixel.copy_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
    }
    if let Ok(mut kept) = THUMBS.lock() {
        if kept.len() >= 64 {
            kept.remove(0);
        }
        kept.push((path.to_string(), w, h, canvas.clone()));
    }
    Some(canvas)
}

/// The picture as it shows through the part `x0`, `y0`, `cw` × `ch` of it,
/// sampled at `w` × `h`.
#[allow(clippy::too_many_arguments)]
fn sample_region(rgb: &[u8], sw: u32, sh: u32, x0: f32, y0: f32, cw: f32, ch: f32, w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((w * h * 3) as usize);
    for y in 0..h {
        let sy = (y0 + (y as f32 + 0.5) / h as f32 * ch) as u32;
        let sy = sy.min(sh.saturating_sub(1));
        for x in 0..w {
            let sx = (x0 + (x as f32 + 0.5) / w as f32 * cw) as u32;
            let sx = sx.min(sw.saturating_sub(1));
            let at = (sy as usize * sw as usize + sx as usize) * 3;
            out.extend_from_slice(&rgb[at..at + 3]);
        }
    }
    out
}

/// The picture's size and its pixels as RGB.
fn decode(bytes: &[u8], bg: crate::color::Rgba) -> Option<(u32, u32, Vec<u8>)> {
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
        // A picture with alpha is laid over the colour behind it, so what
        // it leaves see-through shows that colour and not black.
        let over = |c: u8, a: u8| -> u8 { ((c as u32 * a as u32 + bg.r as u32 * (255 - a as u32) + 127) / 255) as u8 };
        let over_g = |g: u8, a: u8| -> u8 { ((g as u32 * a as u32 + bg.g as u32 * (255 - a as u32) + 127) / 255) as u8 };
        let over_b = |b: u8, a: u8| -> u8 { ((b as u32 * a as u32 + bg.b as u32 * (255 - a as u32) + 127) / 255) as u8 };
        let rgb = match info.color_type {
            png::ColorType::Rgb => pixels[..info.buffer_size()].to_vec(),
            png::ColorType::Rgba => pixels[..info.buffer_size()]
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|&[r, g, b, a]| [over(r, a), over_g(g, a), over_b(b, a)])
                .collect(),
            png::ColorType::GrayscaleAlpha => pixels[..info.buffer_size()]
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|&[g, a]| {
                    let v = over_g(g, a);
                    [v, v, v]
                })
                .collect(),
            png::ColorType::Grayscale => pixels[..info.buffer_size()].iter().flat_map(|&g| [g, g, g]).collect(),
            png::ColorType::Indexed => return None,
        };
        return Some((info.width, info.height, rgb));
    }
    None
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_blur_at_the_sliders_foot() {
        assert_eq!(blur_radius(0.0), 0, "the least blur is no blur");
        assert_eq!(blur_radius(1.0), 10);
        assert!(blur_radius(0.05) > 0, "past the foot it blurs");
    }

    #[test]
    fn the_backdrop_at_no_blur_keeps_the_picture_fine() {
        // A fine checker keeps its edges only if the picture is not sampled
        // down into a small canvas that is blown up again.
        let (w, h) = (64u32, 64u32);
        let mut pixels = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h {
            for x in 0..w {
                let v = if (x + y) % 2 == 0 { 255u8 } else { 0u8 };
                pixels.extend_from_slice(&[v, v, v]);
            }
        }
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, w, h);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            let mut writer = enc.write_header().expect("a png header");
            writer.write_image_data(&pixels).expect("the png's pixels");
        }
        let path = std::env::temp_dir().join("skyward-backdrop-test.png");
        std::fs::write(&path, &bytes).expect("write the test picture");
        let path = path.to_string_lossy().to_string();
        let changes = |blur: f32| -> usize {
            let canvas = backdrop_made(Some(&path), 200, 200, blur, 0.0, 1.0, 0.0, 0.0, crate::color::Rgba::rgb(0, 0, 0)).expect("a backdrop");
            let row = 100usize;
            let at = |x: usize| canvas.data[(row * 200 + x) * 4] > 127;
            (0..199).filter(|&x| at(x) != at(x + 1)).count()
        };
        let sharp = changes(0.0);
        let soft = changes(1.0);
        assert!(sharp > 60, "at no blur the fine picture keeps its edges: {sharp}");
        assert!(soft < sharp / 2, "at full blur the edges are gone: {soft} of {sharp}");
        let _ = std::fs::remove_file(&path);
    }
}
