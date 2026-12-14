//! The constants of Halo 1's health meter in a Halo 2 HUD, shared by the
//! converter's per-biped copy (`h1_objects::health_hud`) and the build on
//! load (`workspace::sandbox_source`, which adds or removes the widget by
//! the sandbox's `health`; docs/games/h1-runtime/health.md, "HUD").
//! The widget's byte layout and where each number comes from are in
//! `h1_objects::health_hud`.

/// `0x13ad48`: input 16 is the unit's shield (HUD state `+0x2c`), 17 its
/// body (`+0x28`).
pub const INPUT_SHIELD: u8 = 16;
pub const INPUT_BODY: u8 = 17;
/// The special type `0x22aff1` draws as the shield meter.
pub const SPECIAL_SHIELD_METER: u16 = 5;

/// The strip the health widget draws, and its shader: the energy sword's
/// battery meter (`ui\hud\plasma_sword`, widget `battery_meter`).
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
/// HUD pixels between the strip's bottom and the shield meter's top.
pub const GAP: i16 = 2;

/// The meter the build draws in a Halo 2 HUD (`workspace::sandbox_health`):
/// a strip as wide as the visible shield band and [`METER_HEIGHT`] HUD
/// pixels high, whose bitmaps the build writes from the shield meter's
/// own image (so its ends carry the shield's cut corners), drawn through
/// [`STRIP_SHADER`] (blue is the fill ramp, alpha the silhouette) over a
/// dim copy of the silhouette drawn through [`BACKING_SHADER`].
pub const METER_HEIGHT: i16 = 6;
/// A texel of the shield meter's image is part of its visible band when
/// its alpha is at least this.
pub const BAND_ALPHA: u8 = 0x80;
/// The largest blue of the fill ramp (the right end): below 255, so that
/// the right column fills at full health whether the shader's test is
/// strict or not.
pub const RAMP_MAX: u8 = 254;
/// The backing's alpha, a fraction of the silhouette's.
pub const BACKING_ALPHA: u8 = 64;
/// The plain HUD shader Halo 2's HUD backgrounds use (`ui\hud\masterchief`
/// grenade and motion tracker backgrounds): alpha is the texture's.
pub const BACKING_SHADER: &str = "ui\\hud\\shaders\\widget_gradient_flash";
/// What the build adds to the shield meter bitmap's path for the fill
/// bitmap and the backing bitmap.
pub const FILL_SUFFIX: &str = "_h1_health_fill";
pub const BACKING_SUFFIX: &str = "_h1_health_backing";

/// The suffix of the converted HUD's name (`ui\hud\masterchief` becomes
/// `ui\hud\masterchief_h1_health`).
pub const NHDT_SUFFIX: &str = "_h1_health";

/// The health strip's offsets for the shield meter's: the same left edge,
/// its bottom [`GAP`] pixels above the shield meter's top.
pub fn offsets(shield: [(i16, i16); 3]) -> [(i16, i16); 3] {
    shield.map(|(x, y)| (x, y - GAP - STRIP_SIZE.1))
}

