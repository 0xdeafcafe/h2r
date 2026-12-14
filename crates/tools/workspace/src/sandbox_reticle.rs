//! Converted reticles that turn red on an aim target, set up by the build
//! in every HUD (`nhdt`) it reads (docs/engine/native-render/ui/native-hud-overlay.md,
//! "Target reticles").
//!
//! Halo 2's own crosshairs turn red on HUD input `0x12` (the unit's
//! "autoaimed"). The Halo 1 and Halo 3 converters write their crosshairs
//! with no inputs, so they never did. The build marks them from the store
//! as it is, with no new import:
//!
//! | Widget | What the build changes |
//! |---|---|
//! | Halo 1's aim crosshair or zoomed reticle (`h1_crosshair`, `h1_scope`, `h1hud`), centred, no inputs | input 4 [`TARGET_INPUT`] and, unless it is a dual half (`0x0400`, `0x0401`, which it keeps), special [`FOLLOW_RETICLE`]: the walk draws it in [`hud_kit_core::walk::TARGET_COLOUR`] on a target, over Halo 1's own colour |
//! | Halo 3's crosshair baked in its colours (centred, `player_training`, no inputs, no special type) | input 4 [`TARGET_INPUT`] and special [`REST_RETICLE`]: drawn off a target; a copy through `widget_gradient_flash` with special [`TARGET_RETICLE`] drawn on one, in the target colour with the sprite's alpha |
//! | Halo 3's crosshair not baked (centred, `widget_gradient_flash`, no inputs, no special type, a `_h3_hud` HUD) | input 4 [`TARGET_INPUT`] and special [`FOLLOW_RETICLE`], as Halo 1's |
//!
//! A widget with any input set is left alone, so a second pass changes
//! nothing and Halo 2's own crosshairs keep theirs. The walk colours only
//! a widget with both marks, the input and a reticle special type
//! (`hud_kit_core::walk::target_colour`), so a stock widget that reads
//! `0x12` is never tinted.

use hud_kit_core::walk::{FOLLOW_RETICLE, RETICLE_HALVES, REST_RETICLE, SCOPE_BORDER, TARGET_INPUT, TARGET_RETICLE};
use map::FourCC;
use tags::defs::{Record, Str, Target, Val};
use tags::repo::TagKey;

const WIDGETS: &str = "bitmap_widgets";

/// Halo 2's centre anchor (`nhdt +0x1c` 4), where Halo 2 draws the aim
/// point; both converters anchor crosshairs there (`h1hud::Anchor::Centre`,
/// `h3_convert::hud` for Halo 3's `crosshair` anchor).
pub const CENTRE: u32 = 4;

/// The shader Halo 3's baked sprites draw through (`h3_convert::hud::TINTED_SHADER`).
pub const TINTED_SHADER: &str = "ui\\hud\\shaders\\player_training";

/// The plain widget shader (`h1hud::STATIC_SHADER`), which takes a
/// colour on its combiner constants (`hud_native::tint`).
pub const PLAIN_SHADER: &str = "ui\\hud\\shaders\\widget_gradient_flash";

/// Halo 1's crosshair widget names (`h1hud`, the aim crosshair and the
/// zoomed reticle).
pub const H1_RETICLES: [&str; 2] = ["h1_crosshair", "h1_scope"];

/// The path a converted Halo 3 HUD ends with (`h2 import halo3`,
/// docs/games/h3/hud.md).
pub const H3_HUD_SUFFIX: &str = "_h3_hud";

/// What [`mark`] did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Marked {
    /// Scope masks that extend to the view boundary.
    pub borders: usize,
    /// Reticles given the autoaimed input.
    pub reticles: usize,
    /// On-target copies added for baked Halo 3 reticles.
    pub copies: usize,
}

fn int(w: &Record, field: &str) -> i64 {
    match w.get(field) {
        Some(Val::Int(n)) => *n,
        Some(Val::Enum(n)) => i64::from(*n),
        _ => 0,
    }
}

fn shader(w: &Record) -> Option<&str> {
    match w.get("shader") {
        Some(Val::Ref { target: Target::Key(k), .. }) => Some(k.path.as_str()),
        _ => None,
    }
}

fn name(w: &Record) -> Option<&str> {
    match w.get("name") {
        Some(Val::String(Str::Text(s))) => Some(s.as_str()),
        _ => None,
    }
}

fn set(w: &mut Record, field: &str, v: Val) -> Result<(), String> {
    w.set(field, v).map_err(|e| format!("{field}: {e}"))
}

fn plain_ref() -> Val {
    let k = TagKey::new(FourCC(*b"shad"), PLAIN_SHADER);
    Val::Ref { group: k.group.as_u32(), target: Target::Key(k) }
}

/// Marks the converted reticles of HUD `nhdt` (its tag path `path`) to
/// follow the aim target. Idempotent.
pub fn mark(nhdt: &mut Record, path: &str) -> Result<Marked, String> {
    let Some(Val::Block(widgets)) = nhdt.get_mut(WIDGETS) else { return Ok(Marked::default()) };
    let h3 = path.ends_with(H3_HUD_SUFFIX);
    let mut out = Marked::default();
    let mut copies = Vec::new();
    for w in widgets.iter_mut() {
        let idle = ["input_1", "input_2", "input_3", "input_4"].iter().all(|f| int(w, f) == 0);
        if !idle || int(w, "anchor") != i64::from(CENTRE) {
            continue;
        }
        let special = int(w, "special");
        let half = RETICLE_HALVES.iter().any(|h| i64::from(*h) == special);
        let h1 = name(w).is_some_and(|n| H1_RETICLES.contains(&n))
            && shader(w) == Some(PLAIN_SHADER)
            && (special == 0 || half);
        // A scope, its distance marks and its aim sprite can all share
        // the centre anchor and shader. Only aim sprites follow a target.
        if h3 && special == 0 && matches!(name(w), Some("scope" | "scope_mask")) {
            set(w, "special", Val::Int(SCOPE_BORDER.into()))?;
            out.borders += 1;
            continue;
        }
        let aim = h3 && special == 0 && name(w).is_some_and(|n| n.contains("crosshair"));
        let baked = aim && shader(w) == Some(TINTED_SHADER);
        let unbaked = aim && shader(w) == Some(PLAIN_SHADER);
        if !(h1 || baked || unbaked) {
            continue;
        }
        set(w, "input_4", Val::Int(TARGET_INPUT.into()))?;
        out.reticles += 1;
        if !baked && !half {
            set(w, "special", Val::Int(FOLLOW_RETICLE.into()))?;
        }
        if baked {
            set(w, "special", Val::Int(REST_RETICLE.into()))?;
            let mut red = w.clone();
            set(&mut red, "special", Val::Int(TARGET_RETICLE.into()))?;
            set(&mut red, "shader", plain_ref())?;
            copies.push(red);
        }
    }
    out.copies = copies.len();
    widgets.extend(copies);
    Ok(out)
}
