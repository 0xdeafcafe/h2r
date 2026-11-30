//! The sound builtins' calls into the sound system (`0x189a50`, `0x189b20`,
//! `0x189cd0`, `0x18a1c0`..`0x18a530`, `0x18d1c0`, `0x221a20`, `0x225ef0`;
//! docs/formats/hs/hs_vm.md, "Builtins in Rust"; the bodies are
//! `sim_script::natives::sound`).
//!
//! Each makes guest calls (the line table's stamp `0x189ee0`, the start
//! layer's Rust entries, the sound stop `0x126360`), so it runs between
//! segments like the custom animation ([`super::animation`]): the body
//! records a [`SoundCall`] with [`request`] and stops, [`super::builtins::run`]
//! hands it back as [`super::builtins::Outcome::Sound`], and the driver
//! ([`super::finish`]) runs [`run`] and resumes the pass with its value.
//! The class gain targets are not here: they are Rust over the class rows
//! ([`crate::tick_phases::sound_classes::set_target`]), run inside the
//! segment.
use guest_layout::entry::{Cx, GuestCall};
use sim_script::natives::sound::{SoundCall, SoundThen};
use std::sync::Mutex;

/// What the body asked for, taken by [`take`] right after it.
static REQUEST: Mutex<Option<SoundCall>> = Mutex::new(None);

/// The body asks the driver to run `call`.
pub fn request(call: SoundCall) {
    *REQUEST.lock().unwrap_or_else(|e| e.into_inner()) = Some(call);
}

/// The call the body just asked for.
pub fn take() -> Option<SoundCall> {
    REQUEST.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// The command script index `[0x502410]`, and the array `[0x502408]` whose
/// data (`+0x44`) holds the `0xd4`-byte records.
const COMMAND_SCRIPT_CURRENT: u32 = 0x0050_2410;
const COMMAND_SCRIPTS: u32 = 0x0050_2408;
const SCRIPT_ROWS: u32 = 0x44;
const SCRIPT_ROW: u32 = 0xd4;

/// The sound globals pointer; `+0x44` the loop rows (`0x18` bytes a row).
const GLOBALS: u32 = 0x004e_d28c;
const LOOP_ROWS: u32 = 0x44;
const LOOP_ROW: u32 = 0x18;
/// The loop row's flag byte (`+4`, bit `0x10`) and scale (`+8`).
const LOOP_FLAGS: u32 = 4;
const LOOP_SCALE: u32 = 8;
/// The loop scale's upper bound.
const SCALE_MAX: u32 = 0x0045_dbc0;
/// The time globals (`+4` the tick length) and the time scale of
/// `sound_impulse_time`.
const TIME: u32 = 0x0051_0c54;
const TIME_SCALE: u32 = 0x0045_dcfc;

/// `0x2a9f70`'s answer for a duration `eax`: `fistp(f32(eax) * tick * scale)`.
pub fn time(eax: u32, tick: f32, scale: f32) -> u32 {
    crate::tick_phases::fpu::fistp_f32((eax as i32 as f32 * tick) * scale) as u32
}

/// `0x2aa1c0`'s stored scale: the `f32` clamped to `[0, max]`, a NaN kept
/// (`comiss` unordered takes neither `ja`).
pub fn clamp_scale(scale: f32, max: f32) -> f32 {
    if 0.0 > scale {
        0.0
    } else if scale > max {
        max
    } else {
        scale
    }
}

/// Run `call` with `reserve` bytes of the driver's own stack kept below the
/// entry; the builtin's value.
pub async fn run(cx: &Cx, reserve: u32, call: SoundCall) -> u32 {
    let guest = GuestCall::new(call.entry)
        .eax(call.eax)
        .ebx(call.ebx)
        .edx(call.edx)
        .esi(call.esi)
        .edi(call.edi)
        .args(call.stack.iter().copied())
        .reserve(reserve);
    let guest = call.xmm.iter().fold(guest, |g, &(n, bits)| match n {
        0 => g.xmm0(u128::from(bits)),
        1 => g.xmm1(u128::from(bits)),
        2 => g.xmm2(u128::from(bits)),
        n => g.xmm(n, u128::from(bits)),
    });
    let guest = match call.ecx {
        Some(ecx) => guest.ecx(ecx),
        None => guest,
    };
    let regs = match cx.call(guest).await {
        Ok(r) => r,
        Err(e) => panic!("hs sound builtin {:#x}: the guest call failed: {e}", call.entry),
    };
    let eax = regs.eax;
    let read = |at: u32| cx.read(|m| m.u32(at)).unwrap_or_else(|e| panic!("hs sound builtin: read {at:#x}: {e:?}"));
    match call.then {
        SoundThen::Void => 0,
        SoundThen::Eax => eax,
        SoundThen::EaxMask { mask } => eax & mask,
        SoundThen::Time => {
            let tick = f32::from_bits(read(read(TIME).wrapping_add(4)));
            time(eax, tick, f32::from_bits(read(TIME_SCALE)))
        }
        SoundThen::LoopScale { scale } => {
            if eax != u32::MAX {
                let max = f32::from_bits(read(SCALE_MAX));
                let at = loop_row(cx, eax).wrapping_add(LOOP_SCALE);
                let value = clamp_scale(f32::from_bits(scale), max).to_bits();
                cx.write(|m| m.set_u32(at, value)).unwrap_or_else(|e| panic!("hs sound builtin: write {at:#x}: {e:?}"));
            }
            0
        }
        SoundThen::ThenIfZero { entry, arg } => {
            if eax & 0xff == 0 {
                if let Err(e) = cx.call(GuestCall::new(entry).args([arg]).reserve(reserve)).await {
                    panic!("hs sound builtin {:#x}: the guest call {entry:#x} failed: {e}", call.entry);
                }
            }
            0
        }
        SoundThen::ScriptBytes { at, len } => {
            let index = read(COMMAND_SCRIPT_CURRENT);
            if index != u32::MAX {
                let rows = cx
                    .read(|m| m.u32(m.u32(COMMAND_SCRIPTS)?.wrapping_add(SCRIPT_ROWS)))
                    .unwrap_or_else(|e| panic!("hs sound builtin: the command scripts: {e:?}"));
                let record = rows.wrapping_add((index & 0xffff).wrapping_mul(SCRIPT_ROW));
                for i in 0..u32::from(len) {
                    let to = record.wrapping_add(at).wrapping_add(i);
                    cx.write(|m| m.set_u8(to, 1)).unwrap_or_else(|e| panic!("hs sound builtin: write {to:#x}: {e:?}"));
                }
            }
            0
        }
        SoundThen::LoopFlag { on } => {
            if eax != u32::MAX {
                let at = loop_row(cx, eax).wrapping_add(LOOP_FLAGS);
                let flags = cx.read(|m| m.u8(at)).unwrap_or_else(|e| panic!("hs sound builtin: read {at:#x}: {e:?}"));
                let flags = if on { flags | 0x10 } else { flags & 0xef };
                cx.write(|m| m.set_u8(at, flags)).unwrap_or_else(|e| panic!("hs sound builtin: write {at:#x}: {e:?}"));
            }
            0
        }
    }
}

/// The loop row of index `eax` (`eax & 0xffff`, `0x18` bytes a row).
fn loop_row(cx: &Cx, eax: u32) -> u32 {
    let rows = cx
        .read(|m| m.u32(m.u32(GLOBALS)?.wrapping_add(LOOP_ROWS)))
        .unwrap_or_else(|e| panic!("hs sound builtin: the loop rows: {e:?}"));
    rows.wrapping_add((eax & 0xffff).wrapping_mul(LOOP_ROW))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_rounds_to_even_after_the_single_precision_products() {
        // 3 * (1/30) * 30: single precision gives 3.0000002 or 3.0, both 3.
        assert_eq!(time(3, 1.0 / 30.0, 30.0), 3);
        // 5 * 0.1 * 1 = 0.5, a tie: even is 0; 15 * 0.1 = 1.5 ties to 2.
        assert_eq!(time(5, 0.1, 1.0), 0);
        assert_eq!(time(15, 0.1, 1.0), 2);
        assert_eq!(time(u32::MAX, 1.0, 1.0) as i32, -1, "an eax of -1 is -1.0");
    }

    #[test]
    fn the_scale_clamps_to_the_bounds_and_keeps_a_nan() {
        assert_eq!(clamp_scale(-1.0, 4.0), 0.0);
        assert_eq!(clamp_scale(9.0, 4.0), 4.0);
        assert_eq!(clamp_scale(2.5, 4.0), 2.5);
        assert!(clamp_scale(f32::NAN, 4.0).is_nan());
    }

    #[test]
    fn a_request_is_taken_once() {
        let call = SoundCall::new(0x0018_a240, SoundThen::Void);
        request(call.clone());
        assert_eq!(take(), Some(call));
        assert_eq!(take(), None);
    }
}
