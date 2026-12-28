//! Halo 1's unit HUD (`unhi`) as a Halo 2 HUD (`nhdt`), written from
//! scratch: every byte of the `nhdt` and its widgets is set here, none is a
//! template's (docs/games/h1-runtime/hud.md).
//!
//! Halo 2 draws an `nhdt`'s bitmap widgets one by one (`0x13a532`), each a
//! sprite of its bitmap through a HUD shader, placed by anchor, offset and
//! registration, and fed by up to four inputs (`0x13ad48`). Halo 1's unit
//! HUD is a fixed set of elements, each a sprite of a bitmap placed by an
//! anchor and offset, the meters filled by the shield and the body. So each
//! Halo 1 element becomes one widget:
//!
//! - the bitmap is Halo 1's own, converted unchanged (`h1bitmaps`): Halo
//!   1's HUD bitmaps are sprite sheets, and Halo 2's widget draws a
//!   sequence's sprite when it has one (E `0x22ae94`..`0x22aeeb`: sprite
//!   count `+0x34` > 0, the sprite's image and its bounds `+8..+0x18`);
//! - a meter draws through Halo 2's legacy meter shader ([`METER_SHADER`],
//!   template `widget_legacy_meter`: fills where the texture's blue is below
//!   `hud_input1`). Halo 1's meter sprites are A8Y8, a luminance ramp under
//!   an alpha mask (V: `hud_unit_meters`), so the blue the shader reads is
//!   Halo 1's ramp: the fill order is Halo 1's;
//! - the shield meter reads input 16 (the shield), the health meter input
//!   17 (the body; `0x13ad48` cases `0x10`, `0x11`), with no special type
//!   (5 is Halo 2's own shield meter code, `0x22aff1`);
//! - backgrounds draw through [`STATIC_SHADER`];
//! - every widget has the state flags of Halo 2's shield meter
//!   ([`STATE`]), so the per-widget gate `0x13ac87` answers as for the
//!   shield meter, and the whole `nhdt` is behind HUD_SHOWN (`0x13939b`):
//!   pause menu, cinematics, Blind and death hide it as they hide Halo 2's.

use tags::bytes::{f32_at, i16_at};
use h1_map::{H1Map, TagId as H1TagId};
use map::TagId;
use map::build::Block;

use crate::health_hud::{BITMAP_WIDGET_SIZE, NHDT_BITMAP_WIDGETS, NHDT_ROOT, widget};
use crate::{Error, Result};

/// The legacy meter shader (`widget_legacy_meter`) Halo 2's own ammo
/// meters use.
pub const METER_SHADER: &str = "ui\\hud\\shaders\\ammo_meter";
/// The plain widget shader Halo 2's HUD backgrounds use
/// (`ui\hud\masterchief` grenade and motion tracker backgrounds).
pub const STATIC_SHADER: &str = "ui\\hud\\shaders\\widget_gradient_flash";
/// Bitmap widget name the sandbox uses to find the weapon picture.
pub const WEAPON_PICTURE_WIDGET: &str = "h1_weapon_picture";

/// The suffix of a converted Halo 1 unit HUD's name.
pub const NHDT_SUFFIX: &str = "_h1_hud";

/// Widget state flags (`+0x08..+0x1c`, read by the gate `0x13ac87`): those
/// of Halo 2's shield meter (V: `ui\hud\masterchief` widget
/// `shield_meter`), shown whenever the unit's HUD is.
pub const STATE: [u8; 20] = [
    0x00, 0x10, 0, 0, 0, 0, 0, 0, 0x80, 0x05, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

/// Halo 2 widget anchors (`+0x1c`, E `0x1396c7`: the safe area's corner
/// it names, centre for 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum Anchor {
    TopRight = 0,
    TopLeft = 1,
    BottomLeft = 2,
    BottomRight = 3,
    Centre = 4,
}

impl Anchor {
    /// Halo 1's anchor enumeration (`unhi +0`): top left, top right,
    /// bottom left, bottom right, centre (E, Halo 1's XBE: `0x000e0330`
    /// lays the sprite out from the anchor by a jump table on it, rightwards
    /// for 0 and 2, leftwards for 1 and 3, downwards for 0 and 1, upwards
    /// for 2 and 3, centred for 4; `0x000e07a0` takes the corner bit 0 for
    /// right, bit 1 for bottom).
    pub fn from_halo1(v: u16) -> Option<Self> {
        Some(match v {
            0 => Anchor::TopLeft,
            1 => Anchor::TopRight,
            2 => Anchor::BottomLeft,
            3 => Anchor::BottomRight,
            4 => Anchor::Centre,
            _ => return None,
        })
    }
}

/// Halo 1 HUD element layout (V: `ui\hud\cyborg` and `cyborg_mp`, each
/// element's bitmap reference resolving at `+0x24`, every map).
pub mod h1el {
    /// Anchor offset, two `i16` (x, y).
    pub const OFFSET: usize = 0x00;
    /// Width and height scale, two `f32` (1.0 on the cyborg).
    pub const SCALE: usize = 0x04;
    /// The bitmap (16-byte Halo 1 reference).
    pub const BITMAP: usize = 0x24;
    /// A static element's colour (`u32` ARGB).
    pub const COLOUR: usize = 0x34;
    /// A static element's sequence (`i16`).
    pub const SEQUENCE: usize = 0x54;
    /// A meter's sequence (`i16`; the byte before is its minimum value).
    pub const METER_SEQUENCE: usize = 0x46;
}

/// Where the unit HUD's elements are in `unhi` (V: an element's offset
/// pair, scale and bitmap reference at these, the bitmaps
/// `hud_unit_backgrounds`, `hud_unit_meters` and
/// `hud_weapon_backgrounds`).
pub mod unhi {
    /// The anchor of everything but the motion sensor (`u16`).
    pub const ANCHOR: usize = 0x00;
    pub const HUD_BACKGROUND: usize = 0x24;
    pub const SHIELD_BACKGROUND: usize = 0x8c;
    pub const SHIELD_METER: usize = 0xf4;
    pub const HEALTH_BACKGROUND: usize = 0x17c;
    pub const HEALTH_METER: usize = 0x1e4;
    pub const MOTION_BACKGROUND: usize = 0x26c;
    pub const MOTION_FOREGROUND: usize = 0x2d4;
    /// The motion sensor's placement: an offset (two `i16`) and scale (two
    /// `f32`), as an element's, placed by `0x000e07a0` from the sensor's
    /// stand-in anchor (bottom left, `0x000dd5ab`); the sweep and blips are
    /// drawn around that point (E `0x000dd658`..`0x000dd691`, `0x000da1e0`
    /// reads the point).
    pub const MOTION_SENSOR: usize = 0x35c;
    /// The root's size (V: every `unhi` is at least this long, the
    /// cyborg's with its blocks after it).
    pub const SIZE: usize = 0x56c;
}

/// Where Halo 1 centres the motion sensor's sweep and blips (the
/// placement [`unhi::MOTION_SENSOR`] from the bottom-left corner), as a
/// Halo 2 offset from the same corner: what Halo 2's blip centre table
/// (`0x47ff40`, anchor 2) holds, (41, -42) for its own sensor in
/// fullscreen. A scale that is not finite is refused ([`check_scale`]).
pub fn sensor_centre(b: &[u8]) -> Result<[i16; 2]> {
    let at = unhi::MOTION_SENSOR;
    if b.len() < at + 12 {
        return Err(Error::Truncated("unhi"));
    }
    // The scale does not move the point: Halo 1 places it from the offset
    // alone (`0x000e07a0`) and applies the factors to the sprite basis. It
    // would size the sweep, which the converted HUD does not carry
    // (docs/games/h1-runtime/hud.md, "The motion sensor's centre").
    let scale = [f32_at(b, at + 4), f32_at(b, at + 8)];
    check_scale(scale).map_err(|e| Error::Invalid(format!("motion sensor: {e}")))?;
    let (x, y) = to_halo2_offset(Anchor::BottomLeft, (i16_at(b, at), i16_at(b, at + 2)));
    Ok([x, y])
}

/// What a Halo 1 element shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Static,
    /// A meter on Halo 2 input `n` (16 shield, 17 body).
    Meter(u8),
}

/// One Halo 1 HUD element.
#[derive(Clone, Debug, PartialEq)]
pub struct Element {
    pub name: &'static str,
    pub role: Role,
    pub anchor: Anchor,
    pub offset: (i16, i16),
    pub scale: [f32; 2],
    pub bitmap: H1TagId,
    pub sequence: i16,
    /// Halo 1's colour (`+0x34`, ARGB).
    pub colour: u32,
}

/// The drawable elements of the `unhi` `b` (those with a bitmap), in draw
/// order (E `0x000dcf8f`..`0x000dd63b`: the HUD background, each meter
/// before its panel, the motion sensor last).
pub fn unit_elements(map: &H1Map, b: &[u8]) -> Result<Vec<Element>> {
    if b.len() < unhi::SIZE {
        return Err(Error::Truncated("unhi"));
    }
    let raw = u16::from_le_bytes([b[unhi::ANCHOR], b[unhi::ANCHOR + 1]]);
    let anchor = Anchor::from_halo1(raw)
        .ok_or_else(|| Error::Invalid(format!("unhi anchor {raw}")))?;
    // Halo 1 draws the motion sensor's elements with anchor 2, bottom left
    // (E `0x000dd5ab`: a stand-in header whose anchor word is 2 is passed
    // to the element draw `0x000e1830` in place of the `unhi`).
    let rows = [
        ("h1_hud_background", unhi::HUD_BACKGROUND, Role::Static, anchor),
        ("h1_shield_meter", unhi::SHIELD_METER, Role::Meter(16), anchor),
        ("h1_shield_background", unhi::SHIELD_BACKGROUND, Role::Static, anchor),
        ("h1_health_meter", unhi::HEALTH_METER, Role::Meter(17), anchor),
        ("h1_health_background", unhi::HEALTH_BACKGROUND, Role::Static, anchor),
        ("h1_motion_background", unhi::MOTION_BACKGROUND, Role::Static, Anchor::BottomLeft),
        ("h1_motion_foreground", unhi::MOTION_FOREGROUND, Role::Static, Anchor::BottomLeft),
    ];
    Ok(rows
        .into_iter()
        .filter_map(|(name, at, role, anchor)| element_at(map, b, at, name, role, anchor))
        .collect())
}

/// The element at `at` of the HUD tag `b`, when it has a bitmap.
fn element_at(
    map: &H1Map,
    b: &[u8],
    at: usize,
    name: &'static str,
    role: Role,
    anchor: Anchor,
) -> Option<Element> {
    let bitmap = crate::h1::reference(map, b, at + h1el::BITMAP)?;
    let seq_at = match role {
        Role::Static => h1el::SEQUENCE,
        Role::Meter(_) => h1el::METER_SEQUENCE,
    };
    Some(Element {
        name,
        role,
        anchor,
        offset: to_halo2_offset(
            anchor,
            (i16_at(b, at + h1el::OFFSET), i16_at(b, at + h1el::OFFSET + 2)),
        ),
        scale: [f32_at(b, at + h1el::SCALE), f32_at(b, at + h1el::SCALE + 4)],
        bitmap,
        sequence: i16_at(b, at + seq_at),
        colour: u32::from_le_bytes(b[at + h1el::COLOUR..at + h1el::COLOUR + 4].try_into().unwrap()),
    })
}

/// Halo 1's grenade HUD (`grhi`), from its draw (E `0x000db3c0`..`0x000db5c1`,
/// `esi` the `grhi` of the unit's selected grenade type, `[unit +0x2cc]`,
/// from the globals' grenades block `+0x12c`, `0x44` each, its reference
/// `+0x14`, datum `+0x20`).
pub mod grhi {
    /// The anchor (`u16`; the `grhi` is the header handed to the element
    /// draw, `0x000db4ed`).
    pub const ANCHOR: usize = 0x00;
    /// The background (`0x000db4ef`, drawn when its bitmap's datum
    /// `+0x54` is live).
    pub const BACKGROUND: usize = 0x24;
    /// The total-grenades background (`0x000db50f`, datum `+0xbc`).
    pub const TOTAL_BACKGROUND: usize = 0x8c;
    /// The count, a number element drawn by `0x000e1a60` when byte
    /// `+0x138` is set (`0x000db514`).
    pub const NUMBER: usize = 0xf4;
    pub const NUMBER_SHOWN: usize = 0x138;
    /// The count at or under which it flashes (`i16`, `0x000db494`).
    pub const LOW: usize = 0x148;
    /// The grenade icon: an overlay part as a weapon's overlay element
    /// ([`super::wphi::overlay_element`]: bitmap `+0x14c`, datum `+0x158`;
    /// overlays block `+0x15c`, `0x88` each), drawn by the overlay draw
    /// `0x000e16b0` when the bitmap is live (`0x000db54e`), after the
    /// count, with the mask of [`super::grenade_overlay_mask`].
    pub const OVERLAYS: usize = 0x14c;
    pub const SIZE: usize = 0x15c;
    /// In the Halo 1 globals (`matg`): the grenades block and an element's
    /// HUD reference.
    pub const GLOBALS_GRENADES: usize = 0x128;
    pub const GLOBALS_GRENADE_SIZE: usize = 0x44;
    pub const GLOBALS_GRENADE_HUD: usize = 0x14;
}

/// The drawable elements of the `grhi` `b`: background, then the total
/// background, as Halo 1 draws them.
pub fn grenade_elements(map: &H1Map, b: &[u8]) -> Result<Vec<Element>> {
    if b.len() < grhi::SIZE {
        return Err(Error::Truncated("grhi"));
    }
    let raw = u16::from_le_bytes([b[grhi::ANCHOR], b[grhi::ANCHOR + 1]]);
    let anchor =
        Anchor::from_halo1(raw).ok_or_else(|| Error::Invalid(format!("grhi anchor {raw}")))?;
    Ok([
        ("h1_grenade_background", grhi::BACKGROUND),
        ("h1_grenade_total_background", grhi::TOTAL_BACKGROUND),
    ]
    .into_iter()
    .filter_map(|(name, at)| element_at(map, b, at, name, Role::Static, anchor))
    .collect())
}

/// The bits of the mask Halo 1 hands a grenade HUD's overlays, which an
/// overlay shows on when its own mask (`+0x4a`) meets it (E `0x000e16e5`).
pub mod grenade_overlay_shown {
    /// The count is at or under the low count (`grhi +0x148`).
    pub const FLASHING: u16 = 0x01;
    /// The count is 0.
    pub const EMPTY: u16 = 0x02;
    /// Neither.
    pub const DEFAULT: u16 = 0x04;
    /// Always.
    pub const ALWAYS: u16 = 0x08;
}

/// The mask Halo 1's grenade HUD hands its overlays for a count of `count`
/// and a low count of `low` (E `0x000db557`..`0x000db5ab`): flashing at or
/// under `low`, empty at 0, default when neither, and always.
pub fn grenade_overlay_mask(count: i16, low: i16) -> u16 {
    use grenade_overlay_shown::*;
    let mut mask = 0;
    if count <= low {
        mask |= FLASHING;
    }
    if count == 0 {
        mask |= EMPTY;
    }
    if mask == 0 {
        mask |= DEFAULT;
    }
    mask | ALWAYS
}

/// Whether overlays shown on `shown` (one mask, or several overlays' masks
/// together) show at every count a unit holds, 0 up, with the low count
/// `low`: the counts fall in three classes, 0, 1 to `low` and above `low`,
/// and each class's mask ([`grenade_overlay_mask`]) must meet `shown`.
pub fn grenade_overlay_always(shown: u16, low: i16) -> bool {
    let above = low.max(0).saturating_add(1);
    [0, 1i16.min(above), above]
        .into_iter()
        .all(|count| grenade_overlay_mask(count, low) & shown != 0)
}

/// The grenade icon of the `grhi` `b` ([`grhi::OVERLAYS`]) as static
/// elements at the `grhi`'s anchor, each overlay laid out as an element is
/// (offset `+0`, scale `+4`, colour `+0x24`, sequence `+0x48`; the overlay
/// draw hands it to the element draw `0x000e1590`).
///
/// Halo 1 picks the overlay by the count ([`grenade_overlay_mask`]); the
/// converted HUD gates by the selected type only, as it shows the type's
/// background and count. Overlays that draw the same sprite at the same
/// place with the same alpha (the colour's RGB is not carried, hud.md
/// "Colours") are one element shown on their masks together; that element
/// is kept when those masks show at every count
/// ([`grenade_overlay_always`]). V: both `grhi` on the disc have two
/// overlays of one sprite, one flashing (count at or under 1) and one
/// default (above 1), which together show always. An overlay that is
/// hidden (`+0x4c` bit 1) is skipped; an animated one (frame rate `+0x44`
/// not 0), or a look shown at some counts only, is a named error.
pub fn grenade_overlays(map: &H1Map, b: &[u8]) -> Result<Vec<Element>> {
    use wphi::element_overlay as eo;
    if b.len() < grhi::SIZE {
        return Err(Error::Truncated("grhi"));
    }
    let raw = u16::from_le_bytes([b[grhi::ANCHOR], b[grhi::ANCHOR + 1]]);
    let anchor =
        Anchor::from_halo1(raw).ok_or_else(|| Error::Invalid(format!("grhi anchor {raw}")))?;
    let Some(bitmap) = crate::h1::reference(map, b, grhi::OVERLAYS + wphi::overlay_element::BITMAP) else {
        return Ok(Vec::new());
    };
    let low = i16_at(b, grhi::LOW);
    // Each look and the masks it shows on together, in draw order.
    let mut looks: Vec<(Element, u16)> = Vec::new();
    let overlays = crate::h1::elements(
        map,
        b,
        grhi::OVERLAYS + wphi::overlay_element::OVERLAYS,
        wphi::overlay_element::OVERLAY_SIZE,
    )?;
    for o in overlays {
        let flags = u32::from_le_bytes(o[eo::FLAGS..eo::FLAGS + 4].try_into().unwrap());
        if flags & eo::FLAG_HIDDEN != 0 {
            continue;
        }
        let rate = i16_at(o, eo::FRAME_RATE);
        if rate != 0 {
            return Err(Error::Invalid(format!("grhi overlay animated at frame rate {rate}")));
        }
        let colour = u32::from_le_bytes(o[eo::COLOUR..eo::COLOUR + 4].try_into().unwrap());
        let shown = u16::from_le_bytes([o[eo::SHOWN_ON], o[eo::SHOWN_ON + 1]]);
        let e = Element {
            name: "h1_grenade_icon",
            role: Role::Static,
            anchor,
            offset: to_halo2_offset(anchor, (i16_at(o, eo::OFFSET), i16_at(o, eo::OFFSET + 2))),
            scale: [f32_at(o, eo::SCALE), f32_at(o, eo::SCALE + 4)],
            bitmap,
            sequence: i16_at(o, eo::SEQUENCE),
            colour,
        };
        let same = |a: &Element| {
            a.offset == e.offset
                && a.scale == e.scale
                && a.sequence == e.sequence
                && static_alpha(a.colour) == static_alpha(e.colour)
        };
        match looks.iter_mut().find(|(a, _)| same(a)) {
            Some((_, masks)) => *masks |= shown,
            None => looks.push((e, shown)),
        }
    }
    let mut out = Vec::new();
    for (e, shown) in looks {
        if !grenade_overlay_always(shown, low) {
            return Err(Error::Invalid(format!(
                "grhi overlay sequence {} shown on {shown:#x} only, low count {low}",
                e.sequence
            )));
        }
        out.push(e);
    }
    Ok(out)
}

/// The state flags of a grenade type's widgets, by Halo 2's grenade
/// type index: those of Halo 2's own grenade backgrounds (V:
/// `ui\hud\masterchief` widgets 0 and 1, `grenade_bkd` sequences 0 and 1,
/// shown on `+0x08` word 0 bit `0x04` and `0x08`; its text widgets
/// `frag_count` and `plasma_count` have the same bits), so each shows only
/// while its type is the selected one, as Halo 1 draws only the selected
/// type's `grhi` (E `0x000db3f5`: `[unit +0x2cc]`).
pub const GRENADE_STATES: [[u8; 20]; 2] = [
    [0x04, 0, 0, 0, 0, 0, 0, 0, 0x2a, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [0x08, 0, 0, 0, 0, 0, 0, 0, 0x26, 0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
];

/// Each Halo 1 grenade type's HUD (`grhi`), in the globals' order (the
/// type index), `None` for a type with none.
pub fn grenade_huds(map: &H1Map) -> Result<Vec<Option<H1TagId>>> {
    let Some(t) = map.tags().iter().find(|t| t.group == h1_map::Group::new(b"matg")) else {
        return Ok(Vec::new());
    };
    let b = map.tag_data(t)?;
    Ok(crate::h1::elements(map, b, grhi::GLOBALS_GRENADES, grhi::GLOBALS_GRENADE_SIZE)?
        .into_iter()
        .map(|e| crate::h1::reference(map, e, grhi::GLOBALS_GRENADE_HUD))
        .collect())
}

/// Halo 1's offset as Halo 2's. Halo 1 measures it inward from the
/// anchor's corner (E `0x000e07a0`: x times -1 when anchor bit 0, the right
/// edge, is set; y times -1 when bit 1, the bottom, is set; centre as
/// is); Halo 2 adds it in screen directions (the health strip's -108 is
/// up from a bottom anchor, docs/games/h1-runtime/health.md).
pub fn to_halo2_offset(anchor: Anchor, (x, y): (i16, i16)) -> (i16, i16) {
    let right = matches!(anchor, Anchor::TopRight | Anchor::BottomRight);
    let bottom = matches!(anchor, Anchor::BottomLeft | Anchor::BottomRight);
    (
        if right { x.saturating_neg() } else { x },
        if bottom { y.saturating_neg() } else { y },
    )
}

pub mod scope;
pub(crate) mod weapon;
use tags::weapon_hud as inputs;

/// Halo 1's weapon HUD (`wphi`) layout, from its draw (E, Halo 1's XBE,
/// `0x000db5d0`..`0x000dc0b3`, `ebx` the `wphi`; the crosshairs
/// `0x000dac68`..`0x000db374`).
pub mod wphi {
    /// The child `wphi` whose elements draw too (16-byte reference; its
    /// datum `+0x0c` is followed, `0x000dbded`).
    pub const CHILD: usize = 0x00;
    /// The anchor of the static elements, meters and numbers (`u16`; `+0x3c`
    /// is passed to the element draws as their header, `0x000dbe9a`).
    pub const ANCHOR: usize = 0x3c;
    /// Static elements (`0x000dbe4d`), `0xb4` each.
    pub const STATICS: usize = 0x60;
    /// Meters (`0x000dbeaf`), `0xb4` each.
    pub const METERS: usize = 0x6c;
    /// Numbers (`0x000dbf1e`), `0xa0` each.
    pub const NUMBERS: usize = 0x78;
    /// Crosshairs (`0x000dade0`), `0x68` each.
    pub const CROSSHAIRS: usize = 0x84;
    /// Overlay elements (`0x000dc031`..`0x000dc0b1`), `0x68` each: an
    /// entry head as the statics' (state `+0`, flags `+2`, screen type
    /// `+4`), then at `+0x24` a bitmap and its overlays
    /// ([`overlay_element`]), drawn by `0x000e16b0`.
    pub const OVERLAYS: usize = 0x90;
    /// The crosshair types any of the chain uses, a mask (`0x000da6c3`).
    pub const CROSSHAIR_TYPES: usize = 0x9c;
    /// The low thresholds (four `i16`): rounds in reserve, rounds loaded,
    /// heat (percent), battery (percent) (E `0x000db6e7`.., and the
    /// warning tests `0x000da7ab`..`0x000da9cf`, which read `+0x14`,
    /// `+0x16`, `+0x18`, `+0x1a` of the weapon's own `wphi`).
    pub const LOW: usize = 0x14;
    pub const LOW_LOADED: usize = 1;
    pub const SIZE: usize = 0xa0;
    pub const STATIC_SIZE: usize = 0xb4;
    pub const METER_SIZE: usize = 0xb4;
    pub const NUMBER_SIZE: usize = 0xa0;
    /// A number entry's flags byte: bit 0 shows the value in magazines
    /// (`0x000dbf5f`).
    pub const NUMBER_MAGAZINES: usize = 0x78;
    pub const CROSSHAIR_SIZE: usize = 0x68;
    pub const OVERLAY_SIZE: usize = 0x68;

    /// A `wphi`'s low thresholds ([`LOW`]).
    pub fn low(b: &[u8]) -> [i16; 4] {
        std::array::from_fn(|i| i16::from_le_bytes([b[LOW + 2 * i], b[LOW + 2 * i + 1]]))
    }

    /// A static, meter or number entry's head: the weapon state it reads
    /// (`i16`, an index into the states, `0x000dbe85`), its flags (bit 0:
    /// not drawn, `0x000dbe6f`), its screen type (a bit index tested
    /// against the screen mask, `0x000dbe74`); the element after it.
    pub mod entry {
        pub const STATE: usize = 0x00;
        pub const FLAGS: usize = 0x02;
        pub const SCREEN: usize = 0x04;
        pub const ELEMENT: usize = 0x24;
    }

    /// A crosshair: its type (`i16`, tested as a bit of the active types,
    /// `0x000dadf1`), screen type (`0x000dae12`), bitmap (reference, datum
    /// `+0x30`, `0x000daeba`) and overlays (block `+0x34`, `0x6c` each).
    pub mod crosshair {
        pub const TYPE: usize = 0x00;
        pub const SCREEN: usize = 0x04;
        pub const BITMAP: usize = 0x24;
        pub const OVERLAYS: usize = 0x34;
        pub const OVERLAY_SIZE: usize = 0x6c;
    }

    /// A crosshair overlay: offset (`i16` pair) and scale as an element's,
    /// colour `+0x24` (`0x000db0f2`), sequence `+0x46` (`0x000daed0`) and
    /// flags `+0x48` (bit 7: not drawn, `0x000dae63`; bit 1: no sprite,
    /// `0x000daeb2`; bit 4: spread with the weapon's error, `0x000db14d`).
    pub mod overlay {
        pub const OFFSET: usize = 0x00;
        pub const SCALE: usize = 0x04;
        pub const COLOUR: usize = 0x24;
        pub const SEQUENCE: usize = 0x46;
        pub const FLAGS: usize = 0x48;
    }

    /// An overlay element's part at entry `+0x24`, as `0x000e16b0` reads
    /// it (`edi`): the bitmap (16-byte reference, datum `+0x0c`) and its
    /// overlays (block `+0x10` count, `+0x14` address, `0x88` each).
    pub mod overlay_element {
        pub const BITMAP: usize = 0x00;
        pub const OVERLAYS: usize = 0x10;
        pub const OVERLAY_SIZE: usize = 0x88;
    }

    /// One overlay of an overlay element (`0x000e16b0`, `ebp`): offset and
    /// scale as an element's (handed to the element draw `0x000e1590` as
    /// the element is, so laid out the same way), colour `+0x24`
    /// (`0x000e1738`), frame rate `+0x44` (`0x000e174c`: 0 shows the
    /// sequence's first sprite), sequence `+0x48`, the conditions it
    /// shows on `+0x4a` (a mask tested against its state's,
    /// [`super::overlay_shown`]) and flags `+0x4c` (bit 0 flashes, bit 1
    /// not drawn, `0x000e16dd`).
    pub mod element_overlay {
        pub const OFFSET: usize = 0x00;
        pub const SCALE: usize = 0x04;
        pub const COLOUR: usize = 0x24;
        pub const FRAME_RATE: usize = 0x44;
        pub const SEQUENCE: usize = 0x48;
        pub const SHOWN_ON: usize = 0x4a;
        pub const FLAGS: usize = 0x4c;
        pub const FLAG_HIDDEN: u32 = 0x02;
    }

    /// A meter element's fill (E `0x000e20a0`): the state's value `v` (a
    /// byte) becomes `clamp(MULTIPLIER * v + OFFSET, 0, 255)`, raised to
    /// `MINIMUM`, the level the sprite's ramp is filled to.
    pub mod meter {
        pub const MINIMUM: usize = 0x45;
        pub const MULTIPLIER: usize = 0x48;
        pub const OFFSET: usize = 0x49;
    }
}

/// The weapon states Halo 1's weapon HUD reads (E `0x000db6e7`..: each
/// compared with its own low threshold, `wphi +0x14..+0x1a`, and the meters'
/// values set from them, `0x000dbc4e`..`0x000dbc99`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WeaponState {
    /// 0: the rounds in reserve (weapon state `+0x12`, against `+0x14`).
    TotalAmmo,
    /// 1: the rounds loaded (`+0x0e`, against `+0x16`).
    LoadedAmmo,
    /// 2: the heat (`+0x00`, a fraction; 0..255 to the meters, constant
    /// `0x001f0aec`; times 100 against `+0x18`).
    Heat,
    /// 3: the battery, 1 - age (`+0x04`; 0..100 to the meters and against
    /// `+0x1a`, constant `0x001f0bec`).
    Battery,
    /// 4 and 5: the same two counts of the second trigger (`+0x1c`,
    /// `+0x18`).
    SecondTotal,
    SecondLoaded,
    Other(i16),
}

impl WeaponState {
    pub fn from_halo1(v: i16) -> Self {
        match v {
            0 => Self::TotalAmmo,
            1 => Self::LoadedAmmo,
            2 => Self::Heat,
            3 => Self::Battery,
            4 => Self::SecondTotal,
            5 => Self::SecondLoaded,
            n => Self::Other(n),
        }
    }
}

/// Halo 1's crosshair types (E `0x000da70a`, the table at `0x000daa18`
/// says when each is active). 0 is the aim crosshair (V: every weapon's
/// `hud_reticles` overlay); 1 the zoom level (`0x000da775`: the unit's
/// zoom level, the overlay's sprite chosen by it; V: the sniper rifle's
/// `hud_reticles_scope` sequence 1). The rest are warnings (V: their
/// overlays are `hud_reticle_warnings`).
pub mod crosshair_type {
    pub const AIM: i16 = 0;
    pub const ZOOM_LEVEL: i16 = 1;
    /// Warnings, each with when the table at `0x000daa18` makes it active
    /// (the weapon state as [`super::WeaponState`] reads it; the thresholds
    /// are the weapon's own `wphi`'s, `+0x14..+0x1a`, [`super::wphi::LOW`])
    /// and what its sprite says (V: `hud_reticle_warnings`, the sequence
    /// each disc warning draws):
    ///
    /// - 3 (`0x000da7ab`): rounds in reserve, and rounds loaded at or
    ///   below the loaded threshold. "Reload", sequence 1.
    /// - 4 (`0x000da7d0`): the heat against its threshold. None on the disc.
    /// - 5 (`0x000da7f6`): rounds in reserve at or below their threshold, no
    ///   reload under way. None on the disc.
    /// - 6 (`0x000da814`): the battery below 1 and at or below its threshold
    ///   (percent). "Low battery", sequence 0 (the plasma pistol and rifle).
    /// - 7 (`0x000da7a1`): a reload under way (state `+0x0c`). The arrows,
    ///   sequence 9 (the Banshee's and Scorpion's guns).
    /// - 8 (`0x000da874`): no rounds loaded and none in reserve. "No
    ///   ammo", sequence 2 (`ui\hud\empty` draws "No weapon", sequence 6).
    /// - 9 (`0x000da889`): no grenades of either type, with the throw
    ///   pressed (the unit's `+0x1b8` bit `0x2000`). "No grenades", sequence 5.
    /// - 10 (`0x000da8e7`): rounds loaded, none in reserve, and the loaded
    ///   at or below their threshold. "Low ammo", sequence 7.
    /// - 18 (`0x000da855`): the battery spent (age 1.0) with the trigger
    ///   held (`+0x1b8` bit `0x800`). "Battery depleted", sequence 10.
    ///
    /// Halo 1 shows a warning for its flash time after it turns active
    /// (`0x000db052`: overlay `+0x2c`, 3 s on the disc's, three flashes of
    /// the flash colour `+0x28`, `0x000e04b0`), again while the trigger or
    /// throw is held for 8, 9 and 18.
    pub const RELOAD: i16 = 3;
    pub const LOW_BATTERY: i16 = 6;
    pub const RELOADING: i16 = 7;
    pub const NO_AMMO: i16 = 8;
    pub const NO_GRENADES: i16 = 9;
    pub const LOW_AMMO: i16 = 10;
    pub const BATTERY_DEPLETED: i16 = 18;
}

/// The conditions a weapon HUD overlay shows on (overlay `+0x4a`), as
/// Halo 1's weapon draw builds each state's mask (E `0x000db917`..
/// `0x000db9d6`, the rounds in reserve and loaded; the overlay draw
/// `0x000e16e5` shows an overlay when its mask meets its state's): 1 the
/// value is below its threshold and no reload is under way, 2 the value is
/// 0, 4 a reload is under way, 8 none of those, and 0x10 on every state,
/// always.
pub mod overlay_shown {
    pub const FLASHING: u16 = 0x01;
    pub const EMPTY: u16 = 0x02;
    pub const RELOADING: u16 = 0x04;
    pub const DEFAULT: u16 = 0x08;
    pub const ALWAYS: u16 = 0x10;
}

/// One weapon HUD entry, as read.
#[derive(Clone, Debug, PartialEq)]
pub struct WeaponEntry {
    /// The `wphi` it is in (the weapon's own or a child).
    pub wphi: H1TagId,
    pub kind: WeaponEntryKind,
    pub thresholds: [i16; 4],
    pub flash: [u8; 24],
    pub split_flags: u8,
    pub frame_period: i16,
    pub screen: u8,
    pub hidden: bool,
    pub anchor: Anchor,
    /// Halo 1's offset (from the corner inward), scale, bitmap, sequence.
    pub offset: (i16, i16),
    pub scale: [f32; 2],
    pub bitmap: Option<H1TagId>,
    pub sequence: i16,
    /// Halo 1's colour (ARGB): an element's `+0x34`, an overlay's `+0x24`.
    pub colour: u32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WeaponEntryKind {
    Static(WeaponState),
    /// A meter: its state, and its fill's minimum, multiplier and offset.
    Meter(WeaponState, [u8; 3]),
    /// A crosshair overlay: its crosshair's type, the overlay's flags.
    Crosshair(i16, u32),
    /// An overlay of a warning crosshair (types 2 and up,
    /// [`crosshair_type`]): its type, the overlay's flags, and the rounds
    /// loaded threshold of the weapon's own `wphi` (`+0x16`; Halo 1's
    /// warning test reads the weapon's `wphi`, not the child the warning is
    /// in, `0x000da67b`; V: the warnings are in the shared `master rounds`,
    /// whose thresholds are 0, the assault rifle's own 10).
    Warning(i16, u32, i16),
    /// A number (`wphi +0x78`, drawn by the number draw `0x000e1a60` as the
    /// grenade count is, E `0x000dbf1e`..`0x000dc0f0`): the state whose
    /// value it shows, the number element (its anchor the `wphi`'s, its
    /// offset Halo 1's), and whether it shows that value in magazines
    /// (entry `+0x78` bit 0: divided by the weapon's magazine size,
    /// `0x000dbf5f`..`0x000dbf77`, `0x000dc0de`).
    Number(WeaponState, Number, bool),
    /// An overlay of an overlay element (`wphi +0x90`): its state, the
    /// conditions it shows on ([`overlay_shown`]), its frame rate and its
    /// flags (V: the shared `ui\hud\master rounds` and `master plasma`
    /// draw the ammunition type icon this way, shown always).
    Overlay(WeaponState, u16, i16, u32),
}

/// Every static, meter, number, overlay and crosshair overlay of the
/// `wphi` `tag` and its children, in Halo 1's draw order (the child first,
/// `0x000dbded`).
pub fn weapon_entries(map: &H1Map, tag: H1TagId) -> Result<Vec<WeaponEntry>> {
    let mut out = Vec::new();
    let mut seen = Vec::new();
    let t = map.tag(tag)?;
    let b = crate::h1::tag_bytes(map, t, b"wphi", wphi::SIZE)?;
    let low = wphi::low(b);
    weapon_chain(map, tag, low, &mut out, &mut seen)?;
    Ok(out)
}

fn weapon_chain(
    map: &H1Map,
    tag: H1TagId,
    low: [i16; 4],
    out: &mut Vec<WeaponEntry>,
    seen: &mut Vec<H1TagId>,
) -> Result<()> {
    if seen.contains(&tag) {
        return Err(Error::Invalid("wphi chain loops".into()));
    }
    seen.push(tag);
    let t = map.tag(tag)?;
    let b = crate::h1::tag_bytes(map, t, b"wphi", wphi::SIZE)?;
    let reference = |bytes: &[u8], at| -> Result<Option<H1TagId>> {
        let r = h1_map::TagRef::read(bytes, at).ok_or(Error::Truncated("weapon HUD reference"))?;
        if r.id.is_none() {
            return Ok(None);
        }
        let target = map.tag(r.id).map_err(|e| {
            Error::Invalid(format!("{} +{at:#x} reference {:?}: {e}", t.name, r.id))
        })?;
        Ok(Some(target.id))
    };
    if let Some(child) = reference(b, wphi::CHILD)? {
        weapon_chain(map, child, low, out, seen)?;
    }
    let raw = u16::from_le_bytes([b[wphi::ANCHOR], b[wphi::ANCHOR + 1]]);
    let anchor =
        Anchor::from_halo1(raw).ok_or_else(|| Error::Invalid(format!("wphi anchor {raw}")))?;
    let el = |e: &[u8], at: usize, seq: usize| -> Result<_> {
        Ok((
            (i16_at(e, at), i16_at(e, at + 2)),
            [f32_at(e, at + 4), f32_at(e, at + 8)],
            reference(e, at + h1el::BITMAP)?,
            i16_at(e, at + seq),
        ))
    };
    let u32_at = |e: &[u8], at: usize| u32::from_le_bytes(e[at..at + 4].try_into().unwrap());
    use wphi::entry;
    for e in crate::h1::elements(map, b, wphi::STATICS, wphi::STATIC_SIZE)? {
        let (offset, scale, bitmap, sequence) = el(e, entry::ELEMENT, h1el::SEQUENCE)?;
        out.push(WeaponEntry {
            wphi: tag,
            thresholds: low,
            flash: [0; 24],
            split_flags: 0,
            frame_period: 0,
            kind: WeaponEntryKind::Static(WeaponState::from_halo1(i16_at(e, entry::STATE))),
            screen: e[entry::SCREEN],
            hidden: e[entry::FLAGS] & 1 != 0,
            anchor,
            offset,
            scale,
            bitmap,
            sequence,
            colour: u32_at(e, entry::ELEMENT + h1el::COLOUR),
        });
    }
    for e in crate::h1::elements(map, b, wphi::METERS, wphi::METER_SIZE)? {
        let (offset, scale, bitmap, sequence) = el(e, entry::ELEMENT, h1el::METER_SEQUENCE)?;
        let m = entry::ELEMENT;
        out.push(WeaponEntry {
            wphi: tag,
            thresholds: low,
            flash: [0; 24],
            split_flags: 0,
            frame_period: 0,
            kind: WeaponEntryKind::Meter(
                WeaponState::from_halo1(i16_at(e, entry::STATE)),
                [
                    e[m + wphi::meter::MINIMUM],
                    e[m + wphi::meter::MULTIPLIER],
                    e[m + wphi::meter::OFFSET],
                ],
            ),
            screen: e[entry::SCREEN],
            hidden: e[entry::FLAGS] & 1 != 0,
            anchor,
            offset,
            scale,
            bitmap,
            sequence,
            colour: u32_at(e, entry::ELEMENT + h1el::COLOUR),
        });
    }
    for e in crate::h1::elements(map, b, wphi::NUMBERS, wphi::NUMBER_SIZE)? {
        let at = entry::ELEMENT;
        let number = Number {
            anchor,
            offset: (i16_at(e, at), i16_at(e, at + 2)),
            scale: [f32_at(e, at + 4), f32_at(e, at + 8)],
            digits: e[at + number::DIGITS],
            flags: e[at + number::FLAGS],
            fraction_digits: e[at + number::FRACTION_DIGITS],
        };
        out.push(WeaponEntry {
            wphi: tag,
            thresholds: low,
            flash: [0; 24],
            split_flags: 0,
            frame_period: 0,
            kind: WeaponEntryKind::Number(
                WeaponState::from_halo1(i16_at(e, entry::STATE)),
                number,
                e[wphi::NUMBER_MAGAZINES] & 1 != 0,
            ),
            screen: e[entry::SCREEN],
            hidden: e[entry::FLAGS] & 1 != 0,
            anchor,
            offset: number.offset,
            scale: number.scale,
            bitmap: None,
            sequence: 0,
            colour: u32_at(e, at + number::COLOUR),
        });
    }
    use wphi::{crosshair, overlay};
    for c in crate::h1::elements(map, b, wphi::CROSSHAIRS, wphi::CROSSHAIR_SIZE)? {
        let bitmap = reference(c, crosshair::BITMAP)?;
        let kind = i16_at(c, crosshair::TYPE);
        for o in crate::h1::elements(map, c, crosshair::OVERLAYS, crosshair::OVERLAY_SIZE)? {
            let flags = u32::from_le_bytes(o[overlay::FLAGS..overlay::FLAGS + 4].try_into().unwrap());
            out.push(WeaponEntry {
                wphi: tag,
                thresholds: low,
                flash: o[overlay::COLOUR..overlay::COLOUR + 24].try_into().unwrap(),
                split_flags: o[0xc],
                frame_period: i16_at(o, 0x44),
                kind: match kind {
                    crosshair_type::AIM | crosshair_type::ZOOM_LEVEL => {
                        WeaponEntryKind::Crosshair(kind, flags)
                    }
                    _ => WeaponEntryKind::Warning(kind, flags, low[wphi::LOW_LOADED]),
                },
                screen: c[crosshair::SCREEN],
                hidden: flags & 0x80 != 0,
                // Crosshairs are placed from the centre (E `0x000dad9e`: the
                // header handed to their draw holds anchor 4).
                anchor: Anchor::Centre,
                offset: (i16_at(o, overlay::OFFSET), i16_at(o, overlay::OFFSET + 2)),
                scale: [f32_at(o, overlay::SCALE), f32_at(o, overlay::SCALE + 4)],
                bitmap,
                sequence: i16_at(o, overlay::SEQUENCE),
                colour: u32_at(o, overlay::COLOUR),
            });
        }
    }
    // Overlay elements, after the numbers (`0x000dc031`): each overlay
    // drawn at the wphi's anchor by the element draw (`0x000e1590`).
    use wphi::{element_overlay as eo, overlay_element as oe};
    for e in crate::h1::elements(map, b, wphi::OVERLAYS, wphi::OVERLAY_SIZE)? {
        let at = entry::ELEMENT;
        let bitmap = reference(e, at + oe::BITMAP)?;
        let state = WeaponState::from_halo1(i16_at(e, entry::STATE));
        for o in crate::h1::elements(map, &e[at..], oe::OVERLAYS, oe::OVERLAY_SIZE)? {
            out.push(WeaponEntry {
                wphi: tag,
                thresholds: low,
                flash: [0; 24],
                split_flags: 0,
                frame_period: 0,
                kind: WeaponEntryKind::Overlay(
                    state,
                    u16::from_le_bytes([o[eo::SHOWN_ON], o[eo::SHOWN_ON + 1]]),
                    i16_at(o, eo::FRAME_RATE),
                    u32_at(o, eo::FLAGS),
                ),
                screen: e[entry::SCREEN],
                hidden: e[entry::FLAGS] & 1 != 0 || u32_at(o, eo::FLAGS) & eo::FLAG_HIDDEN != 0,
                anchor,
                offset: (i16_at(o, eo::OFFSET), i16_at(o, eo::OFFSET + 2)),
                scale: [f32_at(o, eo::SCALE), f32_at(o, eo::SCALE + 4)],
                bitmap,
                sequence: i16_at(o, eo::SEQUENCE),
                colour: u32_at(o, eo::COLOUR),
            });
        }
    }
    Ok(())
}

/// A crosshair's state flags, based on Halo 2's battle rifle reticle,
/// which stays in the scope.
pub const AIM_STATE: [u8; 20] = primary_weapon_state([
    0x30, 0, 0, 0, 0x01, 0, 0, 0, 0, 0, 0x11, 0, 0, 0, 0, 0, 0, 0, 0, 0,
]);

/// A zoomed-only crosshair's state flags, based on Halo 2's scope masks
/// (V: `ui\hud\sniper_rifle` and `battle_rifle` widget 0 hide unzoomed).
pub const ZOOM_STATE: [u8; 20] = primary_weapon_state([
    0x90, 0x01, 0, 0, 0x01, 0, 0, 0, 0x40, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
]);

/// Hide on either native zoom level, including when the primary-slot show bit matches.
pub const UNZOOMED_STATE: [u8; 20] = {
    let mut state = AIM_STATE;
    state[8] |= 0x80;
    state[9] |= 0x01;
    state
};

/// Halo 2's state word C (`+0x0c` show, `+0x14` hide), as the HUD draw
/// builds it for a weapon HUD (E `0x0013a050`, `edi`; the weapon's HUD
/// state from `0x0013afa9`, filled by `0x00100520` from the weapon object)
/// and the gate `0x0013ac87` finishes it from the widget's thresholds:
///
/// - `0x01`, `0x02`, `0x04`: primary, off-hand, and stowed weapon
///   (E: `0x00139ca0`, `0x00139d00`, `0x00139dba`; V: retail panels
///   show on `0x01` or `0x02`, and backpack icons on `0x04`);
/// - `0x08`: threshold `+0x18` (a byte, as a float) above the battery's
///   age, a fraction (`0x0013ac8f`): set at any threshold of 1 or more
///   while the battery lasts, so it is no "low battery";
/// - `0x10`: rounds loaded (`[ws+6]`) below threshold `+0x19`
///   (`0x0013aca8`);
/// - `0x20`: rounds in reserve (`[ws+8]`) below threshold `+0x1a`
///   (`0x0013acbd`);
/// - `0x40`: the weapon overheated (`[ws+0x20]`, the weapon object's
///   `+0x16c` bit 1, set at `0x000fe324` when the heat reaches the
///   definition's `+0x154`, with the overheat event);
/// - `0x80`: nothing to fire: a magazine with no rounds loaded and none in
///   reserve, or the battery spent, age 1.0 (`0x0013a22b`..`0x0013a257`;
///   V: every retail weapon's `*_out` widgets show on it and the rest hide
///   on it);
/// - `0x100`, `0x200`, `0x400`: lock-on (V: the rocket launcher's
///   lockable, locking and locked widgets).
///
/// No bit says a reload is under way (`[ws+0x21]`, the first magazine's
/// state 1..6, is read only by Halo 2's own low-ammunition message,
/// `0x0013ab3e`), and none says the battery is low.
pub mod weapon_word_c {
    pub const PRIMARY: u16 = 0x01;
    pub const OFF_HAND: u16 = 0x02;
    pub const BACKPACK: u16 = 0x04;
    pub const LOADED_BELOW: u16 = 0x10;
    pub const RESERVE_BELOW: u16 = 0x20;
    pub const OVERHEATED: u16 = 0x40;
    pub const NOTHING_TO_FIRE: u16 = 0x80;
}

/// The source layout is the primary panel. The interface builder derives
/// the off-hand layout separately, keeping the same source art and inputs.
const fn primary_weapon_state(mut state: [u8; 20]) -> [u8; 20] {
    state[12] |= (weapon_word_c::OFF_HAND | weapon_word_c::BACKPACK) as u8;
    state
}

// The vehicle HUD pass has no slot bit. One of the three zoom bits is
// present on every active view (0x13a0df); exclude the other weapon slots.
pub const ACTIVE_WEAPON_STATE: [u8; 20] = primary_weapon_state([
    0xc0, 0x01, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
]);

const WEAPON_PANEL_STATE: [u8; 20] = ACTIVE_WEAPON_STATE;

/// Word A's bit that every HUD pass sets (E `0x0013a050`), and the only
/// one a crosshair needs in the vehicle pass.
pub const ANY_PASS: u16 = 0x01;

/// `state` for a widget of a vehicle weapon's HUD. A seat whose flags
/// (vehicle definition `+0x1cc`, stride `0xb0`) have bit 3 draws the
/// vehicle's weapon (`0x000cbd50`) at `0x0013afa9` in slot 4, which sets
/// none of word C's slot bits (`0x0013a050` sets `0x01`, `0x02`, `0x04` for
/// slots 1 to 3 only), so [`AIM_STATE`]'s show on C `0x01` never matches.
/// Show on word A's [`ANY_PASS`] as well, as every retail vehicle
/// crosshair does (V: `ui\hud` banshee, c_turret_ap, gauss_turret, ghost,
/// h_turret and scorpion crosshairs show on A `0x01`). The hide words stay,
/// so a zoomed-only crosshair still hides unzoomed. A hidden widget (all
/// zero) stays hidden.
pub const fn seated_state(mut state: [u8; 20]) -> [u8; 20] {
    let mut any = 0;
    let mut i = 0;
    while i < 20 {
        any |= state[i];
        i += 1;
    }
    if any != 0 {
        state[0] |= ANY_PASS as u8;
    }
    state
}

/// The zoom levels Halo 2's state words tell apart: word A `0x80` at zoom
/// level 0, `0x100` at level 1, `0x40` unzoomed (E `0x0013a0df`..
/// `0x0013a127`, the unit's zoom level `+0x3c`).
pub const ZOOM_LEVELS: usize = 2;

/// The state of the zoom-level readout at each level, based on the retail
/// sniper rifle's two readouts.
pub const ZOOM_LEVEL_STATES: [[u8; 20]; ZOOM_LEVELS] = [
    primary_weapon_state([
        0x90, 0, 0, 0, 0x01, 0, 0, 0, 0x40, 0x01, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ]),
    primary_weapon_state([
        0x10, 0x01, 0, 0, 0x01, 0, 0, 0, 0xc0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ]),
];

/// The widget of Halo 1's zoom-level readout (crosshair type 1) at zoom
/// level `level`, `bitmap` a copy of the overlay's bitmap whose sequence
/// starts at the level's sprite.
///
/// Halo 1 draws one overlay whose sprite is picked by the zoom level: the
/// type's value is the level plus 2 (`0x000da775`, the unit's zoom level
/// from `0x000f8c80`; 1 unzoomed), kept less one (`0x000da9e5`), and an
/// overlay with flag bit 2 draws only while it is above 0 and takes the
/// sprite one less again (`0x000dae69`, `0x000daf55`..`0x000daf60`): sprite
/// `level` of its sequence (V: the sniper rifle's `hud_reticles_scope`
/// sequence 1, "2x" then "10x"). A Halo 2 widget draws its sequence's first
/// sprite, so there is one widget per level, each on its own copy of the
/// bitmap and shown at that level only ([`ZOOM_LEVEL_STATES`]).
pub fn zoom_widget(
    e: &WeaponEntry,
    level: usize,
    bitmap: Option<TagId>,
    plain: TagId,
) -> std::result::Result<Widget, Skip> {
    let WeaponEntryKind::Crosshair(crosshair_type::ZOOM_LEVEL, flags) = e.kind else {
        return Err(Skip::NothingDrawn);
    };
    let state = if flags & 0x20 != 0 {
        if level != 0 {
            return Err(Skip::ZoomLevel(level));
        }
        ZOOM_STATE
    } else if flags & OVERLAY_WHEN_ZOOMED != 0 {
        *ZOOM_LEVEL_STATES.get(level).ok_or(Skip::ZoomLevel(level))?
    } else if level == 0 {
        UNZOOMED_STATE
    } else {
        *ZOOM_LEVEL_STATES
            .get(level - 1)
            .ok_or(Skip::ZoomLevel(level))?
    };
    let bitmap = bitmap.ok_or(Skip::NothingDrawn)?;
    Ok(Widget {
        name: format!("h1_zoom_level_{level}"),
        inputs: [0; 4],
        state: if e.hidden {
            [0; 20]
        } else {
            overlay_state(state, flags)
        },
        anchor: e.anchor,
        flags: 0,
        bitmap,
        shader: plain,
        sequence: i8::try_from(e.sequence).map_err(|_| Skip::Sequence(e.sequence))?,
        offset: weapon_offset(e)?,
        registration: registration(e.anchor),
        special: 0,
        scale: e.scale,
    })
}

/// Crosshair overlay flags (`wphi` crosshair overlay `+0x48`): bit 2 draws
/// only while the type's value is above 0, bit 6 only while it is 0
/// (`0x000dae69`, `0x000dae7c`). On the aim type that value is the zoom
/// (V: Halo 1's sniper rifle's scope lines, `sniper_scope_crosshairs2`,
/// have bit 2).
pub const OVERLAY_WHEN_ZOOMED: u32 = 0x04;
pub const OVERLAY_WHEN_UNZOOMED: u32 = 0x40;

fn overlay_state(mut state: [u8; 20], flags: u32) -> [u8; 20] {
    if flags & OVERLAY_WHEN_ZOOMED != 0 {
        state[8] |= 0x40;
    }
    if flags & OVERLAY_WHEN_UNZOOMED != 0 {
        state[8] |= 0x80;
        state[9] |= 1;
    }
    state
}

/// The suffix of a converted Halo 1 weapon HUD's name.
pub const WEAPON_NHDT_SUFFIX: &str = "_h1_weapon_hud";
/// The suffix of a vehicle weapon's HUD ([`seated_state`]). It ends in
/// [`WEAPON_NHDT_SUFFIX`], so the HUD editors find it as a weapon HUD.
pub const SEATED_WEAPON_NHDT_SUFFIX: &str = "_seat_h1_weapon_hud";

/// Halo 1's screen types an entry is drawn on (`entry +4`, a bit index of
/// the mask built at `0x000dbe16`): bit 1 is set with one local player,
/// bit 2 with more (split screen), bit 0 unless the engine's mode
/// `[0x0039be5c] +0x3c` is 2. The source screen selector is
/// stored at widget +0x1b and tested for each local view.
pub const SPLIT_SCREEN_ONLY: u8 = 2;

/// One native meter widget per source state. The remaining selectors carry
/// its byte transfer function (0xe213a), evaluated before the meter shader.
pub fn weapon_meter_input(s: WeaponState) -> Option<u8> {
    match s {
        WeaponState::TotalAmmo => Some(inputs::METER),
        WeaponState::LoadedAmmo => Some(inputs::METER + 1),
        WeaponState::Heat => Some(inputs::METER + 2),
        WeaponState::Battery => Some(inputs::METER + 3),
        WeaponState::SecondTotal => Some(inputs::METER + 4),
        WeaponState::SecondLoaded => Some(inputs::METER + 5),
        _ => None,
    }
}

/// A malformed source entry or a request for the wrong widget builder.
#[derive(Clone, Debug, PartialEq)]
pub enum Skip {
    Sequence(i16),
    NothingDrawn,
    MeterState(WeaponState),
    CrosshairType(i16),
    ZoomLevels,
    ZoomLevel(usize),
    Scaled([f32; 2]),
    Text,
    NumberState(WeaponState),
    Fraction,
    OverlayCondition(u16),
    Animated(i16),
}

/// The widget for weapon HUD entry `e` (its bitmap converted as
/// `bitmap`), or why it has none. Statics and meters keep Halo 1's anchor,
/// offset turned to screen directions and corner registration, as the unit
/// HUD's; crosshairs are centred on the screen and the sprite (E
/// `0x000dad9e`: their header's anchor is 4; `0x000e0330` centres the
/// sprite on anchor 4).
pub fn weapon_widget(
    e: &WeaponEntry,
    bitmap: Option<TagId>,
    meter: TagId,
    plain: TagId,
) -> std::result::Result<Widget, Skip> {
    if matches!(e.kind, WeaponEntryKind::Number(..)) {
        return Err(Skip::Text);
    }
    let statik = matches!(e.kind, WeaponEntryKind::Static(_) | WeaponEntryKind::Overlay(..));
    if let WeaponEntryKind::Overlay(_, shown, rate, _) = e.kind {
        if shown & overlay_shown::ALWAYS == 0 {
            return Err(Skip::OverlayCondition(shown));
        }
        if rate != 0 {
            return Err(Skip::Animated(rate));
        }
    }
    let bitmap = bitmap.ok_or(Skip::NothingDrawn)?;
    let (name, inputs, shader, state) = match &e.kind {
        WeaponEntryKind::Static(_) => {
            ("h1_weapon_static", [0; 4], plain, WEAPON_PANEL_STATE)
        }
        // Shown always on the active weapon.
        WeaponEntryKind::Overlay(..) => {
            ("h1_weapon_overlay", [0; 4], plain, WEAPON_PANEL_STATE)
        }
        WeaponEntryKind::Meter(s, [min, mul, add]) => {
            let input = weapon_meter_input(*s).ok_or(Skip::MeterState(*s))?;
            (
                "h1_weapon_meter",
                [input, *min, *mul, *add],
                meter,
                WEAPON_PANEL_STATE,
            )
        }
        WeaponEntryKind::Crosshair(t, flags) => match *t {
            crosshair_type::AIM if flags & OVERLAY_WHEN_UNZOOMED != 0 => {
                ("h1_crosshair", [0; 4], plain, overlay_state(UNZOOMED_STATE, *flags))
            }
            crosshair_type::AIM if flags & OVERLAY_WHEN_ZOOMED != 0 => {
                ("h1_scope", [0; 4], plain, ZOOM_STATE)
            }
            crosshair_type::AIM => ("h1_crosshair", [0; 4], plain, AIM_STATE),
            crosshair_type::ZOOM_LEVEL => return Err(Skip::ZoomLevels),
            t => return Err(Skip::CrosshairType(t)),
        },
        WeaponEntryKind::Warning(t @ 2..=18, flags, _) => (
            match *t {
                crosshair_type::RELOAD => "h1_warning_reload",
                crosshair_type::NO_AMMO | crosshair_type::BATTERY_DEPLETED => "h1_warning_empty",
                _ => "h1_weapon_warning",
            },
            [inputs::WARNING, *t as u8, *flags as u8, 0],
            plain,
            overlay_state(ACTIVE_WEAPON_STATE, *flags),
        ),
        WeaponEntryKind::Warning(t, _, _) => return Err(Skip::CrosshairType(*t)),
        WeaponEntryKind::Number(..) => unreachable!("refused above"),
    };
    Ok(Widget {
        name: name.to_owned(),
        inputs,
        state: if e.hidden || (statik && e.colour == 0) {
            [0; 20]
        } else {
            state
        },
        anchor: e.anchor,
        flags: 0,
        bitmap,
        shader,
        sequence: i8::try_from(e.sequence).map_err(|_| Skip::Sequence(e.sequence))?,
        offset: weapon_offset(e)?,
        registration: registration(e.anchor),
        special: 0,
        scale: e.scale,
    })
}

fn weapon_offset(e: &WeaponEntry) -> std::result::Result<(i16, i16), Skip> {
    if !e.scale.into_iter().all(f32::is_finite) {
        return Err(Skip::Scaled(e.scale));
    }
    Ok(to_halo2_offset(e.anchor, e.offset))
}

/// Whether a Halo 1 element's scale factors can be applied: both finite and
/// above 0 (a factor of 0 draws nothing and a negative one flips the sprite,
/// neither found on the disc; they are named errors rather than guesses).
pub fn check_scale(scale: [f32; 2]) -> std::result::Result<(), String> {
    if scale.into_iter().all(|f| f.is_finite() && f > 0.0) {
        Ok(())
    } else {
        Err(format!("scale {scale:?} is not finite and above 0"))
    }
}

/// A number element's scale as Halo 1's number draw uses it: a factor not
/// above 0 is 1.0 (E `0x000e1b58`). The weapon HUD passes 0 for it
/// (`0x000dc0d6`); the grenade HUD's argument is not verified, so a grenade
/// count whose result is not 1 stays refused.
pub fn number_scale(scale: [f32; 2]) -> [f32; 2] {
    scale.map(|f| if f > 0.0 { f } else { 1.0 })
}

/// Whether the element needs a native scale effect. H1 applies the two
/// factors to the draw basis (0xe1590), independently of placement (0xe07a0).
pub fn unscaled(scale: [f32; 2]) -> bool {
    scale == [1.0, 1.0]
}

/// The alpha of Halo 1's element colour (ARGB `+0x34`).
pub fn colour_alpha(colour: u32) -> u8 {
    (colour >> 24) as u8
}

/// The alpha a converted static element's sprite carries
/// ([`scale_alpha`]) for Halo 1's element colour `colour`, `None` when
/// Halo 1 draws nothing of it.
///
/// Halo 1's element draw (E `0x000e1320`, the draw struct's `+0x88` =
/// 7) blends in Halo 1's mode 7, whose source factor is ONE, its
/// destination factor ONE_MINUS_SRC_ALPHA and its operation ADD (E
/// `0x0007f4e0`: the tables at `0x001e9c0c`, `0x001e9c30`, `0x001e9c54`,
/// entry 7: `1`, `0x303`, `0x8006`, the D3D blend values). It writes the
/// element's colour into every vertex's diffuse (`0x000e1320`, `+0x0c`);
/// the texture is multiplied by it (inferred: the vertex layout, not the
/// texture stage setup, was read). So what lands is `tex * colour +
/// dst * (1 - tex.a * colour.a)`:
///
/// - colour `0x00000000` adds nothing and keeps all of the destination:
///   the element is not drawn at all. Halo 1's weapon HUDs give one such
///   static to every ballistic weapon (V: bloodgulch, `hud_ammo_alphas`
///   on the assault rifle, pistol, shotgun, rocket launcher, sniper rifle
///   and needler, on the "rounds loaded" state), which drew opaque in v66.
/// - alpha 0 with a colour adds the sprite's colour over the destination
///   (an additive glow): drawn at full alpha, the nearest Halo 2's
///   `widget_gradient_flash` has (it blends by alpha only).
/// - any other alpha scales the sprite's alpha (as before).
pub fn static_alpha(colour: u32) -> Option<u8> {
    match (colour, colour_alpha(colour)) {
        (0, _) => None,
        (_, 0) => Some(0xff),
        (_, a) => Some(a),
    }
}

/// Halo 1's pixels with every texel's alpha multiplied by `alpha` (of
/// 255), as Halo 1's draw multiplies the sprite by its element's colour,
/// alpha included (E `0x000e1830`: the colour `+0x34`). Halo 2's HUD shader
/// keeps the texture's alpha (`widget_gradient_flash`: `a = t0.a * c0.a`)
/// but takes no colour from the widget, so the colour's alpha goes into
/// the sprite. Every texel's alpha scales alike, so the Xbox swizzle does
/// not matter. `None` for a format whose alpha is not a byte of its own
/// (block-compressed, 16-bit, no alpha).
pub fn scale_alpha(format: h1_map::bitmap::PixelFormat, px: &mut [u8], alpha: u8) -> Option<()> {
    use h1_map::bitmap::PixelFormat as F;
    let (stride, at) = match format {
        F::A8 => (1, 0),
        // Y then A (h1bitmaps decode).
        F::A8Y8 => (2, 1),
        // B, G, R, A.
        F::A8R8G8B8 => (4, 3),
        _ => return None,
    };
    for t in px.chunks_exact_mut(stride) {
        t[at] = ((u16::from(t[at]) * u16::from(alpha) + 127) / 255) as u8;
    }
    Some(())
}

/// What Halo 2's legacy meter shader (`widget_legacy_meter`, the
/// [`METER_SHADER`] the converted meters draw through) shows of a texel:
/// its alpha plus, on the filled side, its green, at most 1.
///
/// The shader's combiners (V: `ui\hud\shaders\ammo_meter`'s pass, the
/// pixel shader definition `h2 shader` prints): stage 0 takes `t2 =
/// c0 . t0.rgb` with stage 0's `c0` fixed at `0x0000ff00` (no engine
/// constant writes it: `c0` written mask `0x2e`), so `t2` is the texel's
/// green; stage 1 sets `r0.a` from `hud_input1` less the blue, whose sign
/// picks the filled side; stage 3 takes `t1.a` from stage 3's `c1`, fixed
/// at `0xffffffff`, on the filled side; stage 4 makes the alpha `t0.a +
/// t1.a * t2`. So a filled texel's alpha is its own plus its green.
/// Halo 1's meter draw shows the alpha alone: a texel Halo 1 leaves clear
/// shows on Halo 2's filled side when its colour is not black.
pub fn legacy_meter_alpha(rgba: [u8; 4], filled: bool) -> u8 {
    let green = if filled { rgba[1] } else { 0 };
    rgba[3].saturating_add(green)
}

/// A Halo 1 meter sprite's pixels with the colour of every clear texel
/// (alpha 0) made black, so the legacy meter shader leaves them clear as
/// Halo 1 does ([`legacy_meter_alpha`]). Halo 1's meter sprites carry
/// their luminance ramp under the clear parts too (V: `hud_unit_meters`,
/// the cyborg's shield meter has 1435 clear texels with a luminance, up to
/// 254, 722 of them on the health meter's texels as Halo 1 lays the two
/// out). A visible texel is unchanged. `None` for a format whose texels
/// are not a byte each of alpha and colour (block-compressed, 16-bit, no
/// alpha); `AY8` and `A8` have no colour of their own and are left as
/// they are.
pub fn clear_meter_colour(format: h1_map::bitmap::PixelFormat, px: &mut [u8]) -> Option<()> {
    use h1_map::bitmap::PixelFormat as F;
    let (stride, alpha, colour): (usize, usize, &[usize]) = match format {
        F::A8 | F::Ay8 => return Some(()),
        // Y then A (h1bitmaps decode).
        F::A8Y8 => (2, 1, &[0]),
        // B, G, R, A.
        F::A8R8G8B8 => (4, 3, &[0, 1, 2]),
        _ => return None,
    };
    for t in px.chunks_exact_mut(stride) {
        if t[alpha] == 0 {
            for c in colour {
                t[*c] = 0;
            }
        }
    }
    Some(())
}

/// A linear `A8R8G8B8` meter sprite's pixels with the green of every
/// partly covered texel (alpha 1 to 254) cut to 0, so Halo 2's legacy
/// meter shader shows such a texel at its own alpha. The shader's alpha is
/// the texel's plus, on the filled side, its green ([`legacy_meter_alpha`]),
/// which saturates at 1: an anti-aliased edge texel carrying a luminance
/// (Halo 1's A8Y8 sprites: Y in every channel) came out fully opaque, so a
/// small sprite such as the ammo bullets drew stair-stepped, not smooth.
/// Opaque texels keep their colour (their alpha is 1 either way), and
/// blue, the fill ramp, is untouched. `None` for any other format; a
/// format without colour bytes of its own has nothing to cut and is
/// `Some`.
pub fn soften_meter_edges(format: h1_map::bitmap::PixelFormat, px: &mut [u8]) -> Option<()> {
    use h1_map::bitmap::PixelFormat as F;
    match format {
        F::A8 | F::Ay8 => Some(()),
        // B, G, R, A.
        F::A8R8G8B8 => {
            for t in px.chunks_exact_mut(4) {
                if t[3] != 0 && t[3] != 0xff {
                    t[1] = 0;
                }
            }
            Some(())
        }
        _ => None,
    }
}

/// A Halo 1 HUD image whose format has no alpha byte of its own (the
/// motion sensor's sheets are DXT, `hud_weapon_backgrounds` and
/// `hud_unit_backgrounds`), decoded with Halo 2's decoder and rewritten
/// as a linear `A8R8G8B8` image with every texel's alpha multiplied by
/// `alpha`, as [`scale_alpha`] does for byte-alpha formats. Only the top
/// level is kept (a linear image has no mip levels; HUD sprites draw at
/// their own size). Retail Halo 2 HUD bitmaps are linear `A8R8G8B8` too
/// (E: `grenade_bkd`'s images, flags `linear | 0x290`). Rows are padded to
/// Halo 2's linear pitch (64 bytes). 2D images only.
pub fn alpha_scaled_argb(
    img: &h1_map::bitmap::Image,
    pixels: &[u8],
    alpha: u8,
) -> h1_assets::bitmaps::Result<(h1_map::bitmap::Image, Vec<u8>)> {
    use h1_map::bitmap::{self as b, ImageKind, PixelFormat};
    if img.kind != ImageKind::D2 {
        return Err(h1_assets::bitmaps::Error::Unsupported(format!("HUD image type {:?}", img.kind)));
    }
    let levels = h1_assets::bitmaps::decode_image(img, pixels)?;
    let top = levels
        .iter()
        .find(|l| l.face == 0 && l.level == 0)
        .ok_or_else(|| h1_assets::bitmaps::Error::Invalid("no top level".into()))?;
    let mut argb = img.clone();
    argb.format = PixelFormat::A8R8G8B8;
    // The rows below are laid out as Halo 2's linear image, so the Custom
    // Edition external flag (a tight chain in `bitmaps.map`) goes too.
    argb.flags = (img.flags
        & !(b::FLAG_COMPRESSED | b::FLAG_PALETTIZED | b::FLAG_SWIZZLED | b::FLAG_EXTERNAL))
        | b::FLAG_LINEAR;
    argb.mip_count = 0;
    argb.depth = 1;
    let (w, h) = (top.width as usize, top.height as usize);
    // The row pitch Halo 2's descriptor gives a linear image (64-byte rows).
    let pitch = h1_assets::bitmaps::texture_desc(&argb)?.pitch as usize;
    let mut out = vec![0u8; h1_assets::bitmaps::decode::layout_len(&argb)?.max(pitch * h)];
    for y in 0..h {
        for x in 0..w {
            let s = &top.rgba[(y * w + x) * 4..][..4];
            let a = ((u16::from(s[3]) * u16::from(alpha) + 127) / 255) as u8;
            out[y * pitch + x * 4..][..4].copy_from_slice(&[s[2], s[1], s[0], a]);
        }
    }
    argb.pixel_size = out.len() as u32;
    Ok((argb, out))
}

/// A Halo 2 bitmap widget, every field of its `0x64` bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    /// `+0x00` the name (string ID), for the debug text only.
    pub name: String,
    /// `+0x04` the four inputs (`0x13ad48`).
    pub inputs: [u8; 4],
    /// `+0x08..+0x1c` state flags (`0x13ac87`).
    pub state: [u8; 20],
    /// `+0x1c` anchor, `+0x1e` flags (bits 0 and 1 mirror, `0x22b29c`).
    pub anchor: Anchor,
    pub flags: u16,
    /// `+0x20` bitmap, `+0x28` shader.
    pub bitmap: TagId,
    pub shader: TagId,
    /// `+0x30` sequence per screen mode (fullscreen, half, quarter), `+0x33`
    /// zero.
    pub sequence: i8,
    /// `+0x34..+0x40` offsets per screen mode.
    pub offset: (i16, i16),
    /// `+0x40..+0x58` registration per screen mode (fractions of the
    /// sprite's width and height).
    pub registration: [f32; 2],
    /// `+0x58` effects: none, or one scale effect ([`Widget::effects`]) when
    /// the source element's scale is not 1. `+0x60` special type, `+0x62`
    /// zero.
    pub special: u16,
    /// Halo 1's two scale factors, applied to the sprite's basis. The
    /// `nhdt` writer ([`nhdt`]) turns a scale other than 1 into the scale
    /// effect Halo 2 applies about the registration point (E `0x22be12`..
    /// `0x22beaa`); the registration is the anchor's corner, so the
    /// element keeps its Halo 1 corner and grows away from it.
    pub scale: [f32; 2],
}

impl Widget {
    /// The widget's bytes, and the offsets of its bitmap and shader
    /// references.
    pub fn bytes(&self) -> Vec<u8> {
        let mut w = vec![0u8; BITMAP_WIDGET_SIZE];
        w[widget::INPUTS..widget::INPUTS + 4].copy_from_slice(&self.inputs);
        w[widget::STATE..widget::STATE_END].copy_from_slice(&self.state);
        w[widget::ANCHOR..widget::ANCHOR + 2].copy_from_slice(&(self.anchor as u16).to_le_bytes());
        w[0x1e..0x20].copy_from_slice(&self.flags.to_le_bytes());
        w[widget::SEQUENCES..widget::SEQUENCES + 3].fill(self.sequence as u8);
        for at in widget::OFFSETS {
            w[at..at + 2].copy_from_slice(&self.offset.0.to_le_bytes());
            w[at + 2..at + 4].copy_from_slice(&self.offset.1.to_le_bytes());
        }
        for m in 0..3 {
            let at = widget::REGISTRATION + 8 * m;
            w[at..at + 4].copy_from_slice(&self.registration[0].to_le_bytes());
            w[at + 4..at + 8].copy_from_slice(&self.registration[1].to_le_bytes());
        }
        w[widget::SPECIAL..widget::SPECIAL + 2].copy_from_slice(&self.special.to_le_bytes());
        w
    }

    /// The widget's effects block element, `None` for an unscaled widget:
    /// scale flag 1 and Halo 1's two factors as constant functions in the
    /// effect's X and Y slots (`horizontal_scale_function`, `vertical_scale_function`), as the weapon
    /// interface writes them (`h1hud::weapon::Interface::bitmap`).
    pub fn effects(&self) -> Option<Block> {
        if unscaled(self.scale) {
            return None;
        }
        let mut effect = Block::new(vec![0; EFFECT_SIZE]);
        effect.put_u32(EFFECT_SCALE_FLAGS, 1);
        for (at, factor) in [EFFECT_SCALE_X, EFFECT_SCALE_Y].into_iter().zip(self.scale) {
            effect.data(at as u32, Block::new(crate::particles::constant_data(factor, None)));
        }
        Some(effect)
    }
}

/// A bitmap widget's effects element (`nhdt` `+0x58` block), `0x68` bytes.
const EFFECT_SIZE: usize = 0x68;
/// Its scale flags (`u32`; bit 0 scales the basis, E `0x22bcaf`).
const EFFECT_SCALE_FLAGS: usize = 0x00;
/// Its X and Y scale functions (data references).
const EFFECT_SCALE_X: usize = 0x10;
const EFFECT_SCALE_Y: usize = 0x24;

/// What of `bm`'s sequence `seq` a widget draws: its bounds (left, right,
/// top, bottom, fractions of the image) and registration point, image
/// fractions. A sequence with sprites draws its first sprite; one without
/// draws its first image whole (E `0x22aef0`..`0x22af3c`), registered at
/// the image's registration point (pixels).
pub fn sprite(bm: &h1_map::bitmap::Bitmap, seq: i16) -> Option<([f32; 4], [f32; 2])> {
    let s = bm.sequences.get(usize::try_from(seq).ok()?)?;
    if let Some(p) = s.sprites.first() {
        return Some((p.bounds, p.registration));
    }
    if s.image_count <= 0 {
        return None;
    }
    let img = bm.images.get(usize::try_from(s.first_image).ok()?)?;
    let (w, h) = (f32::from(img.width.max(1)), f32::from(img.height.max(1)));
    Some((
        [0.0, 1.0, 0.0, 1.0],
        [f32::from(img.registration[0]) / w, f32::from(img.registration[1]) / h],
    ))
}

/// The registration a widget gets: the sprite's corner on its anchor's
/// side (its right edge on a right anchor, its bottom on a bottom one, its
/// middle on the centre), so anchor + offset is that corner, as Halo 1
/// lays it out (E `0x000e0330`: the sprite's rectangle from the placed
/// point is `[0, w]` or `[-w, 0]` across and `[0, h]` or `[-h, 0]` down by
/// the anchor, centred for 4). Halo 1 never reads the sprite's own
/// registration point there.
pub fn registration(anchor: Anchor) -> [f32; 2] {
    match anchor {
        Anchor::TopLeft => [0.0, 0.0],
        Anchor::TopRight => [1.0, 0.0],
        Anchor::BottomLeft => [0.0, 1.0],
        Anchor::BottomRight => [1.0, 1.0],
        Anchor::Centre => [0.5, 0.5],
    }
}

/// A rectangle in HUD pixels from the anchor's point, y down: left, top,
/// right, bottom.
pub type Rect = [i32; 4];

/// The size in pixels of what `bm`'s sequence `seq` draws ([`sprite`]):
/// the sprite's bounds times its image's size, as both games take it (E
/// Halo 1 `0x000e0330`: the bounds' spans times the image's width and
/// height; Halo 2 `0x22b1b5`..`0x22b28f`: the same spans times the
/// image's `+4`, `+6`).
pub fn sprite_size(bm: &h1_map::bitmap::Bitmap, seq: i16) -> Option<(i32, i32)> {
    let (b, _) = sprite(bm, seq)?;
    let s = bm.sequences.get(usize::try_from(seq).ok()?)?;
    let image = s.sprites.first().map_or(s.first_image, |p| p.image);
    let img = bm.images.get(usize::try_from(image).ok()?)?;
    Some((
        ((b[1] - b[0]) * f32::from(img.width)).round() as i32,
        ((b[3] - b[2]) * f32::from(img.height)).round() as i32,
    ))
}

/// Where Halo 1 draws an element `size` pixels big with offset `offset`
/// (Halo 1's, inward from the corner) from its anchor's point. E, Halo 1's
/// XBE: `0x000e07a0` places the point, x times -1 on a right anchor and y
/// on a bottom one; `0x000e0330` lays the sprite from it, `[0, w]` across
/// on a left anchor, `[-w, 0]` on a right one, `[0, h]` down on a top
/// anchor, `[-h, 0]` on a bottom one, centred on the centre.
pub fn halo1_rect(anchor: Anchor, offset: (i16, i16), (w, h): (i32, i32)) -> Rect {
    let x = i32::from(if matches!(anchor, Anchor::TopRight | Anchor::BottomRight) {
        -offset.0
    } else {
        offset.0
    });
    let y = i32::from(if matches!(anchor, Anchor::BottomLeft | Anchor::BottomRight) {
        -offset.1
    } else {
        offset.1
    });
    let (x0, x1) = match anchor {
        Anchor::TopLeft | Anchor::BottomLeft => (x, x + w),
        Anchor::TopRight | Anchor::BottomRight => (x - w, x),
        Anchor::Centre => (x - w / 2, x - w / 2 + w),
    };
    let (y0, y1) = match anchor {
        Anchor::TopLeft | Anchor::TopRight => (y, y + h),
        Anchor::BottomLeft | Anchor::BottomRight => (y - h, y),
        Anchor::Centre => (y - h / 2, y - h / 2 + h),
    };
    [x0, y0, x1, y1]
}

/// Where Halo 2 draws a bitmap widget's sprite, `size` pixels big, from
/// its anchor's point (E `0x22aff1`): the point plus the widget's offset
/// for the screen mode (`+0x34`) is where the registration point lands
/// (`+0x40`, fractions of the sprite: `left + (right - left) * r`); the
/// corners lie `(bound - registration) * image size` from it.
pub fn halo2_rect(w: &Widget, (sw, sh): (i32, i32)) -> Rect {
    let x0 = i32::from(w.offset.0) - (w.registration[0] * sw as f32) as i32;
    let y0 = i32::from(w.offset.1) - (w.registration[1] * sh as f32) as i32;
    [x0, y0, x0 + sw, y0 + sh]
}

/// HUD pixels (the 640 x 480 frame) per display pixel's inverse: the
/// display pixels one HUD pixel covers, `min(w / 640, h / 480)` for a
/// `screen` of `w` x `h` display pixels (`render_bridge::ui_layout`'s
/// uniform scale, docs/engine/native-render/post/high-resolution.md "HUD and UI").
pub fn hud_scale((w, h): (f32, f32)) -> f32 {
    (w / 640.0).min(h / 480.0)
}

/// Where the anchor's point lies on a `screen` of `w` x `h` display pixels,
/// in display pixels. A corner group keeps its window corner (the pinned
/// layout) at the uniform scale, so every corner is the window's own at any
/// aspect and the centre is the window's centre.
pub fn hud_corner(anchor: Anchor, (w, h): (f32, f32)) -> (f32, f32) {
    match anchor {
        Anchor::TopLeft => (0.0, 0.0),
        Anchor::TopRight => (w, 0.0),
        Anchor::BottomLeft => (0.0, h),
        Anchor::BottomRight => (w, h),
        Anchor::Centre => (w / 2.0, h / 2.0),
    }
}

/// Where Halo 2 draws widget `w` on `screen` (display pixels), its sprite
/// `size` HUD pixels before the scale: the anchor's corner, plus the offset,
/// less the registration's share of the scaled sprite, all in HUD pixels
/// times [`hud_scale`]. Left, top, right, bottom.
pub fn halo2_screen_rect(w: &Widget, size: (i32, i32), screen: (f32, f32)) -> [f32; 4] {
    let k = hud_scale(screen);
    let (cx, cy) = hud_corner(w.anchor, screen);
    let (sw, sh) = (size.0 as f32 * w.scale[0], size.1 as f32 * w.scale[1]);
    let x0 = cx + (f32::from(w.offset.0) - w.registration[0] * sw) * k;
    let y0 = cy + (f32::from(w.offset.1) - w.registration[1] * sh) * k;
    [x0, y0, x0 + sw * k, y0 + sh * k]
}

/// Where Halo 1 draws the same element on `screen`: its anchor's corner and
/// [`halo1_rect`] of the sprite with the two scale factors applied to its
/// size (E `0x000e15f4`), from Halo 1's own offset. Left, top, right, bottom.
pub fn halo1_screen_rect(
    anchor: Anchor,
    offset: (i16, i16),
    size: (i32, i32),
    scale: [f32; 2],
    screen: (f32, f32),
) -> [f32; 4] {
    let k = hud_scale(screen);
    let (cx, cy) = hud_corner(anchor, screen);
    let (sw, sh) = (size.0 as f32 * scale[0], size.1 as f32 * scale[1]);
    // `halo1_rect` takes whole pixels; lay the scaled size out the same way
    // with the fractional size kept.
    let [x0, y0, ..] = halo1_rect(anchor, offset, (0, 0));
    let (x0, y0) = (
        x0 as f32
            - match anchor {
                Anchor::TopRight | Anchor::BottomRight => sw,
                Anchor::Centre => sw / 2.0,
                _ => 0.0,
            },
        y0 as f32
            - match anchor {
                Anchor::BottomLeft | Anchor::BottomRight => sh,
                Anchor::Centre => sh / 2.0,
                _ => 0.0,
            },
    );
    [cx + x0 * k, cy + y0 * k, cx + (x0 + sw) * k, cy + (y0 + sh) * k]
}

/// The widget for Halo 1 element `e`, its bitmap converted as `bitmap`,
/// drawn with `meter` or `plain` by its role.
pub fn widget_for(
    e: &Element,
    bitmap: TagId,
    registration: [f32; 2],
    meter: TagId,
    plain: TagId,
) -> Widget {
    let (inputs, shader) = match e.role {
        Role::Static => ([0; 4], plain),
        Role::Meter(input) => ([input, 0, 0, 0], meter),
    };
    Widget {
        name: e.name.to_owned(),
        inputs,
        state: STATE,
        anchor: e.anchor,
        flags: 0,
        bitmap,
        shader,
        sequence: e.sequence.clamp(0, i8::MAX as i16) as i8,
        offset: e.offset,
        registration,
        special: 0,
        scale: e.scale,
    }
}

/// Halo 2's text widget, `0x54` bytes in the `nhdt`'s `+0x10` block (V:
/// the retail `ui\hud\masterchief` `frag_count` and `plasma_count`; E the
/// draw `0x22aa16`, its string `0x22a871`, its caller `0x13a63d`, which
/// tests the state at `+0x08` with `0x13ac87` and reads the inputs at
/// `+0x04` with `0x13ad48`, as for a bitmap widget).
pub mod text {
    /// Name (string ID), for the debug text only.
    pub const NAME: usize = 0x00;
    /// Four input bytes; their values are the four `hud_input<n>` numbers
    /// (`0x22a89d` copies them to `0x4e6980`).
    pub const INPUTS: usize = 0x04;
    /// State flags, as a bitmap widget's (`+0x08`..`+0x1b`).
    pub const STATE: usize = 0x08;
    /// Anchor (`u16`, `0x13a690`, `0x1396c7`).
    pub const ANCHOR: usize = 0x1c;
    /// Flags (`u16`, `0x22a8a4`): [`super::TEXT_NUMBER`] draws the number
    /// [`STRING`] names; `2` pads it to two digits, `4` to three; `8` draws
    /// the player's name. Otherwise `STRING` is a text to look up.
    pub const FLAGS: usize = 0x1e;
    /// The shader (tag reference; `0x22aa2f` skips the widget without one).
    pub const SHADER: usize = 0x20;
    /// String ID: with [`super::TEXT_NUMBER`] the value it names
    /// (`0x22ace7`: `hud_input1`..`hud_input4` the inputs `+0x04`..`+0x07`).
    pub const STRING: usize = 0x28;
    /// Justification (`u16`, `0x22ac0b`): 0 the text starts at the point, 1
    /// is centred on it, 2 ends at it.
    pub const JUSTIFICATION: usize = 0x2c;
    /// The font for fullscreen, half and quarter screen (a byte each,
    /// E `0x22a9a4`..`0x22a9ae`; [`super::TEXT_FONT`]).
    pub const FONTS: usize = 0x30;
    /// The text's scale for fullscreen, half and quarter screen (`f32`
    /// each). Halo 2's draw does not read them; the native overlay scales a
    /// converted definition's text by them
    /// (`hud_kit_core::walk::TextPlace::scale`), and 0 is no scale.
    pub const SCALES: [usize; 3] = [0x34, 0x38, 0x3c];
    /// Offsets (two `i16`) for fullscreen, half and quarter screen
    /// (`0x22ab46`, `0x22ab38`, `0x22ab2a`).
    pub const OFFSETS: [usize; 3] = [0x40, 0x44, 0x48];
    pub const SIZE: usize = 0x54;
}

/// The `nhdt`'s text widgets (count, address).
pub const NHDT_TEXT_WIDGETS: usize = 0x10;
/// [`text::FLAGS`]: the widget draws a number.
pub const TEXT_NUMBER: u16 = 1;
/// [`text::JUSTIFICATION`]: the text ends at the point.
pub const JUSTIFY_RIGHT: u16 = 2;
/// The value a number widget draws: its first input (`0x22ace7`).
pub const TEXT_INPUT1: &str = "hud_input1";
/// Halo 2's grenade counts' shader (V: `frag_count`, `plasma_count`).
pub const TEXT_SHADER: &str = "ui\\hud\\shaders\\text_flash";
/// `0x13ad48`: input 20 is the frag count (HUD state `+0x38`), 21 the
/// plasma count (`+0x3a`); by Halo 2's grenade type index.
pub const INPUT_GRENADES: u8 = 20;

/// A Halo 2 text widget.
#[derive(Clone, Debug, PartialEq)]
pub struct TextWidget {
    pub name: String,
    pub inputs: [u8; 4],
    pub state: [u8; 20],
    pub anchor: Anchor,
    pub flags: u16,
    pub shader: TagId,
    /// [`text::STRING`].
    pub string: &'static str,
    pub justification: u16,
    pub offset: (i16, i16),
    /// [`text::FONTS`]: the font byte of every screen mode ([`TEXT_FONT`]).
    pub font: u8,
    /// [`text::SCALES`]: the text's scale in every screen mode; `None`
    /// writes 0, drawn at the font's own size.
    pub scale: Option<f32>,
}

impl TextWidget {
    /// The widget's bytes; the name, shader and string are fixups.
    pub fn bytes(&self) -> Vec<u8> {
        let mut w = vec![0u8; text::SIZE];
        w[text::INPUTS..text::INPUTS + 4].copy_from_slice(&self.inputs);
        w[text::STATE..text::STATE + 20].copy_from_slice(&self.state);
        w[text::ANCHOR..text::ANCHOR + 2].copy_from_slice(&(self.anchor as u16).to_le_bytes());
        w[text::FLAGS..text::FLAGS + 2].copy_from_slice(&self.flags.to_le_bytes());
        w[text::JUSTIFICATION..text::JUSTIFICATION + 2]
            .copy_from_slice(&self.justification.to_le_bytes());
        w[text::FONTS..text::FONTS + 3].fill(self.font);
        if let Some(scale) = self.scale {
            for at in text::SCALES {
                w[at..at + 4].copy_from_slice(&scale.to_le_bytes());
            }
        }
        for at in text::OFFSETS {
            w[at..at + 2].copy_from_slice(&self.offset.0.to_le_bytes());
            w[at + 2..at + 4].copy_from_slice(&self.offset.1.to_le_bytes());
        }
        w
    }
}

/// A number element's fields after the element head (offset, scale):
/// digits, flags, fraction digits (E `0x000e1a60`, `ebx` the element:
/// `+0x44`, `+0x45`, `+0x46`).
pub mod number {
    /// The colour (ARGB): the number draw's default (`ebx+0x24`,
    /// `0x000e1c85`; `+0x3c` disabled, `0x000e1c67`). A number element has
    /// no bitmap reference, so its colour stands where a bitmap element's
    /// reference does.
    pub const COLOUR: usize = 0x24;
    pub const DIGITS: usize = 0x44;
    pub const FLAGS: usize = 0x45;
    pub const FRACTION_DIGITS: usize = 0x46;
}

/// Halo 1's grenade count, the number element `grhi +0xf4` (E the number
/// draw `0x000e1a60`, `ebx` the element): offset `+0x00` and scale
/// `+0x04` as any element's, the digits `+0x44` (byte), its flags
/// `+0x45` (bit `0x04` one digit more) and fraction digits `+0x46`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Number {
    pub anchor: Anchor,
    /// Halo 1's offset, inward from the anchor's corner.
    pub offset: (i16, i16),
    pub scale: [f32; 2],
    pub digits: u8,
    pub flags: u8,
    pub fraction_digits: u8,
}

/// The grenade count of the `grhi` `b`, `None` when Halo 1 does not draw
/// it (byte `+0x138` clear, `0x000db514`).
pub fn grenade_number(b: &[u8]) -> Result<Option<Number>> {
    if b.len() < grhi::SIZE {
        return Err(Error::Truncated("grhi"));
    }
    if b[grhi::NUMBER_SHOWN] == 0 {
        return Ok(None);
    }
    let raw = u16::from_le_bytes([b[grhi::ANCHOR], b[grhi::ANCHOR + 1]]);
    let anchor =
        Anchor::from_halo1(raw).ok_or_else(|| Error::Invalid(format!("grhi anchor {raw}")))?;
    let at = grhi::NUMBER;
    Ok(Some(Number {
        anchor,
        offset: (i16_at(b, at), i16_at(b, at + 2)),
        scale: [f32_at(b, at + 4), f32_at(b, at + 8)],
        digits: b[at + number::DIGITS],
        flags: b[at + number::FLAGS],
        fraction_digits: b[at + number::FRACTION_DIGITS],
    }))
}

/// The digits tag (`hud#`) the globals (`matg`) name in their first
/// interface element (the block `+0x140`, E `0x000e1a65`, `0x000e1a77`),
/// reference `+0xb0` (datum `+0xbc`, E `0x000e1a81`): its bytes.
fn digits_tag(map: &H1Map) -> Result<&[u8]> {
    let g = map
        .tags()
        .iter()
        .find(|t| t.group == h1_map::Group::new(b"matg"))
        .ok_or_else(|| Error::Invalid("no matg".into()))?;
    let gb = map.tag_data(g)?;
    // Only the first element is read; its size is past `+0xc0`.
    let first = crate::h1::elements(map, gb, 0x140, 0xc0)?
        .into_iter()
        .next()
        .ok_or_else(|| Error::Invalid("matg has no interface element".into()))?;
    let n = crate::h1::reference(map, first, 0xb0)
        .ok_or_else(|| Error::Invalid("matg names no hud digits".into()))?;
    let t = map.tag(n)?;
    if t.group != h1_map::Group::new(b"hud#") {
        return Err(Error::Invalid(format!("matg +0xb0 is a {}", t.group)));
    }
    Ok(map.tag_data(t)?)
}

/// Halo 1's digit width, `hud#` byte `+0x11` (E `0x000e1d00`; V: 9 on
/// `ui\hud\counter`), the cell each digit of a number takes.
pub fn digit_width(map: &H1Map) -> Result<i16> {
    let w = *digits_tag(map)?.get(0x11).ok_or(Error::Truncated("hud#"))?;
    Ok(i16::from(w as i8))
}

/// Signed extra width of the decimal cell (H1 0xe1b23, 0xe1bf7, 0xe1c31).
pub(crate) fn decimal_spacing(map: &H1Map) -> Result<i16> {
    let value = *digits_tag(map)?.get(0x14).ok_or(Error::Truncated("hud#"))?;
    Ok(i16::from(value as i8))
}

/// The height of Halo 1's digit sprites: the digits bitmap (`hud#` `+0x00`)
/// sequence 0, its first sprite's height in pixels (V: 12 on
/// `ui\hud\bitmaps\combined\hud_counter_numbers`, every digit's sprite
/// the same height). Halo 1 draws each digit as its sprite at its own size
/// from the digit's point (E `0x000e1a60` through the element draw).
pub fn digit_height(map: &H1Map) -> Result<i16> {
    let b = digits_tag(map)?;
    let bm = crate::h1::reference(map, b, 0x00)
        .ok_or_else(|| Error::Invalid("hud# has no bitmap".into()))?;
    let bt = map.tag(bm)?;
    let bm = h1_map::bitmap::Bitmap::read(map, bt)?;
    let (bounds, _) = sprite(&bm, 0).ok_or_else(|| Error::Invalid("hud# bitmap draws nothing".into()))?;
    let s = bm.sequences.first().ok_or_else(|| Error::Invalid("hud# bitmap has no sequence".into()))?;
    let image = s.sprites.first().map_or(s.first_image, |p| p.image);
    let img = bm
        .images
        .get(usize::try_from(image).unwrap_or(usize::MAX))
        .ok_or_else(|| Error::Invalid("hud# sprite image".into()))?;
    Ok(((bounds[3] - bounds[2]) * f32::from(img.height)).round() as i16)
}

/// The bitmap Halo 1 draws every HUD number's digits from: `hud#` `+0x00`.
/// The number draw (E `0x000e1a60`) hands its datum (`+0x0c`) and sequence
/// 0 to the sprite pick `0x000e06f0` with the digit as the sprite index
/// (`0x000e1f8b`..`0x000e1f9f`), and draws that sprite as an element
/// (`0x000e14f0`). V: `ui\hud\bitmaps\combined\hud_counter_numbers` on
/// every map, sequence 0 of 15 sprites, 0 to 9 the digits, drawn slanted
/// (the italic is the art's; the draw has no shear).
pub fn digits_bitmap(map: &H1Map) -> Result<H1TagId> {
    let b = digits_tag(map)?;
    crate::h1::reference(map, b, 0x00).ok_or_else(|| Error::Invalid("hud# has no bitmap".into()))
}

/// The sequence of [`digits_bitmap`] a digit is a sprite of.
pub const DIGIT_SEQUENCE: i8 = 0;

/// Whether Halo 1's number `n` is drawn as digit widgets ([`digit_widgets`]):
/// a whole number of 1 to 10 digits. One with fraction digits (a decimal
/// point and the digits after it) or with flag `0x04` (a glyph cell before
/// the digits, E `0x000e1c88`..`0x000e1cf6`: sprite 13 or 14) is drawn as a
/// Halo 2 number text instead ([`weapon_number`]); none of the disc's unit
/// or grenade numbers is.
pub fn digits_drawable(n: &Number) -> bool {
    n.fraction_digits == 0
        && n.flags & 0x04 == 0
        && (1..=tags::hud_digit::MAX_PLACE + 1).contains(&n.digits)
}

/// Where Halo 1 draws digit `place` (0 the ones) of the number `n`, each
/// digit cell `w` wide (`hud#` `+0x11`): a Halo 2 offset from the same
/// anchor for a widget registered at the anchor's corner ([`registration`]),
/// as Halo 1 lays the digit's sprite out from its point (`0x000e0330`).
///
/// The ones digit stands at the start the anchor moves (E the switch
/// `0x000e1bd1`, table `0x000e2088`, after the point is placed by
/// `0x000e07a0`): on a left anchor right by `(cells - 2) * w` (`2.0` at
/// `0x001f0b04`), on a right anchor not at all, on the centre by half of
/// `(cells - 1) * w`. Each next place is one cell further left on the
/// screen (`0x000e1fd4`..`0x000e1fee`: the pen less `w` times the scale).
/// Down, the digit's point is the number's offset, its sprite below it on a
/// top anchor and above it on a bottom one.
pub fn digit_offset(n: &Number, w: i16, place: u8) -> (i16, i16) {
    let cells = i16::from(n.digits) + i16::from(n.flags & 0x04 != 0);
    let start = match n.anchor {
        Anchor::TopLeft | Anchor::BottomLeft => n.offset.0 + (cells - 2) * w,
        Anchor::TopRight | Anchor::BottomRight => n.offset.0,
        Anchor::Centre => n.offset.0 + ((cells - 1) * w) / 2,
    };
    let (x, y) = to_halo2_offset(n.anchor, (start, n.offset.1));
    (x - i16::from(place) * w, y)
}

/// Halo 1's number `n` as digit widgets (`tags::hud_digit`), ones first:
/// one per digit cell, each drawing its place of the value of `inputs` (the
/// first input) as a sprite of Halo 1's digits bitmap, converted as
/// `bitmap` ([`digits_bitmap`], [`DIGIT_SEQUENCE`]), through `shader`.
///
/// Halo 1 draws `digits` cells right to left (E `0x000e1f50`..`0x000e2014`):
/// each the value's next digit, stopping when what is left of the value
/// is 0 unless the number shows leading zeros (`+0x45` bit 0,
/// `0x000e1f5d`..`0x000e1f6f`), so 0 draws nothing without them. A digit
/// widget does the same: its place is drawn while the value reaches it, or
/// always with the pad bit. `None` when the number is not drawn this way
/// ([`digits_drawable`]).
#[allow(clippy::too_many_arguments)]
pub fn digit_widgets(
    n: &Number,
    w: i16,
    name: &str,
    inputs: [u8; 4],
    state: [u8; 20],
    bitmap: TagId,
    shader: TagId,
) -> Option<Vec<Widget>> {
    if !digits_drawable(n) {
        return None;
    }
    let pad = n.flags & 0x01 != 0;
    Some(
        (0..n.digits)
            .map(|place| Widget {
                name: name.to_owned(),
                inputs,
                state,
                anchor: n.anchor,
                flags: 0,
                bitmap,
                shader,
                sequence: DIGIT_SEQUENCE,
                offset: digit_offset(n, w, place),
                registration: registration(n.anchor),
                special: tags::hud_digit::special(place, pad),
                scale: [1.0, 1.0],
            })
            .collect(),
    )
}

/// The colour (ARGB) of the `grhi` `b`'s count ([`grenade_number`]): its
/// number element's `+0x24` ([`number::COLOUR`]).
pub fn grenade_number_colour(b: &[u8]) -> Result<u32> {
    let at = grhi::NUMBER + number::COLOUR;
    let bytes = b.get(at..at + 4).ok_or(Error::Truncated("grhi"))?;
    Ok(u32::from_le_bytes(bytes.try_into().unwrap()))
}

/// The font a Halo 2 number text draws in: the text widget's byte `+0x30`
/// (`+0x31`, `+0x32` for half and quarter screen) picks it, 0 the engine's
/// font 6 and 1 its font 8 (E `0x22a85b`, called from the string fetch
/// `0x22a9b1`; the draw `0x22aa16` sets it through `0x13edb0`). Font 6 is
/// `conduit-13` (V: `maps\fonts\font_table.txt` line 6). The converter
/// writes 0, as retail `frag_count` and `plasma_count` hold.
pub const TEXT_FONT: u8 = 0;

/// The nominal size of the font [`TEXT_FONT`] picks: `conduit-13`'s 13,
/// the size in its file's name (V: `maps\fonts\font_table.txt`). A text
/// converted from another game's Conduit of nominal size `n` draws in it
/// at `n / TEXT_FONT_SIZE` ([`text::SCALES`]), its ink ([`TEXT_DIGIT_INK`])
/// and advance scaled alike.
pub const TEXT_FONT_SIZE: f32 = 13.0;

/// The rows of `conduit-13`'s digits that have ink, from the text's top
/// (start inclusive, end exclusive). The draw (E `0x22aa16`) puts the
/// text's rectangle top at the widget's point (`+0x10` the y, the
/// measured height under it, `0x22ac83`); a glyph's bitmap top is at the
/// baseline less its y offset, which is the ascent on every glyph
/// (docs/formats/font/fonts.md), so its first row is the rectangle's top. The
/// digits' ink is rows 5 to 16 of their 21-row bitmaps (V: `0`..`9` of
/// `conduit-13`, ascent 16, descent 4; `hud_layout_disc` reads them).
pub const TEXT_DIGIT_INK: (i16, i16) = (5, 17);

/// Where a Halo 2 number text justified to end ([`JUSTIFY_RIGHT`]) is
/// placed to stand where Halo 1's number does: its x where Halo 1's last
/// digit ends, its y so the digits' ink ([`TEXT_DIGIT_INK`]) is centred on
/// Halo 1's digit sprites (`h` tall). As a Halo 2 offset from the same
/// anchor.
///
/// Across: Halo 1 draws the digits right to left, each a digit cell
/// (`hud#` digit width `w`) further left (E `0x000e1d00`..`0x000e1d18`),
/// from a start that the anchor moves (E the switch `0x000e1bd1` on the
/// anchor, table `0x000e2088`): on a left anchor right by `(cells - 2) * w`
/// (`0x000e1bd8`), where `cells` is the digits plus one with flag `0x04`;
/// on a right anchor not at all (`0x000e1c52`); centred by half of
/// `(cells - 1) * w` (`0x000e1c12`). A digit's sprite lies right of its
/// point on a left anchor, left of it on a right one and centred on it on
/// the centre (`0x000e0330`), so the number ends at the start plus `w`,
/// at the start, or at the start plus `w / 2`.
///
/// Down: Halo 1's digit sprite lies below its point on a top anchor, above
/// it on a bottom one and centred on the centre (`0x000e0330`). Halo 2's
/// text always lies below its point (E `0x22aa16`), its digits' ink rows
/// [`TEXT_DIGIT_INK`] under it. Putting that point at Halo 1's y drew the
/// ink 5 rows low, out of the bottom of the grenade indicator.
///
/// Fraction digits are not drawn by any `grhi` on the disc and are refused.
pub fn number_point(n: &Number, w: i16, h: i16) -> Result<(i16, i16)> {
    if n.fraction_digits != 0 {
        return Err(Error::Invalid("a number with fraction digits".into()));
    }
    Ok(digit_point(n, w, h, 0))
}

fn digit_point(n: &Number, w: i16, h: i16, decimal_spacing: i16) -> (i16, i16) {
    let cells = i16::from(n.digits) + i16::from(n.flags & 0x04 != 0);
    let x = match n.anchor {
        Anchor::TopLeft | Anchor::BottomLeft => n.offset.0 + (cells - 2) * w + w + decimal_spacing,
        Anchor::TopRight | Anchor::BottomRight => n.offset.0,
        Anchor::Centre => n.offset.0 + ((cells - 1) * w + decimal_spacing) / 2 + w / 2,
    };
    let (x, y) = to_halo2_offset(n.anchor, (x, n.offset.1));
    // The top of Halo 1's digit sprite, in screen directions.
    let top = match n.anchor {
        Anchor::TopLeft | Anchor::TopRight => y,
        Anchor::BottomLeft | Anchor::BottomRight => y - h,
        Anchor::Centre => y - h / 2,
    };
    let (ink0, ink1) = TEXT_DIGIT_INK;
    // Centre the ink on the sprite: top + h/2 = y' + (ink0 + ink1)/2.
    (x, top + (h - (ink0 + ink1)) / 2)
}

/// The digit widgets for grenade type `k`'s count ([`digit_widgets`]):
/// input `20 + k`, shown with that type's other widgets
/// ([`GRENADE_STATES`]), in Halo 1's digits (`bitmap`, [`digits_bitmap`]
/// converted), each cell `w` wide. A count Halo 1 does not draw as whole
/// digits ([`digits_drawable`]; none on the disc) is a named error.
pub fn grenade_digits(n: &Number, k: usize, w: i16, bitmap: TagId, shader: TagId) -> Result<Vec<Widget>> {
    let state = *GRENADE_STATES
        .get(k)
        .ok_or_else(|| Error::Invalid(format!("grenade type {k}")))?;
    let inputs = [INPUT_GRENADES + k as u8, 0, 0, 0];
    digit_widgets(n, w, &format!("h1_grenade_count_{k}"), inputs, state, bitmap, shader).ok_or_else(|| {
        Error::Invalid(format!(
            "grenade count of {} digits, {} fraction digits, flags {:#x}",
            n.digits, n.fraction_digits, n.flags
        ))
    })
}

/// The Halo 2 text input that shows the value a Halo 1 weapon number's
/// state does. Halo 1's number values (E `0x000dbc4e`..`0x000dbc99`): state
/// 0 the magazine's `+6`, state 1 its `+8` (the per-magazine HUD block
/// `0x000be2f0`: `+0x12`, `+0x0e`), state 3 `(1 - age) * 100`.
/// Halo 2's (input switch `0x0013ad48`, its weapon block from `0x0013afa9`
/// and `0x00100520`): `0x30` the block's `+6`, the magazine's `+0x22c`, its
/// rounds loaded (the same field the magnum's ammo meter divides by the
/// magazine size, `0x36`); `0x33` the block's `+8`, `0x001008f0`'s count,
/// read from the magazine's `+0x22a`, the rounds in reserve (V: retail
/// Halo 2's ammo counts, the battle rifle's, magnum's, shotgun's and
/// rocket launcher's text, read it); `0x32` `100 - age * 100`
/// (`0x0013aee3`), the battery's percentage (V: retail Halo 2's plasma
/// rifle, energy sword and sentinel beam battery counts read it). Halo 1's magazine keeps its
/// reserve and loaded rounds at `+6` and `+8`, the order Halo 2's keeps
/// them in at `+0x22a` and `+0x22c` (inferred: the same field order).
pub fn weapon_number_input(s: WeaponState) -> Option<u8> {
    match s {
        WeaponState::TotalAmmo => Some(0x33),
        WeaponState::LoadedAmmo => Some(0x30),
        WeaponState::Battery => Some(0x32),
        WeaponState::SecondTotal => Some(inputs::SECOND_RESERVE),
        WeaponState::SecondLoaded => Some(inputs::SECOND_LOADED),
        WeaponState::Heat => Some(inputs::HEAT_BYTE),
        WeaponState::Other(6) => Some(inputs::RANGE),
        WeaponState::Other(7) => Some(inputs::ELEVATION),
        _ => None,
    }
}

/// The text widget for weapon HUD number `e`, or why it has none: Halo 2
/// text on [`weapon_number_input`], standing where Halo 1's number does
/// ([`number_point`], as the grenade count), with the same state flags as
/// the rest of the weapon panel.
///
/// The number's scale is not the element's: Halo 1's number draw takes
/// its scale from its eighth argument (E `0x000e1b3d`), which the weapon
/// HUD passes as 0 (`0x000dc0d6`), and a scale not above 0 is 1.0
/// (`0x000e1b58`). The disc's weapon numbers hold 0 there (V).
///
pub fn weapon_number(
    e: &WeaponEntry,
    w: i16,
    h: i16,
    shader: TagId,
) -> std::result::Result<TextWidget, Skip> {
    weapon_number_with_spacing(e, w, h, 0, shader)
}

pub(crate) fn weapon_number_with_spacing(
    e: &WeaponEntry,
    w: i16,
    h: i16,
    decimal_spacing: i16,
    shader: TagId,
) -> std::result::Result<TextWidget, Skip> {
    let WeaponEntryKind::Number(state, n, magazines) = &e.kind else {
        return Err(Skip::NothingDrawn);
    };
    let input = weapon_number_input(*state).ok_or(Skip::NumberState(*state))?;
    let target = matches!(input, inputs::RANGE | inputs::ELEVATION);
    if n.digits > 9 || n.fraction_digits > 4 || (n.fraction_digits != 0 && (!target || *magazines))
    {
        return Err(Skip::Fraction);
    }
    let mut layout = *n;
    layout.fraction_digits = 0;
    if n.fraction_digits != 0 {
        layout.digits = n
            .digits
            .checked_add(n.fraction_digits + 1)
            .ok_or(Skip::Fraction)?;
    }
    let offset = digit_point(
        &layout,
        w,
        h,
        if n.fraction_digits == 0 {
            0
        } else {
            decimal_spacing
        },
    );
    let inputs = if *magazines {
        [inputs::MAGAZINES, input, n.digits, n.flags]
    } else if target {
        [input, n.fraction_digits, n.digits, n.flags]
    } else {
        [input, 0, 0, 0]
    };
    let state = WEAPON_PANEL_STATE;
    Ok(TextWidget {
        name: "h1_weapon_number".to_owned(),
        inputs,
        state: if e.hidden || e.colour == 0 {
            [0; 20]
        } else {
            state
        },
        anchor: n.anchor,
        flags: TEXT_NUMBER
            | match (n.flags & 1, n.digits) {
                (1, 2) => 2,
                (1, 3) => 4,
                _ => 0,
            },
        shader,
        string: TEXT_INPUT1,
        justification: JUSTIFY_RIGHT,
        offset,
        font: TEXT_FONT,
        scale: None,
    })
}

/// The `nhdt` root drawing `widgets` and `texts` and nothing else: the
/// root's reference null with its group word as on every retail `nhdt`, no
/// effects.
pub fn nhdt(widgets: &[Widget], texts: &[TextWidget]) -> Block {
    let mut root = Block::new(vec![0; NHDT_ROOT]);
    root.bytes[0..4].copy_from_slice(&u32::from_be_bytes(*b"nhdt").to_le_bytes());
    root.bytes[4..8].fill(0xff);
    let mut block = Block::new(Vec::with_capacity(widgets.len() * BITMAP_WIDGET_SIZE));
    for w in widgets {
        let at = block.bytes.len() as u32;
        block.bytes.extend(w.bytes());
        block.string_id(at, &w.name);
        block.tag_ref(at + widget::BITMAP as u32, w.bitmap);
        block.tag_ref(at + widget::SHADER as u32, w.shader);
        if let Some(effect) = w.effects() {
            block.block(at + widget::EFFECTS as u32, 1, effect);
        }
    }
    root.block(NHDT_BITMAP_WIDGETS as u32, widgets.len() as u32, block);
    if !texts.is_empty() {
        let mut block = Block::new(Vec::with_capacity(texts.len() * text::SIZE));
        for t in texts {
            let at = block.bytes.len() as u32;
            block.bytes.extend(t.bytes());
            block.string_id(at + text::NAME as u32, &t.name);
            block.tag_ref(at + text::SHADER as u32, t.shader);
            block.string_id(at + text::STRING as u32, t.string);
        }
        root.block(NHDT_TEXT_WIDGETS as u32, texts.len() as u32, block);
    }
    root
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::build::FixupKind;

    fn entry(kind: WeaponEntryKind) -> WeaponEntry {
        WeaponEntry {
            wphi: H1TagId(0),
            thresholds: [0; 4],
            flash: [0; 24],
            split_flags: 0,
            frame_period: 0,
            kind,
            screen: 0,
            hidden: false,
            anchor: Anchor::TopLeft,
            offset: (6, 21),
            scale: [1.0, 1.0],
            bitmap: Some(H1TagId(1)),
            sequence: 6,
            colour: 0xdc2896ff,
        }
    }

    #[test]
    fn a_static_of_colour_zero_is_not_drawn() {
        assert_eq!(static_alpha(0), None);
        assert_eq!(static_alpha(0xdc2896ff), Some(0xdc));
        assert_eq!(static_alpha(0xffaad5ff), Some(0xff));
        assert_eq!(static_alpha(0x002896ff), Some(0xff), "additive in Halo 1: shown");
        let mut s = entry(WeaponEntryKind::Static(WeaponState::LoadedAmmo));
        s.colour = 0;
        assert_eq!(
            weapon_widget(&s, Some(TagId(1)), TagId(2), TagId(3))
                .unwrap()
                .state,
            [0; 20]
        );
        // Meters and crosshairs keep their own colour rules.
        s.kind = WeaponEntryKind::Meter(WeaponState::LoadedAmmo, [0, 60, 1]);
        assert!(weapon_widget(&s, Some(TagId(1)), TagId(2), TagId(3)).is_ok());
    }

    fn number_entry(state: WeaponState, magazines: bool) -> WeaponEntry {
        // The disc's full-screen count (V: bloodgulch's assault rifle).
        let n = Number {
            anchor: Anchor::TopLeft,
            offset: (29, 3),
            scale: [0.0, 0.0],
            digits: 3,
            flags: 1,
            fraction_digits: 0,
        };
        WeaponEntry {
            kind: WeaponEntryKind::Number(state, n, magazines),
            screen: 1,
            offset: n.offset,
            scale: n.scale,
            bitmap: None,
            sequence: 0,
            colour: 0xff2896ff,
            ..entry(WeaponEntryKind::Static(state))
        }
    }

    #[test]
    fn sniper_decimal_spacing_follows_the_source_anchor() {
        let mut entry = number_entry(WeaponState::Other(6), false);
        for (anchor, extra) in [
            (Anchor::TopLeft, 6),
            (Anchor::Centre, 3),
            (Anchor::TopRight, 0),
        ] {
            if let WeaponEntryKind::Number(_, ref mut n, _) = entry.kind {
                n.anchor = anchor;
                n.fraction_digits = 3;
            }
            let uniform = weapon_number(&entry, 9, 12, TagId(1)).unwrap();
            let spaced = weapon_number_with_spacing(&entry, 9, 12, 6, TagId(1)).unwrap();
            assert_eq!(spaced.offset, (uniform.offset.0 + extra, uniform.offset.1));
        }
    }

    #[test]
    fn weapon_numbers_are_number_texts_on_halo2s_ammo_inputs() {
        let e = number_entry(WeaponState::TotalAmmo, false);
        let t = weapon_number(&e, 9, 12, TagId(7)).unwrap();
        assert_eq!(t.inputs, [0x33, 0, 0, 0]);
        assert_eq!(
            (t.flags, t.string, t.justification),
            (TEXT_NUMBER | 4, TEXT_INPUT1, JUSTIFY_RIGHT)
        );
        assert_eq!(
            (t.anchor, t.state, t.shader),
            (Anchor::TopLeft, WEAPON_PANEL_STATE, TagId(7)),
        );
        // Three cells from 29: the last ends at 29 + 2 * 9; the ink centred
        // on the digit sprite's rows 3..15.
        assert_eq!(t.offset, (47, -2));
        let input = |s| weapon_number(&number_entry(s, false), 9, 12, TagId(7)).map(|t| t.inputs[0]);
        assert_eq!(input(WeaponState::LoadedAmmo), Ok(0x30));
        assert_eq!(input(WeaponState::Battery), Ok(0x32));
        assert_eq!(input(WeaponState::Other(6)), Ok(inputs::RANGE));
        assert_eq!(input(WeaponState::Heat), Ok(inputs::HEAT_BYTE));
        let mags = number_entry(WeaponState::TotalAmmo, true);
        assert_eq!(
            weapon_number(&mags, 9, 12, TagId(7)).unwrap().inputs,
            [inputs::MAGAZINES, 0x33, 3, 1]
        );
        let mut e = number_entry(WeaponState::TotalAmmo, false);
        e.screen = SPLIT_SCREEN_ONLY;
        assert_eq!(weapon_number(&e, 9, 12, TagId(7)).unwrap().inputs[0], 0x33);
        e.screen = 0;
        e.colour = 0;
        assert_eq!(weapon_number(&e, 9, 12, TagId(7)).unwrap().state, [0; 20]);
        e.colour = 1;
        if let WeaponEntryKind::Number(_, n, _) = &mut e.kind {
            n.fraction_digits = 3;
        }
        assert_eq!(weapon_number(&e, 9, 12, TagId(7)), Err(Skip::Fraction));
        // Not a bitmap widget.
        let e = number_entry(WeaponState::TotalAmmo, false);
        assert_eq!(weapon_widget(&e, Some(TagId(1)), TagId(2), TagId(3)), Err(Skip::Text));
    }

    #[test]
    fn weapon_meters_read_halo2s_weapon_inputs() {
        let m = entry(WeaponEntryKind::Meter(WeaponState::LoadedAmmo, [0, 60, 1]));
        let w = weapon_widget(&m, Some(TagId(1)), TagId(2), TagId(3)).unwrap();
        assert_eq!(w.inputs, [inputs::METER + 1, 0, 60, 1]);
        assert_eq!(w.shader, TagId(2));
        assert_eq!((w.anchor, w.offset, w.registration), (Anchor::TopLeft, (6, 21), [0.0, 0.0]));
        assert_eq!(w.state, WEAPON_PANEL_STATE);
        let heat = entry(WeaponEntryKind::Meter(WeaponState::Heat, [0, 1, 0]));
        assert_eq!(
            weapon_widget(&heat, Some(TagId(1)), TagId(2), TagId(3))
                .unwrap()
                .inputs[0],
            inputs::METER + 2
        );
        let battery = entry(WeaponEntryKind::Meter(WeaponState::Battery, [0, 1, 0]));
        assert_eq!(
            weapon_widget(&battery, Some(TagId(1)), TagId(2), TagId(3))
                .unwrap()
                .inputs[0],
            inputs::METER + 3
        );
        let total = entry(WeaponEntryKind::Meter(WeaponState::TotalAmmo, [0, 1, 0]));
        assert_eq!(
            weapon_widget(&total, Some(TagId(1)), TagId(2), TagId(3))
                .unwrap()
                .inputs,
            [inputs::METER, 0, 1, 0]
        );
    }

    #[test]
    fn crosshairs_are_centred_and_scope_lines_show_zoomed() {
        let mut c = entry(WeaponEntryKind::Crosshair(crosshair_type::AIM, 1));
        c.anchor = Anchor::Centre;
        c.offset = (-30, 30);
        let w = weapon_widget(&c, Some(TagId(1)), TagId(2), TagId(3)).unwrap();
        assert_eq!((w.anchor, w.registration), (Anchor::Centre, [0.5, 0.5]));
        assert_eq!(w.offset, (-30, 30), "centre: no sign change");
        assert_eq!((w.state, w.shader, w.inputs), (AIM_STATE, TagId(3), [0; 4]));
        c.kind = WeaponEntryKind::Crosshair(crosshair_type::AIM, 6);
        assert_eq!(weapon_widget(&c, Some(TagId(1)), TagId(2), TagId(3)).unwrap().state, ZOOM_STATE);
        c.kind = WeaponEntryKind::Crosshair(crosshair_type::AIM, 0x40);
        assert_eq!(
            weapon_widget(&c, Some(TagId(1)), TagId(2), TagId(3))
                .unwrap()
                .state,
            UNZOOMED_STATE
        );
        c.kind = WeaponEntryKind::Crosshair(9, 1);
        assert_eq!(weapon_widget(&c, Some(TagId(1)), TagId(2), TagId(3)), Err(Skip::CrosshairType(9)));
    }

    fn gate_words(state: &[u8; 20], words: [u16; 4]) -> bool {
        let matches = |start| {
            words.iter().enumerate().any(|(i, &word)| {
                let at = start + 2 * i;
                u16::from_le_bytes([state[at], state[at + 1]]) & word != 0
            })
        };
        matches(0) && !matches(8)
    }

    #[test]
    fn a_seat_draws_its_vehicle_weapons_crosshair() {
        // The vehicle pass (slot 4): word A has its any-pass bit and a zoom
        // bit, word C no slot bit (E 0x0013a050).
        let unzoomed = [ANY_PASS | 0x40, 0, 0, 0];
        let zoomed = [ANY_PASS | 0x80, 0, 0, 0];
        assert!(!gate_words(&AIM_STATE, unzoomed), "hand crosshair hides in a seat");
        assert!(gate_words(&seated_state(AIM_STATE), unzoomed));
        assert!(gate_words(&seated_state(AIM_STATE), zoomed));
        assert!(gate_words(&seated_state(UNZOOMED_STATE), unzoomed));
        assert!(!gate_words(&seated_state(UNZOOMED_STATE), zoomed));
        assert!(!gate_words(&seated_state(ZOOM_STATE), unzoomed));
        assert!(gate_words(&seated_state(ZOOM_STATE), zoomed));
        assert!(gate_words(&seated_state(ACTIVE_WEAPON_STATE), unzoomed));
        assert_eq!(seated_state([0; 20]), [0; 20], "hidden stays hidden");
    }

    #[test]
    fn the_base_layout_excludes_the_other_hand_and_backpack() {
        use WeaponState::{LoadedAmmo, TotalAmmo};
        use crosshair_type::{AIM, NO_AMMO, RELOAD, ZOOM_LEVEL};
        use weapon_word_c::{BACKPACK, LOADED_BELOW, NOTHING_TO_FIRE, OFF_HAND, PRIMARY};

        let bitmap_state = |kind| {
            weapon_widget(&entry(kind), Some(TagId(1)), TagId(2), TagId(3))
                .unwrap()
                .state
        };
        let text = weapon_number(&number_entry(TotalAmmo, false), 9, 12, TagId(3)).unwrap();
        let zoom = entry(WeaponEntryKind::Crosshair(ZOOM_LEVEL, OVERLAY_WHEN_ZOOMED));
        let panel = [
            bitmap_state(WeaponEntryKind::Static(TotalAmmo)),
            bitmap_state(WeaponEntryKind::Meter(LoadedAmmo, [0, 1, 0])),
            bitmap_state(WeaponEntryKind::Overlay(
                TotalAmmo,
                overlay_shown::ALWAYS,
                0,
                0,
            )),
            text.state,
        ];
        let reticle = bitmap_state(WeaponEntryKind::Crosshair(AIM, 0));
        let scope = bitmap_state(WeaponEntryKind::Crosshair(AIM, OVERLAY_WHEN_ZOOMED));
        let reload = bitmap_state(WeaponEntryKind::Warning(RELOAD, 0, 10));
        let no_ammo = bitmap_state(WeaponEntryKind::Warning(NO_AMMO, 0, 0));
        let zoom_state = |level| {
            zoom_widget(&zoom, level, Some(TagId(1)), TagId(3))
                .unwrap()
                .state
        };
        let centre = [
            (reticle, 0x50, 0),
            (scope, 0x90, 0),
            (reload, 0x40, LOADED_BELOW),
            (no_ammo, 0x40, NOTHING_TO_FIRE),
            (zoom_state(0), 0x90, 0),
            (zoom_state(1), 0x110, 0),
        ];
        for (state, a, c) in panel
            .into_iter()
            .map(|state| (state, 0x1040, 0))
            .chain(centre)
        {
            assert!(gate_words(&state, [a, 0, c | PRIMARY, 0]));
            assert!(!gate_words(&state, [a, 0, c | OFF_HAND, 0]));
            assert!(!gate_words(&state, [a, 0, c | BACKPACK, 0]));
        }
    }

    #[test]
    fn dual_widgets_gate_each_hand_and_meet_at_the_same_aim_point() {
        use h1_contract::hud::{RETICLE_LEFT, RETICLE_RIGHT};
        use weapon_word_c::{BACKPACK, OFF_HAND, PRIMARY};
        let mut hud = weapon::Interface::new();
        let mut aim = entry(WeaponEntryKind::Crosshair(
            crosshair_type::AIM,
            OVERLAY_WHEN_UNZOOMED,
        ));
        aim.anchor = Anchor::Centre;
        aim.offset = (0, 0);
        let meter = entry(WeaponEntryKind::Meter(WeaponState::Heat, [0, 1, 0]));
        let mut dormant = meter.clone();
        dormant.hidden = true;
        for e in [&meter, &aim, &dormant] {
            let w = weapon_widget(e, Some(TagId(1)), TagId(2), TagId(3)).unwrap();
            hud.bitmap(e, w).unwrap();
        }
        let mut seat = weapon_widget(&aim, Some(TagId(1)), TagId(2), TagId(3)).unwrap();
        seat.state = seated_state(seat.state);
        hud.bitmap(&aim, seat).unwrap();
        let n = number_entry(WeaponState::TotalAmmo, false);
        let text = weapon_number(&n, 9, 12, TagId(3)).unwrap();
        let WeaponEntryKind::Number(_, number, _) = &n.kind else {
            unreachable!()
        };
        let cells =
            digit_widgets(number, 9, "n", text.inputs, text.state, TagId(1), TagId(3)).unwrap();
        for cell in cells {
            hud.bitmap(&n, cell).unwrap();
        }
        hud.text(&n, text).unwrap();
        let root = hud.build().unwrap();
        let block = |offset: usize| {
            root.fixups
                .iter()
                .find_map(|f| match &f.kind {
                    FixupKind::Block { child, .. } if f.offset == offset as u32 => {
                        Some(&child.bytes)
                    }
                    _ => None,
                })
                .unwrap()
        };
        let rows: Vec<_> = block(NHDT_BITMAP_WIDGETS)
            .chunks_exact(BITMAP_WIDGET_SIZE)
            .collect();
        assert_eq!(
            rows.len(),
            13,
            "two meters, three aim states, one dormant, one seat and six digits"
        );
        let shown = |row: &[u8], a, c| gate_words(row[8..0x1c].try_into().unwrap(), [a, 0, c, 0]);
        let texts: Vec<_> = block(NHDT_TEXT_WIDGETS).chunks_exact(text::SIZE).collect();
        assert_eq!(texts.len(), 2);
        for (place, pair) in rows[7..].chunks_exact(2).enumerate() {
            for row in pair {
                assert_eq!(
                    i16_at(row, 0x60) as u16,
                    tags::hud_digit::special(place as u8, true)
                );
            }
        }
        for (pair, offset) in [(&rows[..2], 0x34), (&texts[..], 0x40), (&rows[7..9], 0x34)] {
            assert_eq!(&pair[0][4..8], &pair[1][4..8]);
            for mode in 0..3 {
                let y = offset + mode * 4 + 2;
                assert_eq!(i16_at(pair[1], y) - i16_at(pair[0], y), 48);
            }
            for (i, row) in pair.iter().enumerate() {
                assert_eq!(shown(row, 0x50, PRIMARY), i == 0);
                assert_eq!(shown(row, 0x60, PRIMARY), i == 0);
                assert_eq!(shown(row, 0x60, OFF_HAND), i == 1);
                assert!(!shown(row, 0x60, BACKPACK));
            }
        }
        for (i, row) in rows[2..5].iter().enumerate() {
            assert_eq!(shown(row, 0x50, PRIMARY), i == 0);
            assert_eq!(shown(row, 0x60, PRIMARY), i == 1);
            assert_eq!(shown(row, 0x60, OFF_HAND), i == 2);
            assert!(!shown(row, 0x60, BACKPACK));
            assert!(!shown(row, 0xa0, OFF_HAND), "unzoomed art hides on zoom");
            assert_eq!(
                i16_at(row, 0x60) as u16,
                [0, RETICLE_RIGHT, RETICLE_LEFT][i]
            );
            for mode in 0..3 {
                assert_eq!(f32_at(row, 0x40 + 8 * mode), [0.5, 0.0, 1.0][i]);
            }
        }
        assert!(!shown(rows[5], 0x60, OFF_HAND));
        assert!(shown(rows[6], 0x41, 0));
    }

    /// Halo 2's gate (E `0x0013ac87`) over a widget's 20 state bytes, for a
    /// weapon HUD drawn first (word C `0x01`) whose weapon has `loaded`
    /// and `reserve` rounds and a battery of `age`: word C's threshold bits
    /// as the gate sets them, `0x80` as `0x0013a22b` does (a magazine of
    /// 60), the overheat bit given.
    fn gate(state: &[u8; 20], loaded: i16, reserve: i16, age: f32, overheated: bool) -> bool {
        let mut c = weapon_word_c::PRIMARY;
        if f32::from(state[16]) > age {
            c |= 0x08;
        }
        if loaded < i16::from(state[17]) {
            c |= 0x10;
        }
        if reserve < i16::from(state[18]) {
            c |= 0x20;
        }
        if overheated {
            c |= 0x40;
        }
        if (loaded == 0 && reserve == 0) || age >= 1.0 {
            c |= 0x80;
        }
        // Words A, B and D as for an unzoomed player with the weapon out
        // (none of the warnings' words).
        gate_words(state, [0x40, 0, c, 0])
    }

    #[test]
    fn the_gate_model_answers_as_retail_widgets_do() {
        // V: the retail shotgun's ammo meter (shows on C 0x01, hides on
        // C 0x06) and its `weapon_background_out` (shows on C 0x80).
        let meter = [0x10, 0, 0, 0, 0x01, 0, 0, 0, 0x20, 0x04, 0, 0, 0x06, 0, 0, 0, 0, 60, 10, 0];
        let out = [0, 0, 0, 0, 0x80, 0, 0, 0, 0x20, 0x04, 0, 0, 0x06, 0, 0, 0, 0, 0, 0, 0];
        assert!(gate(&meter, 6, 12, 0.0, false) && !gate(&out, 6, 12, 0.0, false));
        assert!(gate(&out, 0, 0, 0.0, false), "nothing to fire");
        assert!(gate(&out, 0, 0, 1.0, false) && gate(&out, 5, 5, 1.0, false), "battery spent");
    }

    #[test]
    fn every_warning_keeps_its_source_condition_flash_and_independent_axes() {
        use tags::defs::{Defs, Val, from_built};
        let native = Defs::builtin().group(map::FourCC(*b"nhdt")).unwrap();
        let mut hud = weapon::Interface::new();
        for kind in 2..=18 {
            let mut e = entry(WeaponEntryKind::Warning(kind, 1, 10));
            e.anchor = Anchor::Centre;
            e.offset = (-30, 30);
            e.scale = [1.5, 0.75];
            e.thresholds = [24, 10, 85, 15];
            e.flash[8..12].copy_from_slice(&4.05f32.to_le_bytes());
            e.screen = SPLIT_SCREEN_ONLY;
            let w = weapon_widget(&e, Some(TagId(1)), TagId(2), TagId(3)).unwrap();
            assert_eq!(w.inputs, [inputs::WARNING, kind as u8, 1, 0]);
            assert_eq!(w.offset, (-30, 30));
            assert!(gate_words(&w.state, [0x40, 0, 0, 0]), "vehicle pass");
            hud.bitmap(&e, w).unwrap();
        }
        let record = from_built(native, &hud.build().unwrap()).unwrap();
        let Some(Val::Block(rows)) = record.get("bitmap_widgets") else {
            panic!("bitmaps")
        };
        assert_eq!(rows.len(), 17 + 16, "the grenade warning belongs to the unit");
        for row in rows {
            let left = row.get("hide_when_c") == Some(&Val::Int(5));
            let y = if left { 54 } else { 30 };
            assert_eq!(
                row.get("offset_full"),
                Some(&Val::List(vec![Val::Int(-30), Val::Int(y)]))
            );
            assert_eq!(
                row.get("h1_screen"),
                Some(&Val::Int((inputs::SCREEN + 2).into()))
            );
            assert_eq!(row.at("effects[0].scale_flags"), Some(&Val::Flags(1)));
            for (axis, value) in [("horizontal_scale_function", 1.5f32), ("vertical_scale_function", 0.75)] {
                let Some(Val::Data(bytes)) = row.at(&format!("effects[0].{axis}")) else {
                    panic!("{axis}")
                };
                assert_eq!(bytes[4..8], value.to_le_bytes());
                assert_eq!(bytes[8..12], value.to_le_bytes());
            }
            let Some(Val::Data(profile)) = row.at("effects[0].rotation_function") else {
                panic!("profile")
            };
            assert_eq!(profile[..8], [24, 0, 10, 0, 85, 0, 15, 0]);
            assert_eq!(
                profile[inputs::FLASH + 8..inputs::FLASH + 12],
                4.05f32.to_le_bytes()
            );
        }
    }

    #[test]
    fn the_zoom_level_readout_is_a_widget_per_level() {
        // V: the sniper rifle's readout, `hud_reticles_scope` sequence 1 at
        // (150, 104), flag bit 2 (zoomed only).
        let mut z = entry(WeaponEntryKind::Crosshair(crosshair_type::ZOOM_LEVEL, 4));
        z.anchor = Anchor::Centre;
        z.offset = (150, 104);
        z.sequence = 1;
        assert_eq!(weapon_widget(&z, Some(TagId(1)), TagId(2), TagId(3)), Err(Skip::ZoomLevels));
        for level in 0..ZOOM_LEVELS {
            let w = zoom_widget(&z, level, Some(TagId(10 + level as u32)), TagId(3)).unwrap();
            assert_eq!((w.bitmap, w.shader, w.sequence), (TagId(10 + level as u32), TagId(3), 1));
            assert_eq!((w.anchor, w.offset, w.registration), (Anchor::Centre, (150, 104), [0.5, 0.5]));
            assert_eq!(w.state, ZOOM_LEVEL_STATES[level]);
        }
        // Shown at its own level only: word A 0x80 at level 0, 0x100 at
        // level 1, 0x40 unzoomed (the gate's show-then-hide on word A).
        let a = |st: &[u8; 20], word: u16| {
            let show = u16::from_le_bytes([st[0], st[1]]);
            let hide = u16::from_le_bytes([st[8], st[9]]);
            show & word != 0 && hide & word == 0
        };
        assert!(a(&ZOOM_LEVEL_STATES[0], 0x80) && !a(&ZOOM_LEVEL_STATES[0], 0x100 | 0x10));
        assert!(a(&ZOOM_LEVEL_STATES[1], 0x100) && !a(&ZOOM_LEVEL_STATES[1], 0x80 | 0x10));
        assert!(!a(&ZOOM_LEVEL_STATES[0], 0x40 | 0x10) && !a(&ZOOM_LEVEL_STATES[1], 0x40 | 0x10));
        assert_eq!(zoom_widget(&z, 2, Some(TagId(1)), TagId(3)), Err(Skip::ZoomLevel(2)));
        assert_eq!(zoom_widget(&z, 0, None, TagId(3)), Err(Skip::NothingDrawn));
        // Without bit 2 the first sprite is the unzoomed readout.
        z.kind = WeaponEntryKind::Crosshair(crosshair_type::ZOOM_LEVEL, 0);
        assert_eq!(
            zoom_widget(&z, 0, Some(TagId(1)), TagId(3)).unwrap().state,
            UNZOOMED_STATE
        );
        z.kind = WeaponEntryKind::Crosshair(crosshair_type::ZOOM_LEVEL, 4);
        z.screen = SPLIT_SCREEN_ONLY;
        assert_eq!(
            zoom_widget(&z, 0, Some(TagId(1)), TagId(3)).unwrap().state,
            ZOOM_LEVEL_STATES[0]
        );
        // Not a zoom readout.
        let aim = entry(WeaponEntryKind::Crosshair(crosshair_type::AIM, 1));
        assert_eq!(zoom_widget(&aim, 0, Some(TagId(1)), TagId(3)), Err(Skip::NothingDrawn));
    }

    #[test]
    fn overlays_shown_always_are_drawn_as_statics() {
        // V: the shared `master rounds` ammunition type icon, at (53, 4),
        // sequence 0, colour 0xffe6f0ff, shown always, no frame rate.
        let kind = |shown, rate| WeaponEntryKind::Overlay(WeaponState::TotalAmmo, shown, rate, 0);
        let mut o = entry(kind(overlay_shown::ALWAYS, 0));
        o.offset = (53, 4);
        o.sequence = 0;
        o.colour = 0xffe6f0ff;
        let w = weapon_widget(&o, Some(TagId(1)), TagId(2), TagId(3)).unwrap();
        assert_eq!((w.shader, w.inputs, w.state), (TagId(3), [0; 4], WEAPON_PANEL_STATE));
        assert_eq!((w.anchor, w.offset, w.sequence), (Anchor::TopLeft, (53, 4), 0));
        assert_eq!(w.registration, registration(Anchor::TopLeft));
        // Shown on a condition only, or animated: no widget.
        o.kind = kind(overlay_shown::EMPTY | overlay_shown::RELOADING, 0);
        assert_eq!(
            weapon_widget(&o, Some(TagId(1)), TagId(2), TagId(3)),
            Err(Skip::OverlayCondition(6))
        );
        o.kind = kind(overlay_shown::ALWAYS, 4);
        assert_eq!(weapon_widget(&o, Some(TagId(1)), TagId(2), TagId(3)), Err(Skip::Animated(4)));
        // Colour 0 draws nothing, as for a static.
        o.kind = kind(overlay_shown::ALWAYS, 0);
        o.colour = 0;
        assert_eq!(
            weapon_widget(&o, Some(TagId(1)), TagId(2), TagId(3))
                .unwrap()
                .state,
            [0; 20]
        );
        // The split-screen copy has the same panel state.
        o.colour = 0xffe6f0ff;
        o.screen = SPLIT_SCREEN_ONLY;
        assert_eq!(
            weapon_widget(&o, Some(TagId(1)), TagId(2), TagId(3))
                .unwrap()
                .state,
            WEAPON_PANEL_STATE
        );
    }

    #[test]
    fn hidden_entries_are_dormant_and_missing_bitmaps_fail() {
        let mut s = entry(WeaponEntryKind::Static(WeaponState::TotalAmmo));
        assert!(weapon_widget(&s, Some(TagId(1)), TagId(2), TagId(3)).is_ok());
        assert_eq!(weapon_widget(&s, None, TagId(2), TagId(3)), Err(Skip::NothingDrawn));
        s.screen = SPLIT_SCREEN_ONLY;
        assert_eq!(
            weapon_widget(&s, Some(TagId(1)), TagId(2), TagId(3))
                .unwrap()
                .state,
            WEAPON_PANEL_STATE
        );
        s.screen = 1;
        s.hidden = true;
        assert_eq!(
            weapon_widget(&s, Some(TagId(1)), TagId(2), TagId(3))
                .unwrap()
                .state,
            [0; 20]
        );
    }

    #[test]
    fn the_colours_alpha_scales_the_sprites_alpha() {
        use h1_map::bitmap::PixelFormat as F;
        let mut px = vec![0x10, 0xff, 0x20, 0x80];
        scale_alpha(F::A8Y8, &mut px, 0x28).unwrap();
        assert_eq!(px, [0x10, 0x28, 0x20, 0x14], "luminance kept, alpha times 0x28/255");
        let mut px = vec![1, 2, 3, 0xff];
        scale_alpha(F::A8R8G8B8, &mut px, 0xa0).unwrap();
        assert_eq!(px, [1, 2, 3, 0xa0]);
        assert!(scale_alpha(F::Dxt5, &mut [0; 16], 0x28).is_none());
        assert_eq!(colour_alpha(0x2806_1428), 0x28);
    }

    #[test]
    fn a_format_without_an_alpha_byte_is_rewritten_as_linear_argb() {
        use h1_map::bitmap::{self as b, Image, ImageKind, PixelFormat as F};
        // 2x2 swizzled X8R8G8B8 (a 2x2 swizzle is row order), B,G,R,X.
        let img = Image {
            width: 2,
            height: 2,
            depth: 1,
            kind: ImageKind::D2,
            format: F::X8R8G8B8,
            flags: b::FLAG_SWIZZLED | b::FLAG_POWER_OF_TWO,
            registration: [1, 1],
            mip_count: 1,
            pixel_offset: 0,
            pixel_size: 20,
            raw: [0; b::IMAGE_LEN],
        };
        let px = [1, 2, 3, 0, 4, 5, 6, 0, 7, 8, 9, 0, 10, 11, 12, 0, 13, 14, 15, 0];
        let (argb, out) = alpha_scaled_argb(&img, &px, 0x28).unwrap();
        assert_eq!(argb.format, F::A8R8G8B8);
        assert_eq!(argb.flags, b::FLAG_LINEAR | b::FLAG_POWER_OF_TWO);
        assert_eq!((argb.mip_count, argb.registration), (0, [1, 1]));
        // Rows padded to 64 bytes.
        assert_eq!(&out[..8], &[1, 2, 3, 0x28, 4, 5, 6, 0x28]);
        assert_eq!(&out[64..72], &[7, 8, 9, 0x28, 10, 11, 12, 0x28]);
        let back = h1_assets::bitmaps::decode_image(&argb, &out).unwrap();
        assert_eq!(&back[0].rgba[..8], &[3, 2, 1, 0x28, 6, 5, 4, 0x28]);
        assert_eq!(&back[0].rgba[8..], &[9, 8, 7, 0x28, 12, 11, 10, 0x28]);
    }

    fn number(anchor: Anchor, digits: u8, flags: u8) -> Number {
        Number { anchor, offset: (107, 3), scale: [1.0, 1.0], digits, flags, fraction_digits: 0 }
    }

    #[test]
    fn halo1_numbers_end_where_their_last_digit_does() {
        // The disc's grenade count: one digit, top left, (107, 3).
        // Across: the last digit's end. Down: conduit-13's digit ink (rows
        // 5..17 under the point) centred on Halo 1's 12-row digit sprites.
        assert_eq!(number_point(&number(Anchor::TopLeft, 1, 1), 9, 12).unwrap(), (107, -2));
        assert_eq!(number_point(&number(Anchor::TopLeft, 3, 0), 9, 12).unwrap(), (125, -2));
        assert_eq!(number_point(&number(Anchor::TopLeft, 2, 4), 9, 12).unwrap(), (125, -2));
        assert_eq!(number_point(&number(Anchor::BottomRight, 3, 0), 9, 12).unwrap(), (-107, -20));
        assert_eq!(number_point(&number(Anchor::Centre, 3, 0), 10, 12).unwrap(), (122, -8));
        let mut n = number(Anchor::TopLeft, 1, 0);
        n.fraction_digits = 1;
        assert!(number_point(&n, 9, 12).is_err());
    }

    #[test]
    fn a_grenade_count_is_halo1s_digits_on_its_type_input() {
        // The disc's count: one digit with leading zeros, top left, (107, 3).
        let ws = grenade_digits(&number(Anchor::TopLeft, 1, 1), 1, 9, TagId(5), TagId(7)).unwrap();
        assert_eq!(ws.len(), 1);
        let d = &ws[0];
        assert_eq!(d.inputs, [21, 0, 0, 0]);
        assert_eq!(d.state, GRENADE_STATES[1]);
        assert_eq!((d.bitmap, d.shader, d.sequence), (TagId(5), TagId(7), DIGIT_SEQUENCE));
        // The ones digit's point, 107 + (1 - 2) * 9: its sprite right of it
        // and below, registered at its top left as Halo 1 lays it out.
        assert_eq!(d.offset, (98, 3));
        assert_eq!(d.registration, [0.0, 0.0]);
        assert_eq!(tags::hud_digit::parse(d.special), Some((0, true)));
        let b = d.bytes();
        assert_eq!(&b[widget::SPECIAL..widget::SPECIAL + 2], &tags::hud_digit::special(0, true).to_le_bytes());
        assert_eq!(&b[widget::INPUTS..widget::INPUTS + 4], &[21, 0, 0, 0]);
        assert!(grenade_digits(&number(Anchor::TopLeft, 1, 1), 2, 9, TagId(5), TagId(7)).is_err());
        let mut n = number(Anchor::TopLeft, 1, 1);
        n.fraction_digits = 1;
        assert!(grenade_digits(&n, 0, 9, TagId(5), TagId(7)).is_err(), "not whole digits");
    }

    #[test]
    fn the_grenade_icons_overlays_show_by_count_as_halo1s_draw_masks_them() {
        use grenade_overlay_shown::*;
        // Low count 1 (the disc's): 0 is flashing and empty, 1 flashing,
        // 2 and up default; every count is "always".
        assert_eq!(grenade_overlay_mask(0, 1), FLASHING | EMPTY | ALWAYS);
        assert_eq!(grenade_overlay_mask(1, 1), FLASHING | ALWAYS);
        assert_eq!(grenade_overlay_mask(2, 1), DEFAULT | ALWAYS);
        // The disc's two overlays of one sprite: flashing alone and default
        // alone show at some counts; together at every count.
        assert!(!grenade_overlay_always(FLASHING, 1));
        assert!(!grenade_overlay_always(DEFAULT, 1));
        assert!(grenade_overlay_always(FLASHING | DEFAULT, 1));
        assert!(grenade_overlay_always(ALWAYS, 1));
        assert!(grenade_overlay_always(EMPTY | FLASHING | DEFAULT, 0));
        // With no low count, 0 is empty only: flashing never shows there.
        assert_eq!(grenade_overlay_mask(0, -1), EMPTY | ALWAYS);
        assert!(!grenade_overlay_always(FLASHING | DEFAULT, -1));
        assert!(grenade_overlay_always(EMPTY | DEFAULT, -1));
    }

    #[test]
    fn each_digit_stands_one_cell_left_of_the_last() {
        // Three digits top left at (107, 3): the ones at 107 + 9, then left.
        let n = number(Anchor::TopLeft, 3, 0);
        assert_eq!([0, 1, 2].map(|p| digit_offset(&n, 9, p)), [(116, 3), (107, 3), (98, 3)]);
        // The ones cell ends where Halo 1's number does.
        assert_eq!(digit_offset(&n, 9, 0).0 + 9, number_point(&n, 9, 12).unwrap().0);
        // Bottom right: the ones at the offset, in screen directions.
        let n = number(Anchor::BottomRight, 3, 0);
        assert_eq!([0, 1, 2].map(|p| digit_offset(&n, 9, p)), [(-107, -3), (-116, -3), (-125, -3)]);
        // Centred: half of (cells - 1) cells right of the offset.
        assert_eq!(digit_offset(&number(Anchor::Centre, 3, 0), 10, 0), (117, 3));
        // One widget per digit, ones first; flag 1 clear draws no leading zero.
        let ws = digit_widgets(&number(Anchor::TopLeft, 3, 0), 9, "n", [0x33, 0, 0, 0], STATE, TagId(1), TagId(2)).unwrap();
        let places: Vec<_> = ws.iter().map(|w| tags::hud_digit::parse(w.special)).collect();
        assert_eq!(places, [Some((0, false)), Some((1, false)), Some((2, false))]);
        assert_eq!(ws[2].offset, (98, 3));
        assert!(ws.iter().all(|w| w.effects().is_none()), "unscaled");
        // A glyph cell (flag 4) or fraction digits stay a Halo 2 text.
        assert!(digit_widgets(&number(Anchor::TopLeft, 2, 4), 9, "n", [0; 4], STATE, TagId(1), TagId(2)).is_none());
        let mut n = number(Anchor::TopLeft, 4, 3);
        n.fraction_digits = 3;
        assert!(!digits_drawable(&n));
    }

    #[test]
    fn a_number_text_is_written_with_its_shader_string_and_name() {
        let t = weapon_number(&number_entry(WeaponState::TotalAmmo, false), 9, 12, TagId(7)).unwrap();
        let root = nhdt(&[], &[t]);
        let child = root
            .fixups
            .iter()
            .find_map(|f| match &f.kind {
                FixupKind::Block { child, .. } if f.offset == NHDT_TEXT_WIDGETS as u32 => Some(child),
                _ => None,
            })
            .expect("text block");
        assert_eq!(child.bytes.len(), text::SIZE);
        let kinds: Vec<_> = child.fixups.iter().map(|f| (f.offset, f.kind.clone())).collect();
        assert!(kinds.contains(&(0x20, FixupKind::TagRef(TagId(7)))));
        assert!(kinds.contains(&(0x28, FixupKind::StringId(TEXT_INPUT1.into()))));
        assert!(kinds.contains(&(0x00, FixupKind::StringId("h1_weapon_number".into()))));
    }

    /// The common writer accepts an empty plan, with an empty bitmap
    /// widget block and no text block.
    #[test]
    fn an_empty_hud_plan_writes_an_empty_bitmap_block() {
        let root = nhdt(&[], &[]);
        assert_eq!(root.bytes.len(), NHDT_ROOT);
        assert_eq!(
            &root.bytes[0..4],
            &u32::from_be_bytes(*b"nhdt").to_le_bytes()
        );
        let blocks: Vec<_> = root
            .fixups
            .iter()
            .filter_map(|f| match &f.kind {
                FixupKind::Block { count, child } => Some((f.offset, *count, child.bytes.len())),
                _ => None,
            })
            .collect();
        assert_eq!(blocks, [(NHDT_BITMAP_WIDGETS as u32, 0, 0)]);
    }

    #[test]
    fn the_motion_sensor_centre_is_halo1s_placement_up_from_the_bottom_left() {
        let mut b = vec![0u8; unhi::SIZE];
        let at = unhi::MOTION_SENSOR;
        b[at..at + 2].copy_from_slice(&45i16.to_le_bytes());
        b[at + 2..at + 4].copy_from_slice(&43i16.to_le_bytes());
        b[at + 4..at + 8].copy_from_slice(&1.0f32.to_le_bytes());
        b[at + 8..at + 12].copy_from_slice(&1.0f32.to_le_bytes());
        assert_eq!(sensor_centre(&b).unwrap(), [45, -43]);
        // The scale does not move the point; one that is not finite and
        // above 0 is refused.
        b[at + 4..at + 8].copy_from_slice(&2.0f32.to_le_bytes());
        assert_eq!(sensor_centre(&b).unwrap(), [45, -43]);
        for bad in [0.0f32, -1.0, f32::NAN] {
            b[at + 4..at + 8].copy_from_slice(&bad.to_le_bytes());
            assert!(sensor_centre(&b).is_err(), "scale {bad}");
        }
        assert!(sensor_centre(&b[..at]).is_err());
    }

    #[test]
    fn halo1_offsets_point_inward_from_the_corner() {
        assert_eq!(to_halo2_offset(Anchor::TopRight, (7, 3)), (-7, 3));
        assert_eq!(to_halo2_offset(Anchor::BottomLeft, (7, 3)), (7, -3));
        assert_eq!(to_halo2_offset(Anchor::BottomRight, (7, 3)), (-7, -3));
        assert_eq!(to_halo2_offset(Anchor::TopLeft, (7, 3)), (7, 3));
        assert_eq!(to_halo2_offset(Anchor::Centre, (7, 3)), (7, 3));
    }

    #[test]
    fn halo1_anchors_map_to_the_same_corners() {
        assert_eq!(Anchor::from_halo1(1), Some(Anchor::TopRight));
        assert_eq!(Anchor::from_halo1(0), Some(Anchor::TopLeft));
        assert_eq!(Anchor::from_halo1(2), Some(Anchor::BottomLeft));
        assert_eq!(Anchor::from_halo1(4), Some(Anchor::Centre));
        assert_eq!(Anchor::from_halo1(5), None);
    }

    #[test]
    fn halo2_places_each_anchor_as_halo1_does() {
        for anchor in [
            Anchor::TopLeft,
            Anchor::TopRight,
            Anchor::BottomLeft,
            Anchor::BottomRight,
            Anchor::Centre,
        ] {
            let mut e = element(Role::Static);
            e.anchor = anchor;
            e.offset = to_halo2_offset(anchor, (36, 17));
            let w = widget_for(&e, TagId(1), registration(anchor), TagId(2), TagId(3));
            assert_eq!(halo2_rect(&w, (88, 14)), halo1_rect(anchor, (36, 17), (88, 14)), "{anchor:?}");
        }
        // The cyborg's health meter: 36 in from the right, 17 down.
        assert_eq!(halo1_rect(Anchor::TopRight, (36, 17), (88, 14)), [-124, 17, -36, 31]);
    }

    #[test]
    fn clear_meter_texels_lose_their_colour_and_stay_clear() {
        use h1_map::bitmap::PixelFormat as F;
        // A8Y8: Y then A. A clear texel with luminance shows in Halo 2's
        // filled part; once black it does not.
        let mut px = vec![200, 0, 90, 255, 30, 0x40];
        assert_eq!(legacy_meter_alpha([200, 200, 200, 0], true), 200);
        assert_eq!(legacy_meter_alpha([200, 200, 200, 0], false), 0);
        clear_meter_colour(F::A8Y8, &mut px).unwrap();
        assert_eq!(px, [0, 0, 90, 255, 30, 0x40], "visible texels unchanged");
        assert_eq!(legacy_meter_alpha([0, 0, 0, 0], true), 0);
        let mut px = vec![1, 2, 3, 0, 4, 5, 6, 7];
        clear_meter_colour(F::A8R8G8B8, &mut px).unwrap();
        assert_eq!(px, [0, 0, 0, 0, 4, 5, 6, 7]);
        assert!(clear_meter_colour(F::Dxt5, &mut [0; 16]).is_none());
        assert!(clear_meter_colour(F::Ay8, &mut [0; 4]).is_some());
    }

    #[test]
    fn partly_covered_meter_texels_show_at_their_own_alpha() {
        use h1_map::bitmap::PixelFormat as F;
        // B, G, R, A: an edge texel (alpha 0x60, luminance 0xc0) would show
        // at 0x60 + 0xc0 saturated; with its green cut it shows at 0x60.
        let mut px = vec![0xc0, 0xc0, 0xc0, 0x60, 0xc0, 0xc0, 0xc0, 0xff, 0, 0, 0, 0];
        soften_meter_edges(F::A8R8G8B8, &mut px).unwrap();
        assert_eq!(px, [0xc0, 0, 0xc0, 0x60, 0xc0, 0xc0, 0xc0, 0xff, 0, 0, 0, 0]);
        assert_eq!(legacy_meter_alpha([0xc0, 0, 0xc0, 0x60], true), 0x60);
        assert_eq!(legacy_meter_alpha([0xc0, 0xc0, 0xc0, 0xff], true), 0xff);
        assert!(soften_meter_edges(F::A8, &mut [1]).is_some());
        assert!(soften_meter_edges(F::A8Y8, &mut [0; 2]).is_none());
    }

    #[test]
    fn registration_is_the_corner_on_the_anchors_side() {
        assert_eq!(registration(Anchor::TopRight), [1.0, 0.0]);
        assert_eq!(registration(Anchor::BottomLeft), [0.0, 1.0]);
        assert_eq!(registration(Anchor::Centre), [0.5, 0.5]);
    }

    fn element(role: Role) -> Element {
        Element {
            name: "h1_shield_meter",
            role,
            anchor: Anchor::TopRight,
            offset: (-7, 1),
            scale: [1.0, 1.0],
            bitmap: H1TagId(0),
            sequence: 3,
            colour: 0,
        }
    }

    fn scaled_element(raw_anchor: u16, scale: [f32; 2]) -> (Element, Widget) {
        let anchor = Anchor::from_halo1(raw_anchor).unwrap();
        let e = Element {
            anchor,
            offset: to_halo2_offset(anchor, (14, 9)),
            scale,
            ..element(Role::Static)
        };
        let w = widget_for(&e, TagId(1), registration(anchor), TagId(2), TagId(3));
        (e, w)
    }

    const SCREENS: [(f32, f32); 3] = [(640.0, 480.0), (1120.0, 480.0), (2520.0, 1080.0)];

    #[test]
    fn each_halo1_anchor_maps_to_its_screen_corner_at_4_3_and_21_9() {
        // Halo 1's enumeration: 0 top left, 1 top right, 2 bottom left,
        // 3 bottom right, 4 centre (E `0x000e07a0`, `0x000e0330`).
        let size = (40, 20);
        for (raw, corner) in [(0u16, "tl"), (1, "tr"), (2, "bl"), (3, "br")] {
            for screen in [(640.0, 480.0), (1120.0, 480.0)] {
                let (w, h) = screen;
                let (e, widget) = scaled_element(raw, [1.0, 1.0]);
                let rect = halo2_screen_rect(&widget, size, screen);
                // The sprite's outer corner is the window's corner, 14 and 9
                // HUD pixels in from it.
                let (x_edge, y_edge) = match corner {
                    "tl" => (rect[0], rect[1]),
                    "tr" => (rect[2], rect[1]),
                    "bl" => (rect[0], rect[3]),
                    _ => (rect[2], rect[3]),
                };
                let (want_x, want_y) = match corner {
                    "tl" => (14.0, 9.0),
                    "tr" => (w - 14.0, 9.0),
                    "bl" => (14.0, h - 9.0),
                    _ => (w - 14.0, h - 9.0),
                };
                assert_eq!((x_edge, y_edge), (want_x, want_y), "{corner} on {screen:?}");
                assert_eq!(
                    rect,
                    halo1_screen_rect(e.anchor, (14, 9), size, [1.0, 1.0], screen),
                    "{corner} on {screen:?}"
                );
            }
        }
        for screen in [(640.0, 480.0), (1120.0, 480.0)] {
            let (e, widget) = scaled_element(4, [1.0, 1.0]);
            let rect = halo2_screen_rect(&widget, size, screen);
            // Centred on the window's centre, moved by the offset.
            assert_eq!(
                [(rect[0] + rect[2]) / 2.0, (rect[1] + rect[3]) / 2.0],
                [screen.0 / 2.0 + 14.0, screen.1 / 2.0 + 9.0]
            );
            assert_eq!(rect, halo1_screen_rect(e.anchor, (14, 9), size, [1.0, 1.0], screen));
        }
    }

    #[test]
    fn a_scaled_element_keeps_its_halo1_size_relative_to_the_screen_height() {
        let size = (40, 20);
        let scale = [2.0, 0.5];
        for raw in 0..=4 {
            let (e, widget) = scaled_element(raw, scale);
            for screen in SCREENS {
                let rect = halo2_screen_rect(&widget, size, screen);
                // The size is the sprite's times the factors, in HUD pixels
                // of 1/480 of the screen's height.
                let height = screen.1;
                let (across, down) = ((rect[2] - rect[0]) / height, (rect[3] - rect[1]) / height);
                assert!((across - 80.0 / 480.0).abs() < 1e-5, "{raw} on {screen:?}");
                assert!((down - 10.0 / 480.0).abs() < 1e-5, "{raw} on {screen:?}");
                // And lies where Halo 1 puts the scaled sprite.
                let want = halo1_screen_rect(e.anchor, (14, 9), size, scale, screen);
                for (got, want) in rect.into_iter().zip(want) {
                    assert!((got - want).abs() < 1e-3, "{raw} on {screen:?}: {rect:?} {want:?}");
                }
            }
        }
    }

    #[test]
    fn a_scaled_element_writes_one_scale_effect_and_an_unscaled_one_none() {
        use tags::effects::function::{Function, FunctionType};
        let (_, plain) = scaled_element(1, [1.0, 1.0]);
        assert!(plain.effects().is_none());
        let (_, scaled) = scaled_element(1, [2.0, 0.25]);
        let root = nhdt(&[plain, scaled], &[]);
        let FixupKind::Block { child: widgets, .. } = &root.fixups[0].kind else {
            panic!("widget block")
        };
        let effects: Vec<_> = widgets
            .fixups
            .iter()
            .filter_map(|f| match &f.kind {
                FixupKind::Block { count, child } => Some((f.offset, *count, child)),
                _ => None,
            })
            .collect();
        assert_eq!(effects.len(), 1, "only the scaled widget has effects");
        let (at, count, effect) = effects[0];
        assert_eq!((at as usize, count), (BITMAP_WIDGET_SIZE + widget::EFFECTS, 1));
        assert_eq!(effect.bytes.len(), 0x68);
        assert_eq!(effect.bytes[0..4], 1u32.to_le_bytes());
        for (slot, want) in [(0x10u32, 2.0f32), (0x24, 0.25)] {
            let data = effect
                .fixups
                .iter()
                .find_map(|f| match &f.kind {
                    FixupKind::Data(d) if f.offset == slot => Some(d),
                    _ => None,
                })
                .expect("scale function");
            let function = Function::parse(&data.bytes).unwrap();
            assert_eq!((function.kind, function.range), (FunctionType::Constant, [want, want]));
        }
    }

    #[test]
    fn scales_are_checked_and_a_number_reads_a_factor_not_above_0_as_1() {
        assert!(check_scale([1.0, 1.0]).is_ok() && check_scale([2.5, 0.25]).is_ok());
        for bad in [[0.0, 1.0], [1.0, -1.0], [f32::NAN, 1.0], [1.0, f32::INFINITY]] {
            assert!(check_scale(bad).is_err(), "{bad:?}");
        }
        assert_eq!(number_scale([0.0, 0.0]), [1.0, 1.0]);
        assert_eq!(number_scale([-3.0, 2.0]), [1.0, 2.0]);
        assert!(unscaled(number_scale([0.0, 0.0])) && !unscaled(number_scale([2.0, 0.0])));
    }

    #[test]
    fn a_meter_reads_its_input_through_the_meter_shader() {
        let w = widget_for(&element(Role::Meter(17)), TagId(1), [1.0, 0.0], TagId(2), TagId(3));
        let b = w.bytes();
        assert_eq!(b.len(), BITMAP_WIDGET_SIZE);
        assert_eq!(b[widget::INPUTS..widget::INPUTS + 4], [17, 0, 0, 0]);
        assert_eq!(w.shader, TagId(2));
        // Not Halo 2's shield meter code, no effects.
        assert_eq!(b[widget::SPECIAL..widget::SPECIAL + 2], [0, 0]);
        assert!(b[widget::EFFECTS..widget::EFFECTS + 8].iter().all(|x| *x == 0));
        assert_eq!(b[widget::STATE..widget::STATE_END], STATE);
        assert_eq!(b[widget::ANCHOR..widget::ANCHOR + 2], [0, 0]);
        assert_eq!(b[widget::SEQUENCES..widget::SEQUENCES + 4], [3, 3, 3, 0]);
        for at in widget::OFFSETS {
            assert_eq!(crate::health_hud::offset(&b, at), (-7, 1));
        }
        assert_eq!(f32_at(&b, widget::REGISTRATION), 1.0);
        assert_eq!(f32_at(&b, widget::REGISTRATION + 0x14), 0.0);
        let s = widget_for(&element(Role::Static), TagId(1), [0.0; 2], TagId(2), TagId(3));
        assert_eq!(s.inputs, [0; 4]);
        assert_eq!(s.shader, TagId(3));
    }

    #[test]
    fn the_nhdt_holds_only_the_widgets_written() {
        let ws: Vec<_> = [Role::Static, Role::Meter(16)]
            .iter()
            .map(|r| widget_for(&element(*r), TagId(1), [0.0; 2], TagId(2), TagId(3)))
            .collect();
        let root = nhdt(&ws, &[]);
        assert_eq!(root.bytes.len(), NHDT_ROOT);
        assert_eq!(&root.bytes[0..8], b"tdhn\xff\xff\xff\xff");
        // Bitmap widgets only: the text and effects blocks stay empty.
        assert!(root.bytes[0x10..NHDT_ROOT].iter().all(|b| *b == 0));
        let (_, child) = root
            .fixups
            .iter()
            .find_map(|f| match &f.kind {
                FixupKind::Block { child, .. } => Some((f.offset, child)),
                _ => None,
            })
            .expect("widget block");
        assert_eq!(child.bytes.len(), 2 * BITMAP_WIDGET_SIZE);
        let refs = child
            .fixups
            .iter()
            .filter(|f| matches!(f.kind, FixupKind::TagRef(_)))
            .count();
        assert_eq!(refs, 4);
    }

    /// The map builds after the conversion (fresh, from scratch) read every
    /// tag through the schema and rewrite what it calls a pointer. Every
    /// field the converter writes as a value (inputs, state words and
    /// thresholds, anchor, flags, sequences, offsets, registration, special;
    /// a text's justification and font) must be no schema field, or it
    /// comes out changed: v83's "Reload" thresholds at `+0x18` were taken
    /// for a raw pointer and showed the warning on a full magazine.
    #[test]
    fn the_values_written_are_bytes_to_the_map_builds() {
        use tags::schema::{Field, Schema};
        let nhdt = &Schema::builtin().groups[&map::FourCC(*b"nhdt")];
        let block = |at: u32| match &nhdt.fields[&at] {
            Field::Block(c) => c.clone(),
            f => panic!("nhdt +{at:#x} is {f:?}"),
        };
        // The fields the converter fixes up: the name, the bitmap and
        // shader references (bitmap widgets); the name, shader and string
        // (texts); and the bitmap widgets' effects block, left empty.
        let cases = [
            (
                block(NHDT_BITMAP_WIDGETS as u32),
                BITMAP_WIDGET_SIZE,
                vec![0, widget::BITMAP, widget::SHADER, widget::EFFECTS],
            ),
            (
                block(NHDT_TEXT_WIDGETS as u32),
                text::SIZE,
                vec![text::NAME, text::SHADER, text::STRING, 0x4c],
            ),
        ];
        for (s, size, fixed) in cases {
            assert_eq!(s.size as usize, size);
            for (&o, f) in &s.fields {
                assert!(
                    fixed.contains(&(o as usize)),
                    "+{o:#x} is a schema {f:?} the converter writes as a value"
                );
            }
        }
    }
}
