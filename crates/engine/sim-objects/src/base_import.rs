//! `bcc20 (object: stack 0, name: stack 1, value: stack 2, active: stack 3)
//! -> al; ret 10`: the `obje` level's function import (slot `+4c`), as a
//! typed kernel over a [`Callout`] host, transcribed from `h2 disasm`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Function imports").
//!
//! It answers the names every object has: constants, the body's `+ec`,
//! `+f0`, `+f4`, `+f8`, its `+10a` bit 2, the model variant fraction, a
//! per-object random value, a facing angle (`b8bd0`, then `bff60`), the
//! world's `+70`..`+7c`, time, holiday, quiet and emblem values, and
//! calls for the timed curve and shield scale. A value is clamped to `[0, 1]` unless the path skips
//! the clamp. The value is stored, then the active byte: 1 when `bc970`
//! answered, else "value above zero". `al` is the frame's result byte.
//!
//! `E` is the entry `ESP`; retail pushes `ecx`, `ebx` and `esi`, so its
//! calls go at `E - 0xc` less their arguments ([`FRAME_BYTES`]). The
//! kernel writes the frame bytes retail does: `E-4` the value slot (zero,
//! the random value, or `bc970`'s answer through its pointer), the object
//! argument's low byte `E+4` the result (1, or 0 for an unknown name), and
//! the name argument `E+8` the random path's hash or the facing angle.
//!
//! `xmm2` is zero throughout: retail clears it at entry and after most
//! calls, and the three callees after which it does not (`bca70`, `1588b0`,
//! `bc970`) never write it.

use std::cmp::Ordering;

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::{Hlmt, Obje};

use crate::callout::Callout;
use crate::damage::guest::TICK_RECORD;
use crate::functions::evaluator::Emblem;
use crate::functions::evaluator::types::{EmblemNames, object_compute_emblem_function_value};
use sim_core::det::Fp;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::sse::Sse;
use crate::unit_part::UnitPart;
use crate::unit_update::fx::{Fx, jbe};

guest_layout::layout! {
    /// Quiet start tick and the four values exposed by world imports.
    pub struct WorldValues: 0x80 {
        QUIET_TICK quiet_tick @ 0x14: i32,
        /// The four values, one per name from [`names::WORLD_70`].
        VALUES values @ 0x70: [f32; 4],
    }
}

/// The entry `ESP` to retail's `ESP` after its three pushes.
pub const FRAME_BYTES: u32 = 0x0c;

/// The guest functions it calls.
pub mod callee {
    /// `OBJECT_NODE_MATRIX`: `eax` object; `(node)`; `ret 4`; `eax` the
    /// node's matrix record.
    pub const MARKER: u32 = 0x000b_8bd0;
    /// The angle wrap: `xmm0` angle; `(reference)`; `ret 4`; `xmm0`.
    pub const ANGLE: u32 = 0x000b_ff60;
    /// No arguments; `xmm0`.
    pub const C18E0: u32 = 0x000c_18e0;
    /// `ecx` player; `(kind)`; `ret 4`; `xmm0`.
    pub const SHIELD_QUERY: u32 = 0x0015_88b0;
}
use callee::*;

/// Every guest function it calls.
pub const GUEST_CALLS: &[u32] = &[MARKER, ANGLE, C18E0, SHIELD_QUERY];

/// The names its dispatch compares against (the immediates of its `cmp`
/// and `sub` instructions).
pub mod names {
    pub const ONE: u32 = 0x0300_05a6;
    pub const ZERO: u32 = 0x0400_05a7;
    pub const FLAG: u32 = 0x0500_055b;
    pub const FACING: u32 = 0x0700_055c;
    pub const VARIANT: u32 = 0x0700_055d;
    pub const HOLIDAY: u32 = 0x0700_06ba;
    pub const ALL_QUIET: u32 = 0x0900_06b5;
    pub const TIME_HOURS: u32 = 0x0a00_06b6;
    pub const ONE_B: u32 = 0x0a00_06b9;
    pub const TIME_MINUTES: u32 = 0x0c00_06b7;
    pub const TIME_SECONDS: u32 = 0x0c00_06b8;
    pub const BODY_EC: u32 = 0x0d00_0558;
    pub const COMPONENT: u32 = 0x0d00_05ff;
    pub const BODY_F0: u32 = 0x0f00_0559;
    pub const RANDOM: u32 = 0x0f00_05aa;
    pub const SHIELD: u32 = 0x0f00_05ac;
    pub const ONE_C: u32 = 0x1000_06b4;
    pub const BODY_F8: u32 = 0x1300_0556;
    pub const C18E0: u32 = 0x1300_06bb;
    pub const BODY_F4: u32 = 0x1500_0557;
    /// `(170005f9, 170005fb]`: component names.
    pub const COMPONENT_B: [u32; 2] = [0x1700_05fa, 0x1700_05fb];
    pub const F0_LESS_ONE: u32 = 0x1800_055a;
    pub const COMPONENT_C: u32 = 0x1800_05fc;
    pub const WORLD_70: u32 = 0x1a00_071a;
    pub const WORLD_74: u32 = 0x1a00_071b;
    pub const WORLD_78: u32 = 0x1a00_071c;
    pub const WORLD_7C: u32 = 0x1a00_071d;
    /// `(1d0005fc, 1d0005fe]`: component names.
    pub const COMPONENT_D: [u32; 2] = [0x1d00_05fd, 0x1d00_05fe];
}

/// The globals and image constants it reads.
pub mod global {
    /// `[45dbc0]`, one.
    pub const ONE: u32 = 0x0045_dbc0;
    /// The world globals pointer; `+70`..`+7c` four floats.
    pub const WORLD: u32 = 0x004d_e2f4;
    /// The game globals pointer; `+8` the mode.
    pub const GAME: u32 = 0x004e_6948;
    pub use crate::functions::evaluator::{FACING_BASE, FACING_LIMIT, FACING_OFFSET, FACING_SCALE};
    /// The tag entries.
    pub const TAGS: u32 = 0x004e_3b44;
    pub const HALF: u32 = FACING_OFFSET;
    pub const QUIET_THRESHOLD: u32 = 0x0045_dc08;
    pub const QUIET_OFFSET: u32 = 0x0045_dbf8;
    pub const QUIET_SCALE: u32 = 0x0045_dc5c;
    pub const HOUR_SCALE: u32 = 0x0045_dcf0;
    pub const MINUTE_SCALE: u32 = 0x0045_dcec;
    pub const QUARTER: u32 = 0x0045_dc20;
    pub const THREE_QUARTERS: u32 = 0x0045_dc2c;
    pub const EMBLEM_FOREGROUND: u32 = 0x0045_de4c;
    pub const EMBLEM_BACKGROUND: u32 = 0x0045_de50;
    pub const EMBLEM_CLEAR: u32 = 0x0045_dbcc;
    /// The random hash's scale.
    pub const RANDOM_SCALE: u32 = 0x0045_dc50;
}

/// The random hash: `imul ecx, ecx, 19660d; add ecx, 3c6ef35f; shr ecx, 10`.
pub fn random_hash(object: u32) -> u32 {
    object.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f) >> 16
}

/// The game record's word `+8` the shield name tests against [`SHIELD_MODE`].
const GAME_MODE_WORD: Off<u32> = Off::new(8);

/// The game mode in which the shield name asks `1588b0` first.
const SHIELD_MODE: u32 = 2;
const NONE: u32 = u32::MAX;

const TICK_SECONDS: Off<f32> = Off::new(4);
const CURRENT_TICK: Off<i32> = Off::new(8);
const EMBLEM_FLAGS: Off<u8> = Off::new(0x26);
const SCENARIO_TYPE: Off<u16> = Off::new(0x10);

/// The comparison is signed, but elapsed ticks wrap before conversion.
/// The caller clamps the ramp, including its negative initial segment.
fn compute_all_quiet(h: &impl Callout, x: &mut Sse) -> f32 {
    let start = h.field(h.read_u32(global::WORLD), WorldValues::QUIET_TICK);
    let one = h.f32_at(global::ONE);
    if start == 0 {
        return one;
    }
    let time = h.read_u32(TICK_RECORD);
    let now = h.field(time, CURRENT_TICK);
    if now <= start {
        return one;
    }
    let elapsed = x.mul(now.wrapping_sub(start) as f32, h.field(time, TICK_SECONDS));
    if x.above(elapsed, one) {
        0.0
    } else if x.above(elapsed, h.f32_at(global::QUIET_THRESHOLD)) {
        one
    } else {
        let shifted = x.sub(elapsed, h.f32_at(global::QUIET_OFFSET));
        x.mul(shifted, h.f32_at(global::QUIET_SCALE))
    }
}

/// Midnight clamps to one before the twelve-hour remainder.
fn compute_time_hours(hour: u16, scale: f32) -> f32 {
    f32::from(hour.clamp(1, 24) % 12) * scale
}

/// Both clock hands use the same saturation and image multiplier.
fn minute_or_second(value: u16, scale: f32) -> f32 {
    f32::from(value.min(59)) * scale
}

/// Calendar event IDs shared by match state and the object function.
pub fn holiday_id(month: u32, day: u32) -> Option<u32> {
    match (month, day) {
        (12, 25) => Some(1),
        (1, 1) => Some(2),
        (10, 31) => Some(3),
        (7, 7) => Some(4),
        (7, 4) => Some(5),
        (12, 12) => Some(6),
        _ => None,
    }
}

/// The object function has values only for the first four events.
fn compute_holiday(h: &impl Callout, month: u16, day: u16) -> f32 {
    match holiday_id(month.into(), day.into()) {
        Some(1) => h.f32_at(global::QUARTER),
        Some(2) => h.f32_at(global::HALF),
        Some(3) => h.f32_at(global::THREE_QUARTERS),
        Some(4) => h.f32_at(global::ONE),
        _ => 0.0,
    }
}

/// What a name's path leaves in `xmm0` for the epilogue.
enum Out {
    /// `bcfc0`: clamped to `[0, 1]`.
    Clamp(f32),
    /// Straight to `bcfda`.
    Plain(f32),
    /// `bcf1c`: the result byte cleared, `xmm0` still zero.
    Missing,
}

/// `bcc20`. `e` is the entry `ESP`; `value` and `active` the out pointers.
pub async fn base_import<H: Callout>(
    h: &mut H, e: u32, object: u32, name: u32, value: u32, active: u32,
    calendar: impl FnOnce() -> [u16; 6] + Send,
) -> u8 {
    h.enter(e.wrapping_sub(FRAME_BYTES));
    let mut x = Sse::new();
    let zero = 0.0f32;
    let body = h.body(Datum(object));
    // `movss [esp+8], xmm0` (zero) and the result byte.
    h.write_u32(e.wrapping_sub(4), 0);
    h.write_u8(e.wrapping_add(4), 1);
    // `bl`: `bc970` answered.
    let mut component = false;

    let out = match name {
        names::ONE | names::ONE_B | names::ONE_C => Out::Plain(h.f32_at(global::ONE)),
        names::ZERO => Out::Plain(zero),
        names::FLAG => {
            // `mov al, [esi+10a]; shr al, 2; test al, 1; je` the one.
            if (h.field(body, ObjectCore::DAMAGE_FLAGS) >> 2) & 1 == 0 {
                Out::Plain(h.f32_at(global::ONE))
            } else {
                Out::Plain(zero)
            }
        }
        names::FACING => facing(h, &mut x, e, object).await,
        names::VARIANT => variant(h, &mut x, body),
        names::HOLIDAY => {
            let [_, month, day, ..] = calendar();
            Out::Clamp(compute_holiday(h, month, day))
        }
        names::ALL_QUIET => Out::Clamp(compute_all_quiet(h, &mut x)),
        names::TIME_HOURS => Out::Clamp(compute_time_hours(calendar()[3], h.f32_at(global::HOUR_SCALE))),
        names::TIME_MINUTES => Out::Clamp(minute_or_second(calendar()[4], h.f32_at(global::MINUTE_SCALE))),
        names::TIME_SECONDS => Out::Clamp(minute_or_second(calendar()[5], h.f32_at(global::MINUTE_SCALE))),
        names::C18E0 => Out::Clamp(xmm0(h.call("base import c18e0", GuestCall::new(C18E0)).await.xmm0)),
        names::BODY_EC => Out::Clamp(h.field(body, ObjectCore::HEALTH)),
        names::BODY_F0 => Out::Clamp(h.field(body, ObjectCore::SHIELD)),
        names::BODY_F4 => Out::Clamp(h.field(body, ObjectCore::RECENT_BODY_DAMAGE)),
        names::BODY_F8 => Out::Clamp(h.field(body, ObjectCore::RECENT_SHIELD_DAMAGE)),
        names::F0_LESS_ONE => {
            let v = x.sub(h.field(body, ObjectCore::SHIELD), h.f32_at(global::ONE));
            Out::Clamp(v)
        }
        names::RANDOM => {
            let hash = random_hash(object);
            h.write_u32(e.wrapping_add(8), hash);
            // `fild` of sixteen bits is never negative: retail's `fadd
            // [45dbb8]` (2^32) is never taken.
            let mut fx = Fx::new();
            fx.fild(hash as i32);
            fx.fmul(h.f32_at(global::RANDOM_SCALE));
            let v = fx.fstp_f32();
            h.write_u32(e.wrapping_sub(4), v.to_bits());
            Out::Clamp(v)
        }
        names::SHIELD => shield(h, &mut x, body).await,
        names::WORLD_70 | names::WORLD_74 | names::WORLD_78 | names::WORLD_7C => {
            let world = h.read_u32(global::WORLD);
            Out::Clamp(h.element(world, WorldValues::VALUES, name - names::WORLD_70))
        }
        n if n == names::COMPONENT || names::COMPONENT_B.contains(&n) || n == names::COMPONENT_C || names::COMPONENT_D.contains(&n) => {
            let names = EmblemNames {
                active: names::COMPONENT,
                toggle: names::COMPONENT_C,
                foreground: names::COMPONENT_B[0],
                first_flag: names::COMPONENT_D[0],
            };
            let emblem = Emblem {
                foreground_scale: h.read_u32(global::EMBLEM_FOREGROUND),
                background_scale: h.read_u32(global::EMBLEM_BACKGROUND),
                clear: h.read_u32(global::EMBLEM_CLEAR),
            };
            let (raw, answered) = object_compute_emblem_function_value(
                &mut Fp::guest(0x1f80),
                name,
                names,
                (object != NONE).then(|| h.field(body, EMBLEM_FLAGS)),
                || {
                    let scenario = h.read_u32(global::FACING_BASE);
                    Some(scenario == 0 || h.field(scenario, SCENARIO_TYPE) != 0)
                },
                |offset| Some(h.read_u8(body.wrapping_add(offset))),
                h.read_u32(global::ONE),
                emblem,
            ).expect("live object reads return a value or fault");
            component = answered;
            h.write_u32(e.wrapping_sub(4), raw);
            Out::Clamp(f32::from_bits(raw))
        }
        _ => Out::Missing,
    };

    let v = match out {
        Out::Clamp(v) => clamp(&mut x, v, zero, h.f32_at(global::ONE)),
        Out::Plain(v) => v,
        Out::Missing => {
            h.write_u8(e.wrapping_add(4), 0);
            zero
        }
    };
    // `bcfda`: the value, then the active byte; `al` the result byte (read
    // before the active byte is written on `bl`'s path, after it on the
    // other, as retail orders them).
    h.put_f32(value, v);
    if component {
        let al = h.read_u8(e.wrapping_add(4));
        h.write_u8(active, 1);
        al
    } else {
        h.write_u8(active, u8::from(x.above(v, zero)));
        h.read_u8(e.wrapping_add(4))
    }
}

/// The low lane of a returned `xmm0`.
fn xmm0(v: u128) -> f32 {
    f32::from_bits(v as u32)
}

/// `bcfc0`: `comiss xmm2, xmm0; jbe` then `comiss xmm0, [one]; jbe`.
fn clamp(x: &mut Sse, v: f32, zero: f32, one: f32) -> f32 {
    if x.above(zero, v) {
        zero
    } else if x.above(v, one) {
        one
    } else {
        v
    }
}

/// `bccbb`: the facing angle. The marker of node 0; one when `|z|` of its
/// `+4`..`+c` is not below the limit, else `atan2(+4, +8)` (x87, stored as
/// binary32 in `E+8`) wrapped by `bff60` against `[[4e0350]+1c]`, scaled
/// and offset.
async fn facing<H: Callout>(h: &mut H, x: &mut Sse, e: u32, object: u32) -> Out {
    let m = h
        .call("base import b8bd0", GuestCall::new(MARKER).eax(object).args([0]))
        .await
        .eax;
    let (angle, reference) = {
        let mut fx = Fx::new();
        fx.fld(h.f32_at(m.wrapping_add(0x0c)));
        fx.fabs();
        fx.fld(h.f32_at(global::FACING_LIMIT));
        let flags = fx.fcomip(1);
        fx.fstp_st(0);
        if jbe(flags) {
            return Out::Plain(h.f32_at(global::ONE));
        }
        fx.fld(h.f32_at(m.wrapping_add(4)));
        let reference = h.read_u32(h.read_u32(global::FACING_BASE).wrapping_add(0x1c));
        fx.fld(h.f32_at(m.wrapping_add(8)));
        fx.fpatan();
        let angle = fx.fstp_f32();
        (angle, reference)
    };
    h.put_f32(e.wrapping_add(8), angle);
    let r = h
        .call("base import bff60", GuestCall::new(ANGLE).xmm0(u128::from(angle.to_bits())).args([reference]))
        .await;
    let v = x.mul(xmm0(r.xmm0), h.f32_at(global::FACING_SCALE));
    Out::Clamp(x.add(v, h.f32_at(global::FACING_OFFSET)))
}

/// `bcd42`: `(variant + 1) / count`, the variant the body's signed byte
/// `+b1`, the count the model's `+50` (the model the tag `+38` of the
/// object's definition names). A count not above zero skips the clamp
/// with zero.
fn variant<H: Callout>(h: &H, x: &mut Sse, body: u32) -> Out {
    let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    let model = h.definition(h.field(def, Obje::MODEL).0);
    let count = h.field(model, Hlmt::VARIANTS_COUNT);
    if count <= 0 {
        return Out::Plain(0.0);
    }
    // `movsx ecx, byte; inc ecx; jns`, then `cmp ecx, eax; jle`.
    let mut i = i32::from(h.field(body, ObjectCore::MODEL_VARIANT)) + 1;
    if i < 0 {
        i = 0;
    } else if i > count {
        i = count;
    }
    Out::Clamp(x.div(i as f32, count as f32))
}

/// `bce9c`: in game mode 2, for a biped or vehicle (body `+aa`) with a
/// player (`+13c`), `1588b0(player; 2)` first: not above zero answers zero.
/// Then one when body `+f0` is zero (`ucomiss; lahf; test ah, 44h; jp`),
/// else zero.
async fn shield<H: Callout>(h: &mut H, x: &mut Sse, body: u32) -> Out {
    let zero = 0.0f32;
    let game = h.read_u32(global::GAME);
    if h.field(game, GAME_MODE_WORD) == SHIELD_MODE {
        let kind = h.field(body, ObjectCore::BODY_KIND);
        if (1u32 << (kind & 31)) & 3 != 0 {
            let player = h.field(kind_part(body), UnitPart::PLAYER).0;
            if player != NONE {
                let r = h
                    .call("base import 1588b0", GuestCall::new(SHIELD_QUERY).ecx(player).args([2]))
                    .await;
                if !x.above(xmm0(r.xmm0), zero) {
                    return Out::Plain(zero);
                }
            }
        }
    }
    if x.ucmp(h.field(body, ObjectCore::SHIELD), zero) == Some(Ordering::Equal) {
        Out::Plain(h.f32_at(global::ONE))
    } else {
        Out::Plain(zero)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_keeps_sixteen_bits() {
        for h in [0u32, 1, 0xe200_0000, 0xffff_ffff, 0x1234_5678] {
            assert!(random_hash(h) < 0x1_0000);
        }
        assert_eq!(random_hash(0), 0x3c6e);
    }

    #[test]
    fn the_clamp_keeps_negative_zero_and_nan() {
        let mut x = Sse::new();
        assert_eq!(clamp(&mut x, -0.0, 0.0, 1.0).to_bits(), (-0.0f32).to_bits());
        assert_eq!(clamp(&mut x, -0.5, 0.0, 1.0), 0.0);
        assert_eq!(clamp(&mut x, 1.5, 0.0, 1.0), 1.0);
        assert!(clamp(&mut x, f32::NAN, 0.0, 1.0).is_nan());
    }
}
