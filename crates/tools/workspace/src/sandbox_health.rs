//! Halo 1's health meter in a player unit's HUD (`nhdt`), added or removed
//! by the build for the sandbox's `health`
//! (docs/games/h1-runtime/health.md, "HUD").
//!
//! Two bitmap widgets made from the shield meter's: a backing (a dim
//! silhouette of the shield's visible band, drawn through a plain HUD
//! shader) and the fill on HUD input 17 (the body's vitality), no special
//! type, no effects, through `ammo_meter`. Both draw the bitmaps
//! [`crate::sandbox_health_strip`] writes from the shield meter's image, so
//! the strip is as wide as the visible shield band, 6 pixels high, with the
//! shield's cut corners, and sits [`h1_convert::health_hud::GAP`] pixels
//! above the band.

use h1_convert::health_hud::{
    BACKING_SHADER, BACKING_SUFFIX, FILL_SUFFIX, INPUT_BODY, INPUT_SHIELD, SPECIAL_SHIELD_METER, STRIP_BITMAP,
    STRIP_SHADER,
};
use map::FourCC;
use tags::defs::{Record, Target, Val};
use tags::repo::TagKey;

use crate::sandbox_health_strip::Strips;

const WIDGETS: &str = "bitmap_widgets";
const OFFSETS: [&str; 3] = ["offset_full", "offset_half", "offset_quarter"];
const SEQUENCES: [&str; 3] = ["sequence_full", "sequence_half", "sequence_quarter"];
const REGISTRATIONS: [&str; 3] = ["registration_full", "registration_half", "registration_quarter"];

/// The fill's shader (`ammo_meter`) and the backing's, Halo 2's own
/// `ui\hud` shaders.
pub fn shaders() -> (TagKey, TagKey) {
    (
        TagKey::new(FourCC(*b"shad"), STRIP_SHADER),
        TagKey::new(FourCC(*b"shad"), BACKING_SHADER),
    )
}

fn int(w: &Record, field: &str) -> i64 {
    match w.get(field) {
        Some(Val::Int(n)) => *n,
        _ => 0,
    }
}

fn key_of(w: &Record, field: &str) -> Option<TagKey> {
    match w.get(field) {
        Some(Val::Ref { target: Target::Key(k), .. }) => Some(k.clone()),
        _ => None,
    }
}

/// Whether `w` is a health widget: the converter's (input 17 drawing the
/// energy sword's strip) or one of the build's (drawing the bitmaps it
/// wrote).
fn is_health(w: &Record) -> bool {
    key_of(w, "bitmap").is_some_and(|k| {
        k.path.ends_with(FILL_SUFFIX)
            || k.path.ends_with(BACKING_SUFFIX)
            || (int(w, "input_1") == i64::from(INPUT_BODY) && k.path == STRIP_BITMAP)
    })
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

/// A plain legacy meter has no native shield warning. Give it the HUD
/// clock as a second input, leaving its first input and ramp intact.
/// Leave an authored second input and the native layered meter alone.
pub fn shield_warning(nhdt: &mut Record, ammo: &TagKey) -> Result<bool, String> {
    let Some(Val::Block(widgets)) = nhdt.get_mut(WIDGETS) else { return Ok(false) };
    if widgets.iter().any(|w| int(w, "special") == i64::from(SPECIAL_SHIELD_METER)) {
        return Ok(false);
    }
    let mut changed = false;
    for w in widgets {
        if int(w, "input_2") == 0 && legacy_shield(w, ammo) {
            set(w, "special", Val::Int(hud_kit_core::walk::DEPLETION_METER.into()))?;
            set(w, "input_2", Val::Int(2))?;
            changed = true;
        }
    }
    Ok(changed)
}

/// What the strip is made from: the shield meter's bitmap, and the
/// sequence it draws in each screen mode.
pub struct Shield {
    pub bitmap: TagKey,
    pub sequences: [i64; 3],
}

/// The shield meter of `nhdt` the strip goes with. `Ok(None)` when the HUD
/// has a health widget already, or draws its own body meter (input 17);
/// an error when it has no shield meter to take the gate and place from.
pub fn shield_of(nhdt: &Record, ammo: &TagKey) -> Result<Option<Shield>, String> {
    let Some(Val::Block(widgets)) = nhdt.get(WIDGETS) else {
        return Err("the HUD has no bitmap widgets".into());
    };
    if widgets.iter().any(|w| is_health(w) || int(w, "input_1") == i64::from(INPUT_BODY)) {
        return Ok(None);
    }
    let shield = find_shield(widgets, ammo).ok_or("the HUD has no shield meter")?;
    let bitmap = key_of(shield, "bitmap").ok_or("the shield meter draws no bitmap")?;
    let mut sequences = [0; 3];
    for (s, f) in sequences.iter_mut().zip(SEQUENCES) {
        *s = int(shield, f);
    }
    Ok(Some(Shield { bitmap, sequences }))
}

/// One of the two health widgets, made from the shield meter's record:
/// drawing `bitmap` through `shader`, the body on `input`.
fn health_widget(
    shield: &Record,
    strips: &Strips,
    bitmap: &TagKey,
    shader: &TagKey,
    input: i64,
) -> Result<Record, String> {
    let special = int(shield, "special") == i64::from(SPECIAL_SHIELD_METER);
    let mut w = shield.clone();
    set(&mut w, "input_1", Val::Int(input))?;
    for f in ["input_2", "input_3", "input_4", "special"] {
        set(&mut w, f, Val::Int(0))?;
    }
    set(&mut w, "effects", Val::Block(Vec::new()))?;
    for ((seq, off), reg) in SEQUENCES.iter().zip(OFFSETS).zip(REGISTRATIONS) {
        // The special shield starts at the top left. A regular meter uses
        // its own registration (top centre for the converted Halo 3 shield).
        let at = if special { (0.0, 0.0) } else { registration(shield, reg) };
        let source = int(shield, seq);
        let at_off = offset(shield, off).ok_or_else(|| format!("the shield meter has no {off}"))?;
        let placed = strips
            .placed(source, at_off, at)
            .ok_or_else(|| format!("the strip has no image for the shield's sequence {source}"))?;
        set(&mut w, seq, Val::Int(placed.sequence))?;
        let (x, y) = placed.offset;
        set(&mut w, off, Val::List(vec![Val::Int(x.into()), Val::Int(y.into())]))?;
        if special {
            set(&mut w, reg, Val::List(vec![Val::Float(0.0), Val::Float(0.0)]))?;
        }
    }
    for (f, k) in [("bitmap", bitmap), ("shader", shader)] {
        set(&mut w, f, Val::Ref { group: k.group.as_u32(), target: Target::Key(k.clone()) })?;
    }
    Ok(w)
}

/// `nhdt` with the health widgets (the backing, then the fill over it)
/// added after its last widget, drawing `strips`. `Ok(false)` when it has
/// them already, or draws its own body meter (input 17); an error when it
/// has no shield meter to take the gate and place from.
pub fn add_health(nhdt: &mut Record, strips: &Strips, ammo: &TagKey, backing: &TagKey) -> Result<bool, String> {
    if shield_of(nhdt, ammo)?.is_none() {
        return Ok(false);
    }
    let Some(Val::Block(widgets)) = nhdt.get_mut(WIDGETS) else {
        return Err("the HUD has no bitmap widgets".into());
    };
    let shield = find_shield(widgets, ammo).ok_or("the HUD has no shield meter")?;
    let back = health_widget(shield, strips, &strips.backing.key, backing, 0)?;
    let fill = health_widget(shield, strips, &strips.fill.key, ammo, i64::from(INPUT_BODY))?;
    widgets.push(back);
    widgets.push(fill);
    Ok(true)
}

/// `nhdt` without its health widgets; whether it had any.
pub fn remove_health(nhdt: &mut Record) -> bool {
    let Some(Val::Block(widgets)) = nhdt.get_mut(WIDGETS) else {
        return false;
    };
    let n = widgets.len();
    widgets.retain(|w| !is_health(w));
    widgets.len() != n
}
