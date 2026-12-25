//! How the F10 menu looks: the layout (in the scene's logical units, the
//! one the mouse is tested against too) and its drawing.

use bogdy_gpu::overlay::scene::{Align, Area, Item, Paint, Rgb, Scene, Weight, area, part, text_width};
use bogdy_gpu::overlay::neon;

/// The scene stands at the left of a 1920 x 1080 screen; the F9 panel has
/// what is right of it.
const WIDTH: f32 = 1480.0;
const HEIGHT: f32 = 1080.0;
const LEFT: f32 = 96.0;
/// Rows shown at once; the list scrolls past them.
pub(super) const VISIBLE: usize = 8;
const ROW_X: f32 = 690.0;
const ROW_W: f32 = 740.0;
const ROW_AT: f32 = 236.0;
const ROW_H: f32 = 62.0;
/// The selected row's height, and the space between rows.
const CHOSEN_H: f32 = 90.0;
const ROW_GAP: f32 = 8.0;
/// Where a row's words start and end.
const WORDS_LEFT: f32 = ROW_X + 40.0;
const WORDS_RIGHT: f32 = ROW_X + ROW_W - 40.0;
/// The room of the selected row's arrows, on either side of its value.
const ARROW_W: f32 = 44.0;
/// The widest a value is drawn; a wider one is drawn smaller.
const VALUE_MOST: f32 = 340.0;
/// A slider's track and its reset button.
pub(super) const TRACK_START: f32 = 1080.0;
pub(super) const TRACK_END: f32 = 1284.0;
pub(super) const RESET_START: f32 = 1306.0;
pub(super) const RESET_END: f32 = 1396.0;
const CLOSE: Area = area(1386.0, 72.0, 44.0, 44.0);
/// The selected row's when and status, under the rows.
const DETAIL: Area = area(ROW_X, 834.0, ROW_W, 74.0);
/// The categories: the shown one large, two before and two after it. Each
/// place's distance from the shown one, its middle, type size and colour.
const WHEEL: [(isize, f32, f32, Rgb); 5] = [
    (-2, 258.0, 46.0, [128, 126, 134]),
    (-1, 321.0, 58.0, [184, 183, 188]),
    (0, 412.0, 104.0, neon::IVORY),
    (1, 503.0, 58.0, [184, 183, 188]),
    (2, 568.0, 46.0, [128, 126, 134]),
];
const WHEEL_W: f32 = 560.0;
const HOT: Paint = Paint::Horizontal(neon::ACCENT, neon::ACTIVE);

/// A badge's words and colour: how the row's change is applied.
pub(super) type Badge = (&'static str, Rgb);

#[derive(Default)]
pub(super) struct RowView {
    pub label: String,
    pub value: String,
    pub badge: Option<Badge>,
    /// The value can be stepped with the arrows.
    pub arrows: bool,
    /// The value is being chosen.
    pub editing: bool,
    /// A slider row: where its mark is, 0 to 1.
    pub slider: Option<f32>,
    /// The value is fixed, or not used now.
    pub quiet: bool,
}

#[derive(Default)]
pub(super) struct View {
    /// What the header says under the wordmark.
    pub subtitle: String,
    /// The frame's way this run: render size, upscaler, output size.
    pub chain: Vec<(String, Rgb)>,
    /// "Restart needed", while a saved choice waits for one.
    pub pending: Option<String>,
    /// The categories: name and whether it is the shown one.
    pub categories: Vec<(&'static str, bool)>,
    pub about_title: &'static str,
    pub rows: Vec<RowView>,
    /// The first row shown, the selected one and how many there are.
    pub first: usize,
    pub selected: usize,
    pub total: usize,
    /// The selected row's description, when it applies, and the status or
    /// note.
    pub about: String,
    pub effect: (String, Rgb),
    pub status: (String, Rgb),
    /// Key or button, and what it does.
    pub hints: Vec<(&'static str, &'static str)>,
}

/// What of a row was clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Spot {
    Previous,
    Next,
    Body,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hit {
    Close,
    /// The nth category shown.
    Category(usize),
    /// The nth row shown.
    Row(usize, Spot),
}

/// What the mouse is tested against: the parts of the menu as last drawn.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Shape {
    pub categories: usize,
    /// The shown category.
    pub category: usize,
    pub rows: usize,
    /// Which of the rows is the selected one.
    pub chosen: usize,
    /// Where its value starts, if arrows stand beside it.
    pub value: Option<f32>,
}

pub(super) fn shape(v: &View) -> Shape {
    let chosen = v.selected.saturating_sub(v.first);
    let arrows = v.rows.get(chosen).filter(|r| r.arrows && r.slider.is_none());
    Shape {
        categories: v.categories.len(),
        category: v.categories.iter().position(|c| c.1).unwrap_or(0),
        rows: v.rows.len(),
        chosen,
        value: arrows.map(|r| WORDS_RIGHT - ARROW_W - value_width(r)),
    }
}

fn value_width(r: &RowView) -> f32 {
    text_width(&r.value, CHOSEN_VALUE, Weight::Display).min(VALUE_MOST)
}

/// The type of a row, of the selected one, and of its value.
const PLAIN: f32 = 28.0;
const CHOSEN_LABEL: f32 = 33.0;
const CHOSEN_VALUE: f32 = 44.0;

fn inside(a: Area, [x, y]: [f32; 2]) -> bool {
    x >= a.x && x < a.x + a.w && y >= a.y && y < a.y + a.h
}

/// The category at a place `away` from the shown one of `count`; `None`
/// where the wheel would show one twice.
fn on_wheel(away: isize, category: usize, count: usize) -> Option<usize> {
    let count = count as isize;
    let twice = if away > 0 { 2 * away >= count + 1 } else { -2 * away >= count };
    (count > 0 && !twice).then(|| (category as isize + away).rem_euclid(count) as usize)
}

fn row_area(slot: usize, chosen: usize) -> Area {
    let taller = if slot > chosen { CHOSEN_H - ROW_H } else { 0.0 };
    let h = if slot == chosen { CHOSEN_H } else { ROW_H };
    area(ROW_X, ROW_AT + (ROW_H + ROW_GAP) * slot as f32 + taller, ROW_W, h)
}

/// The vertical middle of row `slot`, with row `chosen` selected.
pub(super) fn row_middle(slot: usize, chosen: usize) -> f32 {
    let a = row_area(slot, chosen);
    a.y + a.h / 2.0
}

pub(super) fn hit(point: [f32; 2], shape: Shape) -> Option<Hit> {
    if inside(CLOSE, point) {
        return Some(Hit::Close);
    }
    for (away, middle, size, _) in WHEEL {
        if let Some(i) = on_wheel(away, shape.category, shape.categories)
            && inside(area(LEFT - 16.0, middle - size / 2.0, WHEEL_W, size), point)
        {
            return Some(Hit::Category(i));
        }
    }
    let slot = (0..shape.rows).find(|&i| {
        let a = row_area(i, shape.chosen);
        inside(area(a.x, a.y - ROW_GAP / 2.0, a.w, a.h + ROW_GAP), point)
    })?;
    let x = point[0];
    let spot = match shape.value.filter(|_| slot == shape.chosen) {
        Some(value) if (value - ARROW_W..value).contains(&x) => Spot::Previous,
        Some(_) if (WORDS_RIGHT - ARROW_W..ROW_X + ROW_W).contains(&x) => Spot::Next,
        _ => Spot::Body,
    };
    Some(Hit::Row(slot, spot))
}

fn header(s: &mut Scene, v: &View) {
    s.logo(area(LEFT, 72.0, 44.0, 44.0));
    s.text(LEFT + 62.0, 86.0, "MORELARPVNZ AMD", 34.0, Weight::Display, neon::IVORY, Align::Left);
    s.text(LEFT + 62.0, 116.0, v.subtitle.as_str(), 16.0, Weight::Semibold, neon::DIM, Align::Left);
    let mut parts = Vec::new();
    for (i, (text, colour)) in v.chain.iter().enumerate() {
        if i > 0 {
            parts.push(part("\u{2192}", 19.0, Weight::Semibold, neon::DIM));
        }
        parts.push(part(text.as_str(), 19.0, Weight::Semibold, *colour));
    }
    s.flow(CLOSE.x - 26.0, 86.0, Align::Right, 9.0, parts);
    if let Some(pending) = &v.pending {
        s.text(CLOSE.x - 26.0, 116.0, pending.as_str(), 16.0, Weight::Semibold, neon::AMBER, Align::Right);
    }
    s.slab(CLOSE, Paint::Solid(neon::GROUND), 0.62);
    s.text(CLOSE.x + CLOSE.w / 2.0, CLOSE.y + CLOSE.h / 2.0, "\u{00D7}", 30.0, Weight::Semibold, neon::IVORY, Align::Center);
}

fn wheel(s: &mut Scene, v: &View) {
    let shown = v.categories.iter().position(|c| c.1).unwrap_or(0);
    for (away, middle, size, colour) in WHEEL {
        if let Some(i) = on_wheel(away, shown, v.categories.len()) {
            s.text_fit(LEFT, middle, v.categories[i].0.to_uppercase(), size, Weight::Display, colour, Align::Left, WHEEL_W - 20.0);
        }
    }
}

fn row(s: &mut Scene, slot: usize, chosen: usize, r: &RowView) {
    let a = row_area(slot, chosen);
    let middle = a.y + a.h / 2.0;
    let selected = slot == chosen;
    if selected {
        s.slab(a, HOT, 1.0);
    } else {
        s.slab(a, Paint::Solid(neon::GROUND), 0.6);
    }
    let value_left = if r.slider.is_some() { slider(s, middle, r) } else { value(s, middle, r, selected) };
    // How the change is applied, where it is not at once.
    let badge = r.badge.filter(|b| b.1 != neon::MINT);
    let colour = |own: Rgb| if selected { neon::IVORY } else { own };
    let badge_wide = badge.map_or(0.0, |(text, _)| text_width(text, 14.0, Weight::Semibold) + 14.0);
    let room = value_left - 22.0 - WORDS_LEFT - badge_wide;
    let (label, size, weight) = if selected {
        (r.label.to_uppercase(), CHOSEN_LABEL, Weight::Display)
    } else {
        (r.label.clone(), PLAIN, Weight::Bold)
    };
    let wide = text_width(&label, size, weight).min(room);
    s.text_fit(WORDS_LEFT, middle, label, size, weight, neon::IVORY, Align::Left, room);
    if let Some((text, own)) = badge {
        s.text(WORDS_LEFT + wide + 14.0, middle, text, 14.0, Weight::Semibold, colour(own), Align::Left);
    }
}

/// Draws a row's value at its right; where it starts, arrow and all.
fn value(s: &mut Scene, middle: f32, r: &RowView, selected: bool) -> f32 {
    if !selected {
        let colour = if r.quiet { neon::DIM } else { neon::IVORY };
        let wide = text_width(&r.value, PLAIN, Weight::Bold).min(VALUE_MOST);
        s.text_fit(WORDS_RIGHT, middle, r.value.as_str(), PLAIN, Weight::Bold, colour, Align::Right, VALUE_MOST);
        return WORDS_RIGHT - wide;
    }
    let wide = value_width(r);
    let right = if r.arrows { WORDS_RIGHT - ARROW_W } else { WORDS_RIGHT };
    // The value being chosen stands on white.
    let colour = if r.editing {
        s.slab(area(right - wide - 14.0, middle - 28.0, wide + 28.0, 56.0), Paint::Solid(neon::IVORY), 1.0);
        [214, 26, 98]
    } else {
        neon::IVORY
    };
    s.text_fit(right, middle, r.value.as_str(), CHOSEN_VALUE, Weight::Display, colour, Align::Right, VALUE_MOST);
    if !r.arrows {
        return right - wide - 14.0;
    }
    for (x, glyph) in [(right - wide - ARROW_W / 2.0 - 6.0, "\u{2039}"), (WORDS_RIGHT - ARROW_W / 2.0 + 10.0, "\u{203A}")] {
        s.text(x, middle, glyph, 40.0, Weight::Display, neon::IVORY, Align::Center);
    }
    right - wide - ARROW_W
}

/// Draws a slider row's value, track and reset; where they start.
fn slider(s: &mut Scene, middle: f32, r: &RowView) -> f32 {
    let mark = r.slider.unwrap_or(0.0).clamp(0.0, 1.0);
    const MOST: f32 = 130.0;
    let right = TRACK_START - 20.0;
    s.text_fit(right, middle, r.value.as_str(), PLAIN, Weight::Display, neon::IVORY, Align::Right, MOST);
    let long = TRACK_END - TRACK_START;
    s.slab(area(TRACK_START, middle - 4.0, long, 8.0), Paint::Solid(neon::IVORY), 0.35);
    s.slab(area(TRACK_START, middle - 4.0, (long * mark).max(1.0), 8.0), Paint::Solid(neon::IVORY), 1.0);
    s.slab(area(TRACK_START + long * mark - 5.0, middle - 15.0, 10.0, 30.0), Paint::Solid(neon::IVORY), 1.0);
    s.slab(area(RESET_START, middle - 16.0, RESET_END - RESET_START, 32.0), Paint::Solid(neon::GROUND), 0.62);
    s.text_fit((RESET_START + RESET_END) / 2.0, middle, "Reset", 16.0, Weight::Semibold, neon::IVORY, Align::Center, 70.0);
    right - text_width(&r.value, PLAIN, Weight::Display).min(MOST)
}

/// The selected row in words: what it does under the categories, when it
/// applies and how it stands under the rows.
fn detail(s: &mut Scene, v: &View) {
    s.slab(area(LEFT + 1.0, 700.0, 120.0, 8.0), HOT, 1.0);
    s.items.push(Item::Paragraph {
        x: LEFT,
        y: 742.0,
        width: 500.0,
        pitch: 26.0,
        lines: 9,
        text: v.about.clone(),
        size: 19.0,
        colour: neon::IVORY,
    });
    s.slab(DETAIL, Paint::Solid(neon::GROUND), 0.6);
    let room = WORDS_RIGHT - WORDS_LEFT;
    for (y, (text, colour)) in [(DETAIL.y + 24.0, &v.effect), (DETAIL.y + 51.0, &v.status)] {
        s.text_max(WORDS_LEFT, y, text.as_str(), 17.0, Weight::Semibold, *colour, room);
    }
}

fn footer(s: &mut Scene, v: &View) {
    let mut parts = Vec::new();
    for (i, &(key, what)) in v.hints.iter().enumerate() {
        let key = if i > 0 { format!("     {key}") } else { key.to_owned() };
        parts.push(part(key, 18.0, Weight::Semibold, neon::IVORY));
        parts.push(part(what, 18.0, Weight::Semibold, neon::DIM));
    }
    s.flow(LEFT, 1008.0, Align::Left, 8.0, parts);
}

pub(super) fn draw(v: &View) -> Scene {
    let mut s = Scene::new(WIDTH, HEIGHT);
    s.backdrop = true;
    header(&mut s, v);
    wheel(&mut s, v);
    let above = ROW_AT - 28.0;
    s.text_max(WORDS_LEFT - 12.0, above, v.about_title, 18.0, Weight::Semibold, neon::TEXT, 580.0);
    if v.total > 0 {
        let count = format!("{} / {}", v.selected + 1, v.total);
        s.text(WORDS_RIGHT + 12.0, above, count, 18.0, Weight::Semibold, neon::TEXT, Align::Right);
    }
    let chosen = v.selected.saturating_sub(v.first);
    for (slot, r) in v.rows.iter().enumerate() {
        row(&mut s, slot, chosen, r);
    }
    if v.total > VISIBLE {
        let last = row_area(VISIBLE - 1, 0);
        let track = area(ROW_X + ROW_W + 20.0, ROW_AT, 4.0, last.y + last.h - ROW_AT);
        s.rect(track, Paint::Solid(neon::IVORY), 0.25);
        let (part, at) = (VISIBLE as f32 / v.total as f32, v.first as f32 / v.total as f32);
        s.rect(area(track.x, track.y + track.h * at, track.w, track.h * part), Paint::Vertical(neon::ACCENT, neon::ACTIVE), 1.0);
    }
    detail(&mut s, v);
    footer(&mut s, v);
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wheel_shows_no_category_twice() {
        for count in 1..=10 {
            for shown in 0..count {
                let mut seen: Vec<usize> = WHEEL.iter().filter_map(|w| on_wheel(w.0, shown, count)).collect();
                assert!(seen.contains(&shown));
                assert_eq!(seen.len(), count.min(5), "{count}");
                seen.sort_unstable();
                seen.dedup();
                assert_eq!(seen.len(), count.min(5), "{count}");
            }
        }
    }

    /// Selecting the row under the mouse makes it taller: the mouse must
    /// still be on it, or the selection would jump back and forth.
    #[test]
    fn a_row_keeps_the_mouse_when_it_is_selected() {
        let shape = |chosen| Shape { categories: 10, rows: VISIBLE, chosen, ..Shape::default() };
        for before in 0..VISIBLE {
            for tenth in 0..7000 {
                let point = [900.0, ROW_AT + tenth as f32 / 10.0];
                if let Some(Hit::Row(slot, _)) = hit(point, shape(before)) {
                    assert_eq!(hit(point, shape(slot)), Some(Hit::Row(slot, Spot::Body)), "{before} {point:?}");
                }
            }
        }
    }

    #[test]
    fn nothing_overlaps_and_all_is_inside() {
        for chosen in 0..VISIBLE {
            for slot in 1..VISIBLE {
                let (above, below) = (row_area(slot - 1, chosen), row_area(slot, chosen));
                assert_eq!(above.y + above.h + ROW_GAP, below.y);
            }
            let last = row_area(VISIBLE - 1, chosen);
            assert!(last.y + last.h < DETAIL.y);
        }
        assert!(DETAIL.y + DETAIL.h < HEIGHT);
        assert!(ROW_X + ROW_W + bogdy_gpu::overlay::scene::LEAN * CHOSEN_H < WIDTH);
        for pair in WHEEL.windows(2) {
            // (Capitals are 0.7 of their size.)
            assert!(pair[0].1 + pair[0].2 * 0.35 < pair[1].1 - pair[1].2 * 0.35);
        }
    }
}
