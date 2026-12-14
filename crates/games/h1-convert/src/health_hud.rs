//! The constants of Halo 1's health meter in a Halo 2 HUD, shared by the
//! converter's per-biped copy (`h1_objects::health_hud`) and the build on
//! load (`workspace::sandbox_source`, which adds or removes the widget by
//! the sandbox's `health`; docs/games/h1-runtime/health.md, "HUD").
//! The widget's byte layout and where each number comes from are in
//! `h1_objects::health_hud`.

/// `0x13ad48`: input 16 is the unit's shield (HUD state `+0x2c`), 17 its
/// body (`+0x28`), 2 the HUD clock.
pub const INPUT_SHIELD: u8 = 16;
pub const INPUT_BODY: u8 = 17;
pub const INPUT_CLOCK: u8 = 2;
/// The special type `0x22aff1` draws as the shield meter.
pub const SPECIAL_SHIELD_METER: u16 = 5;

/// The strip the converter's copy draws, and its shader: the energy
/// sword's battery meter (`ui\hud\plasma_sword`, widget `battery_meter`).
/// The build on load replaces that strip with its own meter.
pub const STRIP_BITMAP: &str = "ui\\hud\\bitmaps\\new_hud\\meters\\disintegrator_meter";
pub const STRIP_SHADER: &str = "ui\\hud\\shaders\\ammo_meter";
/// [`STRIP_BITMAP`]'s sequence 0 (images 0 and 1, `0x22acb4` picks one):
/// 92 x 8, opaque but for a chamfered bottom-left corner, its blue rising
/// from 0 at column 13 to 1 at the right, which the meter fills below
/// `hud_input1`.
pub const STRIP_SIZE: (i16, i16) = (92, 8);
/// The shield meter's bitmap per screen mode (`shield_meter` sequences 0
/// and 2, which `ui\hud\masterchief` draws in fullscreen and split screen):
/// 128 x 32 and 64 x 32. What shows of it starts at its top row.
pub const SHIELD_SIZE: [(i16, i16); 3] = [(128, 32), (64, 32), (64, 32)];
/// HUD pixels between the converter's strip and the shield meter's top.
pub const GAP: i16 = 2;

/// The meter the build draws in a HUD (`workspace::sandbox_health`,
/// `workspace::sandbox_health_meter`): a cross and a row of [`SEGMENTS`]
/// segments seated on the shield plate's edge, in one bitmap the build
/// writes for the HUD, drawn through [`METER_SHADER`].
///
/// Halo 1's own health meter is a cross beside eight segments (V:
/// `ui\hud\bitmaps\combined\hud_unit_meters`, the row of eight cells with
/// the cross sprite at its left).
pub const SEGMENTS: usize = 8;
/// Halo 2's legacy meter shader: a texel is lit where its blue is below
/// `hud_input1`, and shows its alpha plus, lit, its green.
pub const METER_SHADER: &str = STRIP_SHADER;
/// A texel of a HUD image is shown when the alpha it draws with is at
/// least this (a sixteenth: under it a block-compressed image's fringe).
pub const SHOWN_ALPHA: u8 = 0x10;
/// Clear texel rows between the plate's edge and the meter.
pub const SEAT: usize = 1;
/// The meter is a third of the shield meter's shown rows high, and never
/// under this.
pub const MIN_HEIGHT: usize = 4;
/// A plate whose edge leaves a segment narrower than this has no room for
/// the meter.
pub const MIN_SEGMENT: usize = 2;
/// What the build adds to the HUD's path for the meter's bitmap
/// (`ui\hud\masterchief` draws `ui\hud\masterchief_h1_health_meter`).
pub const METER_SUFFIX: &str = "_h1_health_meter";

/// The suffix of the converted HUD's name (`ui\hud\masterchief` becomes
/// `ui\hud\masterchief_h1_health`).
pub const NHDT_SUFFIX: &str = "_h1_health";

/// The converter's strip's offsets for the shield meter's: the same left
/// edge, its bottom [`GAP`] pixels above the shield meter's top.
pub fn offsets(shield: [(i16, i16); 3]) -> [(i16, i16); 3] {
    shield.map(|(x, y)| (x, y - GAP - STRIP_SIZE.1))
}
