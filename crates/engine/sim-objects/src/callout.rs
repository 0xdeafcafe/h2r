//! One guest call for the kernels that transcribe a whole retail function
//! and keep its callees as guest calls (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Projectile detonation and hit"). The live host makes the call below the
//! lowest frame the kernels entered; the differential's stubs answer it.

use std::future::Future;

use guest_layout::entry::{GuestCall, Regs};

use crate::damage::guest::GuestMem;

/// The classic cheats the damage steps carry a branch for
/// (docs/extensions/debug-menu/debug-menu.md). A host that answers none is retail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DamageCheats {
    /// Damage to a vehicle is nothing.
    pub chevy: bool,
    /// A biped or a vehicle that took damage is back at full vitality.
    pub valhalla: bool,
    /// A hit on a unit no local user owns plays the hit effect for the first local user.
    pub reflexive: bool,
}

/// Guest memory and a way to call the guest.
pub trait Callout: GuestMem {
    /// Calls the guest function `c.target` with the registers and stack
    /// arguments of `c`; the registers it answers in.
    fn call(&mut self, what: &'static str, c: GuestCall) -> impl Future<Output = Regs> + Send;

    /// The classic cheats in force for the tick this runs in. The default is none: retail.
    fn damage_cheats(&self) -> DamageCheats {
        DamageCheats::default()
    }

    /// A port-provided aim direction for this weapon, when it belongs to a
    /// locally controlled offhand. The default keeps retail aim unchanged.
    fn offhand_aim(&self, _player: u32, _unit: u32, _weapon: u32) -> Option<[f32; 3]> {
        None
    }
}

/// The `f64` an x87 register holds, for a value that fits one: the result
/// of an `fild` scaled by an `f32` under 53-bit precision (`259a0`).
pub fn f64_from_f80(v: [u8; 10]) -> f64 {
    let sig = u64::from_le_bytes(v[..8].try_into().expect("eight bytes"));
    let se = u16::from_le_bytes([v[8], v[9]]);
    let sign = if se >> 15 != 0 { -1.0 } else { 1.0 };
    if sig == 0 {
        return sign * 0.0;
    }
    let exp = i32::from(se & 0x7fff);
    assert!(exp != 0x7fff, "f64_from_f80: a non-finite st(0)");
    // `sig * 2^(exp - 16383 - 63)`.
    let e = exp - 0x3fff - 63;
    assert!((-1022..=1023).contains(&e), "f64_from_f80: exponent {e} out of range");
    sign * (sig as f64) * f64::from_bits(((e + 1023) as u64) << 52)
}

/// Bit `n` of `word`.
pub fn bit(word: u32, n: u32) -> bool {
    (word >> n) & 1 != 0
}

/// A Rust caller running a kernel inline at retail's depth: writes what
/// retail's `call` leaves below `call_esp` (the caller's `ESP` before it
/// pushes `args`, first argument lowest) and the return address `ret`,
/// then the callee's prologue pushes, `pushes[0]` first, from `skip` bytes
/// under its entry `ESP` (a `sub esp` before the pushes) down. Answers the
/// callee's entry `ESP`, which the kernel takes as `Some(entry)`; the
/// caller places itself back at `call_esp` after.
pub fn inline_frame<H: GuestMem>(h: &mut H, call_esp: u32, ret: u32, args: &[u32], skip: u32, pushes: &[u32]) -> u32 {
    let entry = call_esp.wrapping_sub(4 * args.len() as u32).wrapping_sub(4);
    h.write_u32(entry, ret);
    for (i, a) in args.iter().enumerate() {
        h.write_u32(entry.wrapping_add(4 + 4 * i as u32), *a);
    }
    let top = entry.wrapping_sub(skip);
    for (i, p) in pushes.iter().enumerate() {
        h.write_u32(top.wrapping_sub(4 + 4 * i as u32), *p);
    }
    entry
}
