//! Halo 3's HUD (`chdt`) as Halo 2 HUDs (`nhdt`) for the store
//! (docs/tools/h3/hud.md).
//!
//! A `chdt` is a list of widget collections, each with its own placement
//! and bitmap and text widgets. [`read`] turns one into a [`Chud`] (names,
//! placements, the state flags that gate a widget, the shader and the
//! inputs it names, the bitmap and its sequence). [`plan_unit`] and
//! [`plan_weapon`] pick what Halo 2's HUD can draw of it and place it in
//! Halo 2's terms ([`Piece`]); [`nhdt`] writes the pieces as an `nhdt` the
//! way `h1objects::h1hud` writes Halo 1's: bitmap widgets of the Halo 3
//! bitmaps, drawn by Halo 2's own HUD code. Everything the plan leaves out
//! is a named entry of [`Plan::losses`], never dropped quietly.
//!
//! Units: Halo 3's HUD is authored at 1280 by 720 (`chgd` curvature info,
//! `virtual_width` and `virtual_height`), Halo 2's at 640 by 480, so offsets
//! and scales take [`HALF`].

use std::collections::BTreeSet;
use std::io::{Read, Seek};

use h1objects::h1hud::{self, Anchor};
use h1store::Refs;
use h3map::{H3Map, TagId as H3Id};
use map::FourCC;
use map::build::Block;
use tags::repo::TagKey;

use crate::objects::Out;
use crate::structure::key;
use crate::{Result, invalid};

/// Halo 3's 1280 by 720 HUD frame to Halo 2's 640 wide one.
pub const HALF: f32 = 0.5;
/// The suffix of a converted Halo 3 HUD's name.
pub const NHDT_SUFFIX: &str = "_h3_hud";

/// Halo 2's HUD inputs the meters read (`0x13ad48`; `docs/tools/hud-kit/hud-kit.md`):
/// 16 the shield, `0x36` the rounds, `0x31` the heat, `0x38` the battery.
pub mod input {
    /// The shield.
    pub const SHIELD: u8 = 16;
    /// Rounds.
    pub const ROUNDS: u8 = 0x36;
    /// Heat.
    pub const HEAT: u8 = 0x31;
    /// Battery.
    pub const BATTERY: u8 = 0x38;
    /// The number inputs of Halo 2's text widgets (`h1hud::weapon_number_input`):
    /// rounds in reserve, rounds loaded, battery percent.
    pub const RESERVE_COUNT: u8 = 0x33;
    /// Rounds loaded.
    pub const LOADED_COUNT: u8 = 0x30;
    /// Battery percent.
    pub const BATTERY_COUNT: u8 = 0x32;
    /// The first grenade count (`h1hud::text::INPUT_GRENADES`): frag, then plasma.
    pub const GRENADE_COUNT: u8 = 20;
}

/// The window state flag of the 720p full screen (`chdt` `window_state`).
const FULLSCREEN: &str = "window_state.f_720p_fullscreen";

/// A widget's or collection's first placement.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    /// The anchor's name (`top_right`, `crosshair`, `parent`, ...).
    pub anchor: String,
    /// The widget origin, each -1 to 1.
    pub origin: [f32; 2],
    /// The offset from the anchor, in 1280 by 720 pixels.
    pub offset: [f32; 2],
    /// The widget scale.
    pub scale: [f32; 2],
}

/// One bitmap or text widget.
#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    /// The artist's name.
    pub name: String,
    /// A text widget (it has no bitmap).
    pub text: bool,
    /// The sort layer's name.
    pub layer: String,
    /// The first placement block element, if any.
    pub place: Option<Placement>,
    /// The state flags that gate it, as `field.flag` (`unit_misc_state.shield_available`).
    pub states: BTreeSet<String>,
    /// The first render element's shader type (`meter`, `simple`, ...).
    pub shader: String,
    /// Its first external input (`shield_amount`, `weapon_ammo_loaded`, ...).
    pub input_a: String,
    /// The bitmap.
    pub bitmap: Option<H3Id>,
    /// The bitmap's sequence.
    pub sequence: u8,
    /// The path of the animation it plays while active, if it names one.
    pub active_animation: Option<String>,
    /// The text's input string (`chud_out_a`, ...).
    pub string: Option<String>,
}

/// One widget collection.
#[derive(Clone, Debug, PartialEq)]
pub struct Collection {
    /// The artist's name.
    pub name: String,
    /// The scripting class's name (`shield`, `weapon_stats`, ...).
    pub class: String,
    /// Its first placement.
    pub place: Option<Placement>,
    /// Its widgets, bitmaps then text.
    pub widgets: Vec<Widget>,
}

/// A `chdt` read.
#[derive(Clone, Debug, PartialEq)]
pub struct Chud {
    /// The collections in tag order (which is draw order within a layer).
    pub collections: Vec<Collection>,
}

fn placement(s: &h3map::tag::Struct) -> Option<Placement> {
    let p = s.block("placement_data")?.first()?;
    let two = |n: &str| -> Option<[f32; 2]> { p.floats(n)?.try_into().ok() };
    Some(Placement {
        anchor: p.enum_name("anchor_type")?.to_owned(),
        origin: two("widget_origin")?,
        offset: two("origin_offset")?,
        scale: two("widget_scale")?,
    })
}

/// Every state flag of the first `state_data` element, `field.flag`.
fn states(s: &h3map::tag::Struct) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let Some(st) = s.block("state_data").and_then(|b| b.first()) else { return out };
    for f in &st.def.fields {
        if let Some(names) = st.flag_names(&f.name) {
            out.extend(names.into_iter().map(|n| format!("{}.{n}", f.name)));
        }
    }
    out
}

fn widget<R: Read + Seek>(m: &H3Map<R>, w: &h3map::tag::Struct, text: bool) -> Widget {
    let render = w.block("render_data").and_then(|b| b.first());
    let animation = w
        .block("animation_data")
        .and_then(|b| b.first())
        .and_then(|a| a.tag_ref("active_animation"))
        .filter(|r| !r.datum.is_none())
        .and_then(|r| m.tag_name(r.datum).map(str::to_owned));
    Widget {
        name: w.int("artist_name").and_then(|v| m.string_id(v as u32)).unwrap_or_default().to_owned(),
        text,
        layer: w.enum_name("sort_layer").unwrap_or_default().to_owned(),
        place: placement(w),
        states: states(w),
        shader: render.and_then(|r| r.enum_name("shader_type")).unwrap_or_default().to_owned(),
        input_a: render.and_then(|r| r.enum_name("external_input_a")).unwrap_or_default().to_owned(),
        bitmap: w.tag_ref("bitmap").filter(|r| !r.datum.is_none()).map(|r| r.datum),
        sequence: w.int("sequence_index").unwrap_or(0).clamp(0, 255) as u8,
        active_animation: animation,
        string: if text { w.int("input_string").and_then(|v| m.string_id(v as u32)).map(str::to_owned) } else { None },
    }
}

/// The size in texels of the sprite `sequence` of `bm` draws: its first
/// sprite's bounds on its image, or the sequence's first image whole.
pub fn sprite_size(bm: &h3map::bitmap::Bitmap, sequence: u8) -> Option<(u32, u32)> {
    let seq = bm.sequences.get(usize::from(sequence))?;
    let (image, [l, r, t, b]) = match seq.sprites.first() {
        Some(s) => (s.image, s.bounds),
        None => (seq.first_image, [0.0, 1.0, 0.0, 1.0]),
    };
    let img = bm.images.get(usize::try_from(image).ok()?)?;
    let px = |span: f32, of: u32| ((span * of as f32).round() as u32).max(1);
    Some((px(r - l, img.width), px(b - t, img.height)))
}

/// Reads the `chdt` tag `id`.
pub fn read<R: Read + Seek>(m: &mut H3Map<R>, id: H3Id) -> Result<Chud> {
    let tag = m.read_typed(id)?;
    let what = m.tag_name(id).unwrap_or("?").to_owned();
    let list = tag.root.block("widget_collections").ok_or_else(|| invalid(format!("{what}: no widget collections")))?;
    let mut collections = Vec::with_capacity(list.len());
    for c in list {
        let mut widgets = Vec::new();
        for w in c.block("bitmap_widgets").unwrap_or_default() {
            widgets.push(widget(m, w, false));
        }
        for w in c.block("text_widgets").unwrap_or_default() {
            widgets.push(widget(m, w, true));
        }
        collections.push(Collection {
            name: c.int("artist_name").and_then(|v| m.string_id(v as u32)).unwrap_or_default().to_owned(),
            class: c.enum_name("scripting_class").unwrap_or_default().to_owned(),
            place: placement(c),
            widgets,
        });
    }
    Ok(Chud { collections })
}

/// What a piece is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A sprite, drawn as it is.
    Static,
    /// A meter filled by this Halo 2 input, drawn through Halo 2's legacy
    /// meter shader: it needs a ramp bitmap ([`nhdt`]'s `ramp`).
    Meter(u8),
    /// A number of this Halo 2 input, drawn as a text widget.
    Count(u8),
}

/// One Halo 2 bitmap widget the plan asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// The Halo 3 widget's name.
    pub name: String,
    /// The anchor corner.
    pub anchor: Anchor,
    /// The offset from the corner, screen directions, Halo 2 pixels.
    pub offset: (i16, i16),
    /// The registration, fractions of the sprite.
    pub registration: [f32; 2],
    /// The scale about the registration.
    pub scale: [f32; 2],
    /// The Halo 3 bitmap; none for a count.
    pub bitmap: Option<H3Id>,
    /// The sequence.
    pub sequence: u8,
    /// How it is drawn.
    pub role: Role,
    /// Halo 2's state flags for it.
    pub state: [u8; 20],
    /// A count's justification: 0 left, 1 centre, 2 right.
    pub justify: u16,
    /// Halo 2's widget flags: bit 0 mirrors across, bit 1 up and down
    /// (E `0x22b29c`). A negative Halo 3 scale is a mirror.
    pub flags: u16,
}

/// What the plan draws and what it leaves out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// The pieces, in draw order.
    pub pieces: Vec<Piece>,
    /// Each widget left out, with why.
    pub losses: Vec<String>,
}

/// A Halo 3 anchor as Halo 2's corner and the offset it adds (Halo 2
/// pixels, y down) for the anchors Halo 2 has no corner for. `None` for an
/// anchor the plan does not place.
fn anchor(name: &str) -> Option<(Anchor, [f32; 2])> {
    Some(match name {
        "top_left" => (Anchor::TopLeft, [0.0, 0.0]),
        "top_right" => (Anchor::TopRight, [0.0, 0.0]),
        "bottom_left" => (Anchor::BottomLeft, [0.0, 0.0]),
        "bottom_right" => (Anchor::BottomRight, [0.0, 0.0]),
        "crosshair" | "center" | "center2" => (Anchor::Centre, [0.0, 0.0]),
        // The grenade anchors sit at the top left (Halo 3's grenades are
        // there; only the selected type draws, so the two share the point).
        "grenade_human" | "grenade_plasma" => (Anchor::TopLeft, [0.0, 0.0]),
        "top_center" => (Anchor::Centre, [0.0, -240.0]),
        "bottom_center" => (Anchor::Centre, [0.0, 240.0]),
        _ => return None,
    })
}

/// Whether a widget is drawn in the 720p full screen view.
fn fullscreen(w: &Widget) -> bool {
    let any_window = w.states.iter().any(|s| s.starts_with("window_state."));
    !any_window || w.states.contains(FULLSCREEN)
}

fn piece(c: &Collection, w: &Widget, role: Role, state: [u8; 20]) -> std::result::Result<Piece, String> {
    let bitmap = match role {
        Role::Count(_) => None,
        _ => Some(w.bitmap.ok_or("no bitmap")?),
    };
    let own = w.place.as_ref();
    let parent = c.place.as_ref();
    // A widget anchored on `parent` takes the collection's anchor; its own
    // offset adds to the collection's.
    let anchor_name = match own {
        Some(p) if p.anchor != "parent" => p.anchor.as_str(),
        _ => parent.map(|p| p.anchor.as_str()).ok_or("no anchor")?,
    };
    let (corner, shift) = anchor(anchor_name).ok_or_else(|| format!("anchor {anchor_name}"))?;
    let (mut x, mut y) = (0.0f32, 0.0f32);
    let mut scale = [1.0f32; 2];
    let mut origin = [0.0f32; 2];
    for p in [parent, own].into_iter().flatten() {
        x += p.offset[0];
        y += p.offset[1];
        scale = [scale[0] * p.scale[0], scale[1] * p.scale[1]];
    }
    if let Some(p) = own {
        origin = p.origin;
    }
    if scale.iter().any(|s| !s.is_finite() || *s == 0.0) {
        return Err(format!("scale {scale:?}"));
    }
    let mirror = u16::from(scale[0] < 0.0) | u16::from(scale[1] < 0.0) << 1;
    let scale = scale.map(f32::abs);
    let off = |v: f32, shift: f32| (v * HALF + shift).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16;
    Ok(Piece {
        name: w.name.clone(),
        anchor: corner,
        offset: (off(x, shift[0]), off(y, shift[1])),
        registration: [(origin[0] + 1.0) / 2.0, (origin[1] + 1.0) / 2.0],
        scale: [scale[0] * HALF, scale[1] * HALF],
        bitmap,
        sequence: w.sequence,
        role,
        state,
        flags: mirror,
        justify: match origin[0] {
            x if x < -0.5 => 0,
            x if x > 0.5 => 2,
            _ => 1,
        },
    })
}

/// A text widget's Halo 2 number input, from its Halo 3 external input.
fn count_input(w: &Widget, grenade: Option<u8>) -> std::result::Result<u8, String> {
    if !w.string.as_deref().is_some_and(|s| s.starts_with("chud_out_")) {
        return Err(format!("text {}", w.string.as_deref().unwrap_or("?")));
    }
    match (w.input_a.as_str(), grenade) {
        ("weapon_ammo_reserve", _) => Ok(input::RESERVE_COUNT),
        ("weapon_ammo_loaded", _) => Ok(input::LOADED_COUNT),
        ("weapon_battery", _) => Ok(input::BATTERY_COUNT),
        ("grenade_count", Some(k)) => Ok(input::GRENADE_COUNT + k),
        (i, _) => Err(format!("count input {i}")),
    }
}

fn role_of(w: &Widget, input: Option<u8>) -> std::result::Result<Role, String> {
    match w.shader.as_str() {
        "simple" | "really_simple" | "crosshair" => Ok(Role::Static),
        "meter" | "meter_shield" | "meter_gradient" | "meter_single_color" => match input {
            Some(i) => Ok(Role::Meter(i)),
            // A meter on a constant is a sprite.
            None if w.input_a == "zero" => Ok(Role::Static),
            None => Err(format!("meter input {}", w.input_a)),
        },
        s => Err(format!("shader {s}")),
    }
}

fn lose(plan: &mut Plan, c: &Collection, w: &Widget, why: impl std::fmt::Display) {
    plan.losses.push(format!("{} / {}: {why}", c.name, w.name));
}

/// The unit HUD's pieces from `chud` (the player's: `spartan`): the shield
/// meter, its border and the helmet frame, the motion tracker's frame.
/// Grenades, messages, the shield's overshield layers and the other views
/// are losses.
pub fn plan_unit(chud: &Chud) -> Plan {
    let mut plan = Plan::default();
    for c in &chud.collections {
        let shield = c.class == "shield";
        let ring = c.class == "undefined_use_parent" && (c.name == "in_helmet_top" || c.name == "in_helmet_bottom");
        let sensor = c.class == "motion_sensor";
        // Halo 2 has two grenade types: frag and plasma, by the anchor.
        let grenade = match c.place.as_ref().map(|p| p.anchor.as_str()) {
            Some("grenade_human") if c.class == "grenades" => Some(0u8),
            Some("grenade_plasma") if c.class == "grenades" => Some(1u8),
            _ => None,
        };
        if matches!(c.class.as_str(), "spike_grenade" | "fire_grenade") {
            plan.losses.push(format!("{}: Halo 2 has no state for this grenade", c.name));
            continue;
        }
        if !(shield || ring || sensor || grenade.is_some()) {
            continue;
        }
        for w in &c.widgets {
            if !fullscreen(w) {
                continue;
            }
            if w.text {
                match count_input(w, grenade) {
                    Ok(i) if grenade.is_some() => {
                        let state = h1hud::GRENADE_STATES[usize::from(grenade.unwrap_or(0))];
                        match piece(c, w, Role::Count(i), state) {
                            Ok(p) => plan.pieces.push(p),
                            Err(why) => lose(&mut plan, c, w, why),
                        }
                    }
                    Ok(_) => lose(&mut plan, c, w, "text"),
                    Err(why) => lose(&mut plan, c, w, why),
                }
                continue;
            }
            if shield && !w.states.contains("unit_misc_state.shield_available") {
                lose(&mut plan, c, w, "an overshield layer");
                continue;
            }
            if w.active_animation.as_deref().is_some_and(|a| a.ends_with("\\invisible")) {
                lose(&mut plan, c, w, "drawn only by a flash");
                continue;
            }
            let input = (w.input_a == "shield_amount").then_some(input::SHIELD);
            let role = match role_of(w, input) {
                Ok(Role::Meter(i)) if sensor => {
                    lose(&mut plan, c, w, format_args!("meter {i}: the sensor's blips are Halo 2's"));
                    continue;
                }
                Ok(r) => r,
                Err(why) => {
                    lose(&mut plan, c, w, why);
                    continue;
                }
            };
            let state = grenade.map_or(h1hud::STATE, |k| h1hud::GRENADE_STATES[usize::from(k)]);
            match piece(c, w, role, state) {
                Ok(p) => plan.pieces.push(p),
                Err(why) => lose(&mut plan, c, w, why),
            }
        }
    }
    plan
}

/// A weapon HUD's pieces: the panel's sprites and ammo meters and the
/// crosshair. Counts (text) are losses.
pub fn plan_weapon(chud: &Chud) -> Plan {
    let mut plan = Plan::default();
    for c in &chud.collections {
        if !matches!(c.class.as_str(), "weapon_stats" | "crosshair") {
            continue;
        }
        for w in &c.widgets {
            if !fullscreen(w) {
                continue;
            }
            if w.text {
                match count_input(w, None).and_then(|i| piece(c, w, Role::Count(i), h1hud::ACTIVE_WEAPON_STATE)) {
                    Ok(p) => plan.pieces.push(p),
                    Err(why) => lose(&mut plan, c, w, format_args!("count: {why}")),
                }
                continue;
            }
            // Flash layers are animated warnings (`flashes` sort layer).
            if w.layer == "flashes" || c.name.starts_with("warning_flashes") {
                lose(&mut plan, c, w, "a warning flash");
                continue;
            }
            let input = match w.input_a.as_str() {
                "weapon_ammo_loaded" => Some(input::ROUNDS),
                "weapon_heat" => Some(input::HEAT),
                "weapon_battery" => Some(input::BATTERY),
                _ => None,
            };
            let role = match role_of(w, input) {
                Ok(r) => r,
                Err(why) => {
                    lose(&mut plan, c, w, why);
                    continue;
                }
            };
            match piece(c, w, role, h1hud::ACTIVE_WEAPON_STATE) {
                Ok(p) => plan.pieces.push(p),
                Err(why) => lose(&mut plan, c, w, why),
            }
        }
    }
    plan
}

/// Halo 2's shaders a converted HUD draws through.
#[derive(Clone, Debug)]
pub struct Shaders {
    /// The legacy meter shader (`h1hud::METER_SHADER`).
    pub meter: TagKey,
    /// The plain widget shader (`h1hud::STATIC_SHADER`).
    pub plain: TagKey,
    /// The number text shader (`h1hud::TEXT_SHADER`).
    pub text: TagKey,
}

impl Default for Shaders {
    fn default() -> Self {
        let shad = |p: &str| TagKey::new(FourCC(*b"shad"), p.to_owned());
        Self { meter: shad(h1hud::METER_SHADER), plain: shad(h1hud::STATIC_SHADER), text: shad(h1hud::TEXT_SHADER) }
    }
}

/// The `nhdt` for `plan`, named for the Halo 3 HUD `source` (its tag path)
/// under `prefix`.
///
/// `ramp(piece, bitmap)` gives a meter piece's bitmap, `bitmap` being the
/// Halo 3 art's key: a Halo 2 `bitm` whose blue channel is the fill order,
/// which the legacy meter shader compares with the input
/// (`h3_assets::ramp`). A meter it gives none for is left out and named in
/// the second result.
pub fn nhdt<R: Read + Seek>(
    m: &H3Map<R>,
    plan: &Plan,
    source: &str,
    prefix: &str,
    shaders: &Shaders,
    mut ramp: impl FnMut(&Piece, &TagKey) -> Option<TagKey>,
) -> Result<(Out, Vec<String>)> {
    let mut refs = Refs::new();
    let (meter, plain, text_shader) = (refs.id(&shaders.meter), refs.id(&shaders.plain), refs.id(&shaders.text));
    let mut widgets = Vec::new();
    let mut texts = Vec::new();
    let mut skipped = Vec::new();
    for p in &plan.pieces {
        if let Role::Count(i) = p.role {
            texts.push(h1hud::TextWidget {
                name: p.name.clone(),
                inputs: [i, 0, 0, 0],
                state: p.state,
                anchor: p.anchor,
                flags: h1hud::TEXT_NUMBER,
                shader: text_shader,
                string: h1hud::TEXT_INPUT1,
                justification: p.justify,
                offset: p.offset,
            });
            continue;
        }
        let own = crate::objects::h3_key(m, p.bitmap.ok_or_else(|| invalid(format!("{}: no bitmap", p.name)))?, prefix)?;
        let (inputs, shader, bitmap) = match p.role {
            Role::Static | Role::Count(_) => ([0; 4], plain, own),
            Role::Meter(i) => match ramp(p, &own) {
                Some(r) => ([i, 0, 0, 0], meter, r),
                None => {
                    skipped.push(format!("{}: no ramp bitmap for the meter", p.name));
                    continue;
                }
            },
        };
        widgets.push(h1hud::Widget {
            name: p.name.clone(),
            inputs,
            state: p.state,
            anchor: p.anchor,
            flags: p.flags,
            bitmap: refs.id(&bitmap),
            shader,
            sequence: p.sequence.min(i8::MAX as u8) as i8,
            offset: p.offset,
            registration: p.registration,
            special: 0,
            scale: p.scale,
        });
    }
    let root: Block = h1hud::nhdt(&widgets, &texts);
    let out = Out {
        key: key(prefix, FourCC(*b"nhdt"), &format!("{source}{NHDT_SUFFIX}")),
        root,
        raw: Vec::new(),
        refs,
    };
    Ok((out, skipped))
}

#[cfg(test)]
#[path = "hud_tests.rs"]
mod tests;
