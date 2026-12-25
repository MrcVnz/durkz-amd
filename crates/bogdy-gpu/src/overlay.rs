//! Panels of text the layer draws over the frame it presents: the settings
//! menu (`bogdy_hle::settings`) in the middle, the performance panel
//! ([`perf`]) in the top right corner, and the pipelines' progress
//! (`crate::pipeline`) in the middle of the top, each shown and hidden on
//! its own.
//! Drawn on the host side, at the output size, after the title's frame is
//! copied into the swap chain's buffer.
//!
//! A panel is drawn into pixels on the processor once per change of its
//! content, into an upload buffer of its own, and each present while it shows
//! blends that buffer over the back buffer (one small draw, `copy`), on either
//! path a picture reaches the swap chain by (`Host::present`, and frame
//! generation's own presents). The buffer never changes once it is drawn, so
//! lists of any queue may read it at once. With none shown, the present reads
//! one flag and nothing else is done; nothing runs on the recording threads.
//! The performance panel is rasterized and uploaded by its own worker, so a
//! present only records the draw.

mod font;
pub mod perf;
pub mod scene;
// Design tokens of the theme; not every one is drawn yet.
#[allow(dead_code)]
pub(crate) mod theme;
pub use theme::neon;

use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

pub use scene::Scene;

/// The colour of a span of text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Heading,
    Text,
    Dim,
    /// A value as it stands.
    Value,
    /// A value fixed elsewhere (by the environment).
    Fixed,
    /// "Takes effect at once".
    Now,
    /// "Takes effect at the next start".
    Later,
    /// A colour of its own (the performance panel's memory pools).
    Rgb([u8; 3]),
    /// The brand's blue (`Morelarpvnz-AMD`).
    Brand,
    /// The second accent (`BY MORELARPVNZ`).
    Second,
}

/// What a row is, which sets its height and its background.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Band {
    Plain,
    /// The panel's title row.
    Title,
    /// The row the cursor is on.
    Selected,
    /// A thin row with a line across.
    Rule,
    /// A bar graph across the row, oldest bar first, the newest against
    /// the right margin: each bar's height (255 the row's) and colour.
    /// Its spans are not drawn.
    Bars(Vec<(u8, Tone)>),
    /// A row of two lines' height whose first span is drawn at twice the
    /// size (each of its characters takes two columns); the other spans
    /// stand on its baseline.
    Head,
    /// A thin bar across the row, `thick` pixels high before scaling, a
    /// pixel below the row's top: a dim track, the parts laid on it from
    /// the left (each's length in 65,535ths of the track, and its colour),
    /// and a light mark across the row's height at `mark` (the same
    /// scale). The row is three pixels higher than the bar. Its spans are
    /// not drawn.
    Meter { parts: Vec<(u16, [u8; 3])>, mark: Option<u16>, thick: u8 },
}

/// Text at a column of the panel's grid.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub column: u16,
    pub text: String,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub band: Band,
    pub spans: Vec<Span>,
}

/// A panel: rows of spans on a grid `columns` characters wide (what is
/// past the edge is cut).
#[derive(Debug, Clone, PartialEq)]
pub struct Panel {
    pub columns: u16,
    pub rows: Vec<Row>,
}

/// A place a panel is drawn at, each with a panel of its own: the middle
/// of the output (the menu's, [`show`]), its top left corner
/// ([`show_in_corner`]) and the middle of its top ([`show_at_top`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Middle = 0,
    Corner = 1,
    Top = 2,
}

const PLACES: [Place; 3] = [Place::Middle, Place::Corner, Place::Top];

/// What a place shows: a panel on the character grid, or a scene.
#[derive(Debug, Clone)]
pub(crate) enum Content {
    Grid(Arc<Panel>),
    Scene(Arc<Scene>),
}

impl Content {
    /// The size at one pixel to a unit, for the corner's and top's look.
    fn size(&self, look: &Look) -> (u32, u32) {
        match self {
            Content::Grid(panel) => size(panel, look),
            Content::Scene(scene) => (scene.width.ceil() as u32, scene.height.ceil() as u32),
        }
    }

    fn raster(&self, look: Look) -> Picture {
        match self {
            Content::Grid(panel) => raster(panel, look),
            Content::Scene(scene) => scene::raster(scene, look.scale),
        }
    }
}

/// A place's panel: whether it shows, and the panel with its number (one
/// more at each show, over all places).
struct Slot {
    shown: AtomicBool,
    panel: Mutex<Option<(u64, Content)>>,
}

static SLOTS: [Slot; 3] = [const { Slot { shown: AtomicBool::new(false), panel: Mutex::new(None) } }; 3];
/// Whether any panel shows: the one thing the present reads while none does.
static SHOWN: AtomicBool = AtomicBool::new(false);
/// Held while a place's flag and [`SHOWN`] change together, so that one
/// place hiding does not clear [`SHOWN`] while the other is being shown.
static CHANGING: Mutex<()> = Mutex::new(());
static NUMBER: AtomicU64 = AtomicU64::new(0);

fn put(place: Place, panel: Content) {
    let slot = &SLOTS[place as usize];
    let number = NUMBER.fetch_add(1, Ordering::Relaxed) + 1;
    *slot.panel.lock().unwrap_or_else(|e| e.into_inner()) = Some((number, panel));
    mark_shown(place);
}

fn mark_shown(place: Place) {
    let slot = &SLOTS[place as usize];
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    slot.shown.store(true, Ordering::Release);
    SHOWN.store(true, Ordering::Release);
}

fn take_away(place: Place) {
    let _changing = CHANGING.lock().unwrap_or_else(|e| e.into_inner());
    SLOTS[place as usize].shown.store(false, Ordering::Release);
    SHOWN.store(SLOTS.iter().any(|s| s.shown.load(Ordering::Acquire)), Ordering::Release);
}

/// Shows `panel` in the middle from the next present on, in place of the
/// one shown there.
pub fn show(panel: Panel) {
    put(Place::Middle, Content::Grid(Arc::new(panel)));
}

/// [`show`] for a scene.
pub fn show_scene(scene: Scene) {
    put(Place::Middle, Content::Scene(Arc::new(scene)));
}

/// Where the cursor (`x`, `y` normalized to the client area, which may
/// stretch the output) is on the middle's scene, in the scene's units; `None`
/// while the middle shows no scene. Outside the panel the point is too.
pub fn scene_point((width, height): (u32, u32), cursor: [f32; 2]) -> Option<[f32; 2]> {
    let slot = &SLOTS[Place::Middle as usize];
    if !slot.shown.load(Ordering::Acquire) {
        return None;
    }
    let guard = slot.panel.lock().unwrap_or_else(|e| e.into_inner());
    match &guard.as_ref()?.1 {
        Content::Scene(scene) => point_on(scene, (width, height), cursor),
        Content::Grid(_) => None,
    }
}

fn point_on(scene: &Scene, (width, height): (u32, u32), [x, y]: [f32; 2]) -> Option<[f32; 2]> {
    let (s, [left, top]) = scene::menu_place(scene, width, height);
    if s <= 0.0 {
        return None;
    }
    Some([(x * width as f32 - left as f32) / s, (y * height as f32 - top as f32) / s])
}

/// Shows no panel in the middle from the next present on.
pub fn hide() {
    take_away(Place::Middle);
    copy::forget(Place::Middle);
}

/// Shows `panel` in the top right corner from the next present on, in place
/// of the one shown there.
pub(crate) fn show_in_corner(scene: Scene) {
    put(Place::Corner, Content::Scene(Arc::new(scene)));
}

/// Shows no panel in the corner from the next present on.
pub(crate) fn hide_corner() {
    take_away(Place::Corner);
}

/// F9 size relative to the monitor's text scale. At 96 DPI, 50% of the
/// normal 0.75 scale would be below the renderer's 0.5 glyph scale floor.
static PANEL_PERCENT: AtomicU32 = AtomicU32::new(100);

/// Resize the F9 panel on its next drawing, within 75% to 200%.
pub fn ask_panel_scale(percent: u32) {
    PANEL_PERCENT.store(percent.clamp(75, 200), Ordering::Relaxed);
}

/// The requested F9 size before fitting the panel to the output.
pub fn panel_scale() -> u32 {
    PANEL_PERCENT.load(Ordering::Relaxed)
}

/// Shows `panel` in the middle of the top from the next present on, in
/// place of the one shown there.
pub(crate) fn show_at_top(panel: Panel) {
    put(Place::Top, Content::Grid(Arc::new(panel)));
}

/// Shows no panel at the top from the next present on.
pub(crate) fn hide_top() {
    take_away(Place::Top);
}

/// The top panel drawn as a card in the middle of the output (the loading
/// card while the start holds the player) instead of across the top.
static TOP_CENTRED: AtomicBool = AtomicBool::new(false);

/// Draws the top panel in the middle (`true`) or at the top.
pub(crate) fn centre_top(on: bool) {
    TOP_CENTRED.store(on, Ordering::Relaxed);
}

/// Whether a panel is to be drawn.
pub(crate) fn shown() -> bool {
    SHOWN.load(Ordering::Acquire)
}

/// A cell of the grid before scaling: the smoothed glyph (10 x 18) and a
/// pixel of space on either side and below it.
const CELL_W: u32 = 12;
const GLYPH_H: u32 = 18;
/// Rows' heights before scaling, and the panel's margin.
const ROW_H: u32 = 26;
const TITLE_H: u32 = 34;
const RULE_H: u32 = 12;
const MARGIN: u32 = 20;

/// How a panel is drawn: the scale of its pixels, and its spacing before
/// scaling.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Look {
    /// Pixels of the picture for one before scaling; need not be whole.
    scale: f32,
    /// Around the rows, and between the panel's sides and its text.
    margin: u32,
    /// A plain row's height.
    row: u32,
    /// A line around the panel.
    border: bool,
}

impl Look {
    /// The settings menu's, at a whole scale.
    fn menu(scale: u32) -> Look {
        Look { scale: scale as f32, margin: MARGIN, row: ROW_H, border: true }
    }

    /// The corner and top banner panels: closer set, with a crisp launcher card border.
    fn corner(scale: f32) -> Look {
        Look { scale, margin: 12, row: 22, border: true }
    }

    /// A length before scaling, in the picture's pixels.
    fn px(&self, v: u32) -> u32 {
        (v as f32 * self.scale).round() as u32
    }
}

/// Theme palette for all in-game overlays (F9 performance HUD, F10 settings
/// menu, and pipeline compilation banner). Mirrors the BOGDY launcher's CSS
/// design tokens (the launcher theme), defaulting to **Ember** (dark
/// volcanic charcoal & orange) and overridable via `BOGDY_OVERLAY_THEME`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct OverlayPalette {
    bg: [u8; 3],
    bg_elevated: [u8; 3],
    surface: [u8; 3],
    surface_hover: [u8; 3],
    border: [u8; 3],
    border_strong: [u8; 3],
    fg: [u8; 3],
    fg_muted: [u8; 3],
    fg_subtle: [u8; 3],
    accent: [u8; 3],
    ok: [u8; 3],
    warn: [u8; 3],
    danger: [u8; 3],
}

fn blend(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    std::array::from_fn(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round().clamp(0.0, 255.0) as u8)
}

fn parse_hex_rgb(value: &str) -> Option<[u8; 3]> {
    let hex = value.trim().strip_prefix('#').unwrap_or(value.trim());
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some([r, g, b])
}

impl OverlayPalette {
    /// Morelarpvnz-AMD's own (the default): [`theme`].
    const MORELARPVNZ: Self = Self {
        bg: theme::GROUND_BOTTOM,
        bg_elevated: theme::GROUND_TOP,
        surface: [0x13, 0x19, 0x23],
        surface_hover: theme::LIFT,
        border: theme::RULE,
        border_strong: theme::HAIRLINE,
        fg: theme::IVORY,
        fg_muted: theme::DIM,
        fg_subtle: [0x66, 0x70, 0x80],
        accent: theme::ACCENT,
        ok: theme::SAGE,
        warn: theme::AMBER,
        danger: theme::ROSE,
    };

    const EMBER: Self = Self {
        bg: [0x0c, 0x0b, 0x0a],
        bg_elevated: [0x14, 0x12, 0x10],
        surface: [0x1c, 0x19, 0x17],
        surface_hover: [0x26, 0x22, 0x1f],
        border: [0x2a, 0x25, 0x22],
        border_strong: [0x43, 0x3b, 0x35],
        fg: [0xf5, 0xf2, 0xee],
        fg_muted: [0xa8, 0x9f, 0x96],
        fg_subtle: [0x73, 0x6a, 0x62],
        accent: [0xf9, 0x73, 0x16],
        ok: [0x4a, 0xde, 0x80],
        warn: [0xfb, 0xbf, 0x24],
        danger: [0xf8, 0x71, 0x71],
    };

    const OBSIDIAN: Self = Self {
        bg: [0x0c, 0x0c, 0x0c],
        bg_elevated: [0x12, 0x12, 0x12],
        surface: [0x18, 0x18, 0x18],
        surface_hover: [0x22, 0x22, 0x22],
        border: [0x26, 0x26, 0x26],
        border_strong: [0x3e, 0x3e, 0x3e],
        fg: [0xf2, 0xf2, 0xf2],
        fg_muted: [0xa3, 0xa3, 0xa3],
        fg_subtle: [0x6e, 0x6e, 0x6e],
        accent: [0xf5, 0xf5, 0xf5],
        ok: [0x7f, 0xa6, 0x8a],
        warn: [0xbf, 0xa0, 0x6c],
        danger: [0xbf, 0x75, 0x75],
    };

    const PAPER: Self = Self {
        bg: [0xf7, 0xf6, 0xf3],
        bg_elevated: [0xfd, 0xfd, 0xfc],
        surface: [0xef, 0xed, 0xe8],
        surface_hover: [0xe5, 0xe2, 0xdb],
        border: [0xde, 0xdb, 0xd4],
        border_strong: [0xb5, 0xb0, 0xa6],
        fg: [0x14, 0x14, 0x13],
        fg_muted: [0x52, 0x50, 0x4c],
        fg_subtle: [0x82, 0x7f, 0x78],
        accent: [0x14, 0x14, 0x13],
        ok: [0x3f, 0x6b, 0x4b],
        warn: [0x8f, 0x6c, 0x2e],
        danger: [0x94, 0x3d, 0x3d],
    };

    const ZINC: Self = Self {
        bg: [0x18, 0x18, 0x1b],
        bg_elevated: [0x1f, 0x1f, 0x23],
        surface: [0x27, 0x27, 0x2c],
        surface_hover: [0x31, 0x31, 0x38],
        border: [0x32, 0x32, 0x3a],
        border_strong: [0x4d, 0x4d, 0x59],
        fg: [0xf4, 0xf4, 0xf6],
        fg_muted: [0xa1, 0xa1, 0xaa],
        fg_subtle: [0x71, 0x71, 0x7a],
        accent: [0xf4, 0xf4, 0xf6],
        ok: [0x7e, 0xa6, 0x8d],
        warn: [0xc2, 0xa4, 0x6e],
        danger: [0xc2, 0x78, 0x7c],
    };

    const CHALK: Self = Self {
        bg: [0xe6, 0xe6, 0xe4],
        bg_elevated: [0xf0, 0xf0, 0xee],
        surface: [0xdc, 0xdc, 0xd9],
        surface_hover: [0xd0, 0xd0, 0xcc],
        border: [0xc4, 0xc4, 0xc0],
        border_strong: [0x92, 0x92, 0x8d],
        fg: [0x17, 0x17, 0x17],
        fg_muted: [0x4a, 0x4a, 0x48],
        fg_subtle: [0x72, 0x72, 0x6f],
        accent: [0x1a, 0x1a, 0x1a],
        ok: [0x38, 0x61, 0x44],
        warn: [0x87, 0x64, 0x28],
        danger: [0x8c, 0x38, 0x38],
    };

    const INK: Self = Self {
        bg: [0x00, 0x00, 0x00],
        bg_elevated: [0x08, 0x08, 0x08],
        surface: [0x11, 0x11, 0x11],
        surface_hover: [0x1d, 0x1d, 0x1d],
        border: [0x2c, 0x2c, 0x2c],
        border_strong: [0x68, 0x68, 0x68],
        fg: [0xff, 0xff, 0xff],
        fg_muted: [0xc2, 0xc2, 0xc2],
        fg_subtle: [0x80, 0x80, 0x80],
        accent: [0xff, 0xff, 0xff],
        ok: [0xff, 0xff, 0xff],
        warn: [0xb8, 0xb8, 0xb8],
        danger: [0xff, 0xff, 0xff],
    };

    fn from_preset(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            // ("bogdy": the name the default had before.)
            "morelarpvnz" | "bogdy" => Some(Self::MORELARPVNZ),
            "ember" => Some(Self::EMBER),
            "obsidian" => Some(Self::OBSIDIAN),
            "paper" => Some(Self::PAPER),
            "zinc" => Some(Self::ZINC),
            "chalk" => Some(Self::CHALK),
            "ink" => Some(Self::INK),
            _ => None,
        }
    }

    fn parse(spec: &str) -> Self {
        let mut p = Self::MORELARPVNZ;
        for part in spec.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            if let Some((key, val)) = part.split_once('=') {
                if key.eq_ignore_ascii_case("preset") {
                    if let Some(preset) = Self::from_preset(val) {
                        p = preset;
                    }
                    continue;
                }
                let Some(rgb) = parse_hex_rgb(val) else { continue };
                match key.trim().to_ascii_lowercase().as_str() {
                    "bg" => p.bg = rgb,
                    "bg-elevated" => p.bg_elevated = rgb,
                    "surface" => p.surface = rgb,
                    "surface-hover" => p.surface_hover = rgb,
                    "border" => p.border = rgb,
                    "border-strong" => p.border_strong = rgb,
                    "fg" => p.fg = rgb,
                    "fg-muted" => p.fg_muted = rgb,
                    "fg-subtle" => p.fg_subtle = rgb,
                    "accent" => p.accent = rgb,
                    "ok" => p.ok = rgb,
                    "warn" => p.warn = rgb,
                    "danger" => p.danger = rgb,
                    _ => {}
                }
            } else if let Some(preset) = Self::from_preset(part) {
                p = preset;
            }
        }
        p
    }

    fn selected_band(&self) -> [u8; 3] {
        if self.surface_hover == theme::LIFT {
            return theme::LIFT;
        }
        blend(self.surface, self.accent, 0.20)
    }

    fn text(&self) -> [u8; 3] {
        blend(self.fg, self.fg_muted, 0.12)
    }
}

fn palette() -> &'static OverlayPalette {
    static PALETTE: OnceLock<OverlayPalette> = OnceLock::new();
    PALETTE.get_or_init(|| {
        std::env::var("BOGDY_OVERLAY_THEME")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(|s| OverlayPalette::parse(&s))
            .unwrap_or(OverlayPalette::MORELARPVNZ)
    })
}

pub(crate) fn accent_rgb() -> [u8; 3] {
    palette().accent
}

fn tone(t: Tone) -> [u8; 3] {
    let p = palette();
    match t {
        Tone::Heading => p.fg,
        Tone::Text => p.text(),
        Tone::Dim => p.fg_muted,
        Tone::Value => p.accent,
        Tone::Fixed => p.warn,
        Tone::Now => p.ok,
        Tone::Later => p.warn,
        Tone::Rgb(colour) => colour,
        Tone::Brand => p.accent,
        Tone::Second => theme::ACCENT_DEEP,
    }
}

fn row_height(band: &Band, look: &Look) -> u32 {
    match band {
        Band::Title => TITLE_H,
        Band::Rule => RULE_H,
        Band::Bars(_) | Band::Head => 2 * look.row,
        Band::Meter { thick, .. } => u32::from(*thick) + 3,
        Band::Plain | Band::Selected => look.row,
    }
}

/// Where the first row starts before scaling: a title row against the
/// border, any other a margin below it.
fn top(panel: &Panel, look: &Look) -> u32 {
    if panel.rows.first().is_some_and(|r| r.band == Band::Title) { 1 } else { look.margin }
}

/// The panel's size in pixels before scaling.
fn size(panel: &Panel, look: &Look) -> (u32, u32) {
    let width = 2 * look.margin + u32::from(panel.columns) * CELL_W;
    let height = top(panel, look) + look.margin + panel.rows.iter().map(|r| row_height(&r.band, look)).sum::<u32>();
    (width, height)
}

/// The largest whole scale at which the menu's panel fits the output, from
/// one for each 1080 rows of it; 0 if it does not fit at 1.
fn scale(panel: &Panel, width: u32, height: u32) -> u32 {
    let (w, h) = size(panel, &Look::menu(1));
    let mut s = (height / 1080).max(1);
    while s > 0 && (w * s > width || h * s > height) {
        s -= 1;
    }
    s
}

/// A panel drawn: `width` x `height` pixels, rows top to bottom, each its
/// colour (display values) multiplied by its coverage, then the coverage.
pub(crate) struct Picture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pixels: Vec<[u8; 4]>,
}

/// Draws `panel` as `look` has it. An edge is its place before scaling
/// times the look's scale, rounded to a pixel. A glyph's pixels are laid
/// over the picture by how much of each of the picture's they cover, so
/// text keeps its shape at a scale that is not whole; at a whole scale
/// every pixel is covered wholly or not at all.
fn raster(panel: &Panel, look: Look) -> Picture {
    let p = palette();
    let (w, h) = size(panel, &look);
    let px = |v: u32| look.px(v);
    let (width, height) = (px(w).max(1), px(h).max(1));
    let one = px(1).max(1);
    // The ground: a gradient down the panel, the elevated tone at the top.
    let mut pixels: Vec<[u8; 3]> = (0..height)
        .flat_map(|y| {
            std::iter::repeat_n(blend(p.bg_elevated, p.bg, y as f32 / height.max(1) as f32), width as usize)
        })
        .collect();
    let mut fill =|x0: u32, y0: u32, x1: u32, y1: u32, colour: [u8; 3]| {
        let (x0, x1) = (x0.min(width), x1.min(width));
        for y in y0..y1.min(height) {
            let row = (y * width) as usize;
            if x0 < x1 {
                pixels[row + x0 as usize..row + x1 as usize].fill(colour);
            }
        }
    };
    if look.border {
        fill(0, 0, width, one, p.border_strong);
        fill(0, height - one, width, height, p.border_strong);
        fill(0, 0, one, height, p.border_strong);
        fill(width - one, 0, width, height, p.border_strong);
    }
    let mut y = top(panel, &look);
    // Text, drawn once the bands are down: column, top before scaling, the
    // glyphs' size (1, or 2 for a head row's first span), text, colour.
    let mut texts: Vec<(u32, u32, u32, &str, [u8; 3])> = Vec::new();
    for row in &panel.rows {
        let rh = row_height(&row.band, &look);
        let (y0, y1) = (px(y), px(y + rh));
        match &row.band {
            Band::Title => {
                fill(one, y0, width - one, y1, p.bg_elevated);
                fill(one, y1.saturating_sub(one), width - one, y1, p.border);
            }
            Band::Selected => {
                let left = px(look.margin / 2);
                let right = width.saturating_sub(left);
                fill(left, y0, right, y1, p.selected_band());
                fill(left, y0, left + px(3).max(1), y1, p.accent);
            }
            Band::Rule => {
                let line = px(y + rh / 2);
                fill(px(look.margin), line, width - px(look.margin), line + one, p.border);
            }
            Band::Bars(bars) => {
                // A baseline, and the bars standing on it in slots of three
                // (two of bar, one of gap) before scaling.
                let (left, right) = (look.margin, w - look.margin);
                let base = y + rh - 1;
                fill(px(left), px(base), px(right), y1, p.border);
                let shown = bars.len().min(((right - left) / 3) as usize);
                let mut x = right - shown as u32 * 3;
                for &(tall, tone_of) in &bars[bars.len() - shown..] {
                    let bar = (u32::from(tall) * (rh - 2) / 255).max(u32::from(tall > 0));
                    fill(px(x), px(base - bar), px(x + 2), px(base), tone(tone_of));
                    x += 3;
                }
                y += rh;
                continue;
            }
            Band::Meter { parts, mark, thick } => {
                let (left, right) = (px(look.margin), px(w - look.margin));
                let (top, bottom) = (px(y + 1), px(y + 1 + u32::from(*thick)));
                let bottom = bottom.max(top + 1);
                fill(left, top, right, bottom, p.surface);
                let along = |at: u64| left + (at * u64::from(right - left) / u64::from(u16::MAX)) as u32;
                let mut at = 0u64;
                for &(len, colour) in parts {
                    let next = (at + u64::from(len)).min(u64::from(u16::MAX));
                    fill(along(at), top, along(next), bottom, colour);
                    at = next;
                }
                if let Some(mark) = mark {
                    let x = along(u64::from(*mark)).min(right - one);
                    fill(x, y0, x + one, y1, p.fg);
                }
                y += rh;
                continue;
            }
            Band::Plain | Band::Head => {}
        }
        // Glyphs sit in the middle of their row. In a head row the first
        // span's are twice the size and the others stand on its baseline (a
        // glyph's is 14 of its 18 rows down).
        let head = matches!(row.band, Band::Head);
        let first = y + rh.saturating_sub(GLYPH_H * if head { 2 } else { 1 }) / 2;
        for (n, span) in row.spans.iter().enumerate() {
            let (big, at) = match (head, n) {
                (true, 0) => (2, first),
                (true, _) => (1, first + 14),
                (false, _) => (1, first),
            };
            texts.push((u32::from(span.column), at, big, span.text.as_str(), tone(span.tone)));
        }
        y += rh;
    }
    if look.border {
        let stripe = px(2).max(1);
        fill(one, one, width.saturating_sub(one), (one + stripe).min(height), p.accent);
    }
    for (column, top, big, text, colour) in texts {
        for (i, c) in text.chars().enumerate() {
            let column = column + i as u32 * big;
            if column + big > u32::from(panel.columns) {
                break;
            }
            if c == ' ' {
                continue;
            }
            let left = look.margin + column * CELL_W + big;
            // The picture's pixels for one of the glyph's.
            let k = look.scale * big as f32;
            if !c.is_ascii() {
                // Accented letters, ñ, ¿ and ¡: the system's antialiased
                // font (cached per character and size), over the cell.
                let (x0, y0) = (px(look.margin + column * CELL_W), px(top));
                let cell_w = (CELL_W as f32 * k).round().max(1.0) as u32;
                let cell_h = (GLYPH_H as f32 * k).round().max(1.0) as u32;
                if let Some(mask) = font::rasterize_unicode(c, cell_w, cell_h, false) {
                    for my in 0..cell_h.min(height.saturating_sub(y0)) {
                        for mx in 0..cell_w.min(width.saturating_sub(x0)) {
                            let cover = f32::from(mask[(my * cell_w + mx) as usize]) / 255.0;
                            if cover > 0.0 {
                                let at = ((y0 + my) * width + x0 + mx) as usize;
                                let under = pixels[at];
                                pixels[at] = std::array::from_fn(|n| {
                                    (f32::from(under[n]) + (f32::from(colour[n]) - f32::from(under[n])) * cover).round()
                                        as u8
                                });
                            }
                        }
                    }
                }
                continue;
            }
            let glyph = font::glyph(c);
            let (x0, y0) = (px(left), px(top));
            // Sampling below uses the rounded origin. Rounding the far
            // edge separately can lose the final partial column or row.
            let x1 = (x0 + (glyph[0].len() as f32 * k).ceil() as u32).min(width);
            let y1 = (y0 + (GLYPH_H as f32 * k).ceil() as u32).min(height);
            for y in y0..y1 {
                let (v0, v1) = ((y - y0) as f32 / k, (y + 1 - y0) as f32 / k);
                for x in x0..x1 {
                    let (u0, u1) = ((x - x0) as f32 / k, (x + 1 - x0) as f32 / k);
                    let mut cover = 0.0f32;
                    for gy in (v0 as usize)..glyph.len().min(v1.ceil() as usize) {
                        let tall = v1.min(gy as f32 + 1.0) - v0.max(gy as f32);
                        for gx in (u0 as usize)..glyph[gy].len().min(u1.ceil() as usize) {
                            if glyph[gy][gx] {
                                cover += tall * (u1.min(gx as f32 + 1.0) - u0.max(gx as f32));
                            }
                        }
                    }
                    let cover = (cover / ((u1 - u0) * (v1 - v0))).clamp(0.0, 1.0);
                    if cover > 0.0 {
                        let at = (y * width + x) as usize;
                        let under = pixels[at];
                        pixels[at] = std::array::from_fn(|n| {
                            (f32::from(under[n]) + (f32::from(colour[n]) - f32::from(under[n])) * cover).round() as u8
                        });
                    }
                }
            }
        }
    }
    Picture {
        width,
        height,
        pixels: pixels.into_iter().map(|[r, g, b]| [r, g, b, 255]).collect(),
    }
}

/// Snapshot the new panel under the same lock as its generation. Fitting,
/// rasterizing and uploading all happen after releasing the lock.
fn changed_panel(place: Place, drawn: u64) -> Option<(u64, Content)> {
    let panel = SLOTS[place as usize].panel.lock().unwrap_or_else(|e| e.into_inner());
    let (number, panel) = panel.as_ref()?;
    (*number != drawn).then(|| (*number, panel.clone()))
}

pub(crate) use copy::record;
use copy::{Output as CornerOutput, Prepared, prepare_corner};

/// Runs what `draw` records on the card and waits for it: `read` are pictures
/// of `size` and `format` (four bytes a texel) in a pixel shader's read state,
/// the last argument one of `out` holding `under`, a render target. Its bytes
/// after it, and the milliseconds the card took.
#[cfg(test)]
pub(crate) fn on_card(
    size: [u32; 2],
    read: &[&[u8]],
    format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT,
    out: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT,
    under: &[u8],
    draw: impl FnOnce(
        &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList,
        &[windows::Win32::Graphics::Direct3D12::ID3D12Resource],
        &windows::Win32::Graphics::Direct3D12::ID3D12Resource,
    ),
) -> (Vec<u8>, f64) {
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::core::Interface as _;
    let device = &crate::host::host().expect("a D3D12 device").device;
    let row = (size[0] * 4) as usize;
    let pitch = (size[0] * 4).next_multiple_of(D3D12_TEXTURE_DATA_PITCH_ALIGNMENT);
    let bytes = u64::from(pitch) * u64::from(size[1]);
    // SAFETY: plain creations and one submission of the test's own, waited for.
    unsafe {
        let make = |kind, desc: &D3D12_RESOURCE_DESC, state| {
            let mut made: Option<ID3D12Resource> = None;
            let heap = D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() };
            device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, desc, state, None, &mut made).unwrap();
            made.unwrap()
        };
        let one = DXGI_SAMPLE_DESC { Count: 1, Quality: 0 };
        let buffer = |bytes| D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: one,
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let picture = |format| D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: u64::from(size[0]),
            Height: size[1],
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: one,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_RENDER_TARGET,
            ..Default::default()
        };
        let placed = |resource: &ID3D12Resource, format| D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(resource),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 0,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: size[0], Height: size[1], Depth: 1, RowPitch: pitch },
                },
            },
        };
        let whole = |resource: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION {
            pResource: std::mem::transmute_copy(resource),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
        };
        let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC::default()).unwrap();
        let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
        let list: ID3D12GraphicsCommandList = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
        let mut ups = Vec::new();
        let mut filled = |data: &[u8], format, state| {
            let made = make(D3D12_HEAP_TYPE_DEFAULT, &picture(format), D3D12_RESOURCE_STATE_COPY_DEST);
            let up = make(D3D12_HEAP_TYPE_UPLOAD, &buffer(bytes), D3D12_RESOURCE_STATE_GENERIC_READ);
            let mut at = std::ptr::null_mut();
            up.Map(0, None, Some(&mut at)).unwrap();
            for (y, line) in data.chunks_exact(row).enumerate() {
                std::ptr::copy_nonoverlapping(line.as_ptr(), at.cast::<u8>().add(y * pitch as usize), row);
            }
            list.CopyTextureRegion(&whole(&made), 0, 0, 0, &placed(&up, format), None);
            list.ResourceBarrier(&[crate::host::transition(&made, D3D12_RESOURCE_STATE_COPY_DEST, state)]);
            ups.push(up);
            made
        };
        let read: Vec<_> = read.iter().map(|data| filled(data, format, D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE)).collect();
        let back = filled(under, out, D3D12_RESOURCE_STATE_RENDER_TARGET);
        let down = make(D3D12_HEAP_TYPE_READBACK, &buffer(bytes + 16), D3D12_RESOURCE_STATE_COPY_DEST);
        let mut queries: Option<ID3D12QueryHeap> = None;
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut queries).unwrap();
        let queries = queries.unwrap();
        list.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
        draw(&list, &read, &back);
        list.EndQuery(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
        list.ResourceBarrier(&[crate::host::transition(&back, D3D12_RESOURCE_STATE_RENDER_TARGET, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
        list.CopyTextureRegion(&placed(&down, out), 0, 0, 0, &whole(&back), None);
        list.ResolveQueryData(&queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &down, bytes);
        list.Close().unwrap();
        queue.ExecuteCommandLists(&[Some(list.cast().unwrap())]);
        let fence: ID3D12Fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
        queue.Signal(&fence, 1).unwrap();
        while fence.GetCompletedValue() < 1 {
            std::thread::yield_now();
        }
        device.GetDeviceRemovedReason().unwrap();
        let mut at = std::ptr::null_mut();
        down.Map(0, None, Some(&mut at)).unwrap();
        let all = std::slice::from_raw_parts(at.cast::<u8>(), bytes as usize + 16);
        let stamp = |i: usize| u64::from_le_bytes(all[bytes as usize + 8 * i..][..8].try_into().unwrap());
        let took = (stamp(1) - stamp(0)) as f64 * 1000.0 / queue.GetTimestampFrequency().unwrap() as f64;
        (all[..bytes as usize].chunks_exact(pitch as usize).flat_map(|line| &line[..row]).copied().collect(), took)
    }
}

/// The drawn panels laid over the back buffer (D3D12).
mod copy {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Mutex, OnceLock};

    use windows::Win32::Foundation::RECT;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    use super::{Content, Look, PLACES, Picture, Place, SLOTS, changed_panel, perf, scale, scene};

    /// `panel`: a texel of the buffer's picture, whose corner is at `at`.
    /// `backdrop`: the settings menu's ground, a dark that thins out to the
    /// right over the 16:9 in the middle of the output.
    const SOURCE: &str = r#"
ByteAddressBuffer picture : register(t0);
cbuffer Params : register(b0) {
    uint2 at;
    uint width;
    uint light;
    float white;
    float left;
    float across;
};
float4 corner(uint i : SV_VertexID) : SV_Position {
    const float2 uv = float2(float(i & 1), float(i >> 1)) * 2.0;
    return float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}
// `c` as the back buffer holds light: display values (0), HDR10 (1), linear (2).
float4 lit(float4 c) {
    if (light == 0 || c.a <= 0.0) return c;
    const float3 straight = saturate(c.rgb / c.a);
    if (light == 2) {
        const float3 low = straight / 12.92, high = pow((straight + 0.055) / 1.055, 2.4);
        return float4((straight <= 0.04045 ? low : high) * c.a, c.a);
    }
    const float3 own = pow(straight, 2.2);
    const float3 wide = float3(
        dot(own, float3(0.6274039, 0.3292830, 0.0433131)),
        dot(own, float3(0.0690973, 0.9195404, 0.0113623)),
        dot(own, float3(0.0163914, 0.0880133, 0.8955953)));
    const float3 p = pow(saturate(wide * white / 10000.0), 0.1593017578125);
    return float4(pow((0.8359375 + 18.8515625 * p) / (1.0 + 18.6875 * p), 78.84375) * c.a, c.a);
}
float4 panel(float4 position : SV_Position) : SV_Target {
    const uint2 texel = uint2(position.xy) - at;
    const uint v = picture.Load((texel.y * width + texel.x) * 4);
    return lit(float4(v & 255, v >> 8 & 255, v >> 16 & 255, v >> 24) / 255.0);
}
float4 backdrop(float4 position : SV_Position) : SV_Target {
    const float t = (position.x - left) / across;
    const float a = t < 0.38 ? lerp(0.95, 0.88, saturate(t / 0.38))
        : t < 0.72 ? lerp(0.88, 0.5, (t - 0.38) / 0.34) : lerp(0.5, 0.0, saturate((t - 0.72) / 0.24));
    return lit(float4(float3(9.0, 7.0, 14.0) / 255.0 * a, a));
}
"#;

    /// Render target views of back buffers, in a ring of ours: a list takes a
    /// view's contents as it is recorded, and only a few threads record.
    const VIEWS: u32 = 32;

    /// What the panels are drawn with: for each back buffer format the
    /// pipelines of a panel and of the menu's ground (`None`: refused).
    struct Pass {
        root: ID3D12RootSignature,
        views: ID3D12DescriptorHeap,
        next: AtomicU32,
        made: Mutex<Vec<(DXGI_FORMAT, Option<[ID3D12PipelineState; 2]>)>>,
    }

    // SAFETY: D3D12 objects are free-threaded.
    unsafe impl Send for Pass {}
    // SAFETY: as above.
    unsafe impl Sync for Pass {}

    fn pass(device: &ID3D12Device) -> Option<&'static Pass> {
        static PASS: OnceLock<Option<Pass>> = OnceLock::new();
        PASS.get_or_init(|| match Pass::new(device) {
            Ok(pass) => Some(pass),
            Err(error) => {
                tracing::warn!(%error, "overlay: nothing to draw the panels with, none is shown");
                None
            }
        })
        .as_ref()
    }

    impl Pass {
        fn new(device: &ID3D12Device) -> windows::core::Result<Pass> {
            let parameters = [
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_SRV,
                    Anonymous: D3D12_ROOT_PARAMETER_0 {
                        Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 },
                    },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
                },
                D3D12_ROOT_PARAMETER {
                    ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                    Anonymous: D3D12_ROOT_PARAMETER_0 {
                        Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 7 },
                    },
                    ShaderVisibility: D3D12_SHADER_VISIBILITY_PIXEL,
                },
            ];
            let desc = D3D12_ROOT_SIGNATURE_DESC {
                NumParameters: parameters.len() as u32,
                pParameters: parameters.as_ptr(),
                ..Default::default()
            };
            // SAFETY: the description points at the live parameters; the blob's
            // bytes are used before it is dropped; plain heap creation.
            unsafe {
                let mut blob = None;
                D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
                let blob = blob.ok_or_else(windows::core::Error::empty)?;
                let bytes = std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize());
                Ok(Pass {
                    root: device.CreateRootSignature(0, bytes)?,
                    views: device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                        Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
                        NumDescriptors: VIEWS,
                        ..Default::default()
                    })?,
                    next: AtomicU32::new(0),
                    made: Mutex::default(),
                })
            }
        }

        fn pipelines(&self, device: &ID3D12Device, format: DXGI_FORMAT) -> Option<[ID3D12PipelineState; 2]> {
            let mut made = self.made.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((_, pipelines)) = made.iter().find(|m| m.0 == format) {
                return pipelines.clone();
            }
            use windows::core::s;
            let pipelines = self.make(device, format, s!("panel")).and_then(|p| Ok([p, self.make(device, format, s!("backdrop"))?]));
            if let Err(error) = &pipelines {
                tracing::warn!(%error, format = format.0, "overlay: no pipeline for this back buffer, no panel is shown");
            }
            let pipelines = pipelines.ok();
            made.push((format, pipelines.clone()));
            pipelines
        }

        fn make(&self, device: &ID3D12Device, format: DXGI_FORMAT, entry: windows::core::PCSTR) -> windows::core::Result<ID3D12PipelineState> {
            use windows::core::s;
            let vs = crate::host::compile(SOURCE, s!("corner"), s!("vs_5_1"))?;
            let ps = crate::host::compile(SOURCE, entry, s!("ps_5_1"))?;
            let code = |bytes: &[u8]| D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() };
            let mut blending = D3D12_BLEND_DESC::default();
            blending.RenderTarget[0] = D3D12_RENDER_TARGET_BLEND_DESC {
                BlendEnable: true.into(),
                SrcBlend: D3D12_BLEND_ONE,
                DestBlend: D3D12_BLEND_INV_SRC_ALPHA,
                BlendOp: D3D12_BLEND_OP_ADD,
                SrcBlendAlpha: D3D12_BLEND_ONE,
                DestBlendAlpha: D3D12_BLEND_INV_SRC_ALPHA,
                BlendOpAlpha: D3D12_BLEND_OP_ADD,
                LogicOp: D3D12_LOGIC_OP_NOOP,
                RenderTargetWriteMask: D3D12_COLOR_WRITE_ENABLE_ALL.0 as u8,
                ..Default::default()
            };
            let mut targets = [DXGI_FORMAT_UNKNOWN; 8];
            targets[0] = format;
            let desc = D3D12_GRAPHICS_PIPELINE_STATE_DESC {
                // SAFETY: a borrowed pointer the description never releases.
                pRootSignature: unsafe { std::mem::transmute_copy(&self.root) },
                VS: code(&vs),
                PS: code(&ps),
                BlendState: blending,
                SampleMask: u32::MAX,
                RasterizerState: D3D12_RASTERIZER_DESC {
                    FillMode: D3D12_FILL_MODE_SOLID,
                    CullMode: D3D12_CULL_MODE_NONE,
                    DepthClipEnable: true.into(),
                    ..Default::default()
                },
                PrimitiveTopologyType: D3D12_PRIMITIVE_TOPOLOGY_TYPE_TRIANGLE,
                NumRenderTargets: 1,
                RTVFormats: targets,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                ..Default::default()
            };
            // SAFETY: the description points at live data through the call.
            unsafe { device.CreateGraphicsPipelineState(&desc) }
        }

        /// A view of `back`, for the list being recorded.
        fn target(&self, device: &ID3D12Device, back: &ID3D12Resource) -> D3D12_CPU_DESCRIPTOR_HANDLE {
            let slot = self.next.fetch_add(1, Ordering::Relaxed) % VIEWS;
            // SAFETY: a slot of our heap and a live render target.
            unsafe {
                let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_RTV);
                let view = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: self.views.GetCPUDescriptorHandleForHeapStart().ptr + (slot * step) as usize };
                device.CreateRenderTargetView(back, None, view);
                view
            }
        }
    }

    /// A place's drawn panel: an upload buffer of its pixels, for one output,
    /// and the number of the panel in it. A changed panel is drawn into a new
    /// buffer; the one before lives on with the lists that read it.
    struct Drawn {
        output: Output,
        panel: Option<Prepared>,
        number: u64,
        /// A scene of the middle's being drawn beside the present (27 ms at 4K):
        /// its number, where it goes, whether over the backdrop, and its picture.
        making: Option<std::thread::JoinHandle<(u64, [u32; 2], bool, Picture)>>,
    }

    /// Lets go of what is drawn for `place`: shown again, it is not first
    /// seen as it was.
    pub(super) fn forget(place: Place) {
        *DRAWN[place as usize].lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// Both drawing paths key their uploads by the same snapshot. A size
    /// change also prevents the worker from publishing an old F9 upload.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(super) struct Output {
        width: u32,
        height: u32,
        format: DXGI_FORMAT,
        panel_percent: Option<u32>,
    }

    impl Output {
        fn new(place: Place, width: u32, height: u32, format: DXGI_FORMAT) -> Self {
            Self { width, height, format, panel_percent: (place == Place::Corner).then(super::panel_scale) }
        }
    }

    #[derive(Clone)]
    pub(super) struct Prepared {
        buffer: ID3D12Resource,
        /// Its place on the output, pixels.
        at: [u32; 2],
        size: [u32; 2],
        /// The menu's ground goes under it.
        backdrop: bool,
    }

    /// Between a grid panel and the output's edges, before scaling. (A scene
    /// holds its own margin.)
    const CORNER_INSET: u32 = 16;

    fn inset(panel: &Content) -> u32 {
        if matches!(panel, Content::Grid(_)) { CORNER_INSET } else { 0 }
    }

    /// Account for monitor DPI and stretching the back buffer into the
    /// window. Keep the original eighths at 100%. Sixteenths give exact
    /// 75% and 125% steps at 96 DPI.
    fn scale_for(dpi: u32, client_height: u32, back_height: u32, percent: u32) -> f32 {
        const AT_96_DPI: f32 = 0.75;
        let stretch = if client_height > 0 { back_height as f32 / client_height as f32 } else { 1.0 };
        let asked = percent as f32 / 100.0;
        let steps = if percent == 100 { 8.0 } else { 16.0 };
        ((dpi as f32 / 96.0 * AT_96_DPI * stretch * asked * steps).round() / steps).clamp(0.5, 4.0)
    }

    static DRAWN: [Mutex<Option<Drawn>>; 3] = [const { Mutex::new(None) }; 3];

    /// How a back buffer of `format` holds light ([`SOURCE`]'s `lit`); `None`
    /// for one the panels are not drawn into.
    fn light(format: DXGI_FORMAT) -> Option<u32> {
        Some(match format {
            DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM => 0,
            DXGI_FORMAT_R10G10B10A2_UNORM => u32::from(crate::hdr::hdr_active()),
            DXGI_FORMAT_R16G16B16A16_FLOAT => 2,
            _ => return None,
        })
    }

    fn corner_look(panel: &Content, output: Output) -> Option<Look> {
        let (dpi, client_height) = crate::host::shown_dpi().unwrap_or((96, output.height));
        fit_corner(panel, output, dpi, client_height)
    }

    fn fit_corner(panel: &Content, output: Output, dpi: u32, client_height: u32) -> Option<Look> {
        let Output { width, height, panel_percent, .. } = output;
        let at = |percent| scale_for(dpi, client_height, height, percent);
        let mut look = Look::corner(at(panel_percent.unwrap_or(100)));
        let (w, h) = panel.size(&look);
        let inset = inset(panel);
        let fits = |look: Look| look.px(w + 2 * inset) <= width && look.px(h + 2 * inset) <= height;
        if fits(look) {
            return Some(look);
        }

        // Only F9 can shrink. Try smaller presets first, then take smaller
        // steps for tall panels on small outputs at high desktop DPI.
        let requested = panel_percent?;
        for percent in [150, 125, 100, 75] {
            if percent < requested {
                look = Look::corner(at(percent));
                if fits(look) {
                    return Some(look);
                }
            }
        }
        while look.scale > 0.5 {
            look.scale -= 1.0 / 16.0;
            if fits(look) {
                return Some(look);
            }
        }
        None
    }

    /// `picture` in a buffer the card reads, to be drawn with its corner `at`;
    /// `None` if it would not be all inside `output`.
    fn prepare(host: &crate::host::Host, picture: &Picture, output: Output, at: Option<[u32; 2]>, backdrop: bool) -> Option<Prepared> {
        let (at, size) = (at?, [picture.width, picture.height]);
        if at[0] + size[0] > output.width || at[1] + size[1] > output.height {
            return None;
        }
        let bytes = picture.pixels.as_flattened();
        let (buffer, data) = host.upload_buffer(crate::hostmem::Pool::Upload, bytes.len() as u64)?;
        // SAFETY: the new mapped buffer holds as many bytes.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), data, bytes.len()) };
        Some(Prepared { buffer, at, size, backdrop })
    }

    /// Where a corner's or top's `picture` goes: the right edge or the middle.
    fn place_of(place: Place, picture: &Picture, output: Output, inset: u32) -> Option<[u32; 2]> {
        let middle = output.width.checked_sub(picture.width)? / 2;
        Some(match place {
            Place::Corner => [output.width.checked_sub(picture.width + inset)?, inset],
            Place::Top if super::TOP_CENTRED.load(Ordering::Relaxed) => [middle, output.height.checked_sub(picture.height)? / 2],
            Place::Middle | Place::Top => [middle, inset],
        })
    }

    pub(super) fn prepare_corner(panel: &Content, output: Output) -> Option<Prepared> {
        let host = crate::host::host()?;
        light(output.format)?;
        let look = corner_look(panel, output)?;
        let picture = panel.raster(look);
        prepare(host, &picture, output, place_of(Place::Corner, &picture, output, look.px(inset(panel))), false)
    }

    /// Records into `list` the panels shown over `back` (a render target,
    /// `width` x `height` of `format`), drawing a panel first if it changed.
    /// Returns the buffers read, which the caller keeps until the list has
    /// run; `None` if nothing was recorded. The list's root signature,
    /// pipeline, target, viewport, scissor and topology are not put back.
    pub(crate) fn record(
        host: &crate::host::Host,
        list: &ID3D12GraphicsCommandList,
        back: &ID3D12Resource,
        format: DXGI_FORMAT,
        width: u32,
        height: u32,
    ) -> Option<Vec<ID3D12Resource>> {
        let light = light(format)?;
        let ready: Vec<Prepared> = PLACES
            .iter()
            .filter(|&&place| SLOTS[place as usize].shown.load(Ordering::Acquire))
            .filter_map(|&place| ready(host, Output::new(place, width, height, format), place))
            .collect();
        if ready.is_empty() {
            return None;
        }
        let pass = pass(&host.device)?;
        let [panel, backdrop] = pass.pipelines(&host.device, format)?;
        let target = pass.target(&host.device, back);
        let draw = |pipeline: &ID3D12PipelineState, at: [u32; 2], size: [u32; 2]| {
            let across = (height as f32 * 16.0 / 9.0).min(width as f32);
            let left = (width as f32 - across) / 2.0;
            let white = crate::hdr::paper_white();
            let constants = [at[0], at[1], size[0], light, white.to_bits(), left.to_bits(), across.to_bits()];
            // SAFETY: an open list and live objects of ours; the target is a
            // render target now, and holds the rectangle.
            unsafe {
                list.SetPipelineState(pipeline);
                list.SetGraphicsRoot32BitConstants(1, constants.len() as u32, constants.as_ptr().cast(), 0);
                list.RSSetViewports(&[D3D12_VIEWPORT {
                    TopLeftX: at[0] as f32,
                    TopLeftY: at[1] as f32,
                    Width: size[0] as f32,
                    Height: size[1] as f32,
                    MinDepth: 0.0,
                    MaxDepth: 1.0,
                }]);
                let [left, top, right, bottom] = [at[0], at[1], at[0] + size[0], at[1] + size[1]].map(|v| v as i32);
                list.RSSetScissorRects(&[RECT { left, top, right, bottom }]);
                list.DrawInstanced(3, 1, 0, 0);
            }
        };
        // SAFETY: as above; the caller keeps each buffer until the list has run.
        unsafe {
            list.SetGraphicsRootSignature(&pass.root);
            list.OMSetRenderTargets(1, Some(&target), false, None);
            list.IASetPrimitiveTopology(windows::Win32::Graphics::Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            for p in &ready {
                if p.backdrop {
                    draw(&backdrop, [0, 0], [width, height]);
                }
                list.SetGraphicsRootShaderResourceView(0, p.buffer.GetGPUVirtualAddress());
                draw(&panel, p.at, p.size);
            }
        }
        Some(ready.into_iter().map(|p| p.buffer).collect())
    }

    /// The panel at `place`, drawn anew if it changed.
    fn ready(host: &crate::host::Host, output: Output, place: Place) -> Option<Prepared> {
        if place == Place::Corner && perf::off_present() {
            return perf::drawn(output);
        }
        let mut drawn = DRAWN[place as usize].lock().unwrap_or_else(|e| e.into_inner());
        if drawn.as_ref().is_some_and(|d| d.output != output) {
            *drawn = None;
        }
        let d = drawn.get_or_insert_with(|| Drawn { output, panel: None, number: 0, making: None });
        if let Some(Ok((number, at, backdrop, picture))) = d.making.take_if(|m| m.is_finished()).map(|m| m.join()) {
            d.panel = prepare(host, &picture, output, Some(at), backdrop);
            if d.panel.is_some() {
                d.number = number;
            }
        }
        if d.making.is_some() {
            return d.panel.clone();
        }
        if let Some((number, panel)) = changed_panel(place, d.number) {
            if let (Place::Middle, Content::Scene(scene)) = (place, &panel) {
                let scene = scene.clone();
                let (s, at) = scene::menu_place(&scene, output.width, output.height);
                d.making = std::thread::Builder::new()
                    .name("menu picture".into())
                    .spawn(move || (number, at, scene.backdrop, scene::raster(&scene, s)))
                    .ok();
                return d.panel.clone();
            }
            // An unrenderable replacement must not freeze the old panel.
            // Keep retrying transient upload failures on the next present.
            d.panel = None;
            let (width, height) = (output.width, output.height);
            let made = match (place, &panel) {
                (Place::Middle, Content::Grid(grid)) => {
                    let s = scale(grid, width, height);
                    let picture = (s > 0).then(|| panel.raster(Look::menu(s)))?;
                    let at = [width.checked_sub(picture.width)? / 2, height.checked_sub(picture.height)? / 2];
                    prepare(host, &picture, output, Some(at), false)
                }
                (Place::Middle, Content::Scene(_)) => None,
                (Place::Corner | Place::Top, _) => {
                    let look = corner_look(&panel, output)?;
                    let picture = panel.raster(look);
                    prepare(host, &picture, output, place_of(place, &picture, output, look.px(inset(&panel))), false)
                }
            };
            d.panel = Some(made?);
            d.number = number;
        }
        d.panel.clone()
    }

    #[cfg(test)]
    mod card_tests {
        use super::super::scene::{Align, Paint, Scene, Weight, area};
        use super::super::{Content, NUMBER, Place, hide, hide_corner, on_card, put};
        use super::*;

        /// (The places are the process's: one of these tests at a time.)
        static ALONE: std::sync::Mutex<()> = std::sync::Mutex::new(());

        /// A picture on the card with the shown panels over it: its bytes read
        /// back, and the milliseconds the card took for the panels.
        fn drawn(size: [u32; 2], format: DXGI_FORMAT, under: &[u8]) -> (Vec<u8>, f64) {
            let host = crate::host::host().expect("a D3D12 device");
            // (The menu's picture is made beside the present.)
            let output = Output::new(Place::Middle, size[0], size[1], format);
            while SLOTS[Place::Middle as usize].shown.load(Ordering::Acquire) && {
                ready(host, output, Place::Middle);
                let drawn = DRAWN[Place::Middle as usize].lock().unwrap();
                drawn.as_ref().is_none_or(|d| changed_panel(Place::Middle, d.number).is_some())
            } {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let mut kept = None;
            on_card(size, &[], format, format, under, |list, _, back| kept = record(host, list, back, format, size[0], size[1]))
        }

        /// Clear parts leave the picture as it was, whole ones cover it, and
        /// each kind of back buffer gets the colour it should.
        #[test]
        #[ignore = "requires a D3D12 adapter"]
        fn panels_lie_over_the_picture_on_every_kind_of_back_buffer() {
            let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
            let mut scene = Scene::new(100.0, 100.0);
            scene.slab(area(20.0, 20.0, 60.0, 30.0), Paint::Solid([255, 90, 60]), 1.0);
            scene.slab(area(20.0, 60.0, 60.0, 30.0), Paint::Solid([255, 255, 255]), 0.5);
            put(Place::Corner, Content::Scene(std::sync::Arc::new(scene)));
            let size = [320u32, 200];
            // 96 DPI: 0.75 of the scene, at the right edge.
            let texel = |x: f32, y: f32| ((y * 0.75) as usize * 320 + (320 - 75) + (x * 0.75) as usize) * 4;
            for (format, swap) in [(DXGI_FORMAT_R8G8B8A8_UNORM, false), (DXGI_FORMAT_B8G8R8A8_UNORM, true)] {
                let under = [40u8, 80, 120, 255].repeat(320 * 200);
                let (got, _) = drawn(size, format, &under);
                let own = |at: usize| if swap { [got[at + 2], got[at + 1], got[at]] } else { [got[at], got[at + 1], got[at + 2]] };
                assert_eq!(got[..320 * 4 * 10], under[..320 * 4 * 10], "clear above the slab");
                assert_eq!(own(texel(50.0, 35.0)), [255, 90, 60]);
                let half = own(texel(50.0, 75.0));
                let base = if swap { [120u8, 80, 40] } else { [40, 80, 120] };
                assert!((0..3).all(|c| half[c].abs_diff(((u16::from(base[c]) + 255) / 2) as u8) <= 2), "{half:?}");
            }
            hide_corner();
        }

        /// Prints what the menu and the full F9 take on the card, and one
        /// drawing of the menu on the processor.
        #[test]
        #[ignore = "requires a D3D12 adapter; a measurement"]
        fn both_panels_over_a_frame() {
            let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
            let mut menu = Scene::new(1480.0, 1080.0);
            menu.backdrop = true;
            for i in 0..8 {
                menu.slab(area(690.0, 236.0 + 80.0 * i as f32, 740.0, 70.0), Paint::Horizontal([255, 90, 60], [255, 61, 139]), 0.7);
                menu.text(730.0, 271.0 + 80.0 * i as f32, "FRAME GENERATION", 33.0, Weight::Display, [255; 3], Align::Left);
            }
            for size in [[1920u32, 1080], [2560, 1440], [3840, 2160], [3440, 1440]] {
                let under = [90u8, 110, 130, 255].repeat((size[0] * size[1]) as usize);
                let mut took = Vec::new();
                for what in ["menu", "F9", "both"] {
                    if what != "F9" {
                        put(Place::Middle, Content::Scene(std::sync::Arc::new(menu.clone())));
                    }
                    if what != "menu" {
                        put(Place::Corner, Content::Scene(std::sync::Arc::new(perf::sample_panel())));
                    }
                    let mut times: Vec<f64> = (0..9).map(|_| drawn(size, DXGI_FORMAT_R8G8B8A8_UNORM, &under).1).collect();
                    times.sort_by(f64::total_cmp);
                    took.push(format!("{what} {:.3} ms", times[4]));
                    hide();
                    hide_corner();
                }
                let began = std::time::Instant::now();
                let (s, _) = scene::menu_place(&menu, size[0], size[1]);
                let _ = scene::raster(&menu, s);
                println!("{size:?}: card: {}; one drawing of the menu on the processor {:.1} ms", took.join(", "), began.elapsed().as_secs_f64() * 1000.0);
            }
            assert!(NUMBER.load(Ordering::Relaxed) > 0);
        }
    }

    #[cfg(test)]
    mod panel_scale_tests {
        use super::super::{Band, Panel, Row, Span, Tone, ask_panel_scale, panel_scale, raster, size};
        use super::*;

        #[test]
        fn panel_scale_preserves_default_rounding_and_accounts_for_desktop_scale() {
            for (percent, expected) in [(75, 0.5625), (100, 0.75), (125, 0.9375), (150, 1.125), (200, 1.5)] {
                assert_eq!(scale_for(96, 1080, 1080, percent), expected);
            }
            assert_eq!(scale_for(120, 1080, 1080, 100), 1.0);
            assert_eq!(scale_for(144, 2160, 2160, 200), 2.25);
            assert_eq!(scale_for(144, 2160, 1080, 200), 1.125);
            assert_eq!(scale_for(96, 2160, 720, 75), 0.5);
            assert_eq!(scale_for(96, 0, 720, 100), 0.75);
        }

        #[test]
        fn only_f9_uploads_are_invalidated_by_a_panel_scale_change() {
            let output = |place| Output::new(place, 1920, 1080, DXGI_FORMAT_R8G8B8A8_UNORM);
            let original = PLACES.map(output);
            assert_eq!(panel_scale(), 100);
            for (asked, kept) in [(50, 75), (75, 75), (125, 125), (200, 200), (900, 200), (100, 100)] {
                ask_panel_scale(asked);
                let [menu, corner, banner] = PLACES.map(output);
                assert_eq!(corner.panel_percent, Some(kept));
                assert_eq!(corner == original[1], kept == 100);
                assert_eq!(menu, original[0]);
                assert_eq!(banner, original[2]);
            }
        }

        #[test]
        fn large_panels_fit_both_axes_down_to_the_glyph_floor() {
            let row = Row { spans: vec![Span { column: 0, text: "x".repeat(30), tone: Tone::Text }], band: Band::Plain };
            let panel = Panel { columns: 30, rows: vec![row; 40] };
            let fit = |width, height, dpi, panel_percent| {
                let output = Output { width, height, format: DXGI_FORMAT_R8G8B8A8_UNORM, panel_percent };
                fit_corner(&Content::Grid(std::sync::Arc::new(panel.clone())), output, dpi, height)
            };
            for scale in [0.5, 0.5625, 0.75, 0.9375, 1.125, 1.5] {
                let look = Look::corner(scale);
                let (w, h) = size(&panel, &look);
                let width = look.px(w + 2 * CORNER_INSET);
                let height = look.px(h + 2 * CORNER_INSET);
                assert_eq!(fit(width, 2160, 96, Some(200)), Some(look));
                assert_eq!(fit(3840, height, 96, Some(200)), Some(look));
            }
            // Even 75% at 200% desktop DPI would exceed a 720p output.
            for percent in [75, 100, 200] {
                let look = fit(1280, 720, 192, Some(percent)).unwrap();
                let picture = raster(&panel, look);
                assert_eq!(look.scale, 0.75);
                assert!(picture.width + 2 * look.px(CORNER_INSET) <= 1280);
                assert!(picture.height + 2 * look.px(CORNER_INSET) <= 720);
            }
            assert!(fit(1280, 720, 192, None).is_none());
            assert!(fit(640, 360, 96, Some(200)).is_none());
        }
    }
}

#[cfg(test)]
mod theme_tests {
    use super::*;

    #[test]
    fn small_f9_glyphs_keep_the_last_partial_column() {
        let look = Look::corner(0.5625); // 75% at 96 DPI.
        let mut panel = Panel { columns: 5, rows: vec![Row { band: Band::Plain, spans: vec![] }] };
        let blank = raster(&panel, look);
        panel.rows[0].spans.push(Span { column: 2, text: "H".into(), tone: Tone::Text });
        let image = raster(&panel, look);
        let x = look.px(look.margin + 2 * CELL_W + 1) + 5;
        assert!((0..image.height).any(|y| {
            let i = (y * image.width + x) as usize;
            image.pixels[i] != blank.pixels[i]
        }));
    }

    #[test]
    fn scene_points_follow_the_menu_wherever_it_is_placed() {
        let scene = Scene::new(1480.0, 1080.0);
        for (width, height) in [(1280u32, 720u32), (1920, 1080), (3840, 2160), (3440, 1440), (1024, 768)] {
            let (s, [left, top]) = scene::menu_place(&scene, width, height);
            let cursor = [(left as f32 + 100.0 * s) / width as f32, (top as f32 + 50.0 * s) / height as f32];
            let [x, y] = point_on(&scene, (width, height), cursor).unwrap();
            assert!((x - 100.0).abs() < 0.01 && (y - 50.0).abs() < 0.01, "{width}x{height}: {x} {y}");
        }
    }

    #[test]
    fn overlay_palette_parses_presets_and_token_overrides() {
        assert_eq!(OverlayPalette::parse("ember"), OverlayPalette::EMBER);
        assert_eq!(OverlayPalette::parse("paper"), OverlayPalette::PAPER);
        assert_eq!(OverlayPalette::parse("ink"), OverlayPalette::INK);
        assert_eq!(OverlayPalette::parse("unknown"), OverlayPalette::MORELARPVNZ);
        assert_eq!(OverlayPalette::parse("bogdy"), OverlayPalette::MORELARPVNZ);
        assert_eq!(OverlayPalette::parse("morelarpvnz"), OverlayPalette::MORELARPVNZ);

        let custom = OverlayPalette::parse("obsidian;accent=#ff5500;bg=#101010;ok=#00ff88");
        assert_eq!(custom.bg, [0x10, 0x10, 0x10]);
        assert_eq!(custom.accent, [0xff, 0x55, 0x00]);
        assert_eq!(custom.ok, [0x00, 0xff, 0x88]);
        assert_eq!(custom.fg, OverlayPalette::OBSIDIAN.fg);
    }
}
