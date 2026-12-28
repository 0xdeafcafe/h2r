//! Halo 3's HUD (`chdt`) as Halo 2 HUDs (`nhdt`) for the store
//! (docs/games/h3/hud.md).
//!
//! A `chdt` is a list of widget collections, each with its own placement
//! and bitmap and text widgets. [`read`] turns one into a [`Chud`] (names,
//! placements, the state flags that gate a widget, the shader and the
//! inputs it names, the bitmap and its sequence). [`plan_unit`] and
//! [`plan_weapon`] pick what Halo 2's HUD can draw of it and place it in
//! Halo 2's terms ([`Piece`]); [`nhdt`] writes the pieces as an `nhdt` the
//! way `h1_objects::h1hud` writes Halo 1's: bitmap widgets of the Halo 3
//! bitmaps, drawn by Halo 2's own HUD code. Everything the plan leaves out
//! is a named entry of [`Plan::losses`], never dropped quietly.
//!
//! Units: Halo 3 lays its HUD out in a virtual frame per view (`chgd`
//! curvature info, `virtual_width` and `virtual_height`). Halo 2's HUD
//! frame is 4:3 (544 by 408 HUD pixels inside 640 by 480), so the plan
//! takes Halo 3's own 4:3 view, the 480i full screen (920 by 690), and
//! scales it by [`SCALE`] into Halo 2's frame: the layout keeps its
//! proportions, the frame's corners meet.

use std::collections::BTreeSet;
use std::io::{Read, Seek};

use h1_objects::h1hud::{self, Anchor};
use h1_store::Refs;
use h3_map::{H3Map, TagId as H3Id};
use map::FourCC;
use map::build::Block;
use tags::repo::TagKey;

use crate::objects::Out;
use crate::structure::key;
use crate::{Result, invalid};

/// Halo 3's 480i full-screen virtual frame (V: `ui\chud\globals`
/// curvature info for `f_480i_fullscreen`, 920 by 690), its 4:3 view.
pub const VIRTUAL: [f32; 2] = [920.0, 690.0];
/// Halo 2's full-screen HUD frame, the rectangle its anchors are the
/// corners and centre of (E `0x1396c7`: 48, 36 to 592, 444 in 640 by 480;
/// `hud_kit_core::walk::anchor_point`).
pub const FRAME: [f32; 2] = [544.0, 408.0];
/// Halo 3 virtual pixels to Halo 2 HUD pixels: 544 / 920 = 408 / 690.
pub const SCALE: f32 = FRAME[0] / VIRTUAL[0];
/// The step between grenade anchors, rightwards from the top left (V:
/// `ui\chud\globals` `grenade_anchor_offset`, 53; E: the anchor switch at
/// `0x8249bbc0` puts grenade anchor `k` at `(k * offset, 0)`).
pub const GRENADE_ANCHOR_OFFSET: f32 = 53.0;
/// The step between the scoreboard's two rows (V: `ui\chud\globals`
/// `hud_globals` `scoreboard_spacing_size` (`+0x1fc`), 26 in every set).
/// E: the anchor switch's cases 10 and 11 (`0x8249bfc0`, `0x8249c030`)
/// put `s_b_friendly` at `(w, h - s * spacing)` and `s_b_enemy` at
/// `(w, h - (1 - s) * spacing)`, `s` a float of the viewer's HUD state
/// (`+0x1410`, the `0x2880`-byte record per user).
pub const SCOREBOARD_SPACING: f32 = 26.0;
/// The `s` the plan places the rows with: 0, the HUD state's value at
/// rest, so the viewer's row is the bottom one and the other row is
/// above it. Halo 3 moves `s` while it plays (what sets it was not
/// found); a Halo 2 widget's offset is fixed. **S**: that the rows swap
/// as the lead changes.
pub const SCOREBOARD_ROW: f32 = 0.0;
/// Where Halo 3 centres the motion sensor's blips in the 480i view (V:
/// `ui\chud\globals` `sensor_origin` (55, 630) in 920 by 690), from the
/// bottom-left corner, y down.
pub const SENSOR_ORIGIN: [f32; 2] = [55.0, 630.0 - VIRTUAL[1]];

/// [`SENSOR_ORIGIN`] in Halo 2 HUD pixels from the bottom-left corner,
/// what Halo 2's sensor table holds (`game_core::hud_swap::SENSOR_CENTRES`).
pub fn sensor_centre() -> [i16; 2] {
    SENSOR_ORIGIN.map(|v| (v * SCALE).round() as i16)
}
/// The suffix of a converted Halo 3 HUD's name.
pub const NHDT_SUFFIX: &str = "_h3_hud";
/// Bitmap widget name the sandbox uses to find a held or stowed weapon picture.
pub const WEAPON_PICTURE_WIDGET: &str = "h3_weapon_picture";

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
    /// The counts of slots 2 and 3 (spike, firebomb): free input bytes the
    /// engine answers from the unit's grenades
    /// (`render_bridge::native_hud::grenades::COUNT_INPUT`).
    pub const HIGH_GRENADE_COUNT: u8 = 0x28;
    /// The held weapon's charge amount, the Spartan laser's: a free input
    /// byte the engine answers from the unit's held weapon
    /// (`render_bridge::native_hud::charge::CHARGE_INPUT`).
    pub const CHARGE: u8 = 0x2a;
}

/// The window state flag of the view the plan takes, the 480i full
/// screen (`chdt` `window_state`; [`VIRTUAL`]).
const FULLSCREEN: &str = "window_state.f_480i_fullscreen";

/// A widget's or collection's first placement.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    /// The anchor's name (`top_right`, `crosshair`, `parent`, ...).
    pub anchor: String,
    /// The point of the sprite placed at the offset, -1 to 1 across its
    /// width and height (y down); beyond 1 the point is outside it.
    pub origin: [f32; 2],
    /// The offset from the anchor, in virtual pixels ([`VIRTUAL`]).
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
    /// The path of the animation it plays while its flash state is on
    /// (`non_weapon_flash`, `weapon_flash`), if it names one.
    pub flashing_animation: Option<String>,
    /// The path of its base animation, if it names one.
    pub animation: Option<String>,
    /// The text's input string (`chud_out_a`, ...).
    pub string: Option<String>,
    /// A text's font, by name (`f_06_conduit_18`, `text_widgets +0x3e`).
    pub font: Option<String>,
    /// Its first render element's colours and scalars.
    pub render: Render,
    /// The bitmap widget flags `mirror_horizontal` and `mirror_vertical`
    /// (`+0x3c` bits 0 and 1): the sprite is drawn again flipped across
    /// its placement point, once per axis (and once more for both).
    pub mirror: [bool; 2],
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
    /// The state flags that gate the whole collection, as a widget's.
    pub states: BTreeSet<String>,
    /// Its widgets, bitmaps then text.
    pub widgets: Vec<Widget>,
}

/// A `chdt` read.
#[derive(Clone, Debug, PartialEq)]
pub struct Chud {
    /// The collections in tag order (which is draw order within a layer).
    pub collections: Vec<Collection>,
}

fn placement(s: &h3_map::tag::Struct) -> Option<Placement> {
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
fn states(s: &h3_map::tag::Struct) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let Some(st) = s.block("state_data").and_then(|b| b.first()) else { return out };
    for f in &st.def.fields {
        if let Some(names) = st.flag_names(&f.name) {
            out.extend(names.into_iter().map(|n| format!("{}.{n}", f.name)));
        }
    }
    out
}

fn widget<R: Read + Seek>(m: &H3Map<R>, w: &h3_map::tag::Struct, text: bool) -> Widget {
    let render = w.block("render_data").and_then(|b| b.first());
    let named = |field: &str| {
        w.block("animation_data")
            .and_then(|b| b.first())
            .and_then(|a| a.tag_ref(field))
            .filter(|r| !r.datum.is_none())
            .and_then(|r| m.tag_name(r.datum).map(str::to_owned))
    };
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
        active_animation: named("active_animation"),
        flashing_animation: named("flashing_animation"),
        animation: named("animation"),
        string: if text { w.int("input_string").and_then(|v| m.string_id(v as u32)).map(str::to_owned) } else { None },
        font: if text { w.enum_name("font").map(str::to_owned) } else { None },
        render: render.map(render_of).unwrap_or_default(),
        mirror: if text {
            [false; 2]
        } else {
            let f = w.flag_names("flags").unwrap_or_default();
            [f.contains(&"mirror_horizontal"), f.contains(&"mirror_vertical")]
        },
    }
}

fn render_of(r: &h3_map::tag::Struct) -> Render {
    let name = |f: &str| r.enum_name(f).unwrap_or_default().to_owned();
    let rgb = |f: &str| r.bytes(f).filter(|b| b.len() == 4).map_or([0; 3], |b| [b[1], b[2], b[3]]);
    Render {
        colours: ["a", "b", "c", "d", "e", "f"].map(|x| name(&format!("color_output_{x}"))),
        custom: ["a", "b", "c", "d"].map(|x| rgb(&format!("custom_color_{x}"))),
        scalars: ["a", "b", "c", "d", "e", "f"].map(|x| name(&format!("scalar_output_{x}"))),
        custom_scalars: ["a", "b", "c", "d"].map(|x| r.float(&format!("custom_scalar_{x}")).unwrap_or(0.0)),
        input_b: name("external_input_b"),
    }
}

/// The image and rectangle (`[left, right, top, bottom]`, in the image's
/// span) sequence `sequence` draws: its first sprite's, else its first
/// image whole; a bitmap with no sequences draws its first image whole as
/// sequence 0 (the shield meter's art).
fn frame(bm: &h3_map::bitmap::Bitmap, sequence: u8) -> Option<(i32, [f32; 4])> {
    let whole = [0.0, 1.0, 0.0, 1.0];
    match bm.sequences.get(usize::from(sequence)) {
        Some(seq) => Some(match seq.sprites.first() {
            Some(s) => (s.image as i32, s.bounds),
            None => (seq.first_image as i32, whole),
        }),
        None if bm.sequences.is_empty() && sequence == 0 && !bm.images.is_empty() => Some((0, whole)),
        None => None,
    }
}

/// The size in texels of the sprite `sequence` of `bm` draws: its first
/// sprite's bounds on its image, or the sequence's first image whole.
pub fn sprite_size(bm: &h3_map::bitmap::Bitmap, sequence: u8) -> Option<(u32, u32)> {
    let (image, [l, r, t, b]) = frame(bm, sequence)?;
    let img = bm.images.get(usize::try_from(image).ok()?)?;
    let px = |span: f32, of: u32| ((span * of as f32).round() as u32).max(1);
    Some((px(r - l, img.width), px(b - t, img.height)))
}

/// The RGBA8 texels of the sprite `sequence` of the bitmap `bm` (the tag
/// `id` of `set.main`) draws, with its width and height: the first
/// sprite's rectangle on its image, or the sequence's first image whole,
/// as [`sprite_size`] measures it.
pub fn sprite_texels<R: Read + Seek>(
    set: &mut h3_map::resource::MapSet<R>,
    pages: &mut h3_map::bitmap::Pages,
    bm: &h3_map::bitmap::Bitmap,
    id: H3Id,
    sequence: u8,
) -> Result<(u32, u32, Vec<u8>)> {
    let (image, [l, _, t, _]) = frame(bm, sequence).ok_or_else(|| invalid(format!("no sequence {sequence}")))?;
    let (w, h) = sprite_size(bm, sequence).ok_or_else(|| invalid(format!("sequence {sequence}: no sprite size")))?;
    let index = usize::try_from(image).map_err(|_| invalid(format!("image {image}")))?;
    let (zone, play) = (set.main.zone()?, set.main.play()?);
    let levels = h3_map::bitmap::read_levels(set, &play, &zone, pages, bm, id, index)?;
    let base = levels.iter().find(|l| l.level == 0 && l.face == 0).ok_or_else(|| invalid("no base level"))?;
    let rgba = base.to_rgba8()?;
    let (iw, ih) = (base.width, base.height);
    let (x0, y0) = ((l * iw as f32).round() as u32, (t * ih as f32).round() as u32);
    if x0 + w > iw || y0 + h > ih {
        return Err(invalid(format!("sprite {w}x{h} at ({x0}, {y0}) outside its {iw}x{ih} image")));
    }
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in y0..y0 + h {
        let row = ((y * iw + x0) * 4) as usize;
        out.extend_from_slice(&rgba[row..row + (w * 4) as usize]);
    }
    Ok((w, h, out))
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
            states: states(c),
            widgets,
        });
    }
    Ok(Chud { collections })
}

impl Chud {
    /// Whether it is a unit HUD ([`plan_unit`] draws it): it holds the
    /// shield meter's collection.
    pub fn is_unit(&self) -> bool {
        self.collections.iter().any(|c| c.class == "shield")
    }

    /// Whether it is a weapon HUD ([`plan_weapon`] draws it): it holds a
    /// weapon's stats or a crosshair (a turret's HUD has the crosshair
    /// alone).
    pub fn is_weapon(&self) -> bool {
        self.collections.iter().any(|c| matches!(c.class.as_str(), "weapon_stats" | "crosshair"))
    }

    /// Whether the HUD step writes an `nhdt` for a unit's or a weapon's
    /// `chdt` of this shape (the scoreboard's is told by its name).
    pub fn is_drawn(&self) -> bool {
        self.is_unit() || self.is_weapon()
    }
}

/// What a piece is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A sprite, drawn as it is.
    Static,
    /// A weapon schematic with a standalone baked image for composition.
    WeaponPicture,
    /// A meter filled by this Halo 2 input, drawn through Halo 2's legacy
    /// meter shader: it needs a ramp bitmap ([`nhdt`]'s `ramp`).
    Meter(u8),
    /// A number of this Halo 2 input, drawn as a text widget.
    Count(u8),
    /// A scoreboard piece fed as its Halo 2 counterpart is: Halo 3's art
    /// and placement, the retail widget's inputs, special type, shader,
    /// state words and string ([`Retail`], [`plan_scoreboard`]).
    Retail(&'static Retail),
    /// The glow around an empty shield (Halo 3's `flahsy`): the sprite's
    /// alpha in the glow's colour, shown and pulsed by the walk while the
    /// shield is empty ([`GLOW_SPECIAL`], [`glow`]).
    Glow,
}

impl Role {
    /// Whether the piece draws through a meter shader, which fills by a
    /// ramp bitmap's blue ([`nhdt`]'s `ramp`).
    pub fn meter(&self) -> bool {
        matches!(self, Role::Meter(_) | Role::Retail(Retail { kind: RetailKind::Meter, .. }))
    }

    /// Whether the piece is a text widget (it has no bitmap).
    pub fn text(&self) -> bool {
        matches!(self, Role::Count(_) | Role::Retail(Retail { kind: RetailKind::Text(..), .. }))
    }

    /// Whether the piece is a score row's backing, drawn from a bitmap of
    /// Halo 3's unfilled meter ([`backing_texels`], [`nhdt`]'s `ramp`).
    pub fn backing(&self) -> bool {
        matches!(self, Role::Retail(Retail { kind: RetailKind::Backing, .. }))
    }
}

/// What a [`Retail`] widget is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RetailKind {
    /// A sprite.
    Sprite,
    /// A meter: a ramp bitmap's blue against `hud_input1`.
    Meter,
    /// What Halo 3's `meter_single_color` draws of a row on its unfilled
    /// side: the sprite at the alpha [`backing_texels`] bakes, in the
    /// row's colour.
    Backing,
    /// A text: its string id and text flags (`+0x1e`).
    Text(&'static str, u16),
}

/// One widget of Halo 2's retail scoreboard (`ui\hud\scoreboard`, the
/// `nhdt` the multiplayer globals name at universal `+0x540`), whose data
/// a Halo 3 scoreboard piece takes ([`plan_scoreboard`]). V: beavercreek's
/// copy, read with the `nhdt` layout (`tag-defs-data/defs/nhdt.txt`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Retail {
    /// The retail widget's name.
    pub name: &'static str,
    /// Its four inputs (`+0x04`).
    pub inputs: [u8; 4],
    /// Its special type (`+0x60`): 3 the player's score colour, 4 the
    /// other row's (`hud_kit_core::walk::bitmap_widget`).
    pub special: u16,
    /// Its shader's tag path.
    pub shader: &'static str,
    /// Its show and hide words (`+0x08..+0x1c`).
    pub state: [u8; 20],
    pub kind: RetailKind,
}

/// The state bytes of show words `show` and hide words `hide` (A to D).
const fn words(show: [u16; 4], hide: [u16; 4]) -> [u8; 20] {
    let mut s = [0u8; 20];
    let mut i = 0;
    while i < 4 {
        let (a, b) = (show[i].to_le_bytes(), hide[i].to_le_bytes());
        s[2 * i] = a[0];
        s[2 * i + 1] = a[1];
        s[8 + 2 * i] = b[0];
        s[8 + 2 * i + 1] = b[1];
        i += 1;
    }
    s
}

/// Halo 2's scoreboard widgets a Halo 3 scoreboard piece is fed as (V:
/// beavercreek's `ui\hud\scoreboard`). Word D: `0x30` every multiplayer
/// game (record `+0x133` either way), `0x100` / `0x200` another row to
/// show or not (`+0x1d0`), `0x40` / `0x80` a time limit or none
/// (`+0x174`), `0x400` the bomb arming, `0x800` a player talking
/// (`+0x224`); hide word A `0x400` (record `+0x3e`) hides each
/// (`hud_kit_core::walk::state_words`).
pub mod retail {
    use super::{Retail, RetailKind, words};

    const METER: &str = "ui\\hud\\shaders\\widget_meter_custom";
    const TEXT: &str = "ui\\hud\\shaders\\text_flash";
    const HIDE: [u16; 4] = [0x400, 0, 0, 0];

    /// The viewer's score meter: inputs 64 and 66, its colour the
    /// player's (special 3).
    pub const PLAYER_SCORE: Retail = Retail {
        name: "player_score",
        inputs: [64, 66, 0, 0],
        special: 3,
        shader: METER,
        state: words([1, 0, 0, 0x30], HIDE),
        kind: RetailKind::Meter,
    };
    /// The other row's meter (the leader's, or the next): inputs 65 and
    /// 66, its colour that player's (special 4).
    pub const OTHER_PLAYER_SCORE: Retail = Retail {
        name: "other_player_score",
        inputs: [65, 66, 0, 0],
        special: 4,
        shader: METER,
        state: words([1, 0, 0, 0x130], [0x400, 0, 0, 0x200]),
        kind: RetailKind::Meter,
    };
    /// The shader a row's backing draws through: the texel's alpha in the
    /// widget's first colour (V: its pass, `c0.rgb`, alpha `t0.a * c0.a`;
    /// retail's team icon `player_emblem_teams` draws through it).
    const BACKING: &str = "ui\\hud\\shaders\\widget_simple_custom";
    /// The viewer's row under its fill ([`RetailKind::Backing`]): the
    /// meter's inputs, colour (special 3) and words.
    pub const PLAYER_SCORE_BACKING: Retail = Retail { shader: BACKING, kind: RetailKind::Backing, ..PLAYER_SCORE };
    /// The other row under its fill: special 4, the other row's words.
    pub const OTHER_PLAYER_SCORE_BACKING: Retail = Retail { shader: BACKING, kind: RetailKind::Backing, ..OTHER_PLAYER_SCORE };
    /// The viewer's score.
    pub const PLAYER_SCORE_TEXT: Retail = Retail {
        name: "player_score",
        inputs: [0, 66, 0, 0],
        special: 0,
        shader: TEXT,
        state: words([0, 0, 0, 0x30], HIDE),
        kind: RetailKind::Text("scoreboard_playerscore", 0),
    };
    /// The other row's score.
    pub const OTHER_PLAYER_SCORE_TEXT: Retail = Retail {
        name: "other_player_score",
        inputs: [0, 66, 0, 0],
        special: 0,
        shader: TEXT,
        state: words([0, 0, 0, 0x130], [0x400, 0, 0, 0x200]),
        kind: RetailKind::Text("scoreboard_otherplayerscore", 0),
    };
    /// The game variant's name.
    pub const VARIANT_NAME: Retail = Retail {
        name: "variant_name",
        inputs: [0; 4],
        special: 0,
        shader: TEXT,
        state: words([0, 0, 0, 0x30], HIDE),
        kind: RetailKind::Text("scoreboard_variantname", 0),
    };
    /// The time left.
    pub const TIME_LEFT: Retail = Retail {
        name: "time_left",
        inputs: [0; 4],
        special: 0,
        shader: TEXT,
        state: words([0, 0, 0, 0x40], [0x400, 0, 0, 0x80]),
        kind: RetailKind::Text("scoreboard_timeleft", 0),
    };
    /// The talking player's name (text flag 8: a player's name).
    pub const TALKING_PLAYER: Retail = Retail {
        name: "talking_player",
        inputs: [0; 4],
        special: 0,
        shader: TEXT,
        state: words([0, 0, 0, 0x800], HIDE),
        kind: RetailKind::Text("blahblahblah", 8),
    };
    /// The bomb's arming meter: input 67.
    pub const BOMB_DEFUSAL: Retail = Retail {
        name: "bomb_defusal",
        inputs: [67, 0, 0, 0],
        special: 0,
        shader: "ui\\hud\\shaders\\bomb_defusal_meter",
        state: words([0, 0, 0, 0x400], HIDE),
        kind: RetailKind::Meter,
    };
}

/// One Halo 2 bitmap widget the plan asks for.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    /// The Halo 3 widget's name.
    pub name: String,
    /// The anchor corner.
    pub anchor: Anchor,
    /// The source group's pivot for fitting the laid-out widget to the view.
    pub fit: u16,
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
    /// The Halo 3 widget's shader type, first input and render data, for
    /// its colours ([`tint`]).
    pub shader: String,
    pub input_a: String,
    pub render: Render,
    /// A text's font and scale, from the font Halo 3 authored; none for a
    /// sprite, or a text whose font does not read (drawn at Halo 2's size).
    pub style: Option<TextStyle>,
    /// For a crosshair half drawn while dual wielding ([`plan_weapon`]), the
    /// side of the aim it keeps: its bitmap is the sprite baked with the
    /// other side clear ([`half_texels`]). None for a whole sprite.
    pub half: Option<Half>,
}

/// How a converted text draws: in Halo 2's Conduit, sized as Halo 3
/// authored it. The `nhdt` carries both on the text widget
/// ([`h1hud::text::FONTS`], [`h1hud::text::SCALES`]) and the native overlay
/// scales the glyphs and their advance by the scale
/// (docs/engine/native-render/ui/native-hud-overlay.md, "Text scale").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    /// Halo 2's font byte: [`h1hud::TEXT_FONT`], its Conduit.
    pub font: u8,
    /// Halo 3's nominal size times the widget's scale times [`SCALE`],
    /// over Halo 2's font's ([`h1hud::TEXT_FONT_SIZE`]).
    pub scale: f32,
}

/// A Halo 3 font's family and nominal size, from its name
/// (`f_06_conduit_18`: `conduit`, 18; the `text_widgets +0x3e` enum).
pub fn font_size(name: &str) -> Option<(&str, f32)> {
    let (rest, size) = name.rsplit_once('_')?;
    let size = size.parse::<f32>().ok().filter(|s| s.is_finite() && *s > 0.0)?;
    let family = rest.splitn(3, '_').nth(2)?;
    Some((family, size))
}

/// The style of a text of Halo 3 font `font` at widget scale `scale`
/// (the placements' product, y).
pub fn text_style(font: &str, scale: f32) -> Option<TextStyle> {
    let (_, size) = font_size(font)?;
    Some(TextStyle { font: h1hud::TEXT_FONT, scale: size * scale.abs() * SCALE / h1hud::TEXT_FONT_SIZE })
}

/// Rows from a text's rectangle top (where Halo 2 puts its point) to the
/// point `registration` of the way down its digits' ink, at `scale`: Halo
/// 2's font's ink rows ([`h1hud::TEXT_DIGIT_INK`]) scaled as the overlay
/// scales its glyphs.
pub fn ink_rows(registration: f32, scale: f32) -> f32 {
    let (top, bottom) = h1hud::TEXT_DIGIT_INK;
    (f32::from(top) + registration * f32::from(bottom - top)) * scale
}

/// [`ink_rows`] in whole rows, as an offset moves.
pub fn text_ink(registration: f32, scale: f32) -> i16 {
    ink_rows(registration, scale).round() as i16
}

/// What the plan draws and what it leaves out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// The pieces, in draw order.
    pub pieces: Vec<Piece>,
    /// Each widget left out, with why.
    pub losses: Vec<String>,
    /// The HUD draws Halo 3's directional damage glow: [`nhdt`] adds its
    /// marker ([`DAMAGE_GLOW_SPECIAL`]). A unit's HUD only.
    pub damage_glow: bool,
}

/// A Halo 3 anchor as Halo 2's corner and the offset it adds, in virtual
/// pixels (y down), for the anchors Halo 2 has no corner for. `None` for
/// an anchor the plan does not place.
///
/// Halo 3 puts its anchors in the virtual frame (E: the switch at
/// `0x8249bb00` on the anchor type; the frame's size at `0x828877a0`
/// `+0x88`, `+0x8c`): the corners at the frame's corners, `top_center` at
/// (w/2, 0), `center` at (w/2, h/2), `bottom_center` at (w/2, h), and
/// grenade anchor `k` (human, plasma, brute, fire) at `(k * 53, 0)`
/// ([`GRENADE_ANCHOR_OFFSET`]). Those are placed from Halo 2's top-left or
/// bottom-left corner, not its centre, whose y follows the aim point.
/// `crosshair` projects the aim, as Halo 2's centre does. The
/// scoreboard's rows `s_b_friendly` and `s_b_enemy` are at the bottom
/// right, [`SCOREBOARD_SPACING`] apart ([`SCOREBOARD_ROW`]).
fn anchor(name: &str) -> Option<(Anchor, [f32; 2])> {
    let [w, h] = VIRTUAL;
    Some(match name {
        "s_b_friendly" => (Anchor::BottomRight, [0.0, -SCOREBOARD_ROW * SCOREBOARD_SPACING]),
        "s_b_enemy" => (Anchor::BottomRight, [0.0, -(1.0 - SCOREBOARD_ROW) * SCOREBOARD_SPACING]),
        "top_left" => (Anchor::TopLeft, [0.0, 0.0]),
        "top_right" => (Anchor::TopRight, [0.0, 0.0]),
        "bottom_left" => (Anchor::BottomLeft, [0.0, 0.0]),
        "bottom_right" => (Anchor::BottomRight, [0.0, 0.0]),
        "crosshair" => (Anchor::Centre, [0.0, 0.0]),
        "center" | "center2" => (Anchor::TopLeft, [w / 2.0, h / 2.0]),
        "top_center" => (Anchor::TopLeft, [w / 2.0, 0.0]),
        "bottom_center" => (Anchor::BottomLeft, [w / 2.0, 0.0]),
        "grenade_human" => (Anchor::TopLeft, [0.0, 0.0]),
        "grenade_plasma" => (Anchor::TopLeft, [GRENADE_ANCHOR_OFFSET, 0.0]),
        "grenade_brute" => (Anchor::TopLeft, [2.0 * GRENADE_ANCHOR_OFFSET, 0.0]),
        "grenade_fire" => (Anchor::TopLeft, [3.0 * GRENADE_ANCHOR_OFFSET, 0.0]),
        _ => return None,
    })
}

/// Whether a widget is drawn in the view the plan takes ([`FULLSCREEN`]).
fn fullscreen(w: &Widget) -> bool {
    let any_window = w.states.iter().any(|s| s.starts_with("window_state."));
    !any_window || w.states.contains(FULLSCREEN)
}

fn piece(c: &Collection, w: &Widget, role: Role, state: [u8; 20]) -> std::result::Result<Piece, String> {
    let bitmap = if role.text() { None } else { Some(w.bitmap.ok_or("no bitmap")?) };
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
    let off = |v: f32, shift: f32| ((v + shift) * SCALE).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16;
    let registration = origin.map(|v| (v + 1.0) / 2.0);
    let mut offset = (off(x, shift[0]), off(y, shift[1]));
    if matches!(role, Role::Count(_)) && w.input_a == "grenade_count" && registration == [0.5; 2] {
        // On the 544-wide HUD, the selector spans 31 pixels with its
        // centre 11 pixels below the top safe edge. Register the ink in
        // its left half (8, 11) instead of the font's point (6, 9).
        // Keep the same adjustment across the four rounded anchors.
        offset.0 = offset.0.saturating_add(2);
        offset.1 = offset.1.saturating_add(2);
    }
    // A text is drawn in Halo 2's Conduit at Halo 3's size ([`TextStyle`]).
    let style = if role.text() { w.font.as_deref().and_then(|f| text_style(f, scale[1])) } else { None };
    if role.text() {
        // Halo 2 justifies the string horizontally, but its y is always
        // the top of the text rectangle (hud_kit_core::walk::text_rect).
        // Register the ink at Halo 3's point: the font's ink rows at the
        // scale the overlay draws the text at.
        let s = style.map_or(1.0, |t| t.scale);
        offset.1 = offset.1.saturating_sub(text_ink(registration[1], s));
    }
    Ok(Piece {
        name: w.name.clone(),
        anchor: corner,
        fit: match anchor_name {
            "top_center" => tags::hud_fit::TOP,
            "center" | "center2" => tags::hud_fit::CENTRE,
            "bottom_center" => tags::hud_fit::BOTTOM,
            _ => 0,
        },
        offset,
        registration,
        scale: [scale[0] * SCALE, scale[1] * SCALE],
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
        shader: w.shader.clone(),
        input_a: w.input_a.clone(),
        render: w.render.clone(),
        style,
        half: None,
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
        ("grenade_count", Some(k)) if k >= 2 => Ok(input::HIGH_GRENADE_COUNT + k - 2),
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

/// What a widget's state flags ask of Halo 2's state words
/// ([`gate`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// Shown whenever its HUD is.
    Always,
    /// Shown while grenade slot `k` (frag 0, plasma 1, spike 2, firebomb 3)
    /// is selected.
    Grenade(u8),
    /// A weapon's zoom and slot restrictions in Halo 2's state words.
    Weapon([u8; 20]),
}

/// State flags that hold whenever Halo 2 draws the HUD the plan writes
/// them into. Weapon collections handle zoom and the weapon slot separately;
/// every collection's wield state (`unit_armed_state`) is [`wield`]'s.
/// Halo 3's sensor range flags pick the range's label; Halo 2's sensor has
/// one range, Halo 3's multiplayer default 25 m. The `game_state` word
/// lists the modes a widget draws in: a widget for any multiplayer game
/// (`multi_ffa`, `multi_team`) draws; one for the campaign alone, a single
/// game type (`mp_ctf`, ...) or Forge does not.
const HOLDS: [&str; 10] = [
    "skin_state.spartan",
    "unit_zoom_state.unzoomed",
    "unit_misc_state.motion_sensor_enabled",
    "unit_misc_state.binoculars_disabled",
    "unit_misc_state.first_person",
    "unit_misc_state.shield_available",
    "weapon_armed_state.right_hand",
    "hindsight_state.sensor_range_25m",
    "game_state.multi_ffa",
    "game_state.multi_team",
];

/// Halo 3's stacked overshield levels (the extra shield meter layers).
const OVERSHIELD_LAYERS: [&str; 3] =
    ["unit_misc_state.overshield_2", "unit_misc_state.overshield_3", "unit_misc_state.overshield_4"];

/// Why an overshield layer is not drawn: Halo 2's overshield is not a HUD
/// state. Its one shield meter takes the shield on input 16 (a value past 1
/// while an over shield stands, as the retail sheet's overshield state is
/// input 16 at 2.0, `hud-kit`'s `retail_states`) and shows on word A `0x1000`
/// at every level, so no state word selects a layer.
/// The bitmap special type of the empty shield's glow
/// (`hud_kit_core::walk::DEPLETION_GLOW`): the walk shows it only while
/// its first input, the shield, is empty, and draws its texels' alpha in
/// `#ff1111`, from a tenth to all of it on the warning flash, the HUD clock
/// on its second input.
pub const GLOW_SPECIAL: u16 = 0x0810;

/// The shader the glow draws through: `widget_gradient_flash`, whose
/// colour and alpha scale the walk sets (`hud_kit_core::walk::target_colour`;
/// docs/engine/native-render/ui/native-hud-overlay.md, "Target reticles").
pub const GLOW_SHADER: &str = "ui\\hud\\shaders\\widget_gradient_flash";

/// The special type of the marker that makes a HUD draw the directional
/// damage glow (`hud_kit_core::damage_glow::SPECIAL`;
/// docs/engine/native-render/ui/native-hud-overlay.md, "The damage glow"):
/// a bitmap widget the walk never lays out, which the HUD draw finds in the
/// definition. The glow's values are each hit's `jpt!`'s
/// ([`crate::arsenal::directional_flash`]).
pub const DAMAGE_GLOW_SPECIAL: u16 = 0x0811;

/// Whether `w` is the glow Halo 3 draws around an empty shield (V
/// `ui\chud\spartan`, `elite`: `flahsy`; docs/games/h3/notes/2026-12-15-shield-empty-evidence.md):
/// `chud_meter` on the shield, invisible while active, shown by the
/// `shields_out` flash on `non_weapon_flash.shield_empty`.
pub fn glow(w: &Widget) -> bool {
    let ends = |a: &Option<String>, tail: &str| a.as_deref().is_some_and(|a| a.ends_with(tail));
    w.shader == "meter"
        && w.input_a == "shield_amount"
        && w.states.contains("non_weapon_flash.shield_empty")
        && ends(&w.active_animation, "\\invisible")
        && ends(&w.flashing_animation, "\\shields_out")
}

/// Whether a glow's colour is the one the walk draws it in: its unfilled
/// colour output (`chud_meter`'s c and d) is custom colour a, `#ff1111`.
fn glow_colour_is_halo_3s(w: &Widget) -> bool {
    let r = &w.render;
    r.colours[2] == "custom_color_a" && r.colours[3] == "custom_color_a" && r.custom[0] == [0xff, 0x11, 0x11]
}

pub const OVERSHIELD_REASON: &str = "Halo 2's HUD draws an over shield on its one shield meter (input 16 past 1, shown on word A 0x1000 at every level), so Halo 3's stacked layer has no widget of its own";

/// Fields outside the positive gates: hidden-state words (weapon zoom
/// is tested separately), the flash words (a flash word plays an
/// animation, the widget is drawn), and the view (`fullscreen`).
const NOT_GATES: [&str; 4] = ["hidden_state", "non_weapon_flash", "weapon_flash", "window_state"];

/// The gate of `w` in `c`: each state block (the collection's, the
/// widget's) gates by its words, and a word passes when one of its flags
/// does (the plugin's notes: one matching bit per word is enough). A word
/// none of whose flags Halo 2 can tell is an error naming it.
pub fn gate(c: &Collection, w: &Widget) -> std::result::Result<Gate, String> {
    use h1hud::weapon_word_c::{BACKPACK, OFF_HAND, PRIMARY};
    let weapon = matches!(c.class.as_str(), "weapon_stats" | "crosshair");
    let mut slots: Option<u16> = None;
    let mut zoom = ALL_ZOOM;
    let mut out = Gate::Always;
    for set in [&c.states, &w.states] {
        if weapon && set.contains("hidden_state.zoomed") {
            zoom &= UNZOOMED;
        }
        let mut words: std::collections::BTreeMap<&str, Vec<&str>> = std::collections::BTreeMap::new();
        for s in set {
            let (field, _) = s.split_once('.').unwrap_or((s.as_str(), ""));
            if !NOT_GATES.contains(&field) {
                words.entry(field).or_default().push(s.as_str());
            }
        }
        for (&field, flags) in &words {
            // A collection and its widget must both pass. Within each
            // word any listed flag passes. An absent word adds no limit.
            if weapon && field == "unit_zoom_state" {
                zoom &= flags.iter().fold(0, |mask, f| mask | match *f {
                    "unit_zoom_state.unzoomed" => UNZOOMED,
                    "unit_zoom_state.zoom_lvl_1" => ZOOM_1,
                    "unit_zoom_state.zoom_lvl_2" => ZOOM_2,
                    _ => 0,
                });
                continue;
            }
            if weapon && field == "weapon_armed_state" {
                let allowed = flags.iter().fold(0, |mask, f| mask | match *f {
                    "weapon_armed_state.right_hand" => PRIMARY,
                    "weapon_armed_state.left_hand" => OFF_HAND,
                    "weapon_armed_state.backpack" => BACKPACK,
                    _ => 0,
                });
                slots = Some(slots.unwrap_or(PRIMARY | OFF_HAND | BACKPACK) & allowed);
                continue;
            }
            if field == "unit_armed_state" {
                continue;
            }
            // The ordinary aim point is visible even without a target. A
            // tracking-only or headshot-only overlay still needs its own gate.
            if c.class == "crosshair" && flags.contains(&"weapon_crosshair_state.normal") {
                continue;
            }
            if flags.iter().any(|f| HOLDS.contains(f)) {
                continue;
            }
            let special = flags.iter().find_map(|f| match *f {
                "unit_misc_state.human_gren_selected" => Some(Gate::Grenade(0)),
                "unit_misc_state.plasma_gren_selected" => Some(Gate::Grenade(1)),
                "unit_misc_state.claymore_gren_selected" => Some(Gate::Grenade(2)),
                "unit_misc_state.fire_gren_selected" => Some(Gate::Grenade(3)),
                _ => None,
            });
            match special {
                Some(g) => out = g,
                None if flags.iter().all(|f| OVERSHIELD_LAYERS.contains(f)) => {
                    return Err(format!(
                        "gated by {}, which Halo 2's HUD has no state for: {OVERSHIELD_REASON}",
                        flags.join("|")
                    ));
                }
                None => return Err(format!("gated by {}, which Halo 2's HUD has no state for", flags.join("|"))),
            }
        }
    }
    if !weapon || out != Gate::Always {
        return Ok(out);
    }
    if zoom == 0 || slots == Some(0) {
        return Err("no shared visible weapon slot or zoom level".into());
    }
    // Halo 2 ORs the show words. A slot match must never defeat a
    // zoom restriction, so exclude the other zoom levels in hide A.
    // Keep the active weapon's vehicle pass (no slot bit) for primary
    // widgets. A left or stowed panel needs an explicit slot match.
    let mut state = match slots {
        None | Some(PRIMARY) => h1hud::ACTIVE_WEAPON_STATE,
        Some(BACKPACK) => BACKPACK_STATE,
        Some(bits) => words([0, 0, bits, 0], [0; 4]),
    };
    state[8..10].copy_from_slice(&((ALL_ZOOM & !zoom) | wield(c, w)?).to_le_bytes());
    Ok(Gate::Weapon(state))
}

/// Halo 2's word A bit for a unit holding one weapon, and for one holding
/// two (docs/games/h1-runtime/hud-weapons.md: HUD `+0x30`, `+0x31`). An
/// unarmed unit sets neither.
pub const ONE_HAND: u16 = 0x10;
pub const TWO_HANDS: u16 = 0x20;

const ARMED: &str = "unit_armed_state.";
const SINGLE: &str = "unit_armed_state.single_wielding";
const DUAL: &str = "unit_armed_state.dual_wielding";
const SUPPORT: &str = "unit_armed_state.support_weapon";

/// The hide word A bits that keep `w` of `c` to the wield states Halo 3
/// draws it in (`unit_armed_state`, the collection's word and the
/// widget's): one not drawn single wielding hides on [`ONE_HAND`], one not
/// drawn dual wielding on [`TWO_HANDS`]. Halo 2 has no bit that holds only
/// while unarmed, so a widget drawn armed but not unarmed also draws
/// unarmed: on a weapon's HUD that never happens (no weapon, no walk), on
/// the unit's it is the one inexact case (**S**). Halo 2 holds a support
/// weapon in one hand: a widget for a support weapon and not a single one
/// is an error, as it would draw for every one-handed weapon.
pub fn wield(c: &Collection, w: &Widget) -> std::result::Result<u16, String> {
    let mut hide = 0;
    for set in [&c.states, &w.states] {
        let flags: Vec<&str> = set.iter().map(String::as_str).filter(|f| f.starts_with(ARMED)).collect();
        if flags.is_empty() {
            continue;
        }
        if flags.contains(&SUPPORT) && !flags.contains(&SINGLE) {
            return Err(format!(
                "gated by {}, which Halo 2's HUD has no state for: it holds a support weapon in one hand",
                flags.join("|")
            ));
        }
        if !flags.contains(&SINGLE) {
            hide |= ONE_HAND;
        }
        if !flags.contains(&DUAL) {
            hide |= TWO_HANDS;
        }
    }
    Ok(hide)
}

/// Whether Halo 3 gates `w` of `c` to dual wielding: its own dual
/// crosshair, which [`plan_weapon`] keeps instead of splitting the single one.
fn dual_gated(c: &Collection, w: &Widget) -> bool {
    c.states.contains(DUAL) || w.states.contains(DUAL)
}

/// Sets hide word A bits `bits` in `state`.
fn hide_a(mut state: [u8; 20], bits: u16) -> [u8; 20] {
    let a = u16::from_le_bytes([state[8], state[9]]) | bits;
    state[8..10].copy_from_slice(&a.to_le_bytes());
    state
}

/// Which side of the aim point a crosshair half keeps, on screen
/// ([`plan_weapon`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Half {
    /// The left of the aim: the off hand's weapon's.
    Left,
    /// The right of the aim: the primary weapon's.
    Right,
}

impl Half {
    /// The hand whose weapon draws the half: Halo 2 walks each held
    /// weapon's HUD with its own word C bit (`h1hud::weapon_word_c`), as
    /// Halo 1's converted reticles split (`h1hud/weapon.rs`).
    pub fn hand(self) -> u16 {
        use h1hud::weapon_word_c::{OFF_HAND, PRIMARY};
        match self {
            Half::Left => OFF_HAND,
            Half::Right => PRIMARY,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Half::Left => "left",
            Half::Right => "right",
        }
    }
}

/// The state words of crosshair half `half` of a sprite whose single
/// state is `state`: shown only on [`TWO_HANDS`], in the walk of the
/// half's hand's weapon, at the zoom `state` allows.
pub fn half_state(state: [u8; 20], half: Half) -> [u8; 20] {
    use h1hud::weapon_word_c::{BACKPACK, OFF_HAND, PRIMARY};
    let mut s = state;
    s[..8].fill(0);
    s[0] = TWO_HANDS as u8;
    let a = u16::from_le_bytes([s[8], s[9]]) & !TWO_HANDS;
    s[8..10].copy_from_slice(&a.to_le_bytes());
    s[12..14].copy_from_slice(&((PRIMARY | OFF_HAND | BACKPACK) & !half.hand()).to_le_bytes());
    s
}

/// The column of sprite `p`, `width` texels wide, the aim point falls on,
/// as a fraction of the bitmap's width from its left: the crosshair anchor
/// is the aim, the registration is placed `p.offset` from it, and a
/// mirrored piece (widget flag bit 0) draws the bitmap flipped.
pub fn aim_column(p: &Piece, width: u32) -> f32 {
    let drawn = width as f32 * p.scale[0];
    let on_screen = if drawn > 0.0 { p.registration[0] - f32::from(p.offset.0) / drawn } else { 0.5 };
    if p.flags & 1 != 0 { 1.0 - on_screen } else { on_screen }
}

/// `rgba` (`width` texels a row) with the alpha of every texel on the
/// other side of the aim from half `p.half` cleared ([`aim_column`]). A
/// whole piece is returned as it is.
pub fn half_texels(rgba: &[u8], width: u32, p: &Piece) -> Vec<u8> {
    let mut out = rgba.to_vec();
    let Some(half) = p.half else { return out };
    let cut = aim_column(p, width) * width as f32;
    // On screen the right half is the bitmap's right unless mirrored.
    let keep_right = (half == Half::Right) != (p.flags & 1 != 0);
    for (i, px) in out.chunks_exact_mut(4).enumerate() {
        let centre = (i as u32 % width.max(1)) as f32 + 0.5;
        if (centre >= cut) != keep_right {
            px[3] = 0;
        }
    }
    out
}

/// The name a baked half takes after its tint's: the bitmap's side it keeps
/// and the column it is cut at, so pieces of one sprite cut alike share it.
pub fn half_name(p: &Piece, width: u32) -> Option<String> {
    let half = p.half?;
    let cut = (aim_column(p, width) * width as f32).round().clamp(-1.0, width as f32 + 1.0) as i32;
    let side = if (half == Half::Right) != (p.flags & 1 != 0) { Half::Right } else { Half::Left };
    Some(format!("_{}{cut}", side.word()))
}

// Word A, as in h1hud::ZOOM_LEVEL_STATES (Halo 2 0x0013a0df..0x0013a127).
const UNZOOMED: u16 = 0x40;
const ZOOM_1: u16 = 0x80;
const ZOOM_2: u16 = 0x100;
const ALL_ZOOM: u16 = UNZOOMED | ZOOM_1 | ZOOM_2;

/// The state flags of the highlights of grenade slots 2 and 3: Halo 2's own
/// grenade highlight words with the show bit the engine's seam answers
/// (`render_bridge::native_hud::grenades::SELECTED_BIT` `0x4000` and
/// `0x8000`) in place of the frag and plasma bits, so each shows only while
/// its slot is the selected one with a count.
pub const HIGH_GRENADE_STATES: [[u8; 20]; 2] = {
    let mut slots = h1hud::GRENADE_STATES;
    slots[0][0] = 0;
    slots[0][1] = 0x40;
    slots[1][0] = 0;
    slots[1][1] = 0x80;
    slots
};

/// Halo 2's state words of a stowed weapon's widget: show on word C
/// `0x04` alone (docs/games/h1-runtime/hud-weapons.md: Halo 2 draws
/// a weapon's `nhdt` for the stowed weapon with word C `0x04`; the retail
/// `backpack` widget shows on it).
pub const BACKPACK_STATE: [u8; 20] = {
    let mut s = [0u8; 20];
    s[4] = h1hud::weapon_word_c::BACKPACK as u8;
    s
};

/// `p` and the copies Halo 3's mirror flags draw: each flag adds the
/// pieces so far flipped across the placement point on its axis (the
/// registration mirrored, Halo 2's widget flag bit 0 or 1 toggled).
pub fn mirrored(p: Piece, mirror: [bool; 2]) -> Vec<Piece> {
    let mut out = vec![p];
    for (axis, on) in mirror.into_iter().enumerate() {
        if !on {
            continue;
        }
        let flipped: Vec<Piece> = out
            .iter()
            .map(|q| {
                let mut m = q.clone();
                m.registration[axis] = 1.0 - m.registration[axis];
                m.flags ^= 1 << axis;
                m
            })
            .collect();
        out.extend(flipped);
    }
    out
}

fn push(plan: &mut Plan, c: &Collection, w: &Widget, role: Role, state: [u8; 20]) {
    match piece(c, w, role, state) {
        Ok(p) => {
            // Halo 2 has Conduit alone: another face is drawn in it, at its size.
            if let Some(f) = w.font.as_deref().filter(|_| p.role.text()) {
                match font_size(f) {
                    Some(("conduit", _)) => {}
                    Some(_) => lose(plan, c, w, format_args!("font {f}: drawn in Halo 2's Conduit at its size")),
                    None => lose(plan, c, w, format_args!("font {f} has no size: drawn at Halo 2's")),
                }
            }
            plan.pieces.extend(mirrored(p, w.mirror));
        }
        Err(why) => lose(plan, c, w, why),
    }
}

/// Whether `w` of `c` is drawn in the view the plan takes.
fn in_view(c: &Collection, w: &Widget) -> bool {
    let any_window = c.states.iter().any(|s| s.starts_with("window_state."));
    (!any_window || c.states.contains(FULLSCREEN)) && fullscreen(w)
}

/// The unit HUD's pieces from `chud` (the player's: `spartan`): the shield
/// meter, its border and the glow around it while it is empty
/// ([`glow`]), the motion tracker's frame and range label, and all four
/// grenade types with their counts, each type at its own anchor and its
/// highlight shown while it is selected.
/// The shield's overshield layers, the helmet frame, messages,
/// widgets gated by states Halo 2 has no word for and the other views are
/// losses.
pub fn plan_unit(chud: &Chud) -> Plan {
    // Halo 3 draws its hit glow in the HUD pass of the unit's HUD (no
    // `chdt` widget holds it; docs/games/h3/hud.md, "Damage glow").
    let mut plan = Plan { damage_glow: true, ..Plan::default() };
    for c in &chud.collections {
        let shield = c.class == "shield";
        let ring = c.class == "undefined_use_parent" && (c.name == "in_helmet_top" || c.name == "in_helmet_bottom");
        let sensor = c.class == "motion_sensor";
        // Four grenade slots by the anchor: frag and plasma are Halo 2's two
        // types; spike and firebomb take the engine's slot 2 and 3 inputs
        // and highlight bits ([`HIGH_GRENADE_STATES`]).
        let grenade = match c.place.as_ref().map(|p| p.anchor.as_str()) {
            Some("grenade_human") if c.class == "grenades" => Some(0u8),
            Some("grenade_plasma") if c.class == "grenades" => Some(1u8),
            Some("grenade_brute") if c.class == "spike_grenade" => Some(2u8),
            Some("grenade_fire") if c.class == "fire_grenade" => Some(3u8),
            _ => None,
        };
        if matches!(c.class.as_str(), "spike_grenade" | "fire_grenade") && grenade.is_none() {
            plan.losses.push(format!("{}: a grenade collection at an anchor that is not its slot's", c.name));
            continue;
        }
        // The helmet frame's corner and bar art (`in_helmet_top`,
        // `in_helmet_bottom`): big translucent plates at the screen's
        // corners, which Halo 3's first-person multiplayer HUD does not
        // show (the lab capture drew them as panels at the top corners,
        // behind the grenades and, mirrored, the weapon icon). Named, not
        // drawn.
        if ring {
            for w in c.widgets.iter().filter(|w| in_view(c, w)) {
                lose(&mut plan, c, w, "the helmet frame: Halo 3's first-person multiplayer HUD does not show it");
            }
            continue;
        }
        if !(shield || sensor || grenade.is_some()) {
            continue;
        }
        for w in &c.widgets {
            if !in_view(c, w) {
                continue;
            }
            let state = match gate(c, w) {
                Ok(Gate::Always) => h1hud::STATE,
                Ok(Gate::Grenade(k)) if grenade == Some(k) && k < 2 => h1hud::GRENADE_STATES[usize::from(k)],
                Ok(Gate::Grenade(k)) if grenade == Some(k) => HIGH_GRENADE_STATES[usize::from(k - 2)],
                Ok(g) => {
                    lose(&mut plan, c, w, format_args!("{g:?} on the unit's HUD"));
                    continue;
                }
                Err(why) => {
                    lose(&mut plan, c, w, why);
                    continue;
                }
            };
            let state = match wield(c, w) {
                Ok(bits) => hide_a(state, bits),
                Err(why) => {
                    lose(&mut plan, c, w, why);
                    continue;
                }
            };
            if w.text {
                match count_input(w, grenade) {
                    Ok(i) if grenade.is_some() => push(&mut plan, c, w, Role::Count(i), state),
                    Ok(_) => lose(&mut plan, c, w, "text"),
                    Err(why) => lose(&mut plan, c, w, why),
                }
                continue;
            }
            if shield && !w.states.contains("unit_misc_state.shield_available") {
                lose(&mut plan, c, w, format_args!("an overshield layer: {OVERSHIELD_REASON}"));
                continue;
            }
            if shield && glow(w) {
                if !glow_colour_is_halo_3s(w) {
                    lose(&mut plan, c, w, format_args!("its colour {:?}: drawn in #ff1111, the Spartan's", w.render.colours[2]));
                }
                push(&mut plan, c, w, Role::Glow, state);
                continue;
            }
            if w.active_animation.as_deref().is_some_and(|a| a.ends_with("\\invisible")) {
                lose(&mut plan, c, w, "drawn only by a flash");
                continue;
            }
            // The sensor's sweep: Halo 2's own sensor draws it.
            if sensor && [&w.animation, &w.active_animation].iter().any(|a| a.as_deref().is_some_and(|a| a.ends_with("_ping"))) {
                lose(&mut plan, c, w, "the sweep: Halo 2's sensor draws its own");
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
            push(&mut plan, c, w, role, state);
        }
    }
    plan
}

/// A weapon HUD's pieces: the panel's sprites, ammo meters and counts,
/// the stowed weapon's icon, scopes and the crosshair. Warning flashes,
/// widgets gated by states Halo 2 has no word for (crosshair targets,
/// pickups) and the other views are losses.
/// Each widget keeps to the wield states Halo 3 draws it in ([`wield`]).
/// While two weapons are held Halo 2 walks both weapons' HUDs; a weapon
/// with no crosshair of its own for that (none gated to `dual_wielding`)
/// has each sprite of its single crosshair, unzoomed, hidden on
/// [`TWO_HANDS`] and drawn as two halves instead, the right of the aim
/// in the primary weapon's walk and the left in the off hand's
/// ([`Half`], [`half_state`]), as Halo 1's converted reticles split
/// (`h1-objects` `h1hud/weapon.rs`).
pub fn plan_weapon(chud: &Chud) -> Plan {
    let mut plan = Plan::default();
    // A weapon that gates a crosshair to dual wielding draws its own; one
    // that does not has its single crosshair split.
    let own_dual = chud
        .collections
        .iter()
        .filter(|c| c.class == "crosshair")
        .any(|c| c.widgets.iter().any(|w| in_view(c, w) && dual_gated(c, w)));
    for c in &chud.collections {
        if !matches!(c.class.as_str(), "weapon_stats" | "crosshair") {
            continue;
        }
        for w in &c.widgets {
            if !in_view(c, w) {
                continue;
            }
            // The meter borders inside some panels also play only on a flash.
            if w.layer == "flashes"
                || c.name.starts_with("warning_flash")
                || w.active_animation.as_deref().is_some_and(|a| a.ends_with("\\invisible"))
            {
                lose(&mut plan, c, w, "a warning flash");
                continue;
            }
            let state = match gate(c, w) {
                Ok(Gate::Weapon(state)) => state,
                Ok(g) => {
                    lose(&mut plan, c, w, format_args!("{g:?} on a weapon's HUD"));
                    continue;
                }
                Err(why) => {
                    lose(&mut plan, c, w, why);
                    continue;
                }
            };
            if w.text {
                match count_input(w, None) {
                    Ok(i) => push(&mut plan, c, w, Role::Count(i), state),
                    Err(why) => lose(&mut plan, c, w, format_args!("count: {why}")),
                }
                continue;
            }
            let input = match w.input_a.as_str() {
                "weapon_ammo_loaded" => Some(input::ROUNDS),
                "weapon_heat" => Some(input::HEAT),
                "weapon_battery" => Some(input::BATTERY),
                "weapon_charge" => Some(input::CHARGE),
                _ => None,
            };
            let role = match role_of(w, input) {
                Ok(Role::Static)
                    if c.class == "weapon_stats"
                        && matches!(w.name.as_str(), "scematic" | "schematic") =>
                {
                    Role::WeaponPicture
                }
                Ok(r) => r,
                Err(why) => {
                    lose(&mut plan, c, w, why);
                    continue;
                }
            };
            let word = |s: &[u8; 20], at: usize| u16::from_le_bytes([s[at], s[at + 1]]);
            let split = c.class == "crosshair"
                && !own_dual
                && role == Role::Static
                && word(&state, 8) & (UNZOOMED | ONE_HAND) == 0;
            if !split {
                push(&mut plan, c, w, role, state);
                continue;
            }
            // The whole sprite while one weapon is held; each hand's half of
            // it while two are, in that weapon's walk.
            push(&mut plan, c, w, role, hide_a(state, TWO_HANDS));
            for half in [Half::Right, Half::Left] {
                match piece(c, w, role, half_state(state, half)) {
                    Ok(p) => plan.pieces.extend(mirrored(Piece { half: Some(half), ..p }, w.mirror)),
                    Err(why) => lose(&mut plan, c, w, why),
                }
            }
        }
    }
    plan
}

/// The Halo 2 scoreboard widget a Halo 3 scoreboard widget is fed as, by
/// its collection's and its own name; why not, for one Halo 2 has none
/// for.
fn counterpart(c: &Collection, w: &Widget) -> std::result::Result<&'static Retail, String> {
    use retail::*;
    Ok(match (c.name.as_str(), w.name.as_str(), w.text) {
        ("friendly_area", "friendly_score", false) => &PLAYER_SCORE,
        ("friendly_area", "friendly_score", true) => &PLAYER_SCORE_TEXT,
        ("enemy_area", "enemy_score", false) => &OTHER_PLAYER_SCORE,
        ("enemy_area", "enemy_score", true) => &OTHER_PLAYER_SCORE_TEXT,
        ("variant_name", _, true) => &VARIANT_NAME,
        ("time_remaining", _, true) => &TIME_LEFT,
        ("speaker_name", _, true) => &TALKING_PLAYER,
        // Halo 2 draws one arming meter; Halo 3's third-person one is a
        // view Halo 2's HUD does not have.
        ("arming_meter", "arming_meter_1st_person", false) => &BOMB_DEFUSAL,
        _ => {
            let pin = match w.place.as_ref().map(|p| p.anchor.as_str()) {
                Some(a @ ("s_b_friendly_score_offset" | "s_b_enemy_score_offset")) => {
                    format!(": anchor {a}, which follows the score's drawn width (HUD state `+0x1400`)")
                }
                _ => String::new(),
            };
            return Err(format!("no Halo 2 scoreboard widget shows this{pin}"));
        }
    })
}

/// What one of Halo 3's game engine states (`state_data` `game_engine_state`)
/// asks of Halo 2's state word D.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EngineNeed {
    /// It holds in every multiplayer game.
    Always,
    /// Bit `.0` of word D, and the bit that holds when it does not, if
    /// Halo 2 has one.
    Bit(u16, Option<u16>),
}

/// The Halo 2 state behind Halo 3's game engine state `flag`; none for a
/// state Halo 2 has no word for (possession, the round's start, the
/// variant's own flags).
fn engine_need(flag: &str) -> Option<EngineNeed> {
    Some(match flag {
        // Halo 2 shows the viewer's row in every multiplayer game (D 0x30).
        "game_engine_state.friendly_score_available" => EngineNeed::Always,
        // Halo 2 shows its variant's name in every multiplayer game (D
        // 0x30), and every multiplayer game has a variant: the name is
        // there whenever Halo 3 asks for it.
        "game_engine_state.variant_name_available" => EngineNeed::Always,
        // Another row to show (record +0x1d0): D 0x100, or 0x200.
        "game_engine_state.enemy_score_available" => EngineNeed::Bit(0x100, Some(0x200)),
        // A time limit (record +0x174): D 0x40, or 0x80.
        "game_engine_state.time_left_available" => EngineNeed::Bit(0x40, Some(0x80)),
        // The bomb arming (record +0x21c): D 0x400.
        "game_engine_state.arming_meter_available" => EngineNeed::Bit(0x400, None),
        // A player talking (record +0x224): D 0x800.
        "game_engine_state.talking_player_available" => EngineNeed::Bit(0x800, None),
        _ => return None,
    })
}

const ENGINE_STATE: &str = "game_engine_state.";

/// The Halo 2 state words of scoreboard widget `w` of `c`, fed as `r`:
/// `r`'s words (when Halo 2 has the data to show the piece) narrowed by
/// Halo 3's own gates. A game engine state Halo 2 has a bit for adds that
/// bit's complement to hide word D, or, with no complement, makes the bit
/// the one show word of a piece otherwise shown in every multiplayer game.
/// Any other state word is read as [`gate`] and [`wield`] read a unit's. A gate Halo 2
/// cannot ask is an error naming it: the piece is a loss, not shown all
/// game.
pub fn scoreboard_state(c: &Collection, w: &Widget, r: &Retail) -> std::result::Result<[u8; 20], String> {
    let others = |s: &BTreeSet<String>| s.iter().filter(|f| !f.starts_with(ENGINE_STATE)).cloned().collect::<BTreeSet<_>>();
    let rest = Collection { states: others(&c.states), widgets: Vec::new(), ..c.clone() };
    match gate(&rest, &Widget { states: others(&w.states), ..w.clone() })? {
        Gate::Always => {}
        g => return Err(format!("{g:?} on the scoreboard")),
    }
    let word = |s: &[u8; 20], at: usize| u16::from_le_bytes([s[at], s[at + 1]]);
    let mut state = hide_a(r.state, wield(&rest, w)?);
    for set in [&c.states, &w.states] {
        let flags: Vec<&str> = set.iter().map(String::as_str).filter(|f| f.starts_with(ENGINE_STATE)).collect();
        if flags.is_empty() {
            continue;
        }
        let needs: Vec<Option<EngineNeed>> = flags.iter().map(|f| engine_need(f)).collect();
        // One flag of a word passing is enough.
        if needs.contains(&Some(EngineNeed::Always)) {
            continue;
        }
        if needs.contains(&None) {
            return Err(format!("gated by {}, which Halo 2's HUD has no state for", flags.join("|")));
        }
        let &[Some(EngineNeed::Bit(bit, not))] = &needs[..] else {
            return Err(format!("gated by {}: Halo 2's state words cannot ask for either", flags.join("|")));
        };
        match not {
            Some(not) => {
                let hidden = word(&state, 14) | not;
                state[14..16].copy_from_slice(&hidden.to_le_bytes())
            }
            None => {
                let show = [0, 2, 4, 6].map(|at| word(&state, at));
                if show == [0, 0, 0, bit] {
                    continue;
                }
                // Word A's 0x1 and word D's 0x30 hold in every multiplayer game.
                if show[0] & 1 == 0 && show[3] & 0x30 != 0x30 {
                    return Err(format!("gated by {}: Halo 2's show words cannot ask for it with {show:x?}", flags.join("|")));
                }
                state[0..8].copy_from_slice(&words([0, 0, 0, bit], [0; 4])[0..8]);
            }
        }
    }
    Ok(state)
}

/// The scoreboard's pieces from `chud` (the `chgd`'s
/// `mini_scoreboard_reference`, `ui\chud\scoreboard`): each row's meter
/// and score, the variant's name, the time left, the talking player's
/// name and the bomb's arming meter, each in Halo 3's art and place, fed
/// as its Halo 2 counterpart ([`retail`]): Halo 2's inputs, colours
/// (special 3 and 4, the player's and the other row's), shaders, state
/// words and strings, narrowed by Halo 3's own gates
/// ([`scoreboard_state`]): a piece Halo 3 gates on a state Halo 2 has no
/// word for is a loss, never shown all game. The possession icons, the
/// viewer's marker (they follow the score's drawn width), the radio
/// indicators, the latency readout and widgets with no render data
/// (Halo 3 draws nothing of them) are losses.
pub fn plan_scoreboard(chud: &Chud) -> Plan {
    let mut plan = Plan::default();
    for c in &chud.collections {
        for w in &c.widgets {
            if !in_view(c, w) {
                continue;
            }
            if w.shader.is_empty() {
                lose(&mut plan, c, w, "no render data: Halo 3 draws nothing of it");
                continue;
            }
            match counterpart(c, w).and_then(|r| Ok((r, scoreboard_state(c, w, r)?))) {
                Ok((r, state)) => {
                    // A row's backing draws first, the fill over it.
                    if let Some(b) = backing_of(r) {
                        match unfilled_alpha(&w.render).and_then(|_| scoreboard_state(c, w, b)) {
                            Ok(s) => push(&mut plan, c, w, Role::Retail(b), s),
                            Err(why) => lose(&mut plan, c, w, format_args!("its backing: {why}")),
                        }
                    }
                    push(&mut plan, c, w, Role::Retail(r), state)
                }
                Err(why) => lose(&mut plan, c, w, why),
            }
        }
    }
    plan
}

/// The backing drawn under row meter `r`, if `r` is one.
fn backing_of(r: &Retail) -> Option<&'static Retail> {
    if *r == retail::PLAYER_SCORE {
        Some(&retail::PLAYER_SCORE_BACKING)
    } else if *r == retail::OTHER_PLAYER_SCORE {
        Some(&retail::OTHER_PLAYER_SCORE_BACKING)
    } else {
        None
    }
}

/// The alpha Halo 3's `meter_single_color` keeps of an unfilled texel that
/// fades (blue 1): the widget's `scalar_output_d` (`sd`), when it names a
/// custom scalar. E: `rasterizer\shaders\chud_meter_single_color`
/// (`lockout.map`): a texel is unfilled where `sb * t > sa` (`t` across
/// `chud_texture_bounds`), and its alpha is then `A * (1 - B + B * sd)`;
/// the scoreboard's rows take 0.4 and 0.5 (`custom_scalar_b`).
pub fn unfilled_alpha(render: &Render) -> std::result::Result<f32, String> {
    let at = match render.scalars[3].as_str() {
        "custom_scalar_a" => 0,
        "custom_scalar_b" => 1,
        "custom_scalar_c" => 2,
        "custom_scalar_d" => 3,
        other => return Err(format!("scalar_output_d is {other:?}, no fixed value")),
    };
    Ok(render.custom_scalars[at].clamp(0.0, 1.0))
}

/// The RGBA8 texels of a row's backing from the Halo 3 sprite's
/// (`texels`, RGBA8): white, at the alpha Halo 3's `meter_single_color`
/// gives an unfilled texel, `A * (1 - B + B * unfilled)`: the frame
/// (blue 0) keeps its alpha, the rest fades to `unfilled` of it. The
/// shader shades its colour by green (`cA^2` at 0, `2 cA` at 1); a flat
/// colour carries the darkening alone, as alpha (`min(2 G, 1)`).
pub fn backing_texels(texels: &[u8], unfilled: f32) -> Vec<u8> {
    let mut out = Vec::with_capacity(texels.len());
    for t in texels.chunks_exact(4) {
        let [g, b, a] = [t[1], t[2], t[3]].map(|v| f32::from(v) / 255.0);
        let alpha = a * (1.0 - b + b * unfilled) * (2.0 * g).min(1.0);
        out.extend_from_slice(&[255, 255, 255, (alpha * 255.0).round().clamp(0.0, 255.0) as u8]);
    }
    out
}

/// Centre each score's digit ink on its own scaled ramp, from the font's
/// ink rows at the score's drawn scale ([`ink_rows`]). The source text's
/// +4 vertical offset registers Halo 3's font box; applied to the bottom
/// of Halo 2's ink it puts the score below its row. Keep the authored
/// placement if that meter is absent.
pub fn align_score_rows(plan: &mut Plan, height: impl Fn(&Piece) -> Option<u32>) {
    use retail::{OTHER_PLAYER_SCORE, OTHER_PLAYER_SCORE_TEXT, PLAYER_SCORE, PLAYER_SCORE_TEXT};

    for (bar, text) in [(&PLAYER_SCORE, &PLAYER_SCORE_TEXT), (&OTHER_PLAYER_SCORE, &OTHER_PLAYER_SCORE_TEXT)] {
        let Some(meter) = plan.pieces.iter().find(|p| p.role == Role::Retail(bar)) else { continue };
        let Some(h) = height(meter).filter(|&h| h > 0) else { continue };
        let centre = f32::from(meter.offset.1) + (0.5 - meter.registration[1]) * h as f32 * meter.scale[1];
        let anchor = meter.anchor;
        for score in plan.pieces.iter_mut().filter(|p| p.role == Role::Retail(text) && p.anchor == anchor) {
            let ink_centre = ink_rows(0.5, score.style.map_or(1.0, |t| t.scale));
            score.offset.1 = (centre - ink_centre).round() as i16;
        }
    }
}

// ---- colours ----

/// The shader of a sprite baked in its Halo 3 colours ([`tinted`]):
/// `player_training` draws the texel as it is, its alpha times the HUD's
/// opacity (scalar 40; docs/engine/native-render/ui/native-hud-overlay.md),
/// alpha-blended as Halo 2's other widget shaders.
pub const TINTED_SHADER: &str = "ui\\hud\\shaders\\player_training";

/// A widget's render data (`chdt` `render_data`, the first element): its
/// six colour and six scalar outputs by name, its custom colours (RGB) and
/// scalars, and its second external input.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Render {
    pub colours: [String; 6],
    pub custom: [[u8; 3]; 4],
    pub scalars: [String; 6],
    pub custom_scalars: [f32; 4],
    pub input_b: String,
}

/// The HUD colour set a widget's palette outputs name (`chgd`
/// `hud_globals`, the default set, element 0), by output name
/// (`highlight`, `primary_background`, ...).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Palette(pub std::collections::BTreeMap<String, [u8; 3]>);

/// The colour outputs that name a `hud_globals` colour, and the field each
/// reads: the output `highlight` is the field `highlight_background`,
/// `flash` is `flash_background`; the rest share their names.
const PALETTE: [(&str, &str); 20] = [
    ("primary_background", "primary_background"),
    ("secondary_background", "secondary_background"),
    ("highlight", "highlight_background"),
    ("flash", "flash_background"),
    ("crosshair_normal", "crosshair_normal"),
    ("crosshair_enemy", "crosshair_enemy"),
    ("crosshair_friendly", "crosshair_friendly"),
    ("blip_base", "blip_base"),
    ("blip_self", "blip_self"),
    ("blip_enemy", "blip_enemy"),
    ("blip_neutral", "blip_neutral"),
    ("blip_friend", "blip_friend"),
    ("blip_ping", "blip_ping"),
    ("blip_custom_onscreen", "blip_custom_onscreen"),
    ("blip_custom_offscreen", "blip_custom_offscreen"),
    ("navpt_normal", "navpt_normal"),
    ("navpt_neutral", "navpt_neutral"),
    ("navpt_enemy", "navpt_enemy"),
    ("navpt_dead", "navpt_dead"),
    ("invincible_shield", "invincible_shield"),
];

/// The default HUD colour set of `ui\chud\globals`.
pub fn palette<R: Read + Seek>(m: &mut H3Map<R>) -> Result<Palette> {
    let code = h3_map::FourCc::new("chgd").ok_or_else(|| invalid("chgd"))?;
    let id = m.find_tag("ui\\chud\\globals", code).ok_or_else(|| invalid("no ui\\chud\\globals"))?;
    let tag = m.read_typed(id)?;
    let g = tag.root.block("hud_globals").and_then(|b| b.first()).ok_or_else(|| invalid("chgd: no hud_globals"))?;
    let mut out = std::collections::BTreeMap::new();
    for (output, field) in PALETTE {
        if let Some(b) = g.bytes(field).filter(|b| b.len() == 4) {
            out.insert(output.to_owned(), [b[1], b[2], b[3]]);
        }
    }
    Ok(Palette(out))
}

/// A static widget's colours at rest: the constants its Halo 3 shader
/// takes (`chud_color_output_a`..`d`, `chud_scalar_output_abcd` x), which
/// [`tinted`] bakes into its art.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    /// `chud_crosshair` (the colour `sa` picks) rather than `chud_simple`
    /// or `chud_really_simple`.
    pub crosshair: bool,
    /// Colour outputs a to d, 0 to 1.
    pub colours: [[f32; 3]; 4],
    /// Scalar output a.
    pub sa: f32,
}

/// The colours `p` draws in at rest, for a `simple`, `really_simple` or
/// `crosshair` widget; why not, for another shader or an output only
/// known while playing (an animation's colour, the team's, an input other
/// than `zero` or `one`).
pub fn tint(p: &Piece, palette: &Palette) -> std::result::Result<Tint, String> {
    let crosshair = match p.shader.as_str() {
        "simple" | "really_simple" => false,
        "crosshair" => true,
        s => return Err(format!("shader {s}")),
    };
    let r = &p.render;
    let input = |name: &str| match name {
        "zero" => Ok(0.0),
        "one" => Ok(1.0),
        i => Err(format!("input {i}")),
    };
    let sa = match r.scalars[0].as_str() {
        "external_input_a" => input(&p.input_a)?,
        "external_input_b" => input(&r.input_b)?,
        "custom_scalar_a" => r.custom_scalars[0],
        "custom_scalar_b" => r.custom_scalars[1],
        "custom_scalar_c" => r.custom_scalars[2],
        "custom_scalar_d" => r.custom_scalars[3],
        // A flash plays on an event; at rest it is 0 (S).
        "flash_animation" => 0.0,
        s => return Err(format!("scalar {s}")),
    };
    // The outputs the shader reads: a, b and c for the simple shaders, d
    // too when `sa` is not 0; the crosshair the one `sa` picks.
    let used: &[usize] = if crosshair {
        &[if sa <= -1.0 { 2 } else if sa >= 1.0 { 1 } else { 0 }]
    } else if sa != 0.0 {
        &[0, 1, 2, 3]
    } else {
        &[0, 1, 2]
    };
    let mut colours = [[0.0f32; 3]; 4];
    for &i in used {
        let rgb = match r.colours[i].as_str() {
            "custom_color_a" => r.custom[0],
            "custom_color_b" => r.custom[1],
            "custom_color_c" => r.custom[2],
            "custom_color_d" => r.custom[3],
            n => *palette.0.get(n).ok_or_else(|| format!("colour {n}"))?,
        };
        colours[i] = rgb.map(|c| f32::from(c) / 255.0);
    }
    Ok(Tint { crosshair, colours, sa })
}

/// `rgba` (RGBA8 texels) as Halo 3's shader colours them with `t`, before
/// blending: `chud_simple` and `chud_really_simple` give
/// `(G cA + (1 - G) cB)(1 - sa) + B cC + sa cD`, `chud_crosshair` the
/// colour `sa` picks; the alpha is the texel's (E: the `chud_*` pixel
/// shaders' microcode, docs/games/h3/notes/2026-12-06-hud-evidence.md
/// "The colours"). Halo 2 draws the result through [`TINTED_SHADER`].
pub fn tinted(rgba: &[u8], t: &Tint) -> Vec<u8> {
    let [ca, cb, cc, cd] = t.colours;
    let pick = if t.sa <= -1.0 { 2 } else if t.sa >= 1.0 { 1 } else { 0 };
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.chunks_exact(4) {
        let (g, b) = (f32::from(px[1]) / 255.0, f32::from(px[2]) / 255.0);
        let rgb: [f32; 3] = if t.crosshair {
            t.colours[pick]
        } else {
            std::array::from_fn(|i| (g * ca[i] + (1.0 - g) * cb[i]) * (1.0 - t.sa) + b * cc[i] + t.sa * cd[i])
        };
        out.extend(rgb.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8));
        out.push(px[3]);
    }
    out
}

/// A short stable name for `t`, for the baked bitmap's path.
pub fn tint_name(t: &Tint) -> String {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut s = String::from(if t.crosshair { "x" } else { "s" });
    for c in t.colours {
        for v in c {
            s.push_str(&format!("{:02x}", byte(v)));
        }
    }
    s.push_str(&format!("{:02x}", byte(t.sa.abs())));
    if t.sa < 0.0 {
        s.push('n');
    }
    s
}

/// The shader tag a [`Retail`] widget draws through.
fn retail_shader(r: &Retail) -> TagKey {
    TagKey::new(FourCC(*b"shad"), r.shader.to_owned())
}

/// A sequence of ten fixed-advance sprites, registered to the centre of the ink.
#[derive(Clone, Debug)]
pub struct DigitAtlas {
    /// The imported digit sheet.
    pub key: TagKey,
    /// Vertical registration in fractions of a cell.
    pub registration_y: f32,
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
    /// The shader of a sprite baked in its Halo 3 colours ([`tinted`]):
    /// [`TINTED_SHADER`].
    pub tinted: TagKey,
    /// Native count sprites when the disc font is available.
    pub digits: Option<DigitAtlas>,
}

impl Default for Shaders {
    fn default() -> Self {
        let shad = |p: &str| TagKey::new(FourCC(*b"shad"), p.to_owned());
        Self {
            meter: shad(h1hud::METER_SHADER),
            plain: shad(h1hud::STATIC_SHADER),
            text: shad(h1hud::TEXT_SHADER),
            tinted: shad(TINTED_SHADER),
            digits: None,
        }
    }
}

/// The `nhdt` for `plan`, named for the Halo 3 HUD `source` (its tag path)
/// under `prefix`.
///
/// `ramp(piece, bitmap)` gives a meter piece's bitmap, `bitmap` being the
/// Halo 3 art's key: a Halo 2 `bitm` whose blue channel is the fill order,
/// which the legacy meter shader compares with the input
/// (`h3_assets::ramp`). A meter it gives none for is left out and named in
/// the second result. For a row's backing it gives the art at Halo 3's
/// unfilled alpha ([`backing_texels`]); one it gives none for is left
/// out and named too. For the empty shield's glow it gives a copy of the
/// sprite; none draws the art. For a static piece or a weapon picture it
/// gives the art baked in the piece's Halo 3 colours ([`tinted`]), drawn
/// through [`Shaders::tinted`] as the bitmap's one image. A weapon picture
/// with this independent image gets the [`WEAPON_PICTURE_WIDGET`] name.
/// Without a baked image, the original sprite draws through the plain shader.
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
    let tinted_shader = refs.id(&shaders.tinted);
    let mut widgets = Vec::new();
    let mut texts = Vec::new();
    let mut skipped = Vec::new();
    for p in &plan.pieces {
        if let (Role::Count(i), Some(atlas)) = (p.role, &shaders.digits)
            && p.registration == [0.5; 2]
        {
            let cells = match i {
                input::RESERVE_COUNT | input::LOADED_COUNT | input::BATTERY_COUNT => 4,
                _ => 2,
            };
            // Undo the text rectangle adjustment. Sprites have their own ink registration.
            let ink = text_ink(p.registration[1], p.style.map_or(1.0, |t| t.scale));
            let offset = (p.offset.0, p.offset.1.saturating_add(ink));
            for place in 0..cells {
                widgets.push(h1hud::Widget {
                    name: p.name.clone(),
                    inputs: [i, 0, 0, 0],
                    state: p.state,
                    anchor: p.anchor,
                    flags: p.fit,
                    bitmap: refs.id(&atlas.key),
                    shader: tinted_shader,
                    sequence: 0,
                    offset,
                    registration: [0.5, atlas.registration_y],
                    special: tags::hud_digit::centred(place, cells),
                    scale: p.scale,
                });
            }
            continue;
        }
        let text = match p.role {
            Role::Count(i) => Some(([i, 0, 0, 0], h1hud::TEXT_NUMBER, text_shader, h1hud::TEXT_INPUT1)),
            Role::Retail(r) => match r.kind {
                RetailKind::Text(string, flags) => Some((r.inputs, flags, refs.id(&retail_shader(r)), string)),
                _ => None,
            },
            _ => None,
        };
        if let Some((inputs, flags, shader, string)) = text {
            texts.push(h1hud::TextWidget {
                name: p.name.clone(),
                inputs,
                state: p.state,
                anchor: p.anchor,
                flags: flags | p.fit,
                shader,
                string,
                justification: p.justify,
                offset: p.offset,
                font: p.style.map_or(h1hud::TEXT_FONT, |t| t.font),
                scale: p.style.map(|t| t.scale),
            });
            continue;
        }
        let own = crate::objects::h3_key(m, p.bitmap.ok_or_else(|| invalid(format!("{}: no bitmap", p.name)))?, prefix)?;
        let mut special = 0;
        let mut sequence = p.sequence.min(i8::MAX as u8) as i8;
        let mut name = p.name.as_str();
        let (inputs, shader, bitmap) = match p.role {
            Role::Static | Role::WeaponPicture | Role::Count(_) => match ramp(p, &own) {
                Some(t) => {
                    sequence = 0;
                    if p.role == Role::WeaponPicture {
                        name = WEAPON_PICTURE_WIDGET;
                    }
                    ([0; 4], tinted_shader, t)
                }
                // The converted bitmap would draw the whole sprite for a half.
                None if p.half.is_some() => {
                    skipped.push(format!("{}: no baked {} half of the crosshair for dual wielding", p.name, p.half.map_or("", Half::word)));
                    continue;
                }
                None => ([0; 4], plain, own),
            },
            Role::Meter(_) | Role::Retail(Retail { kind: RetailKind::Meter, .. }) => {
                let Some(r) = ramp(p, &own) else {
                    skipped.push(format!("{}: no ramp bitmap for the meter", p.name));
                    continue;
                };
                // The source sequence picked a sprite in the atlas. The
                // derived ramp has one sequence, even for sprite 11.
                sequence = 0;
                match p.role {
                    Role::Retail(x) => {
                        special = x.special;
                        (x.inputs, refs.id(&retail_shader(x)), r)
                    }
                    Role::Meter(i) => ([i, 0, 0, 0], meter, r),
                    _ => unreachable!(),
                }
            }
            // A row's backing: the derived bitmap of Halo 3's unfilled
            // meter ([`backing_texels`]), one image.
            Role::Retail(x) if x.kind == RetailKind::Backing => {
                let Some(b) = ramp(p, &own) else {
                    skipped.push(format!("{}: no backing bitmap for the row", p.name));
                    continue;
                };
                sequence = 0;
                special = x.special;
                (x.inputs, refs.id(&retail_shader(x)), b)
            }
            Role::Retail(x) => {
                special = x.special;
                (x.inputs, refs.id(&retail_shader(x)), own)
            }
            // The empty shield's glow: Halo 3's art as it is (its alpha is
            // the glow), coloured and shown by the walk ([`GLOW_SPECIAL`]);
            // the sprite's own copy when `ramp` gives one, else the art.
            Role::Glow => {
                special = GLOW_SPECIAL;
                let shader = refs.id(&TagKey::new(FourCC(*b"shad"), GLOW_SHADER.to_owned()));
                let art = match ramp(p, &own) {
                    Some(copy) => {
                        sequence = 0;
                        copy
                    }
                    None => own,
                };
                ([input::SHIELD, h1_convert::health_hud::INPUT_CLOCK, 0, 0], shader, art)
            }
        };
        widgets.push(h1hud::Widget {
            name: name.to_owned(),
            inputs,
            state: p.state,
            anchor: p.anchor,
            flags: p.flags | p.fit,
            bitmap: refs.id(&bitmap),
            shader,
            sequence,
            offset: p.offset,
            registration: p.registration,
            special,
            scale: p.scale,
        });
    }
    // The damage glow's marker: never laid out (the walk hides its
    // special type), so its bitmap and shader are the first widget's.
    if plan.damage_glow
        && let Some(first) = widgets.first()
    {
        let (bitmap, shader) = (first.bitmap, first.shader);
        widgets.push(h1hud::Widget {
            name: "damage_glow".to_owned(),
            inputs: [0; 4],
            state: h1hud::STATE,
            anchor: Anchor::TopLeft,
            flags: 0,
            bitmap,
            shader,
            sequence: 0,
            offset: (0, 0),
            registration: [0.0; 2],
            special: DAMAGE_GLOW_SPECIAL,
            scale: [1.0; 2],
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
