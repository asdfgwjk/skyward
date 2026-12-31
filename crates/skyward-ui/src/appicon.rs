//! Application names and icons read from the APKs the app pages list.
//!
//! An installed app's real icon is a resource inside its APK: a bitmap,
//! a VectorDrawable, or an adaptive icon that layers a background and a
//! foreground. The APK carries the manifest and resource table that say
//! which one and what the app calls itself, so this module reads those and
//! draws the icon into the small square the list rows show.

use crate::canvas::Canvas;
use crate::color::Rgba;
use crate::theme::Theme;
use image::imageops::FilterType;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use svgtypes::{SimplePathSegment, SimplifyingPathParser};
use tiny_skia::{Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};
use zip::ZipArchive;

/// The square an icon is kept at. The row's own box is at most a hundred
/// pixels across at the densities the recovery runs at.
const SIDE: u32 = 128;
/// Adaptive icons are 108dp with a 72dp visible safe zone; render the
/// whole layer at this size and crop the middle 72 to the icon square.
const ADAPTIVE_SIDE: u32 = 192;
/// The Android version this recovery runs on. Resource configurations
/// newer than this cannot apply.
const TARGET_API: u16 = 36;

/// One application's icon, ready to draw: a square of straight-alpha RGBA.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppIcon {
    pub side: u16,
    pub rgba: Vec<u8>,
}

/// What an APK says about itself: the name it shows and its launcher icon.
#[derive(Clone, Debug, Default)]
pub struct ApkMeta {
    /// The package the manifest names, when the manifest could be read.
    pub package: Option<String>,
    pub label: Option<String>,
    pub icon: Option<AppIcon>,
}

/// The literal `versionName` the APK's manifest declares.
pub fn apk_version_name(apk: &Path) -> Option<String> {
    let file = File::open(apk).ok()?;
    let mut zip = ZipArchive::new(file).ok()?;
    let manifest = zip_bytes(&mut zip, "AndroidManifest.xml")?;
    let root = parse_axml(&manifest)?;
    root.string("versionName").map(str::to_string)
}

/// Read the name and icon the APK at `apk` declares, opening and parsing it
/// once for both.
pub fn read_apk(apk: &Path) -> ApkMeta {
    let Ok(file) = File::open(apk) else { return ApkMeta::default() };
    let Ok(mut zip) = ZipArchive::new(file) else { return ApkMeta::default() };
    let Some(manifest) = zip_bytes(&mut zip, "AndroidManifest.xml") else { return ApkMeta::default() };
    let Some(root) = parse_axml(&manifest) else { return ApkMeta::default() };
    // The package is on the manifest element itself; a manifest without an
    // application still names the package it belongs to.
    let package = root.string("package").map(str::to_string);
    let Some(application) = find_node(&root, "application") else {
        return ApkMeta { package, ..ApkMeta::default() };
    };
    let table = zip_bytes(&mut zip, "resources.arsc").and_then(ResourceTable::parse);
    let label = label_of(application, table.as_ref());
    let mut attrs = Vec::new();
    for name in ["icon", "roundIcon"] {
        if let Some(value) = application.attr(name) {
            attrs.push(value.clone());
        }
    }
    let mut icon = None;
    'read: for value in &attrs {
        for source in sources_for_value(&mut zip, table.as_ref(), value, 0) {
            if let Some(rgba) = render_source(&source) {
                icon = Some(AppIcon { side: SIDE as u16, rgba });
                break 'read;
            }
        }
    }
    ApkMeta { package, label, icon }
}

/// The `label` of the `application` in a compiled manifest: words, or the
/// string resource they name.
fn label_of(application: &Node, table: Option<&ResourceTable>) -> Option<String> {
    match application.attr("label")? {
        Val::Str(text) => clean_label(text),
        Val::Ref(id) => {
            let table = table?;
            resolve_label(table, *id, 0)
        }
        _ => None,
    }
}

fn resolve_label(table: &ResourceTable, id: u32, depth: u8) -> Option<String> {
    if depth > 4 {
        return None;
    }
    for (_, value) in table.candidates(id) {
        let found = match value {
            ResValue::Str(index) => table.string(index).and_then(clean_label),
            ResValue::Ref(next) => resolve_label(table, next, depth + 1),
            _ => None,
        };
        if found.is_some() {
            return found;
        }
    }
    None
}

fn clean_label(text: &str) -> Option<String> {
    let label = text.trim();
    (!label.is_empty()).then(|| label.to_string())
}

impl AppIcon {
    /// Read the launcher icon the APK at `apk` declares.
    pub fn from_apk(apk: &Path) -> Option<Self> {
        read_apk(apk).icon
    }

    /// Draw the icon in its row's icon box at `x`, `y`.
    pub fn paint(&self, c: &mut Canvas, t: &Theme, x: f32, y: f32) {
        if self.side == 0 || self.rgba.len() != self.side as usize * self.side as usize * 4 {
            return;
        }
        let m = &t.m;
        let size = m.icon;
        let radius = size * 0.23;
        let half = size / 2.0;
        let src = self.side as f32;
        let left = x.round() as i32;
        let top = y.round() as i32;
        let held = c.held();
        if held.end as f32 <= y || (held.start as f32) >= y + size {
            return;
        }
        for py in 0..size.ceil() as u32 {
            for px in 0..size.ceil() as u32 {
                let cx = px as f32 + 0.5;
                let cy = py as f32 + 0.5;
                let sx = cx - half;
                let sy = cy - half;
                let qx = sx.abs() - (half - radius);
                let qy = sy.abs() - (half - radius);
                let outside = (qx.max(0.0) * qx.max(0.0) + qy.max(0.0) * qy.max(0.0)).sqrt();
                let signed = outside + qx.max(qy).min(0.0) - radius;
                let cover = (0.5 - signed).clamp(0.0, 1.0);
                if cover <= 0.0 {
                    continue;
                }
                let u = (cx / size) * src - 0.5;
                let v = (cy / size) * src - 0.5;
                let x0 = u.floor() as i32;
                let y0 = v.floor() as i32;
                let fx = u - x0 as f32;
                let fy = v - y0 as f32;
                let mut sum = [0.0f32; 4];
                for (dy, wy) in [(0, 1.0 - fy), (1, fy)] {
                    for (dx, wx) in [(0, 1.0 - fx), (1, fx)] {
                        let ix = (x0 + dx).clamp(0, self.side as i32 - 1) as usize;
                        let iy = (y0 + dy).clamp(0, self.side as i32 - 1) as usize;
                        let at = (iy * self.side as usize + ix) * 4;
                        let w = wx * wy;
                        for k in 0..4 {
                            sum[k] += self.rgba[at + k] as f32 * w;
                        }
                    }
                }
                let color =
                    Rgba::rgb((sum[0] + 0.5) as u8, (sum[1] + 0.5) as u8, (sum[2] + 0.5) as u8).with_alpha((sum[3] + 0.5) as u8);
                if color.a == 0 {
                    continue;
                }
                c.blend(left + px as i32, top + py as i32, color, cover);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// What a drawable can be, and turning the chosen one into the icon square.

#[derive(Clone, Debug)]
enum Source {
    Vector(VectorDrawable),
    Raster(Vec<u8>),
    Adaptive { background: Vec<Source>, foreground: Vec<Source> },
    Color(u32),
}

fn render_source(source: &Source) -> Option<Vec<u8>> {
    match source {
        Source::Vector(vector) => Some(render_vector(vector, SIDE)),
        Source::Raster(bytes) => decode_raster(bytes, SIDE),
        Source::Adaptive { background, foreground } => render_adaptive(background, foreground),
        Source::Color(color) => Some(fill_rgba(SIDE, *color)),
    }
}

fn render_component(source: &Source, side: u32) -> Option<Vec<u8>> {
    match source {
        Source::Vector(vector) => Some(render_vector(vector, side)),
        Source::Raster(bytes) => decode_raster(bytes, side),
        Source::Color(color) => Some(fill_rgba(side, *color)),
        Source::Adaptive { .. } => None,
    }
}

fn render_adaptive(background: &[Source], foreground: &[Source]) -> Option<Vec<u8>> {
    let mut base = None;
    for source in background {
        if let Some(layer) = render_component(source, ADAPTIVE_SIDE) {
            base = Some(layer);
            break;
        }
    }
    let mut top = None;
    for source in foreground {
        if let Some(layer) = render_component(source, ADAPTIVE_SIDE) {
            top = Some(layer);
            break;
        }
    }
    if base.is_none() && top.is_none() {
        return None;
    }
    let mut canvas = base.unwrap_or_else(|| vec![0; (ADAPTIVE_SIDE * ADAPTIVE_SIDE * 4) as usize]);
    if let Some(layer) = top {
        over(&mut canvas, &layer);
    }
    Some(crop_center(&canvas, ADAPTIVE_SIDE, SIDE))
}

fn fill_rgba(side: u32, argb: u32) -> Vec<u8> {
    let color = [
        ((argb >> 16) & 0xff) as u8,
        ((argb >> 8) & 0xff) as u8,
        (argb & 0xff) as u8,
        ((argb >> 24) & 0xff) as u8,
    ];
    let mut out = Vec::with_capacity((side * side * 4) as usize);
    for _ in 0..side * side {
        out.extend_from_slice(&color);
    }
    out
}

fn decode_raster(bytes: &[u8], side: u32) -> Option<Vec<u8>> {
    let picture = image::load_from_memory(bytes).ok()?;
    let picture = picture.resize_exact(side, side, FilterType::Triangle).to_rgba8();
    Some(picture.into_raw())
}

fn crop_center(source: &[u8], from: u32, to: u32) -> Vec<u8> {
    let offset = (from.saturating_sub(to)) / 2;
    let mut out = Vec::with_capacity((to * to * 4) as usize);
    for y in 0..to {
        let start = (((y + offset) * from + offset) * 4) as usize;
        out.extend_from_slice(&source[start..start + (to * 4) as usize]);
    }
    out
}

/// Lay a straight-alpha RGBA layer over another.
fn over(dst: &mut [u8], src: &[u8]) {
    for (d, s) in dst.as_chunks_mut::<4>().0.iter_mut().zip(src.as_chunks::<4>().0) {
        let sa = s[3] as u32;
        if sa == 0 {
            continue;
        }
        let da = d[3] as u32;
        let out_a = sa + (da * (255 - sa) + 127) / 255;
        if out_a == 0 {
            continue;
        }
        for k in 0..3 {
            let sc = s[k] as u32 * sa;
            let dc = d[k] as u32 * da * (255 - sa) / 255;
            d[k] = ((sc + dc + out_a / 2) / out_a).min(255) as u8;
        }
        d[3] = out_a as u8;
    }
}

// ---------------------------------------------------------------------------
// Turning a manifest icon reference into drawables.

fn sources_for_value(zip: &mut ZipArchive<File>, table: Option<&ResourceTable>, value: &Val, depth: u32) -> Vec<Source> {
    if depth > 8 {
        return Vec::new();
    }
    match value {
        Val::Ref(id) => table.map(|t| sources_for_id(zip, Some(t), *id, depth + 1)).unwrap_or_default(),
        Val::Str(path) => source_for_path(zip, table, path, depth + 1),
        Val::Color(color) => vec![Source::Color(*color)],
        Val::Int(value) => vec![Source::Color(*value as u32)],
        _ => Vec::new(),
    }
}

fn sources_for_id(zip: &mut ZipArchive<File>, table: Option<&ResourceTable>, id: u32, depth: u32) -> Vec<Source> {
    if depth > 8 {
        return Vec::new();
    }
    let Some(table) = table else { return Vec::new() };
    let mut sources = Vec::new();
    for (_, value) in table.candidates(id) {
        match value {
            ResValue::Str(index) => {
                if let Some(path) = table.string(index) {
                    sources.extend(source_for_path(zip, Some(table), path, depth + 1));
                }
            }
            ResValue::Ref(id) => sources.extend(sources_for_id(zip, Some(table), id, depth + 1)),
            ResValue::Color(color) => sources.push(Source::Color(color)),
            ResValue::Int(value) => sources.push(Source::Color(value as u32)),
            ResValue::None => {}
        }
    }
    sources
}

fn source_for_path(zip: &mut ZipArchive<File>, table: Option<&ResourceTable>, path: &str, depth: u32) -> Vec<Source> {
    if depth > 8 {
        return Vec::new();
    }
    let path = path.trim_start_matches('/');
    let Some(bytes) = zip_bytes(zip, path) else { return Vec::new() };
    if path.to_ascii_lowercase().ends_with(".xml") || bytes.starts_with(&[0x03, 0x00]) {
        let Some(root) = parse_axml(&bytes) else { return Vec::new() };
        decode_node(zip, table, &root, depth + 1)
    } else {
        vec![Source::Raster(bytes)]
    }
}

fn decode_node(zip: &mut ZipArchive<File>, table: Option<&ResourceTable>, node: &Node, depth: u32) -> Vec<Source> {
    if depth > 8 {
        return Vec::new();
    }
    match node.name.as_str() {
        "vector" => vector_from_node(node, table).map(Source::Vector).into_iter().collect(),
        "adaptive-icon" => {
            let child = |name: &str| node.child(name);
            let mut drawable = |child: Option<&Node>| -> Vec<Source> {
                child
                    .and_then(|n| n.attr("drawable"))
                    .map(|v| sources_for_value(zip, table, v, depth + 1))
                    .unwrap_or_default()
            };
            let background = drawable(child("background"));
            let foreground = drawable(child("foreground"));
            if background.is_empty() && foreground.is_empty() {
                Vec::new()
            } else {
                vec![Source::Adaptive { background, foreground }]
            }
        }
        "bitmap" => node
            .attr("src")
            .map(|v| sources_for_value(zip, table, v, depth + 1))
            .unwrap_or_default(),
        "inset" | "layer-list" | "selector" | "scale" | "rotate" | "level-list" | "transition" => {
            if let Some(value) = node.attr("drawable").or_else(|| node.attr("src")) {
                return sources_for_value(zip, table, value, depth + 1);
            }
            for child in &node.children {
                let sources = decode_node(zip, table, child, depth + 1);
                if !sources.is_empty() {
                    return sources;
                }
            }
            Vec::new()
        }
        _ => {
            for child in &node.children {
                let sources = decode_node(zip, table, child, depth + 1);
                if !sources.is_empty() {
                    return sources;
                }
            }
            Vec::new()
        }
    }
}

// ---------------------------------------------------------------------------
// The binary XML (AXML) the APK's manifest and drawables are compiled to.

#[derive(Clone, Debug)]
struct Node {
    name: String,
    attrs: Vec<(String, Val)>,
    children: Vec<Node>,
}

impl Node {
    fn attr(&self, name: &str) -> Option<&Val> {
        self.attrs.iter().find(|(key, _)| key == name).map(|(_, value)| value)
    }

    fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|child| child.name == name)
    }

    fn float(&self, name: &str) -> Option<f32> {
        match self.attr(name)? {
            Val::Float(value) => Some(*value),
            Val::Int(value) => Some(*value as f32),
            Val::Ref(_) | Val::Color(_) | Val::Str(_) | Val::Bool => None,
            Val::Other => None,
        }
    }

    fn int(&self, name: &str) -> Option<i32> {
        match self.attr(name)? {
            Val::Int(value) => Some(*value),
            Val::Float(value) => Some(*value as i32),
            _ => None,
        }
    }

    fn string(&self, name: &str) -> Option<&str> {
        match self.attr(name)? {
            Val::Str(text) => Some(text),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
enum Val {
    Str(String),
    Ref(u32),
    Color(u32),
    Float(f32),
    Int(i32),
    Bool,
    Other,
}

fn find_node<'a>(node: &'a Node, name: &str) -> Option<&'a Node> {
    if node.name == name {
        return Some(node);
    }
    node.children.iter().find_map(|child| find_node(child, name))
}

fn parse_axml(bytes: &[u8]) -> Option<Node> {
    let (strings, pool_size) = read_strings(bytes, 8)?;
    let mut at = 8usize.checked_add(pool_size)?;
    let mut stack: Vec<Node> = Vec::new();
    let mut root: Option<Node> = None;
    while at + 8 <= bytes.len() {
        let kind = u16_at(bytes, at)?;
        let header = u16_at(bytes, at + 2)? as usize;
        let size = u32_at(bytes, at + 4)? as usize;
        if size < 8 || at + size > bytes.len() {
            break;
        }
        match kind {
            0x0102 => {
                let header_base = at.checked_add(header)?;
                let name = strings.get(u32_at(bytes, header_base + 4)? as usize)?.clone();
                let attr_start = u16_at(bytes, header_base + 8)? as usize;
                let attr_size = u16_at(bytes, header_base + 10)? as usize;
                let attr_count = u16_at(bytes, header_base + 12)? as usize;
                let attrs_at = header_base.checked_add(attr_start)?;
                let mut attrs = Vec::new();
                for k in 0..attr_count {
                    let attribute = attrs_at.checked_add(k.checked_mul(attr_size)?)?;
                    if attribute + 20 > bytes.len() {
                        break;
                    }
                    let name = strings.get(u32_at(bytes, attribute + 4)? as usize)?.clone();
                    let raw = u32_at(bytes, attribute + 8)?;
                    let dtype = *bytes.get(attribute + 15)?;
                    let data = u32_at(bytes, attribute + 16)?;
                    let value = match dtype {
                        0x01 | 0x07 => Val::Ref(data),
                        0x03 => strings.get(data as usize).cloned().map(Val::Str).unwrap_or(Val::Other),
                        0x04 => Val::Float(f32::from_bits(data)),
                        0x10 | 0x11 => Val::Int(data as i32),
                        0x12 => Val::Bool,
                        0x1c..=0x1f => Val::Color(color_argb(dtype, data)),
                        _ => Val::Other,
                    };
                    let value = if matches!(value, Val::Other) && raw != u32::MAX {
                        strings.get(raw as usize).cloned().map(Val::Str).unwrap_or(value)
                    } else {
                        value
                    };
                    attrs.push((name, value));
                }
                stack.push(Node { name, attrs, children: Vec::new() });
            }
            0x0103 => {
                let node = stack.pop()?;
                if let Some(parent) = stack.last_mut() {
                    parent.children.push(node);
                } else if root.is_none() {
                    root = Some(node);
                }
            }
            _ => {}
        }
        at += size;
    }
    while let Some(node) = stack.pop() {
        if let Some(parent) = stack.last_mut() {
            parent.children.push(node);
        } else if root.is_none() {
            root = Some(node);
        }
    }
    root
}

fn color_argb(dtype: u8, data: u32) -> u32 {
    match dtype {
        0x1c => data,
        0x1d => {
            if data >> 24 != 0 {
                data
            } else {
                0xff00_0000 | data
            }
        }
        0x1e => {
            let a = (data >> 24) & 0xf;
            let r = (data >> 16) & 0xf;
            let g = (data >> 8) & 0xf;
            let b = data & 0xf;
            (a * 17) << 24 | (r * 17) << 16 | (g * 17) << 8 | (b * 17)
        }
        0x1f => {
            let r = (data >> 16) & 0xf;
            let g = (data >> 8) & 0xf;
            let b = data & 0xf;
            0xff00_0000 | (r * 17) << 16 | (g * 17) << 8 | (b * 17)
        }
        _ => data,
    }
}

fn read_strings(bytes: &[u8], at: usize) -> Option<(Vec<String>, usize)> {
    if u16_at(bytes, at)? != 1 {
        return None;
    }
    let header = u16_at(bytes, at + 2)? as usize;
    let size = u32_at(bytes, at + 4)? as usize;
    let count = u32_at(bytes, at + 8)? as usize;
    let flags = u32_at(bytes, at + 16)?;
    let strings_start = u32_at(bytes, at + 20)? as usize;
    let utf8 = flags & 0x100 != 0;
    let mut strings = Vec::with_capacity(count);
    for i in 0..count {
        let offset = u32_at(bytes, at + header + i * 4)? as usize;
        let mut cursor = at.checked_add(strings_start)?.checked_add(offset)?;
        if utf8 {
            let (_, next) = read_len8(bytes, cursor)?;
            cursor = next;
            let (length, next) = read_len8(bytes, cursor)?;
            cursor = next;
            let end = cursor.checked_add(length)?;
            let text = bytes.get(cursor..end)?;
            strings.push(String::from_utf8_lossy(text).into_owned());
        } else {
            let (length, next) = read_len16(bytes, cursor)?;
            cursor = next;
            let end = cursor.checked_add(length * 2)?;
            let text = bytes.get(cursor..end)?;
            strings.push(String::from_utf16_lossy(&text.as_chunks::<2>().0.iter().map(|pair| u16::from_le_bytes(*pair)).collect::<Vec<_>>()));
        }
    }
    Some((strings, size))
}

fn read_len8(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    let first = *bytes.get(at)? as usize;
    if first & 0x80 == 0 {
        Some((first, at + 1))
    } else {
        let second = *bytes.get(at + 1)? as usize;
        Some((((first & 0x7f) << 8) | second, at + 2))
    }
}

fn read_len16(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    let first = u16_at(bytes, at)? as usize;
    if first & 0x8000 == 0 {
        Some((first, at + 2))
    } else {
        let second = u16_at(bytes, at + 2)? as usize;
        Some((((first & 0x7fff) << 16) | second, at + 4))
    }
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(bytes.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

// ---------------------------------------------------------------------------
// The APK's resources.arsc: which file or colour a resource id names.

#[derive(Clone, Debug)]
struct ResourceTable {
    data: Vec<u8>,
    strings: Vec<String>,
    packages: Vec<ResourcePackage>,
}

#[derive(Clone, Debug)]
struct ResourcePackage {
    id: u32,
    types: Vec<TypeChunk>,
}

#[derive(Clone, Debug)]
struct TypeChunk {
    at: usize,
    header: usize,
    id: u8,
    flags: u8,
    count: u32,
    entries_start: usize,
    config: Config,
}

#[derive(Clone, Copy, Debug)]
struct Config {
    sdk: u16,
    density: u16,
    default_variant: bool,
}

#[derive(Clone, Copy, Debug)]
enum ResValue {
    Str(usize),
    Ref(u32),
    Color(u32),
    Int(i32),
    None,
}

impl ResourceTable {
    fn parse(data: Vec<u8>) -> Option<Self> {
        let root_header = u16_at(&data, 2)? as usize;
        let mut global = None;
        let mut package_offsets = Vec::new();
        let mut at = root_header;
        while at + 8 <= data.len() {
            let kind = u16_at(&data, at)?;
            let size = u32_at(&data, at + 4)? as usize;
            if size < 8 || at + size > data.len() {
                break;
            }
            if kind == 1 && global.is_none() {
                global = read_strings(&data, at).map(|(strings, _)| strings);
            }
            if kind == 0x0200 {
                package_offsets.push(at);
            }
            at += size;
        }
        let strings = global?;
        let mut packages = Vec::new();
        for offset in package_offsets {
            let id = u32_at(&data, offset + 8)?;
            let header = u16_at(&data, offset + 2)? as usize;
            let size = u32_at(&data, offset + 4)? as usize;
            let mut types = Vec::new();
            let mut at = offset.checked_add(header)?;
            let end = offset.checked_add(size)?.min(data.len());
            while at + 8 <= end {
                let kind = u16_at(&data, at)?;
                let chunk_header = u16_at(&data, at + 2)? as usize;
                let chunk_size = u32_at(&data, at + 4)? as usize;
                if chunk_size < 8 || at + chunk_size > end {
                    break;
                }
                if kind == 0x0201 {
                    let config_at = at.checked_add(20)?;
                    let config_size = u32_at(&data, config_at)? as usize;
                    let density = if config_size >= 16 { u16_at(&data, config_at + 14)? } else { 0 };
                    let sdk = if config_size >= 26 { u16_at(&data, config_at + 24)? } else { 0 };
                    let default_variant = config_size < 12
                        || data[config_at + 8..config_at + 12].iter().all(|&byte| byte == 0);
                    let ui_mode = if config_size >= 30 { data[config_at + 29] } else { 0 };
                    types.push(TypeChunk {
                        at,
                        header: chunk_header,
                        id: data[at + 8],
                        flags: data[at + 9],
                        count: u32_at(&data, at + 12)?,
                        entries_start: u32_at(&data, at + 16)? as usize,
                        config: Config { sdk, density, default_variant: default_variant && ui_mode & 0x30 == 0 },
                    });
                }
                at += chunk_size;
            }
            packages.push(ResourcePackage { id, types });
        }
        Some(ResourceTable { data, strings, packages })
    }

    fn string(&self, index: usize) -> Option<&str> {
        self.strings.get(index).map(String::as_str)
    }

    fn candidates(&self, id: u32) -> Vec<(Config, ResValue)> {
        let package_id = id >> 24;
        let type_id = ((id >> 16) & 0xff) as u8;
        let entry = (id & 0xffff) as u16;
        let Some(package) = self.packages.iter().find(|package| package.id == package_id) else { return Vec::new() };
        let mut found: Vec<(Config, ResValue)> = package
            .types
            .iter()
            .filter(|chunk| chunk.id == type_id)
            .filter_map(|chunk| self.entry(chunk, entry).map(|value| (chunk.config, value)))
            .collect();
        if found.iter().any(|(config, _)| config.sdk <= TARGET_API) {
            found.retain(|(config, _)| config.sdk <= TARGET_API);
        }
        found.sort_by_key(|(config, _)| {
            std::cmp::Reverse((
                config.default_variant,
                config.sdk,
                if config.density == 0xfffe { 1000 } else if config.density == 0xffff { 0 } else { config.density },
            ))
        });
        found
    }

    fn entry(&self, chunk: &TypeChunk, entry: u16) -> Option<ResValue> {
        let base = chunk.at;
        let header = chunk.header;
        let entries_start = chunk.entries_start;
        let offset = if chunk.flags & 0x01 != 0 {
            let mut found = None;
            for i in 0..chunk.count as usize {
                let pair = base.checked_add(header)?.checked_add(i.checked_mul(4)?)?;
                if u16_at(&self.data, pair)? == entry {
                    found = Some(u16_at(&self.data, pair + 2)? as usize * 4);
                    break;
                }
            }
            found?
        } else if chunk.flags & 0x02 != 0 {
            if entry as u32 >= chunk.count {
                return None;
            }
            let offset = u16_at(&self.data, base.checked_add(header)?.checked_add(entry as usize * 2)?)?;
            if offset == 0xffff {
                return None;
            }
            offset as usize * 4
        } else {
            if entry as u32 >= chunk.count {
                return None;
            }
            let offset = u32_at(&self.data, base.checked_add(header)?.checked_add(entry as usize * 4)?)?;
            if offset == 0xffff_ffff {
                return None;
            }
            offset as usize
        };
        let start = base.checked_add(entries_start)?.checked_add(offset)?;
        let size = u16_at(&self.data, start)? as usize;
        let flags = u16_at(&self.data, start + 2)?;
        if size < 8 || flags & 0x0001 != 0 {
            return None;
        }
        let value_at = start.checked_add(size)?;
        let dtype = *self.data.get(value_at + 3)?;
        let value = u32_at(&self.data, value_at + 4)?;
        Some(match dtype {
            0x03 => ResValue::Str(value as usize),
            0x01 | 0x07 => ResValue::Ref(value),
            0x1c..=0x1f => ResValue::Color(color_argb(dtype, value)),
            0x10 | 0x11 => ResValue::Int(value as i32),
            _ => ResValue::None,
        })
    }
}

// ---------------------------------------------------------------------------
// VectorDrawable, including the group transforms and flat colours the
// adaptive icons use.

#[derive(Clone, Debug)]
struct VectorDrawable {
    viewport_w: f32,
    viewport_h: f32,
    paths: Vec<VectorPath>,
}

#[derive(Clone, Debug)]
struct VectorPath {
    transform: Transform,
    data: String,
    fill: Option<u32>,
    stroke: Option<u32>,
    stroke_width: f32,
    even_odd: bool,
    fill_alpha: f32,
    stroke_alpha: f32,
    cap: LineCap,
    join: LineJoin,
}

#[derive(Clone, Copy, Debug)]
struct Affine {
    sx: f32,
    kx: f32,
    ky: f32,
    sy: f32,
    tx: f32,
    ty: f32,
}

impl Affine {
    fn identity() -> Self {
        Affine { sx: 1.0, kx: 0.0, ky: 0.0, sy: 1.0, tx: 0.0, ty: 0.0 }
    }

    fn translate(tx: f32, ty: f32) -> Self {
        Affine { sx: 1.0, kx: 0.0, ky: 0.0, sy: 1.0, tx, ty }
    }

    fn scale(sx: f32, sy: f32) -> Self {
        Affine { sx, kx: 0.0, ky: 0.0, sy, tx: 0.0, ty: 0.0 }
    }

    fn rotate(degrees: f32) -> Self {
        let angle = degrees.to_radians();
        let (sin, cos) = angle.sin_cos();
        Affine { sx: cos, kx: -sin, ky: sin, sy: cos, tx: 0.0, ty: 0.0 }
    }

    fn mul(self, other: Self) -> Self {
        Affine {
            sx: self.sx * other.sx + self.kx * other.ky,
            kx: self.sx * other.kx + self.kx * other.sy,
            ky: self.ky * other.sx + self.sy * other.ky,
            sy: self.ky * other.kx + self.sy * other.sy,
            tx: self.sx * other.tx + self.kx * other.ty + self.tx,
            ty: self.ky * other.tx + self.sy * other.ty + self.ty,
        }
    }

    fn to_transform(self) -> Transform {
        Transform::from_row(self.sx, self.ky, self.kx, self.sy, self.tx, self.ty)
    }
}

fn vector_from_node(node: &Node, table: Option<&ResourceTable>) -> Option<VectorDrawable> {
    let viewport_w = node.float("viewportWidth").filter(|w| *w > 0.0).unwrap_or(24.0);
    let viewport_h = node.float("viewportHeight").filter(|h| *h > 0.0).unwrap_or(24.0);
    let mut paths = Vec::new();
    collect_paths(node, Affine::identity(), table, &mut paths);
    if paths.is_empty() {
        return None;
    }
    Some(VectorDrawable { viewport_w, viewport_h, paths })
}

fn collect_paths(node: &Node, parent: Affine, table: Option<&ResourceTable>, out: &mut Vec<VectorPath>) {
    for child in &node.children {
        match child.name.as_str() {
            "group" => {
                let scale_x = child.float("scaleX").unwrap_or(1.0);
                let scale_y = child.float("scaleY").unwrap_or(1.0);
                let translate_x = child.float("translateX").unwrap_or(0.0);
                let translate_y = child.float("translateY").unwrap_or(0.0);
                let rotation = child.float("rotation").unwrap_or(0.0);
                let pivot_x = child.float("pivotX").unwrap_or(0.0);
                let pivot_y = child.float("pivotY").unwrap_or(0.0);
                let group = Affine::translate(translate_x + pivot_x, translate_y + pivot_y)
                    .mul(Affine::rotate(rotation))
                    .mul(Affine::scale(scale_x, scale_y))
                    .mul(Affine::translate(-pivot_x, -pivot_y));
                collect_paths(child, parent.mul(group), table, out);
            }
            "path" => {
                let Some(data) = child.string("pathData") else { continue };
                if data.trim().is_empty() {
                    continue;
                }
                let fill = child.attr("fillColor").and_then(|value| color_of(table, value, 0));
                let stroke = child.attr("strokeColor").and_then(|value| color_of(table, value, 0));
                out.push(VectorPath {
                    transform: parent.to_transform(),
                    data: data.to_string(),
                    fill,
                    stroke,
                    stroke_width: child.float("strokeWidth").unwrap_or(0.0),
                    even_odd: child.int("fillType").unwrap_or(0) == 1,
                    fill_alpha: child.float("fillAlpha").unwrap_or(1.0).clamp(0.0, 1.0),
                    stroke_alpha: child.float("strokeAlpha").unwrap_or(1.0).clamp(0.0, 1.0),
                    cap: match child.int("strokeLineCap").unwrap_or(0) {
                        1 => LineCap::Round,
                        2 => LineCap::Square,
                        _ => LineCap::Butt,
                    },
                    join: match child.int("strokeLineJoin").unwrap_or(0) {
                        1 => LineJoin::Round,
                        2 => LineJoin::Bevel,
                        _ => LineJoin::Miter,
                    },
                });
            }
            _ => {}
        }
    }
}

fn color_of(table: Option<&ResourceTable>, value: &Val, depth: u32) -> Option<u32> {
    if depth > 8 {
        return None;
    }
    match value {
        Val::Color(color) => Some(*color),
        Val::Int(value) => Some(*value as u32),
        Val::Ref(id) => table.and_then(|table| color_from_id(table, *id, depth + 1)),
        Val::Str(text) => parse_color(text),
        _ => None,
    }
}

fn color_from_id(table: &ResourceTable, id: u32, depth: u32) -> Option<u32> {
    if depth > 8 {
        return None;
    }
    for (_, value) in table.candidates(id) {
        let color = match value {
            ResValue::Color(color) => Some(color),
            ResValue::Int(value) => Some(value as u32),
            ResValue::Ref(id) => color_from_id(table, id, depth + 1),
            ResValue::Str(index) => table.string(index).and_then(parse_color),
            ResValue::None => None,
        };
        if let Some(color) = color {
            return Some(color);
        }
    }
    None
}

fn parse_color(text: &str) -> Option<u32> {
    let hex = text.strip_prefix('#')?;
    let value = u32::from_str_radix(hex, 16).ok()?;
    Some(match hex.len() {
        3 => {
            let r = (value >> 8) & 0xf;
            let g = (value >> 4) & 0xf;
            let b = value & 0xf;
            0xff00_0000 | (r * 17) << 16 | (g * 17) << 8 | (b * 17)
        }
        4 => {
            let a = (value >> 12) & 0xf;
            let r = (value >> 8) & 0xf;
            let g = (value >> 4) & 0xf;
            let b = value & 0xf;
            (a * 17) << 24 | (r * 17) << 16 | (g * 17) << 8 | (b * 17)
        }
        6 => 0xff00_0000 | value,
        8 => value,
        _ => return None,
    })
}

fn render_vector(vector: &VectorDrawable, side: u32) -> Vec<u8> {
    let mut pixmap = Pixmap::new(side, side).expect("an icon's square holds pixels");
    let base = Affine::scale(side as f32 / vector.viewport_w, side as f32 / vector.viewport_h);
    for path in &vector.paths {
        let Some(geometry) = path_geometry(&path.data) else { continue };
        let transform = base.mul(affine_from_transform(path.transform)).to_transform();
        if let Some(fill) = path.fill {
            let (r, g, b, a) = split_color(fill, path.fill_alpha);
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(r, g, b, a));
            paint.anti_alias = true;
            let rule = if path.even_odd { FillRule::EvenOdd } else { FillRule::Winding };
            pixmap.fill_path(&geometry, &paint, rule, transform, None);
        }
        if let Some(stroke) = path.stroke {
            if path.stroke_width <= 0.0 {
                continue;
            }
            let (r, g, b, a) = split_color(stroke, path.stroke_alpha);
            let mut paint = Paint::default();
            paint.set_color(Color::from_rgba8(r, g, b, a));
            paint.anti_alias = true;
            let stroke = Stroke {
                width: path.stroke_width,
                line_cap: path.cap,
                line_join: path.join,
                ..Stroke::default()
            };
            pixmap.stroke_path(&geometry, &paint, &stroke, transform, None);
        }
    }
    let mut out = Vec::with_capacity((side * side * 4) as usize);
    for pixel in pixmap.pixels() {
        let color = pixel.demultiply();
        out.extend_from_slice(&[color.red(), color.green(), color.blue(), color.alpha()]);
    }
    out
}

fn affine_from_transform(transform: Transform) -> Affine {
    Affine { sx: transform.sx, kx: transform.kx, ky: transform.ky, sy: transform.sy, tx: transform.tx, ty: transform.ty }
}

fn split_color(argb: u32, alpha: f32) -> (u8, u8, u8, u8) {
    let alpha = ((argb >> 24) as f32 * alpha.clamp(0.0, 1.0)).round().min(255.0) as u8;
    (((argb >> 16) & 0xff) as u8, ((argb >> 8) & 0xff) as u8, (argb & 0xff) as u8, alpha)
}

fn path_geometry(data: &str) -> Option<tiny_skia::Path> {
    let mut builder = PathBuilder::new();
    for segment in SimplifyingPathParser::from(data) {
        match segment.ok()? {
            SimplePathSegment::MoveTo { x, y } => builder.move_to(x as f32, y as f32),
            SimplePathSegment::LineTo { x, y } => builder.line_to(x as f32, y as f32),
            SimplePathSegment::Quadratic { x1, y1, x, y } => builder.quad_to(x1 as f32, y1 as f32, x as f32, y as f32),
            SimplePathSegment::CurveTo { x1, y1, x2, y2, x, y } => {
                builder.cubic_to(x1 as f32, y1 as f32, x2 as f32, y2 as f32, x as f32, y as f32);
            }
            SimplePathSegment::ClosePath => builder.close(),
        }
    }
    builder.finish()
}

fn zip_bytes(zip: &mut ZipArchive<File>, name: &str) -> Option<Vec<u8>> {
    let mut entry = zip.by_name(name).ok()?;
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;
    use std::io::Cursor;
    use tiny_skia::Transform;

    fn solid_icon(rgba: [u8; 4]) -> AppIcon {
        let mut pixels = Vec::new();
        for _ in 0..4 {
            pixels.extend_from_slice(&rgba);
        }
        AppIcon { side: 2, rgba: pixels }
    }

    #[test]
    fn an_application_icon_is_painted_in_its_round_icon_box() {
        let theme = Theme::light(1200, 2608, 3.0);
        let mut canvas = Canvas::new(theme.m.w, 200);
        canvas.clear(Rgba::rgb(0, 0, 0));
        let icon = solid_icon([255, 0, 0, 255]);
        icon.paint(&mut canvas, &theme, 0.0, 0.0);
        let at = |x: u32, y: u32| -> [u8; 4] {
            let start = ((y * canvas.w + x) * 4) as usize;
            canvas.data[start..start + 4].try_into().unwrap()
        };
        let side = theme.m.icon.ceil() as u32;
        assert_eq!(at(side / 2, side / 2), [255, 0, 0, 255], "the application's own icon is in the middle");
        assert_eq!(at(0, 0), [0, 0, 0, 255], "its corners are cut to the round box");
    }

    #[test]
    fn an_apk_icon_is_read_through_its_manifest_and_resource_table() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/app-icon.apk");
        let icon = AppIcon::from_apk(&path).expect("the fixture declares an icon");
        assert_eq!(icon.side, SIDE as u16);
        let at = |x: usize, y: usize| -> [u8; 4] {
            let start = (y * SIDE as usize + x) * 4;
            icon.rgba[start..start + 4].try_into().unwrap()
        };
        assert_eq!(at(SIDE as usize / 2, SIDE as usize / 2), [230, 40, 40, 255], "the APK's own raster icon is returned");
        assert_eq!(at(0, 0)[3], 0, "and its transparent corner is kept");
    }

    #[test]
    fn an_apk_name_is_read_from_a_literal_label() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/app-label.apk");
        let meta = read_apk(&path);
        assert_eq!(meta.label.as_deref(), Some("Sample App"));
        assert!(meta.icon.is_none(), "the fixture has no icon");
    }

    #[test]
    fn an_apk_name_is_read_through_its_resource_table() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/app-label-res.apk");
        let meta = read_apk(&path);
        assert_eq!(meta.label.as_deref(), Some("res/icon.png"), "the resource id is looked up");
        assert!(meta.icon.is_none(), "the fixture has no icon");
    }

    #[test]
    fn a_list_row_draws_the_applications_own_icon() {
        let theme = Theme::light(1200, 2608, 3.0);
        let fonts = crate::font::bundled();
        let mut canvas = Canvas::new(theme.m.w, 200);
        canvas.clear(Rgba::rgb(0, 0, 0));
        let icon = solid_icon([255, 0, 0, 255]);
        let rows = [crate::widgets::Row::new("Test").app_icon(&icon)];
        let block = crate::widgets::list(&mut canvas, &theme, &fonts, 10.0, &rows);
        let icon_x = theme.m.margin + theme.m.inner + theme.m.icon / 2.0;
        let icon_y = block.rows[0].centre().1;
        let start = ((icon_y as u32 * canvas.w + icon_x as u32) * 4) as usize;
        assert_eq!(&canvas.data[start..start + 4], &[255, 0, 0, 255], "the row's icon comes from the app, not the generic glyph");
    }

    #[test]
    fn a_vector_drawable_becomes_pixels() {
        let vector = VectorDrawable {
            viewport_w: 2.0,
            viewport_h: 2.0,
            paths: vec![VectorPath {
                transform: Transform::identity(),
                data: "M0 0H2V2H0Z".into(),
                fill: Some(0xffff0000),
                stroke: None,
                stroke_width: 0.0,
                even_odd: false,
                fill_alpha: 1.0,
                stroke_alpha: 1.0,
                cap: LineCap::Butt,
                join: LineJoin::Miter,
            }],
        };
        let pixels = render_vector(&vector, 4);
        assert_eq!(&pixels[(4 * 2 + 2) * 4..(4 * 2 + 2) * 4 + 4], &[255, 0, 0, 255]);
    }

    #[test]
    fn a_raster_drawable_is_decoded_to_the_icon_square() {
        let image = image::RgbaImage::from_pixel(2, 2, image::Rgba([10, 20, 30, 255]));
        let mut file = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image).write_to(&mut file, image::ImageFormat::Png).unwrap();
        let pixels = decode_raster(file.get_ref(), 4).unwrap();
        assert_eq!(pixels.len(), 4 * 4 * 4);
        assert_eq!(&pixels[0..4], &[10, 20, 30, 255]);
    }

    #[test]
    fn application_icon_resource_paths_and_colours_are_read() {
        assert_eq!(color_argb(0x1c, 0x80112233), 0x80112233);
        assert_eq!(color_argb(0x1d, 0x00112233), 0xff112233);
        assert_eq!(parse_color("#abc"), Some(0xff_aabbcc));
    }
}
