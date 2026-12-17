//! The Bitmaps tab's texture editor (docs/apps/studio/texture-editor.md;
//! the tools in docs/tools/mesh-edit/modeling.md, "Texture editing"): the
//! map's bitmaps on the left; the canvas in the centre under one strip of
//! icon groups (the paint tools, the two colours, the channels written,
//! the channel view, tiling, the grid and the mip, zoom, undo); and in
//! the inspector, as icon tabs, the tool's options, the adjustments as
//! tiles with their live preview, the image's size (dragged on a picture
//! of it) and format with its save cost, the sequences with their sprites
//! as tiles, and PNG in and out. No number box: a value is a bar, a dial
//! or a swatch; a sprite's box is dragged on the canvas. State lives in
//! [`crate::app::textures::Textures`] and [`bitmap_edit::Bitmap`];
//! everything goes back as [`Action`]s, the same commands the `bitmap.*`
//! methods run.
//!
//! The canvas shows the layer's pixels through a texture that is updated
//! from the bitmap's dirty rectangles (`Bitmap::take_view_dirty`), so a
//! stroke shows as it is made and an undo shows the tiles it swapped. A
//! mip, or an adjustment being previewed (`Bitmap::preview`), is made whole
//! again when the pixels or the preview change. Undo and Redo take the
//! bitmap's document (`Action::UndoDoc`), its paint and shape steps beside
//! the bitmap's own writes.

use std::path::PathBuf;

use bitmap_edit::{
    Adjust, BitmapOp, Brush, Canvas, Channel, Channels, LayerId, Rect, Seams, Turn, View, mip_levels, seams,
    tiled_pixel, wrap,
};
use dear_imgui_rs::{Key, MouseButton, MouseCursor, TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use tags::PixelFormat;
use tags::bitmap_grow::SpriteView;

use crate::app::image_gen::ImageAction;
use crate::app::panel_state::Panel;
use crate::app::textures::{BitmapAction, PaintTool, SequenceInfo};
use crate::app::{Action, App, Doc};
use crate::theme::tool_glyph::ToolGlyph;
use crate::theme::{self, Face, Fonts, Paint, Press, ValueBar, icon};
use crate::theme::{CHECKER_DARK, CHECKER_LIGHT};
use crate::theme::PIXEL_GRID as GRID_LINE;
use crate::theme::TILE_EDGE;
use crate::ui::controls::{self, Mark, Thumb, ToolItem};
use crate::ui::states;
use crate::viewport::Gpu;

/// What the canvas texture holds: a texture is made again when this
/// changes. `rev` is the bitmap's revision when the texture is made whole
/// each time (a mip, a preview); for the layer itself it is `None`, and
/// the dirty rectangles keep it current.
#[derive(Clone, PartialEq)]
struct Shown {
    tag: TagId,
    layer: LayerId,
    size: (u32, u32),
    generation: u64,
    view: View,
    mip: u32,
    preview: Option<BitmapOp>,
    rev: Option<u64>,
}

struct Texture {
    texture: wgpu::Texture,
    id: ExternalTextureId,
    shown: Shown,
}

/// A drag with the selection tool: where it began, in image pixels.
#[derive(Clone, Copy)]
struct Marquee {
    from: [f32; 2],
}

/// A drag of the selection's pixels: where it began, and whether it copies
/// (Alt held).
#[derive(Clone, Copy)]
struct SelDrag {
    from: [f32; 2],
    copy: bool,
}

/// Where a press on the picked sprite took hold of its box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grip {
    /// Inside: the box moves whole.
    Move,
    /// A corner: 0 top left, 1 top right, 2 bottom right, 3 bottom left.
    Corner(usize),
}

/// A drag of the picked sprite's box on the canvas: what it took hold
/// of, where it began in image pixels, and the bounds it began from.
#[derive(Clone, Copy)]
struct SpriteDrag {
    grip: Grip,
    from: [f32; 2],
    start: [f32; 4],
}

/// The inspector's sections, shown one at a time as icon tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Tab {
    #[default]
    Tool,
    Adjust,
    Image,
    Sequences,
    File,
}

/// Each tab: its section, its icon and its name.
const TABS: [(Tab, &str, &str); 5] = [
    (Tab::Tool, icon::PALETTE, "Tool"),
    (Tab::Adjust, icon::SLIDERS, "Adjust"),
    (Tab::Image, icon::IMAGE, "Image"),
    (Tab::Sequences, icon::LAYERS, "Sequences"),
    (Tab::File, icon::SAVE, "File"),
];

/// The adjustments the Adjust tab offers with a live preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AdjustKind {
    Levels,
    Hsv,
    BrightnessContrast,
    Tint,
    Blur,
    Sharpen,
}

impl AdjustKind {
    const ALL: [AdjustKind; 6] = [
        AdjustKind::Levels,
        AdjustKind::Hsv,
        AdjustKind::BrightnessContrast,
        AdjustKind::Tint,
        AdjustKind::Blur,
        AdjustKind::Sharpen,
    ];

    fn label(self) -> &'static str {
        match self {
            AdjustKind::Levels => "Levels",
            AdjustKind::Hsv => "Hue and saturation",
            AdjustKind::BrightnessContrast => "Brightness and contrast",
            AdjustKind::Tint => "Tint",
            AdjustKind::Blur => "Blur",
            AdjustKind::Sharpen => "Sharpen",
        }
    }

    /// The word under its tile.
    fn short(self) -> &'static str {
        match self {
            AdjustKind::Levels => "Levels",
            AdjustKind::Hsv => "Hue",
            AdjustKind::BrightnessContrast => "Light",
            AdjustKind::Tint => "Tint",
            AdjustKind::Blur => "Blur",
            AdjustKind::Sharpen => "Sharpen",
        }
    }
}

/// The tool's UI-only state.
pub struct TexturesUi {
    texture: Option<Texture>,
    /// A brush, eraser or clone drag is in progress.
    painting: bool,
    last: [f32; 2],
    /// The layer `last` is a point of: another one shown, there is no
    /// last point to draw a line from.
    last_layer: Option<(TagId, LayerId)>,
    /// A drag with the middle button, which pans the canvas.
    panning: bool,
    marquee: Option<Marquee>,
    sel_drag: Option<SelDrag>,
    /// In the tiled preview, the offset of the tile a press began in: the
    /// drag's points are taken from that tile.
    tile_off: [f32; 2],
    /// The inspector's tab on show.
    tab: Tab,
    adjust: AdjustKind,
    levels: [f32; 3],
    hsv: [f32; 3],
    /// Brightness, contrast.
    bc: [f32; 2],
    tint: [f32; 3],
    tint_amount: f32,
    radius: i32,
    sharpen: f32,
    wrap_edges: bool,
    /// The adjustment is shown on the canvas as its controls move.
    live: bool,
    /// What the last preview sent was, so a frame with no change sends
    /// none.
    previewed: Option<(TagId, BitmapOp)>,
    /// The channel **Copy channel** reads.
    copy_from: Channel,
    /// The size and format asked for and the image they were filled from.
    resize: Option<((TagId, usize), [i32; 2], PixelFormat)>,
    /// The sequence being edited (label, first image, count) and the
    /// sequence it belongs to, committed when its control is let go.
    seq_edit: Option<((TagId, usize), String, [i32; 2])>,
    /// The sprite being edited, committed when its control or its box on
    /// the canvas is let go.
    sprite_edit: Option<((TagId, usize, usize), SpriteFields)>,
    /// The sprite picked in the Sequences tab: its box is edited on the
    /// canvas while that tab is on show.
    sprite_pick: Option<(TagId, usize, usize)>,
    sprite_drag: Option<SpriteDrag>,
}

/// A sprite's fields as edited.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SpriteFields {
    image: i32,
    /// Left, right, top, bottom, fractions of the image.
    bounds: [f32; 4],
    registration: [f32; 2],
}

impl SpriteFields {
    fn of(v: &SpriteView) -> Self {
        SpriteFields {
            image: i32::from(v.image),
            bounds: [v.left, v.right, v.top, v.bottom],
            registration: v.registration,
        }
    }
}

impl Default for TexturesUi {
    fn default() -> Self {
        TexturesUi {
            texture: None,
            painting: false,
            last: [f32::NAN; 2],
            last_layer: None,
            panning: false,
            marquee: None,
            sel_drag: None,
            tile_off: [0.0; 2],
            tab: Tab::Tool,
            adjust: AdjustKind::Levels,
            levels: [0.0, 1.0, 1.0],
            hsv: [0.0, 1.0, 1.0],
            bc: [0.0, 0.0],
            tint: [1.0, 0.85, 0.6],
            tint_amount: 0.5,
            radius: 1,
            sharpen: 1.0,
            wrap_edges: true,
            live: true,
            previewed: None,
            copy_from: Channel::R,
            resize: None,
            seq_edit: None,
            sprite_edit: None,
            sprite_pick: None,
            sprite_drag: None,
        }
    }
}

impl TexturesUi {
    /// The Adjust tab's adjustment as its controls are now.
    fn adjustment(&self) -> Adjust {
        let wrap = self.wrap_edges;
        let radius = self.radius.clamp(1, bitmap_edit::MAX_RADIUS as i32) as u32;
        match self.adjust {
            AdjustKind::Levels => Adjust::Levels {
                black: self.levels[0],
                white: self.levels[1],
                gamma: self.levels[2],
            },
            AdjustKind::Hsv => Adjust::Hsv {
                hue: self.hsv[0],
                saturation: self.hsv[1],
                value: self.hsv[2],
            },
            AdjustKind::BrightnessContrast => Adjust::BrightnessContrast {
                brightness: self.bc[0],
                contrast: self.bc[1],
            },
            AdjustKind::Tint => Adjust::Tint {
                color: self.tint.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8),
                amount: self.tint_amount,
            },
            AdjustKind::Blur => Adjust::Blur { radius, wrap },
            AdjustKind::Sharpen => Adjust::Sharpen {
                amount: self.sharpen,
                radius,
                wrap,
            },
        }
    }

    /// Puts the Adjust tab's controls back to doing nothing.
    fn reset_adjust(&mut self) {
        self.levels = [0.0, 1.0, 1.0];
        self.hsv = [0.0, 1.0, 1.0];
        self.bc = [0.0, 0.0];
        self.previewed = None;
    }
}

/// The formats Resize offers: those a save writes.
const FORMATS: [PixelFormat; 12] = [
    PixelFormat::A8,
    PixelFormat::Y8,
    PixelFormat::Ay8,
    PixelFormat::A8Y8,
    PixelFormat::Rgb565,
    PixelFormat::Argb1555,
    PixelFormat::Argb4444,
    PixelFormat::Xrgb8888,
    PixelFormat::Argb8888,
    PixelFormat::Dxt1,
    PixelFormat::Dxt3,
    PixelFormat::Dxt5,
];

/// The flips and turns of the whole layer or the selection: each one's
/// icon and name.
const TURNS: [(Turn, Pix, &str); 5] = [
    (Turn::FlipHorizontal, Pix::FlipH, "Flip left to right"),
    (Turn::FlipVertical, Pix::FlipV, "Flip top to bottom"),
    (Turn::Quarter, Pix::TurnRight, "Turn a quarter right"),
    (Turn::Half, Pix::Turn180, "Turn half round"),
    (Turn::ThreeQuarters, Pix::TurnLeft, "Turn a quarter left"),
];

/// The zoom tools: out, actual size, fit, in.
const ZOOMS: [(&str, Pix, &str); 4] = [
    ("tex-zoom-out", Pix::ZoomOut, "Zoom out (Cmd+wheel)"),
    ("tex-zoom-actual", Pix::Actual, "Actual size"),
    ("tex-zoom-fit", Pix::Fit, "Fit the window"),
    ("tex-zoom-in", Pix::ZoomIn, "Zoom in (Cmd+wheel)"),
];

/// The channels in the order the strip writes them, with their ink.
const CHANNEL_NAMES: [&str; 4] = ["red", "green", "blue", "alpha"];
const CHANNEL_INK: [[f32; 4]; 4] = [
    theme::CHANNEL_R,
    theme::CHANNEL_G,
    theme::CHANNEL_B,
    theme::CHANNEL_A,
];

/// Screen points a pixel needs before the grid is drawn.
const GRID_FROM: f32 = 8.0;
/// The checker's square, in screen points.
const CHECKER: f32 = 8.0;
/// A bar's width in the inspector.
const BAR: f32 = 168.0;
/// The mip bar's width in the strip.
const MIP_BAR: f32 = 120.0;
/// An adjustment's tile and a sprite's tile.
const ADJUST_TILE: [f32; 2] = [56.0, 34.0];
const SPRITE_TILE: [f32; 2] = [36.0, 28.0];
/// The image size picture's side.
const SIZE_BOX: f32 = 112.0;
/// The largest side Resize takes, and its power of two.
const MAX_SIDE: i32 = 4096;
const SIDE_STEPS: f32 = 12.0;
/// The space between two controls of a row that are not one group.
const CONTROL_GAP: f32 = 6.0;
/// How near a corner of the picked sprite a press takes the corner, in
/// screen points.
const GRIP_REACH: f32 = 6.0;

fn channel_letter(c: Channel) -> &'static str {
    match c {
        Channel::R => "R",
        Channel::G => "G",
        Channel::B => "B",
        Channel::A => "A",
        Channel::Luma => "Luma",
    }
}

/// What a view segment's tooltip says.
fn view_tip(v: View) -> &'static str {
    match v {
        View::Rgb => "Colour, opaque",
        View::Red => "Red as grey",
        View::Green => "Green as grey",
        View::Blue => "Blue as grey",
        View::Alpha => "Alpha as grey",
        View::Checker => "Colour over a checker, by its alpha",
    }
}

/// A paint tool's icon and key.
fn tool_look(t: PaintTool) -> (Pix, &'static str) {
    match t {
        PaintTool::Brush => (Pix::Brush, "B"),
        PaintTool::Eraser => (Pix::Eraser, "E"),
        PaintTool::Clone => (Pix::Clone, "S"),
        PaintTool::Fill => (Pix::Bucket, "G"),
        PaintTool::Eyedropper => (Pix::Dropper, "I"),
        PaintTool::Select => (Pix::Marquee, "M"),
    }
}

fn tool_tip(t: PaintTool) -> String {
    controls::tip_with_key(t.label(), Some(tool_look(t).1))
}

fn to_f32(c: [u8; 4]) -> [f32; 4] {
    c.map(|v| f32::from(v) / 255.0)
}

fn to_u8(c: [f32; 4]) -> [u8; 4] {
    c.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
}

/// A byte count as KiB or MiB.
fn bytes_text(n: u64) -> String {
    if n >= 1 << 20 {
        format!("{:.1} MiB", n as f64 / f64::from(1u32 << 20))
    } else {
        format!("{:.1} KiB", n as f64 / 1024.0)
    }
}

/// Whether the tiled preview shows a seam: the step across a wrapped
/// edge is well above the step between neighbours inside.
fn seam_shows(s: &Seams) -> bool {
    s.across_x > 2.0 * s.inside_x + 4.0 || s.across_y > 2.0 * s.inside_y + 4.0
}

/// The zoom at which the layer (`tiles` x `tiles` of it) fills `avail`.
fn fit_zoom(avail: [f32; 2], w: u32, h: u32, tiles: f32) -> f32 {
    let s = (avail[0] / (w as f32 * tiles)).min(avail[1] / (h as f32 * tiles));
    if s.is_finite() && s > 0.0 { s.clamp(0.25, 64.0) } else { 1.0 }
}

/// How far a side of `n` pixels reaches across the size picture: its
/// power of two over 4096's.
fn side_frac(n: i32) -> f32 {
    (n.clamp(1, MAX_SIDE) as f32).log2() / SIDE_STEPS
}

/// The side a point `f` across the size picture sets: a power of two.
fn frac_side(f: f32) -> i32 {
    1 << (f.clamp(0.0, 1.0) * SIDE_STEPS).round() as i32
}

/// What a press at `m` takes of a box from `a` to `b` (screen points): a
/// corner within `reach`, else the inside, else nothing.
fn grip_at(a: [f32; 2], b: [f32; 2], m: [f32; 2], reach: f32) -> Option<Grip> {
    let corners = [[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]];
    if let Some(i) = corners
        .iter()
        .position(|c| (m[0] - c[0]).abs() <= reach && (m[1] - c[1]).abs() <= reach)
    {
        return Some(Grip::Corner(i));
    }
    (m[0] >= a[0] && m[0] <= b[0] && m[1] >= a[1] && m[1] <= b[1]).then_some(Grip::Move)
}

/// Sprite bounds (left, right, top, bottom; fractions) after a drag of
/// `d` (fractions of the image) on `grip`: a move keeps the size and stays
/// on the image; a corner moves its two edges, and passing the opposite
/// edge swaps them, so left stays left of right and top above bottom.
fn drag_bounds(start: [f32; 4], grip: Grip, d: [f32; 2]) -> [f32; 4] {
    let [l, r, t, b] = start;
    match grip {
        Grip::Move => {
            let dx = d[0].min(1.0 - r).max(-l);
            let dy = d[1].min(1.0 - b).max(-t);
            [l + dx, r + dx, t + dy, b + dy]
        }
        Grip::Corner(i) => {
            let (mut l, mut r, mut t, mut b) = (l, r, t, b);
            if i == 0 || i == 3 {
                l += d[0];
            } else {
                r += d[0];
            }
            if i == 0 || i == 1 {
                t += d[1];
            } else {
                b += d[1];
            }
            let c = |v: f32| v.clamp(0.0, 1.0);
            [c(l.min(r)), c(l.max(r)), c(t.min(b)), c(t.max(b))]
        }
    }
}

/// Bounds on whole pixels of a `w` by `h` image.
fn snap_bounds(b: [f32; 4], w: u32, h: u32) -> [f32; 4] {
    let snap = |v: f32, n: u32| if n == 0 { v } else { (v * n as f32).round() / n as f32 };
    [snap(b[0], w), snap(b[1], w), snap(b[2], h), snap(b[3], h)]
}

/// How far a registration bar runs either side of 0: twice the larger of
/// the stored point's coordinates, and at least 2.
fn reg_reach(r: [f32; 2]) -> f32 {
    let m = r[0].abs().max(r[1].abs());
    if m.is_finite() { m.max(1.0) * 2.0 } else { 2.0 }
}

/// The map's bitmaps; an accent dot marks one with edits.
pub fn list(ui: &Ui, app: &mut App, _st: &mut TexturesUi, actions: &mut Vec<Action>) {
    if !states::panel(ui, app, Panel::TextureList) {
        return;
    }
    ui.set_next_item_width(-1.0);
    ui.input_text("##textures-filter", &mut app.textures.filter)
        .hint(format!("{} Filter bitmaps", icon::SEARCH))
        .build();
    let needle = app.textures.filter.to_lowercase();
    let tags = app.texture_tags();
    if tags.is_empty() {
        states::empty(ui, "The open scenario has no bitmaps");
        return;
    }
    let selected = app.textures.selected;
    for (id, name) in tags
        .iter()
        .filter(|(_, n)| needle.is_empty() || n.to_lowercase().contains(&needle))
    {
        let edited = app
            .textures
            .open
            .get(id)
            .is_some_and(|o| app.textures.edited(o));
        let label = format!("{}##tex-{}", crate::app::tag_tree::leaf(name), id.0);
        if ui
            .selectable_config(&label)
            .selected(selected == Some(*id))
            .build()
        {
            actions.push(Action::Bitmap(BitmapAction::Select { tag: *id, image: 0 }));
        }
        if edited {
            let [_, y0] = ui.item_rect_min();
            let [x1, y1] = ui.item_rect_max();
            theme::paint()
                .add_circle([x1 - 8.0, (y0 + y1) * 0.5], 3.0, ink(ui, theme::ACCENT))
                .build();
        }
        if ui.is_item_hovered() {
            if edited {
                ui.tooltip_text(format!("{name} (edited)"));
            } else {
                ui.tooltip_text(name);
            }
        }
    }
}

/// What the canvas header needs of the selected image, owned so the
/// pixels can be borrowed mutably after.
struct Head {
    name: String,
    images: usize,
    kind: String,
    format: String,
    faces: Vec<u32>,
    slices: u32,
    locked: Option<String>,
    error: Option<String>,
    size: Option<(u32, u32)>,
}

fn head(app: &App, tag: TagId, layer: LayerId) -> Option<Head> {
    let open = app.textures.open.get(&tag)?;
    let info = open.images.get(layer.image as usize)?;
    let mut faces: Vec<u32> = info.layers.iter().map(|l| l.face).collect();
    faces.sort_unstable();
    faces.dedup();
    let slices = info.layers.iter().map(|l| l.slice + 1).max().unwrap_or(1);
    Some(Head {
        name: open.name.clone(),
        images: open.images.len(),
        kind: info.kind.clone(),
        format: info.format.clone(),
        faces,
        slices,
        locked: info.locked.clone(),
        error: info.error.clone(),
        size: open
            .bitmap
            .layer(layer)
            .map(|l| (l.canvas.width(), l.canvas.height())),
    })
}

/// The canvas's head: the bitmap's name, its kind and format, and the
/// image, face and slice on show where there is more than one.
fn header(ui: &Ui, fonts: &Fonts, tag: TagId, layer: LayerId, h: &Head, actions: &mut Vec<Action>) {
    theme::bold_text(ui, fonts, crate::app::tag_tree::leaf(&h.name));
    ui.same_line();
    ui.text_disabled(format!("{} {}", h.kind, h.format));
    if h.images > 1 {
        ui.same_line();
        let mut i = layer.image;
        if controls::count_bar(ui, "tex-image", "Image", &mut i, 0, h.images as u32 - 1, MIP_BAR) {
            actions.push(Action::Bitmap(BitmapAction::Select { tag, image: i as usize }));
        }
    }
    if h.faces.len() > 1 {
        ui.same_line();
        let labels: Vec<String> = h.faces.iter().map(|f| f.to_string()).collect();
        let refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let mut i = h.faces.iter().position(|f| *f == layer.face).unwrap_or(0);
        if theme::segmented(ui, "tex-face", &refs, &mut i)
            && let Some(&face) = h.faces.get(i)
        {
            actions.push(Action::Bitmap(BitmapAction::Layer { face, slice: layer.slice }));
        }
    }
    if h.slices > 1 {
        ui.same_line();
        let mut s = layer.slice;
        if controls::count_bar(ui, "tex-slice", "Slice", &mut s, 0, h.slices - 1, MIP_BAR) {
            actions.push(Action::Bitmap(BitmapAction::Layer { face: layer.face, slice: s }));
        }
    }
}

/// The strip over the canvas, in groups: the paint tools; the colour and
/// the other one; the channels written; the channel view; tiling, the
/// grid and the mip; zoom; undo, redo and revert. Whether Fit was asked.
fn strip(ui: &Ui, app: &mut App, tag: TagId, w: u32, hgt: u32, actions: &mut Vec<Action>) -> bool {
    let (can_undo, can_redo) = app.doc_can(Doc::Tag(tag));
    let h = theme::control_h();
    let right = row_right(ui);
    let t = &mut app.textures;

    let tools: Vec<Seg> = PaintTool::ALL
        .iter()
        .map(|tool| Seg {
            id: format!("tex-tool-{tool:?}"),
            glyph: tool_look(*tool).0,
            tip: tool_tip(*tool),
            on: t.tool == *tool,
            lit: true,
        })
        .collect();
    if let Some(i) = well(ui, &tools) {
        t.tool = PaintTool::ALL[i];
    }

    beside(ui, right, 2.0 * h + theme::SEGMENT_GAP, Gap::Rule);
    colour_swatch(ui, "tex-fg", &mut t.fg, h, "Colour");
    ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
    colour_swatch(ui, "tex-bg", &mut t.bg, h, "Other colour (X swaps)");

    beside(ui, right, 4.0 * h, Gap::Rule);
    let channels: Vec<Seg> = (0..4)
        .map(|i| {
            let on = t.channels.get(i);
            Seg {
                id: format!("tex-ch-{}", CHANNEL_NAMES[i]),
                glyph: Pix::Channel(i),
                tip: format!("Write {}", CHANNEL_NAMES[i]),
                on,
                lit: on,
            }
        })
        .collect();
    if let Some(i) = well(ui, &channels) {
        flip_channel(&mut t.channels, i);
        if !t.channels.any() {
            t.channels.a = true;
        }
    }

    beside(ui, right, View::ALL.len() as f32 * h, Gap::Rule);
    let views: Vec<Seg> = View::ALL
        .iter()
        .map(|v| Seg {
            id: format!("tex-view-{v:?}"),
            glyph: Pix::View(*v),
            tip: view_tip(*v).to_owned(),
            on: t.view == *v,
            lit: true,
        })
        .collect();
    if let Some(i) = well(ui, &views) {
        t.view = View::ALL[i];
    }

    beside(ui, right, 2.0 * h + theme::SEGMENT_GAP, Gap::Rule);
    if pix_tool(ui, "tex-tiled", Pix::Tile, "Tile 3x3 to check the seams", t.tiled, None) {
        t.tiled = !t.tiled;
    }
    ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
    if pix_tool(ui, "tex-grid", Pix::Grid, "Pixel grid, from 8 points a pixel", t.grid, None) {
        t.grid = !t.grid;
    }
    let levels = mip_levels(w, hgt);
    t.mip = t.mip.min(levels - 1);
    if levels > 1 {
        beside(ui, right, MIP_BAR, Gap::Control);
        let mut m = t.mip;
        if controls::count_bar(ui, "tex-mip", "Mip", &mut m, 0, levels - 1, MIP_BAR) {
            t.mip = m;
        }
        ui.set_item_tooltip(format!(
            "Mip {m}: {} x {}; only mip 0 paints",
            (w >> m).max(1),
            (hgt >> m).max(1)
        ));
        if t.mip > 0 {
            beside(ui, right, 96.0, Gap::Control);
            controls::mark_badge(ui, Mark::Font(icon::EYE), "Read only", theme::WARN);
            ui.set_item_tooltip("A box-filtered half of the mip above, read only; mip 0 paints");
        }
    }

    beside(ui, right, 4.0 * h + 3.0 * theme::SEGMENT_GAP, Gap::Rule);
    let mut fit = false;
    for (i, (id, glyph, tip)) in ZOOMS.iter().enumerate() {
        if i > 0 {
            ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
        }
        if pix_tool(ui, id, *glyph, tip, false, None) {
            match i {
                0 => t.zoom *= 0.8,
                1 => t.zoom = 1.0,
                2 => fit = true,
                _ => t.zoom *= 1.25,
            }
        }
    }
    t.zoom = t.zoom.clamp(0.25, 64.0);

    // The bitmap's document: its paint and shape steps beside the bitmap's
    // own writes, as Cmd+Z takes them (docs/apps/studio/studio-flow.md,
    // "Shared patterns").
    beside(ui, right, 3.0 * h + 2.0 * theme::SEGMENT_GAP, Gap::Rule);
    let revert = format!("Revert bitmap?###tex-revert-{}", tag.0);
    let changed = t.open.get(&tag).is_some_and(|open| t.edited(open));
    let doc = [
        ToolItem::new(Mark::Font(icon::UNDO), "tex-undo", "Undo (Cmd+Z)").off((!can_undo).then_some("Nothing to undo")),
        ToolItem::new(Mark::Font(icon::REDO), "tex-redo", "Redo (Cmd+Shift+Z)").off((!can_redo).then_some("Nothing to redo")),
        ToolItem::new(Mark::Font(icon::SKIP_BACK), "tex-revert", "Revert bitmap…")
            .off((!changed).then_some("No bitmap edits to revert")),
    ];
    for (i, item) in doc.iter().enumerate() {
        if i > 0 {
            ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
        }
        if controls::icon_tool(ui, item) {
            match i {
                0 => actions.push(Action::UndoDoc(Doc::Tag(tag))),
                1 => actions.push(Action::RedoDoc(Doc::Tag(tag))),
                _ => { ui.open_popup(&revert); }
            }
        }
    }
    if let Some(_modal) = controls::auto_dialog(ui, &revert, None) {
        let wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + controls::dialog_width(ui, 390.0));
        if let Some(open) = t.open.get(&tag) {
            ui.text(format!("Reload {} from the map?", open.name));
        }
        ui.text_disabled("This clears the bitmap’s paint and shape edits, including undo and redo. Saved files and separate Pixels layers stay intact.");
        drop(wrap);
        let (cancel, confirm) = controls::action_group(ui, |row| {
            (row.ghost("Cancel", "tex-revert-cancel"), row.button("Revert bitmap", theme::ButtonKind::Danger))
        });
        if cancel || ui.is_key_pressed(Key::Escape) || !changed {
            ui.close_current_popup();
        } else if confirm {
            actions.push(Action::Bitmap(BitmapAction::Revert(tag)));
            ui.close_current_popup();
        }
    }
    fit
}

fn flip_channel(c: &mut Channels, i: usize) {
    match i {
        0 => c.r = !c.r,
        1 => c.g = !c.g,
        2 => c.b = !c.b,
        _ => c.a = !c.a,
    }
}

/// The sprite picked in the Sequences tab, when it is cut from the image
/// on show: its key and its fields as edited.
fn picked_sprite(app: &App, st: &TexturesUi, tag: TagId, layer: LayerId) -> Option<((TagId, usize, usize), SpriteFields)> {
    let key = st.sprite_pick.filter(|k| k.0 == tag)?;
    let v = app.textures.open.get(&tag)?.sprite(key.1, key.2)?;
    let f = match st.sprite_edit {
        Some((k, f)) if k == key => f,
        _ => SpriteFields::of(&v),
    };
    (f.image == layer.image as i32).then_some((key, f))
}

/// The canvas: the layer's pixels at `zoom`, with the tools.
pub fn canvas(
    ui: &Ui,
    app: &mut App,
    st: &mut TexturesUi,
    fonts: &Fonts,
    gpu: &mut Gpu<'_>,
    actions: &mut Vec<Action>,
) {
    let Some((tag, layer)) = app.textures.layer() else {
        states::panel(ui, app, Panel::TextureCanvas);
        return;
    };
    let Some(h) = head(app, tag, layer) else {
        states::empty(ui, "This bitmap is not open: pick it in the list again");
        return;
    };
    header(ui, fonts, tag, layer, &h, actions);
    if let Some(why) = &h.error {
        states::failed(ui, "This bitmap could not be read", why);
    }
    if let Some(why) = &h.locked {
        ui.text_colored(theme::WARN, format!("{} Read only: {why}", icon::INFO));
    }
    let Some((w, hgt)) = h.size else {
        states::empty(ui, "This image has no pixels to show");
        return;
    };
    if strip(ui, app, tag, w, hgt, actions) {
        let [aw, ah] = ui.content_region_avail();
        let tiles = if app.textures.tiled { 3.0 } else { 1.0 };
        app.textures.zoom = fit_zoom([aw, ah - 2.0 * theme::control_h()], w, hgt, tiles);
    }
    app.textures.canvas_drawing = Some((tag, layer));
    let Some(texture) = upload(st, gpu, app, tag, layer) else {
        ui.text_disabled("The canvas could not create its texture.");
        return;
    };
    let zoom = app.textures.zoom.clamp(0.25, 64.0);
    let tiled = app.textures.tiled;
    let mip = app.textures.mip;
    let (dw, dh) = (w as f32 * zoom, hgt as f32 * zoom);
    let start = ui.cursor_screen_pos();
    let tiles = if tiled { 3.0 } else { 1.0 };
    let span = [dw * tiles, dh * tiles];
    // The centre tile is the layer; the pointer reads against it.
    let origin = if tiled {
        [start[0] + dw, start[1] + dh]
    } else {
        start
    };
    let at = |p: [f32; 2]| [origin[0] + p[0] * zoom, origin[1] + p[1] * zoom];
    let clamp = |p: [f32; 2]| [p[0].clamp(0.0, w as f32), p[1].clamp(0.0, hgt as f32)];
    // The box of sprite bounds on screen.
    let sprite_box = |b: [f32; 4]| (at([b[0] * w as f32, b[2] * hgt as f32]), at([b[1] * w as f32, b[3] * hgt as f32]));
    let dl = ui.get_window_draw_list();
    let (vis_min, vis_max) = {
        let (wp, ws) = (ui.window_pos(), ui.window_size());
        (
            [wp[0].max(start[0]), wp[1].max(start[1])],
            [
                (wp[0] + ws[0]).min(start[0] + span[0]),
                (wp[1] + ws[1]).min(start[1] + span[1]),
            ],
        )
    };
    if app.textures.view == View::Checker {
        checker(&dl, vis_min, vis_max);
    }
    for ty in 0..tiles as u32 {
        for tx in 0..tiles as u32 {
            let p = [start[0] + tx as f32 * dw, start[1] + ty as f32 * dh];
            dl.add_image(texture, p, [p[0] + dw, p[1] + dh], [0.0, 0.0], [1.0, 1.0], theme::IMAGE);
        }
    }
    ui.dummy(span);
    let io = ui.io();
    let m = io.mouse_pos();
    let hovered = ui.is_window_hovered()
        && m[0] >= start[0]
        && m[1] >= start[1]
        && m[0] < start[0] + span[0]
        && m[1] < start[1] + span[1];
    // The pointer in the layer's pixels (off the layer over a neighbour
    // tile) and that point wrapped onto the layer.
    let raw = [(m[0] - origin[0]) / zoom, (m[1] - origin[1]) / zoom];
    let wrapped = [
        wrap(raw[0].floor() as i64, w) as f32 + raw[0].rem_euclid(1.0),
        wrap(raw[1].floor() as i64, hgt) as f32 + raw[1].rem_euclid(1.0),
    ];
    let pressed = hovered && ui.is_mouse_clicked(MouseButton::Left);
    if pressed {
        st.tile_off = if tiled {
            [
                (raw[0] / w as f32).floor() * w as f32,
                (raw[1] / hgt as f32).floor() * hgt as f32,
            ]
        } else {
            [0.0; 2]
        };
    }
    // During a drag, the point in the tile it began in.
    let px = [raw[0] - st.tile_off[0], raw[1] - st.tile_off[1]];
    let inside = px[0] >= 0.0 && px[1] >= 0.0 && px[0] < w as f32 && px[1] < hgt as f32;
    let editable = h.locked.is_none() && h.error.is_none() && mip == 0;

    keys(ui, app, st, tag, layer, hovered, editable, actions);
    if hovered && (io.key_ctrl() || io.key_super()) && io.mouse_wheel() != 0.0 {
        let f = if io.mouse_wheel() > 0.0 { 1.25 } else { 0.8 };
        app.textures.zoom = (app.textures.zoom * f).clamp(0.25, 64.0);
    }
    // A drag with the middle button (or Space held) pans the canvas; the
    // scrollbars follow.
    if ui.is_window_hovered() && ui.is_mouse_clicked(MouseButton::Middle) {
        st.panning = true;
    }
    if !ui.is_mouse_down(MouseButton::Middle) {
        st.panning = false;
    }
    if st.panning {
        let d = io.mouse_delta();
        ui.set_scroll_x(ui.scroll_x() - d[0]);
        ui.set_scroll_y(ui.scroll_y() - d[1]);
    }

    // The picked sprite's box is edited here while the Sequences tab is
    // on show: a press on a corner or inside it takes the box, not the tool.
    let sprites_open = app.textures.open.get(&tag).is_some_and(|o| o.parts.is_ok());
    let picked = (st.tab == Tab::Sequences && sprites_open)
        .then(|| picked_sprite(app, st, tag, layer))
        .flatten();
    let grip_under = picked.and_then(|(_, f)| {
        let (a, b) = sprite_box(f.bounds);
        grip_at(a, b, m, GRIP_REACH)
    });
    let mut grabbed = false;
    if pressed
        && let (Some((_, f)), Some(grip)) = (picked, grip_under)
    {
        st.sprite_drag = Some(SpriteDrag { grip, from: px, start: f.bounds });
        grabbed = true;
    }
    if hovered && st.sprite_drag.is_none() {
        match grip_under {
            Some(Grip::Move) => ui.set_mouse_cursor(Some(MouseCursor::ResizeAll)),
            Some(Grip::Corner(0 | 2)) => ui.set_mouse_cursor(Some(MouseCursor::ResizeNWSE)),
            Some(Grip::Corner(_)) => ui.set_mouse_cursor(Some(MouseCursor::ResizeNESW)),
            None => {}
        }
    }
    if let Some(drag) = st.sprite_drag {
        match picked {
            Some((key, f)) => {
                let d = [(px[0] - drag.from[0]) / w as f32, (px[1] - drag.from[1]) / hgt as f32];
                let bounds = snap_bounds(drag_bounds(drag.start, drag.grip, d), w, hgt);
                let f = SpriteFields { bounds, ..f };
                if ui.is_mouse_down(MouseButton::Left) {
                    st.sprite_edit = Some((key, f));
                } else {
                    st.sprite_drag = None;
                    st.sprite_edit = None;
                    if bounds != drag.start {
                        actions.push(Action::Bitmap(BitmapAction::SetSprite {
                            tag,
                            sequence: key.1,
                            sprite: Some(key.2),
                            image: usize::try_from(f.image).ok(),
                            bounds: Some(bounds),
                            registration: Some(f.registration),
                        }));
                    }
                }
            }
            None => st.sprite_drag = None,
        }
    }

    // The mouse.
    let tool = app.textures.tool;
    // A line starts where the last stroke on this layer ended.
    if st.last_layer != Some((tag, layer)) {
        st.last_layer = Some((tag, layer));
        st.last = [f32::NAN; 2];
    }
    if pressed && inside && !grabbed {
        // The click's pixel centre: where a clone source is set.
        let click = [px[0].floor().max(0.0) + 0.5, px[1].floor().max(0.0) + 0.5];
        // Shift+click: a straight stroke from the last point to the click.
        let line = io.key_shift() && st.last[0].is_finite();
        match tool {
            PaintTool::Clone if io.key_alt() || app.textures.clone_source.is_none() => {
                app.textures.clone_source = Some((layer, click));
            }
            PaintTool::Clone if editable && line => {
                actions.push(Action::Bitmap(BitmapAction::Line {
                    tag,
                    layer,
                    from: st.last,
                    to: px,
                }));
                st.last = px;
            }
            PaintTool::Clone if editable => {
                if let Some((_, at)) = app.textures.clone_source {
                    actions.push(Action::Bitmap(BitmapAction::CloneBegin {
                        tag,
                        layer,
                        from: None,
                        at,
                    }));
                    actions.push(Action::Bitmap(BitmapAction::StrokeTo {
                        x: px[0],
                        y: px[1],
                    }));
                    st.painting = true;
                    st.last = px;
                }
            }
            PaintTool::Brush | PaintTool::Eraser if editable && line => {
                actions.push(Action::Bitmap(BitmapAction::Line {
                    tag,
                    layer,
                    from: st.last,
                    to: px,
                }));
                st.last = px;
            }
            PaintTool::Brush | PaintTool::Eraser if editable => {
                actions.push(Action::Bitmap(BitmapAction::StrokeBegin { tag, layer }));
                actions.push(Action::Bitmap(BitmapAction::StrokeTo {
                    x: px[0],
                    y: px[1],
                }));
                st.painting = true;
                st.last = px;
            }
            PaintTool::Fill if editable => {
                let t = &app.textures;
                actions.push(Action::Bitmap(BitmapAction::Apply {
                    tag,
                    op: BitmapOp::Fill {
                        layer,
                        at: Some([px[0] as u32, px[1] as u32]),
                        rect: t.selection,
                        color: t.fg,
                        tolerance: t.tolerance,
                        channels: t.channels,
                    },
                }));
            }
            PaintTool::Eyedropper => {
                let c = app
                    .textures
                    .open
                    .get(&tag)
                    .and_then(|o| o.bitmap.layer(layer))
                    .map(|l| l.canvas.pixel(px[0] as u32, px[1] as u32));
                if let Some(c) = c {
                    app.textures.fg = c;
                    app.textures.remember(c);
                }
            }
            // A press inside the selection drags its pixels (Alt copies);
            // elsewhere it starts a new rectangle.
            PaintTool::Select => match app.textures.selection {
                Some(r) if editable && r.contains(px[0] as u32, px[1] as u32) => {
                    st.sel_drag = Some(SelDrag {
                        from: px,
                        copy: io.key_alt(),
                    });
                }
                _ => st.marquee = Some(Marquee { from: px }),
            },
            _ => {}
        }
    }
    if st.painting {
        if ui.is_mouse_down(MouseButton::Left) {
            if px != st.last {
                actions.push(Action::Bitmap(BitmapAction::StrokeTo {
                    x: px[0],
                    y: px[1],
                }));
                st.last = px;
            }
        } else {
            actions.push(Action::Bitmap(BitmapAction::StrokeEnd));
            st.painting = false;
        }
    }
    grid(&dl, app, start, span, zoom, (vis_min, vis_max));
    if tiled {
        // The centre tile's edges: the seams.
        dl.add_rect(origin, [origin[0] + dw, origin[1] + dh], TILE_EDGE)
            .thickness(1.0)
            .build();
    }
    if let Some(mq) = st.marquee {
        let (a, b) = (clamp(mq.from), clamp(px));
        dl.add_rect(at(a), at(b), theme::WIDGET_FOCUS)
            .thickness(1.0)
            .build();
        if !ui.is_mouse_down(MouseButton::Left) {
            st.marquee = None;
            let (x0, y0) = (a[0].min(b[0]).floor() as u32, a[1].min(b[1]).floor() as u32);
            let (x1, y1) = (a[0].max(b[0]).ceil() as u32, a[1].max(b[1]).ceil() as u32);
            app.textures.selection =
                (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0));
        }
    } else if let (Some(drag), Some(r)) = (st.sel_drag, app.textures.selection) {
        // The selection's pixels follow the pointer in whole pixels; the
        // move is one step when the button is let go.
        let by = [
            (px[0] - drag.from[0]).round() as i32,
            (px[1] - drag.from[1]).round() as i32,
        ];
        let moved = [r.x as f32 + by[0] as f32, r.y as f32 + by[1] as f32];
        dl.add_rect(
            at(moved),
            at([moved[0] + r.w as f32, moved[1] + r.h as f32]),
            theme::WIDGET_FOCUS,
        )
        .thickness(1.0)
        .build();
        if !ui.is_mouse_down(MouseButton::Left) {
            st.sel_drag = None;
            if by != [0, 0] {
                actions.push(Action::Bitmap(BitmapAction::Apply {
                    tag,
                    op: BitmapOp::Move {
                        layer,
                        rect: r,
                        by,
                        copy: drag.copy,
                        fill: [0; 4],
                    },
                }));
            }
        }
    } else if let Some(r) = app.textures.selection {
        dl.add_rect(
            at([r.x as f32, r.y as f32]),
            at([r.right() as f32, r.bottom() as f32]),
            theme::WIDGET_FOCUS,
        )
        .thickness(1.0)
        .build();
    }
    // The clone tool's source: a cross where it was set, on this layer.
    if let Some((l, s)) = app.textures.clone_source
        && l == layer
    {
        let c = at(s);
        for (a, b) in [
            ([c[0] - 6.0, c[1]], [c[0] + 6.0, c[1]]),
            ([c[0], c[1] - 6.0], [c[0], c[1] + 6.0]),
        ] {
            dl.add_line(a, b, theme::WIDGET_FOCUS)
                .thickness(1.5)
                .build();
        }
    }
    // The sprites cut from this image, outlined over it; the picked one
    // in the accent with its corners to drag.
    let shown_pick = (st.tab == Tab::Sequences && sprites_open)
        .then(|| picked_sprite(app, st, tag, layer))
        .flatten();
    if let Some(open) = app.textures.open.get(&tag) {
        let mut i = 0;
        while let Some(seq) = open.sequence(i) {
            for (k, rec) in seq.sprites.iter().enumerate() {
                let v = SpriteView::read(rec);
                let picked_here = shown_pick.is_some_and(|(key, _)| key.1 == i && key.2 == k);
                if i32::from(v.image) == layer.image as i32 && !picked_here {
                    let (a, b) = sprite_box([v.left, v.right, v.top, v.bottom]);
                    dl.add_rect(a, b, theme::SCREEN_WIDGET).thickness(1.0).build();
                }
            }
            i += 1;
        }
    }
    if let Some((_, f)) = shown_pick {
        let (a, b) = sprite_box(f.bounds);
        dl.add_rect(a, b, theme::ACCENT).thickness(1.5).build();
        for c in [a, [b[0], a[1]], b, [a[0], b[1]]] {
            dl.add_rect([c[0] - 3.0, c[1] - 3.0], [c[0] + 3.0, c[1] + 3.0], theme::ACCENT)
                .filled(true)
                .build();
        }
    }
    if hovered
        && grip_under.is_none()
        && st.sprite_drag.is_none()
        && matches!(
            tool,
            PaintTool::Brush | PaintTool::Eraser | PaintTool::Clone
        )
    {
        let r = app.textures.brush.size * 0.5 * zoom;
        dl.add_circle(m, r.max(1.0), theme::WIDGET_FOCUS)
            .thickness(1.0)
            .build();
    }
    if hovered {
        // Over a neighbour tile the hint is the layer's pixel there.
        let c = app
            .textures
            .open
            .get(&tag)
            .and_then(|o| o.bitmap.layer(layer))
            .map(|l| tiled_pixel(&l.canvas, wrapped[0] as i64, wrapped[1] as i64));
        if let Some(c) = c {
            ui.tooltip_text(format!(
                "({}, {})  {} {} {} {}",
                wrapped[0] as u32, wrapped[1] as u32, c[0], c[1], c[2], c[3]
            ));
        }
    }
    if tiled
        && let Some(l) = app.textures.open.get(&tag).and_then(|o| o.bitmap.layer(layer))
    {
        let s = seams(&l.canvas);
        let (mark, word, colour) = if seam_shows(&s) {
            (Mark::Font(icon::ALERT_TRIANGLE), "Seam shows", theme::WARN)
        } else {
            (Mark::Font(icon::CHECK), "Tiles cleanly", theme::DIM)
        };
        controls::mark_badge(ui, mark, word, colour);
        ui.set_item_tooltip(format!(
            "Edge step {:.1} across ({:.1} inside), {:.1} down ({:.1} inside)",
            s.across_x, s.inside_x, s.across_y, s.inside_y
        ));
    }
}

/// The canvas keys while the pointer is over it (or its window has the
/// focus): B, E, S, G, I, M pick a tool; X swaps the colours; [ and ] size
/// the brush; Cmd (Ctrl) C, X, V copy, cut and paste the selection, A and
/// D select all and none; Delete clears the selection to transparent; Esc
/// drops it.
#[allow(clippy::too_many_arguments)]
fn keys(
    ui: &Ui,
    app: &mut App,
    st: &mut TexturesUi,
    tag: TagId,
    layer: LayerId,
    hovered: bool,
    editable: bool,
    actions: &mut Vec<Action>,
) {
    let io = ui.io();
    if !(hovered || ui.is_window_focused()) || io.want_text_input() {
        return;
    }
    let command = io.key_super() || io.key_ctrl();
    let t = &mut app.textures;
    if command {
        // Only over the canvas, so the window's own copy and paste keep
        // their keys elsewhere.
        if !hovered {
            return;
        }
        if ui.is_key_pressed(Key::C) {
            actions.push(Action::Bitmap(BitmapAction::Copy { tag, layer }));
        }
        if editable && ui.is_key_pressed(Key::X) {
            actions.push(Action::Bitmap(BitmapAction::Cut { tag, layer }));
        }
        if editable && ui.is_key_pressed(Key::V) {
            actions.push(Action::Bitmap(BitmapAction::Paste {
                tag,
                layer,
                at: None,
            }));
        }
        if ui.is_key_pressed(Key::A) {
            t.selection = t
                .open
                .get(&tag)
                .and_then(|o| o.bitmap.layer(layer))
                .map(|l| l.canvas.bounds());
        }
        if ui.is_key_pressed(Key::D) {
            t.selection = None;
        }
        return;
    }
    for (key, tool) in [
        (Key::B, PaintTool::Brush),
        (Key::E, PaintTool::Eraser),
        (Key::S, PaintTool::Clone),
        (Key::G, PaintTool::Fill),
        (Key::I, PaintTool::Eyedropper),
        (Key::M, PaintTool::Select),
    ] {
        if ui.is_key_pressed(key) {
            t.tool = tool;
        }
    }
    if ui.is_key_pressed(Key::X) {
        std::mem::swap(&mut t.fg, &mut t.bg);
    }
    if ui.is_key_pressed(Key::LeftBracket) {
        t.brush.size = (t.brush.size * 0.8).max(1.0);
    }
    if ui.is_key_pressed(Key::RightBracket) {
        t.brush.size = (t.brush.size * 1.25).min(512.0);
    }
    if ui.is_key_pressed(Key::Escape) {
        t.selection = None;
        st.marquee = None;
        st.sel_drag = None;
    }
    if editable
        && (ui.is_key_pressed(Key::Delete) || ui.is_key_pressed(Key::Backspace))
        && let Some(r) = t.selection
    {
        actions.push(Action::Bitmap(BitmapAction::Apply {
            tag,
            op: BitmapOp::Fill {
                layer,
                at: None,
                rect: Some(r),
                color: [0; 4],
                tolerance: 0.0,
                channels: Channels::ALL,
            },
        }));
    }
}

/// A checker of [`CHECKER`] point squares over the visible part of the
/// canvas, under a picture shown with its alpha.
pub(crate) fn checker(dl: &dear_imgui_rs::DrawListMut<'_>, min: [f32; 2], max: [f32; 2]) {
    if max[0] <= min[0] || max[1] <= min[1] {
        return;
    }
    dl.add_rect(min, max, CHECKER_DARK).filled(true).build();
    let (cols, rows) = (
        ((max[0] - min[0]) / CHECKER).ceil() as u32,
        ((max[1] - min[1]) / CHECKER).ceil() as u32,
    );
    for r in 0..rows {
        for c in (r % 2..cols).step_by(2) {
            let p = [min[0] + c as f32 * CHECKER, min[1] + r as f32 * CHECKER];
            let q = [(p[0] + CHECKER).min(max[0]), (p[1] + CHECKER).min(max[1])];
            dl.add_rect(p, q, CHECKER_LIGHT).filled(true).build();
        }
    }
}

/// The pixel grid (of the mip on show) over the visible part of the
/// canvas, once a pixel is [`GRID_FROM`] points or more across.
fn grid(
    dl: &dear_imgui_rs::DrawListMut<'_>,
    app: &App,
    start: [f32; 2],
    span: [f32; 2],
    zoom: f32,
    (min, max): ([f32; 2], [f32; 2]),
) {
    let cell = zoom * (1u32 << app.textures.mip.min(15)) as f32;
    if !app.textures.grid || cell < GRID_FROM || max[0] <= min[0] || max[1] <= min[1] {
        return;
    }
    let first = |lo: f32, s: f32| ((lo - s) / cell).ceil().max(0.0) as u32;
    let last = |hi: f32, s: f32, n: f32| ((hi - s) / cell).floor().min(n / cell) as u32;
    for i in first(min[0], start[0])..=last(max[0], start[0], span[0]) {
        let x = start[0] + i as f32 * cell;
        dl.add_line([x, min[1]], [x, max[1]], GRID_LINE).build();
    }
    for i in first(min[1], start[1])..=last(max[1], start[1], span[1]) {
        let y = start[1] + i as f32 * cell;
        dl.add_line([min[0], y], [max[0], y], GRID_LINE).build();
    }
}

fn write(gpu: &mut Gpu<'_>, texture: &wgpu::Texture, r: Rect, rgba: &[u8]) {
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d {
                x: r.x,
                y: r.y,
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4 * r.w),
            rows_per_image: Some(r.h),
        },
        wgpu::Extent3d {
            width: r.w,
            height: r.h,
            depth_or_array_layers: 1,
        },
    );
}

/// The canvas texture: the layer as the channel view shows it, made whole
/// when the layer (or the bitmap's decode, the view or the mip) changes,
/// then updated by the rectangles edits touched. A mip or a previewed
/// adjustment is made whole again whenever the bitmap's pixels or the
/// preview change.
fn upload(
    st: &mut TexturesUi,
    gpu: &mut Gpu<'_>,
    app: &mut App,
    tag: TagId,
    layer: LayerId,
) -> Option<TextureId> {
    let (generation, view, mip) = (app.textures.generation, app.textures.view, app.textures.mip);
    let preview = app
        .textures
        .preview
        .as_ref()
        .filter(|(t, op)| *t == tag && op.layer() == layer)
        .map(|(_, op)| op.clone());
    let open = app.textures.open.get_mut(&tag)?;
    let dirty = open.bitmap.take_view_dirty();
    let rev = open.bitmap.rev();
    let canvas = &open.bitmap.layer(layer)?.canvas;
    let (w, h) = (canvas.width(), canvas.height());
    let whole = mip > 0 || preview.is_some();
    let shown = Shown {
        tag,
        layer,
        size: ((w >> mip).max(1), (h >> mip).max(1)),
        generation,
        view,
        mip,
        preview: preview.clone(),
        rev: whole.then_some(rev),
    };
    let fresh = st.texture.as_ref().is_none_or(|t| t.shown != shown);
    if fresh {
        // The pixels shown: the layer, or the preview of an edit to it,
        // at the mip asked for.
        let previewed: Canvas;
        let base = match preview.as_ref().map(|op| open.bitmap.preview(op)) {
            Some(Ok((c, _))) => {
                previewed = c;
                &previewed
            }
            _ => canvas,
        };
        let (sw, sh, mut rgba) = if mip > 0 {
            bitmap_edit::mip(base, mip).ok()?
        } else {
            (w, h, base.to_rgba())
        };
        view.apply(&mut rgba);
        let same_size = st
            .texture
            .as_ref()
            .is_some_and(|t| t.shown.size == (sw, sh));
        if !same_size {
            if let Some(old) = st.texture.take() {
                let _ = gpu.renderer.unregister_external_texture(old.id);
            }
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("texture canvas"),
                size: wgpu::Extent3d {
                    width: sw,
                    height: sh,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                // Not sRGB: Dear ImGui takes texels as sRGB-encoded already,
                // and the canvas is.
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let tv = texture.create_view(&Default::default());
            let id = match gpu.renderer.register_external_texture(&tv) {
                Ok(id) => id,
                Err(e) => {
                    eprintln!("texture canvas: {e}");
                    return None;
                }
            };
            st.texture = Some(Texture {
                texture,
                id,
                shown: shown.clone(),
            });
        }
        let t = st.texture.as_mut()?;
        write(gpu, &t.texture, Rect::new(0, 0, sw, sh), &rgba);
        t.shown = shown;
    } else if let Some(t) = &st.texture {
        for d in dirty.iter().filter(|d| d.layer == layer) {
            let (r, mut data) = canvas.read_rect(d.rect);
            if !r.is_empty() {
                view.apply(&mut data);
                write(gpu, &t.texture, r, &data);
            }
        }
    }
    st.texture.as_ref().map(|t| t.id.texture_id())
}

/// The inspector: one section at a time under icon tabs (the tool's
/// options, the adjustments, the image's size and format, the sequences,
/// PNG in and out).
pub fn inspector(
    ui: &Ui,
    app: &mut App,
    st: &mut TexturesUi,
    dialogs: bool,
    actions: &mut Vec<Action>,
) {
    let Some((tag, layer)) = app.textures.layer() else {
        states::panel(ui, app, Panel::TextureInspector);
        return;
    };
    let editable = head(app, tag, layer).is_some_and(|h| h.locked.is_none() && h.error.is_none());
    let tabs: Vec<(Mark, &str)> = TABS.iter().map(|(_, glyph, name)| (Mark::Font(glyph), *name)).collect();
    let now = TABS.iter().position(|(t, ..)| *t == st.tab).unwrap_or(0);
    if let Some(i) = controls::icon_tabs(ui, "tex-tabs", &tabs, now) {
        st.tab = TABS[i].0;
    }
    theme::section_gap(ui);
    // Only the Adjust tab shows a preview.
    if st.tab != Tab::Adjust && st.previewed.take().is_some() {
        actions.push(Action::Bitmap(BitmapAction::Preview(None)));
    }
    match st.tab {
        Tab::Tool => tool_tab(ui, app, tag, layer, editable, actions),
        Tab::Adjust => {
            let d = theme::off_if(ui, !editable, "Read only: this image can't be edited");
            adjust_section(ui, app, st, tag, layer, actions);
            d.end();
        }
        Tab::Image => image_tab(ui, app, st, tag, layer.image as usize, actions),
        Tab::Sequences => sequences_tab(ui, app, st, tag, layer.image as usize, actions),
        Tab::File => file_tab(ui, app, tag, layer, editable, dialogs, actions),
    }
}

/// A section's head: its icon and its name.
fn head_line(ui: &Ui, glyph: Pix, title: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let line = ui.text_line_height().max(16.0);
    ui.dummy([16.0, line]);
    let dl = theme::paint();
    paint_pix(ui, &dl, glyph, [x + 8.0, y + line * 0.5], ink(ui, theme::DIM), true);
    ui.same_line_with_spacing(0.0, 6.0);
    ui.text_colored(theme::TEXT, title);
}

/// The Tool tab: the tool in use and only its options (a brush's stroke
/// and bars, fill's tolerance), the recent colours for a tool that paints
/// one, and the selection's commands once there is a selection to use.
fn tool_tab(ui: &Ui, app: &mut App, tag: TagId, layer: LayerId, editable: bool, actions: &mut Vec<Action>) {
    let tool = app.textures.tool;
    head_line(ui, tool_look(tool).0, tool.label());
    let right = row_right(ui);
    let t = &mut app.textures;
    match tool {
        PaintTool::Brush | PaintTool::Eraser | PaintTool::Clone => {
            let x = ui.cursor_screen_pos()[0];
            stroke_preview(ui, &t.brush, t.fg, tool == PaintTool::Eraser, (right - x).clamp(120.0, 2.0 * BAR));
            let size = ValueBar { label: "Size", lo: 1.0, hi: 256f32.max(t.brush.size), decimals: 0, unit: "px" };
            controls::value_bar(ui, "tex-size", &mut t.brush.size, BAR, size);
            beside(ui, right, BAR, Gap::Control);
            let hard = ValueBar { label: "Hardness", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
            controls::value_bar(ui, "tex-hardness", &mut t.brush.hardness, BAR, hard);
            let opacity = ValueBar { label: "Opacity", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
            controls::value_bar(ui, "tex-opacity", &mut t.brush.opacity, BAR, opacity);
            beside(ui, right, BAR, Gap::Control);
            let spacing = ValueBar { label: "Spacing", lo: 0.05, hi: 2.0, decimals: 2, unit: "" };
            controls::value_bar(ui, "tex-spacing", &mut t.brush.spacing, BAR, spacing);
            if tool == PaintTool::Clone {
                let line = if t.clone_source.is_some() {
                    "Drag to copy from the cross; Alt+click moves it."
                } else {
                    "Click the canvas to set the source, then drag to copy from it."
                };
                controls::readout(ui, line, None);
            }
        }
        PaintTool::Fill => {
            let tol = ValueBar { label: "Tolerance", lo: 0.0, hi: 1.0, decimals: 2, unit: "" };
            controls::value_bar(ui, "tex-tol", &mut t.tolerance, BAR, tol);
        }
        PaintTool::Eyedropper => controls::readout(ui, "Click a pixel to make it the colour.", None),
        PaintTool::Select => {
            controls::readout(ui, "Drag a box. Drag inside it to move its pixels; Alt copies them.", None)
        }
    }
    if matches!(tool, PaintTool::Brush | PaintTool::Fill | PaintTool::Eyedropper) {
        theme::section_gap(ui);
        if t.recent.is_empty() {
            controls::readout(ui, "Recent colours show here once you paint, fill or pick.", None);
        } else {
            let h = theme::CONTROL_H_COMPACT;
            let mut pick = None;
            for (i, c) in t.recent.iter().enumerate() {
                if i > 0 {
                    beside(ui, right, h, Gap::Segment);
                }
                if colour_chip(ui, &format!("tex-recent-{i}"), *c, h) {
                    pick = Some(*c);
                }
            }
            if let Some(c) = pick {
                t.fg = c;
            }
        }
    }
    if tool == PaintTool::Select || t.selection.is_some() || t.clipboard.is_some() {
        theme::section_gap(ui);
        let read_only = (!editable).then_some("This image is read only");
        let paste_off = read_only.or(t.clipboard.is_none().then_some("Nothing copied yet"));
        let paste_tip = match &t.clipboard {
            Some(c) => format!("Paste {} x {} at the selection's corner (Cmd+V)", c.width, c.height),
            None => "Paste (Cmd+V)".to_owned(),
        };
        if controls::icon_tool(ui, &ToolItem::new(Mark::Font(icon::COPY), "tex-copy-sel", "Copy (Cmd+C)").off(read_only)) {
            actions.push(Action::Bitmap(BitmapAction::Copy { tag, layer }));
        }
        ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
        if pix_tool(ui, "tex-cut-sel", Pix::Cut, "Cut (Cmd+X)", false, read_only) {
            actions.push(Action::Bitmap(BitmapAction::Cut { tag, layer }));
        }
        ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
        if pix_tool(ui, "tex-paste-sel", Pix::Paste, &paste_tip, false, paste_off) {
            actions.push(Action::Bitmap(BitmapAction::Paste { tag, layer, at: None }));
        }
        controls::strip_rule(ui);
        let all = ToolItem::new(Mark::Drawn(ToolGlyph::SelectAll), "tex-select-all", "Select all (Cmd+A)");
        if controls::icon_tool(ui, &all) {
            t.selection = t.open.get(&tag).and_then(|o| o.bitmap.layer(layer)).map(|l| l.canvas.bounds());
        }
        ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
        let none = ToolItem::new(Mark::Drawn(ToolGlyph::SelectNone), "tex-clear", "Select none (Cmd+D)")
            .off(t.selection.is_none().then_some("Nothing is selected"));
        if controls::icon_tool(ui, &none) {
            t.selection = None;
        }
    }
}

/// A brush's stroke as it would paint: stamps `spacing` of a diameter
/// apart, each ring as covered as the hardness makes it, at the opacity,
/// in the colour (grey for the eraser). The diameter follows the size up
/// to the strip's height.
fn stroke_preview(ui: &Ui, brush: &Brush, colour: [u8; 4], erase: bool, width: f32) {
    const H: f32 = 40.0;
    const RINGS: usize = 6;
    let [x, y] = ui.cursor_screen_pos();
    ui.dummy([width, H]);
    let alpha = ui.clone_style().alpha();
    let dl = theme::paint();
    dl.add_rect([x, y], [x + width, y + H], ink(ui, theme::INPUT)).rounding(theme::container_r(theme::CONTROL_R)).filled(true).build();
    let _clip = dl.clip([x, y], [x + width, y + H]);
    let d = brush.size.clamp(4.0, H - 8.0);
    let r = d * 0.5;
    let step = (brush.spacing * d).max(1.0);
    let stamps = (((width - d - 8.0) / step).floor().max(0.0) as usize + 1).min(48);
    let [cr, cg, cb, ca] = if erase { theme::DIM } else { to_f32(colour) };
    let opacity = brush.opacity.clamp(0.0, 1.0);
    for s in 0..stamps {
        let c = [x + 4.0 + r + s as f32 * step, y + H * 0.5];
        for k in 0..RINGS {
            let f = (k as f32 + 0.5) / RINGS as f32;
            let cover = brush.coverage(f * brush.size * 0.5) * opacity;
            dl.add_arc(c, f * r, 0.0, std::f32::consts::TAU, [cr, cg, cb, ca * cover * alpha], r / RINGS as f32 + 0.5);
        }
    }
}

/// The Adjust tab: the adjustment as tiles showing it, its controls, shown
/// on the canvas as they move (Preview), made as one undo step by Apply
/// over the selection (the whole layer without one) on the written
/// channels; then invert, the flips and turns and the channel copy, each
/// one step.
fn adjust_section(
    ui: &Ui,
    app: &mut App,
    st: &mut TexturesUi,
    tag: TagId,
    layer: LayerId,
    actions: &mut Vec<Action>,
) {
    let (rect, channels) = (app.textures.selection, app.textures.channels);
    let tiles: Vec<Thumb> = AdjustKind::ALL
        .iter()
        .map(|k| Thumb::new(format!("tex-adjust-{k:?}"), k.short(), k.label()))
        .collect();
    let now = AdjustKind::ALL.iter().position(|k| *k == st.adjust);
    let tint = st.tint;
    if let Some(i) = controls::thumbnail_grid(ui, &tiles, now, ADJUST_TILE, |dl, i, a, b| {
        adjust_picture(dl, AdjustKind::ALL[i], a, b, tint)
    }) {
        st.adjust = AdjustKind::ALL[i];
    }
    theme::section_gap(ui);
    let right = row_right(ui);
    let bar = |label: &'static str, lo: f32, hi: f32| ValueBar { label, lo, hi, decimals: 2, unit: "" };
    match st.adjust {
        AdjustKind::Levels => {
            controls::readout(ui, "Black to white, then gamma", None);
            let (mut lo, mut hi) = (st.levels[0], st.levels[1]);
            if controls::range_bar(ui, "tex-levels", &mut lo, &mut hi, [0.0, 1.0], BAR) {
                st.levels[0] = lo.min(0.99);
                st.levels[1] = hi;
            }
            beside(ui, right, BAR, Gap::Control);
            controls::value_bar(ui, "tex-gamma", &mut st.levels[2], BAR, bar("Gamma", 0.1, 5.0));
            st.levels[1] = st.levels[1].max(st.levels[0] + 0.01);
        }
        AdjustKind::Hsv => {
            let hue = controls::Dial { label: "Hue", lo: -180.0, hi: 180.0, unit: "deg", decimals: 0, compass: true };
            controls::dial(ui, "tex-hue", &mut st.hsv[0], hue);
            ui.same_line();
            let hsv = &mut st.hsv;
            ui.group(|| {
                controls::value_bar(ui, "tex-sat", &mut hsv[1], BAR, bar("Saturation", 0.0, 2.0));
                controls::value_bar(ui, "tex-val", &mut hsv[2], BAR, bar("Value", 0.0, 2.0));
            });
        }
        AdjustKind::BrightnessContrast => {
            controls::value_bar(ui, "tex-bright", &mut st.bc[0], BAR, bar("Brightness", -1.0, 1.0));
            beside(ui, right, BAR, Gap::Control);
            controls::value_bar(ui, "tex-contrast", &mut st.bc[1], BAR, bar("Contrast", -1.0, 0.95));
        }
        AdjustKind::Tint => {
            controls::swatch(ui, "tex-tint", &mut st.tint, "Tint colour");
            ui.same_line();
            controls::value_bar(ui, "tex-tint-amount", &mut st.tint_amount, BAR, bar("Amount", 0.0, 1.0));
        }
        AdjustKind::Blur => {
            let mut r = st.radius.clamp(1, 16) as u32;
            if controls::count_bar(ui, "tex-blur-radius", "Radius", &mut r, 1, 16, BAR) {
                st.radius = r as i32;
            }
            ui.same_line();
            controls::toggle(ui, "Wrap edges", "tex-blur-wrap", &mut st.wrap_edges);
            ui.set_item_tooltip("Blur across the edges as the texture tiles");
        }
        AdjustKind::Sharpen => {
            controls::value_bar(ui, "tex-sharp-amount", &mut st.sharpen, BAR, bar("Amount", 0.0, 5.0));
            beside(ui, right, BAR, Gap::Control);
            let mut r = st.radius.clamp(1, 16) as u32;
            if controls::count_bar(ui, "tex-sharp-radius", "Radius", &mut r, 1, 16, BAR) {
                st.radius = r as i32;
            }
            controls::toggle(ui, "Wrap edges", "tex-sharp-wrap", &mut st.wrap_edges);
            ui.set_item_tooltip("Sharpen across the edges as the texture tiles");
        }
    }
    let op = BitmapOp::Adjust {
        layer,
        adjust: st.adjustment(),
        rect,
        channels,
    };
    let valid = st.adjustment().validate().is_ok();
    theme::section_gap(ui);
    controls::toggle(ui, "Preview", "tex-adjust-live", &mut st.live);
    ui.set_item_tooltip("Show it on the canvas as it changes; the layer changes at Apply");
    // The canvas shows the adjustment while it is live; a change of the
    // controls sends a new preview, nothing else does.
    let want = (st.live && valid).then(|| (tag, op.clone()));
    if want != st.previewed {
        actions.push(Action::Bitmap(BitmapAction::Preview(want.clone())));
        st.previewed = want;
    }
    ui.same_line();
    let apply = format!("Apply {}", st.adjust.label().to_lowercase());
    if controls::primary_action_off(ui, &apply, "tex-adjust-apply", (!valid).then_some("These values cannot be applied")) {
        actions.push(Action::Bitmap(BitmapAction::Apply { tag, op }));
        // Applying ends the preview; the controls start again from nothing.
        st.reset_adjust();
    }
    ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
    if controls::icon_tool(ui, &ToolItem::new(Mark::Font(icon::CLOSE), "tex-adjust-reset", "Reset the values")) {
        st.reset_adjust();
        actions.push(Action::Bitmap(BitmapAction::Preview(None)));
    }

    // One click each.
    theme::section_gap(ui);
    let size = app
        .textures
        .open
        .get(&tag)
        .and_then(|o| o.bitmap.layer(layer))
        .map(|l| (l.canvas.width(), l.canvas.height()));
    let square = rect.map(|r| r.w == r.h).or(size.map(|(w, h)| w == h)).unwrap_or(true);
    let mut ops = Vec::new();
    if pix_tool(ui, "tex-invert", Pix::Invert, "Invert the colours", false, None) {
        ops.push(BitmapOp::Adjust {
            layer,
            adjust: Adjust::Invert,
            rect,
            channels,
        });
    }
    controls::strip_rule(ui);
    for (i, (turn, glyph, name)) in TURNS.into_iter().enumerate() {
        if i > 0 {
            ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
        }
        let off = (turn.needs_square() && !square).then_some("A quarter turn needs a square image or selection");
        if pix_tool(ui, &format!("tex-turn-{i}"), glyph, name, false, off) {
            ops.push(BitmapOp::Turn { layer, turn, rect });
        }
    }
    theme::section_gap(ui);
    let letters = Channel::ALL.map(channel_letter);
    let from = Channel::ALL.iter().position(|c| *c == st.copy_from).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &letters, "tex-copy-from", from) {
        st.copy_from = Channel::ALL[i];
    }
    ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
    if pix_tool(ui, "tex-copy", Pix::CopyChannel, "Copy that channel into the written channels", false, None) {
        ops.push(BitmapOp::CopyChannel {
            layer,
            from: st.copy_from,
            to: channels,
            rect,
        });
    }
    for op in ops {
        actions.push(Action::Bitmap(BitmapAction::Apply { tag, op }));
    }
}

/// What an adjustment's tile shows: a small picture of what it does.
fn adjust_picture(dl: &Paint, k: AdjustKind, a: [f32; 2], b: [f32; 2], tint: [f32; 3]) {
    let (w, h) = (b[0] - a[0], b[1] - a[1]);
    let black = theme::PURE_BLACK;
    let white = theme::PURE_WHITE;
    let grey = |v: f32| [v, v, v, 1.0];
    match k {
        AdjustKind::Levels => {
            dl.add_gradient(a, b, [black, white, white, black]);
            for f in [0.2, 0.8] {
                let x = a[0] + w * f;
                dl.add_poly(&[[x, b[1] - 6.0], [x + 4.0, b[1]], [x - 4.0, b[1]]], theme::ACCENT);
            }
        }
        AdjustKind::Hsv => {
            let hues = [
                theme::MARK_RED,
                theme::MARK_YELLOW,
                theme::MARK_GREEN,
                theme::MARK_CYAN,
                theme::HUE_BLUE,
                theme::HUE_MAGENTA,
                theme::MARK_RED,
            ];
            for (i, pair) in hues.windows(2).enumerate() {
                let (x0, x1) = (a[0] + w * i as f32 / 6.0, a[0] + w * (i + 1) as f32 / 6.0);
                dl.add_gradient([x0, a[1]], [x1 + 0.5, b[1]], [pair[0], pair[1], pair[1], pair[0]]);
            }
        }
        AdjustKind::BrightnessContrast => {
            let mid = a[0] + w * 0.5;
            dl.add_rect(a, [mid, b[1]], grey(0.18)).filled(true).build();
            dl.add_rect([mid, a[1]], b, grey(0.78)).filled(true).build();
            dl.add_circle([mid, a[1] + h * 0.5], h * 0.28, grey(0.5)).build();
        }
        AdjustKind::Tint => {
            let [r, g, bl] = tint;
            let t = [r, g, bl, 1.0];
            dl.add_gradient(a, b, [black, t, t, black]);
        }
        AdjustKind::Blur | AdjustKind::Sharpen => {
            dl.add_rect(a, b, grey(0.22)).filled(true).build();
            let c = [a[0] + w * 0.5, a[1] + h * 0.5];
            if k == AdjustKind::Blur {
                for i in 0..6 {
                    let r = h * (0.42 - 0.05 * i as f32);
                    dl.add_circle(c, r, theme::GUIDE_FAINT).build();
                }
            } else {
                dl.add_circle(c, h * 0.3, grey(0.85)).build();
                dl.add_arc(c, h * 0.3, 0.0, std::f32::consts::TAU, black, 2.0);
            }
        }
    }
}

/// The Image tab: where the image's pixels are, its size dragged on a
/// picture of it and its format, the save cost of both beside what is
/// stored, and adding an image.
fn image_tab(
    ui: &Ui,
    app: &mut App,
    st: &mut TexturesUi,
    tag: TagId,
    image: usize,
    actions: &mut Vec<Action>,
) {
    let Some(open) = app.textures.open.get(&tag) else {
        return;
    };
    let Some(info) = open.images.get(image) else {
        return;
    };
    let writable = info.locked.is_none() && info.error.is_none();
    let asked = app.textures.reshape.get(&(tag, image)).copied();
    let added = info.added.as_ref().map(|a| a.from);
    let (mips, pixels) = (info.mips, info.pixels.clone());
    let stored = info.source.as_ref().map(|s| {
        (
            [i32::from(s.dimensions[0]), i32::from(s.dimensions[1])],
            s.format,
        )
    });
    let not_2d = info.kind != "D2";
    let movable = open.parts.as_ref().err().cloned();
    let name = open.name.clone();

    match added {
        Some(from) => {
            controls::mark_badge(ui, Mark::Font(icon::PLUS), "Added", theme::ACCENT);
            ui.set_item_tooltip(format!("Added from image {from}: the save writes it whole"));
        }
        None => {
            controls::mark_badge(ui, Mark::Font(icon::LAYERS), &pixels, theme::DIM);
            ui.set_item_tooltip(format!("{mips} mips stored; pixels in the {pixels} file"));
        }
    }
    if let Some(r) = asked {
        ui.same_line();
        controls::mark_badge(ui, Mark::Font(icon::ALERT_TRIANGLE), "Resized", theme::WARN);
        ui.set_item_tooltip(format!("The save writes it at {} x {} {:?}", r.width, r.height, r.format));
    }
    let Some((stored_size, stored_format)) = stored else {
        return;
    };
    let now = asked.map_or((stored_size, stored_format), |r| {
        ([r.width as i32, r.height as i32], r.format)
    });
    if st.resize.as_ref().is_none_or(|(k, ..)| *k != (tag, image)) {
        st.resize = Some(((tag, image), now.0, now.1));
    }

    theme::section_gap(ui);
    let d = theme::off_if(ui, !writable, "Read only: this image can't be saved to");
    let (_, size, format) = st.resize.as_mut().expect("just set");
    size_box(ui, "tex-resize-size", size, stored_size);
    ui.same_line();
    ui.group(|| {
        if let Some(_list) = controls::menu(ui, &format!("{format:?}"), "tex-resize-format", "The pixel format the save writes") {
            for f in FORMATS {
                if crate::ui::controls::option_row(ui, format!("{f:?}##tex-format-{f:?}"), f == *format) {
                    *format = f;
                }
            }
        }
        let typed = assets::write::Reshape {
            width: size[0].clamp(1, MAX_SIDE) as u32,
            height: size[1].clamp(1, MAX_SIDE) as u32,
            format: *format,
        };
        let auto = ToolItem::new(Mark::Font(icon::SPARKLES), "tex-resize-auto", "Auto: the format that suits this picture at this size");
        if controls::icon_tool(ui, &auto)
            && let Ok(f) = app.suggest_bitmap_format(tag, image, Some((typed.width, typed.height)))
        {
            *format = f;
        }
        ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
        let same = [typed.width as i32, typed.height as i32] == now.0 && typed.format == now.1;
        let resize = ToolItem::new(Mark::Font(icon::CHECK), "tex-resize", "Resize: save at this size and format, one undo step")
            .off(same.then_some("Already this size and format"));
        if controls::icon_tool(ui, &resize) {
            actions.push(Action::Bitmap(BitmapAction::Reshape {
                tag,
                image,
                width: Some(typed.width),
                height: Some(typed.height),
                format: Some(typed.format),
            }));
        }
        // What the size and format asked for would cost, beside what is
        // stored.
        match app.bitmap_save_cost(tag, image, Some(typed)) {
            Ok(c) => cost_bars(
                ui,
                c.asked,
                c.stored,
                BAR - SIZE_BOX * 0.5,
                &format!("{} with {} mips; stored {}", bytes_text(c.asked), c.mips, bytes_text(c.stored)),
            ),
            Err(why) => ui.text_colored(theme::WARN, format!("{} {why}", icon::INFO)),
        }
    });
    d.end();

    theme::section_gap(ui);
    let add_off = movable
        .map(|why| format!("No image can be added: {why}"))
        .or_else(|| not_2d.then(|| "Only a 2D image can be copied".to_owned()));
    let add = [
        ToolItem::new(Mark::Font(icon::PLUS), "tex-add-image", "Add a blank image after the last, like this one")
            .off(add_off.clone()),
        ToolItem::new(Mark::Font(icon::ZAP), "tex-add-generate", "New image, generated from a prompt").off(add_off),
    ];
    match controls::icon_toolbar(ui, &[&add[..]]) {
        Some((_, 0)) => actions.push(Action::Bitmap(BitmapAction::AddImage {
            tag,
            from: Some(image),
            width: None,
            height: None,
            format: None,
        })),
        Some(_) => actions.push(Action::Image(ImageAction::NewSlot { bitmap: name, like: image })),
        None => {}
    }
}

/// The image's size as a picture of it: each side's power of two across
/// the box, the stored size outlined. Drag the corner to set both sides
/// in powers of two; a double-click types exact ones. Whether `size`
/// changed.
fn size_box(ui: &Ui, id: &str, size: &mut [i32; 2], stored: [i32; 2]) -> bool {
    let s = SIZE_BOX;
    let (_, hovered, _) = theme::press_box(ui, &format!("###{id}"), [s, s]);
    let active = ui.is_item_active();
    let [x, y] = ui.item_rect_min();
    let inner = s - 8.0;
    let o = [x + 4.0, y + 4.0];
    let mut changed = false;
    if active {
        let m = ui.io().mouse_pos();
        let next = [frac_side((m[0] - o[0]) / inner), frac_side((m[1] - o[1]) / inner)];
        if next != *size {
            *size = next;
            changed = true;
        }
    }
    let corner = |n: [i32; 2]| {
        [
            o[0] + 2.0 + (inner - 2.0) * side_frac(n[0]),
            o[1] + 2.0 + (inner - 2.0) * side_frac(n[1]),
        ]
    };
    let dl = theme::paint();
    dl.add_rect([x, y], [x + s, y + s], ink(ui, theme::INPUT)).rounding(theme::control_r(theme::CONTROL_R)).filled(true).build();
    for k in 1..4 {
        let g = inner * k as f32 / 4.0;
        dl.add_line([o[0] + g, o[1]], [o[0] + g, o[1] + inner], ink(ui, theme::RULE)).build();
        dl.add_line([o[0], o[1] + g], [o[0] + inner, o[1] + g], ink(ui, theme::RULE)).build();
    }
    let fill = if active {
        theme::VALUE_FILL_DRAG
    } else if hovered {
        theme::VALUE_FILL_HOVER
    } else {
        theme::VALUE_FILL
    };
    let b = corner(*size);
    dl.add_rect(o, b, ink(ui, fill)).rounding(theme::control_r(2.0)).filled(true).build();
    dl.add_rect(o, corner(stored), ink(ui, theme::FAINT)).rounding(theme::control_r(2.0)).build();
    let handle = if active {
        theme::ACCENT
    } else if hovered {
        theme::TEXT
    } else {
        theme::DIM
    };
    dl.add_rect([b[0] - 3.0, b[1] - 3.0], [b[0] + 3.0, b[1] + 3.0], ink(ui, handle)).rounding(theme::control_r(1.0)).filled(true).build();
    let border = if hovered || active { theme::BOX_HOVER } else { theme::CONTROL_BORDER };
    dl.add_rect([x + 0.5, y + 0.5], [x + s - 0.5, y + s - 0.5], ink(ui, border)).rounding(theme::control_r(theme::CONTROL_R)).build();
    theme::nav_ring(ui);
    let hint = format!("{} x {} (stored {} x {})", size[0], size[1], stored[0], stored[1]);
    if active {
        ui.tooltip_text(&hint);
    } else if hovered {
        ui.set_item_tooltip(&hint);
    }
    // Typing exact sides: a double-click opens them in place.
    let popup = format!("##{id}-exact");
    if hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
        crate::ui::controls::open_popup_below(ui, &popup);
    }
    let style = theme::popup_style(ui);
    let open = crate::ui::controls::begin_popup_below(ui, &popup);
    drop(style);
    if let Some(_open) = open {
        if ui.is_window_appearing() {
            ui.set_keyboard_focus_here();
        }
        for (k, name) in ["W", "H"].into_iter().enumerate() {
            let mut v = size[k];
            ui.set_next_item_width(80.0);
            if ui.input_int(format!("{name}##{id}-exact-{k}"), &mut v) {
                let v = v.clamp(1, MAX_SIDE);
                if v != size[k] {
                    size[k] = v;
                    changed = true;
                }
            }
        }
        if ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter) || ui.is_key_pressed(Key::Escape) {
            ui.close_current_popup();
        }
    }
    changed
}

/// The save cost as two thin bars: what is stored over what the size and
/// format asked for would take (warm when it grows); `tip` says both.
fn cost_bars(ui: &Ui, asked: u64, stored: u64, width: f32, tip: &str) {
    let [x, y] = ui.cursor_screen_pos();
    ui.dummy([width, 14.0]);
    let top = asked.max(stored).max(1) as f32;
    let dl = theme::paint();
    for (row, n, colour) in [
        (0.0, stored, theme::FAINT),
        (8.0, asked, if asked > stored { theme::WARN } else { theme::ACCENT }),
    ] {
        let y0 = y + row;
        dl.add_rect([x, y0], [x + width, y0 + 5.0], ink(ui, theme::INPUT)).rounding(theme::pill_r(2.0, 5.0)).filled(true).build();
        dl.add_rect([x, y0], [x + width * (n as f32 / top), y0 + 5.0], ink(ui, colour)).rounding(theme::pill_r(2.0, 5.0)).filled(true).build();
    }
    ui.set_item_tooltip(tip);
}

/// The Sequences tab: each sequence folded, opened to its label, its
/// first image and count, and its sprites as tiles; the picked sprite's
/// box is dragged on the canvas and its image and registration are bars
/// in a card under the tiles.
fn sequences_tab(
    ui: &Ui,
    app: &App,
    st: &mut TexturesUi,
    tag: TagId,
    image: usize,
    actions: &mut Vec<Action>,
) {
    let Some(open) = app.textures.open.get(&tag) else {
        return;
    };
    let locked = open.parts.as_ref().err().cloned();
    let sequences = open.sequences();
    let images = open.images.len();
    let add = Action::Bitmap(BitmapAction::AddSequence {
        tag,
        first: image,
        count: 1,
        label: String::new(),
    });
    if sequences.is_empty() {
        match &locked {
            Some(why) => states::empty(ui, &format!("No sequences: {why}")),
            None => {
                if states::empty_action(ui, "No sequences: the bitmap's images are picked by index", "Add a sequence") {
                    actions.push(add);
                }
            }
        }
        return;
    }
    for s in &sequences {
        sequence_card(ui, app, st, tag, s, images, locked.is_some(), actions);
    }
    theme::section_gap(ui);
    let off = locked.or_else(|| (image >= images).then(|| "No image is on show".to_owned()));
    let item = ToolItem::new(Mark::Font(icon::PLUS), "tex-add-seq", format!("Add a sequence for image {image}")).off(off);
    if controls::icon_tool(ui, &item) {
        actions.push(add);
    }
}

/// One sequence: its label, first image and count, committed (one undo
/// step) when the control is let go, and its sprites as tiles.
#[allow(clippy::too_many_arguments)]
fn sequence_card(
    ui: &Ui,
    app: &App,
    st: &mut TexturesUi,
    tag: TagId,
    s: &SequenceInfo,
    images: usize,
    locked: bool,
    actions: &mut Vec<Action>,
) {
    let name = if s.label.is_empty() { "(no label)" } else { s.label.as_str() };
    let title = if s.added { format!("{name} (added)") } else { name.to_owned() };
    let node = theme::tree_node(ui, &format!("##tex-seq-{}", s.index), &title, dear_imgui_rs::TreeNodeFlags::empty());
    let last = i32::from(s.first) + i32::from(s.count) - 1;
    ui.set_item_tooltip(format!("Images {} to {last}, {} sprites", s.first, s.sprites));
    let Some(_node) = node else {
        return;
    };
    let d = theme::off_if(ui, locked, "Read only: this tag's sequences can't be changed");
    let key = (tag, s.index);
    let stored = [i32::from(s.first), i32::from(s.count)];
    if st.seq_edit.as_ref().is_none_or(|(k, ..)| *k != key) {
        st.seq_edit = Some((key, s.label.clone(), stored));
    }
    let (_, text, range) = st.seq_edit.as_mut().expect("just set");
    let mut done = false;
    ui.set_next_item_width(BAR);
    ui.input_text(format!("##tex-seq-label-{}", s.index), text)
        .hint("Label")
        .build();
    done |= ui.is_item_deactivated_after_edit();
    let last_image = images.saturating_sub(1) as u32;
    let mut first = range[0].clamp(0, last_image as i32) as u32;
    if controls::count_bar(ui, &format!("tex-seq-first-{}", s.index), "First", &mut first, 0, last_image, MIP_BAR) {
        range[0] = first as i32;
    }
    done |= ui.is_item_deactivated();
    ui.same_line();
    let room = (images as u32).saturating_sub(first).max(1);
    let mut count = range[1].clamp(1, room as i32) as u32;
    if controls::count_bar(ui, &format!("tex-seq-count-{}", s.index), "Count", &mut count, 1, room, MIP_BAR) {
        range[1] = count as i32;
    }
    done |= ui.is_item_deactivated();
    if done {
        let (_, text, range) = st.seq_edit.take().expect("set above");
        if text != s.label || range != stored {
            actions.push(Action::Bitmap(BitmapAction::SetSequence {
                tag,
                sequence: s.index,
                label: Some(text),
                first: usize::try_from(range[0]).ok(),
                count: u16::try_from(range[1]).ok(),
            }));
        }
    }

    let open = &app.textures.open[&tag];
    let views: Vec<SpriteView> = (0..s.sprites).map_while(|k| open.sprite(s.index, k)).collect();
    let picked = st.sprite_pick.filter(|p| p.0 == tag && p.1 == s.index).map(|p| p.2);
    if !views.is_empty() {
        let tiles: Vec<Thumb> = views
            .iter()
            .enumerate()
            .map(|(k, v)| Thumb::new(format!("tex-sp-{}-{k}", s.index), k.to_string(), format!("Sprite {k}, of image {}", v.image)))
            .collect();
        let edit = st.sprite_edit;
        let bounds = |k: usize| match edit {
            Some((kk, f)) if kk == (tag, s.index, k) => f.bounds,
            _ => SpriteFields::of(&views[k]).bounds,
        };
        if let Some(k) = controls::thumbnail_grid(ui, &tiles, picked, SPRITE_TILE, |dl, k, a, b| {
            sprite_picture(dl, a, b, bounds(k))
        }) {
            st.sprite_pick = if picked == Some(k) { None } else { Some((tag, s.index, k)) };
        }
        ui.same_line();
    }
    let add = ToolItem::new(
        Mark::Font(icon::PLUS),
        format!("tex-sp-add-{}", s.index),
        "Add a sprite: a copy of the last, or the whole first image",
    );
    if controls::icon_tool(ui, &add) {
        actions.push(Action::Bitmap(BitmapAction::SetSprite {
            tag,
            sequence: s.index,
            sprite: None,
            image: None,
            bounds: None,
            registration: None,
        }));
    }
    if let Some(k) = st.sprite_pick.filter(|p| p.0 == tag && p.1 == s.index).map(|p| p.2)
        && let Some(v) = views.get(k)
    {
        sprite_card(ui, st, tag, s.index, k, v, images, actions);
    }
    d.end();
}

/// A sprite's tile: the image's square with the sprite's box in it.
fn sprite_picture(dl: &Paint, a: [f32; 2], b: [f32; 2], bounds: [f32; 4]) {
    dl.add_rect(a, b, theme::INPUT).filled(true).build();
    let (w, h) = (b[0] - a[0] - 6.0, b[1] - a[1] - 6.0);
    let o = [a[0] + 3.0, a[1] + 3.0];
    let p = |fx: f32, fy: f32| [o[0] + w * fx.clamp(0.0, 1.0), o[1] + h * fy.clamp(0.0, 1.0)];
    dl.add_rect(o, [o[0] + w, o[1] + h], theme::RULE_STRONG).build();
    dl.add_rect(p(bounds[0], bounds[2]), p(bounds[1], bounds[3]), theme::VALUE_FILL_HOVER).filled(true).build();
}

/// The picked sprite's card: the drag on the canvas sets its box; its
/// image and registration are bars here, each committed (one undo step)
/// when let go; Remove.
#[allow(clippy::too_many_arguments)]
fn sprite_card(
    ui: &Ui,
    st: &mut TexturesUi,
    tag: TagId,
    seq: usize,
    k: usize,
    v: &SpriteView,
    images: usize,
    actions: &mut Vec<Action>,
) {
    let key = (tag, seq, k);
    let stored = SpriteFields::of(v);
    let mut f = match st.sprite_edit {
        Some((kk, f)) if kk == key => f,
        _ => stored,
    };
    theme::section_gap(ui);
    head_line(ui, Pix::Marquee, &format!("Sprite {k}"));
    controls::readout(ui, "Drag its box or a corner on the canvas.", None);
    let mut done = false;
    let last = images.saturating_sub(1) as u32;
    let mut image = f.image.clamp(0, last as i32) as u32;
    if controls::count_bar(ui, &format!("tex-sp-image-{seq}-{k}"), "Image", &mut image, 0, last, MIP_BAR) {
        f.image = image as i32;
    }
    done |= ui.is_item_deactivated();
    let reach = reg_reach(stored.registration);
    for (n, name) in ["Reg x", "Reg y"].into_iter().enumerate() {
        ui.same_line();
        let bar = ValueBar { label: name, lo: -reach, hi: reach, decimals: 2, unit: "" };
        controls::value_bar(ui, &format!("tex-sp-r{n}-{seq}-{k}"), &mut f.registration[n], MIP_BAR, bar);
        done |= ui.is_item_deactivated();
    }
    ui.same_line();
    let remove = ToolItem::new(Mark::Font(icon::TRASH), format!("tex-sp-rm-{seq}-{k}"), "Remove this sprite");
    if controls::icon_tool(ui, &remove) {
        st.sprite_edit = None;
        st.sprite_pick = None;
        actions.push(Action::Bitmap(BitmapAction::RemoveSprite { tag, sequence: seq, sprite: k }));
        return;
    }
    if done {
        st.sprite_edit = None;
        if f != stored {
            actions.push(Action::Bitmap(BitmapAction::SetSprite {
                tag,
                sequence: seq,
                sprite: Some(k),
                image: usize::try_from(f.image).ok(),
                bounds: Some(f.bounds),
                registration: Some(f.registration),
            }));
        }
    } else if f != stored {
        st.sprite_edit = Some((key, f));
    }
}

/// The File tab: a PNG in (import, generate) and out (export), and the
/// save into a package.
fn file_tab(ui: &Ui, app: &App, tag: TagId, layer: LayerId, editable: bool, dialogs: bool, actions: &mut Vec<Action>) {
    let read_only = (!editable).then_some("This image is read only");
    let target = app.edit_target().unwrap_or_else(|| "scratch".to_owned());
    let into = [
        ToolItem::new(Mark::Font(icon::FOLDER_OPEN), "tex-import", "Import a PNG over the image, or the selection").off(read_only),
        ToolItem::new(Mark::Font(icon::ZAP), "tex-generate", "Generate a new picture for this image from a prompt").off(read_only),
    ];
    let out = [ToolItem::new(Mark::Font(icon::SEND), "tex-export", "Export the image as a PNG")];
    let save = [ToolItem::new(Mark::Font(icon::PACKAGE), "tex-save-pkg", format!("Save to package {target}: a PNG and a raw patch"))
        .off((layer.face != 0 || layer.slice != 0).then_some("Only face 0, slice 0 saves to a package"))];
    let name = || app.textures.open.get(&tag).map(|o| o.name.clone()).unwrap_or_default();
    match controls::icon_toolbar(ui, &[&into[..], &out[..], &save[..]]) {
        Some((0, 0)) => {
            if let Some(path) = import_dialog(dialogs) {
                actions.push(Action::Bitmap(BitmapAction::Import {
                    tag,
                    layer,
                    rect: app.textures.selection,
                    path,
                }));
            }
        }
        Some((0, _)) => actions.push(Action::Image(ImageAction::Open {
            bitmap: name(),
            image: layer.image as usize,
        })),
        Some((1, _)) => {
            let leaf = name();
            let leaf = if leaf.is_empty() { "bitmap" } else { crate::app::tag_tree::leaf(&leaf) };
            if let Some(path) = export_dialog(dialogs, leaf) {
                actions.push(Action::Bitmap(BitmapAction::Export {
                    tag,
                    layer,
                    mip: 0,
                    path,
                }));
            }
        }
        Some(_) => actions.push(Action::Bitmap(BitmapAction::SaveToPackage {
            tag,
            image: layer.image as usize,
            package: None,
        })),
        None => {}
    }
    controls::readout(ui, "Drop a PNG on the canvas to replace the image, or the selection.", None);
    controls::readout(ui, "The map's save writes every edit into the map.", None);
}

/// A PNG to import.
pub fn import_dialog(dialogs: bool) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    crate::ui::file_dialog::FileDialog::new()
        .set_title("Import a PNG")
        .add_filter("PNG", &["png"])
        .pick_file()
}

/// Where to write a PNG.
pub fn export_dialog(dialogs: bool, name: &str) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    crate::ui::file_dialog::FileDialog::new()
        .set_title("Export as PNG")
        .add_filter("PNG", &["png"])
        .set_file_name(format!("{name}.png"))
        .save_file()
}

/// The File menu's items for the Textures tool.
pub(super) fn file_command(app: &App, dialogs: bool, import: bool, actions: &mut Vec<Action>) {
    let Some((tag, layer)) = app.textures.layer() else { return };
    if import {
        if let Some(path) = import_dialog(dialogs) {
            actions.push(Action::Bitmap(BitmapAction::Import {
                tag, layer, rect: app.textures.selection, path,
            }));
        }
    } else {
        let name = app.textures.open.get(&tag)
            .map(|o| crate::app::tag_tree::leaf(&o.name))
            .unwrap_or("bitmap");
        if let Some(path) = export_dialog(dialogs, name) {
            actions.push(Action::Bitmap(BitmapAction::Export { tag, layer, mip: 0, path }));
        }
    }
}

// ---- The page's own drawn controls (design-standards.md, "Visual
// tools"): the shared ones take a font or tool glyph, and the paint
// tools, channels and views need pictures of their own. ----

/// A picture the page's icon controls draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pix {
    Brush,
    Eraser,
    Clone,
    Bucket,
    Dropper,
    Marquee,
    /// A channel written: 0 red, 1 green, 2 blue, 3 alpha.
    Channel(usize),
    View(View),
    Tile,
    Grid,
    ZoomOut,
    Actual,
    Fit,
    ZoomIn,
    Cut,
    Paste,
    Invert,
    FlipH,
    FlipV,
    TurnRight,
    TurnLeft,
    Turn180,
    CopyChannel,
}

/// `colour` at the style's alpha (a disabled block greys it).
fn ink(ui: &Ui, colour: [f32; 4]) -> [f32; 4] {
    theme::faded(colour, ui.clone_style().alpha())
}

/// Paint `g` about `centre`, within 7 points of it, in `colour`; a
/// channel or view keeps its own hues, faded when not `lit`.
fn paint_pix(ui: &Ui, dl: &Paint, g: Pix, centre: [f32; 2], colour: [f32; 4], lit: bool) {
    use std::f32::consts::{PI, TAU};
    let c = [centre[0].round(), centre[1].round()];
    let p = |x: f32, y: f32| [c[0] + x, c[1] + y];
    let line = |pts: &[[f32; 2]], thickness: f32| {
        dl.add_polyline(pts.iter().map(|q| p(q[0], q[1])).collect(), colour)
            .thickness(thickness)
            .build();
    };
    let alpha = ui.clone_style().alpha() * if lit { 1.0 } else { 0.4 };
    let hue = |k: [f32; 4]| theme::faded(k, alpha);
    match g {
        Pix::Brush => {
            line(&[[5.5, -6.0], [-0.5, 0.0]], 2.0);
            dl.add_circle(p(-3.0, 3.0), 3.0, colour).build();
        }
        Pix::Eraser => {
            line(&[[-6.0, 1.0], [0.0, -5.0], [6.0, 1.0], [0.0, 7.0], [-6.0, 1.0]], 1.5);
            dl.add_poly(&[p(-6.0, 1.0), p(-3.0, -2.0), p(3.0, 4.0), p(0.0, 7.0)], colour);
        }
        Pix::Clone => {
            dl.add_arc(p(0.0, -4.5), 2.5, 0.0, TAU, colour, 1.5);
            line(&[[0.0, -2.0], [0.0, 0.5]], 1.5);
            dl.add_rect(p(-5.5, 0.5), p(5.5, 3.5), colour).rounding(1.0).filled(true).build();
            line(&[[-6.0, 6.0], [6.0, 6.0]], 1.5);
        }
        Pix::Bucket => {
            line(&[[-6.0, -1.0], [-1.0, -6.0], [4.0, -1.0], [-1.0, 4.0], [-6.0, -1.0]], 1.5);
            dl.add_poly(&[p(-6.0, -1.0), p(4.0, -1.0), p(-1.0, 4.0)], colour);
            dl.add_circle(p(5.5, 3.5), 1.8, colour).build();
        }
        Pix::Dropper => {
            line(&[[-5.5, 5.5], [1.5, -1.5]], 2.0);
            line(&[[0.0, -5.0], [5.0, 0.0]], 1.5);
            dl.add_circle(p(3.5, -3.5), 2.6, colour).build();
        }
        Pix::Marquee => {
            for i in 0..4 {
                let a = -6.0 + 3.2 * i as f32;
                line(&[[a, -5.0], [a + 2.0, -5.0]], 1.5);
                line(&[[a, 5.0], [a + 2.0, 5.0]], 1.5);
            }
            for i in 0..3 {
                let b = -3.0 + 2.6 * i as f32;
                line(&[[-6.0, b], [-6.0, b + 1.6]], 1.5);
                line(&[[6.0, b], [6.0, b + 1.6]], 1.5);
            }
        }
        // A channel written is a dot of its colour; alpha a half-filled one.
        Pix::Channel(i) => {
            let k = CHANNEL_INK[i.min(3)];
            if i < 3 {
                dl.add_circle(c, 4.5, hue(k)).build();
            } else {
                dl.add_arc(c, 4.5, 0.0, TAU, hue(k), 1.5);
                let half: Vec<[f32; 2]> = (0..=8)
                    .map(|s| {
                        let a = PI * 0.5 + PI * s as f32 / 8.0;
                        [c[0] + a.cos() * 4.5, c[1] + a.sin() * 4.5]
                    })
                    .collect();
                dl.add_poly(&half, hue(k));
            }
        }
        // A view is a square of what it shows.
        Pix::View(v) => match v {
            View::Rgb => {
                for (k, x) in [-5.5f32, -1.5, 2.5].into_iter().enumerate() {
                    dl.add_rect(p(x, -5.0), p(x + 3.0, 5.0), hue(CHANNEL_INK[k])).filled(true).build();
                }
            }
            View::Red | View::Green | View::Blue => {
                let k = match v {
                    View::Red => 0,
                    View::Green => 1,
                    _ => 2,
                };
                dl.add_rect(p(-4.5, -4.5), p(4.5, 4.5), hue(CHANNEL_INK[k])).rounding(1.0).filled(true).build();
            }
            View::Alpha => {
                let (black, white) = (hue(theme::PURE_BLACK), hue(theme::PURE_WHITE));
                dl.add_gradient(p(-5.0, -5.0), p(5.0, 5.0), [black, white, white, black]);
            }
            View::Checker => {
                for (q, (x, y)) in [(-5.0f32, -5.0f32), (0.0, -5.0), (-5.0, 0.0), (0.0, 0.0)].into_iter().enumerate() {
                    let shade = if q == 0 || q == 3 { colour } else { theme::faded(colour, 0.35) };
                    dl.add_rect(p(x, y), p(x + 5.0, y + 5.0), shade).filled(true).build();
                }
            }
        },
        Pix::Tile => {
            for i in 0..3 {
                for j in 0..3 {
                    let (x, y) = (-6.5 + 4.5 * i as f32, -6.5 + 4.5 * j as f32);
                    let r = dl.add_rect(p(x, y), p(x + 3.5, y + 3.5), colour);
                    if i == 1 && j == 1 { r.filled(true).build() } else { r.build() }
                }
            }
        }
        Pix::Grid => {
            dl.add_rect(p(-6.0, -6.0), p(6.0, 6.0), colour).build();
            for v in [-2.0f32, 2.0] {
                line(&[[v, -6.0], [v, 6.0]], 1.0);
                line(&[[-6.0, v], [6.0, v]], 1.0);
            }
        }
        Pix::ZoomOut | Pix::ZoomIn => {
            dl.add_arc(p(-1.5, -1.5), 4.5, 0.0, TAU, colour, 1.5);
            line(&[[1.8, 1.8], [6.0, 6.0]], 2.0);
            line(&[[-4.0, -1.5], [1.0, -1.5]], 1.5);
            if g == Pix::ZoomIn {
                line(&[[-1.5, -4.0], [-1.5, 1.0]], 1.5);
            }
        }
        Pix::Actual => {
            let w = theme::caption_width(ui, "1:1");
            let at = [(c[0] - w * 0.5).round(), (c[1] - theme::CAPTION_SIZE * 0.5).round() - 1.0];
            theme::caption_text(ui, dl, at, colour, "1:1");
        }
        Pix::Fit => {
            for (sx, sy) in [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                line(&[[6.0 * sx, 2.0 * sy], [6.0 * sx, 6.0 * sy], [2.0 * sx, 6.0 * sy]], 1.5);
            }
        }
        Pix::Cut => {
            dl.add_arc(p(-3.5, 4.0), 2.2, 0.0, TAU, colour, 1.5);
            dl.add_arc(p(3.5, 4.0), 2.2, 0.0, TAU, colour, 1.5);
            line(&[[-2.2, 2.2], [3.5, -6.5]], 1.5);
            line(&[[2.2, 2.2], [-3.5, -6.5]], 1.5);
        }
        Pix::Paste => {
            dl.add_rect(p(-5.0, -4.0), p(5.0, 6.5), colour).rounding(1.0).thickness(1.5).build();
            dl.add_rect(p(-2.5, -6.5), p(2.5, -2.5), colour).rounding(1.0).filled(true).build();
        }
        Pix::Invert => {
            dl.add_rect(p(-6.0, -6.0), p(6.0, 6.0), colour).thickness(1.5).build();
            dl.add_rect(p(-6.0, -6.0), p(0.0, 6.0), colour).filled(true).build();
        }
        Pix::FlipH | Pix::FlipV => {
            // Drawn for left to right; top to bottom swaps x and y.
            let t = |x: f32, y: f32| if g == Pix::FlipH { [x, y] } else { [y, x] };
            for i in 0..4 {
                let y = -6.5 + 3.5 * i as f32;
                line(&[t(0.0, y), t(0.0, y + 2.0)], 1.0);
            }
            let q = |x: f32, y: f32| {
                let v = t(x, y);
                p(v[0], v[1])
            };
            dl.add_poly(&[q(-1.5, -5.0), q(-1.5, 5.0), q(-7.0, 0.0)], colour);
            line(&[t(1.5, -5.0), t(7.0, 0.0), t(1.5, 5.0), t(1.5, -5.0)], 1.5);
        }
        Pix::TurnRight | Pix::TurnLeft | Pix::Turn180 => {
            let from = if g == Pix::Turn180 { PI * 0.5 } else { PI };
            dl.add_arc(c, 5.0, from, TAU, colour, 1.5);
            if g == Pix::TurnLeft {
                line(&[[-7.0, -2.0], [-5.0, 0.8], [-2.5, -2.0]], 1.5);
            } else {
                line(&[[2.5, -2.0], [5.0, 0.8], [7.0, -2.0]], 1.5);
            }
        }
        Pix::CopyChannel => {
            dl.add_circle(p(-5.0, 0.0), 2.2, colour).build();
            line(&[[-2.0, 0.0], [2.5, 0.0]], 1.5);
            line(&[[0.5, -2.2], [2.8, 0.0], [0.5, 2.2]], 1.5);
            dl.add_arc(p(5.5, 0.0), 1.6, 0.0, TAU, colour, 1.5);
        }
    }
}

/// One icon tool of the page's own pictures, `control_h` square: dim at
/// rest, the hover and press fills, selected while `on`; greyed with its
/// reason as the tooltip when `off`. Whether it was clicked.
fn pix_tool(ui: &Ui, id: &str, glyph: Pix, tip: &str, on: bool, off: Option<&str>) -> bool {
    let h = theme::control_h();
    let clicked = {
        let _grey = theme::off(ui, off);
        let (clicked, hovered, held) = theme::press_box(ui, &format!("###{id}"), [h, h]);
        let [x, y] = ui.item_rect_min();
        let colour = if on || hovered || held { theme::TEXT } else { theme::DIM };
        let dl = theme::paint();
        theme::paint_face(&dl, [x, y], [x + h, y + h], Face::Bare, Press { selected: on, hovered, held });
        paint_pix(ui, &dl, glyph, [x + h * 0.5, y + h * 0.5], ink(ui, colour), true);
        theme::nav_ring(ui);
        clicked
    };
    if off.is_some() {
        return false;
    }
    if !tip.is_empty() {
        ui.set_item_tooltip(tip);
    }
    clicked
}

/// One segment of a [`well`].
struct Seg {
    id: String,
    glyph: Pix,
    tip: String,
    /// Drawn raised: the tool in use, a channel written.
    on: bool,
    /// A channel's or view's hues at full strength.
    lit: bool,
}

/// Icons side by side in one well, those `on` raised: a mode (one on) or
/// a set of switches (any on). The index clicked.
fn well(ui: &Ui, segs: &[Seg]) -> Option<usize> {
    let h = theme::control_h();
    let [x, y] = ui.cursor_screen_pos();
    let w = segs.len() as f32 * h;
    {
        let dl = theme::paint();
        dl.add_rect([x, y], [x + w, y + h], ink(ui, theme::INPUT)).rounding(theme::control_r(theme::CONTROL_R)).filled(true).build();
        dl.add_rect([x + 0.5, y + 0.5], [x + w - 0.5, y + h - 0.5], ink(ui, theme::CONTROL_BORDER))
            .rounding(theme::control_r(theme::CONTROL_R))
            .build();
    }
    let mut picked = None;
    for (i, s) in segs.iter().enumerate() {
        if i > 0 {
            ui.same_line_with_spacing(0.0, 0.0);
        }
        let (clicked, hovered, held) = theme::press_box(ui, &format!("###{}", s.id), [h, h]);
        let [ix, iy] = ui.item_rect_min();
        let fill = match (held, s.on, hovered) {
            (true, ..) => Some(theme::PRESS),
            (_, true, true) => Some(theme::BOX_HOVER),
            (_, true, _) => Some(theme::ACTIVE_CONTROL),
            (_, _, true) => Some(theme::HOVER),
            _ => None,
        };
        let dl = theme::paint();
        if let Some(fill) = fill {
            dl.add_rect([ix + 2.0, iy + 2.0], [ix + h - 2.0, iy + h - 2.0], ink(ui, fill))
                .rounding((theme::control_r(theme::CONTROL_R) - 1.0).max(0.0))
                .filled(true)
                .build();
        }
        let colour = if s.on || hovered || held { theme::TEXT } else { theme::DIM };
        paint_pix(ui, &dl, s.glyph, [ix + h * 0.5, iy + h * 0.5], ink(ui, colour), s.lit);
        theme::nav_ring(ui);
        if !s.tip.is_empty() {
            ui.set_item_tooltip(&s.tip);
        }
        if clicked {
            picked = Some(i);
        }
    }
    picked
}

/// What stands between two controls of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gap {
    /// A hairline: the next control starts a group.
    Rule,
    /// Two segments of one group.
    Segment,
    /// Two controls of one group that are not segments.
    Control,
}

/// The right edge of the row the cursor starts.
fn row_right(ui: &Ui) -> f32 {
    ui.cursor_screen_pos()[0] + ui.content_region_avail()[0]
}

/// Whether a control `w` wide fits after the last one (ending at `last`)
/// and `gap` before `right`.
fn fits(last: f32, gap: f32, w: f32, right: f32) -> bool {
    last + gap + w <= right
}

/// Puts the next control, `w` wide, beside the last one when it fits
/// before `right` (after a hairline when it starts a group); otherwise it
/// starts the next row.
fn beside(ui: &Ui, right: f32, w: f32, gap: Gap) {
    let space = match gap {
        Gap::Rule => controls::strip_rule_width(),
        Gap::Segment => theme::SEGMENT_GAP,
        Gap::Control => CONTROL_GAP,
    };
    if !fits(ui.item_rect_max()[0], space, w, right) {
        return;
    }
    match gap {
        Gap::Rule => controls::strip_rule(ui),
        _ => ui.same_line_with_spacing(0.0, space),
    }
}

/// A colour with its alpha over a checker, from `a` to `b`.
fn paint_swatch(dl: &Paint, a: [f32; 2], b: [f32; 2], c: [u8; 4], alpha: f32) {
    let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
    dl.add_rect(a, b, theme::faded(CHECKER_DARK, alpha)).filled(true).build();
    dl.add_rect(a, mid, theme::faded(CHECKER_LIGHT, alpha)).filled(true).build();
    dl.add_rect(mid, b, theme::faded(CHECKER_LIGHT, alpha)).filled(true).build();
    dl.add_rect(a, b, theme::faded(to_f32(c), alpha)).filled(true).build();
}

/// A colour with its alpha as one swatch, `size` square; a click opens
/// its picker. Whether the colour changed.
fn colour_swatch(ui: &Ui, id: &str, colour: &mut [u8; 4], size: f32, tip: &str) -> bool {
    let popup = format!("##{id}-pick");
    let (clicked, hovered, held) = theme::press_box(ui, &format!("###{id}"), [size, size]);
    let [x, y] = ui.item_rect_min();
    let dl = theme::paint();
    paint_swatch(&dl, [x + 3.0, y + 3.0], [x + size - 3.0, y + size - 3.0], *colour, ui.clone_style().alpha());
    let border = if hovered || held { theme::BOX_HOVER } else { theme::CONTROL_BORDER };
    dl.add_rect([x + 1.5, y + 1.5], [x + size - 1.5, y + size - 1.5], ink(ui, border))
        .rounding(theme::control_r(theme::CONTROL_R))
        .build();
    theme::nav_ring(ui);
    if !tip.is_empty() {
        ui.set_item_tooltip(tip);
    }
    if clicked {
        crate::ui::controls::open_popup_below(ui, &popup);
    }
    let style = theme::popup_style(ui);
    let open = crate::ui::controls::begin_popup_below(ui, &popup);
    drop(style);
    let Some(_open) = open else {
        return false;
    };
    let mut f = to_f32(*colour);
    if ui.color_picker4("##picker", &mut f) {
        *colour = to_u8(f);
        return true;
    }
    false
}

/// A recent colour as a small swatch. Whether it was clicked.
fn colour_chip(ui: &Ui, id: &str, colour: [u8; 4], size: f32) -> bool {
    let (clicked, hovered, held) = theme::press_box(ui, &format!("###{id}"), [size, size]);
    let [x, y] = ui.item_rect_min();
    let dl = theme::paint();
    paint_swatch(&dl, [x + 1.0, y + 1.0], [x + size - 1.0, y + size - 1.0], colour, ui.clone_style().alpha());
    if hovered || held {
        dl.add_rect([x + 0.5, y + 0.5], [x + size - 0.5, y + size - 0.5], ink(ui, theme::BOX_HOVER)).build();
    }
    theme::nav_ring(ui);
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn short(text: &str) -> bool {
        text.chars().count() <= 90 && !text.contains('\n')
    }

    /// A tooltip is one short line: the name, then the key.
    #[test]
    fn every_tooltip_is_one_short_line() {
        let mut tips: Vec<String> = PaintTool::ALL.iter().map(|t| tool_tip(*t)).collect();
        tips.extend(View::ALL.iter().map(|v| view_tip(*v).to_owned()));
        tips.extend(TURNS.iter().map(|(.., name)| (*name).to_owned()));
        tips.extend(ZOOMS.iter().map(|(.., tip)| (*tip).to_owned()));
        tips.extend(AdjustKind::ALL.iter().map(|k| k.label().to_owned()));
        for tip in &tips {
            assert!(short(tip), "{tip:?}");
        }
        assert_eq!(tool_tip(PaintTool::Fill), "Fill (G)");
        assert_eq!(tool_tip(PaintTool::Select), "Select (M)");
    }

    /// One picture, one meaning: no two tools of the strip share one.
    #[test]
    fn no_two_strip_controls_share_a_picture() {
        let mut all: Vec<Pix> = PaintTool::ALL.iter().map(|t| tool_look(*t).0).collect();
        all.extend((0..4).map(Pix::Channel));
        all.extend(View::ALL.iter().map(|v| Pix::View(*v)));
        all.extend([Pix::Tile, Pix::Grid, Pix::Cut, Pix::Paste, Pix::Invert, Pix::CopyChannel]);
        all.extend(TURNS.iter().map(|(_, g, _)| *g));
        all.extend(ZOOMS.iter().map(|(_, g, _)| *g));
        for (i, a) in all.iter().enumerate() {
            assert!(!all[i + 1..].contains(a), "{a:?} is drawn twice");
        }
    }

    #[test]
    fn every_tab_and_adjustment_has_its_own_name() {
        for (i, (tab, glyph, name)) in TABS.iter().enumerate() {
            for (other, g, n) in &TABS[i + 1..] {
                assert!(tab != other && glyph != g && name != n);
            }
        }
        for (i, a) in AdjustKind::ALL.iter().enumerate() {
            for b in &AdjustKind::ALL[i + 1..] {
                assert_ne!(a.short(), b.short());
            }
        }
    }

    #[test]
    fn a_press_takes_a_corner_before_the_inside() {
        let (a, b) = ([10.0, 10.0], [50.0, 30.0]);
        assert_eq!(grip_at(a, b, [11.0, 9.0], 6.0), Some(Grip::Corner(0)));
        assert_eq!(grip_at(a, b, [49.0, 12.0], 6.0), Some(Grip::Corner(1)));
        assert_eq!(grip_at(a, b, [52.0, 31.0], 6.0), Some(Grip::Corner(2)));
        assert_eq!(grip_at(a, b, [9.0, 29.0], 6.0), Some(Grip::Corner(3)));
        assert_eq!(grip_at(a, b, [30.0, 20.0], 6.0), Some(Grip::Move));
        assert_eq!(grip_at(a, b, [80.0, 20.0], 6.0), None);
    }

    #[test]
    fn a_moved_sprite_keeps_its_size_on_the_image() {
        let start = [0.25, 0.75, 0.5, 1.0];
        assert_eq!(drag_bounds(start, Grip::Move, [0.5, -0.25]), [0.5, 1.0, 0.25, 0.75]);
        assert_eq!(drag_bounds(start, Grip::Move, [-1.0, 0.5]), [0.0, 0.5, 0.5, 1.0]);
        // A box already past the edge is not flung across: it stays put.
        assert_eq!(drag_bounds([0.0, 1.2, 0.0, 1.0], Grip::Move, [0.3, 0.0])[0], 0.0);
    }

    #[test]
    fn a_corner_dragged_past_its_opposite_swaps_the_edges() {
        let start = [0.25, 0.5, 0.25, 0.5];
        // The top left corner out to the left and up.
        assert_eq!(drag_bounds(start, Grip::Corner(0), [-0.25, -0.25]), [0.0, 0.5, 0.0, 0.5]);
        // The bottom right corner pulled past the top left: still ordered.
        assert_eq!(drag_bounds(start, Grip::Corner(2), [-0.5, -0.5]), [0.0, 0.25, 0.0, 0.25]);
        // Off the image is held on it.
        assert_eq!(drag_bounds(start, Grip::Corner(1), [2.0, 0.0])[1], 1.0);
    }

    #[test]
    fn a_dragged_box_lands_on_whole_pixels() {
        assert_eq!(snap_bounds([0.26, 0.74, 0.0, 0.51], 4, 2), [0.25, 0.75, 0.0, 0.5]);
        assert_eq!(snap_bounds([0.3, 0.6, 0.1, 0.9], 0, 0), [0.3, 0.6, 0.1, 0.9]);
    }

    #[test]
    fn the_size_picture_reads_back_the_power_of_two_it_shows() {
        for n in [1, 2, 64, 256, 1024, 4096] {
            assert_eq!(frac_side(side_frac(n)), n);
        }
        assert_eq!(frac_side(-1.0), 1);
        assert_eq!(frac_side(2.0), 4096);
        assert_eq!(side_frac(9000), 1.0);
        // A side between powers of two lands on the nearer.
        assert_eq!(frac_side(side_frac(300)), 256);
    }

    #[test]
    fn fit_fills_the_room_and_keeps_the_zoom_in_range() {
        assert_eq!(fit_zoom([512.0, 1024.0], 256, 256, 1.0), 2.0);
        assert_eq!(fit_zoom([768.0, 768.0], 256, 256, 3.0), 1.0);
        assert_eq!(fit_zoom([1.0, 1.0], 4096, 4096, 1.0), 0.25);
        assert_eq!(fit_zoom([0.0, 100.0], 16, 16, 1.0), 1.0);
    }

    #[test]
    fn a_seam_shows_where_the_edge_steps_well_above_the_inside() {
        let even = Seams { across_x: 3.0, across_y: 3.0, inside_x: 2.5, inside_y: 2.5 };
        assert!(!seam_shows(&even));
        let seam = Seams { across_x: 30.0, ..even };
        assert!(seam_shows(&seam));
    }

    #[test]
    fn a_registration_bar_reaches_past_the_stored_point() {
        assert_eq!(reg_reach([0.0, 0.0]), 2.0);
        assert_eq!(reg_reach([16.0, -4.0]), 32.0);
        assert_eq!(reg_reach([f32::NAN, 0.0]), 2.0);
    }

    #[test]
    fn a_control_fits_only_before_the_edge() {
        assert!(fits(100.0, 6.0, 26.0, 132.0));
        assert!(!fits(100.0, 6.0, 26.0, 131.0));
    }
}
