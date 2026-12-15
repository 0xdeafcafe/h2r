//! The HUD walk in Rust (docs/engine/native-render/ui/native-hud-overlay.md, "The walk
//! in Rust"): for each definition the HUD draw walks (the work of
//! `HUD_WALK`, `0x0013a532`, under `HUD_DEFINITIONS`) the widgets a
//! definition shows and their inputs are worked out from the
//! definition and the player's HUD record (`hud_kit_core::walk`), each
//! widget is laid out in Rust and the host draws it. The guest's walk
//! never runs.
//!
//! A bitmap widget is laid out as the guest's draw (`HUD_BITMAP_WIDGET`
//! would): its sprite, its anchor, its effects (`engine::hud_effects`),
//! its quads and the globals it writes. A text widget is laid out as
//! `HUD_TEXT_WIDGET` would: its string (the table's, or its number), its
//! rectangle from the measure, its glyphs through the host's fonts
//! ([`UiText`]) and each glyph quad's colour. A string a seam gives is one
//! line of ours: shaped in the measure's room, across and down, at the
//! rectangle's place.
//!
//! A screen-effect widget's call of `0x0002d140` (its effect, its bitmap
//! and its grid) is worked out in Rust ([`screen`]) and made by
//! `native_post::screen_effect` in the walk's order, on a frame Rust
//! fills ([`call_frame`]).
//!
//! A feature that changes what a widget shows answers at the override
//! seam ([`super::seam`]): the gate, the inputs, a text's string, a
//! bitmap's sprite, its basis' scale and its colour.
//!
//! What Rust does not lay out is a named panic: a definition or record
//! that does not read, an emblem whose player does not read, an anchor
//! past the centre, an effect input that is not read, vertices outside
//! the capture's check, a text with no host fonts, a host that does not
//! draw.

use std::collections::BTreeMap;
use std::sync::Mutex;

use engine::hud_effects;
use guest_layout::memory::GuestMemory;
use scene_extract::hud::{self, GuestBitmap, walk};
use scene_extract::ui::{Justify, UiText};
pub use walk::{GlyphQuad, ScreenDraw};
use walk::{Bitmap as _, Kind, Refusal};

use super::seam::{self, At};
use super::{HudVertices, charge, grenades, hud_inputs, zoom};

/// One quad of a widget Rust draws.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkQuad {
    /// The globals the guest writes before this quad, as (address, word):
    /// the host writes them before it reads the quad's material.
    pub writes: Vec<(u32, u32)>,
    pub image: u16,
    pub vertices: HudVertices,
}

/// A bitmap widget laid out in Rust.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkWidget {
    /// Original weapon definition when this slot borrows another HUD.
    pub weapon_source: Option<u32>,
    /// Optional view-relative pivot, independent of the layout corner.
    pub fit: Option<canvas_fit::Anchor>,
    /// The anchor and its point: what the group's fit is taken at.
    pub anchor: u32,
    pub point: [f32; 2],
    pub bitmap: u32,
    pub shader: u32,
    /// A seam's colour (ARGB) for the shader's combiner constants
    /// ([`seam::colour`]).
    pub colour: Option<u32>,
    /// A legacy meter's colour (an empty one's warning, a vitality meter's
    /// level), RGB only. Its alpha holds the fill threshold and must stay
    /// as the material evaluated it.
    pub meter_colour: Option<u32>,
    /// The warning of an empty meter's frame (`walk::frame_warning`), ARGB:
    /// the RGB its shader's colours move to, the alpha how far.
    pub warning: Option<u32>,
    pub quads: Vec<WalkQuad>,
}

/// A text widget laid out in Rust.
#[derive(Clone, Debug, PartialEq)]
pub struct WalkText {
    /// Optional view-relative pivot, independent of the layout corner.
    pub fit: Option<canvas_fit::Anchor>,
    /// The anchor and its point: what the group's fit is taken at.
    pub anchor: u32,
    pub point: [f32; 2],
    pub shader: u32,
    /// The engine font.
    pub font: u16,
    /// The glyph quads in the guest's order, in the window's pixels.
    pub quads: Vec<GlyphQuad>,
    /// The window's left and top in the frame: the quads' origin.
    pub origin: [f32; 2],
    /// The globals the guest's draw leaves for its shader: the host
    /// writes them before it reads the shader's material.
    pub writes: Vec<(u32, u32)>,
}

static COUNTS: Mutex<BTreeMap<&'static str, u64>> = Mutex::new(BTreeMap::new());

pub(super) fn count(what: &'static str) {
    *COUNTS.lock().unwrap_or_else(|e| e.into_inner()).entry(what).or_default() += 1;
}

/// `native_ui_overlay_hud_walk_<what>` for everything the walk counted.
pub fn counters() -> Vec<(String, u64)> {
    let counts = COUNTS.lock().unwrap_or_else(|e| e.into_inner());
    counts.iter().map(|(what, &n)| (format!("native_ui_overlay_hud_walk_{what}"), n)).collect()
}


/// One walk of a definition (`HUD_WALK`): the widgets it shows, in the
/// guest's order, with the context the seam's questions are asked in.
#[derive(Clone, Debug)]
pub struct Walk {
    weapon_source: Option<u32>,
    pub definition: u32,
    pub player: u32,
    pub record: u32,
    /// The widgets shown: kind, address and inputs.
    pub shown: Vec<(Kind, u32, [f32; 4])>,
    /// The walk's weapon record and its state word D.
    weapon: Option<u32>,
    word_d: u16,
}

impl Walk {
    /// The seam's view of `widget` in this walk.
    pub fn at(&self, widget: u32) -> At {
        At { widget, player: self.player, weapon: self.weapon, word_d: self.word_d }
    }
}

/// `HUD_WALK`'s entry: the widgets definition `definition` shows for
/// `player` with HUD record `record` and `slot` (`hud_kit_core::walk`),
/// the seam's gate and inputs in place of the walk's own where a feature
/// answers. A definition or record that does not read panics.
pub fn enter(
    mem: &dyn GuestMemory,
    definition: u32,
    player: u32,
    record_at: u32,
    slot: u32,
    weapon_hud: Option<super::definitions::WeaponHud>,
) -> Walk {
    let definition = weapon_hud.map_or(definition, |hud| hud.definition);
    grenades::ensure_registered();
    charge::ensure_registered();
    zoom::ensure_registered();
    // The player's state is the sim's (`crate::sim_view`).
    let read = || {
        crate::sim_view::with_sim_owned(mem, |mem| {
            let blocks = hud::blocks(mem, definition)?;
            let mut record = hud::record(mem, record_at)?;
            let session = hud::session(mem, player)?;
            let words = match weapon_hud {
                Some(hud) => hud.prepare(&mut record, slot, &session)?,
                None => walk::state_words(&record, slot, &session)?,
            };
            Some((blocks, record, session, words))
        })
    };
    let Some((blocks, record, session, words)) = read() else {
        unimplemented!("hud walk: definition {definition:#x} for record {record_at:#x} slot {slot} did not read");
    };
    let weapon = words.weapon.map(|offset| record_at.wrapping_add(offset as u32));
    let mut shown = Vec::new();
    for kind in [Kind::Screen, Kind::Bitmap, Kind::Text] {
        let block = match kind {
            Kind::Screen => &blocks.screens.1,
            Kind::Bitmap => &blocks.bitmaps.1,
            Kind::Text => &blocks.texts.1,
        };
        for (index, w) in block.chunks_exact(kind.size()).enumerate() {
            let address = blocks.address(kind, index);
            let at = At { widget: address, player, weapon, word_d: words.d };
            // The seam's gate and inputs are the bitmap and text calls' (`0x0013a602`, `0x0013a659`).
            let seamed = kind != Kind::Screen;
            let gate = seamed.then(|| seam::gate(mem, &at)).flatten();
            if !gate.unwrap_or_else(|| walk::gate(&w[8..0x1c], &words, &record)) {
                continue;
            }
            let inputs = seamed.then(|| seam::inputs(mem, &at)).flatten();
            let mut inputs = inputs.unwrap_or_else(|| walk::inputs(&w[4..8], &record, words.weapon, &session));
            // Inputs Studio holds (`hud.inputs.set`) replace what the byte reads; the sim never sees them.
            if seamed {
                crate::hud_held::apply(&w[4..8], &mut inputs);
            }
            // A converted reticle and its on-target copy take turns on the
            // autoaimed input (`walk::target_shown`).
            if kind == Kind::Bitmap && !walk::target_shown(w, &inputs) {
                continue;
            }
            shown.push((kind, address, inputs));
        }
    }
    Walk { definition, player, record: record_at, shown, weapon, word_d: words.d, weapon_source: weapon_hud.map(|hud| hud.source) }
}

/// A bitmap widget of a walk laid out as at its draw. `None`: it draws
/// nothing (no bitmap, shader or image). Anything else Rust does not lay
/// out is a gap, logged once and drawn as nothing.
pub fn bitmap(mem: &dyn GuestMemory, fp: Fp, walk: &Walk, widget: u32, inputs: &[f32; 4]) -> Option<(WalkWidget, Vec<(u32, u32)>)> {
    let laid = crate::sim_view::with_sim_owned(mem, |mem| lay_out(mem, fp, walk.player, walk.record, widget, inputs, &walk.at(widget)));
    match laid {
        Ok(Some((mut widget, writes))) => {
            widget.weapon_source = walk.weapon_source;
            Some((widget, writes))
        }
        Ok(None) => {
            count("empty");
            None
        }
        Err(why) => {
            crate::gap::once(format_args!("hud walk: bitmap widget is not laid out ({why})"));
            None
        }
    }
}

/// A text widget of a walk, as [`bitmap`]. `fonts` lays the string out;
/// without them the walk panics.
pub fn text(mem: &dyn GuestMemory, fp: Fp, fonts: Option<&dyn UiText>, walk: &Walk, widget: u32, inputs: &[f32; 4]) -> Option<WalkText> {
    let Some(fonts) = fonts else {
        crate::gap::once("hud walk: a text widget has no host fonts");
        return None;
    };
    // Only a converted definition's text takes its widget's scale
    // ([`lay_out_text`]): a Halo 2 tag's is a field its draw never read.
    let converted = sim_tags::formats::of(walk.definition) != sim_tags::formats::TagFormat::Halo2;
    let laid = crate::sim_view::with_sim_owned(mem, |mem| lay_out_text(mem, fp, fonts, walk.record, widget, inputs, &walk.at(widget), converted));
    match laid {
        Ok(Some(laid)) => Some(laid),
        Ok(None) => {
            count("text_empty");
            None
        }
        Err(why) => {
            crate::gap::once(format_args!("hud walk: text widget is not laid out ({why})"));
            None
        }
    }
}

/// The centre anchor's y ([`hud::aim`]): retail stands the crosshair where
/// its aim point projects, a little under the frame's centre. In the headset
/// the crosshair is moved to the shot's world point from the frame's centre
/// (`immersive::HudPlacement::reticle_shift`), so there the anchor keeps the
/// centre; retail's drop would stand it under the point the shot meets.
fn anchor_aim(mem: &dyn GuestMemory) -> Option<Option<f32>> {
    if native_render::immersive::hud_placement().is_some() || native_render::immersive::present() {
        return Some(None);
    }
    hud::aim(mem)
}

/// The screen-effect widget at `widget` worked out in Rust with `inputs`.
/// `Ok(None)`: its mode has no effect, and nothing is called.
fn lay_out_screen(mem: &dyn GuestMemory, player: u32, widget: u32, inputs: &[f32; 4]) -> Result<Option<ScreenDraw>, &'static str> {
    let w = mem.bytes(widget, walk::SCREEN_SIZE).map_err(|_| "read")?;
    let screen = hud::screen(mem).ok_or("read")?;
    let aim = anchor_aim(mem).ok_or("read")?;
    let tag = u32::from_le_bytes([w[0x24], w[0x25], w[0x26], w[0x27]]);
    let bitmap = match tag {
        u32::MAX => None,
        tag => Some(GuestBitmap { mem, data: hud::tag_data(mem, tag).ok_or("read")? }),
    };
    let user_state = hud::user_state(mem, player).ok_or("read")?;
    walk::screen_widget(&w, inputs, &screen, aim, bitmap.as_ref().map(|b| b as &dyn walk::Bitmap), user_state).map_err(Refusal::cause)
}

/// A screen-effect widget of a walk, as [`bitmap`]: its call worked out.
/// `None`: its mode has no effect, and nothing is called. Anything Rust
/// does not work out panics.
pub fn screen(mem: &dyn GuestMemory, walk: &Walk, widget: u32, inputs: &[f32; 4]) -> Option<ScreenDraw> {
    match crate::sim_view::with_sim_owned(mem, |mem| lay_out_screen(mem, walk.player, widget, inputs)) {
        Ok(draw) => draw,
        Err(why) => {
            crate::gap::once(format_args!("hud walk: screen-effect widget is not worked out ({why})"));
            None
        }
    }
}


/// Bytes [`call_frame`] writes from its top.
pub const SCREEN_FRAME: u32 = 0xd0;

/// The call's grid is 3 by 3 (`0x0022bbb2`, `0x0022bbb5`).
pub const SCREEN_GRID: [u32; 2] = [3, 3];

/// The globals the widget writes before its call (`0x0022bb20`,
/// `0x0022bb9f`, `0x0022bba4`).
pub fn screen_globals(draw: &ScreenDraw) -> Vec<(u32, u32)> {
    let mut writes = vec![(walk::global::BITMAP, draw.bitmap), (walk::global::IMAGE, draw.image as u32)];
    writes.extend(draw.values.iter().enumerate().map(|(i, v)| (walk::global::INPUTS + 4 * i as u32, v.to_bits())));
    writes
}

/// A screen-effect call's frame, written at `top` (free stack): the four
/// values, the grid and the call's words (return, values, 3, 3, grid; the
/// return word unused), then the globals ([`screen_globals`]). `top` is
/// the stack pointer to call `native_post::screen_effect` with. `None`:
/// guest memory refused.
pub fn call_frame(mem: &mut dyn GuestMemory, top: u32, draw: &ScreenDraw) -> Option<u32> {
    let values = top.checked_add(0x20)?;
    let grid = top.checked_add(0x40)?;
    let mut put = |at: u32, word: u32| mem.write(at, &word.to_le_bytes()).ok();
    for (i, v) in draw.values.iter().enumerate() {
        put(values + 4 * i as u32, v.to_bits())?;
    }
    for (i, v) in draw.grid.iter().flatten().enumerate() {
        put(grid + 4 * i as u32, v.to_bits())?;
    }
    for (at, word) in screen_globals(draw) {
        put(at, word)?;
    }
    for (i, word) in [0, values, SCREEN_GRID[0], SCREEN_GRID[1], grid].into_iter().enumerate() {
        put(top + 4 * i as u32, word)?;
    }
    count("screen_called");
    Some(top)
}

/// Rust drew every widget of a walk.
pub fn looped() {
    count("loop_owned");
}

/// The floating-point state the guest's draw runs under.
#[derive(Clone, Copy, Debug)]
pub struct Fp {
    pub mxcsr: u32,
    pub control: u16,
}

/// The HUD's function input `name` while a widget with `inputs` draws:
/// the widget's inputs are the shader inputs by then; the rest are the
/// callback's (`hud_inputs`).
fn input(mem: &dyn GuestMemory, inputs: &[f32; 4], name: u32) -> Option<f32> {
    match name {
        0x0a00_05cf..=0x0a00_05d2 => Some(inputs[(name - 0x0a00_05cf) as usize]),
        _ => hud_inputs::function_input(mem, name),
    }
}

/// A widget's effects (`engine::hud_effects`) on `basis`.
fn effects(mem: &dyn GuestMemory, fp: Fp, block: (u32, u32), inputs: &[f32; 4], basis: &mut walk::Basis) -> Result<(), Refusal> {
    let mut b = hud_effects::Basis {
        origin: basis.origin.map(f32::to_bits),
        x: basis.x.map(f32::to_bits),
        y: basis.y.map(f32::to_bits),
    };
    match hud_effects::apply(mem, fp.mxcsr, fp.control, block, &|name| input(mem, inputs, name), &mut b) {
        Ok(true) => {
            *basis = walk::Basis {
                origin: b.origin.map(f32::from_bits),
                x: b.x.map(f32::from_bits),
                y: b.y.map(f32::from_bits),
            };
            Ok(())
        }
        Ok(false) => Err(Refusal::Effect),
        Err(_) => Err(Refusal::Read),
    }
}

/// A value the quad's vertex check passes (`super::vertices`).
fn plain(v: f32) -> bool {
    v == 0.0 || v.is_normal()
}

/// The bitmap widget at `widget` laid out in Rust with `inputs`: the
/// widget for the host and the globals written after its last quad.
/// `Ok(None)`: it draws nothing. `Err`: why Rust does not lay it out.
fn lay_out(
    mem: &dyn GuestMemory,
    fp: Fp,
    player: u32,
    record: u32,
    widget: u32,
    inputs: &[f32; 4],
    at: &At,
) -> Result<Option<(WalkWidget, Vec<(u32, u32)>)>, &'static str> {
    let w = mem.bytes(widget, walk::BITMAP_SIZE).map_err(|_| "read")?;
    let tag = u32::from_le_bytes([w[0x24], w[0x25], w[0x26], w[0x27]]);
    if tag == u32::MAX {
        return Ok(None);
    }
    let record = hud::record(mem, record).ok_or("read")?;
    let screen = hud::screen(mem).ok_or("read")?;
    let aim = anchor_aim(mem).ok_or("read")?;
    // A feature's sprite replaces the bitmap's own pick (`seam::sprite`).
    // An emblem type's player and its emblem (`0x001392c5`).
    let emblem = match walk::emblem_player(&w, &record) {
        Some(datum) => hud::emblem(mem, datum).ok_or("read")?,
        None => None,
    };
    let art = walk::Art { sprite: seam::sprite(mem, at), emblem, ..hud::art(mem, player).ok_or("read")? };
    let bitmap = GuestBitmap { mem, data: hud::tag_data(mem, tag).ok_or("read")? };
    // A feature's scale is on the basis before the widget's own effects.
    let scale = seam::scale(mem, at);
    let effects = |block: (u32, u32), inputs: &[f32; 4], basis: &mut walk::Basis| {
        if let Some([x, y]) = scale {
            basis.x[0] *= x;
            basis.y[1] *= y;
        }
        effects(mem, fp, block, inputs, basis)
    };
    let draw = walk::bitmap_widget(&w, inputs, &record, &screen, aim, &bitmap, &art, &effects).map_err(Refusal::cause)?;
    let Some(draw) = draw else { return Ok(None) };
    // No residency check (`0x0003bcb0`'s, which the guest answers from its
    // texture cache): the overlay decodes the image from the map's tag, so a
    // bitmap the guest has not fetched (a weapon's icon, ammo, grenades and
    // reticle, which only the held weapon's HUD uses) is drawn as the first.
    let image = bitmap.image(draw.sprite.image).ok_or("read")?;
    let index = u16::try_from(draw.sprite.image).map_err(|_| "read")?;
    let mut quads = Vec::with_capacity(draw.quads.len());
    for quad in draw.quads {
        let v = walk::overlay_vertices(&quad.corners, &quad.bounds, &image);
        if !v.iter().flatten().all(|&f| plain(f)) {
            return Err("vertices");
        }
        let vertices = v.map(|v| [(9, [1.0; 4]), (3, [v[4], v[5], 0.0, 1.0]), (0, [v[0], v[1], v[2], v[3]])]);
        quads.push(WalkQuad { writes: quad.writes, image: index, vertices });
    }
    let widget = WalkWidget {
        weapon_source: None,
        fit: widget_fit(draw.anchor, u16::from_le_bytes([w[0x1e], w[0x1f]])),
        anchor: u32::from(draw.anchor), point: draw.point, bitmap: draw.bitmap, shader: draw.shader,
        // On a target a converted reticle is red, over any seam colour.
        colour: walk::target_colour(&w, inputs).or_else(|| seam::colour(mem, at)),
        // An empty shield meter's flash, or the health meter's colour for its level.
        meter_colour: walk::depletion_colour(&w, inputs).or_else(|| walk::vitality_colour(&w, inputs, art.user_state)),
        warning: walk::frame_warning(&w, inputs),
        quads,
    };
    Ok(Some((widget, draw.writes)))
}

/// Only recognise the extension on its matching layout corner. In
/// particular, a projected reticle always keeps its tracking point.
fn widget_fit(anchor: u16, flags: u16) -> Option<canvas_fit::Anchor> {
    use tags::hud_fit;
    match (anchor, flags & hud_fit::MASK) {
        (1, hud_fit::TOP) => Some(canvas_fit::Anchor::Top),
        (1, hud_fit::CENTRE) => Some(canvas_fit::Anchor::Centre),
        (2, hud_fit::BOTTOM) => Some(canvas_fit::Anchor::Bottom),
        _ => None,
    }
}

/// The measure's rectangle (`0x0022abc9`): 0, 0 to 1000, 1000.
const MEASURE: [f32; 4] = [0.0, 0.0, 1000.0, 1000.0];

/// The text widget at `widget` laid out in Rust with `inputs`.
/// `Ok(None)`: it draws nothing. `Err`: why Rust does not lay it out.
///
/// A `converted` definition's (one whose tag is not in Halo 2's format)
/// text takes its widget's scale (`walk::TextPlace::scale`): its measure,
/// its rectangle and every glyph's place and size are the font's at that
/// scale, about the rectangle's top left. Without a scale the layout is
/// the guest's.
#[allow(clippy::too_many_arguments)]
fn lay_out_text(mem: &dyn GuestMemory, fp: Fp, fonts: &dyn UiText, record: u32, widget: u32, inputs: &[f32; 4], at: &At, converted: bool) -> Result<Option<WalkText>, &'static str> {
    let w = mem.bytes(widget, walk::TEXT_SIZE).map_err(|_| "read")?;
    let screen = hud::screen(mem).ok_or("read")?;
    let aim = anchor_aim(mem).ok_or("read")?;
    let run = |block: (u32, u32), inputs: &[f32; 4], basis: &mut walk::Basis| effects(mem, fp, block, inputs, basis);
    let Some(place) = walk::text_widget(&w, inputs, &screen, aim, &run).map_err(Refusal::cause)? else { return Ok(None) };
    // A feature's string and font replace the table's (`seam::string`).
    let given = seam::string(mem, at, inputs);
    let ours = given.is_some();
    let font = given.as_ref().map(|t| t.font).or(place.font).and_then(|f| u16::try_from(f).ok()).ok_or("font")?;
    let units: Vec<u16> = if let Some(text) = given {
        text.units
    } else if place.flags & walk::TEXT_NUMBER != 0 {
        // `0x0022a8b5`: the callback's value, through `_ftol`.
        let value = input(mem, inputs, place.string).ok_or("number")?;
        if !(value.abs() < 2_147_483_648.0) {
            return Err("number");
        }
        walk::number_text(place.flags, value as i32).encode_utf16().collect()
    } else if place.flags & walk::TEXT_NAME != 0 {
        // `0x0022a931`: the record's player's name, or nothing.
        hud::player_name(mem, record).ok_or("name")?
    } else {
        // A source this does not read panics by name, with the widget's.
        match super::hud_overlay::localized(mem, place.string) {
            Ok(text) => text.encode_utf16().collect(),
            Err(why) => {
                crate::gap::once(format_args!("hud walk: a text widget's string id {:#x} does not read ({why})", place.string));
                return Ok(None);
            }
        }
    };
    // A button glyph is laid out as a character: the guest's glyph quads
    // are what proves it.
    let shape = |rect: [f32; 4]| fonts.shape_buttons(font, &units, rect, Justify::Left).ok_or("shape");
    let measured: Vec<[f32; 4]> = shape(MEASURE)?.iter().map(|g| g.rect).collect();
    let Some(bounds) = walk::text_bounds(&measured) else { return Ok(None) };
    // A converted text's scale sizes the measure about its origin, so the
    // rectangle's justification and height are the scaled text's.
    let scale = place.scale.filter(|_| converted).unwrap_or(1.0);
    let sized = if scale == 1.0 { bounds } else { bounds.map(|v| (f32::from(v) * scale).round() as i16) };
    let [top, left, bottom, right] = walk::text_rect(place.justification, place.basis.origin, &screen.window, &sized).map(f32::from);
    // A feature's string is one line of its own. Its rectangle is as wide
    // as its own measure, and the line measure ends a line at its last
    // space when the pen's travel through the last glyph reaches the
    // rectangle's right edge: the last word goes to a row the rectangle's
    // height does not draw. Such a string is shaped in the measure's room
    // at the rectangle's place: the same glyphs, on one line.
    //
    // Its rectangle is as high as its own measure too, and the line draw
    // skips a row whose baseline the rectangle's bottom is not below
    // (`0x0013f331`). A letter's glyph is a cell of the whole line, past
    // the baseline, so a string with one is drawn. A picture a kit adds to
    // the font (`font::skulls`, `font::ring`) hangs from the line's top
    // and can end above the baseline: a gauge's one picture measured a
    // rectangle that drew nothing. The measure's room is the string's
    // down as well as across.
    //
    // A scaled text is shaped at the font's own size in the measure's
    // extent at the rectangle's top left, the same lines as unscaled, and
    // each glyph is then scaled about that corner: its advance and its size.
    let (room, floor) = if ours {
        (left + MEASURE[2], top + MEASURE[3])
    } else if scale == 1.0 {
        (right, bottom)
    } else {
        (left + (f32::from(bounds[3]) - f32::from(bounds[1])), top + (f32::from(bounds[2]) - f32::from(bounds[0])))
    };
    let at_scale = |r: [f32; 4]| {
        if scale == 1.0 {
            r
        } else {
            [left + (r[0] - left) * scale, top + (r[1] - top) * scale, left + (r[2] - left) * scale, top + (r[3] - top) * scale]
        }
    };
    let glyphs: Vec<(u32, [f32; 4])> = shape([left, top, room, floor])?
        .iter()
        .map(|g| (g.index, at_scale(g.rect)))
        .collect();
    let (main, shadow) = hud::text_colours(mem).ok_or("read")?;
    let (main, shadow) = walk::text_colours(&main, shadow.as_ref()).ok_or("colour")?;
    // `0x0013f9c2`: a coloured button's glyph is white, not the string's colour.
    let white: Vec<u32> = units.iter().filter(|&&u| walk::untinted(u)).map(|&u| fonts.glyph(font, u).ok_or("shape")).collect::<Result<_, _>>()?;
    let writes = walk::text_globals(inputs, hud::text_tint(mem).ok_or("read")?);
    Ok(Some(WalkText {
        fit: widget_fit(place.anchor, place.flags),
        anchor: u32::from(place.anchor),
        point: place.point,
        shader: place.shader,
        font,
        quads: walk::text_quads(&glyphs, &white, main, shadow),
        origin: [f32::from(screen.window[1]), f32::from(screen.window[0])],
        writes,
    }))
}

/// Rust drew the text widget (`drawn`), or the host did not take it.
pub fn owned_text(drawn: bool) {
    count(if drawn { "text_drawn" } else { "text_host" });
}

/// Rust drew the widget (`drawn`), or the host did not take it.
pub fn owned(drawn: bool) {
    count(if drawn { "drawn" } else { "host" });
}


#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn held_widgets_keep_their_view_pivot_separate_from_the_aim_point() {
        use canvas_fit::Anchor;
        use tags::hud_fit;
        assert_eq!(widget_fit(1, hud_fit::TOP | 3), Some(Anchor::Top));
        assert_eq!(widget_fit(1, hud_fit::CENTRE | walk::TEXT_NUMBER), Some(Anchor::Centre));
        assert_eq!(widget_fit(2, hud_fit::BOTTOM), Some(Anchor::Bottom));
        assert_eq!(widget_fit(1, 0x1f), None);
        assert_eq!(widget_fit(4, hud_fit::TOP), None);
        assert_eq!(widget_fit(0, 0xffff), None);
    }

    /// Every glyph 8 by 10, 2 under the rectangle's top, 10 apart; its
    /// index is its character.
    struct Cells;

    impl UiText for Cells {
        fn shape(&self, _: u16, text: &[u16], rect: [f32; 4], _: Justify) -> Option<Vec<frame_scene::OverlayGlyph>> {
            let glyph = |(i, &unit): (usize, &u16)| {
                let x = rect[0] + 10.0 * i as f32;
                frame_scene::OverlayGlyph { index: u32::from(unit), rect: [x, rect[1] + 2.0, x + 8.0, rect[1] + 12.0] }
            };
            Some(text.iter().enumerate().map(glyph).collect())
        }
    }

    const TEXT: u32 = 0x3000;

    /// A two-digit number widget of `hud_input1`, ending 12 left of and 6
    /// under the frame's bottom right corner, in a full-screen view.
    fn number_widget() -> FakeGuest {
        let mut m = FakeGuest::new();
        let mut w = [0u8; walk::TEXT_SIZE];
        w[0x1c] = 3;
        w[0x1e] = (walk::TEXT_NUMBER | walk::TEXT_TWO_DIGITS) as u8;
        w[0x24..0x28].copy_from_slice(&0xe200_0009u32.to_le_bytes());
        w[0x28..0x2c].copy_from_slice(&0x0a00_05cfu32.to_le_bytes());
        w[0x2c] = 2;
        w[0x30] = 1;
        w[0x40..0x42].copy_from_slice(&(-12i16).to_le_bytes());
        w[0x42..0x44].copy_from_slice(&6i16.to_le_bytes());
        m.put(TEXT, &w);
        for (i, v) in [0u16, 0, 480, 640, 36, 48, 444, 592].into_iter().enumerate() {
            m.put_u16(hud::WINDOW + 2 * i as u32, v);
        }
        // No game engine, no quarter rule, no view user.
        m.put_u32(0x004e_6948, 0).put_u8(0x0048_5ac2, 0).put_u32(0x004b_9ed8, u32::MAX);
        // The string's colour, its shadow's and the HUD's tint.
        m.put_u32(0x0046_86cc, 0x6000).put_u32(0x0046_86d4, 0x6100).put_u32(0x0051_0c94, 0x7000).put_u32(0x70a4, 0x00ff_ffff);
        for i in 0..4 {
            m.put_f32(0x6000 + 4 * i, 1.0).put_f32(0x6100 + 4 * i, if i == 0 { 1.0 } else { 0.0 });
        }
        m
    }

    const FP: Fp = Fp { mxcsr: 0x1f80, control: 0x027f };
    /// The player's HUD record: not mapped until a test maps it.
    const RECORD: u32 = 0x000a_0000;

    #[test]
    fn a_number_widget_is_laid_out_ending_at_its_point_with_each_glyphs_shadow_first() {
        let m = number_widget();
        let t = lay_out_text(&m, FP, &Cells, RECORD, TEXT, &[7.9, 0.0, 0.0, 0.0], &at(TEXT), false).unwrap().unwrap();
        assert_eq!((t.anchor, t.point, t.shader, t.font), (3, [592.0, 444.0], 0xe200_0009, 8));
        // "07": 19 wide by the measure, so it starts at 580 - 19.
        let quad = |index: char, x: f32, y: f32, colour: u32| GlyphQuad { index: index as u32, rect: [x, y, x + 8.0, y + 10.0], colour };
        assert_eq!(
            t.quads,
            vec![
                quad('0', 562.0, 453.0, 0xff00_0000),
                quad('0', 561.0, 452.0, 0xffff_ffff),
                quad('7', 572.0, 453.0, 0xff00_0000),
                quad('7', 571.0, 452.0, 0xffff_ffff),
            ]
        );
        assert_eq!((t.origin, t.writes.len()), ([0.0, 0.0], 7));
        assert_eq!(t.writes[0], (walk::global::INPUTS, 7.9f32.to_bits()));
        assert_eq!(t.writes[4], (walk::TEXT_COLOUR, 1.0f32.to_bits()));
    }

    /// A converted definition's text at its widget's scale 0.59: the
    /// glyphs 0.59 of the font's 10 apart and 0.59 of its 10 rows tall,
    /// the string still ending at its point.
    #[test]
    fn a_converted_texts_scale_sizes_its_glyphs_and_their_advance() {
        let mut m = number_widget();
        m.put_f32(TEXT + 0x34, 0.59);
        let t = lay_out_text(&m, FP, &Cells, RECORD, TEXT, &[7.9, 0.0, 0.0, 0.0], &at(TEXT), true).unwrap().unwrap();
        let glyphs: Vec<[f32; 4]> = t.quads.iter().filter(|q| q.colour == 0xffff_ffff).map(|q| q.rect).collect();
        let [a, b] = glyphs[..] else { panic!("{:?}", t.quads) };
        let near = |x: f32, y: f32| (x - y).abs() < 1e-3;
        assert!(near(b[0] - a[0], 5.9), "advance {}", b[0] - a[0]);
        assert!(near(a[3] - a[1], 5.9) && near(a[2] - a[0], 8.0 * 0.59), "size {a:?}");
        // "07" measures 19 by 11; at 0.59 its 11 by 7 rectangle ends at 580
        // and its top is the point's y, the font's 2 rows of lead scaled.
        assert!(near(a[0], 569.0) && near(a[1], 450.0 + 2.0 * 0.59), "{a:?}");
        // The shadow keeps its one pixel.
        assert_eq!(t.quads[0].rect, a.map(|v| v + 1.0));
    }

    /// No scale, or a Halo 2 definition's widget whatever its unread
    /// scale field holds: the layout is the guest's, unchanged.
    #[test]
    fn a_text_without_a_scale_or_in_a_halo_2_definition_lays_out_as_before() {
        let plain = lay_out_text(&number_widget(), FP, &Cells, RECORD, TEXT, &[7.9, 0.0, 0.0, 0.0], &at(TEXT), false).unwrap().unwrap();
        let converted = lay_out_text(&number_widget(), FP, &Cells, RECORD, TEXT, &[7.9, 0.0, 0.0, 0.0], &at(TEXT), true).unwrap().unwrap();
        assert_eq!(converted, plain, "a converted text with no scale");
        let mut m = number_widget();
        m.put_f32(TEXT + 0x34, 0.59);
        let retail = lay_out_text(&m, FP, &Cells, RECORD, TEXT, &[7.9, 0.0, 0.0, 0.0], &at(TEXT), false).unwrap().unwrap();
        assert_eq!(retail, plain, "a Halo 2 definition's scale field is not read");
    }

    #[test]
    fn a_name_that_is_not_read_and_a_number_past_an_int_are_refused() {
        let mut m = number_widget();
        assert_eq!(lay_out_text(&m, FP, &Cells, RECORD, TEXT, &[f32::INFINITY, 0.0, 0.0, 0.0], &at(TEXT), false), Err("number"));
        m.put_u8(TEXT + 0x1e, walk::TEXT_NAME as u8);
        assert_eq!(lay_out_text(&m, FP, &Cells, RECORD, TEXT, &[1.0; 4], &at(TEXT), false), Err("name"));
        // A colour the font renderer does not take.
        let mut m = number_widget();
        m.put_f32(0x6000, 1.5);
        assert_eq!(lay_out_text(&m, FP, &Cells, RECORD, TEXT, &[1.0; 4], &at(TEXT), false), Err("colour"));
    }

    #[test]
    fn a_name_widget_draws_the_name_of_the_records_player() {
        let mut m = number_widget();
        m.put_u8(TEXT + 0x1e, walk::TEXT_NAME as u8);
        // The record names player 0x7001_0000, whose name is "Al".
        m.map(RECORD, walk::RECORD_SIZE as u32);
        m.put_u8(RECORD + 0x224, 1).put_u32(RECORD + 0x228, 0x7001_0000);
        m.put_u32(0x004e_8c24, 0x8000).put_u32(0x8000 + 0x24, 0x21c).put_u32(0x8000 + 0x38, 1).put_u32(0x8000 + 0x44, 0x9000);
        m.map(0x9000, 0x21c);
        m.put_u16(0x9000, 0x7001).put_u16(0x9000 + 0x44, u16::from(b'A')).put_u16(0x9000 + 0x46, u16::from(b'l'));
        let t = lay_out_text(&m, FP, &Cells, RECORD, TEXT, &[1.0; 4], &at(TEXT), false).unwrap().unwrap();
        // Each glyph's shadow, then the glyph.
        assert_eq!(t.quads.iter().map(|q| q.index).collect::<Vec<u32>>(), b"AAll".map(u32::from));
        // No player named: the empty string, which draws nothing.
        m.put_u8(RECORD + 0x224, 0);
        assert_eq!(lay_out_text(&m, FP, &Cells, RECORD, TEXT, &[1.0; 4], &at(TEXT), false), Ok(None));
    }


    fn at(widget: u32) -> At {
        At { widget, player: 0, weapon: None, word_d: 0 }
    }

    /// A seam that gives the text widget at `SEAMED` its own string and font.
    struct Says;

    const SEAMED: u32 = 0x3100;

    impl seam::Seam for Says {
        fn string(&self, _: &dyn GuestMemory, at: &At, inputs: &[f32; 4]) -> Result<Option<seam::Text>, guest_layout::memory::MemFault> {
            Ok((at.widget == SEAMED).then(|| seam::Text { units: vec![u16::from(b'Z'), inputs[0] as u16], font: 6 }))
        }
    }

    #[test]
    fn a_seams_string_and_font_replace_the_widgets_own() {
        let mut m = number_widget();
        let w = m.bytes(TEXT, walk::TEXT_SIZE).unwrap().to_vec();
        m.put(SEAMED, &w);
        seam::register(9, "walk-test-says", std::sync::Arc::new(Says));
        let t = lay_out_text(&m, FP, &Cells, RECORD, SEAMED, &[65.0, 0.0, 0.0, 0.0], &at(SEAMED), false).unwrap().unwrap();
        // The seam's font, and "Z" then "A" (65), each glyph's shadow first.
        assert_eq!(t.font, 6);
        assert_eq!(t.quads.iter().map(|q| q.index).collect::<Vec<u32>>(), [90, 90, 65, 65]);
        // The widget at `TEXT` is still the walk's own.
        let own = lay_out_text(&m, FP, &Cells, RECORD, TEXT, &[7.9, 0.0, 0.0, 0.0], &at(TEXT), false).unwrap().unwrap();
        assert_eq!(own.font, 8);
    }

    /// As the game's line measure is over a font of one advance (the
    /// measure of `ui_kit::preview::text_layout`: a glyph joins its line
    /// while the rectangle's right edge is past the pen and its advance,
    /// and the first that does not ends the line at the space before its
    /// word): each glyph 8 by 10, 10 apart, a space nothing. What does not
    /// fit moves to a row under the rectangle's, which is not drawn.
    struct Lines;

    impl UiText for Lines {
        fn shape(
            &self,
            _: u16,
            text: &[u16],
            rect: [f32; 4],
            _: Justify,
        ) -> Option<Vec<frame_scene::OverlayGlyph>> {
            let (mut width, mut brk, mut end) = (0.0, None, text.len());
            let mut before = 0;
            for (i, &u) in text.iter().enumerate() {
                if i > 0 && before == u16::from(b' ') {
                    brk = Some(i);
                }
                if i > 0 && !(rect[2] > rect[0] + 10.0 + width) {
                    end = brk.unwrap_or(i + 1);
                    break;
                }
                width += 10.0;
                before = u;
            }
            let glyphs = text[..end]
                .iter()
                .enumerate()
                .filter(|&(_, &u)| u != u16::from(b' '))
                .map(|(i, &u)| {
                    let x = rect[0] + 10.0 * i as f32;
                    frame_scene::OverlayGlyph {
                        index: u32::from(u),
                        rect: [x, rect[1] + 2.0, x + 8.0, rect[1] + 12.0],
                    }
                });
            Some(glyphs.collect())
        }
    }

    const WORDS_AT: u32 = 0x3200;

    /// A seam that gives the text widget at `WORDS_AT` the string "ab cd".
    struct Words;

    impl seam::Seam for Words {
        fn string(
            &self,
            _: &dyn GuestMemory,
            at: &At,
            _: &[f32; 4],
        ) -> Result<Option<seam::Text>, guest_layout::memory::MemFault> {
            Ok((at.widget == WORDS_AT).then(|| seam::Text {
                units: "ab cd".encode_utf16().collect(),
                font: 6,
            }))
        }
    }

    /// A seam's string is one line. The rectangle a text is shaped in is
    /// as wide as the string's own measure, and the line measure takes a
    /// word to the next row when the pen's travel through its last glyph
    /// reaches that edge, a row the rectangle's height does not draw: the
    /// HUD kit's "Time left 0:59" drew "Time left". The walk shapes such a
    /// string in the measure's room at the rectangle's place, so every
    /// word stays and the string still ends at the widget's point.
    #[test]
    fn a_seams_string_keeps_its_last_word_on_one_line() {
        let units: Vec<u16> = "ab cd".encode_utf16().collect();
        let drawn = |rect| Lines.shape(8, &units, rect, Justify::Left).unwrap();
        let measured = drawn([0.0, 0.0, 1000.0, 1000.0]);
        let bounds =
            walk::text_bounds(&measured.iter().map(|g| g.rect).collect::<Vec<_>>()).unwrap();
        assert_eq!(bounds, [2, 0, 13, 49]);
        // In the string's own rectangle, 49 wide, the last word is on a row that is not drawn.
        assert_eq!(
            drawn([0.0, 0.0, 49.0, 11.0])
                .iter()
                .map(|g| g.index)
                .collect::<Vec<_>>(),
            b"ab".map(u32::from)
        );
        // In the measure's room it stays.
        assert_eq!(drawn([0.0, 0.0, 1000.0, 11.0]).len(), 4);

        let mut m = number_widget();
        let w = m.bytes(TEXT, walk::TEXT_SIZE).unwrap().to_vec();
        m.put(WORDS_AT, &w);
        seam::register(9, "walk-test-words", std::sync::Arc::new(Words));
        let t = lay_out_text(&m, FP, &Lines, RECORD, WORDS_AT, &[1.0; 4], &at(WORDS_AT), false)
            .unwrap()
            .unwrap();
        assert_eq!(
            t.quads.iter().map(|q| q.index).collect::<Vec<_>>(),
            b"aabbccdd".map(u32::from)
        );
        // Each glyph where the measure puts it, 49 wide from 531: the
        // last ends one short of the point at 580. Its shadow is first.
        assert_eq!(
            t.quads[0],
            GlyphQuad {
                index: u32::from(b'a'),
                rect: [532.0, 453.0, 540.0, 463.0],
                colour: 0xff00_0000
            }
        );
        assert_eq!(
            t.quads[7],
            GlyphQuad {
                index: u32::from(b'd'),
                rect: [571.0, 452.0, 579.0, 462.0],
                colour: 0xffff_ffff
            }
        );
    }

    /// As the game's line draw is over font 6's metrics (`0x0013f331`,
    /// `hud_overlay::menu_text`): the ascent is 16, a letter's glyph is a
    /// cell 8 by 21 from the line's top, a picture a kit added (`0xe600`
    /// on) is 14 by 14 from the line's top, 14 apart, and the row is drawn
    /// only while the rectangle's bottom is below its baseline.
    struct Rows;

    impl UiText for Rows {
        fn shape(&self, _: u16, text: &[u16], rect: [f32; 4], _: Justify) -> Option<Vec<frame_scene::OverlayGlyph>> {
            if !(rect[3] > rect[1] + 16.0) {
                return Some(Vec::new());
            }
            let glyph = |(i, &unit): (usize, &u16)| {
                let x = rect[0] + 14.0 * i as f32;
                let (wide, tall) = if unit >= 0xe600 { (14.0, 14.0) } else { (8.0, 21.0) };
                frame_scene::OverlayGlyph { index: u32::from(unit), rect: [x, rect[1], x + wide, rect[1] + tall] }
            };
            Some(text.iter().enumerate().map(glyph).collect())
        }
    }

    const PICTURE_AT: u32 = 0x3300;
    /// A picture a kit adds (`hud_kit_core::model::Glyphs`), one that ends
    /// above the baseline as the Firefight HUD's pips and lives' mark do.
    const PICTURE: u16 = 0xe601;

    /// A seam that gives the text widget at `PICTURE_AT` one picture, as
    /// the HUD kit gives a gauge.
    struct Picture;

    impl seam::Seam for Picture {
        fn string(&self, _: &dyn GuestMemory, at: &At, _: &[f32; 4]) -> Result<Option<seam::Text>, guest_layout::memory::MemFault> {
            Ok((at.widget == PICTURE_AT).then(|| seam::Text { units: vec![PICTURE], font: 6 }))
        }
    }

    /// A seam's string that is one picture is drawn. The rectangle a text
    /// is shaped in is as high as the string's own measure, and a picture
    /// that ends above the baseline measures one whose bottom is not below
    /// the baseline, the row the line draw skips: Firefight's pips, its
    /// lives' mark and five of the charge ring's nine arcs draw nothing so. The
    /// walk shapes a seam's string in the measure's room down as well as
    /// across, so the picture is where the measure puts it.
    #[test]
    fn a_seams_picture_that_ends_above_the_baseline_is_drawn() {
        let drawn = |units: &[u16], rect| Rows.shape(6, units, rect, Justify::Left).unwrap();
        let bounds = |units: &[u16]| {
            let measured = drawn(units, [0.0, 0.0, 1000.0, 1000.0]);
            walk::text_bounds(&measured.iter().map(|g| g.rect).collect::<Vec<_>>()).unwrap()
        };
        // The picture alone: 15 by 15, and in that rectangle the baseline
        // at 16 is not above the bottom.
        assert_eq!(bounds(&[PICTURE]), [0, 0, 15, 15]);
        assert!(drawn(&[PICTURE], [0.0, 0.0, 15.0, 15.0]).is_empty());
        // A letter's cell passes the baseline, alone or beside a picture.
        assert_eq!(bounds(&[u16::from(b'L')]), [0, 0, 22, 9]);
        assert_eq!(drawn(&[u16::from(b'L')], [0.0, 0.0, 9.0, 22.0]).len(), 1);
        assert_eq!(drawn(&[PICTURE, u16::from(b'L')], [0.0, 0.0, 23.0, 22.0]).len(), 2);

        let mut m = number_widget();
        let w = m.bytes(TEXT, walk::TEXT_SIZE).unwrap().to_vec();
        m.put(PICTURE_AT, &w);
        seam::register(9, "walk-test-picture", std::sync::Arc::new(Picture));
        let t = lay_out_text(&m, FP, &Rows, RECORD, PICTURE_AT, &[1.0; 4], &at(PICTURE_AT), false).unwrap().unwrap();
        // 15 wide by the measure, so it starts at 580 - 15, at the
        // rectangle's top. Its shadow is first.
        assert_eq!(
            t.quads,
            vec![
                GlyphQuad { index: u32::from(PICTURE), rect: [566.0, 451.0, 580.0, 465.0], colour: 0xff00_0000 },
                GlyphQuad { index: u32::from(PICTURE), rect: [565.0, 450.0, 579.0, 464.0], colour: 0xffff_ffff },
            ]
        );
        // The walk's own string is shaped in its rectangle, as the guest's
        // draw does: a number in this font's cells is drawn.
        let own = lay_out_text(&m, FP, &Rows, RECORD, TEXT, &[7.9, 0.0, 0.0, 0.0], &at(TEXT), false).unwrap().unwrap();
        assert_eq!(own.quads.iter().map(|q| q.index).collect::<Vec<u32>>(), b"0077".map(u32::from));
    }

    fn screen_draw() -> ScreenDraw {
        let grid = std::array::from_fn(|i| [100.0 * (i % 3) as f32, 50.0 * (i / 3) as f32, 0.25 * (i % 3) as f32, 1.0]);
        ScreenDraw { effect: 0xe300_0004, bitmap: 0xe100_0001, image: 2, values: [1.0, 0.5, 0.0, 0.0], grid }
    }

    #[test]
    fn a_screen_widgets_frame_is_the_call_the_guests_body_makes() {
        let mut m = FakeGuest::new();
        let top = 0x000d_0000;
        m.put(top, &[0u8; 0x100]);
        m.map(walk::global::BITMAP, 0x40);
        let draw = screen_draw();
        assert_eq!(call_frame(&mut m, top, &draw), Some(top));
        // The call's words as the body pushes them: values, 3, 3, the grid.
        let (values, grid) = (m.u32(top + 4).unwrap(), m.u32(top + 16).unwrap());
        assert_eq!([m.u32(top + 8).unwrap(), m.u32(top + 12).unwrap()], [3, 3]);
        for (i, v) in draw.values.iter().enumerate() {
            assert_eq!(m.u32(values + 4 * i as u32).unwrap(), v.to_bits());
        }
        for (i, v) in draw.grid.iter().flatten().enumerate() {
            assert_eq!(m.u32(grid + 4 * i as u32).unwrap(), v.to_bits(), "grid word {i}");
        }
        // The globals the body writes before its call.
        assert_eq!(m.u32(walk::global::BITMAP).unwrap(), draw.bitmap);
        assert_eq!(m.u32(walk::global::IMAGE).unwrap(), 2);
        for (i, v) in draw.values.iter().enumerate() {
            assert_eq!(m.u32(walk::global::INPUTS + 4 * i as u32).unwrap(), v.to_bits());
        }
        // The values, the grid and the words do not overlap.
        assert!(values >= top + 0x14 && grid >= values + 0x10 && grid + 4 * 36 <= top + SCREEN_FRAME);
    }

    #[test]
    fn a_screen_widgets_globals_are_the_bitmap_the_image_and_the_four_inputs() {
        let globals = screen_globals(&screen_draw());
        assert_eq!(globals.len(), 6);
        assert_eq!(globals[0], (walk::global::BITMAP, 0xe100_0001));
        assert_eq!(globals[1], (walk::global::IMAGE, 2));
        assert_eq!(globals[2], (walk::global::INPUTS, 1.0f32.to_bits()));
        assert_eq!(globals[3], (walk::global::INPUTS + 4, 0.5f32.to_bits()));
        assert_eq!(globals[4], (walk::global::INPUTS + 8, 0.0f32.to_bits()));
    }
}
