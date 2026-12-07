//! The Bitmaps tab's texture editor (docs/apps/studio/texture-editor.md;
//! the tools in docs/tools/mesh-edit/modeling.md, "Texture editing"): the
//! map's bitmaps on the left, the canvas in the centre (zoom, pan, the
//! pixel grid, a channel view, a mip, the 3 x 3 tiled preview, the tools)
//! and the tool's settings, the recent colours, the adjustments with their
//! live preview, the image's size and format with its save cost, PNG in and
//! out and the save into a package in the inspector. State lives in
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

use crate::ui::controls;
use std::path::PathBuf;

use bitmap_edit::{
    Adjust, BitmapOp, Canvas, Channel, Channels, LayerId, Rect, Turn, View, mip_levels, seams,
    tiled_pixel, wrap,
};
use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};
use dear_imgui_wgpu::ExternalTextureId;
use map::TagId;
use tags::PixelFormat;
use tags::bitmap_grow::SpriteView;

use crate::app::image_gen::ImageAction;
use crate::app::textures::{BitmapAction, PaintTool};
use crate::app::{Action, App, Doc};
use crate::app::panel_state::Panel;
use crate::ui::states;
use crate::theme::{self, Fonts, icon};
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

/// The adjustments the Adjust section offers with a live preview.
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
    /// The adjustment is shown on the canvas as the sliders move.
    live: bool,
    /// What the last preview sent was, so a frame with no change sends
    /// none.
    previewed: Option<(TagId, BitmapOp)>,
    /// The channel **Copy channel** reads.
    copy_from: Channel,
    /// The Resize fields and the image they were filled from.
    resize: Option<((TagId, usize), [i32; 2], PixelFormat)>,
    /// The sequence fields being typed (label, first image, count) and the
    /// sequence they belong to, committed when the field is left.
    seq_edit: Option<((TagId, usize), String, [i32; 2])>,
    /// The sprite fields being typed, committed when a field is left.
    sprite_edit: Option<((TagId, usize, usize), SpriteFields)>,
}

/// A sprite's fields as typed.
#[derive(Clone, Copy)]
struct SpriteFields {
    image: i32,
    /// Left, right, top, bottom.
    bounds: [f32; 4],
    registration: [f32; 2],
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
        }
    }
}

impl TexturesUi {
    /// The Adjust section's adjustment as its fields are now.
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

    /// Puts the Adjust section's fields back to doing nothing.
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

/// A button each for the turns of the whole layer or the selection.
const TURNS: [(&str, Turn); 5] = [
    ("Flip horizontal", Turn::FlipHorizontal),
    ("Flip vertical", Turn::FlipVertical),
    ("Turn 90 right", Turn::Quarter),
    ("Turn 180", Turn::Half),
    ("Turn 90 left", Turn::ThreeQuarters),
];

/// Screen points a pixel needs before the grid is drawn.
const GRID_FROM: f32 = 8.0;
/// The checker's square, in screen points.
const CHECKER: f32 = 8.0;
const CHECKER_DARK: [f32; 4] = [0.16, 0.16, 0.16, 1.0];
const CHECKER_LIGHT: [f32; 4] = [0.24, 0.24, 0.24, 1.0];
const GRID_LINE: [f32; 4] = [1.0, 1.0, 1.0, 0.10];
const TILE_EDGE: [f32; 4] = [1.0, 1.0, 1.0, 0.35];

fn channel_label(c: Channel) -> &'static str {
    match c {
        Channel::R => "Red",
        Channel::G => "Green",
        Channel::B => "Blue",
        Channel::A => "Alpha",
        Channel::Luma => "Luma",
    }
}

fn heading(ui: &Ui, fonts: &Fonts, t: &str) {
    let f = ui.push_font(fonts.bold);
    ui.text(t);
    f.pop();
}

fn short(name: &str) -> &str {
    name.rsplit('\\').next().unwrap_or(name)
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

/// The map's bitmaps; a `*` marks one with edits.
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
        states::empty(ui, "The open map has no bitmaps");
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
        let mark = if edited { "* " } else { "" };
        let label = format!("{mark}{}##tex-{}", short(name), id.0);
        if ui
            .selectable_config(&label)
            .selected(selected == Some(*id))
            .build()
        {
            actions.push(Action::Bitmap(BitmapAction::Select { tag: *id, image: 0 }));
        }
        if ui.is_item_hovered() {
            ui.tooltip_text(name);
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
    heading(ui, fonts, short(&h.name));
    ui.same_line();
    ui.text_disabled(format!("{} {}", h.kind, h.format));
    if h.images > 1 {
        ui.same_line();
        if let Some(_c) = theme::combo(ui, &"##tex-image", &format!("Image {}", layer.image), 90.0) {
            for i in 0..h.images {
                if ui
                    .selectable_config(format!("Image {i}##tex-img-{i}"))
                    .selected(i == layer.image as usize)
                    .build()
                {
                    actions.push(Action::Bitmap(BitmapAction::Select { tag, image: i }));
                }
            }
        }
    }
    if h.faces.len() > 1 {
        ui.same_line();
        if let Some(_c) = theme::combo(ui, &"##tex-face", &format!("Face {}", layer.face), 90.0) {
            for &f in &h.faces {
                if ui
                    .selectable_config(format!("Face {f}##tex-face-{f}"))
                    .selected(f == layer.face)
                    .build()
                {
                    actions.push(Action::Bitmap(BitmapAction::Layer {
                        face: f,
                        slice: layer.slice,
                    }));
                }
            }
        }
    }
    if h.slices > 1 {
        ui.same_line();
        ui.set_next_item_width(120.0);
        let mut s = layer.slice as i32;
        if ui.slider_i32("Slice##tex-slice", &mut s, 0, h.slices as i32 - 1) {
            actions.push(Action::Bitmap(BitmapAction::Layer {
                face: layer.face,
                slice: s.max(0) as u32,
            }));
        }
    }
    // The tools (B, E, S, G, I, M), the zoom.
    for t in PaintTool::ALL {
        if ui.radio_button_bool(
            format!("{}##tex-tool-{t:?}", t.label()),
            app.textures.tool == t,
        ) {
            app.textures.tool = t;
        }
        ui.same_line();
    }
    ui.set_next_item_width(110.0);
    ui.slider_f32("Zoom##tex-zoom", &mut app.textures.zoom, 0.25, 64.0);
    if let Some(why) = &h.error {
        states::failed(ui, "This bitmap could not be read", why);
    }
    if let Some(why) = &h.locked {
        ui.text_colored(theme::WARN, format!("{} Read only: {why}", icon::INFO));
    }
    let Some((w, hgt)) = h.size else {
        ui.text_disabled("This image has no pixels to show.");
        return;
    };
    view_row(ui, app, w, hgt);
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

    // The mouse.
    let tool = app.textures.tool;
    // A line starts where the last stroke on this layer ended.
    if st.last_layer != Some((tag, layer)) {
        st.last_layer = Some((tag, layer));
        st.last = [f32::NAN; 2];
    }
    if pressed && inside {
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
    let at = |p: [f32; 2]| [origin[0] + p[0] * zoom, origin[1] + p[1] * zoom];
    let clamp = |p: [f32; 2]| [p[0].clamp(0.0, w as f32), p[1].clamp(0.0, hgt as f32)];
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
    // The sprites cut from this image, outlined over it.
    if let Some(open) = app.textures.open.get(&tag) {
        let mut i = 0;
        while let Some(seq) = open.sequence(i) {
            for rec in &seq.sprites {
                let v = SpriteView::read(rec);
                if i32::from(v.image) == layer.image as i32 {
                    let (fw, fh) = (w as f32, hgt as f32);
                    dl.add_rect(
                        at([v.left * fw, v.top * fh]),
                        at([v.right * fw, v.bottom * fh]),
                        theme::SCREEN_WIDGET,
                    )
                    .thickness(1.0)
                    .build();
                }
            }
            i += 1;
        }
    }
    if hovered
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
        // Over a neighbour tile the readout is the layer's pixel there.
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
        ui.text_disabled(format!(
            "Seams: left to right {:.1} (inside {:.1}), top to bottom {:.1} (inside {:.1})",
            s.across_x, s.inside_x, s.across_y, s.inside_y
        ));
        ui.set_item_tooltip(
            "The mean step across each wrapped edge, beside the mean step between neighbouring pixels inside: an edge well above the inside shows as a seam",
        );
    }
    if mip > 0 {
        ui.text_disabled(format!(
            "Mip {mip} is shown read only: a box-filtered half of the one above at each level. Mip 0 paints."
        ));
    }
}

/// The channel view, the mip, the tiled preview and the grid.
fn view_row(ui: &Ui, app: &mut App, w: u32, h: u32) {
    let t = &mut app.textures;
    if let Some(_c) = theme::combo(ui, "##tex-view", t.view.label(), 140.0) {
        for v in View::ALL {
            if ui
                .selectable_config(format!("{}##tex-view-{v:?}", v.label()))
                .selected(v == t.view)
                .build()
            {
                t.view = v;
            }
        }
    }
    ui.same_line();
    let levels = mip_levels(w, h);
    t.mip = t.mip.min(levels - 1);
    let label = |m: u32| format!("Mip {m}  {}x{}", (w >> m).max(1), (h >> m).max(1));
    if let Some(_c) = theme::combo(ui, "##tex-mip", &label(t.mip), 140.0) {
        for m in 0..levels {
            if ui
                .selectable_config(format!("{}##tex-mip-{m}", label(m)))
                .selected(m == t.mip)
                .build()
            {
                t.mip = m;
            }
        }
    }
    ui.same_line();
    theme::checkbox(ui, "Tile 3x3##tex-tiled", &mut t.tiled);
    ui.same_line();
    theme::checkbox(ui, "Grid##tex-grid", &mut t.grid);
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
fn checker(dl: &dear_imgui_rs::DrawListMut<'_>, min: [f32; 2], max: [f32; 2]) {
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

/// The tool's settings, the image, the adjustments and PNG in and out.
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
    if theme::fold(ui, "Tool##tex-tool", true) {
        let t = &mut app.textures;
        ui.slider_f32("Size##tex-size", &mut t.brush.size, 1.0, 256.0);
        ui.slider_f32("Hardness##tex-hardness", &mut t.brush.hardness, 0.0, 1.0);
        ui.slider_f32("Opacity##tex-opacity", &mut t.brush.opacity, 0.0, 1.0);
        ui.slider_f32("Spacing##tex-spacing", &mut t.brush.spacing, 0.05, 2.0);
        ui.slider_f32("Fill tolerance##tex-tol", &mut t.tolerance, 0.0, 1.0);
        let mut fg = to_f32(t.fg);
        if ui.color_edit4("Colour##tex-fg", &mut fg) {
            t.fg = to_u8(fg);
        }
        let mut bg = to_f32(t.bg);
        if ui.color_edit4("Other colour (X swaps)##tex-bg", &mut bg) {
            t.bg = to_u8(bg);
        }
        // The recent colours: a click makes one the colour.
        if t.recent.is_empty() {
            ui.text_disabled("Recent colours show here once you paint, fill or pick.");
        } else {
            let mut pick = None;
            for (i, c) in t.recent.iter().enumerate() {
                if i > 0 {
                    ui.same_line();
                }
                if ui
                    .color_button_config(format!("##tex-recent-{i}"), to_f32(*c))
                    .size([20.0, 20.0])
                    .build()
                {
                    pick = Some(*c);
                }
            }
            if let Some(c) = pick {
                t.fg = c;
            }
        }
        ui.text("Channels");
        ui.same_line();
        theme::checkbox(ui, &"R##tex-r", &mut t.channels.r);
        ui.same_line();
        theme::checkbox(ui, &"G##tex-g", &mut t.channels.g);
        ui.same_line();
        theme::checkbox(ui, &"B##tex-b", &mut t.channels.b);
        ui.same_line();
        theme::checkbox(ui, &"A##tex-a", &mut t.channels.a);
        if !t.channels.any() {
            t.channels.a = true;
        }
        if t.tool == PaintTool::Clone {
            match t.clone_source {
                Some((_, s)) => ui.text(format!(
                    "Clone source: pixel {}, {}. Drag to copy from there; Alt+click moves the source.",
                    s[0] as u32,
                    s[1] as u32
                )),
                None => ui.text_disabled(
                    "Clone: click the canvas to set the source, then drag to copy from it.",
                ),
            }
        }
    }
    if theme::fold(ui, "Selection##tex-sel", true) {
        match app.textures.selection {
            Some(r) => {
                ui.text(format!("{} by {} at {}, {}", r.w, r.h, r.x, r.y));
                if ui.button("Clear selection##tex-clear") {
                    app.textures.selection = None;
                }
                ui.text_disabled(
                    "Drag inside it with Select (M) to move its pixels, Alt+drag to copy them.",
                );
            }
            None => ui.text_disabled("None: fill, adjust and import take the whole layer."),
        }
        let d = ui.begin_disabled_with_cond(!editable);
        if ui.button("Copy##tex-copy-sel") {
            actions.push(Action::Bitmap(BitmapAction::Copy { tag, layer }));
        }
        ui.same_line();
        if ui.button("Cut##tex-cut-sel") {
            actions.push(Action::Bitmap(BitmapAction::Cut { tag, layer }));
        }
        ui.same_line();
        let none = app.textures.clipboard.is_none();
        let dp = ui.begin_disabled_with_cond(none);
        if ui.button("Paste##tex-paste-sel") {
            actions.push(Action::Bitmap(BitmapAction::Paste {
                tag,
                layer,
                at: None,
            }));
        }
        dp.end();
        d.end();
        if let Some(c) = &app.textures.clipboard {
            ui.text_disabled(format!(
                "Copied: {} by {}. Paste puts it at the selection's corner, as it is.",
                c.width, c.height
            ));
        }
    }
    let d = ui.begin_disabled_with_cond(!editable);
    if theme::fold(ui, "Adjust##tex-adjust", false) {
        adjust_section(ui, app, st, tag, layer, actions);
    } else if st.previewed.take().is_some() {
        // A closed section shows no preview.
        actions.push(Action::Bitmap(BitmapAction::Preview(None)));
    }
    d.end();
    if theme::fold(ui, "Image##tex-image-info", true) {
        if let Some(info) = app
            .textures
            .open
            .get(&tag)
            .and_then(|o| o.images.get(layer.image as usize))
        {
            ui.text(format!(
                "{} by {}, depth {}, {} {}",
                info.width, info.height, info.depth, info.kind, info.format
            ));
            match &info.added {
                Some(a) => ui.text(format!(
                    "Added, from image {}: the save writes it whole",
                    a.from
                )),
                None => ui.text(format!(
                    "{} mips stored; pixels in the {} file",
                    info.mips, info.pixels
                )),
            }
        }
        image_shape(ui, app, st, tag, layer.image as usize, actions);
        ui.text_wrapped(
            "Every edit shows in the level view as you make it, and on a paired game. Save to package keeps the picture in the edit target; the map's save writes it into the map. An added image or sequence moves the whole bitmap tag to the end of the map's metadata when the map is saved.",
        );
    }
    if theme::fold(ui, "PNG##tex-png", true) {
        let d = ui.begin_disabled_with_cond(!editable);
        if ui.button(format!("{} Import...##tex-import", icon::FOLDER_OPEN))
            && let Some(path) = import_dialog(dialogs)
        {
            actions.push(Action::Bitmap(BitmapAction::Import {
                tag,
                layer,
                rect: app.textures.selection,
                path,
            }));
        }
        ui.same_line();
        if ui.button(format!("{} Generate...##tex-generate", icon::ZAP)) {
            let name = app
                .textures
                .open
                .get(&tag)
                .map(|o| o.name.clone())
                .unwrap_or_default();
            actions.push(Action::Image(ImageAction::Open {
                bitmap: name,
                image: layer.image as usize,
            }));
        }
        ui.set_item_tooltip(
            "Make a new picture for this image from a prompt and references you pick",
        );
        d.end();
        ui.same_line();
        if ui.button(format!("{} Export...##tex-export", icon::SAVE)) {
            let name = app
                .textures
                .open
                .get(&tag)
                .map(|o| short(&o.name).to_owned())
                .unwrap_or_else(|| "bitmap".to_owned());
            if let Some(path) = export_dialog(dialogs, &name) {
                actions.push(Action::Bitmap(BitmapAction::Export {
                    tag,
                    layer,
                    mip: 0,
                    path,
                }));
            }
        }
        ui.text_disabled("Drop a PNG on the canvas to replace the image, or the selection.");
        let target = app.edit_target().unwrap_or_else(|| "scratch".to_owned());
        let d = ui.begin_disabled_with_cond(layer.face != 0 || layer.slice != 0);
        if ui.button(format!("{} Save to package##tex-save-pkg", icon::SAVE)) {
            actions.push(Action::Bitmap(BitmapAction::SaveToPackage {
                tag,
                image: layer.image as usize,
                package: None,
            }));
        }
        d.end();
        ui.set_item_tooltip(
            "Write this image as a PNG into the edit target, with a raw patch that puts it in the bitmap",
        );
        ui.same_line();
        ui.text_disabled(format!("into {target}"));
    }
    ui.separator();
    // The bitmap's document: its paint and shape steps beside the bitmap's
    // own writes, as Cmd+Z takes them (docs/apps/studio/studio-flow.md, "Shared
    // patterns").
    let (can_undo, can_redo) = app.doc_can(Doc::Tag(tag));
    let d = ui.begin_disabled_with_cond(!can_undo);
    if ui.button(format!("{} Undo##tex-undo", icon::UNDO)) {
        actions.push(Action::UndoDoc(Doc::Tag(tag)));
    }
    d.end();
    ui.same_line();
    let d = ui.begin_disabled_with_cond(!can_redo);
    if ui.button(format!("{} Redo##tex-redo", icon::REDO)) {
        actions.push(Action::RedoDoc(Doc::Tag(tag)));
    }
    d.end();
    ui.same_line();
    if ui.button("Revert this bitmap##tex-revert") {
        actions.push(Action::Bitmap(BitmapAction::Revert(tag)));
    }
}

/// Resize, Add image and the sequences of the bitmap on the canvas.
fn image_shape(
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
    let stored = info.source.as_ref().map(|s| {
        (
            [i32::from(s.dimensions[0]), i32::from(s.dimensions[1])],
            s.format,
        )
    });
    let Some((stored_size, stored_format)) = stored else {
        return;
    };
    let now = asked.map_or((stored_size, stored_format), |r| {
        ([r.width as i32, r.height as i32], r.format)
    });
    if st.resize.as_ref().is_none_or(|(k, ..)| *k != (tag, image)) {
        st.resize = Some(((tag, image), now.0, now.1));
    }
    let movable = open.parts.as_ref().err().cloned();
    let sequences = open.sequences();
    let images = open.images.len();
    let name = open.name.clone();

    ui.separator();
    let d = ui.begin_disabled_with_cond(!writable);
    let (_, size, format) = st.resize.as_mut().expect("just set");
    ui.set_next_item_width(90.0);
    ui.input_int("W##tex-resize-w", &mut size[0]);
    ui.same_line();
    ui.set_next_item_width(90.0);
    ui.input_int("H##tex-resize-h", &mut size[1]);
    ui.set_next_item_width(140.0);
    let preview = format!("{format:?}");
    ui.text("Format");
    ui.same_line();
    if let Some(_c) = theme::combo(ui, "##tex-resize-format", &&preview, 160.0) {
        for f in FORMATS {
            let label = format!("{f:?}");
            if ui.selectable_config(&label).selected(f == *format).build() {
                *format = f;
            }
        }
    }
    ui.same_line();
    if ui.button("Auto##tex-resize-auto") {
        let (w, h) = (size[0].clamp(1, 4096) as u32, size[1].clamp(1, 4096) as u32);
        if let Ok(f) = app.suggest_bitmap_format(tag, image, Some((w, h))) {
            *format = f;
        }
    }
    ui.set_item_tooltip(
        "Pick the format that suits this picture at this size",
    );
    ui.same_line();
    if ui.button("Resize##tex-resize") {
        let (w, h) = (size[0].clamp(1, 4096) as u32, size[1].clamp(1, 4096) as u32);
        actions.push(Action::Bitmap(BitmapAction::Reshape {
            tag,
            image,
            width: Some(w),
            height: Some(h),
            format: Some(*format),
        }));
    }
    ui.set_item_tooltip(
        "Save this image at a new size or format, as one undo step",
    );
    if let Some(r) = asked {
        ui.text_disabled(format!(
            "Saves as {} by {} {:?} (stored {} by {} {stored_format:?})",
            r.width, r.height, r.format, stored_size[0], stored_size[1]
        ));
    }
    // What the fields as typed would cost, beside what is stored.
    let typed = assets::write::Reshape {
        width: size[0].clamp(1, 4096) as u32,
        height: size[1].clamp(1, 4096) as u32,
        format: *format,
    };
    match app.bitmap_save_cost(tag, image, Some(typed)) {
        Ok(c) => ui.text_disabled(format!(
            "{}x{} {:?}: {} with {} mips (stored {})",
            typed.width,
            typed.height,
            typed.format,
            bytes_text(c.asked),
            c.mips,
            bytes_text(c.stored)
        )),
        Err(why) => ui.text_colored(theme::WARN, format!("{} {why}", icon::INFO)),
    }
    d.end();
    let d = ui.begin_disabled_with_cond(movable.is_some() || info_kind_is_not_2d(app, tag, image));
    if ui.button(format!("{} Add image##tex-add-image", icon::PLUS)) {
        actions.push(Action::Bitmap(BitmapAction::AddImage {
            tag,
            from: Some(image),
            width: None,
            height: None,
            format: None,
        }));
    }
    ui.set_item_tooltip(
        "Add a transparent image after the last, the size and format of this one",
    );
    ui.same_line();
    if ui.button(format!(
        "{} New image, generated...##tex-add-generate",
        icon::ZAP
    )) {
        actions.push(Action::Image(ImageAction::NewSlot {
            bitmap: name.clone(),
            like: image,
        }));
    }
    d.end();
    if let Some(why) = &movable {
        ui.text_disabled(format!("No image can be added: {why}"));
    }
    if let Some(_node) = theme::tree_node(ui, "##tex-sequences", &format!("Sequences ({})", sequences.len()), dear_imgui_rs::TreeNodeFlags::empty())
    {
        if sequences.is_empty() {
            ui.text_disabled("None: the bitmap's images are picked by index.");
        }
        for s in &sequences {
            sequence_rows(ui, app, st, tag, s, images, movable.is_some(), actions);
        }
        let d = ui.begin_disabled_with_cond(movable.is_some() || image >= images);
        if ui.button(format!(
            "{} Add a sequence for image {image}##tex-add-seq",
            icon::PLUS
        )) {
            actions.push(Action::Bitmap(BitmapAction::AddSequence {
                tag,
                first: image,
                count: 1,
                label: String::new(),
            }));
        }
        d.end();
    }
}

fn info_kind_is_not_2d(app: &App, tag: TagId, image: usize) -> bool {
    app.textures
        .open
        .get(&tag)
        .and_then(|o| o.images.get(image))
        .is_none_or(|i| i.kind != "D2")
}

/// A PNG to import.
pub fn import_dialog(dialogs: bool) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    rfd::FileDialog::new()
        .set_title("Import a PNG")
        .add_filter("PNG", &["png"])
        .pick_file()
}

/// Where to write a PNG.
pub fn export_dialog(dialogs: bool, name: &str) -> Option<PathBuf> {
    if !dialogs {
        return None;
    }
    rfd::FileDialog::new()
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
            .map(|o| short(&o.name))
            .unwrap_or("bitmap");
        if let Some(path) = export_dialog(dialogs, name) {
            actions.push(Action::Bitmap(BitmapAction::Export { tag, layer, mip: 0, path }));
        }
    }
}

/// One sequence: its label, first image and count, and its sprites, each
/// field committed (one undo step) when it is left.
#[allow(clippy::too_many_arguments)]
fn sequence_rows(
    ui: &Ui,
    app: &App,
    st: &mut TexturesUi,
    tag: TagId,
    s: &crate::app::textures::SequenceInfo,
    _images: usize,
    locked: bool,
    actions: &mut Vec<Action>,
) {
    let label = if s.label.is_empty() {
        "(no label)"
    } else {
        &s.label
    };
    let last = i32::from(s.first) + i32::from(s.count) - 1;
    let title = format!(
        "{}  {label}: images {} to {last}, {} sprites{}##tex-seq-{}",
        s.index,
        s.first,
        s.sprites,
        if s.added { " (added)" } else { "" },
        s.index,
    );
    let Some(_node) = theme::tree_node(ui, &title, &title, dear_imgui_rs::TreeNodeFlags::empty()) else {
        return;
    };
    let d = ui.begin_disabled_with_cond(locked);
    let key = (tag, s.index);
    if st.seq_edit.as_ref().is_none_or(|(k, ..)| *k != key) {
        st.seq_edit = Some((
            key,
            s.label.clone(),
            [i32::from(s.first), i32::from(s.count)],
        ));
    }
    let (_, text, range) = st.seq_edit.as_mut().expect("just set");
    let mut done = false;
    ui.set_next_item_width(160.0);
    ui.input_text(format!("Label##tex-seq-label-{}", s.index), text)
        .build();
    done |= ui.is_item_deactivated_after_edit();
    ui.set_next_item_width(70.0);
    ui.input_int(format!("First##tex-seq-first-{}", s.index), &mut range[0]);
    done |= ui.is_item_deactivated_after_edit();
    ui.same_line();
    ui.set_next_item_width(70.0);
    ui.input_int(format!("Count##tex-seq-count-{}", s.index), &mut range[1]);
    done |= ui.is_item_deactivated_after_edit();
    if done {
        let (_, text, range) = st.seq_edit.take().expect("set above");
        actions.push(Action::Bitmap(BitmapAction::SetSequence {
            tag,
            sequence: s.index,
            label: Some(text),
            first: usize::try_from(range[0]).ok(),
            count: u16::try_from(range[1]).ok(),
        }));
    }
    let open = &app.textures.open[&tag];
    let mut remove = None;
    for k in 0..s.sprites {
        let Some(v) = open.sprite(s.index, k) else {
            break;
        };
        let key = (tag, s.index, k);
        let mut f = match st.sprite_edit {
            Some((kk, f)) if kk == key => f,
            _ => SpriteFields {
                image: i32::from(v.image),
                bounds: [v.left, v.right, v.top, v.bottom],
                registration: v.registration,
            },
        };
        let (mut changed, mut done) = (false, false);
        ui.text(format!("Sprite {k}"));
        ui.same_line();
        ui.set_next_item_width(60.0);
        changed |= ui.input_int(format!("Image##tex-sp-image-{}-{k}", s.index), &mut f.image);
        done |= ui.is_item_deactivated_after_edit();
        for (n, name) in ["Left", "Right", "Top", "Bottom"].into_iter().enumerate() {
            ui.set_next_item_width(70.0);
            changed |= ui.input_float(
                format!("{name}##tex-sp-b{n}-{}-{k}", s.index),
                &mut f.bounds[n],
            );
            done |= ui.is_item_deactivated_after_edit();
            if n % 2 == 0 {
                ui.same_line();
            }
        }
        for (n, name) in ["Reg x", "Reg y"].into_iter().enumerate() {
            ui.set_next_item_width(70.0);
            changed |= ui.input_float(
                format!("{name}##tex-sp-r{n}-{}-{k}", s.index),
                &mut f.registration[n],
            );
            done |= ui.is_item_deactivated_after_edit();
            ui.same_line();
        }
        if controls::ghost(ui, &format!("{} Remove", icon::TRASH), &format!("tex-sp-rm-{}-{k}", s.index)) {
            remove = Some(k);
        }
        if done {
            st.sprite_edit = None;
            actions.push(Action::Bitmap(BitmapAction::SetSprite {
                tag,
                sequence: s.index,
                sprite: Some(k),
                image: usize::try_from(f.image).ok(),
                bounds: Some(f.bounds),
                registration: Some(f.registration),
            }));
        } else if changed {
            st.sprite_edit = Some((key, f));
        }
    }
    if let Some(sprite) = remove {
        st.sprite_edit = None;
        actions.push(Action::Bitmap(BitmapAction::RemoveSprite {
            tag,
            sequence: s.index,
            sprite,
        }));
    }
    if ui.button(format!(
        "{} Add a sprite##tex-sp-add-{}",
        icon::PLUS,
        s.index
    )) {
        actions.push(Action::Bitmap(BitmapAction::SetSprite {
            tag,
            sequence: s.index,
            sprite: None,
            image: None,
            bounds: None,
            registration: None,
        }));
    }
    ui.set_item_tooltip(
        "A copy of the last sprite, or the whole first image; bounds are fractions of the image",
    );
    d.end();
}

/// The Adjust section: an adjustment and its fields, shown on the canvas
/// as they move (Preview), made as one undo step by Apply over the
/// selection (the whole layer without one) on the ticked channels; then
/// invert, channel copy and the turns, each one step.
fn adjust_section(
    ui: &Ui,
    app: &mut App,
    st: &mut TexturesUi,
    tag: TagId,
    layer: LayerId,
    actions: &mut Vec<Action>,
) {
    let (rect, channels) = (app.textures.selection, app.textures.channels);
    if let Some(_c) = theme::combo(ui, "##tex-adjust-kind", st.adjust.label(), 200.0) {
        for k in AdjustKind::ALL {
            if ui
                .selectable_config(format!("{}##tex-adjust-{k:?}", k.label()))
                .selected(k == st.adjust)
                .build()
            {
                st.adjust = k;
            }
        }
    }
    match st.adjust {
        AdjustKind::Levels => {
            ui.slider_f32("Black##tex-black", &mut st.levels[0], 0.0, 0.99);
            ui.slider_f32("White##tex-white", &mut st.levels[1], 0.01, 1.0);
            ui.slider_f32("Gamma##tex-gamma", &mut st.levels[2], 0.1, 5.0);
            st.levels[1] = st.levels[1].max(st.levels[0] + 0.01);
        }
        AdjustKind::Hsv => {
            ui.slider_f32("Hue##tex-hue", &mut st.hsv[0], -180.0, 180.0);
            ui.slider_f32("Saturation##tex-sat", &mut st.hsv[1], 0.0, 2.0);
            ui.slider_f32("Value##tex-val", &mut st.hsv[2], 0.0, 2.0);
        }
        AdjustKind::BrightnessContrast => {
            ui.slider_f32("Brightness##tex-bright", &mut st.bc[0], -1.0, 1.0);
            ui.slider_f32("Contrast##tex-contrast", &mut st.bc[1], -1.0, 0.95);
        }
        AdjustKind::Tint => {
            ui.color_edit3("Tint##tex-tint", &mut st.tint);
            ui.slider_f32("Amount##tex-tint-amount", &mut st.tint_amount, 0.0, 1.0);
        }
        AdjustKind::Blur => {
            ui.slider_i32("Radius##tex-blur-radius", &mut st.radius, 1, 16);
            theme::checkbox(ui, "Wrap the edges (tiling)##tex-blur-wrap", &mut st.wrap_edges);
        }
        AdjustKind::Sharpen => {
            ui.slider_f32("Amount##tex-sharp-amount", &mut st.sharpen, 0.0, 5.0);
            ui.slider_i32("Radius##tex-sharp-radius", &mut st.radius, 1, 16);
            theme::checkbox(ui, "Wrap the edges (tiling)##tex-sharp-wrap", &mut st.wrap_edges);
        }
    }
    let op = BitmapOp::Adjust {
        layer,
        adjust: st.adjustment(),
        rect,
        channels,
    };
    let valid = st.adjustment().validate().is_ok();
    theme::checkbox(ui, "Preview##tex-adjust-live", &mut st.live);
    ui.set_item_tooltip("Show the adjustment on the canvas as the sliders move; the layer changes at Apply");
    // The canvas shows the adjustment while it is live; a change of the
    // fields sends a new preview, nothing else does.
    let want = (st.live && valid).then(|| (tag, op.clone()));
    if want != st.previewed {
        actions.push(Action::Bitmap(BitmapAction::Preview(want.clone())));
        st.previewed = want;
    }
    let d = ui.begin_disabled_with_cond(!valid);
    if ui.button(format!("Apply {}##tex-adjust-apply", st.adjust.label().to_lowercase())) {
        actions.push(Action::Bitmap(BitmapAction::Apply { tag, op }));
        st.reset_adjust();
        // Applying ends the preview; the fields start again from nothing.
        st.previewed = None;
    }
    d.end();
    ui.same_line();
    if ui.button("Reset##tex-adjust-reset") {
        st.reset_adjust();
        actions.push(Action::Bitmap(BitmapAction::Preview(None)));
    }
    ui.separator();
    let mut apply = |op: BitmapOp| {
        actions.push(Action::Bitmap(BitmapAction::Apply { tag, op }));
    };
    if ui.button("Invert##tex-invert") {
        apply(BitmapOp::Adjust {
            layer,
            adjust: Adjust::Invert,
            rect,
            channels,
        });
    }
    ui.separator();
    if let Some(_c) = theme::combo(ui, &"##tex-copy-from", &channel_label(st.copy_from), 110.0) {
        for ch in Channel::ALL {
            if ui
                .selectable_config(format!("{}##tex-copy-{}", channel_label(ch), ch.name()))
                .selected(ch == st.copy_from)
                .build()
            {
                st.copy_from = ch;
            }
        }
    }
    ui.same_line();
    if ui.button("Copy channel##tex-copy") {
        apply(BitmapOp::CopyChannel {
            layer,
            from: st.copy_from,
            to: channels,
            rect,
        });
    }
    ui.set_item_tooltip(
        "Write that channel into the channels ticked under Tool, over the selection or the layer",
    );
    for (i, (label, turn)) in TURNS.into_iter().enumerate() {
        if ui.button(format!("{label}##tex-turn-{i}")) {
            apply(BitmapOp::Turn { layer, turn, rect });
        }
        if i + 1 < TURNS.len() {
            ui.same_line();
        }
    }
    ui.text_disabled("A quarter turn needs a square: the image or the selection.");
}
