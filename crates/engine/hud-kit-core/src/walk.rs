//! The engine's HUD walk over one definition (`nhdt`), computed from the
//! definition's bytes and the HUD state the game keeps for a player
//! (docs/engine/native-render/ui/native-hud-overlay.md, "The walk in Rust").
//!
//! (Code, `h2 disasm`.) The walk `0x0013a532` asks `0x0013a050` for four
//! state words and the weapon record, then goes through the definition's
//! screen-effect widgets (`+0x20`, `0x50` bytes each), bitmap widgets
//! (`+0x08`, `0x64`) and text widgets (`+0x10`, `0x54`), in that order.
//! Each widget passes the gate `0x0013ac87`, takes its four inputs from
//! `0x0013ad48` and is drawn by `0x0022b8e2`, `0x0022aff1` or
//! `0x0022aa16`. Every function here is one of those, in the original's
//! operation order, so a value here has the bits the guest's has:
//!
//! | Here | Guest |
//! |---|---|
//! | [`state_words`] | `0x0013a050` |
//! | [`gate`] | `0x0013ac87` |
//! | [`inputs`] | `0x0013ad48` |
//! | [`mode`] | `0x0013a690` |
//! | [`anchor_point`] | `0x001396c7` (corners and the centre) |
//! | [`sprite`] | `0x0022ae21` |
//! | [`bitmap_widget`] | `0x0022aff1` |
//! | [`emblem_player`], [`Emblem`] | `0x001392c5`, `0x001392f8` (the emblem types) |
//! | [`vertices`] | `0x0022a664`, up to its state setup |
//! | [`screen_widget`] | `0x0022b8e2` |
//! | [`text_widget`] | `0x0022aa16`, up to its string |
//! | [`shown`] | `0x0013a532` |
//! | [`definitions`] | `0x001394b9` |
//!
//! One step is ours, with no guest counterpart: [`digit_sprite`], the
//! sprite of a digit widget (`tags::hud_digit`), which [`bitmap_widget`]
//! takes in place of the sequence's first sprite.
//!
//! Guest-free: the caller reads the record, the definition and the
//! bitmap tag (`scene_extract::hud`) and applies the writes a draw lists.

use crate::Mode;
use crate::records::{bitmap as bf, text as tf};
pub use crate::records::{BITMAP_SIZE, TEXT_SIZE};

/// Widget sizes in a definition's blocks.
pub const SCREEN_SIZE: usize = 0x50;
/// The bytes of the HUD state record the walk reads.
pub const RECORD_SIZE: usize = 0x280;

/// The globals a widget draw writes: the four shader inputs
/// (`hud_input1`..`4`), three colours, and the bitmap and image the
/// shader quad binds.
pub mod global {
    pub const BITMAP: u32 = 0x004e_6978;
    pub const IMAGE: u32 = 0x004e_697c;
    pub const INPUTS: u32 = 0x004e_6980;
    pub const COLOUR_A: u32 = 0x004e_6990;
    pub const COLOUR_B: u32 = 0x004e_699c;
    pub const COLOUR_C: u32 = 0x004e_69a8;
    /// The colour slots of the HUD's lighting record `0x005021d0`
    /// (`+0x64`, four packed `0x00RRGGBB` words) and the word holding its
    /// count byte (`+0x74`), which `0x001392f8` fills for an emblem.
    pub const EMBLEM_COLOURS: u32 = 0x0050_2234;
    pub const EMBLEM_COUNT: u32 = 0x0050_2244;
    /// Offsets in the UI globals (`[0x00510c4c]`): the emblem's player
    /// (`0x001392c5`) and its appearance's copy (`0x001392f8`), which the
    /// shader's provider reads (`0x0022adef`).
    pub const UI_EMBLEM_PLAYER: u32 = 0x1b4;
    pub const UI_EMBLEM_VALUES: u32 = 0x1c0;
}

/// Why the walk does not give a widget's draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Bytes the walk needs did not read.
    Read,
    /// Special types 1 and 2 set a player's emblem up (`0x001392c5`):
    /// the record names a player whose [`Emblem`] was not given.
    Emblem,
    /// An anchor past the centre is a projected point.
    Anchor,
    /// The widget's effects read an input the callback computes by a call.
    Effect,
    /// A digit widget ([`digit_sprite`]) whose sequence has no sprite for
    /// the digit it draws.
    Digit,
}

impl Refusal {
    /// The refusal's part of a counter's name.
    pub fn cause(self) -> &'static str {
        match self {
            Refusal::Read => "read",
            Refusal::Emblem => "emblem",
            Refusal::Anchor => "anchor",
            Refusal::Effect => "effect",
            Refusal::Digit => "digit",
        }
    }
}

fn u8_at(b: &[u8], o: usize) -> u8 {
    b[o]
}
fn u16_at(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
fn i16_at(b: &[u8], o: usize) -> i16 {
    u16_at(b, o) as i16
}
fn u32_at(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// The bitmap datum in either a bitmap widget or a screen effect.
/// Both the live reader and the layout pass use the same widget bytes.
pub fn bitmap_tag(widget: &[u8]) -> Result<u32, Refusal> {
    let at = bf::BITMAP + 4;
    let bytes = widget.get(at..).and_then(|b| b.first_chunk()).ok_or(Refusal::Read)?;
    Ok(u32::from_le_bytes(*bytes))
}

fn f32_at(b: &[u8], o: usize) -> f32 {
    f32::from_bits(u32_at(b, o))
}

/// What the walk reads outside the record and the definition.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Session {
    /// `0x0022acb4` for the player: the user's unit record byte `+0x88`
    /// is 1 or 3.
    pub user_state: bool,
    /// The game engine's kind (`[[0x004e6948] + 8]`).
    pub engine: u32,
    /// The flash clock's count and scale (`[0x00510c54] + 8`, `+ 4`).
    pub clock: (i32, f32),
    /// `0x001392a9` for the player: `[0x004e69c0 + 4 * player]`, or 1.
    pub player_value: f32,
    /// The player's UI record value (`[0x00510c4c] + player * 0x6c + 0x28`).
    pub user_value: f32,
    /// The magnification the camera uses for the player at the unit's
    /// current zoom level (`0x0018_7130` over `0x000c8880`'s level value;
    /// `sim_objects::hud_aux::zoom_of`): 1 unzoomed or with no unit.
    pub zoom: f32,
}

/// The four state words and the weapon record `0x0013a050` gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Words {
    /// The weapon record's offset in the HUD record, by the walk's slot.
    pub weapon: Option<usize>,
    pub a: u16,
    pub b: u16,
    pub c: u16,
    pub d: u16,
}

fn bit(on: bool, mask: u16) -> u16 {
    if on { mask } else { 0 }
}

/// `0x0013a050`: the walk's state words for `slot` (the walk's third
/// argument: 1 to 4 pick a weapon record) from the HUD `record`.
pub fn state_words(record: &[u8], slot: u32, session: &Session) -> Option<Words> {
    if record.len() < RECORD_SIZE {
        return None;
    }
    let weapon = match slot {
        1 => Some(0x88),
        2 => Some(0xc0),
        3 => Some(0xf8),
        4 => Some(0x50),
        _ => None,
    };
    let flag = |o: usize| u8_at(record, o) != 0;
    let grenade = i16_at(record, 0x36);
    let zoom = i16_at(record, 0x3c);
    let a = 1
        | bit(grenade == -1, 0x2)
        | bit(grenade == 0, 0x4)
        | bit(grenade == 1, 0x8)
        | bit(flag(0x30), 0x10)
        | bit(flag(0x31), 0x20)
        | bit(zoom == -1, 0x40)
        | bit(zoom == 0, 0x80)
        | bit(zoom == 1, 0x100)
        | bit(flag(0x32), 0x200)
        | bit(flag(0x3e), 0x400)
        | bit(flag(0x3f), 0x800)
        | bit(flag(0x40), 0x1000)
        | bit(session.user_state, 0x2000);
    let unit = u8_at(record, 0x4c);
    let b = bit(unit & 1 != 0, 0x1)
        | bit(unit & 8 != 0, 0x2)
        | bit(unit & 0x10 != 0, 0x4)
        | bit(unit & 4 != 0, 0x8)
        | bit(unit & 2 != 0, 0x10);
    let mut c = bit(slot == 1, 0x1) | bit(slot == 2, 0x2) | bit(slot == 3, 0x4);
    if let Some(w) = weapon {
        let word = |o: usize| i16_at(record, w + o);
        c |= bit(u8_at(record, w + 0x20) != 0, 0x40);
        if word(0x0a) != 0 && word(0x06) == 0 && word(0x0c) != 0 && word(0x08) == 0 {
            c |= 0x80;
        }
        // `comiss; jb` skips: an unordered compare skips too.
        if f32_at(record, w + 0x10) >= 1.0 {
            c |= 0x80;
        }
        c |= bit(u8_at(record, w + 0x24) != 0, 0x100)
            | bit(u8_at(record, w + 0x25) != 0, 0x200)
            | bit(u8_at(record, w + 0x26) != 0, 0x400);
    }
    let team = session.engine == 2;
    let d = bit(u8_at(record, 0x131) == 0, 0x1)
        | bit(u8_at(record, 0x131) == 1, 0x2)
        | bit(team && !flag(0x132), 0x4)
        | bit(team && flag(0x132), 0x8)
        | bit(flag(0x133), 0x10)
        | bit(!flag(0x133), 0x20)
        | bit(flag(0x174), 0x40)
        | bit(!flag(0x174), 0x80)
        | bit(flag(0x1d0), 0x100)
        | bit(!flag(0x1d0), 0x200)
        | bit(flag(0x21c), 0x400)
        | bit(flag(0x224), 0x800);
    Some(Words { weapon, a, b, c, d })
}

/// `0x0013ac87` on a widget's 20 state bytes (`+0x08`): shown when no
/// hide word (the second four) meets its state word and a show word (the
/// first four) does. With a weapon record, word C's bits `0x08`, `0x10`
/// and `0x20` come from the widget's threshold bytes (`+0x10`..`+0x12` of
/// the state) against the record's `+0x10`, `+0x06` and `+0x08`.
pub fn gate(state: &[u8], words: &Words, record: &[u8]) -> bool {
    let mut c = words.c;
    if let Some(w) = words.weapon {
        let mut set = |mask: u16, on: bool| c = if on { c | mask } else { c & !mask };
        // `comiss; jbe` clears: an unordered compare clears too.
        set(0x08, f32::from(state[0x10]) > f32_at(record, w + 0x10));
        set(0x10, i16_at(record, w + 6) < i16::from(state[0x11]));
        set(0x20, i16_at(record, w + 8) < i16::from(state[0x12]));
    }
    let given = [words.a, words.b, c, words.d];
    let any = |base: usize| (0..4).any(|i| u16_at(state, base + 2 * i) & given[i] != 0);
    any(0) && !any(8)
}

/// The input byte of the held weapon's current zoom magnification
/// ([`Session::zoom`]): free in Halo 2's table (past the charge, `0x2a`).
/// Halo 2's own definitions never use it; a text widget on it shows the
/// number ([`zoom_text`]).
pub const ZOOM_INPUT: u8 = 0x2b;

/// Bitmap special type for a legacy vitality meter with an empty-state
/// warning. The first input remains its fill, the second is the HUD clock.
/// Clear of the digit bits (`0x0100`, `0x0200`, `tags::hud_digit`) and of
/// the dual reticle halves `0x0400` and `0x0401`
/// (`h1_contract::hud::RETICLE_LEFT`, `RETICLE_RIGHT`).
pub const DEPLETION_METER: u16 = 0x0800;

/// The HUD input a converted reticle reads in its fourth input byte to
/// follow the aim target: `0x12`, the unit's "autoaimed" (record `+0x20`
/// at 1 or more, [`inputs`]), the input Halo 2's own crosshairs turn red
/// on.
pub const TARGET_INPUT: u8 = 0x12;

/// Bitmap special type of a reticle copy drawn only while the aim is on
/// a target ([`on_target`]), in [`TARGET_COLOUR`].
pub const TARGET_RETICLE: u16 = 0x0801;

/// Bitmap special type of a reticle drawn only while the aim is not on a
/// target: the at-rest sprite a [`TARGET_RETICLE`] copy stands in for.
pub const REST_RETICLE: u16 = 0x0802;

/// Bitmap special type of a reticle drawn always and turned
/// [`TARGET_COLOUR`] on a target.
pub const FOLLOW_RETICLE: u16 = 0x0803;

/// A scope sprite whose outermost texels continue to the edge of the view.
pub const SCOPE_BORDER: u16 = 0x0804;

/// Bitmap special type of a legacy meter whose colour follows its level
/// ([`vitality_colour`]): the health meter a build adds to a player's HUD
/// (`workspace::sandbox_health`). The first input is its fill, the second
/// the HUD clock.
pub const VITALITY_METER: u16 = 0x0805;

/// Bitmap special type of a widget laid on a [`DEPLETION_METER`]: its
/// frame. The first input is the meter's fill and the second the HUD
/// clock, as the meter's are; its shader is given neither. While the meter
/// is empty its colours move to [`WARNING_PEAK`] and back
/// ([`frame_warning`]).
pub const DEPLETION_FRAME: u16 = 0x0806;

/// Bitmap special type of a [`VITALITY_METER`] on a HUD whose shield is the
/// layered meter (special type 5): it is drawn in that meter's own colour
/// for the user's state ([`shield_layer_colours`]) and warns in that HUD's
/// red ([`LAYERED_DANGER`]).
pub const LAYERED_VITALITY_METER: u16 = 0x0807;

/// At or under this fill a [`VITALITY_METER`] is drawn in
/// [`CAUTION_COLOUR`]: half, four of its eight segments.
pub const VITALITY_CAUTION: f32 = 0.5;

/// At or under this fill a [`VITALITY_METER`] flashes red as an empty
/// [`DEPLETION_METER`] does: a quarter, two of its eight segments.
pub const VITALITY_DANGER: f32 = 0.25;

/// The colour of a [`VITALITY_METER`] at or under [`VITALITY_CAUTION`],
/// ARGB: Halo 2's HUD warning yellow (V `shared.map`:
/// `ui\hud\shaders\dashlight_yellow`, colour 3, `#fee181`).
pub const CAUTION_COLOUR: u32 = 0xfffe_e181;

/// The dual reticle's halves (`h1_contract::hud::RETICLE_LEFT`,
/// `RETICLE_RIGHT`): converted reticles too, which keep their special
/// type for the crop.
pub const RETICLE_HALVES: [u16; 2] = [0x0400, 0x0401];

/// The colour a converted reticle takes on a target, ARGB: Halo 3's enemy
/// crosshair red (`ui\chud\globals` `crosshair_enemy`, `#f60606`).
pub const TARGET_COLOUR: u32 = 0xfff6_0606;

fn special(widget: &[u8]) -> Option<u16> {
    widget.get(0x60..0x62).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

/// Whether the aim is on a target for bitmap widget `widget` (drawn with
/// `inputs`): its fourth input byte is [`TARGET_INPUT`] and that input
/// reads 1 or more. Says nothing of whether the widget is a reticle.
pub fn on_target(widget: &[u8], inputs: &[f32; 4]) -> bool {
    widget.get(7) == Some(&TARGET_INPUT) && inputs[3] >= 1.0
}

/// The colour a converted reticle takes while on a target
/// ([`TARGET_COLOUR`]); it replaces any seam colour. Only a widget the
/// build marked both ways: [`TARGET_INPUT`] in its fourth input and a
/// reticle special type ([`TARGET_RETICLE`], [`FOLLOW_RETICLE`],
/// [`RETICLE_HALVES`]). A stock widget that reads `0x12` with any other
/// special type keeps its own colour.
pub fn target_colour(widget: &[u8], inputs: &[f32; 4]) -> Option<u32> {
    // A depletion glow takes its colour the same way ([`glow_colour`]).
    if special(widget) == Some(DEPLETION_GLOW) {
        return glow_colour(widget, inputs);
    }
    let reticle = special(widget).is_some_and(|s| s == TARGET_RETICLE || s == FOLLOW_RETICLE || RETICLE_HALVES.contains(&s));
    (reticle && on_target(widget, inputs)).then_some(TARGET_COLOUR)
}

/// Whether bitmap widget `widget` is shown for the aim: a
/// [`TARGET_RETICLE`] only on a target, a [`REST_RETICLE`] only off one,
/// a [`DEPLETION_GLOW`] only while its meter is empty, any other widget
/// always.
pub fn target_shown(widget: &[u8], inputs: &[f32; 4]) -> bool {
    match special(widget) {
        Some(TARGET_RETICLE) => on_target(widget, inputs),
        Some(REST_RETICLE) => !on_target(widget, inputs),
        Some(DEPLETION_GLOW) => empty(inputs),
        // A HUD's damage glow marker: the HUD draw finds it, the walk never
        // lays it out (`crate::damage_glow`).
        Some(crate::damage_glow::SPECIAL) => false,
        _ => true,
    }
}

/// Bitmap special type of a glow around an empty meter: shown only while
/// its first input (the meter's fill) is empty ([`target_shown`]), the
/// second the HUD clock; its shader is given neither. It draws its
/// texels' alpha in [`GLOW_COLOUR`], scaled from [`GLOW_REST`] to 1 on
/// the warning flash ([`glow_colour`]), through a shader whose colour
/// [`target_colour`] sets (`widget_gradient_flash`). Clear of the run
/// from [`DEPLETION_METER`] up.
pub const DEPLETION_GLOW: u16 = 0x0810;

/// The colour of a [`DEPLETION_GLOW`], RGB: Halo 3's shield glow
/// (V `ui\chud\spartan`, `shield_meter`, widget `flahsy`: custom colour
/// a, `#ff1111`, on all its colour outputs).
pub const GLOW_COLOUR: u32 = 0x00ff_1111;

/// How much of its texels' alpha a [`DEPLETION_GLOW`] keeps at the
/// flash's rest: Halo 3's `flahsy` (`chud_meter`'s unfilled alpha
/// `(1 - flash) * d + flash * c`, scalar d 0.1, c 1).
pub const GLOW_REST: f32 = 0.1;

/// The colour of a [`DEPLETION_GLOW`] while its meter is empty, ARGB: the
/// RGB is [`GLOW_COLOUR`], the alpha what of the texels' alpha it keeps,
/// from [`GLOW_REST`] at the flash's rest to 1 at its peak
/// ([`warning_strength`]).
pub fn glow_colour(widget: &[u8], inputs: &[f32; 4]) -> Option<u32> {
    if special(widget) != Some(DEPLETION_GLOW) || !empty(inputs) {
        return None;
    }
    let kept = GLOW_REST + (1.0 - GLOW_REST) * warning_strength(inputs[1]);
    Some((((kept * 255.0).round() as u32).min(255) << 24) | GLOW_COLOUR)
}

/// The colour an empty meter rests at between flashes, RGB: Halo 3's shield
/// meter past its fill (V `ui\chud\spartan`, `shield_meter`, widget
/// `meter`: colour output d, its custom colour b, `#032037`).
pub const WARNING_REST: u32 = 0x0003_2037;

/// The colour of a warning flash at its peak, RGB: Halo 3's `flash`
/// (V `ui\chud\globals`, `#f02525`), colour output e of the shield
/// meter and of its border.
pub const WARNING_PEAK: u32 = 0x00f0_2525;

/// Seconds a warning flash takes from rest to peak, and as long back: Halo
/// 3's `ui\chud\animations\shields_out` (V: its flash track runs 0 to 1
/// in 150 ms and loops there and back).
pub const WARNING_RISE: f32 = 0.15;

/// What a low [`VITALITY_METER`] rests at between flashes, RGB: a dim
/// [`WARNING_PEAK`], so its lit segments stay red.
pub const DANGER_REST: u32 = 0x0060_2525;

/// The rest and peak of a low [`LAYERED_VITALITY_METER`], RGB: the flash
/// pair of Halo 2's own HUD (V `shared.map`:
/// `ui\hud\shaders\widget_gradient_flash`, `#910000` and `#ff0000`;
/// the shield mask's `widget_flash_red_pulse` peaks at the same red).
pub const LAYERED_DANGER: (u32, u32) = (0x0091_0000, 0x00ff_0000);

/// Whether a meter's fill (its first input) reads as none at all.
fn empty(inputs: &[f32; 4]) -> bool {
    inputs[0].is_finite() && inputs[0] <= 0.0
}

/// How far a warning flash is from rest (0) to peak (1), `clock` seconds
/// on the HUD clock: up in [`WARNING_RISE`], down in as long, again.
pub fn warning_strength(clock: f32) -> f32 {
    if !clock.is_finite() {
        return 0.0;
    }
    let turn = (clock / WARNING_RISE).rem_euclid(2.0);
    if turn > 1.0 { 2.0 - turn } else { turn }
}

/// The opaque colour `by` of the way from `from` to `to` (both RGB).
fn mix(from: u32, to: u32, by: f32) -> u32 {
    let channel = |shift: u32| {
        let (a, b) = (((from >> shift) & 0xff) as f32, ((to >> shift) & 0xff) as f32);
        ((a + (b - a) * by).round() as u32).min(255) << shift
    };
    0xff00_0000 | channel(16) | channel(8) | channel(0)
}

/// The colour of an empty [`DEPLETION_METER`], which [`bitmap_widget`]
/// draws whole: from [`WARNING_REST`] to [`WARNING_PEAK`] and back.
/// Read the displayed inputs so a held HUD value and split-screen players
/// each get the warning for their own meter.
pub fn depletion_colour(widget: &[u8], inputs: &[f32; 4]) -> Option<u32> {
    if special(widget) != Some(DEPLETION_METER) || !empty(inputs) {
        return None;
    }
    Some(mix(WARNING_REST, WARNING_PEAK, warning_strength(inputs[1])))
}

/// What a [`DEPLETION_FRAME`] moves to while its meter is empty, ARGB: the
/// RGB is [`WARNING_PEAK`] and the alpha how far its own colours are moved
/// to it (255 all the way).
pub fn frame_warning(widget: &[u8], inputs: &[f32; 4]) -> Option<u32> {
    if special(widget) != Some(DEPLETION_FRAME) || !empty(inputs) {
        return None;
    }
    let by = (warning_strength(inputs[1]) * 255.0).round() as u32;
    Some((by.min(255) << 24) | WARNING_PEAK)
}

/// The second and third colours of the layered shield meter's first layer
/// (`0x0022aff1`, special type 5), RGB: the Elite's for a user in its
/// state, else the Master Chief's.
pub fn shield_layer_colours(user_state: bool) -> (u32, u32) {
    if user_state { (0x0045_059a, 0x009c_46c1) } else { (0x0000_55aa, 0x0000_78f0) }
}

/// The colour a vitality meter takes for its fill (`inputs[0]`; the HUD
/// clock is `inputs[1]`), ARGB.
///
/// | Fill | [`VITALITY_METER`] | [`LAYERED_VITALITY_METER`] |
/// |---|---|---|
/// | above [`VITALITY_CAUTION`] | none: the shader's own | the layered shield meter's for `user_state` |
/// | down to [`VITALITY_DANGER`] | [`CAUTION_COLOUR`] | [`CAUTION_COLOUR`] |
/// | at or under it | [`DANGER_REST`] to [`WARNING_PEAK`] | [`LAYERED_DANGER`] |
///
/// The low colours flash as an empty [`DEPLETION_METER`] does
/// ([`warning_strength`]). Any other widget, and a fill that is not a
/// number, has none.
pub fn vitality_colour(widget: &[u8], inputs: &[f32; 4], user_state: bool) -> Option<u32> {
    let layered = match special(widget) {
        Some(VITALITY_METER) => false,
        Some(LAYERED_VITALITY_METER) => true,
        _ => return None,
    };
    let fill = inputs[0];
    if !fill.is_finite() {
        return None;
    }
    if fill > VITALITY_CAUTION {
        return layered.then(|| 0xff00_0000 | shield_layer_colours(user_state).1);
    }
    if fill > VITALITY_DANGER {
        return Some(CAUTION_COLOUR);
    }
    let (rest, peak) = if layered { LAYERED_DANGER } else { (DANGER_REST, WARNING_PEAK) };
    Some(mix(rest, peak, warning_strength(inputs[1])))
}

/// `0x0013ad48`: a widget's four inputs from its four input bytes. The
/// bytes `0x28` to `0x2a` are answered at the HUD's override seam
/// (`render_bridge::native_hud`: grenade slots, charge), [`ZOOM_INPUT`]
/// here.
pub fn inputs(bytes: &[u8], record: &[u8], weapon: Option<usize>, session: &Session) -> [f32; 4] {
    let clock = || session.clock.0 as f32 * session.clock.1;
    let with = |f: &dyn Fn(usize) -> f32| weapon.map_or(0.0, f);
    std::array::from_fn(|i| match bytes[i] {
        1 => 1.0,
        2 => clock(),
        3 => session.player_value,
        0x10 => f32_at(record, 0x2c),
        0x11 => f32_at(record, 0x28),
        // `comiss; jb` gives 0: an unordered compare does too.
        0x12 => {
            if f32_at(record, 0x20) >= 1.0 { 1.0 } else { 0.0 }
        }
        0x13 => {
            if u16_at(record, 0x34) == 0 { 1.0 } else { 0.0 }
        }
        0x14 => f32::from(i16_at(record, 0x38)),
        0x15 => f32::from(i16_at(record, 0x3a)),
        0x16 => {
            if 0.2 > f32_at(record, 0x2c) { clock() } else { 0.0 }
        }
        0x18 => 1.0 - f32_at(record, 0x44),
        0x30 => with(&|w| f32::from(i16_at(record, w + 6))),
        0x31 => with(&|w| f32_at(record, w + 0x14)),
        0x32 => with(&|w| 100.0 - f32_at(record, w + 0x10) * 100.0),
        0x33 => with(&|w| f32::from(i16_at(record, w + 8))),
        0x34 => with(&|w| f32_at(record, w + 0x18)),
        0x35 => with(&|w| if u8_at(record, w + 0x20) != 0 { 1.0 } else { 0.0 }),
        0x36 => with(&|w| match i16_at(record, w + 0x0a) {
            0 => 0.0,
            size => f32::from(i16_at(record, w + 6)) / f32::from(size),
        }),
        0x37 => with(&|w| if u8_at(record, w + 0x20) != 0 { clock() } else { 0.0 }),
        0x38 => with(&|w| 1.0 - f32_at(record, w + 0x10)),
        0x39 => with(&|w| f32_at(record, w + 0x28)),
        0x40 => f32_at(record, 0x1cc),
        0x41 => f32_at(record, 0x218),
        0x42 => session.user_value,
        0x43 => f32_at(record, 0x220),
        ZOOM_INPUT => session.zoom,
        _ => 0.0,
    })
}

/// The view the HUD is laid out in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Screen {
    /// The render window (`0x004b9dd0`): top, left, bottom, right.
    pub window: [i16; 4],
    /// The HUD frame (`0x004b9dd8`): top, left, bottom, right.
    pub frame: [i16; 4],
    /// `0x00016a90`: a half-height view counts as a quarter for the
    /// bottom-right anchor.
    pub quarter: bool,
}

/// `0x0013a690`: the screen mode a widget anchored at `anchor` draws in.
pub fn mode(anchor: u16, screen: &Screen) -> Mode {
    let [top, left, bottom, right] = screen.window;
    let (w, h) = (right.wrapping_sub(left), bottom.wrapping_sub(top));
    if w >= 0x280 && h >= 0x1e0 {
        return Mode::Full;
    }
    if w < 0x280 && h < 0x1e0 {
        return Mode::Quarter;
    }
    if screen.quarter && anchor == 3 { Mode::Quarter } else { Mode::Half }
}

/// The CRT's `floor` and `ceil` on a float (`0x0002b460`, `0x0001d6d0`:
/// widened to a double, rounded under the CRT's own control word, stored
/// back as a float).
fn floor(v: f32) -> f32 {
    f64::from(v).floor() as f32
}
fn ceil(v: f32) -> f32 {
    f64::from(v).ceil() as f32
}

/// `0x001396c7`: the point of `anchor` in the HUD frame. 0 to 3 are the
/// frame's corners (top right, top left, bottom left, bottom right); 4 is
/// its centre, with `aim` in place of the centre's y when the view's aim
/// point projects (`scene_extract::hud::aim`), each rounded to a pixel.
pub fn anchor_point(anchor: u16, screen: &Screen, aim: Option<f32>) -> Result<[f32; 2], Refusal> {
    let [top, left, bottom, right] = screen.frame.map(f32::from);
    Ok(match anchor {
        0 => [right, top],
        1 => [left, top],
        2 => [left, bottom],
        3 => [right, bottom],
        4 => {
            // `cdq; sub eax, edx; sar eax, 1`: halved towards zero.
            let half = |a: i16, b: i16| ((i32::from(a) + i32::from(b)) / 2) as f32;
            let [top, left, bottom, right] = screen.frame;
            let x = half(left, right);
            let y = aim.unwrap_or(half(top, bottom));
            [floor(x + 0.5), floor(y + 0.5)]
        }
        _ => return Err(Refusal::Anchor),
    })
}

/// A sequence of a bitmap tag (`+0x40`, `0x3c` bytes each).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sequence {
    /// `+0x20`.
    pub first_image: i16,
    /// `+0x22`.
    pub image_count: i16,
    /// `+0x34`.
    pub sprite_count: i32,
}

/// A sprite of a sequence (`+0x38`, `0x20` bytes each): its image and its
/// bounds in it (left, right, top, bottom, as fractions).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteRecord {
    pub image: i16,
    pub bounds: [f32; 4],
}

/// An image of a bitmap tag (`+0x48`, `0x74` bytes each).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Image {
    pub width: i16,
    pub height: i16,
    /// Flags `+0x0e` bit `0x10`: the shader quad gives its texture
    /// coordinates in texels.
    pub texels: bool,
}

/// The bitmap tag as the sprite pick reads it. `None`: the read failed.
pub trait Bitmap {
    /// `+0x3c`.
    fn sequences(&self) -> Option<i32>;
    /// `+0x44`.
    fn images(&self) -> Option<i32>;
    fn sequence(&self, index: i32) -> Option<Sequence>;
    fn sprite(&self, sequence: i32, index: i32) -> Option<SpriteRecord>;
    fn image(&self, index: i32) -> Option<Image>;
}

/// What a widget draws of its bitmap.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sprite {
    pub image: i32,
    pub width: i32,
    pub height: i32,
    /// Left, right, top, bottom.
    pub bounds: [f32; 4],
}

const WHOLE: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

/// The image a widget's `sequence` names (`0x0022ae21`'s and
/// `0x0022b8e2`'s shared rule): the sequence's first sprite or image, or
/// its second when it has more than one and `second` is set; a bitmap
/// with no sequences gives image 0 for sequence 0. With the sprite's
/// bounds, or the whole image.
fn pick(bitmap: &dyn Bitmap, sequence: i32, second: bool) -> Result<Option<(i32, [f32; 4])>, Refusal> {
    if sequence < 0 {
        return Ok(None);
    }
    let count = bitmap.sequences().ok_or(Refusal::Read)?;
    if sequence >= count {
        let lone = sequence == 0 && count == 0 && bitmap.images().ok_or(Refusal::Read)? > 0;
        return Ok(lone.then_some((0, WHOLE)));
    }
    let s = bitmap.sequence(sequence).ok_or(Refusal::Read)?;
    if s.sprite_count > 0 {
        let which = i32::from(s.sprite_count > 1 && second);
        let sprite = bitmap.sprite(sequence, which).ok_or(Refusal::Read)?;
        return Ok(Some((i32::from(sprite.image), sprite.bounds)));
    }
    if s.image_count <= 0 {
        return Ok(None);
    }
    let which = i32::from(s.image_count > 1 && second);
    Ok(Some((i32::from(s.first_image) + which, WHOLE)))
}

/// `0x0022ae21`: the sprite of `sequence`, with its image's size.
pub fn sprite(bitmap: &dyn Bitmap, sequence: i32, second: bool) -> Result<Option<Sprite>, Refusal> {
    let Some((image, bounds)) = pick(bitmap, sequence, second)? else { return Ok(None) };
    let size = bitmap.image(image).ok_or(Refusal::Read)?;
    Ok(Some(Sprite { image, width: i32::from(size.width), height: i32::from(size.height), bounds }))
}

/// Ours, not the guest's: the sprite of a digit widget (`tags::hud_digit`,
/// docs/engine/native-render/ui/native-hud-overlay.md, "Digit widgets"),
/// whose special type is `special` and whose first input is `value`.
/// `Ok(None)`: not a digit widget. `Ok(Some(None))`: a digit widget that
/// draws nothing at this value. Otherwise sprite `d` of `sequence` for the
/// digit `d`, with its image's size.
pub fn digit_sprite(bitmap: &dyn Bitmap, sequence: i32, special: u16, value: f32) -> Result<Option<Option<Sprite>>, Refusal> {
    let Some((place, pad)) = tags::hud_digit::parse(special) else { return Ok(None) };
    let Some(digit) = tags::hud_digit::digit(value, place, pad) else { return Ok(Some(None)) };
    let s = bitmap.sequence(sequence).ok_or(Refusal::Digit)?;
    if s.sprite_count <= i32::from(digit) {
        return Err(Refusal::Digit);
    }
    let record = bitmap.sprite(sequence, i32::from(digit)).ok_or(Refusal::Read)?;
    let size = bitmap.image(i32::from(record.image)).ok_or(Refusal::Read)?;
    Ok(Some(Some(Sprite { image: i32::from(record.image), width: i32::from(size.width), height: i32::from(size.height), bounds: record.bounds })))
}

/// The basis a widget is laid out on: its point and the two axes its art
/// spans. The widget's effects (`0x0022bcaf`) change it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Basis {
    pub origin: [f32; 2],
    pub x: [f32; 2],
    pub y: [f32; 2],
}

/// A widget's effects: the block `(count, address)`, the widget's inputs
/// (already in the shader inputs, which the effects' functions read) and
/// the basis to change.
pub type Effects<'a> = &'a dyn Fn((u32, u32), &[f32; 4], &mut Basis) -> Result<(), Refusal>;

/// What the special types read outside the record.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Art {
    /// [`Session::user_state`].
    pub user_state: bool,
    /// The player's UI record (`[0x00510c4c] + player * 0x6c`): the
    /// meter's level `+0` and its flash `+4`.
    pub meter: [f32; 2],
    /// The shield meter's colour (`[0x00468710]` points at it), as bits.
    pub shield_colour: [u32; 3],
    /// The list type's second colour (`[0x00468718]` points at it).
    pub list_colour: [u32; 3],
    /// A sprite that replaces the bitmap's own pick (`0x0022ae21`): what a
    /// feature that changes a widget's art gives the draw.
    pub sprite: Option<Sprite>,
    /// The UI globals (`[0x00510c4c]`), whose emblem fields the emblem
    /// types write ([`global::UI_EMBLEM_PLAYER`]).
    pub ui: u32,
    /// The emblem widget's player ([`emblem_player`]), when it names one.
    pub emblem: Option<Emblem>,
}

/// A player's emblem as `0x001392f8` sets it up from the player's record
/// (`[[0x004e8c24] + 0x44] + (datum & 0xffff) * 0x21c`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Emblem {
    /// The player datum it is of.
    pub player: u32,
    /// The player's appearance, `+0x84` of its record: colour indices in
    /// bytes 0 to 3, the emblem's foreground (byte 5), background (6) and
    /// flags (7), which the emblem shader's frames take through the
    /// provider (`0x0022adef`).
    pub appearance: [u32; 4],
    /// The four colours `0x0007f790` gives with no team (`0x001a06a0` on
    /// appearance bytes 0 to 3), each three floats as bits.
    pub colours: [[u32; 3]; 4],
    /// The word at [`global::EMBLEM_COUNT`] before the draw: its low byte
    /// is the count.
    pub count_word: u32,
}

/// The emblem widget `w`'s player (`0x0022b5af`, `0x0022b599`): special
/// type 1 the record's `+0x188`, type 2 its `+0x1d4`, a player datum
/// (`-1`: none). `None`: not an emblem type, or the bytes are short.
pub fn emblem_player(w: &[u8], record: &[u8]) -> Option<u32> {
    if w.len() < BITMAP_SIZE || record.len() < RECORD_SIZE {
        return None;
    }
    match u16_at(w, 0x60) {
        1 => Some(u32_at(record, 0x188)),
        2 => Some(u32_at(record, 0x1d4)),
        _ => None,
    }
}

/// `0x001392c5` for player `datum`: the UI's emblem player, then, for a
/// player, `0x001392f8`'s colour slots packed by `0x00131ed0`, the count
/// 4, and the appearance's copy, in that order.
fn emblem_writes(writes: &mut Vec<(u32, u32)>, datum: u32, art: &Art) -> Result<(), Refusal> {
    writes.push((art.ui.wrapping_add(global::UI_EMBLEM_PLAYER), datum));
    if datum == u32::MAX {
        return Ok(());
    }
    let emblem = art.emblem.filter(|e| e.player == datum).ok_or(Refusal::Emblem)?;
    for (i, colour) in emblem.colours.iter().enumerate() {
        writes.push((global::EMBLEM_COLOURS + 4 * i as u32, tags_material::pack_colour(colour.map(f32::from_bits))));
    }
    writes.push((global::EMBLEM_COUNT, (emblem.count_word & !0xff) | 4));
    let values = art.ui.wrapping_add(global::UI_EMBLEM_VALUES);
    writes.extend(emblem.appearance.iter().enumerate().map(|(i, &w)| (values + 4 * i as u32, w)));
    Ok(())
}

/// One call of the shader quad `0x0022a664`.
#[derive(Clone, Debug, PartialEq)]
pub struct Quad {
    /// The globals written since the last quad, as (address, word).
    pub writes: Vec<(u32, u32)>,
    /// Top left, top right, bottom right, bottom left.
    pub corners: [[f32; 2]; 4],
    /// Left, right, top, bottom of the image.
    pub bounds: [f32; 4],
}

/// A bitmap widget's draw.
#[derive(Clone, Debug, PartialEq)]
pub struct BitmapDraw {
    pub anchor: u16,
    /// The anchor's point, before the widget's offset: what the group's
    /// fit is taken at (`canvas_fit::anchor_fit`).
    pub point: [f32; 2],
    pub bitmap: u32,
    pub shader: u32,
    pub sprite: Sprite,
    pub quads: Vec<Quad>,
    /// Globals written after the last quad's.
    pub writes: Vec<(u32, u32)>,
}

/// `0x00131bb0`: a packed colour's red, green and blue as floats.
fn rgb(colour: u32) -> [u32; 3] {
    const SCALE: f32 = f32::from_bits(0x3b80_8081);
    [16, 8, 0].map(|shift| (((colour >> shift) & 0xff) as f32 * SCALE).to_bits())
}

fn write3(writes: &mut Vec<(u32, u32)>, at: u32, words: [u32; 3]) {
    writes.extend(words.into_iter().enumerate().map(|(i, w)| (at + 4 * i as u32, w)));
}

/// `v` held to 0..1 as the meter's compares do (a NaN passes).
#[allow(clippy::manual_clamp)]
fn unit(v: f32) -> f32 {
    if 0.0 > v {
        0.0
    } else if v > 1.0 {
        1.0
    } else {
        v
    }
}

/// `0x0022aff1`: the bitmap widget `w` drawn with `inputs`. `Ok(None)`:
/// the widget draws nothing (no bitmap, shader or image).
#[allow(clippy::too_many_arguments)]
pub fn bitmap_widget(
    w: &[u8],
    inputs: &[f32; 4],
    record: &[u8],
    screen: &Screen,
    aim: Option<f32>,
    bitmap: &dyn Bitmap,
    art: &Art,
    effects: Effects<'_>,
) -> Result<Option<BitmapDraw>, Refusal> {
    if w.len() < BITMAP_SIZE || record.len() < RECORD_SIZE {
        return Err(Refusal::Read);
    }
    let anchor = u16_at(w, 0x1c);
    let mode = mode(anchor, screen).index();
    let (tag, shader) = (bitmap_tag(w)?, u32_at(w, bf::SHADER + 4));
    if tag == u32::MAX || shader == u32::MAX {
        return Ok(None);
    }
    let sequence = i32::from(w[bf::SEQUENCES + mode] as i8);
    let sprite = match art.sprite {
        Some(given) => given,
        None => match digit_sprite(bitmap, sequence, u16_at(w, bf::SPECIAL), inputs[0])? {
            Some(Some(digit)) => digit,
            Some(None) => return Ok(None),
            None => match sprite(bitmap, sequence, art.user_state)? {
                Some(picked) => picked,
                None => return Ok(None),
            },
        },
    };
    let point = anchor_point(anchor, screen, aim)?;
    let [mut left, mut right, mut top, mut bottom] = sprite.bounds;
    let offset = 0x34 + 4 * mode;
    let origin = [f32::from(i16_at(w, offset)) + point[0], f32::from(i16_at(w, offset + 2)) + point[1]];
    let registration = 0x40 + 8 * mode;
    let reg_x = (right - left) * f32_at(w, registration) + left;
    let reg_y = (bottom - top) * f32_at(w, registration + 4) + top;
    let mut pending: Vec<(u32, u32)> = inputs.iter().enumerate().map(|(i, v)| (global::INPUTS + 4 * i as u32, v.to_bits())).collect();
    // An empty depletion meter is drawn whole, in its warning colour
    // ([`depletion_colour`]). Its frame reads the meter's inputs, which its
    // shader is not given.
    match u16_at(w, 0x60) {
        DEPLETION_METER if empty(inputs) => pending[0].1 = 1.0f32.to_bits(),
        DEPLETION_FRAME | DEPLETION_GLOW => {
            pending[0].1 = 0;
            pending[1].1 = 0;
        }
        _ => {}
    }
    let mut basis = Basis { origin, x: [1.0, 0.0], y: [0.0, 1.0] };
    effects((u32_at(w, 0x58), u32_at(w, 0x5c)), inputs, &mut basis)?;
    let (height, width) = (sprite.height as f32, sprite.width as f32);
    // Apply the advance in local space so widget scale and rotation also fit the spacing.
    let shift = tags::hud_digit::centre_shift(u16_at(w, 0x60), inputs[0]) * (right - left) * width;
    basis.origin[0] += basis.x[0] * shift;
    basis.origin[1] += basis.x[1] * shift;
    let mut corners = [[0.0f32; 2]; 4];
    for (i, corner) in corners.iter_mut().enumerate() {
        let dy = if i > 1 { ceil((bottom - reg_y) * height) } else { -floor((reg_y - top) * height) };
        let dx = if i == 1 || i == 2 { ceil((right - reg_x) * width) } else { -floor((reg_x - left) * width) };
        *corner = [
            basis.x[0] * dx + basis.y[0] * dy + basis.origin[0],
            basis.x[1] * dx + basis.y[1] * dy + basis.origin[1],
        ];
    }
    let flags = u16_at(w, 0x1e);
    if flags & 1 != 0 {
        std::mem::swap(&mut left, &mut right);
    }
    if flags & 2 != 0 {
        std::mem::swap(&mut top, &mut bottom);
    }
    let mut quads = Vec::new();
    let mut special = false;
    match u16_at(w, 0x60) {
        // `0x0022b5af`, `0x0022b599`: the player's emblem, then the
        // record's colour in the first colour alone; drawn as any widget.
        kind @ (1 | 2) => {
            let (player, colour) = if kind == 1 { (0x188, 0x18c) } else { (0x1d4, 0x1d8) };
            emblem_writes(&mut pending, u32_at(record, player), art)?;
            write3(&mut pending, global::COLOUR_A, [0, 4, 8].map(|o| u32_at(record, colour + o)));
        }
        kind @ (3 | 4) => {
            let colour = if kind == 3 { 0x18c } else { 0x1d8 };
            let words = [0, 4, 8].map(|o| u32_at(record, colour + o));
            write3(&mut pending, global::COLOUR_A, words);
            write3(&mut pending, global::COLOUR_B, words);
        }
        5 => {
            special = true;
            const LAYERS: [u32; 5] = [0, 0x00ff_0000, 0x0000_ff00, 0x00ff_ff00, 0x007f_00ff];
            for (k, layer) in LAYERS.into_iter().enumerate() {
                let at = k as f32;
                let level = unit(f32_at(record, 0x2c) - at);
                let mut shown = unit(art.meter[0] - at);
                let falling = shown > level;
                let flash = if falling { art.meter[1] } else { -1.0 };
                let fade = if 0.0 > flash { 0.0 } else { unit(1.0 - flash) };
                let colour = art.shield_colour.map(|c| (f32::from_bits(c) * fade).to_bits());
                if !falling {
                    shown = level;
                }
                // `comiss 0, level; jb` draws; else `comiss 0, shown; jae` ends
                // the layers: an unordered compare draws.
                if 0.0 >= level && 0.0 >= shown {
                    break;
                }
                pending.push((global::INPUTS, shown.to_bits()));
                pending.push((global::INPUTS + 4, level.to_bits()));
                write3(&mut pending, global::COLOUR_A, colour);
                let (second, third) = if k == 0 { shield_layer_colours(art.user_state) } else { (layer, layer) };
                write3(&mut pending, global::COLOUR_B, rgb(second));
                write3(&mut pending, global::COLOUR_C, rgb(third));
                quads.push(Quad { writes: std::mem::take(&mut pending), corners, bounds: [left, right, top, bottom] });
            }
        }
        7 => {
            special = true;
            let count = u32_at(record, 0x22c) as i32;
            if count > 0 {
                if count as usize > (RECORD_SIZE - 0x254) / 4 {
                    return Err(Refusal::Read);
                }
                let step = (sprite.width + 1) as f32;
                let shift = (count - 1) as f32 * (step * 0.5);
                for corner in &mut corners {
                    corner[0] -= shift;
                }
                write3(&mut pending, global::COLOUR_B, art.list_colour);
                for i in 0..count as usize {
                    write3(&mut pending, global::COLOUR_A, rgb(u32_at(record, 0x230 + 4 * i)));
                    pending.push((global::INPUTS, u32_at(record, 0x250 + 4 * i)));
                    quads.push(Quad { writes: std::mem::take(&mut pending), corners, bounds: [left, right, top, bottom] });
                    for corner in &mut corners {
                        corner[0] += step;
                    }
                }
            }
        }
        _ => {}
    }
    if flags & 0x10 != 0 {
        let (across, down) = (corners[1][0] - corners[0][0], corners[2][1] - corners[1][1]);
        for (i, corner) in corners.iter_mut().enumerate() {
            if i != 1 && i != 2 {
                corner[0] -= across * 10.0;
            }
            if i <= 1 {
                corner[1] -= down * 10.0;
            }
        }
        left -= (right - left) * 10.0;
        top -= (bottom - top) * 10.0;
    }
    if !special {
        let bounds = [left, right, top, bottom];
        quads.push(Quad { writes: std::mem::take(&mut pending), corners, bounds });
        let (across, down) = (corners[1][0] - corners[0][0], corners[2][1] - corners[1][1]);
        let mirrored = |x: bool, y: bool| {
            let mut c = corners;
            for (i, corner) in c.iter_mut().enumerate() {
                if x && i != 1 && i != 2 {
                    corner[0] += across * 2.0;
                }
                if y && i <= 1 {
                    corner[1] += down * 2.0;
                }
            }
            Quad { writes: Vec::new(), corners: c, bounds }
        };
        if flags & 4 != 0 {
            quads.push(mirrored(true, false));
        }
        if flags & 8 != 0 {
            quads.push(mirrored(false, true));
        }
        if flags & 4 != 0 && flags & 8 != 0 {
            quads.push(mirrored(true, true));
        }
    }
    if u16_at(w, 0x60) == SCOPE_BORDER {
        extend_scope(&mut quads, point, screen, &sprite);
    }
    Ok(Some(BitmapDraw { anchor, point, bitmap: tag, shader, sprite, quads, writes: pending }))
}

/// Stretch only the outside edges. A mirrored quadrant has two edges on
/// the aim point which must stay put. Sample inside the last texel so an
/// adjacent sprite in the atlas never bleeds into the border.
fn extend_scope(quads: &mut Vec<Quad>, point: [f32; 2], screen: &Screen, sprite: &Sprite) {
    let [top, left, bottom, right] = screen.window.map(f32::from);
    let strips = |a: f32, b: f32, centre: f32, span: f32, u: f32, v: f32, size: f32| {
        let inset = (v - u).signum() * 0.5 / size.max(1.0);
        let lo = if a < centre { a - span } else { a };
        let hi = if b > centre { b + span } else { b };
        [(lo, a, u + inset, u + inset), (a, b, u, v), (b, hi, v - inset, v - inset)]
    };
    for i in 0..quads.len() {
        let q = &quads[i];
        let [x, y] = q.corners[0];
        let [xx, yy] = q.corners[2];
        let [u, uu, v, vv] = q.bounds;
        let xs = strips(x, xx, point[0], right - left, u, uu, sprite.width as f32);
        let ys = strips(y, yy, point[1], bottom - top, v, vv, sprite.height as f32);
        for (l, r, u0, u1) in xs {
            for (t, b, v0, v1) in ys {
                if l < r && t < b && !(l == x && t == y) {
                    quads.push(Quad {
                        writes: Vec::new(),
                        corners: [[l, t], [r, t], [r, b], [l, b]],
                        bounds: [u0, u1, v0, v1],
                    });
                }
            }
        }
    }
}

/// The depth and w the shader quad gives every vertex (`[0x0045dd40]`).
pub const QUAD_DEPTH: f32 = 16_777_215.0;

/// `0x0022a664` up to its state setup: the quad's four vertices as x, y,
/// z, w, u, v (the diffuse colour is white), in the corners' order.
pub fn vertices(corners: &[[f32; 2]; 4], bounds: &[f32; 4], image: &Image) -> [[f32; 6]; 4] {
    let (sx, sy) = if image.texels { (f32::from(image.width), f32::from(image.height)) } else { (1.0, 1.0) };
    let [left, right, top, bottom] = *bounds;
    let (u0, u1, v0, v1) = (left * sx, right * sx, top * sy, bottom * sy);
    let uv = [[u0, v0], [u1, v0], [u1, v1], [u0, v1]];
    std::array::from_fn(|i| [corners[i][0], corners[i][1], QUAD_DEPTH, QUAD_DEPTH, uv[i][0], uv[i][1]])
}

/// [`vertices`] for the overlay, whose textures are sampled by normalised
/// coordinates: a texel-unit image (a linear Xbox texture) gives its
/// sprite's bounds as they are, which is what the guest's texel
/// coordinates divide back to.
pub fn overlay_vertices(corners: &[[f32; 2]; 4], bounds: &[f32; 4], image: &Image) -> [[f32; 6]; 4] {
    vertices(corners, bounds, &Image { texels: false, ..*image })
}

/// Texel-unit coordinates of a guest-built quad (`vertices`' rule) back to
/// the normalised ones the overlay samples with: `uv` divided by the
/// image's size when the image asks for texels, untouched otherwise.
pub fn normalise_uv(uv: [f32; 2], image: &Image) -> [f32; 2] {
    if image.texels && image.width > 0 && image.height > 0 {
        [uv[0] / f32::from(image.width), uv[1] / f32::from(image.height)]
    } else {
        uv
    }
}

/// A screen-effect widget's call of `0x0002d140`.
#[derive(Clone, Debug, PartialEq)]
pub struct ScreenDraw {
    /// The mode's screen effect (`egor`) datum.
    pub effect: u32,
    /// The bitmap and image the widget sets (`0x004e6978`, `0x004e697c`).
    pub bitmap: u32,
    pub image: i32,
    /// The four values the call takes: the widget's inputs.
    pub values: [f32; 4],
    /// Three rows of three corners, each x, y, u, v: the window's edges
    /// and the widget's point.
    pub grid: [[f32; 4]; 9],
}

/// `0x0022b8e2`: the screen-effect widget `w` drawn with `inputs`.
/// `Ok(None)`: the mode has no effect.
pub fn screen_widget(
    w: &[u8],
    inputs: &[f32; 4],
    screen: &Screen,
    aim: Option<f32>,
    bitmap: Option<&dyn Bitmap>,
    user_state: bool,
) -> Result<Option<ScreenDraw>, Refusal> {
    if w.len() < SCREEN_SIZE {
        return Err(Refusal::Read);
    }
    let anchor = u16_at(w, 0x1c);
    let mode = mode(anchor, screen).index();
    let effect = u32_at(w, 0x2c + 8 * mode);
    if effect == u32::MAX {
        return Ok(None);
    }
    let tag = bitmap_tag(w)?;
    let image = match bitmap {
        Some(bitmap) if tag != u32::MAX => pick(bitmap, i32::from(w[0x40 + mode] as i8), user_state)?.map_or(-1, |(image, _)| image),
        _ => -1,
    };
    let point = anchor_point(anchor, screen, aim)?;
    let offset = 0x44 + 4 * mode;
    let (px, py) = (f32::from(i16_at(w, offset)) + point[0], f32::from(i16_at(w, offset + 2)) + point[1]);
    let [top, left, bottom, right] = screen.window;
    let sx = 0.5 / (i32::from(right) - i32::from(left)) as f32;
    let sy = 0.5 / (i32::from(bottom) - i32::from(top)) as f32;
    let [top, left, bottom, right] = screen.window.map(f32::from);
    let u_left = 1.0 - (px - left) * sx;
    let u_right = 1.0 - (right - px) * sx;
    let v_top = 1.0 - (py - top) * sy;
    let v_bottom = 1.0 - (bottom - py) * sy;
    let (xs, us) = ([left, px, right], [u_left, 1.0, u_right]);
    let (ys, vs) = ([top, py, bottom], [v_top, 1.0, v_bottom]);
    let grid = std::array::from_fn(|i| [xs[i % 3], ys[i / 3], us[i % 3], vs[i / 3]]);
    Ok(Some(ScreenDraw { effect, bitmap: tag, image, values: *inputs, grid }))
}

/// Where a text widget's string goes (`0x0022aa16`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextPlace {
    /// The anchor and its point, before the widget's offset: what the
    /// group's fit is taken at.
    pub anchor: u16,
    pub point: [f32; 2],
    pub shader: u32,
    /// The string ID, or the input's name for a number (`flags` bit 1).
    pub string: u32,
    pub flags: u16,
    /// 0 starts at the point, 1 centres on it, 2 ends at it.
    pub justification: u16,
    /// The engine font (`0x0022a85b`: byte 0 is font 6, 1 font 8).
    pub font: Option<i16>,
    /// The basis after the widget's effects, in the frame's pixels.
    pub basis: Basis,
    /// The text's scale for its mode (`+0x34`, `+0x38`, `+0x3c`), when
    /// positive: a field the guest's draw does not read. The native overlay
    /// scales a converted definition's glyphs and advance by it
    /// (docs/engine/native-render/ui/native-hud-overlay.md, "Text scale").
    pub scale: Option<f32>,
}

/// `0x0022aa16` up to its string: the text widget `w`'s place. `Ok(None)`:
/// no string or no shader.
pub fn text_widget(
    w: &[u8],
    inputs: &[f32; 4],
    screen: &Screen,
    aim: Option<f32>,
    effects: Effects<'_>,
) -> Result<Option<TextPlace>, Refusal> {
    if w.len() < TEXT_SIZE {
        return Err(Refusal::Read);
    }
    let (shader, string) = (u32_at(w, tf::SHADER + 4), u32_at(w, tf::STRING));
    if string == 0 || shader == u32::MAX {
        return Ok(None);
    }
    let anchor = u16_at(w, 0x1c);
    let mode = mode(anchor, screen).index();
    let font = match w[0x30 + mode] as i8 {
        0 => Some(6),
        1 => Some(8),
        _ => None,
    };
    let point = anchor_point(anchor, screen, aim)?;
    let offset = 0x40 + 4 * mode;
    let origin = [f32::from(i16_at(w, offset)) + point[0], f32::from(i16_at(w, offset + 2)) + point[1]];
    let mut basis = Basis { origin, x: [1.0, 0.0], y: [0.0, 1.0] };
    effects((u32_at(w, 0x4c), u32_at(w, 0x50)), inputs, &mut basis)?;
    let scale = Some(f32_at(w, 0x34 + 4 * mode)).filter(|s| s.is_finite() && *s > 0.0);
    Ok(Some(TextPlace { anchor, point, shader, string, flags: u16_at(w, 0x1e), justification: u16_at(w, 0x2c), font, basis, scale }))
}

/// Text flags (`+0x1e`): the string is a number, the input named at
/// `+0x28` truncated; two or three digits wide; a player's name.
pub const TEXT_NUMBER: u16 = 1;
pub const TEXT_TWO_DIGITS: u16 = 2;
pub const TEXT_THREE_DIGITS: u16 = 4;
pub const TEXT_NAME: u16 = 8;

/// `0x0022a8b0`..`0x0022a929`: a number widget's string. Two digits hold
/// the value to 0..99 and pad it with a zero (`0%d`); three hold it to
/// 0..999 and pad it with zeros (`00%d`, `0%d`); neither prints it as it
/// is (`%d`).
pub fn number_text(flags: u16, value: i32) -> String {
    if flags & TEXT_TWO_DIGITS != 0 {
        format!("{:02}", value.clamp(0, 99))
    } else if flags & TEXT_THREE_DIGITS != 0 {
        format!("{:03}", value.clamp(0, 999))
    } else {
        value.to_string()
    }
}

/// The label of a zoom magnification: "2x", "8x", or one decimal ("2.5x")
/// when it is not a whole number to the tenth.
pub fn zoom_text(zoom: f32) -> String {
    let tenths = (zoom * 10.0).round() as i64;
    if tenths % 10 == 0 { format!("{}x", tenths / 10) } else { format!("{}.{}x", tenths / 10, tenths % 10) }
}

/// `cvttss2si` to a short: the low word of the truncated value, or of
/// the integer indefinite when it is outside an `i32`.
fn short(v: f32) -> i16 {
    let wide = if v.is_nan() || v >= 2_147_483_648.0 || v < -2_147_483_648.0 { i32::MIN } else { v as i32 };
    wide as i16
}

/// `0x0013e8e0`, the measure's callback over each glyph's rectangle
/// (`[x0, y0, x1, y1]`, laid out in the rectangle 0, 0, 1000, 1000): the
/// bounds top, left, bottom, right, the far edges one past the glyph.
/// `None` with no glyph.
pub fn text_bounds(glyphs: &[[f32; 4]]) -> Option<[i16; 4]> {
    if glyphs.is_empty() {
        return None;
    }
    let (mut top, mut left, mut bottom, mut right) = (i16::MAX, i16::MAX, i16::MIN, i16::MIN);
    for &[x0, y0, x1, y1] in glyphs {
        let (far_x, far_y) = (x1 + 1.0, y1 + 1.0);
        if f32::from(left) > x0 {
            left = short(x0);
        }
        if f32::from(top) > y0 {
            top = short(y0);
        }
        if far_x > f32::from(right) {
            right = short(far_x);
        }
        if far_y > f32::from(bottom) {
            bottom = short(far_y);
        }
    }
    Some([top, left, bottom, right])
}

/// `0x0022ab7d`..`0x0022ac94`: the rectangle the string is drawn in,
/// top, left, bottom, right in the window's pixels, from the basis's
/// `origin` (the frame's pixels), the window and the measured `bounds`.
/// Justification 0 starts at the origin, 1 centres on it, 2 ends at it;
/// any other keeps the measure's rectangle.
pub fn text_rect(justification: u16, origin: [f32; 2], window: &[i16; 4], bounds: &[i16; 4]) -> [i16; 4] {
    let (px, py) = (origin[0] - f32::from(window[1]), origin[1] - f32::from(window[0]));
    let width = i32::from(bounds[3].wrapping_sub(bounds[1]));
    let height = i32::from(bounds[2].wrapping_sub(bounds[0]));
    let bottom = || short(height as f32 + py);
    match justification {
        0 => [short(py), short(px), bottom(), short(width as f32 + px)],
        1 => {
            let half = width >> 1;
            [short(py), short(px - half as f32), bottom(), short((width - half) as f32 + px)]
        }
        2 => [short(py), short(px - width as f32), bottom(), short(px)],
        _ => [0, 0, 1000, 1000],
    }
}

/// `0x0013f4ab`..`0x0013f567`: the string's colour and its shadow's, as
/// the glyph quads carry them (alpha, red, green, blue from the top
/// byte), from the two colour blocks the text widget sets (`0x0013eb60`
/// with `[0x004686cc]`, `0x0013ed50` with `[0x004686d4]`). The shadow's
/// alpha is the lesser of its own and the string's, and it is drawn
/// while that is not 0. `None`: a component outside 0..1, which
/// `0x0013eb60` does not take.
pub fn text_colours(main: &[f32; 4], shadow: Option<&[f32; 4]>) -> Option<(u32, Option<u32>)> {
    let unit = |c: &[f32; 4]| c.iter().all(|&v| (0.0..=1.0).contains(&v));
    // `fmul` by 255.0 at double precision, then `_ftol`.
    let pack = |c: [f32; 4]| c.iter().fold(0u32, |word, &v| word << 8 | (f64::from(v) * 255.0) as u32);
    if !unit(main) {
        return None;
    }
    let shadow = match shadow {
        None => None,
        Some(s) if !unit(s) => return None,
        Some(s) => {
            let alpha = if s[0] > main[0] { main[0] } else { s[0] };
            Some(pack([alpha, s[1], s[2], s[3]])).filter(|word| word & 0xff00_0000 != 0)
        }
    };
    Some((pack(*main), shadow))
}

/// One glyph quad of a string, as `0x0001f490` draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphQuad {
    /// The glyph's index in its font.
    pub index: u32,
    /// `[x0, y0, x1, y1]` in the window's pixels.
    pub rect: [f32; 4],
    /// Alpha, red, green, blue from the top byte.
    pub colour: u32,
}

/// `0x0013f660`: whether the string draw gives the glyph of `unit` white
/// in place of the string's colour (`0x0013f9c9`: `or edx, 0x00ffffff`
/// before the glyph's call). The private-use characters `0xe000` to
/// `0xe3ff` are, but for `0xe000` to `0xe002`, `0xe004`, `0xe008` and
/// `0xe106` to `0xe131`: the coloured buttons `0xe100` to `0xe105` keep
/// their own colours, the sticks and triggers after them take the string's.
pub fn untinted(unit: u16) -> bool {
    matches!(unit, 0xe003 | 0xe005..=0xe007 | 0xe009..=0xe105 | 0xe132..=0xe3ff)
}

/// `0x0001f490` over the laid-out glyphs: each glyph's shadow, one pixel
/// right and down, then the glyph. A glyph whose index is in `white`
/// (an [`untinted`] character's) is white at the string's alpha.
pub fn text_quads(glyphs: &[(u32, [f32; 4])], white: &[u32], main: u32, shadow: Option<u32>) -> Vec<GlyphQuad> {
    let mut out = Vec::with_capacity(glyphs.len() * 2);
    for &(index, rect) in glyphs {
        if let Some(colour) = shadow {
            out.push(GlyphQuad { index, rect: rect.map(|v| v + 1.0), colour });
        }
        let colour = if white.contains(&index) { main | 0x00ff_ffff } else { main };
        out.push(GlyphQuad { index, rect, colour });
    }
    out
}

/// The shader colour the text widget sets before its shader
/// (`0x0022aabb`: `0x00131bb0` to `0x004e6950`).
pub const TEXT_COLOUR: u32 = 0x004e_6950;

/// The globals a text widget's draw leaves that a HUD shader reads: its
/// inputs (`0x0022a898`) and the HUD's colour `tint` (`[0x00510c94] +
/// 0xa4`, packed) as floats.
pub fn text_globals(inputs: &[f32; 4], tint: u32) -> Vec<(u32, u32)> {
    let mut writes: Vec<(u32, u32)> = inputs.iter().enumerate().map(|(i, v)| (global::INPUTS + 4 * i as u32, v.to_bits())).collect();
    write3(&mut writes, TEXT_COLOUR, rgb(tint));
    writes
}

/// A definition's three widget blocks, each a whole number of widgets.
#[derive(Clone, Copy, Debug, Default)]
pub struct Definition<'a> {
    pub screens: &'a [u8],
    pub bitmaps: &'a [u8],
    pub texts: &'a [u8],
}

/// What a walk item is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Screen,
    Bitmap,
    Text,
}

impl Kind {
    /// The kind's widget size.
    pub fn size(self) -> usize {
        match self {
            Kind::Screen => SCREEN_SIZE,
            Kind::Bitmap => BITMAP_SIZE,
            Kind::Text => TEXT_SIZE,
        }
    }
}

/// A widget the walk draws: its place in its block and its inputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    pub kind: Kind,
    pub index: usize,
    pub inputs: [f32; 4],
}

/// `0x0013a532`: the widgets the walk draws, in its order (screen
/// effects, then bitmaps, then texts, each in the definition's), with
/// the inputs each is drawn with.
pub fn shown(definition: &Definition<'_>, words: &Words, record: &[u8], session: &Session) -> Vec<Shown> {
    let mut out = Vec::new();
    for (kind, block) in [(Kind::Screen, definition.screens), (Kind::Bitmap, definition.bitmaps), (Kind::Text, definition.texts)] {
        for (index, w) in block.chunks_exact(kind.size()).enumerate() {
            if gate(&w[8..0x1c], words, record) {
                out.push(Shown { kind, index, inputs: inputs(&w[4..8], record, words.weapon, session) });
            }
        }
    }
    out
}

/// One walk `0x001394b9` makes: the record word that names the
/// definition, the definition's datum and the walk's slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DefinitionWalk {
    /// Its place in [`DEFINITION_ORDER`].
    pub step: usize,
    /// The record's word: the datum is at `4 * word`.
    pub word: usize,
    pub datum: u32,
    pub slot: u32,
}

/// `0x001394b9`'s walks in its order, as (record word, slot): word 5 with
/// slot 3, word 2 with 4, 3 with 1, 4 with 2, word 5 with slot 3 again,
/// then words 6, 0 and 1 with slot 0 (Code, `h2 disasm 0x001394b9`).
pub const DEFINITION_ORDER: [(usize, u32); 8] = [(5, 3), (2, 4), (3, 1), (4, 2), (5, 3), (6, 0), (0, 0), (1, 0)];

/// `0x001394b9`: the definitions the HUD `record` names, in the order the
/// guest walks them; a word of `-1` names none and is skipped.
pub fn definitions(record: &[u8]) -> Option<Vec<DefinitionWalk>> {
    if record.len() < 7 * 4 {
        return None;
    }
    Some(
        DEFINITION_ORDER
            .iter()
            .enumerate()
            .map(|(step, &(word, slot))| DefinitionWalk { step, word, datum: u32_at(record, 4 * word), slot })
            .filter(|w| w.datum != u32::MAX)
            .collect(),
    )
}
