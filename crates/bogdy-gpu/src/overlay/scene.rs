//! Free-positioned panels (slanted slabs, gradients, shades, the overlay's own
//! type), for the F10 settings menu and the F9 performance panel. A [`Scene`]
//! is laid out in logical units (pixels at 1080p / 100%) and rasterized on the
//! processor at the scale the output asks for, clear where nothing is drawn;
//! the card lays the result over the frame.

use super::{Picture, font};
use std::sync::OnceLock;

pub type Rgb = [u8; 3];

/// A rectangle in logical units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

pub const fn area(x: f32, y: f32, w: f32, h: f32) -> Area {
    Area { x, y, w, h }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Paint {
    Solid(Rgb),
    /// Top to bottom.
    Vertical(Rgb, Rgb),
    /// Left to right.
    Horizontal(Rgb, Rgb),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    Semibold,
    /// Slanted and condensed: a row's words.
    Bold,
    /// The same, heavier: headings and the figures that matter.
    Display,
}

/// How far a slab leans to the right for each unit of its height (12 degrees).
pub const LEAN: f32 = 0.2126;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// One piece of a [`Item::Flow`], laid left to right by its measured width.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub text: String,
    pub size: f32,
    pub weight: Weight,
    pub colour: Rgb,
}

pub fn part(text: impl Into<String>, size: f32, weight: Weight, colour: Rgb) -> Part {
    Part { text: text.into(), size, weight, colour }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    /// A parallelogram leaning by [`LEAN`]; `area` is its place at half its
    /// height, the ends lean out of it above and below.
    Slab { area: Area, paint: Paint, alpha: f32 },
    Rect { area: Area, paint: Paint, alpha: f32 },
    /// The ground of a panel at the right edge: `alpha` over most of `area`,
    /// fading out to its left and its bottom.
    Shade { area: Area, colour: Rgb, alpha: f32 },
    /// A line of text whose anchor is `(x, y)`: `y` is the capitals' middle and
    /// `x` its start, middle or end by `align`. Wider than `max` (0: never) it
    /// is drawn smaller (`shrink`), or cut with "...".
    Text { x: f32, y: f32, text: String, size: f32, weight: Weight, colour: Rgb, align: Align, max: f32, shrink: bool },
    /// Text wrapped to `width`, at most `lines` lines, `pitch` apart; `y` is
    /// the first line's middle.
    Paragraph { x: f32, y: f32, width: f32, pitch: f32, lines: usize, text: String, size: f32, colour: Rgb },
    /// Parts in a row, centred on `y`; `align` says what `x` is.
    Flow { x: f32, y: f32, align: Align, gap: f32, parts: Vec<Part> },
    /// The Morelarpvnz logo, scaled into `area` (a small embedded sprite; nothing
    /// is drawn if it cannot be loaded).
    Logo { area: Area, alpha: f32 },
}

/// A panel of items, `width` x `height` logical units, clear between them.
#[derive(Debug, Clone, PartialEq)]
pub struct Scene {
    pub width: f32,
    pub height: f32,
    pub items: Vec<Item>,
    /// The frame behind is darkened from the left (the settings menu).
    pub backdrop: bool,
}

impl Scene {
    pub fn new(width: f32, height: f32) -> Scene {
        Scene { width, height, items: Vec::new(), backdrop: false }
    }

    pub fn rect(&mut self, area: Area, paint: Paint, alpha: f32) {
        self.items.push(Item::Rect { area, paint, alpha });
    }

    pub fn slab(&mut self, area: Area, paint: Paint, alpha: f32) {
        self.items.push(Item::Slab { area, paint, alpha });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text(&mut self, x: f32, y: f32, text: impl Into<String>, size: f32, weight: Weight, colour: Rgb, align: Align) {
        self.items.push(Item::Text { x, y, text: text.into(), size, weight, colour, align, max: 0.0, shrink: false });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text_max(&mut self, x: f32, y: f32, text: impl Into<String>, size: f32, weight: Weight, colour: Rgb, max: f32) {
        self.items.push(Item::Text { x, y, text: text.into(), size, weight, colour, align: Align::Left, max, shrink: false });
    }

    /// Text drawn as much smaller as it takes to fit `max`.
    #[allow(clippy::too_many_arguments)]
    pub fn text_fit(&mut self, x: f32, y: f32, text: impl Into<String>, size: f32, weight: Weight, colour: Rgb, align: Align, max: f32) {
        self.items.push(Item::Text { x, y, text: text.into(), size, weight, colour, align, max, shrink: true });
    }

    pub fn flow(&mut self, x: f32, y: f32, align: Align, gap: f32, parts: Vec<Part>) {
        self.items.push(Item::Flow { x, y, align, gap, parts });
    }

    /// The Morelarpvnz logo in `area`.
    pub fn logo(&mut self, area: Area) {
        self.items.push(Item::Logo { area, alpha: 1.0 });
    }

    /// Every text the scene shows, joined by newlines (tests read it).
    pub fn texts(&self) -> String {
        let mut out = Vec::new();
        for item in &self.items {
            match item {
                Item::Text { text, .. } | Item::Paragraph { text, .. } => out.push(text.clone()),
                Item::Flow { parts, .. } => out.extend(parts.iter().map(|p| p.text.clone())),
                Item::Slab { .. } | Item::Rect { .. } | Item::Shade { .. } | Item::Logo { .. } => {}
            }
        }
        out.join("\n")
    }
}

/// Side of the embedded logo sprite, in pixels.
const LOGO_SIDE: usize = 128;
/// The logo as straight RGBA, `LOGO_SIDE` squared (the official artwork's black
/// ground turned into alpha by luminance).
static LOGO_RGBA: &[u8] = include_bytes!("../../assets/morelarpvnz-logo-128.rgba");

/// The logo's pixels, or `None` (logged once) if the embedded data is not the
/// size it should be: the menus then simply show no logo.
fn logo_pixels() -> Option<&'static [u8]> {
    static OK: OnceLock<bool> = OnceLock::new();
    let ok = *OK.get_or_init(|| {
        let ok = LOGO_RGBA.len() == LOGO_SIDE * LOGO_SIDE * 4;
        if !ok {
            tracing::warn!(len = LOGO_RGBA.len(), "overlay logo sprite has an unexpected size; menus drawn without it");
        }
        ok
    });
    ok.then_some(LOGO_RGBA)
}

/// The colour and coverage (0 to 1) of pixel `(dx, dy)` of a `dw` x `dh` logo:
/// the average of the source pixels it covers, weighted by their alpha.
fn sample_logo(rgba: &[u8], dw: u32, dh: u32, dx: u32, dy: u32) -> (Rgb, f32) {
    let span = |d: u32, n: u32| {
        let lo = ((d as usize * LOGO_SIDE) / n.max(1) as usize).min(LOGO_SIDE - 1);
        let hi = (((d as usize + 1) * LOGO_SIDE) / n.max(1) as usize).clamp(lo + 1, LOGO_SIDE);
        lo..hi
    };
    let (mut sum, mut weight, mut count) = ([0.0f32; 3], 0.0f32, 0.0f32);
    for sy in span(dy, dh) {
        for sx in span(dx, dw) {
            let at = (sy * LOGO_SIDE + sx) * 4;
            let a = f32::from(rgba[at + 3]) / 255.0;
            for (c, s) in sum.iter_mut().enumerate() {
                *s += f32::from(rgba[at + c]) * a;
            }
            weight += a;
            count += 1.0;
        }
    }
    if weight <= 0.0 || count <= 0.0 {
        return ([0; 3], 0.0);
    }
    (std::array::from_fn(|c| (sum[c] / weight).round().clamp(0.0, 255.0) as u8), (weight / count).clamp(0.0, 1.0))
}

/// The scale the menu's scene is drawn at on a `width` x `height` output (1 at
/// 1080p, 2 at 4K, less where it would not fit), and where its corner is: at
/// the left of the output, or of the 16:9 in the middle of a wider one.
pub(super) fn menu_place(scene: &Scene, width: u32, height: u32) -> (f32, [u32; 2]) {
    let (w, h) = (width as f32, height as f32);
    let scale = (h / scene.height).min(w / scene.width);
    let left = ((w - h * 16.0 / 9.0) / 2.0).max(0.0);
    let top = ((h - scene.height * scale) / 2.0).max(0.0);
    (scale, [left as u32, top as u32])
}

/// Colours are kept multiplied by their coverage.
struct Canvas {
    width: u32,
    height: u32,
    pixels: Vec<[u8; 4]>,
}

fn lerp<const N: usize>(a: [u8; N], b: [u8; N], t: f32) -> [u8; N] {
    std::array::from_fn(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t + 0.5) as u8)
}

impl Canvas {
    fn blend(&mut self, x: u32, y: u32, [r, g, b]: Rgb, cover: f32) {
        if cover <= 0.001 {
            return;
        }
        let (at, colour) = ((y * self.width + x) as usize, [r, g, b, 255]);
        self.pixels[at] = if cover >= 0.999 { colour } else { lerp(self.pixels[at], colour, cover) };
    }

    fn span(&self, lo: f32, hi: f32, extent: u32) -> std::ops::Range<u32> {
        (lo.floor().max(0.0) as u32).min(extent)..(hi.ceil().max(0.0) as u32).min(extent)
    }

    /// Fills the rectangle `b`, its sides leaning by `lean` around its middle
    /// row, its edges smoothed.
    fn slab(&mut self, b: (f32, f32, f32, f32), lean: f32, paint: Paint, alpha: f32) {
        let middle = (b.1 + b.3) / 2.0;
        let slope = (1.0 + lean * lean).sqrt();
        for y in self.span(b.1, b.3, self.height) {
            let py = y as f32 + 0.5;
            let tall = (b.3.min(py + 0.5) - b.1.max(py - 0.5)).clamp(0.0, 1.0);
            let shift = lean * (middle - py);
            let (left, right) = (b.0 + shift, b.2 + shift);
            for x in self.span(left - 1.0, right + 1.0, self.width) {
                let px = x as f32 + 0.5;
                let wide = ((px - left) / slope + 0.5).clamp(0.0, 1.0) + ((right - px) / slope + 0.5).clamp(0.0, 1.0) - 1.0;
                if wide <= 0.0 {
                    continue;
                }
                let colour = match paint {
                    Paint::Solid(c) => c,
                    Paint::Vertical(a, z) => lerp(a, z, ((py - b.1) / (b.3 - b.1).max(1.0)).clamp(0.0, 1.0)),
                    Paint::Horizontal(a, z) => lerp(a, z, ((px - left) / (right - left).max(1.0)).clamp(0.0, 1.0)),
                };
                self.blend(x, y, colour, wide * tall * alpha);
            }
        }
    }

    fn shade(&mut self, b: (f32, f32, f32, f32), colour: Rgb, alpha: f32) {
        let smooth = |t: f32| {
            let t = t.clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        for y in self.span(b.1, b.3, self.height) {
            let below = smooth((b.3 - y as f32 - 0.5) / ((b.3 - b.1) * 0.2).max(1.0));
            for x in self.span(b.0, b.2, self.width) {
                let beside = smooth((x as f32 + 0.5 - b.0) / ((b.2 - b.0) * 0.4).max(1.0));
                self.blend(x, y, colour, alpha * below * beside);
            }
        }
    }

    /// Draws the logo, white, over the pixel rectangle `b` (nothing under 4 pixels).
    fn logo(&mut self, b: (f32, f32, f32, f32), alpha: f32) {
        let Some(rgba) = logo_pixels() else { return };
        let (left, top) = (b.0.round() as i32, b.1.round() as i32);
        let dw = ((b.2 - b.0).round() as i32).max(0) as u32;
        let dh = ((b.3 - b.1).round() as i32).max(0) as u32;
        if dw < 4 || dh < 4 {
            return;
        }
        for dy in 0..dh {
            let y = top + dy as i32;
            if y < 0 || y >= self.height as i32 {
                continue;
            }
            for dx in 0..dw {
                let x = left + dx as i32;
                if x >= 0 && x < self.width as i32 {
                    let (_, cover) = sample_logo(rgba, dw, dh, dx, dy);
                    self.blend(x as u32, y as u32, super::theme::neon::IVORY, cover * alpha);
                }
            }
        }
    }

    /// A line of text from `x` on, its capitals' middle at `y`.
    fn write(&mut self, x: f32, y: f32, mask: &font::Mask, colour: Rgb) {
        self.mask(x.round() as i32 - mask.lead as i32, (y - mask.middle).round() as i32, mask, colour);
    }

    fn mask(&mut self, left: i32, top: i32, mask: &font::Mask, colour: Rgb) {
        for my in 0..mask.height {
            let y = top + my as i32;
            if y < 0 || y >= self.height as i32 {
                continue;
            }
            for mx in 0..mask.width {
                let x = left + mx as i32;
                if x >= 0 && x < self.width as i32 {
                    let cover = f32::from(mask.alpha[(my * mask.width + mx) as usize]) / 255.0;
                    self.blend(x as u32, y as u32, colour, cover);
                }
            }
        }
    }
}

/// A line's mask at `size` logical units times `s`.
fn line(text: &str, size: f32, weight: Weight, s: f32) -> Option<font::Mask> {
    if text.is_empty() {
        return None;
    }
    font::rasterize_line(text, (size * s).round().max(8.0) as u32, weight)
}

fn width_of(text: &str, size: f32, weight: Weight, s: f32) -> f32 {
    line(text, size, weight, s).map_or_else(
        // Without a system font nothing is drawn; keep the layout sane.
        || text.chars().count() as f32 * size * s * 0.52,
        |m| m.advance as f32,
    )
}

/// How wide a line of text is, in the scene's units.
pub fn text_width(text: &str, size: f32, weight: Weight) -> f32 {
    // Measured large: small type is fitted to whole pixels.
    width_of(text, size, weight, 2.0) / 2.0
}

/// `text` cut to `max` pixels, with "..." where cut.
fn cut(text: &str, size: f32, weight: Weight, max: f32, s: f32) -> String {
    if max <= 0.0 || width_of(text, size, weight, s) <= max {
        return text.to_owned();
    }
    let mut out: String = text.to_owned();
    while out.pop().is_some() {
        let candidate = format!("{}...", out.trim_end());
        if width_of(&candidate, size, weight, s) <= max {
            return candidate;
        }
    }
    String::new()
}

/// `text` wrapped to `max` pixels, at most `lines` lines (the last cut).
fn wrap(text: &str, size: f32, max: f32, lines: usize, s: f32) -> Vec<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    for (i, word) in words.iter().enumerate() {
        let candidate = if current.is_empty() { (*word).to_owned() } else { format!("{current} {word}") };
        if current.is_empty() || width_of(&candidate, size, Weight::Regular, s) <= max {
            current = candidate;
            continue;
        }
        if out.len() + 1 == lines {
            current = cut(&format!("{current} {}", words[i..].join(" ")), size, Weight::Regular, max, s);
            break;
        }
        out.push(std::mem::replace(&mut current, (*word).to_owned()));
    }
    if !current.is_empty() && out.len() < lines {
        out.push(current);
    }
    out
}

fn anchor(x: f32, width: f32, align: Align) -> f32 {
    match align {
        Align::Left => x,
        Align::Center => x - width / 2.0,
        Align::Right => x - width,
    }
}

/// Draws `scene` at `s` pixels to a unit.
pub(super) fn raster(scene: &Scene, s: f32) -> Picture {
    let width = ((scene.width * s).round() as u32).max(1);
    let height = ((scene.height * s).round() as u32).max(1);
    let mut canvas = Canvas { width, height, pixels: vec![[0; 4]; (width * height) as usize] };
    let bounds = |a: Area| (a.x * s, a.y * s, (a.x + a.w) * s, (a.y + a.h) * s);
    // Tops and bottoms are put on whole pixels, or thin lines look soft.
    let whole = |b: (f32, f32, f32, f32)| (b.0, b.1.round(), b.2, b.3.round().max(b.1.round() + 1.0));
    for item in &scene.items {
        match item {
            Item::Slab { area, paint, alpha } => {
                canvas.slab(whole(bounds(*area)), LEAN, *paint, *alpha);
            }
            Item::Rect { area, paint, alpha } => canvas.slab(whole(bounds(*area)), 0.0, *paint, *alpha),
            Item::Shade { area, colour, alpha } => canvas.shade(bounds(*area), *colour, *alpha),
            Item::Logo { area, alpha } => canvas.logo(bounds(*area), *alpha),
            Item::Text { x, y, text, size, weight, colour, align, max, shrink } => {
                let mut size = *size;
                let mut text = text.clone();
                if *max > 0.0 && *shrink {
                    let wide = width_of(&text, size, *weight, s);
                    size *= (max * s / wide.max(1.0)).min(1.0);
                } else {
                    text = cut(&text, size, *weight, max * s, s);
                }
                if let Some(m) = line(&text, size, *weight, s) {
                    canvas.write(anchor(x * s, m.advance as f32, *align), y * s, &m, *colour);
                }
            }
            Item::Paragraph { x, y, width, pitch, lines, text, size, colour } => {
                for (i, l) in wrap(text, *size, width * s, *lines, s).iter().enumerate() {
                    if let Some(m) = line(l, *size, Weight::Regular, s) {
                        canvas.write(x * s, (y + pitch * i as f32) * s, &m, *colour);
                    }
                }
            }
            Item::Flow { x, y, align, gap, parts } => {
                let widths: Vec<f32> = parts.iter().map(|p| width_of(&p.text, p.size, p.weight, s)).collect();
                let total: f32 = widths.iter().sum::<f32>() + gap * s * parts.len().saturating_sub(1) as f32;
                let mut at = anchor(x * s, total, *align);
                for (part, w) in parts.iter().zip(&widths) {
                    if let Some(m) = line(&part.text, part.size, part.weight, s) {
                        canvas.write(at, y * s, &m, part.colour);
                    }
                    at += w + gap * s;
                }
            }
        }
    }
    Picture { width, height, pixels: canvas.pixels }
}

/// `scene` drawn at `s` pixels to a unit, as a PNG: the tests' snapshots.
pub fn snapshot(scene: &Scene, s: f32) -> Vec<u8> {
    png(&raster(scene, s))
}

/// A PNG of `picture` (stored, not compressed), clear where it is.
fn png(picture: &Picture) -> Vec<u8> {
    fn crc(bytes: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in bytes {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    let chunk = |out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend(data);
        out.extend(&body);
        out.extend(crc(&body).to_be_bytes());
    };
    let mut raw = Vec::new();
    for row in picture.pixels.chunks(picture.width as usize) {
        raw.push(0);
        raw.extend(row.iter().flat_map(|&[r, g, b, a]| {
            let own = |v: u8| (u32::from(v) * 255 / u32::from(a.max(1))).min(255) as u8;
            [own(r), own(g), own(b), a]
        }));
    }
    let mut z = vec![0x78, 0x01];
    let blocks = raw.chunks(65535).count();
    for (i, block) in raw.chunks(65535).enumerate() {
        z.push(u8::from(i + 1 == blocks));
        z.extend((block.len() as u16).to_le_bytes());
        z.extend((!(block.len() as u16)).to_le_bytes());
        z.extend(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    let mut header = picture.width.to_be_bytes().to_vec();
    header.extend(picture.height.to_be_bytes());
    header.extend([8, 6, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_menu_scales_with_the_output_and_always_fits() {
        let scene = Scene::new(1480.0, 1080.0);
        assert_eq!(menu_place(&scene, 1920, 1080), (1.0, [0, 0]));
        assert_eq!(menu_place(&scene, 3840, 2160), (2.0, [0, 0]));
        assert_eq!(menu_place(&scene, 3440, 1440).1, [440, 0]);
        for (w, h) in [(1280, 720), (1280, 800), (1024, 768), (640, 360), (2560, 1440), (3440, 1440), (5120, 1440), (3840, 1600), (1080, 1920)] {
            let (s, [x, y]) = menu_place(&scene, w, h);
            assert!(x as f32 + scene.width * s <= w as f32 + 0.5 && y as f32 + scene.height * s <= h as f32 + 0.5, "{w}x{h}: {s}");
        }
    }

    #[test]
    fn the_logo_sprite_is_the_size_it_says_and_has_a_shape() {
        assert_eq!(LOGO_RGBA.len(), LOGO_SIDE * LOGO_SIDE * 4);
        assert!(logo_pixels().is_some());
        // The corners (outside the mark) are clear; a good part of the
        // sprite is visible.
        let (_, corner) = sample_logo(LOGO_RGBA, 64, 64, 0, 0);
        assert!(corner < 0.05, "{corner}");
        let visible = LOGO_RGBA.chunks_exact(4).filter(|p| p[3] > 128).count();
        assert!(visible > LOGO_SIDE * LOGO_SIDE / 10, "{visible}");
    }

    #[test]
    fn sampling_never_reads_outside_the_sprite() {
        for (dw, dh) in [(4u32, 4u32), (56, 56), (127, 129), (128, 128), (300, 300)] {
            for (dx, dy) in [(0, 0), (dw - 1, dh - 1), (dw / 2, dh / 2)] {
                let (_, cover) = sample_logo(LOGO_RGBA, dw, dh, dx, dy);
                assert!((0.0..=1.0).contains(&cover));
            }
        }
        // A fully clear sprite covers nothing.
        let clear = vec![0u8; LOGO_SIDE * LOGO_SIDE * 4];
        assert_eq!(sample_logo(&clear, 32, 32, 5, 5).1, 0.0);
    }

    #[test]
    fn a_logo_changes_only_its_own_area() {
        let blank = raster(&Scene::new(100.0, 100.0), 1.0);
        let mut scene = Scene::new(100.0, 100.0);
        scene.logo(area(20.0, 20.0, 40.0, 40.0));
        let drawn = raster(&scene, 1.0);
        let mut changed = 0;
        for y in 0..100u32 {
            for x in 0..100u32 {
                let at = (y * 100 + x) as usize;
                if drawn.pixels[at] != blank.pixels[at] {
                    changed += 1;
                    assert!((20..60).contains(&x) && (20..60).contains(&y), "{x},{y}");
                }
            }
        }
        assert!(changed > 100, "{changed}");
        // Too small to read, or partly off the scene: no panic.
        let mut scene = Scene::new(100.0, 100.0);
        scene.logo(area(10.0, 10.0, 2.0, 2.0));
        scene.logo(area(90.0, 90.0, 40.0, 40.0));
        scene.logo(area(-30.0, -30.0, 40.0, 40.0));
        let _ = raster(&scene, 1.0);
    }

    #[test]
    fn slabs_lean_and_leave_the_rest_clear() {
        let mut scene = Scene::new(100.0, 60.0);
        scene.slab(area(20.0, 10.0, 60.0, 40.0), Paint::Solid([255, 0, 0]), 1.0);
        let p = raster(&scene, 1.0);
        let at = |x: u32, y: u32| p.pixels[(y * p.width + x) as usize];
        assert_eq!(at(50, 30), [255, 0, 0, 255]);
        // The top reaches out to the right, the bottom to the left.
        assert_eq!((at(82, 10)[3], at(82, 49)[3]), (255, 0));
        assert_eq!((at(17, 10)[3], at(17, 49)[3]), (0, 255));
        assert_eq!((at(50, 9), at(50, 50)), ([0; 4], [0; 4]));
    }

    #[test]
    fn coverage_adds_up_and_colours_never_exceed_it() {
        let mut scene = Scene::new(200.0, 80.0);
        scene.items.push(Item::Shade { area: area(0.0, 0.0, 200.0, 80.0), colour: [9, 7, 14], alpha: 0.86 });
        scene.slab(area(20.0, 10.0, 160.0, 40.0), Paint::Horizontal([255, 90, 60], [255, 61, 139]), 0.5);
        scene.text_fit(24.0, 30.0, "MORELARPVNZ", 40.0, Weight::Display, [255; 3], Align::Left, 150.0);
        for scale in [0.5, 0.75, 1.0, 1.333, 2.0] {
            let p = raster(&scene, scale);
            assert!(p.pixels.iter().all(|&[r, g, b, a]| r.max(g).max(b) <= a));
        }
    }

    #[test]
    fn text_shrinks_to_its_room_and_is_measured_in_units() {
        let wide = text_width("ULTRA QUALITY", 40.0, Weight::Display);
        assert!(wide > 100.0);
        let mut scene = Scene::new(300.0, 60.0);
        scene.text_fit(10.0, 30.0, "ULTRA QUALITY", 40.0, Weight::Display, [255; 3], Align::Left, wide / 2.0);
        let p = raster(&scene, 1.0);
        let last = (0..p.width).rev().find(|&x| (0..p.height).any(|y| p.pixels[(y * p.width + x) as usize][3] > 64)).unwrap();
        assert!((last as f32) < 10.0 + wide / 2.0 + 12.0, "{last}");
    }
}
