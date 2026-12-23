//! The weapon group's barrel and magazine writers as typed kernels
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, slice K): `100390` and `1003e0` mark a
//! barrel, `102a80` starts a magazine's reload, `102b90` fills a magazine
//! and `102cc0` begins its reload state. Each is read at its address with
//! `h2 disasm`. They write the body through the typed
//! [`WeaponPart`](super::part::WeaponPart), the bytes the host then copies
//! to the guest; the callees that read the body (`1008f0`, `1058b0`,
//! `105a80`, `1039a0`, `100b80`, `a7cd0`) are the host's awaited calls, and
//! the host writes the body out before each and reads it back after.
//!
//! Retail's own names for the two arrays are triggers in the definition
//! (`+2cc`) and the `+2c4` records (`0x5c` apiece) here are the magazines.
//! The functions take their arguments in retail's registers and stack
//! words, which differ even among siblings (`102b90` takes the weapon on the
//! stack and the magazine in `edi`, `102cc0` the other way about); the
//! kernels name them. Every kernel answers the full `eax` retail leaves,
//! which the differential compares whole.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `100390` | `eax` weapon, `ecx` barrel | `al` 1 when the barrel exists; flag bit 2 set |
//! | `1003e0` | `eax` weapon, `ecx` barrel | the same with flag bit 5 |
//! | `102a80` | stack: weapon, magazine | `al` 1 when the reload began |
//! | `102b90` | `edi` magazine; stack: weapon | the replicate's `eax` |
//! | `102cc0` | `edi` weapon; stack: magazine | `105a80`'s `eax` |

use std::future::Future;

use super::leaves;
use super::part::{self, TRIGGER_STATES, TriggerState, WeaponPart};
use crate::kind_part::in_body;
use crate::table::ObjectRecord;

/// The words of the definition's magazine record (`0x5c` bytes at `+2c4`)
/// the writers read, at their offsets in the record. The host reads each
/// when the kernel asks, as retail does (a definition with no magazines has
/// nothing to read past its array).
pub mod magazine_at {
    use sim_tags::generated::layout::WeapMagazines;

    /// The flags; bit 0 empties the magazine before `102b90` fills it.
    pub const FLAGS: u32 = WeapMagazines::FLAGS.offset;
    /// The rounds a magazine holds (the tag's loaded maximum).
    pub const CAPACITY: u32 = WeapMagazines::ROUNDS_LOADED_MAXIMUM.offset;
    /// The rounds one fill adds, at most (the tag's rounds reloaded).
    pub const PER_FILL: u32 = WeapMagazines::ROUNDS_RELOADED.offset;
    /// What `102a80` starts (`1039a0`'s `eax`): the tag's reloading effect.
    pub const START_EFFECT: u32 = WeapMagazines::RELOADING_EFFECT.offset;
    /// What `102cc0` starts: the tag's chambering effect.
    pub const RELOAD_EFFECT: u32 = WeapMagazines::CHAMBERING_EFFECT.offset;
}

/// What the writers read of the weapon's definition.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Definition {
    /// `+292`: the kind; 1 chooses the reload state by the magazine's.
    pub kind: u16,
}

/// The reads and calls the magazine writers make. Each callout is handed
/// the body, which the host writes out before and reads back after.
pub trait WriterHost {
    /// The definition's words.
    fn definition(&self, body: &ObjectRecord) -> Definition;
    /// The `size` (1, 2 or 4) bytes at `at` ([`magazine_at`]) of the
    /// definition's magazine record `index` (a sign-extended word; retail
    /// reads `index * 0x5c` bytes into the array whatever the count),
    /// zero-extended.
    fn magazine(&self, body: &ObjectRecord, index: i32, at: u32, size: u32) -> u32;
    /// `1008f0(eax: magazine; weapon, 0)`: its `eax`, the rounds the weapon
    /// can load.
    fn rounds(&mut self, body: &mut ObjectRecord, weapon: u32, magazine: i32) -> impl Future<Output = u32> + Send;
    /// `1058b0(weapon, state, 0)`: ECX flows through to 102b60 and 102d4a.
    fn set_state(&mut self, body: &mut ObjectRecord, weapon: u32, state: u32) -> impl Future<Output = u32> + Send;
    /// `105a80(eax: code, ecx: from set_state; weapon, magazine)`: its `eax`. `magazine` is the
    /// stack word as the caller had it.
    fn notify(
        &mut self,
        body: &mut ObjectRecord,
        code: u32,
        ecx: u32,
        weapon: u32,
        magazine: u32,
    ) -> impl Future<Output = u32> + Send;
    /// `1039a0(eax: effect, ecx: weapon; -1, 0, 0)`: its `eax`.
    fn start_effect(&mut self, body: &mut ObjectRecord, effect: u32, weapon: u32) -> impl Future<Output = u32> + Send;
    /// `100b80(eax: magazine; weapon, delta)`.
    fn rounds_changed(
        &mut self,
        body: &mut ObjectRecord,
        weapon: u32,
        magazine: i32,
        delta: i32,
    ) -> impl Future<Output = ()> + Send;
    /// `a7cd0(eax: weapon)`: its `eax`.
    fn replicate(&mut self, body: &mut ObjectRecord, weapon: u32) -> impl Future<Output = u32> + Send;
}

/// `100390` and `1003e0 (weapon: eax, barrel: ecx) -> al`: when the barrel
/// is below the definition's count (signed), sets `bit` in its flag byte
/// (`+4` of its state, at `+1a4 + 34 * barrel`) and answers its state's
/// address (`body_address`, the body's guest address) with `al` 1; else
/// 0 over the weapon's slot times 3, what `eax` held.
pub fn mark_barrel(
    body: &mut ObjectRecord,
    body_address: u32,
    weapon: u32,
    barrels: i32,
    barrel: i32,
    bit: u8,
) -> u32 {
    if barrels <= barrel {
        return (weapon & 0xffff).wrapping_mul(3) & !0xff;
    }
    let at = part::barrel(barrel, 4);
    let flags = body.weapon_at::<u8>(at);
    body.set_weapon_at::<u8>(at, flags | bit);
    let state = part::barrel_state(body_address, barrel as u32);
    state & !0xff | 1
}

/// The magazine's capacity word, signed.
fn capacity_of<H: WriterHost>(host: &H, body: &ObjectRecord, index: i32) -> i16 {
    host.magazine(body, index, magazine_at::CAPACITY, 2) as u16 as i16
}

/// The magazine state word, signed.
fn state_of(body: &ObjectRecord, magazine: i32) -> i32 {
    i32::from(body.weapon_at::<i16>(part::magazine(magazine, 0)))
}

/// `eax` when a state gate refuses: `sub eax, 4` leaves 0 for state 4, else
/// the state less 5.
const fn refused(state: i32) -> u32 {
    if state == 4 { 0 } else { state.wrapping_sub(5) as u32 }
}

/// `102a80 (weapon: stack 0, magazine: stack 1) -> al`: starts a magazine's
/// reload. The magazine's state must be idle (0), or 5, or 4 when the
/// reload code is 3: the code is 1 for a definition of another kind, else 2,
/// or 3 when the state is 3 or 4. Then the weapon must be idle (`101e80`),
/// `1008f0` must answer a positive count and the magazine's rounds
/// (`+8`) be below the capacity; the reload is set up through `1058b0`,
/// `105a80` and `1039a0`.
pub async fn magazine_start<H: WriterHost>(host: &mut H, body: &mut ObjectRecord, weapon: u32, magazine_word: u32) -> u32 {
    let index = magazine_word as u16 as i16 as i32;
    let def = host.definition(body);
    let state = state_of(body, index);
    let code: u32 = if def.kind != 1 {
        1
    } else if state == 3 || state == 4 {
        3
    } else {
        2
    };
    let go = match state {
        0 | 5 => true,
        4 => code == 3,
        _ => false,
    };
    if !go {
        // `mov al, dl` with `dl` 0.
        return refused(state) & !0xff;
    }
    let idle = idle_of(body);
    if idle as u8 == 0 {
        return idle & !0xff;
    }
    let count = host.rounds(body, weapon, index).await;
    if (count as i32) <= 0 || body.weapon_at::<i16>(part::magazine(index, 8)) >= capacity_of(host, body, index) {
        return count & !0xff;
    }
    let ecx = host.set_state(body, weapon, (index + 5) as u32).await;
    host.notify(body, code, ecx, weapon, magazine_word).await;
    let effect = host.magazine(body, index, magazine_at::START_EFFECT, 4);
    let eax = host.start_effect(body, effect, weapon).await;
    eax & !0xff | 1
}

/// `102b90 (weapon: stack 0; magazine: edi) -> eax`: fills a magazine. The
/// rounds the weapon can load (`1008f0`) or the definition's per-fill count,
/// the smaller, join the magazine's rounds, up to its capacity; the new
/// count is told to `100b80` when the body's flag bit 3 is set, and written
/// with the two hold words set to none. A definition flag bit 0 empties the
/// magazine first. `edi_word`'s low half is the magazine, sign-extended.
pub async fn magazine_fill<H: WriterHost>(host: &mut H, body: &mut ObjectRecord, weapon: u32, edi_word: u32) -> u32 {
    let index = edi_word as u16 as i16 as i32;
    let rounds_at = part::magazine(index, 8);
    if host.magazine(body, index, magazine_at::FLAGS, 1) & 1 != 0 {
        body.set_weapon_at::<u16>(rounds_at, 0);
    }
    let count = host.rounds(body, weapon, index).await as i32;
    let per_fill = host.magazine(body, index, magazine_at::PER_FILL, 2) as u16 as i16;
    let take = i32::from(per_fill).min(count);
    let old = body.weapon_at::<u16>(rounds_at);
    let sum = old.wrapping_add(take as u16) as i16;
    let capacity = capacity_of(host, body, index);
    let new = if sum > capacity { capacity } else { sum };
    if body.part_field(WeaponPart::FLAGS) >> 3 & 1 != 0 {
        host.rounds_changed(body, weapon, index, i32::from(new) - i32::from(old as i16)).await;
    }
    body.set_weapon_at::<u16>(rounds_at, new as u16);
    body.set_weapon_at::<i16>(part::magazine(index, 0xc), -1);
    body.set_weapon_at::<i16>(part::magazine(index, 0xe), -1);
    host.replicate(body, weapon).await
}

/// `102cc0 (magazine: stack 0; weapon: edi) -> eax`: begins a magazine's
/// reload state when its state is 0 or 5 and the weapon is idle: the reload
/// effect starts (`1039a0`), the state becomes the magazine's plus 3
/// (`1058b0`) and `105a80` is told with code 6.
pub async fn magazine_begin<H: WriterHost>(host: &mut H, body: &mut ObjectRecord, weapon: u32, magazine_word: u32) -> u32 {
    let index = magazine_word as u16 as i16 as i32;
    let state = state_of(body, index);
    if state != 0 && state != 5 {
        return refused(state);
    }
    let idle = idle_of(body);
    if idle as u8 == 0 {
        return idle;
    }
    let effect = host.magazine(body, index, magazine_at::RELOAD_EFFECT, 4);
    host.start_effect(body, effect, weapon).await;
    let ecx = host.set_state(body, weapon, (index + 3) as u32).await;
    host.notify(body, 6, ecx, weapon, magazine_word).await
}

/// `101e80` over the body: 1 when its bytes `+20c` and `+218` and dword
/// `+178` are zero ([`leaves::idle`]).
fn idle_of(body: &ObjectRecord) -> u32 {
    use super::Raw;
    leaves::idle(
        body.b8(TRIGGER_STATES + TriggerState::STATE.offset),
        body.b8(TRIGGER_STATES + TriggerState::SIZE + TriggerState::STATE.offset),
        body.b32(in_body(WeaponPart::STATE).offset),
    )
}

#[cfg(test)]
mod tests;
