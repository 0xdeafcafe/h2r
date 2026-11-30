//! `d9640`, the damage report's application to one object, as a typed
//! kernel (docs/rewrites/sim-bridge/lifted-to-rust-map.md, slice K). Read at its address
//! with `h2 disasm`: the report is in `edi` (`byte +0`, flags `+4`, the
//! effect's tag `+8`, a word `+c`, the source object `+10`, a word `+14`,
//! the direction `+18`, the point `+24`, floats `+34`, `+44`, `+48`, a word
//! `+40`), the object the stack's one word (`ret 4`), `eax` the last callee's.
//!
//! In order:
//!
//! 1. The report's `+44` (`1.0` or more, when flag bit 0 is set; above
//!    [`ReportTuning::small`] otherwise) is added to the body's `+100` and
//!    `+f8` (each held at `1.0`), clearing the byte `+109`.
//! 2. With flag bit 0, a source object (`+10`) whose lookup is live: its
//!    owner (`cbd50`) is told (`101c80`) for report kind `0x14`, else, in
//!    game mode 1 with setting `e4` on and kind 3, the live lookup's `+f0` is
//!    raised by `1.0` to at most `3.0`.
//! 3. Unless body flag bit 11, the report's `+48` (flag bit 1) is added to
//!    `+fc` and `+f4` the same way, clearing `+108`.
//! 4. The impulse: when the body definition's `+14` and the effect
//!    definition's `+40` product exceed [`ReportTuning::threshold`] and flag
//!    bit 8 is set and bit 9 clear, the source is written into the body (`+c4`,
//!    `+c8`, `+c2`, unless the type is 5), a unit-type body with `+134`
//!    bit 19 set stops, and the direction (lifted by `0.15`, then `0.3`,
//!    normalised each time by `30bf0`) scales to the vectors the per-type
//!    callee takes: `de620` for type 0; `b7880` for types 1, 7 and 11;
//!    `10cf80` for 2 to 4; `fa820` for 5; `119020` for 12.
//! 5. Unless game mode 4: the event (`162030`, `1e9fa0`) for a unit-type body
//!    with flag bit 0 and bit 11 clear, the table entry of `+c` (`16bae0`,
//!    `1e8fa0`), the contact (`ca0b0`) for unit types, the destruction
//!    (`d6bc0`) for flag bit 10 and `a80f0` last.
//!
//! The floats are single-precision SSE; every `comiss`/`jbe` is a strict
//! greater-than that is false on a NaN, as written here.

use std::future::Future;

use guest_layout::Datum;

/// The retail constants the pass reads from the image's data, in one place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReportTuning {
    /// `1.0`: the ceiling of the healing values.
    pub one: f32,
    /// `1e-4`: the smallest healing amount that counts.
    pub small: f32,
    /// `0.001`: the smallest impulse that counts.
    pub threshold: f32,
    /// `0.5`: the report's `+34` above which the effect's flag counts.
    pub half: f32,
    /// `3.0` (`[0x45dbd4]`): the ceiling of the source's `+f0`, and the
    /// factor the impulse is multiplied by in the bonus mode.
    pub three: f32,
    /// `0.15` then `0.3`: how far the direction is lifted before each
    /// normalisation.
    pub lift: f32,
    pub lift_again: f32,
}

impl ReportTuning {
    pub const RETAIL: ReportTuning = ReportTuning {
        one: 1.0,
        small: f32::from_bits(0x38d1_b717),
        threshold: f32::from_bits(0x3a83_126f),
        half: 0.5,
        three: 3.0,
        lift: f32::from_bits(0x3e19_999a),
        lift_again: f32::from_bits(0x3e99_999a),
    };
}

/// The game mode byte (`[[0x4e6948] + 0xc]`) in which the event, contact and
/// destruction are skipped.
pub const MODE_SILENT: u8 = 4;
/// The mode word (`[[0x4e6948] + 8]`) the source's bonus needs.
pub const MODE_WORD_BONUS: u32 = 1;
/// The report kind (`byte +0`, low six bits) that tells the owner, and the
/// one that raises the bonus.
pub const KIND_OWNER: u8 = 0x14;
pub const KIND_BONUS: u8 = 3;
/// The kinds whose bits `0x1883` ask for the impulse floor, and the table of
/// callees by kind (`0xd9b4c`): 0 `de620`, 1 `b7880`, 2 `10cf80`, 3 `fa820`,
/// 4 `119020`, 5 nothing.
pub const FLOOR_KINDS: u32 = 0x1883;
pub const KIND_ROUTES: [u8; 13] = [0, 1, 2, 2, 2, 3, 5, 1, 5, 5, 5, 1, 4];

/// The report's flag bits.
pub mod flag {
    pub const HEAL: u32 = 1;
    pub const HEAL_SECOND: u32 = 2;
    pub const POINT_GIVEN: u32 = 4;
    pub const IMPULSE: u32 = 0x100;
    pub const NO_IMPULSE: u32 = 0x200;
    pub const DESTROY: u32 = 0x400;
    pub const QUIET: u32 = 0x800;
}

/// The body offsets the pass reads and writes.
pub mod body {
    pub const KIND: u32 = 0xaa;
    pub const SOURCE_WORD: u32 = 0xc2;
    pub const SOURCE_A: u32 = 0xc4;
    pub const SOURCE_B: u32 = 0xc8;
    pub const HEAL_A: u32 = 0xf8;
    pub const HEAL_B: u32 = 0x100;
    pub const HEAL_C: u32 = 0xf4;
    pub const HEAL_D: u32 = 0xfc;
    pub const CLEAR_A: u32 = 0x108;
    pub const CLEAR_B: u32 = 0x109;
    pub const FLAGS: u32 = 0x10a;
    pub const STATE: u32 = 0x134;
    pub const OWNER_WORD: u32 = 0x212;
    /// The source's lookup: the slot word and the bonus float.
    pub const PEER_SLOT: u32 = 0x13c;
    pub const PEER_BONUS: u32 = 0xf0;
}

/// The report's fields, read once at the top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Report {
    pub byte0: u8,
    pub param: u32,
    pub source: Datum,
    pub word14: u16,
    pub direction: [f32; 3],
    pub f34: f32,
    pub word40: i16,
    pub f44: f32,
    pub f48: f32,
}

/// The reads, writes and calls the pass makes. `object` is the stack's
/// handle; the host knows the report and the body.
pub trait ReportHost {
    fn report(&self) -> Report;
    /// The report's flag dword `+4`, read fresh.
    fn flags(&self) -> u32;
    fn body_u8(&self, at: u32) -> u8;
    fn body_u16(&self, at: u32) -> u16;
    fn body_u32(&self, at: u32) -> u32;
    fn body_f32(&self, at: u32) -> f32;
    fn set_body_u8(&mut self, at: u32, v: u8);
    fn set_body_u16(&mut self, at: u32, v: u16);
    fn set_body_u32(&mut self, at: u32, v: u32);
    fn set_body_f32(&mut self, at: u32, v: f32);
    /// The body definition's `+14`; the effect definition's `+40` and the
    /// byte `+14`.
    fn body_scale(&self) -> f32;
    fn effect_scale(&self) -> f32;
    fn effect_flags(&self) -> u8;
    /// The source's lookup: the word at `+13c` and the float at `+f0`.
    fn peer_slot(&self, peer: u32) -> u32;
    fn peer_bonus(&self, peer: u32) -> f32;
    fn set_peer_bonus(&mut self, peer: u32, v: f32);
    /// `[[0x4e6948] + 8]`, `[[0x4e6948] + 0xc]` and the bytes `[0x4f55e4]`,
    /// `[0x4f55e6]`.
    fn mode_word(&self) -> u32;
    fn mode_byte(&self) -> u8;
    fn setting_e4(&self) -> bool;
    fn setting_e6(&self) -> bool;
    /// `badc0(eax: source; 3)`.
    fn lookup(&mut self, source: Datum) -> impl Future<Output = u32> + Send;
    /// `cbd50(eax: source, cx: the source's owner word)`: the owner, `-1` for none.
    fn owner_of(&mut self, source: Datum) -> impl Future<Output = u32> + Send;
    /// `101c80(eax: owner; object)`.
    fn notify_owner(&mut self, owner: u32, object: Datum) -> impl Future<Output = ()> + Send;
    /// `30bf0(eax: &v)`: the vector normalised in place.
    fn normalize(&mut self, v: [f32; 3]) -> impl Future<Output = [f32; 3]> + Send;
    /// `de620(object, &v)`.
    fn impulse_0(&mut self, object: Datum, v: [f32; 3]) -> impl Future<Output = ()> + Send;
    /// `b7880(object, arg, point, &v, 0)`: `arg` is `-1` or the report's word `+40`.
    fn impulse_1(&mut self, object: Datum, arg: i32, v: [f32; 3]) -> impl Future<Output = ()> + Send;
    /// `10cf80(eax: &v; object, flags)`: `flags` is the stack slot's dword, the
    /// body definition's address with its low byte the effect's test.
    fn impulse_2(&mut self, object: Datum, v: [f32; 3], test: bool) -> impl Future<Output = ()> + Send;
    /// `fa820(ebx: object, esi: &v)`.
    fn impulse_3(&mut self, object: Datum, v: [f32; 3]) -> impl Future<Output = ()> + Send;
    /// `119020(esi: &v; object)`.
    fn impulse_4(&mut self, object: Datum, v: [f32; 3]) -> impl Future<Output = ()> + Send;
    /// `162030()`: the event list, 0 for none.
    fn event_list(&mut self) -> impl Future<Output = u32> + Send;
    /// `1e9fa0(list, object, param, word14, byte0)`.
    fn event(&mut self, list: u32, object: Datum, report: &Report) -> impl Future<Output = ()> + Send;
    /// `16bae0(eax: handle; esi: the table)`: `eax`.
    fn table_has(&mut self, handle: u32) -> impl Future<Output = u32> + Send;
    /// `1e8fa0(eax: handle, dl: byte0, ecx: object)`.
    fn table_apply(&mut self, handle: u32, byte0: u8, object: Datum) -> impl Future<Output = ()> + Send;
    /// `ca0b0(object, report)`.
    fn contact(&mut self, object: Datum) -> impl Future<Output = ()> + Send;
    /// `d6bc0(object)`.
    fn destroyed(&mut self, object: Datum) -> impl Future<Output = ()> + Send;
    /// `a80f0(esi: report; object)`: `eax`.
    fn finish(&mut self, object: Datum) -> impl Future<Output = u32> + Send;
}

fn clamp(v: f32, one: f32) -> f32 {
    if v > one { one } else { v }
}

/// The amount a heal step applies: `Some` when it runs. With the first flag
/// the amount is at least `one`; otherwise it must exceed `small`.
fn heal_amount(t: &ReportTuning, amount: f32, bit: bool) -> Option<f32> {
    if bit {
        if amount > t.one { (amount > t.small).then_some(amount) } else { Some(t.one) }
    } else {
        (amount > t.small).then_some(amount)
    }
}

fn scale(v: [f32; 3], s: f32) -> [f32; 3] {
    [v[0] * s, v[1] * s, v[2] * s]
}

/// `d9640 (report: edi; object: stack 0) -> eax`; `ret 4`.
pub async fn report<H: ReportHost>(host: &mut H, t: &ReportTuning, object: Datum) -> u32 {
    let r = host.report();
    if let Some(x) = heal_amount(t, r.f44, host.flags() & flag::HEAL != 0) {
        let v = clamp(x + host.body_f32(body::HEAL_B), t.one);
        host.set_body_f32(body::HEAL_B, v);
        let v = clamp(host.body_f32(body::HEAL_A) + x, t.one);
        host.set_body_f32(body::HEAL_A, v);
        host.set_body_u8(body::CLEAR_B, 0);
    }
    if host.flags() & flag::HEAL != 0 && !r.source.is_none() {
        let peer = host.lookup(r.source).await;
        if peer != 0 {
            let owner = host.owner_of(r.source).await;
            if owner != u32::MAX {
                let kind = r.byte0 & 0x3f;
                if kind == KIND_OWNER {
                    host.notify_owner(owner, object).await;
                } else if host.peer_slot(peer) != u32::MAX
                    && host.mode_word() == MODE_WORD_BONUS
                    && host.setting_e4()
                    && kind == KIND_BONUS
                {
                    let v = host.peer_bonus(peer) + t.one;
                    host.set_peer_bonus(peer, v);
                    if v > t.three {
                        host.set_peer_bonus(peer, t.three);
                    }
                }
            }
        }
    }
    if host.body_u16(body::FLAGS) >> 11 & 1 == 0 {
        if let Some(x) = heal_amount(t, r.f48, host.flags() & flag::HEAL_SECOND != 0) {
            let v = clamp(x + host.body_f32(body::HEAL_D), t.one);
            host.set_body_f32(body::HEAL_D, v);
            let v = clamp(host.body_f32(body::HEAL_C) + x, t.one);
            host.set_body_f32(body::HEAL_C, v);
            host.set_body_u8(body::CLEAR_A, 0);
        }
    }
    impulse(host, t, &r, object).await;
    if host.mode_byte() != MODE_SILENT {
        let fl = host.flags();
        let bits = 1u32 << (host.body_u8(body::KIND) & 31);
        if fl & flag::QUIET == 0 && bits as u8 & 3 != 0 && fl & flag::HEAL != 0 {
            if host.event_list().await != 0 {
                let list = host.event_list().await;
                host.event(list, object, &r).await;
            }
            if r.param != u32::MAX && host.table_has(r.param).await != 0 {
                host.table_apply(r.param, r.byte0, object).await;
            }
        }
    }
    let bits = 1u32 << (host.body_u8(body::KIND) & 31);
    if bits as u8 & 3 != 0 {
        host.contact(object).await;
    }
    if host.flags() & flag::DESTROY != 0 {
        host.destroyed(object).await;
    }
    host.finish(object).await
}

/// Step 4: the impulse, ending where retail jumps to `d9a7c`.
async fn impulse<H: ReportHost>(host: &mut H, t: &ReportTuning, r: &Report, object: Datum) {
    let body_scale = host.body_scale();
    if !(body_scale > t.threshold) {
        return;
    }
    let fl = host.flags();
    if fl & flag::IMPULSE == 0 {
        return;
    }
    let mut s = host.effect_scale() * body_scale;
    if fl & flag::NO_IMPULSE != 0 || !(s > t.threshold) {
        return;
    }
    let kind = host.body_u8(body::KIND) as i8;
    let bits = 1u32 << (kind as u32 & 31);
    if bits as u8 & 0x20 == 0 {
        host.set_body_u32(body::SOURCE_A, r.param);
        host.set_body_u32(body::SOURCE_B, r.source.raw());
        host.set_body_u16(body::SOURCE_WORD, r.word14);
    }
    if bits as u8 & 3 != 0 && host.body_u32(body::STATE) >> 19 & 1 != 0 {
        return;
    }
    let test = r.f34 > t.half && host.effect_flags() & 0x20 != 0;
    let mode_bonus = host.mode_word() == MODE_WORD_BONUS;
    let direct = scale(r.direction, s);
    if mode_bonus && host.setting_e6() {
        s *= t.three;
    }
    let lifted = [r.direction[0], r.direction[1], r.direction[2] + t.lift];
    let n = host.normalize(lifted).await;
    let first = scale(n, s);
    let again = [n[0], n[1], n[2] + t.lift_again];
    let n = host.normalize(again).await;
    let second = scale(n, s);
    if bits & FLOOR_KINDS != 0 && !(s > t.lift_again) {
        return;
    }
    if kind as u32 > 0xc {
        return;
    }
    match KIND_ROUTES[kind as usize] {
        0 => host.impulse_0(object, second).await,
        1 => {
            if host.flags() & flag::POINT_GIVEN != 0 {
                host.impulse_1(object, -1, first).await;
            } else {
                host.impulse_1(object, i32::from(r.word40), direct).await;
            }
        }
        2 => host.impulse_2(object, second, test).await,
        3 => host.impulse_3(object, second).await,
        4 => host.impulse_4(object, second).await,
        _ => {}
    }
}

#[cfg(test)]
mod tests;
