//! The `unit` level's function import `c6b90 (object: stack 0, name: stack
//! 1, value: stack 2, active: stack 3) -> al; ret 10` and its helper
//! `d1410 (unit: eax) -> xmm0; ret`, as typed kernels over a [`Callout`]
//! host, transcribed from `h2 disasm`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Function imports").
//!
//! `c6b90` answers the unit's names: body fields, two byte fields scaled
//! by `[45dbb4]`, three flag tests, the fraction `d1210` (a guest call),
//! the animation value `d1410` and its complement (run here in Rust), and
//! two names the held weapon answers through the weapon import `ff5f0`. A
//! value is clamped to `[0, 1]` (the flag tests skip the clamp), stored,
//! and active is "value above `[45dbd8]`"; `eax` is 1. An unknown name
//! stores nothing; `eax` is what retail leaves with `al` cleared.
//!
//! `E` is `c6b90`'s entry `ESP`. Retail pushes `ebx` (`E-4`, where it calls
//! `d1210`), then `esi` on the weapon path (`E-8`, where it calls `ff5f0`);
//! `d1410`, entered at `E-8`, pushes `esi` and calls `1c6e30` at `E-0xc`.

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};

use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::scenery::{AnimationBlock, block_tail};
use crate::sse::Sse;
use crate::unit_part::UnitPart;

/// The guest functions they call.
pub mod addr {
    /// `UNIT_IMPORT_FRACTION`: `eax` unit; `xmm0`.
    pub const FRACTION: u32 = 0x000d_1210;
    /// `WEAPON_FUNCTION_IMPORT`: `(object, name, value, active)`; `ret 10`; `al`.
    pub const WEAPON_IMPORT: u32 = 0x000f_f5f0;
    /// The animation record's ratio: `esi` record; `xmm0`.
    pub const RATIO: u32 = 0x001c_6e30;
}
use addr::*;

/// Every guest function `c6b90` calls (with `d1410` run in Rust).
pub const GUEST_CALLS: &[u32] = &[FRACTION, WEAPON_IMPORT, RATIO];
/// Every guest function `d1410` calls.
pub const ANIMATION_GUEST_CALLS: &[u32] = &[RATIO];

/// The names `c6b90` compares against (its `cmp ecx` and `sub eax`
/// immediates). Names follow the map string table at each ID’s low word.
pub mod names {
    pub const BOOST: u32 = 0x0500_0581;
    pub const CROUCH: u32 = 0x0600_0087;
    pub const UNIT_OPEN: u32 = 0x0900_06aa;
    pub const CAN_BLINK: u32 = 0x0900_05a1;
    pub const UNIT_CLOSED: u32 = 0x0b00_06ab;
    pub const AIMING_CHANGE: u32 = 0x0d00_059d;
    pub const MOUTH_APERTURE: u32 = 0x0e00_059f;
    pub const VERTICAL_THRUST: u32 = 0x0f00_06bf;
    pub const ACTIVE_CAMOUFLAGE: u32 = 0x1100_0088;
    pub const DRIVER_SEAT_POWER: u32 = 0x1100_059b;
    pub const GUNNER_SEAT_POWER: u32 = 0x1100_059c;
    pub const DRIVER_SEAT_OCCUPIED: u32 = 0x1400_05a2;
    pub const GUNNER_SEAT_OCCUPIED: u32 = 0x1400_05a3;
    pub const INTEGRATED_LIGHT_POWER: u32 = 0x1600_05a0;
    pub const HORIZONTAL_AIMING_CHANGE: u32 = 0x1800_059e;
    /// The two names the held weapon answers, each with the name it asks
    /// the weapon for.
    pub const WEAPON: [(u32, u32); 2] = [(0x0b00_05a9, 0x0b00_05a9), (0x1300_05a8, 0x0c00_0569)];
    /// `d1410`'s animation record kinds: the ratio, and its complement.
    pub const KIND_RATIO: u32 = 0x0700_005c;
    pub const KIND_COMPLEMENT: u32 = 0x0700_005d;
}

/// The image constants they read.
pub mod at {
    /// `[45dbc0]`, one.
    pub const ONE: u32 = 0x0045_dbc0;
    /// `[45dbd8]`, zero: the active test's bound.
    pub const ZERO: u32 = 0x0045_dbd8;
    /// `[45dbb4]`: a byte's scale to a fraction.
    pub const BYTE_SCALE: u32 = 0x0045_dbb4;
}

const NONE: u32 = u32::MAX;

/// What a name's path leaves in `xmm0`.
enum Out {
    /// `c6c68`: clamped to `[0, 1]`.
    Clamp(f32),
    /// Straight to the store `c6c80`.
    Store(f32),
}

/// `d1410`. `e` is its entry `ESP`. One for no unit; else the unit's
/// animation record (body `+ [+12a]`, signed): kind `700005c` answers
/// `1c6e30`'s ratio, kind `700005d` one less it, and a record with no
/// graph (`+0` none) or no animation (`+6` none) zero (one for the
/// complement); another kind answers one.
pub async fn unit_animation<H: Callout>(h: &mut H, e: u32, unit: u32) -> f32 {
    let one = h.f32_at(at::ONE);
    if unit == NONE {
        return one;
    }
    let body = h.body(Datum(unit));
    let record = body.wrapping_add(i32::from(h.field(body, ObjectCore::ANIMATION_MANAGER)) as u32);
    let kind = h.field(record, block_tail::OVERLAY_NAME);
    let complement = match kind {
        names::KIND_RATIO => false,
        names::KIND_COMPLEMENT => true,
        _ => return one,
    };
    let empty = h.field(record, AnimationBlock::TAG) == NONE || h.field(record, AnimationBlock::INDEX) == 0xffff;
    let v = if empty {
        0.0
    } else {
        h.enter(e.wrapping_sub(4));
        let r = h.call("unit import 1c6e30", GuestCall::new(RATIO).esi(record)).await;
        f32::from_bits(r.xmm0 as u32)
    };
    if complement { Sse::new().sub(one, v) } else { v }
}

/// `c6b90`. `e` is the entry `ESP`; `value` and `active` the out pointers.
/// Returns `eax`.
pub async fn unit_import<H: Callout>(h: &mut H, e: u32, object: u32, name: u32, value: u32, active: u32) -> u32 {
    let mut x = Sse::new();
    let body = h.body(Datum(object));
    let part = kind_part(body);
    let f = |h: &H, field: Off<f32>| h.field(part, field);
    let byte = |h: &H, field: Off<u8>| f32::from(h.field(part, field));

    let out = match name {
        names::VERTICAL_THRUST => Out::Clamp(h.element(part, UnitPart::THROTTLE, 2)),
        names::CROUCH => Out::Clamp(f(h, UnitPart::CROUCH)),
        names::MOUTH_APERTURE => Out::Clamp(f(h, UnitPart::DIALOGUE_DECAY)),
        names::ACTIVE_CAMOUFLAGE => Out::Clamp(f(h, UnitPart::CAMO_LEVEL)),
        names::DRIVER_SEAT_POWER => Out::Clamp(h.element(part, UnitPart::SEAT_POWER, 0)),
        names::GUNNER_SEAT_POWER => Out::Clamp(h.element(part, UnitPart::SEAT_POWER, 1)),
        names::INTEGRATED_LIGHT_POWER => Out::Clamp(f(h, UnitPart::LIGHT_LEVEL)),
        names::AIMING_CHANGE => Out::Clamp(x.mul(byte(h, UnitPart::AIMING_CHANGE), h.f32_at(at::BYTE_SCALE))),
        names::HORIZONTAL_AIMING_CHANGE => Out::Clamp(x.mul(byte(h, UnitPart::HORIZONTAL_AIMING_CHANGE), h.f32_at(at::BYTE_SCALE))),
        names::BOOST => {
            h.enter(e.wrapping_sub(4));
            let r = h.call("unit import d1210", GuestCall::new(FRACTION).eax(object)).await;
            Out::Clamp(f32::from_bits(r.xmm0 as u32))
        }
        names::UNIT_OPEN => Out::Clamp(unit_animation(h, e.wrapping_sub(8), object).await),
        names::UNIT_CLOSED => {
            let v = unit_animation(h, e.wrapping_sub(8), object).await;
            Out::Clamp(x.sub(h.f32_at(at::ONE), v))
        }
        names::CAN_BLINK => {
            // `test bl, al` of `[+10a] >> 2`, then of `[+134] >> 18`.
            let hidden = (h.field(body, ObjectCore::DAMAGE_FLAGS) >> 2) & 1 != 0;
            if hidden || (h.field(part, UnitPart::FLAGS) >> 18) & 1 != 0 {
                Out::Store(0.0)
            } else {
                Out::Store(h.f32_at(at::ONE))
            }
        }
        names::DRIVER_SEAT_OCCUPIED => {
            if h.field(part, UnitPart::DRIVER).0 != NONE || (h.field(part, UnitPart::FLAGS) >> 1) & 1 != 0 {
                Out::Store(h.f32_at(at::ONE))
            } else {
                Out::Store(0.0)
            }
        }
        names::GUNNER_SEAT_OCCUPIED => {
            if h.field(part, UnitPart::GUNNER).0 == NONE {
                Out::Store(0.0)
            } else {
                Out::Store(h.f32_at(at::ONE))
            }
        }
        _ => return weapon(h, e, object, body, name, value, active).await,
    };

    let v = match out {
        Out::Clamp(v) => {
            if x.above(0.0, v) {
                0.0
            } else {
                let one = h.f32_at(at::ONE);
                if x.above(v, one) { one } else { v }
            }
        }
        Out::Store(v) => v,
    };
    // `c6c80`: the value, then the active byte; `al` is `bl`.
    let positive = x.above(v, h.f32_at(at::ZERO));
    h.put_f32(value, v);
    h.write_u8(active, u8::from(positive));
    1
}

/// `c6d3f`: the two names the held weapon answers (the weapon of the
/// body's signed byte `+212` in the list at `+218`), else `al` 0. `eax`
/// above `al` is the object, or the name less `1100059c` for a name the
/// `c6cd0` arm tested.
async fn weapon<H: Callout>(h: &mut H, e: u32, object: u32, body: u32, name: u32, value: u32, active: u32) -> u32 {
    let n = name as i32;
    let tested = n > names::VERTICAL_THRUST as i32 && n < names::DRIVER_SEAT_OCCUPIED as i32;
    let eax = (if tested { name.wrapping_sub(names::GUNNER_SEAT_POWER) } else { object }) & !0xff;
    let Some(&(_, ask)) = names::WEAPON.iter().find(|(n, _)| *n == name) else {
        return eax;
    };
    // `movsx cx, byte [edx+212]; cmp cx, -1`.
    let index = h.field(kind_part(body), UnitPart::WEAPON_INDEX);
    if index == -1 {
        return eax;
    }
    let weapon = h.element(kind_part(body), UnitPart::WEAPONS, i32::from(index) as u32).0;
    if weapon == NONE {
        return eax;
    }
    h.enter(e.wrapping_sub(8));
    h.call("unit import ff5f0", GuestCall::new(WEAPON_IMPORT).args([weapon, ask, value, active])).await.eax
}
