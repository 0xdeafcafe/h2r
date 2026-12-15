//! Halo 1's health meter in a player unit's HUD (`nhdt`), added or removed
//! by the build for the sandbox's `health`
//! (docs/games/h1-runtime/health.md, "HUD").
//!
//! One bitmap widget made from the shield meter's: the body's vitality on
//! HUD input 17 and the HUD clock on input 2, through `ammo_meter`. It
//! keeps the shield meter's anchor, flags, offsets and effects and draws
//! the bitmap [`crate::sandbox_health_meter`] fits to the HUD's shield
//! plate ([`plate_of`]): a band of segments around the plate.
//!
//! Its special type gives its colours ([`health_widget`]): the shield
//! meter's own on either plate, yellow at half and a red flash at a
//! quarter (`hud_kit_core::walk::vitality_colour`).
//!
//! An empty legacy shield meter and the frame laid on it flash red
//! ([`shield_warning`]).

use h1_convert::health_hud::{
    INPUT_BODY, INPUT_CLOCK, INPUT_SHIELD, METER_SHADER, METER_SUFFIX, SPECIAL_SHIELD_METER, STRIP_BITMAP,
};
use map::FourCC;
use tags::defs::{Record, Target, Val};
use tags::repo::TagKey;

use crate::sandbox_health_meter::{Layer, Meter, Plate, Side};

const WIDGETS: &str = "bitmap_widgets";
const OFFSETS: [&str; 3] = ["offset_full", "offset_half", "offset_quarter"];
const SEQUENCES: [&str; 3] = ["sequence_full", "sequence_half", "sequence_quarter"];
const REGISTRATIONS: [&str; 3] = ["registration_full", "registration_half", "registration_quarter"];
/// The widget flags that mirror or repeat the art (`0x22b29c`: bits 0 and
/// 1 mirror, 2 and 3 draw mirrored copies, 4 extends). The meter is fitted
/// to a plate drawn once, as stored.
const REDRAWN: i64 = 0x1f;

/// The meter's shader (`ammo_meter`), Halo 2's own.
pub fn shader() -> TagKey {
    TagKey::new(FourCC(*b"shad"), METER_SHADER)
}

fn int(w: &Record, field: &str) -> i64 {
    match w.get(field) {
        Some(Val::Int(n)) => *n,
        Some(Val::Enum(n) | Val::Flags(n)) => i64::from(*n),
        _ => 0,
    }
}

fn key_of(w: &Record, field: &str) -> Option<TagKey> {
    match w.get(field) {
        Some(Val::Ref { target: Target::Key(k), .. }) => Some(k.clone()),
        _ => None,
    }
}

/// Whether `w` is the build's meter (it draws a bitmap the build wrote).
fn is_meter(w: &Record) -> bool {
    key_of(w, "bitmap").is_some_and(|k| k.path.ends_with(METER_SUFFIX))
}

/// Whether `w` is the converter's health widget: input 17 drawing the
/// energy sword's strip (`h1_convert::health_hud`).
fn is_strip(w: &Record) -> bool {
    int(w, "input_1") == i64::from(INPUT_BODY) && key_of(w, "bitmap").is_some_and(|k| k.path == STRIP_BITMAP)
}

fn offset(w: &Record, field: &str) -> Option<(i16, i16)> {
    match w.get(field) {
        Some(Val::List(l)) => match l.as_slice() {
            [Val::Int(x), Val::Int(y)] => Some((*x as i16, *y as i16)),
            _ => None,
        },
        _ => None,
    }
}

fn set(w: &mut Record, field: &str, v: Val) -> Result<(), String> {
    w.set(field, v).map_err(|e| format!("{field}: {e}"))
}

fn registration(w: &Record, field: &str) -> (f32, f32) {
    match w.get(field) {
        Some(Val::List(l)) => match l.as_slice() {
            [Val::Float(x), Val::Float(y)] => (*x, *y),
            _ => (0.0, 0.0),
        },
        _ => (0.0, 0.0),
    }
}

fn legacy_shield(w: &Record, ammo: &TagKey) -> bool {
    let special = int(w, "special");
    (special == 0 || special == i64::from(hud_kit_core::walk::DEPLETION_METER))
        && int(w, "input_1") == i64::from(INPUT_SHIELD)
        && key_of(w, "shader").as_ref() == Some(ammo)
}

/// The shield meter of `widgets`: the special type 5 widget, or an
/// ordinary meter on the shield input drawn through `ammo` (the converted
/// Halo 3 shield). A shield-driven flash or mask alone is no placement.
fn find_shield<'a>(widgets: &'a [Record], ammo: &TagKey) -> Option<&'a Record> {
    widgets
        .iter()
        .find(|w| int(w, "special") == i64::from(SPECIAL_SHIELD_METER))
        .or_else(|| widgets.iter().find(|w| legacy_shield(w, ammo)))
}

/// Whether `w` is laid on `meter`: the same anchor, flags, registrations,
/// offsets and effects, so its image is drawn from the meter's own point.
fn laid_on(w: &Record, meter: &Record) -> bool {
    let same = |field: &str| w.get(field) == meter.get(field);
    same("anchor") && same("flags") && same("effects") && REGISTRATIONS.into_iter().all(same) && OFFSETS.into_iter().all(same)
}

/// Whether `w` reads no input and has no special type.
fn idle(w: &Record) -> bool {
    int(w, "special") == 0 && ["input_1", "input_2", "input_3", "input_4"].iter().all(|f| int(w, f) == 0)
}

/// A plain legacy meter has no native shield warning. Give it the HUD
/// clock as a second input, leaving its first input and ramp intact, and
/// the special type the walk flashes it red on while it is empty
/// (`walk::DEPLETION_METER`). An idle widget laid on it ([`laid_on`]: its
/// frame) gets the meter's two inputs and `walk::DEPLETION_FRAME`, so it
/// turns red with the meter. Leave an authored second input and the native
/// layered meter alone.
pub fn shield_warning(nhdt: &mut Record, ammo: &TagKey) -> Result<bool, String> {
    let Some(Val::Block(widgets)) = nhdt.get_mut(WIDGETS) else { return Ok(false) };
    if widgets.iter().any(|w| int(w, "special") == i64::from(SPECIAL_SHIELD_METER)) {
        return Ok(false);
    }
    let mut changed = false;
    for w in widgets.iter_mut() {
        if int(w, "input_2") == 0 && legacy_shield(w, ammo) {
            set(w, "special", Val::Int(hud_kit_core::walk::DEPLETION_METER.into()))?;
            set(w, "input_2", Val::Int(INPUT_CLOCK.into()))?;
            changed = true;
        }
    }
    let warned = |w: &Record| int(w, "special") == i64::from(hud_kit_core::walk::DEPLETION_METER) && legacy_shield(w, ammo);
    let frames: Vec<usize> = (0..widgets.len())
        .filter(|&i| {
            let w = &widgets[i];
            idle(w) && key_of(w, "bitmap").is_some() && widgets.iter().any(|meter| warned(meter) && laid_on(w, meter))
        })
        .collect();
    for i in frames {
        let w = &mut widgets[i];
        set(w, "special", Val::Int(hud_kit_core::walk::DEPLETION_FRAME.into()))?;
        set(w, "input_1", Val::Int(INPUT_SHIELD.into()))?;
        set(w, "input_2", Val::Int(INPUT_CLOCK.into()))?;
        changed = true;
    }
    Ok(changed)
}

/// What `w` draws in each screen mode; `None` when it draws no bitmap.
fn layer(w: &Record, ammo: &TagKey) -> Result<Option<Layer>, String> {
    let Some(bitmap) = key_of(w, "bitmap") else { return Ok(None) };
    let mut sequences = [0; 3];
    let mut offsets = [(0, 0); 3];
    for mode in 0..3 {
        sequences[mode] = int(w, SEQUENCES[mode]);
        offsets[mode] =
            offset(w, OFFSETS[mode]).ok_or_else(|| format!("a widget drawing {bitmap} has no {}", OFFSETS[mode]))?;
    }
    Ok(Some(Layer { bitmap, sequences, offsets, legacy: key_of(w, "shader").as_ref() == Some(ammo) }))
}

/// Whether `w` is drawn on the shield meter's basis: the same anchor,
/// flags, registrations and effects, and, where effects scale the art
/// about the widget's point, the same point. Its image is then a whole
/// number of the shield image's texels from it in every screen mode.
fn with_shield(w: &Record, shield: &Record) -> bool {
    let same = |field: &str| w.get(field) == shield.get(field);
    let fixed = matches!(shield.get("effects"), Some(Val::Block(effects)) if effects.is_empty());
    same("anchor")
        && same("flags")
        && same("effects")
        && REGISTRATIONS.into_iter().all(same)
        && (fixed || OFFSETS.into_iter().all(same))
}

/// The side of its plate a HUD's band wraps, from the shield meter's
/// anchor (`0x1396c7`): over a plate at the bottom of the screen, under
/// one at the top, so the band's open side is the one the screen's edge
/// is on.
fn side(anchor: i64) -> Result<Side, String> {
    match anchor {
        0 | 1 => Ok(Side::Below),
        2 | 3 => Ok(Side::Above),
        other => Err(format!(
            "the shield meter is anchored at {other}, not a corner of the screen: the health meter has no side of it to wrap"
        )),
    }
}

/// The shield plate of `nhdt` the meter is fitted to: its shield meter
/// and every other bitmap widget drawn on the same basis
/// ([`with_shield`]). `Ok(None)` when the HUD has the meter already, or
/// draws its own body meter (input 17, other than the converter's strip);
/// an error when it has no shield meter to take the gate and place from.
pub fn plate_of(nhdt: &Record, ammo: &TagKey) -> Result<Option<Plate>, String> {
    let Some(Val::Block(widgets)) = nhdt.get(WIDGETS) else {
        return Err("the HUD has no bitmap widgets".into());
    };
    if widgets.iter().any(|w| is_meter(w) || (int(w, "input_1") == i64::from(INPUT_BODY) && !is_strip(w))) {
        return Ok(None);
    }
    let shield = find_shield(widgets, ammo).ok_or("the HUD has no shield meter")?;
    let own = layer(shield, ammo)?.ok_or("the shield meter draws no bitmap")?;
    let side = side(int(shield, "anchor"))?;
    if int(shield, "flags") & REDRAWN != 0 {
        return Err(format!(
            "the shield meter is drawn mirrored or repeated (flags {:#x}): the health meter is fitted to a plate drawn once",
            int(shield, "flags")
        ));
    }
    let mut others = Vec::new();
    for w in widgets {
        if std::ptr::eq(w, shield) || is_strip(w) || !with_shield(w, shield) {
            continue;
        }
        if let Some(found) = layer(w, ammo)? {
            others.push(found);
        }
    }
    let mut at = [(0.0, 0.0); 3];
    for (slot, field) in at.iter_mut().zip(REGISTRATIONS) {
        *slot = registration(shield, field);
    }
    Ok(Some(Plate { shield: own, others, registration: at, side }))
}

/// The health widget, made from the shield meter's record: `meter`'s
/// bitmap through `ammo`, filled by the body, at the place the fit gives
/// each screen mode.
///
/// Its special type is `walk::LAYERED_VITALITY_METER` beside the layered
/// shield meter (special type 5), whose colour the walk then gives it, the
/// Elite's for an Elite. Beside a legacy shield meter it is
/// `walk::VITALITY_METER`: both draw through `ammo`, in its one colour.
fn health_widget(shield: &Record, meter: &Meter, ammo: &TagKey) -> Result<Record, String> {
    let mut w = shield.clone();
    set(&mut w, "input_1", Val::Int(INPUT_BODY.into()))?;
    set(&mut w, "input_2", Val::Int(INPUT_CLOCK.into()))?;
    for f in ["input_3", "input_4"] {
        set(&mut w, f, Val::Int(0))?;
    }
    let special = if int(shield, "special") == i64::from(SPECIAL_SHIELD_METER) {
        hud_kit_core::walk::LAYERED_VITALITY_METER
    } else {
        hud_kit_core::walk::VITALITY_METER
    };
    set(&mut w, "special", Val::Int(special.into()))?;
    for ((seq, reg), placed) in SEQUENCES.iter().zip(REGISTRATIONS).zip(&meter.modes) {
        set(&mut w, seq, Val::Int(placed.sequence))?;
        let (x, y) = placed.registration;
        set(&mut w, reg, Val::List(vec![Val::Float(x), Val::Float(y)]))?;
    }
    for (f, k) in [("bitmap", &meter.bitmap.key), ("shader", ammo)] {
        set(&mut w, f, Val::Ref { group: k.group.as_u32(), target: Target::Key(k.clone()) })?;
    }
    Ok(w)
}

/// `nhdt` with the health widget added after its last widget, drawing
/// `meter`, in place of the converter's strip where it has one.
/// `Ok(false)` when it has the meter already, or draws its own body meter
/// (input 17); an error when it has no shield meter to take the gate and
/// place from.
pub fn add_health(nhdt: &mut Record, meter: &Meter, ammo: &TagKey) -> Result<bool, String> {
    if plate_of(nhdt, ammo)?.is_none() {
        return Ok(false);
    }
    let Some(Val::Block(widgets)) = nhdt.get_mut(WIDGETS) else {
        return Err("the HUD has no bitmap widgets".into());
    };
    let shield = find_shield(widgets, ammo).ok_or("the HUD has no shield meter")?;
    let health = health_widget(shield, meter, ammo)?;
    widgets.retain(|w| !is_strip(w));
    widgets.push(health);
    Ok(true)
}

/// `nhdt` without its health widget (the build's or the converter's);
/// whether it had one.
pub fn remove_health(nhdt: &mut Record) -> bool {
    let Some(Val::Block(widgets)) = nhdt.get_mut(WIDGETS) else {
        return false;
    };
    let n = widgets.len();
    widgets.retain(|w| !is_meter(w) && !is_strip(w));
    widgets.len() != n
}
