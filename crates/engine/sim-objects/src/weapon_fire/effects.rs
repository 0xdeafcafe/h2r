//! The weapon's effect starters `1039a0` and `103a60` as typed kernels
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), each read at its
//! address with `h2 disasm`. The callees stay guest calls: the holder
//! `101ec0` (a typed entry), the effect probe `17b160`, the effect spawners
//! `176780` and `1766b0`, and the sound start `189060`.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `1039a0` | `eax` effect, `ecx` weapon; stack: handle, float, word; `ret 0c` | `eax` the effect handle, or none |
//! | `103a60` | `eax` weapon, `esi` effect | `eax` the spawned effect, or none |
//!
//! The effect's tag group (the dword at its tag-table entry, indexed by the
//! sign-extended low word of the handle) picks `1039a0`'s path: `effe` (an
//! effect: the existing instance if `17b160` finds one, else a spawn on the
//! holder) or `snd!` (a sound started on the weapon's attachment).

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use guest_layout::points;

use super::{NONE, callee, global};
use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::weapon::part::WeaponPart;

/// [`WeaponPart::FLAGS`] bit 0: the weapon is in a holder's hand.
const HELD: u32 = 1;

/// The tag group `effe`.
pub const EFFECT_GROUP: u32 = 0x6566_6665;
/// The tag group `snd!`.
pub const SOUND_GROUP: u32 = 0x736e_6421;

/// `1039a0`'s stack arguments.
#[derive(Clone, Copy, Debug)]
pub struct StartArgs {
    /// An existing instance's handle, answered when the probe finds it.
    pub instance: u32,
    /// The `f32` bits the spawner's `xmm0` and a sound start take.
    pub scale: u32,
    /// The spawner's second stack argument.
    pub extra: u32,
}

/// `1039a0 (eax: effect, ecx: weapon; stack: instance, scale, extra) -> eax`;
/// `ret 0c`.
pub async fn start_effect<H: Callout>(h: &mut H, effect: u32, weapon: u32, a: StartArgs) -> u32 {
    if effect == NONE {
        return NONE;
    }
    let holder = h.call("weapon effect holder 101ec0", GuestCall::new(callee::HOLDER).eax(weapon)).await.eax;
    let b = h.body(Datum(weapon));
    let part = kind_part(b);
    let attached = if h.field(part, WeaponPart::FLAGS) & HELD != 0 { h.field(part, WeaponPart::HOLDER) } else { NONE };
    let entries = h.read_u32(points::TAG_ENTRIES.base);
    // `movsx eax, bx; shl eax, 4`.
    let group = h.read_u32(entries.wrapping_add(((effect as u16 as i16 as i32) << 4) as u32));
    match group {
        EFFECT_GROUP => {
            let found = h.call("weapon effect probe 17b160", GuestCall::new(callee::EFFECT_PROBE).edi(a.instance).args([effect])).await.eax;
            if found & 0xff != 0 {
                return a.instance;
            }
            let call = GuestCall::new(callee::EFFECT_SPAWN).edx(holder).ebx(0).xmm0(u128::from(a.scale)).args([effect, a.extra, 0, 0]);
            h.call("weapon effect spawn 176780", call).await.eax
        }
        SOUND_GROUP => {
            let eax = h.read_u32(global::SOUND_ARG_A);
            let ecx = h.read_u32(global::SOUND_ARG_B);
            let call = GuestCall::new(callee::SOUND_START).eax(eax).ecx(ecx).ebx(effect).args([attached, NONE, a.scale]);
            h.call("weapon effect sound 189060", call).await;
            NONE
        }
        _ => NONE,
    }
}

/// `103a60 (eax: weapon, esi: effect) -> eax`: the effect spawned on the
/// weapon's holder (`1766b0`), or none without either.
pub async fn holder_effect<H: Callout>(h: &mut H, weapon: u32, effect: u32) -> u32 {
    if effect == NONE {
        return NONE;
    }
    let holder = h.call("weapon holder effect holder 101ec0", GuestCall::new(callee::HOLDER).eax(weapon)).await.eax;
    if holder == NONE {
        return NONE;
    }
    h.call("weapon holder effect spawn 1766b0", GuestCall::new(callee::HOLDER_SPAWN).edx(holder).args([effect, 0, 0, 0])).await.eax
}
