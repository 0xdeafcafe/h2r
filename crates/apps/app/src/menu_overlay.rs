//! The debug menu over the game (docs/extensions/debug-menu/debug-menu.md "Layout"), in the
//! look of the original game's debug menu: the lines `debug_menu::layout` makes, in the
//! watermark's font, CPU rasterised into one texture when they change (or when the selected
//! row's bar pulses on), drawn as one quad.
//!
//! The original (`c_debug_menu::render` and its items) draws, on a 640x480 screen from the
//! point (120, 120):
//!
//! | Part | Original | Here |
//! |---|---|---|
//! | panel | `tv_blue`, from 70 left of the point to 410 right of it, one 20-high row for the title, each item and each caption | [`TV_BLUE`], [`LEFT`] + the bars + [`RIGHT`] wide, a [`PITCH`] row a line; the bars the original's 400 ([`CLASSIC_BAR_W`]) on a [`Look::Classic`] page, [`BAR_W`] on ours |
//! | title | a `grey` bar 400 wide, 2 to 16 down its row; text `tv_magenta`, black shadow | the same bar and colours, the layout's title text |
//! | item | a `tv_white` bar like the title's, the selected one pulsing from black towards `tv_white`; a disabled item has none | the same; the selected row keeps its bar when greyed, so the cursor is seen |
//! | item text | its number (`index + 1`) 7 right of the point, its name 25 right; `tv_green` an item that opens a menu, `tv_orange` a command, `grey` a global, black a disabled one | the number [`RowInfo::number`] (headings take none), the name [`LABEL_X`] right, the colours by the row's kind; a selected global [`TV_WHITE`], a greyed row [`DISABLED`] |
//! | value | in a 60-wide box with the item's bar, left of the point | a value that fits [`VALUE_CELLS`] in that box, a longer one at the bar's right end; `< >` there on a row that steps |
//! | caption | a row like the title under the items, `tv_magenta` on `grey` | every other line (status, search, help, results, controls); headings magenta, the rest by [`colour`] |
//!
//! Lengths are the original's times 0.8 in font pixels ([`PITCH`] 16 for its 20). Fills are
//! opaque: `debug_menu_draw_rect` takes an alpha but draws in the colour's own (1). A lone
//! result while the menu is closed is a plate of captions.

use debug_menu::layout::{self, Look, RowInfo, RowKind};
use debug_menu::{Line, Tone};

use crate::NoticeKind;
use crate::overlay::Sprite;
use crate::scale::Viewport;
use crate::watermark::{CELL, glyph};

/// The original's colours (`debug_real_argb_*`, alpha 1), in 8-bit RGB.
/// `tv_blue` (0.2, 0.2, 0.45): the panel.
pub const TV_BLUE: [u8; 3] = [51, 51, 115];
/// `grey` (0.3, 0.42, 0.33): the title and caption bars, a global's text.
pub const GREY: [u8; 3] = [77, 107, 84];
/// `tv_white` (0.8, 0.8, 0.75): an item's bar.
pub const TV_WHITE: [u8; 3] = [204, 204, 191];
/// `tv_magenta` (0.7, 0.05, 0.7): the title and caption text.
pub const TV_MAGENTA: [u8; 3] = [179, 13, 179];
/// `tv_orange` (1, 0.5, 0): a command's text.
pub const TV_ORANGE: [u8; 3] = [255, 128, 0];
/// `tv_green` (0.05, 0.65, 0.05): the text of an item that opens a menu.
pub const TV_GREEN: [u8; 3] = [13, 166, 13];
/// Black: the text shadow.
pub const BLACK: [u8; 3] = [0, 0, 0];
/// The original's `white` (0.9, 0.9, 0.8): a result that is done.
pub const WHITE: [u8; 3] = [230, 230, 204];
/// A greyed row's text: `tv_white` at three quarters. The original's black is lost on
/// `tv_blue`.
pub const DISABLED: [u8; 3] = [153, 153, 143];
const TV_WHITE_F: [f32; 3] = [0.8, 0.8, 0.75];

/// A row: the original's 20.
pub const PITCH: u32 = 16;
/// A bar's top and bottom in its row: the original's 2 and 16.
const BAR_TOP: u32 = 2;
const BAR_BOTTOM: u32 = 13;
/// The glyphs' top in a row, inside the bar.
const TEXT_TOP: u32 = 3;
/// The value column left of the bars: the original's 70.
pub const LEFT: u32 = 56;
/// The value box: the original's 5 to 65 of those 70, its text 2 in.
const VALUE_BOX: std::ops::Range<u32> = 4..52;
const VALUE_TEXT: u32 = 6;
/// The longest value the box holds, in characters.
pub const VALUE_CELLS: usize = 5;
/// The number, from the bars' left: the original's 7.
const NUM_X: u32 = 6;
/// The least room between a number and its name: a cell.
const NUM_GAP: u32 = CELL;
/// The name, from the bars' left: the original's 25 is 20; 32 holds two digits of this font
/// and [`NUM_GAP`] after them.
pub const LABEL_X: u32 = 32;
/// The bars of a [`Look::Standard`] page: the name and value columns of a layout row (its
/// marks aside) and room at the end.
pub const BAR_W: u32 = LABEL_X + (layout::COLS as u32 - 2) * CELL + 4;
/// The bars of a [`Look::Classic`] page: the original's 400, which holds
/// [`layout::CLASSIC_COLS`] of this font.
pub const CLASSIC_BAR_W: u32 = layout::CLASSIC_COLS as u32 * CELL;
/// The panel past the bars' right end: the original's 10.
const RIGHT: u32 = 8;
/// A rule is a gap of half a row: the original has none.
const RULE_H: u32 = PITCH / 2;
/// A lone result's text from its plate's left.
const PLATE_TEXT: u32 = 4;
/// The shadow's offset (the original's string shadow; its offset is the text renderer's).
const SHADOW: u32 = 1;
/// Distance kept from the image's edges (and a plate the panel keeps clear of), in font pixels.
const MARGIN: u32 = 6;
/// The original's point, on its 640x480 screen: the bars' left and the title row's top.
const ORIGIN: (u32, u32) = (120, 120);
/// The original's screen.
const SCREEN: (u32, u32) = (640, 480);

/// A tone's text colour on a caption (a line that is no row), on its grey bar: the title and
/// headings the original's `tv_magenta`; help, status and controls `tv_white`, as magenta on
/// grey is hard to read at length; a result `white`, a failure `tv_orange`.
pub fn colour(t: Tone) -> [u8; 3] {
    match t {
        Tone::Title | Tone::Heading => TV_MAGENTA,
        Tone::Hint | Tone::Normal | Tone::Selected | Tone::Greyed | Tone::Rule => TV_WHITE,
        Tone::Done => WHITE,
        Tone::Error => TV_ORANGE,
    }
}

/// How a window notice reads inside the open menu
/// (`debug_menu::layout::lines_with`).
pub fn notice_tone(kind: NoticeKind) -> Tone {
    match kind {
        NoticeKind::Info => Tone::Hint,
        NoticeKind::Ready => Tone::Done,
        NoticeKind::Error | NoticeKind::Crashed => Tone::Error,
    }
}

/// The original menu's time (`debug_menu_get_time`): milliseconds times 0.03, rounded.
pub fn menu_time(ms: u64) -> u64 {
    (ms as f64 * 0.03).round() as u64
}

/// How far the selected bar is from black towards `tv_white` at menu time `t`
/// (`c_debug_menu_item::get_background_color`): over 80 steps, up from 0.05 to 0.45 and
/// back.
pub fn glow(t: u64) -> f32 {
    let f = (t % 80) as f32 * (1.0 / 79.0);
    let k = if 0.5 > f { f * 2.0 } else { 1.0 - (f - 0.5) * 2.0 };
    k * 0.4 + 0.05
}

/// The selected bar's colour at `glow`.
pub fn selected_bar(glow: f32) -> [u8; 3] {
    TV_WHITE_F.map(|c| (c * glow * 255.0).round().clamp(0.0, 255.0) as u8)
}

/// Whether `lines` are the open menu (a title bar first), not a lone result.
fn is_menu(lines: &[Line]) -> bool {
    lines.first().is_some_and(|l| l.tone == Tone::Title)
}

/// The open menu's look, from its title line ([`Line::look`]).
fn look(lines: &[Line]) -> Look {
    lines.first().filter(|l| l.tone == Tone::Title).and_then(|l| l.look).unwrap_or_default()
}

/// The bars' width for `look`, in font pixels.
pub fn bar_w(look: Look) -> u32 {
    match look {
        Look::Standard => BAR_W,
        Look::Classic => CLASSIC_BAR_W,
    }
}

/// Each line's top and the panel's height, in font pixels.
fn tops(lines: &[Line]) -> (Vec<u32>, u32) {
    let mut out = Vec::with_capacity(lines.len());
    let mut y = 0;
    for l in lines {
        out.push(y);
        y += if l.tone == Tone::Rule { RULE_H } else { PITCH };
    }
    (out, y)
}

/// The panel's width in font pixels: the menu's is fixed, so it does not change from page to
/// page; a lone result's fits its text.
fn width(lines: &[Line]) -> u32 {
    if is_menu(lines) {
        return LEFT + bar_w(look(lines)) + RIGHT;
    }
    let text = lines.iter().map(|l| l.text.chars().count()).max().unwrap_or(0) as u32;
    if text == 0 { 0 } else { 2 * PLATE_TEXT + text * CELL }
}

/// The panel for `lines` at `scale`: (width, height) in pixels.
pub fn size(lines: &[Line], scale: u32) -> (u32, u32) {
    let w = width(lines);
    if w == 0 || lines.is_empty() {
        return (0, 0);
    }
    let s = scale.max(1);
    let (_, h) = tops(lines);
    (w * s, h * s)
}

/// The 4:3 frame the original was drawn for, centred in `area`: the whole height of a
/// widescreen image.
pub fn frame(area: Viewport) -> Viewport {
    let width = area.width.min(area.height * SCREEN.0 / SCREEN.1);
    let height = width * SCREEN.1 / SCREEN.0;
    Viewport { x: area.x + (area.width - width) / 2, y: area.y + (area.height - height) / 2, width, height }
}

/// The scale the original's proportions give in `area` (a 640x480 unit is 0.8 font pixels),
/// smaller until the panel fits.
pub fn scale_in(lines: &[Line], area: Viewport) -> u32 {
    let f = frame(area);
    let mut s = (f.height * 5 / (SCREEN.1 * 4)).max(1);
    while s > 1 {
        let (w, h) = size(lines, s);
        if w + 2 * MARGIN * s <= area.width && h + 2 * MARGIN * s <= area.height {
            break;
        }
        s -= 1;
    }
    s
}

/// Whether two rectangles share a pixel.
pub fn intersects(a: Viewport, b: Viewport) -> bool {
    !a.is_empty()
        && !b.is_empty()
        && a.x < b.x + b.width
        && b.x < a.x + a.width
        && a.y < b.y + b.height
        && b.y < a.y + a.height
}

/// Where the panel goes in `area`, and at what scale. The menu's bars start at the original's
/// point in the 4:3 [`frame`]; a lone result goes in the top left. Either is kept inside the
/// image, and moved down below any of `avoid` (the window's banner and editor plate) it would
/// cover.
pub fn place(lines: &[Line], area: Viewport, avoid: &[Viewport]) -> (u32, (u32, u32)) {
    let s = scale_in(lines, area);
    let (width, height) = size(lines, s);
    let margin = MARGIN * s;
    let (x, y) = if is_menu(lines) {
        let f = frame(area);
        let x = (f.x + f.width * ORIGIN.0 / SCREEN.0).saturating_sub(LEFT * s);
        (x, f.y + f.height * ORIGIN.1 / SCREEN.1)
    } else {
        (area.x + margin, area.y + margin)
    };
    let inside = |at: u32, start: u32, room: u32, len: u32| {
        let last = (start + room).saturating_sub(margin + len);
        at.min(last).max(start + margin)
    };
    let x = inside(x, area.x, area.width, width);
    let mut y = inside(y, area.y, area.height, height);
    // Each step moves strictly down, past a rect it covered.
    while let Some(below) = avoid
        .iter()
        .filter(|a| intersects(Viewport { x, y, width, height }, **a))
        .map(|a| a.y + a.height)
        .max()
    {
        y = below + margin;
    }
    (s, (x, y))
}

/// An RGBA image being drawn, in font pixels at `s` image pixels each.
struct Canvas {
    w: u32,
    h: u32,
    s: u32,
    px: Vec<u8>,
}

impl Canvas {
    /// Fills `x` by `y` (font pixels) with `rgb`, opaque.
    fn fill(&mut self, x: std::ops::Range<u32>, y: std::ops::Range<u32>, rgb: [u8; 3]) {
        let s = self.s;
        for yy in (y.start * s)..(y.end * s).min(self.h) {
            for xx in (x.start * s)..(x.end * s).min(self.w) {
                let o = ((yy * self.w + xx) * 4) as usize;
                self.px[o..o + 3].copy_from_slice(&rgb);
                self.px[o + 3] = 255;
            }
        }
    }

    /// `text` from (`x`, `y`) (font pixels), its shadow under it.
    fn text(&mut self, x: u32, y: u32, text: &str, rgb: [u8; 3]) {
        self.glyphs(x + SHADOW, y + SHADOW, text, BLACK);
        self.glyphs(x, y, text, rgb);
    }

    fn glyphs(&mut self, x: u32, y: u32, text: &str, rgb: [u8; 3]) {
        for (i, c) in text.chars().enumerate() {
            for (gy, bits) in glyph(c).iter().enumerate() {
                for gx in 0..CELL {
                    if bits & (1 << gx) != 0 {
                        let (px, py) = (x + i as u32 * CELL + gx, y + gy as u32);
                        self.fill(px..px + 1, py..py + 1, rgb);
                    }
                }
            }
        }
    }
}

/// A row's bar and text colours: (bar, text). The original's, but for legibility the selected
/// row (greyed or not) always has its pulsing bar, a global's grey text goes [`TV_WHITE`] on
/// it, and a greyed row's text is [`DISABLED`], not black.
fn row_colours(row: &RowInfo, glow: f32) -> (Option<[u8; 3]>, [u8; 3]) {
    let text = match (row.kind, row.selected) {
        _ if row.disabled => DISABLED,
        (RowKind::Page, _) => TV_GREEN,
        (RowKind::Command, _) => TV_ORANGE,
        (RowKind::Value, true) => TV_WHITE,
        (RowKind::Value, false) => GREY,
    };
    let bar = match (row.selected, row.disabled) {
        (true, _) => Some(selected_bar(glow)),
        (false, true) => None,
        (false, false) => Some(TV_WHITE),
    };
    (bar, text)
}

/// Draws `row` at `top` on bars of `look`: its bar, its number ([`RowInfo::number`]), its
/// name, its value and its star, each cut to the room it has.
fn paint_row(c: &mut Canvas, row: &RowInfo, top: u32, glow: f32, look: Look) {
    let (bar, text) = row_colours(row, glow);
    let bars = LEFT..LEFT + bar_w(look);
    // Columns of the name from [`LABEL_X`] to the bars' end.
    let name_cols = (bar_w(look) - LABEL_X - 4) / CELL;
    if let Some(bar) = bar {
        c.fill(bars.clone(), top + BAR_TOP..top + BAR_BOTTOM, bar);
    }
    let y = top + TEXT_TOP;
    let number = row.number.to_string();
    let digits = number.chars().count() as u32;
    // A third digit moves left, keeping [`NUM_GAP`] before the name.
    let num_x = (LEFT + LABEL_X).saturating_sub(NUM_GAP + digits * CELL).min(LEFT + NUM_X);
    c.text(num_x, y, &number, text);
    // The right end of the bar: a long value, or the `< >` of a short one that steps.
    let value = layout::fit_value(&row.value, look.value_cols());
    let cells = value.chars().count();
    let boxed = cells > 0 && cells <= VALUE_CELLS;
    let right = match (boxed, row.stepping) {
        (true, true) => "< >".to_owned(),
        (true, false) => String::new(),
        (false, true) if cells > 0 => format!("< {value} >"),
        (false, _) => value.clone(),
    };
    if boxed {
        if let Some(bar) = bar {
            c.fill(VALUE_BOX, top + BAR_TOP..top + BAR_BOTTOM, bar);
        }
        c.text(VALUE_TEXT, y, &value, text);
    }
    let right_cells = right.chars().count() as u32;
    if right_cells > 0 {
        c.text(bars.end - 4 - right_cells * CELL, y, &right, text);
    }
    let star = if row.starred { 2 } else { 0 };
    let gap = if right_cells > 0 { right_cells + 2 } else { 0 };
    let room = name_cols.saturating_sub(gap + star) as usize;
    let label = layout::fit(&row.label, room);
    c.text(LEFT + LABEL_X, y, &label, text);
    if row.starred {
        let at = LEFT + LABEL_X + (label.chars().count() as u32 + 1) * CELL;
        c.text(at, y, "*", text);
    }
}

/// `lines` as straight-alpha RGBA at `scale`, the selected bar at its darkest:
/// (width, height, pixels).
pub fn rasterize(lines: &[Line], scale: u32) -> (u32, u32, Vec<u8>) {
    rasterize_at(lines, scale, glow(0))
}

/// [`rasterize`] with the selected bar at `glow` ([`glow`]).
pub fn rasterize_at(lines: &[Line], scale: u32, glow: f32) -> (u32, u32, Vec<u8>) {
    let (w, h) = size(lines, scale);
    if w == 0 {
        return (0, 0, Vec::new());
    }
    let s = scale.max(1);
    let mut c = Canvas { w, h, s, px: Vec::new() };
    c.px = [TV_BLUE[0], TV_BLUE[1], TV_BLUE[2], 255].iter().copied().cycle().take((w * h * 4) as usize).collect();
    let menu = is_menu(lines);
    let look = look(lines);
    let (bars, text_x) = if menu { (LEFT..LEFT + bar_w(look), LEFT) } else { (0..w / s, PLATE_TEXT) };
    // Captions are cut to the bar, so none runs off the panel.
    let cols = (bars.end.saturating_sub(text_x) / CELL) as usize;
    let (tops, _) = tops(lines);
    for (line, &top) in lines.iter().zip(&tops) {
        if line.tone == Tone::Rule {
            continue;
        }
        if let Some(row) = line.row.as_ref().filter(|_| menu) {
            paint_row(&mut c, row, top, glow, look);
            continue;
        }
        // A caption: the title's grey bar, its text in its tone.
        c.fill(bars.clone(), top + BAR_TOP..top + BAR_BOTTOM, GREY);
        c.text(text_x, top + TEXT_TOP, &layout::fit(&line.text, cols), colour(line.tone));
    }
    (w, h, c.px)
}


/// Draws the menu over an already composited target.
pub struct MenuRenderer {
    sprite: Sprite,
    /// The lines, scale and glow step last rasterised.
    drawn: Option<(Vec<Line>, u32, u64)>,
    /// The start of the menu's time, for the selected bar's pulse.
    start: std::time::Instant,
}

impl MenuRenderer {
    pub fn new(device: &wgpu::Device) -> Self {
        Self {
            sprite: Sprite::new(device, "app debug menu"),
            drawn: None,
            start: std::time::Instant::now(),
        }
    }

    /// Records the pass drawing `lines` in `area` (the game image) in `dst`, clear of the
    /// plates in `avoid` ([`place`]). Re-rasterises when they changed, and while a row is
    /// selected at each step of its bar's pulse.
    pub fn draw(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        lines: &[Line],
        dst: &wgpu::TextureView,
        dst_format: wgpu::TextureFormat,
        dst_size: (u32, u32),
        area: Viewport,
        avoid: &[Viewport],
    ) {
        if lines.is_empty() {
            return;
        }
        let area = if area.is_empty() {
            Viewport {
                x: 0,
                y: 0,
                width: dst_size.0,
                height: dst_size.1,
            }
        } else {
            area
        };
        let (scale, at) = place(lines, area, avoid);
        let pulsing = lines.iter().any(|l| l.tone == Tone::Selected);
        let step = if pulsing { menu_time(self.start.elapsed().as_millis() as u64) % 80 } else { 0 };
        if self
            .drawn
            .as_ref()
            .is_none_or(|(l, s, t)| l != lines || *s != scale || *t != step)
        {
            let (w, h, px) = rasterize_at(lines, scale, glow(step));
            self.sprite.upload(device, queue, (w, h), &px);
            self.drawn = Some((lines.to_vec(), scale, step));
        }
        self.sprite
            .draw(device, encoder, dst, dst_format, dst_size, at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use debug_menu::layout::{COLS, VALUE_COLS};

    fn l(text: &str, tone: Tone) -> Line {
        Line {
            text: text.into(),
            tone,
            row: None,
            look: None,
        }
    }

    /// A title line for a page of `look`.
    fn title(text: &str, look: Look) -> Line {
        Line { look: Some(look), ..l(text, Tone::Title) }
    }

    /// A row at `index` of its page, numbered `index + 1`. Its text is not the row's: the
    /// overlay draws the typed row and never reads the text.
    fn r(index: usize, label: &str, kind: RowKind, value: &str, tone: Tone) -> Line {
        let selected = tone == Tone::Selected;
        Line {
            text: "not drawn".into(),
            tone,
            row: Some(RowInfo {
                index,
                number: index + 1,
                label: label.into(),
                kind,
                value: value.into(),
                stepping: selected && kind == RowKind::Value,
                selected,
                disabled: tone == Tone::Greyed,
                starred: false,
            }),
            look: None,
        }
    }

    fn sample() -> Vec<Line> {
        vec![
            l("DEBUG MENU > Cheats", Tone::Title),
            r(1, "deathless player", RowKind::Value, "on", Tone::Selected),
            r(0, "teleport to camera", RowKind::Command, "", Tone::Normal),
            r(8, "Drop Objects", RowKind::Page, "", Tone::Normal),
            r(6, "medusa", RowKind::Value, "off", Tone::Greyed),
            r(20, "dir", RowKind::Value, "/a/very/long/path/to/some/file.wgsl", Tone::Normal),
            l("", Tone::Rule),
            l("cheats are off in this game", Tone::Hint),
        ]
    }

    /// Whether any pixel of the text band of the line at `top`, in `xs`, is `colour`.
    fn lit(px: &[u8], w: u32, top: u32, xs: std::ops::Range<u32>, colour: [u8; 3]) -> bool {
        (top + TEXT_TOP..top + TEXT_TOP + CELL).any(|y| xs.clone().any(|x| at(px, w, x, y) == colour))
    }

    fn area(w: u32, h: u32) -> Viewport {
        Viewport { x: 0, y: 0, width: w, height: h }
    }

    fn at(px: &[u8], w: u32, x: u32, y: u32) -> [u8; 3] {
        px[((y * w + x) * 4) as usize..][..3].try_into().unwrap()
    }

    #[test]
    fn the_palette_is_the_originals() {
        let byte = |f: f32| (f * 255.0).round() as u8;
        assert_eq!(TV_BLUE, [byte(0.2), byte(0.2), byte(0.45)]);
        assert_eq!(GREY, [byte(0.3), byte(0.42), byte(0.33)]);
        assert_eq!(TV_WHITE, [byte(0.8), byte(0.8), byte(0.75)]);
        assert_eq!(TV_MAGENTA, [byte(0.7), byte(0.05), byte(0.7)]);
        assert_eq!(TV_ORANGE, [byte(1.0), byte(0.5), byte(0.0)]);
        assert_eq!(TV_GREEN, [byte(0.05), byte(0.65), byte(0.05)]);
    }

    #[test]
    fn the_selected_bar_pulses_over_eighty_steps() {
        assert_eq!(glow(0), 0.05);
        assert_eq!(glow(80), glow(0));
        let top = (0..80).map(glow).fold(0.0f32, f32::max);
        assert!(top <= 0.45 && top > 0.44, "{top}");
        assert!(glow(20) > glow(10) && glow(60) < glow(50));
        assert_eq!(selected_bar(0.05), [10, 10, 10]);
        assert_eq!(menu_time(1000), 30, "30 a second");
    }

    #[test]
    fn the_panel_is_the_originals_columns_a_row_a_line() {
        let lines = sample();
        let (w, h) = size(&lines, 1);
        assert_eq!(w, LEFT + BAR_W + RIGHT);
        assert_eq!(h, 7 * PITCH + PITCH / 2, "seven rows and a rule's gap");
        assert_eq!(size(&lines, 2), (2 * w, 2 * h));
        let toast = [l("Reload: done", Tone::Done)];
        assert_eq!(size(&toast, 1), (12 * CELL + 2 * PLATE_TEXT, PITCH));
        assert_eq!(rasterize(&[], 2), (0, 0, Vec::new()));
    }

    #[test]
    fn rows_draw_their_bars_numbers_and_values_in_the_originals_colours() {
        let lines = sample();
        let (w, _, px) = rasterize_at(&lines, 1, glow(0));
        let (tops_, _) = tops(&lines);
        let bar_y = |i: usize| tops_[i] + BAR_TOP;
        // The panel, then the title's grey bar from the bars' left.
        assert_eq!(at(&px, w, 0, 0), TV_BLUE);
        assert_eq!(at(&px, w, LEFT, bar_y(0)), GREY);
        assert_eq!(at(&px, w, LEFT - 1, bar_y(0)), TV_BLUE);
        // The selected row's bar is its glow's; the others tv_white; the disabled one has none.
        assert_eq!(at(&px, w, LEFT + BAR_W - 1, bar_y(1)), selected_bar(glow(0)));
        assert_eq!(at(&px, w, LEFT + BAR_W - 1, bar_y(2)), TV_WHITE);
        assert_eq!(at(&px, w, LEFT + BAR_W - 1, bar_y(4)), TV_BLUE);
        assert_eq!(at(&px, w, LEFT + BAR_W, bar_y(2)), TV_BLUE, "the bar ends at the panel's last 8");
        // A short value sits in the box left of the bars, with the row's bar under it; a long
        // one at the bar's end, with no box.
        assert_eq!(at(&px, w, VALUE_BOX.start, bar_y(1)), selected_bar(glow(0)));
        assert_eq!(at(&px, w, VALUE_BOX.start, bar_y(5)), TV_BLUE);
        // Text is lit in its kind's colour: the selected global tv_white on its dark bar, a
        // command orange, a page green, a greyed row dimmed and barless, the help tv_white.
        let name = |i: usize, colour| lit(&px, w, tops_[i], LEFT + LABEL_X..LEFT + BAR_W, colour);
        assert!(name(1, TV_WHITE));
        assert!(name(2, TV_ORANGE));
        assert!(name(3, TV_GREEN));
        assert!(name(4, DISABLED) && !name(4, TV_WHITE), "a greyed row is dimmed, no bar");
        assert!(name(5, GREY));
        assert!(lit(&px, w, tops_[7], LEFT..LEFT + BAR_W, TV_WHITE));
        assert!(lit(&px, w, tops_[0], LEFT..LEFT + BAR_W, TV_MAGENTA), "the title");
        // The number is the row's place from 1, whatever is shown above it: two digits for
        // the 21st row, one for the 2nd.
        let num = |i: usize, colour| lit(&px, w, tops_[i], LEFT + NUM_X..LEFT + LABEL_X, colour);
        assert!(num(1, TV_WHITE) && num(5, GREY));
        let second = LEFT + NUM_X + CELL..LEFT + NUM_X + 2 * CELL;
        assert!(lit(&px, w, tops_[5], second.clone(), GREY), "21");
        assert!(!lit(&px, w, tops_[1], second, TV_WHITE), "2");
        assert!(!lit(&px, w, tops_[5], LEFT + NUM_X + 2 * CELL..LEFT + LABEL_X, GREY), "room after 21");
        // The selected row steps: `< >` at the bar's end, its value in the box.
        let end = LEFT + BAR_W - 4;
        assert!(lit(&px, w, tops_[1], end - 3 * CELL..end, TV_WHITE));
        assert!(lit(&px, w, tops_[1], VALUE_TEXT..VALUE_BOX.end, TV_WHITE));
    }

    #[test]
    fn a_selected_greyed_row_keeps_its_bar_and_is_dimmed() {
        let mut lines = vec![
            l("DEBUG MENU > Cheats", Tone::Title),
            r(0, "teleport to camera", RowKind::Command, "", Tone::Greyed),
            r(1, "deathless player", RowKind::Value, "on", Tone::Greyed),
        ];
        // Selected and greyed, as the layout makes it: tone Selected, the row disabled.
        lines[2].tone = Tone::Selected;
        lines[2].row.as_mut().unwrap().selected = true;
        let (w, _, px) = rasterize_at(&lines, 1, glow(40));
        let (tops_, _) = tops(&lines);
        assert_eq!(at(&px, w, LEFT + BAR_W - 1, tops_[2] + BAR_TOP), selected_bar(glow(40)));
        assert_eq!(at(&px, w, VALUE_BOX.start, tops_[2] + BAR_TOP), selected_bar(glow(40)));
        assert!(lit(&px, w, tops_[2], LEFT + LABEL_X..LEFT + BAR_W, DISABLED));
        assert!(lit(&px, w, tops_[2], VALUE_TEXT..VALUE_BOX.end, DISABLED));
        // A greyed row does not step: no `< >`.
        let end = LEFT + BAR_W - 4;
        assert!(!lit(&px, w, tops_[2], end - 3 * CELL..end, DISABLED));
        // The unselected greyed row has no bar.
        assert_eq!(at(&px, w, LEFT + BAR_W - 1, tops_[1] + BAR_TOP), TV_BLUE);
    }

    #[test]
    fn a_value_with_two_spaces_in_a_row_is_drawn_whole() {
        let value = "Frag  Grenade";
        let lines = vec![
            l("DEBUG MENU > Cheats", Tone::Title),
            r(0, "grenade", RowKind::Value, value, Tone::Normal),
        ];
        let (w, _, px) = rasterize_at(&lines, 1, glow(0));
        let (tops_, _) = tops(&lines);
        let cells = value.chars().count() as u32;
        let start = LEFT + BAR_W - 4 - cells * CELL;
        // Its first letter where the whole value, both spaces kept, puts it; the spaces bare.
        assert!(lit(&px, w, tops_[1], start..start + CELL, GREY), "F");
        assert!(!lit(&px, w, tops_[1], start + 4 * CELL..start + 6 * CELL, GREY), "the two spaces");
        assert!(lit(&px, w, tops_[1], start + 6 * CELL..start + 7 * CELL, GREY), "G");
    }

    #[test]
    fn long_names_values_and_captions_stay_on_their_bars() {
        let value = "v".repeat(100);
        let lines = vec![
            l(&format!("DEBUG MENU > {}", "t".repeat(200)), Tone::Title),
            r(120, &"n".repeat(200), RowKind::Value, &value, Tone::Normal),
            l(&"h".repeat(200), Tone::Hint),
            l(&"e".repeat(200), Tone::Error),
        ];
        let (w, h, px) = rasterize_at(&lines, 1, glow(0));
        let (tops_, _) = tops(&lines);
        // Nothing past the bars but the panel's blue and the text's black shadow.
        for y in 0..h {
            for x in LEFT + BAR_W..w {
                let p = at(&px, w, x, y);
                assert!(p == TV_BLUE || p == BLACK, "{x},{y}: {p:?}");
            }
        }
        // The value is cut to its columns, and the name stops two cells short of it.
        let start = LEFT + BAR_W - 4 - VALUE_COLS as u32 * CELL;
        assert!(lit(&px, w, tops_[1], start..start + CELL, GREY));
        assert!(!lit(&px, w, tops_[1], start - 2 * CELL..start, GREY));
        assert!(lit(&px, w, tops_[1], LEFT + LABEL_X..LEFT + LABEL_X + CELL, GREY));
        // A three-digit number moves left, clear of the name.
        let three = LEFT + LABEL_X - NUM_GAP - 3 * CELL;
        assert!(lit(&px, w, tops_[1], three..three + CELL, GREY));
        assert!(!lit(&px, w, tops_[1], LEFT + LABEL_X - NUM_GAP..LEFT + LABEL_X, GREY));
    }

    #[test]
    fn a_classic_page_draws_the_originals_bars_and_fits_its_lines() {
        assert_eq!(CLASSIC_BAR_W, 320, "the original's 400, times 0.8");
        let lines = vec![
            title("DEBUG MENU > Cheats", Look::Classic),
            r(1, "deathless player", RowKind::Value, "on", Tone::Selected),
            r(9, &"n".repeat(60), RowKind::Value, &"v".repeat(30), Tone::Normal),
            l(&"h".repeat(layout::CLASSIC_COLS), Tone::Hint),
        ];
        let (w, h, px) = rasterize_at(&lines, 1, glow(0));
        assert_eq!(w, LEFT + CLASSIC_BAR_W + RIGHT);
        let (tops_, _) = tops(&lines);
        let end = LEFT + CLASSIC_BAR_W;
        assert_eq!(at(&px, w, end - 1, tops_[0] + BAR_TOP), GREY);
        assert_eq!(at(&px, w, end, tops_[0] + BAR_TOP), TV_BLUE);
        assert_eq!(at(&px, w, end - 1, tops_[2] + BAR_TOP), TV_WHITE);
        // A forty-character caption fills its bar to the last cell, and nothing is past the
        // bars but the panel's blue and the text's shadow.
        assert!(lit(&px, w, tops_[3], end - CELL..end, TV_WHITE));
        for y in 0..h {
            for x in end..w {
                let p = at(&px, w, x, y);
                assert!(p == TV_BLUE || p == BLACK, "{x},{y}: {p:?}");
            }
        }
        // The value is cut to the classic columns, the name two cells short of it.
        let start = end - 4 - layout::CLASSIC_VALUE_COLS as u32 * CELL;
        assert!(lit(&px, w, tops_[2], start..start + CELL, GREY));
        assert!(!lit(&px, w, tops_[2], start - 2 * CELL..start, GREY));
        // Its number, 10, with room before the name.
        assert!(lit(&px, w, tops_[2], LEFT + NUM_X..LEFT + NUM_X + CELL, GREY));
        assert!(!lit(&px, w, tops_[2], LEFT + NUM_X + 2 * CELL..LEFT + LABEL_X, GREY));
        // A page of ours keeps its wider bars.
        let ours = [title("DEBUG MENU > Player", Look::Standard)];
        assert_eq!(size(&ours, 1).0, LEFT + BAR_W + RIGHT);
    }

    #[test]
    fn the_menu_sits_at_the_originals_point_in_the_4_3_frame() {
        let lines = sample();
        // 4:3 at 960: scale 2, the bars' left at 120/640 of the width, pulled in to fit.
        let (s, (x, y)) = place(&lines, area(1280, 960), &[]);
        assert_eq!((s, y), (2, 240));
        let (w, _) = size(&lines, s);
        assert_eq!(x, 1280 - MARGIN * s - w);
        // 16:9 at 1080: the 1440-wide frame centred, the bars from 240 + 270.
        let (s, (x, y)) = place(&lines, area(1920, 1080), &[]);
        assert_eq!((s, y), (2, 270));
        assert_eq!(x, 240 + 270 - LEFT * s);
        assert_eq!(frame(area(1920, 1080)), Viewport { x: 240, y: 0, width: 1440, height: 1080 });
        // A small window comes down to scale 1 and stays inside.
        let (s, (x, y)) = place(&lines, area(640, 480), &[]);
        let (w, h) = size(&lines, s);
        assert!(s == 1 && x + w <= 640 && y + h <= 480);
        // A letterboxed image: inside it.
        let boxed = Viewport { x: 160, y: 0, width: 1120, height: 840 };
        let (s, (x, _)) = place(&lines, boxed, &[]);
        assert!(x >= boxed.x + MARGIN * s);
    }

    #[test]
    fn window_notices_take_the_menus_tones() {
        assert_eq!(notice_tone(NoticeKind::Info), Tone::Hint);
        assert_eq!(notice_tone(NoticeKind::Ready), Tone::Done);
        assert_eq!(notice_tone(NoticeKind::Error), Tone::Error);
        assert_eq!(notice_tone(NoticeKind::Crashed), Tone::Error);
        assert_ne!(colour(Tone::Done), colour(Tone::Error));
    }

    #[test]
    fn a_lone_result_keeps_clear_of_the_banner_and_the_editor_plate() {
        let toast = vec![l(&"x".repeat(COLS), Tone::Done)];
        let screen = area(1280, 960);
        let (s, (x, y)) = place(&toast, screen, &[]);
        let (w, h) = size(&toast, s);
        let rect = |x, y| Viewport { x, y, width: w, height: h };
        let banner = Viewport { x: 12, y: 12, width: 700, height: 28 };
        let editor = Viewport { x: 900, y: 52, width: 368, height: 28 };
        assert!(intersects(rect(x, y), banner));
        let (_, (x2, y2)) = place(&toast, screen, &[banner, editor]);
        assert_eq!(x2, x);
        assert!(!intersects(rect(x2, y2), banner));
        assert!(!intersects(rect(x2, y2), editor));
        assert_eq!(y2, editor.y + editor.height + MARGIN * s);
        let far = Viewport { x: 1200, y: 900, width: 40, height: 40 };
        assert_eq!(place(&toast, screen, &[far]).1, (x, y));
        // Its caption: the grey bar, the result green.
        let (w, _, px) = rasterize(&toast, 1);
        assert_eq!(at(&px, w, 0, BAR_TOP), GREY);
        assert_eq!(at(&px, w, 0, 0), TV_BLUE);
    }

    #[test]
    fn draws_over_the_frame() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("no GPU adapter; skipping");
            return;
        };
        let (w, h) = (640u32, 480u32);
        let format = wgpu::TextureFormat::Rgba8Unorm;
        let tex = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        let mut enc = ctx.device.create_command_encoder(&Default::default());
        enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::WHITE),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let mut menu = MenuRenderer::new(&ctx.device);
        menu.draw(
            &ctx.device,
            &ctx.queue,
            &mut enc,
            &sample(),
            &view,
            format,
            (w, h),
            area(w, h),
            &[],
        );
        ctx.queue.submit([enc.finish()]);
        let px = gfx::readback::read_texture(&ctx, &tex, wgpu::TextureAspect::All, 4, (w, h));
        let at = |x: u32, y: u32| &px[((y * w + x) * 4) as usize..][..4];
        // Outside the panel the frame is untouched; inside, the original's blue.
        assert_eq!(at(w - 2, h - 2), &[255, 255, 255, 255]);
        assert_eq!(at(2, 2), &[255, 255, 255, 255], "the margin");
        let (s, (x, y)) = place(&sample(), area(w, h), &[]);
        let (_, ph) = size(&sample(), s);
        let p = at(x + 1, y + ph - 1);
        assert!(p[..3].iter().zip(TV_BLUE).all(|(a, b)| a.abs_diff(b) <= 2), "{p:?}");
    }
}
