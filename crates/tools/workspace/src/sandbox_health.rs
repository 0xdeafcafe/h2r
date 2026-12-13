//! Halo 1's health meter in a player unit's HUD (`nhdt`), added or removed
//! by the build for the sandbox's `health`
//! (docs/games/h1-runtime/health.md, "HUD").
//!
//! The widget is the one `h1_objects::health_hud::health_widget` writes into a
//! converted Halo 1 player's HUD, here as a record edit: a copy of the shield
//! meter's widget on HUD input 17 (the body's vitality), no
//! special type, no effects, sequence 0 of the energy sword's meter strip in
//! every screen mode, aligned with the shield and placed
//! [`h1_convert::health_hud::GAP`] pixels above the shield meter. The numbers
//! are `h1_convert::health_hud`'s.

use h1_convert::health_hud::{
    INPUT_BODY, INPUT_SHIELD, SPECIAL_SHIELD_METER, STRIP_BITMAP, STRIP_SHADER, offsets,
};
use map::FourCC;
use tags::defs::{Record, Target, Val};
use tags::repo::TagKey;

const WIDGETS: &str = "bitmap_widgets";
const OFFSETS: [&str; 3] = ["offset_full", "offset_half", "offset_quarter"];
const SEQUENCES: [&str; 3] = ["sequence_full", "sequence_half", "sequence_quarter"];
const REGISTRATIONS: [&str; 3] = ["registration_full", "registration_half", "registration_quarter"];

/// The meter strip's bitmap and shader (Halo 2's own `ui\hud` tags).
pub fn strip() -> (TagKey, TagKey) {
    (
        TagKey::new(FourCC(*b"bitm"), STRIP_BITMAP),
        TagKey::new(FourCC(*b"shad"), STRIP_SHADER),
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

/// Whether `w` is a health widget: input 17 drawn with the strip.
fn is_health(w: &Record) -> bool {
    int(w, "input_1") == i64::from(INPUT_BODY)
        && key_of(w, "bitmap").is_some_and(|k| k.path == STRIP_BITMAP)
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

/// The health widget made from the shield meter's record.
fn health_widget(shield: &Record, bitmap: &TagKey, shader: &TagKey) -> Result<Record, String> {
    let mut w = shield.clone();
    set(&mut w, "input_1", Val::Int(INPUT_BODY.into()))?;
    for f in ["input_2", "input_3", "input_4", "special"] {
        set(&mut w, f, Val::Int(0))?;
    }
    for f in SEQUENCES {
        set(&mut w, f, Val::Int(0))?;
    }
    // The special shield starts at the top left. A regular meter uses
    // its own registration (top centre for the converted Halo 3 shield).
    if int(shield, "special") == i64::from(SPECIAL_SHIELD_METER) {
        for f in REGISTRATIONS {
            set(&mut w, f, Val::List(vec![Val::Float(0.0), Val::Float(0.0)]))?;
        }
    }
    set(&mut w, "effects", Val::Block(Vec::new()))?;
    let mut at = [(0, 0); 3];
    for (i, f) in OFFSETS.iter().enumerate() {
        at[i] = offset(shield, f).ok_or_else(|| format!("the shield meter has no {f}"))?;
    }
    for (f, (x, y)) in OFFSETS.iter().zip(offsets(at)) {
        set(&mut w, f, Val::List(vec![Val::Int(x.into()), Val::Int(y.into())]))?;
    }
    for (f, k) in [("bitmap", bitmap), ("shader", shader)] {
        set(&mut w, f, Val::Ref { group: k.group.as_u32(), target: Target::Key(k.clone()) })?;
    }
    Ok(w)
}

/// `nhdt` with the health widget added after its last widget. `Ok(false)`
/// when it has one already, or draws its own body meter (input 17); an error when it has no shield meter to take
/// the widget's gate and place from.
pub fn add_health(nhdt: &mut Record, bitmap: &TagKey, shader: &TagKey) -> Result<bool, String> {
    let Some(Val::Block(widgets)) = nhdt.get_mut(WIDGETS) else {
        return Err("the HUD has no bitmap widgets".into());
    };
    // The added strip, or a HUD's own body meter (Halo 1's converted HUD
    // draws one on input 17 with its own bitmap and has no shield meter).
    if widgets.iter().any(|w| is_health(w) || int(w, "input_1") == i64::from(INPUT_BODY)) {
        return Ok(false);
    }
    let shield = widgets
        .iter()
        .find(|w| int(w, "special") == i64::from(SPECIAL_SHIELD_METER))
        .or_else(|| {
            // Converted HUDs can draw the shield as an ordinary meter.
            // Shield-driven flashes and masks aren't meter placements.
            widgets.iter().find(|w| {
                int(w, "special") == 0
                    && int(w, "input_1") == i64::from(INPUT_SHIELD)
                    && key_of(w, "shader").as_ref() == Some(shader)
            })
        })
        .ok_or("the HUD has no shield meter")?;
    let w = health_widget(shield, bitmap, shader)?;
    widgets.push(w);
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
