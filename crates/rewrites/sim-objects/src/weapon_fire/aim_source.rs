//! The weapon aim source `1fddd0` as a typed kernel
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at its address
//! with `h2 disasm`.
//!
//! `1fddd0 (eax: player, edi: out vector, edx: reference point; stack: aim,
//! angle, id) -> al`; `ret 0c`. The player's record (`[4f55f0] + 0x44`,
//! `0x888` bytes a player) holds a mode word `+6fe`.
//!
//! | Mode | Result |
//! |---|---|
//! | 4 | `al` 1; `*id` is none |
//! | 2 | `al` 1; the target's id (`+724` when `+722` is 1: the record `0x3c` bytes at `[502418] + 0x44`, its `+20` when its word `+24` is at least 1) into `*id`, none otherwise; the direction: the record's stored vector `+7b0` (with `+7ac` into `*aim` when it is not null) when its byte `+7a8` is set, else the record's point `+79c` less the reference point, normalised (`30bf0`); then the player's aim vector (`1fe120`, into the frame) and, when the direction's dot with it is below `[45dfd8]`, the direction is turned about their cross product (a rotation by the scale `[45e2a8]`), `*angle` is the record's `+7bc` |
//! | other | `al` 0; `*id` is none |
//!
//! The frame is retail's (`sub esp, 0x20` and three pushes): the locals
//! `[esp + n]` lie at `frame + n`, `frame = entry esp - 0x2c`. `*angle` is
//! written without a test, as retail does.

use guest_layout::entry::GuestCall;

use super::NONE;
use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ZERO};

/// `sub esp, 0x20` and three pushes.
pub const FRAME: u32 = 0x2c;
/// The players' array's pointer; the data at `+0x44`, records of `0x888` bytes.
pub const PLAYERS: u32 = 0x004f_55f0;
/// The other array's pointer (records of `0x3c` bytes at `+0x44`).
pub const TARGETS: u32 = 0x0050_2418;
/// `(eax: player, ecx: out)`, the player's aim vector.
pub const PLAYER_AIM: u32 = 0x001f_e120;
/// `(eax: out, ecx: vector)`, a vector perpendicular to `ecx` (`VECTOR_PERPENDICULAR`).
pub const PERPENDICULAR: u32 = 0x0011_d000;
/// `[45dfd8]`, the dot threshold and the position scale; `[45e2a8]` and `[45dbbc]`, the rotation's scales.
pub const THRESHOLD: u32 = 0x0045_dfd8;
pub const SCALE_A: u32 = 0x0045_e2a8;
pub const SCALE_B: u32 = 0x0045_dbbc;

/// The stack arguments: pointers, the first two written only when set.
#[derive(Clone, Copy, Debug)]
pub struct Args {
    pub aim: u32,
    pub angle: u32,
    pub id: u32,
}

/// `1fddd0`; the answer is `al`.
pub async fn aim_source<H: Callout>(h: &mut H, entry_esp: u32, player: u32, out: u32, reference: u32, a: Args) -> u8 {
    let s = entry_esp.wrapping_sub(FRAME);
    h.enter(s);
    let at = |n: u32| s.wrapping_add(n);
    let data = h.read_u32(h.read_u32(PLAYERS).wrapping_add(0x44));
    let record = data.wrapping_add((player & 0xffff).wrapping_mul(0x888));
    let mode = h.read_u16(record.wrapping_add(0x6fe));
    let mut id = NONE;
    let mut result = 0u8;
    h.write_u32(at(0x10), NONE);
    if mode == 4 {
        result = 1;
        h.write_u8(at(0x0f), 1);
    } else if mode == 2 {
        result = 1;
        h.write_u8(at(0x0f), 1);
        if h.read_u16(record.wrapping_add(0x722)) == 1 {
            let target = h.read_u32(record.wrapping_add(0x724));
            if target != NONE {
                let base = h.read_u32(h.read_u32(TARGETS).wrapping_add(0x44));
                let t = base.wrapping_add((target & 0xffff).wrapping_mul(0x3c));
                if (h.read_u16(t.wrapping_add(0x24)) as i16) >= 1 {
                    id = h.read_u32(t.wrapping_add(0x20));
                }
            }
        }
        direction(h, s, player, out, reference, record, a).await;
        let angle = h.read_u32(record.wrapping_add(0x7bc));
        h.write_u32(a.angle, angle);
    }
    if a.id != 0 {
        h.write_u32(a.id, id);
    }
    result
}

/// The direction into `out` and, in mode 2, the turn toward the aim vector.
async fn direction<H: Callout>(h: &mut H, s: u32, player: u32, out: u32, reference: u32, record: u32, a: Args) {
    let at = |n: u32| s.wrapping_add(n);
    if h.read_u8(record.wrapping_add(0x7a8)) != 0 {
        for i in 0..3 {
            let v = h.read_u32(record.wrapping_add(0x7b0 + 4 * i));
            h.write_u32(out.wrapping_add(4 * i), v);
        }
        if a.aim != 0 {
            let v = h.read_u32(record.wrapping_add(0x7ac));
            h.write_u32(a.aim, v);
        }
    } else {
        for i in 0..3 {
            let v = h.f32_at(record.wrapping_add(0x79c + 4 * i)) - h.f32_at(reference.wrapping_add(4 * i));
            h.put_f32(out.wrapping_add(4 * i), v);
        }
        h.call("aim source normalise 30bf0", GuestCall::new(super::eye::NORMALIZE).eax(out)).await;
    }
    h.call("aim source player aim 1fe120", GuestCall::new(PLAYER_AIM).eax(player).ecx(at(0x20))).await;
    let p = [h.f32_at(out), h.f32_at(out.wrapping_add(4)), h.f32_at(out.wrapping_add(8))];
    let ax = [h.f32_at(at(0x20)), h.f32_at(at(0x24)), h.f32_at(at(0x28))];
    let dot = p[2] * ax[2] + p[1] * ax[1] + p[0] * ax[0];
    let threshold = h.f32_at(THRESHOLD);
    // `comiss`, `jbe`: an unordered dot, or one at least the threshold, skips the turn.
    if threshold > dot {
        turn(h, s, out, p, ax).await;
    }
}

/// `30bf0` on the vector at `v`: the length it answers in `xmm0`.
async fn normalise<H: Callout>(h: &mut H, v: u32) -> f32 {
    let r = h.call("aim source normalise 30bf0", GuestCall::new(super::eye::NORMALIZE).eax(v)).await;
    f32::from_bits(r.xmm0 as u32)
}

/// The turn: the cross product of the direction and the aim vector (when it
/// has length), the aim vector into `out` and a rotation about the cross.
async fn turn<H: Callout>(h: &mut H, s: u32, out: u32, p: [f32; 3], a: [f32; 3]) {
    let at = |n: u32| s.wrapping_add(n);
    h.put_f32(at(0x14), p[2] * a[1] - p[1] * a[2]);
    h.put_f32(at(0x18), p[0] * a[2] - p[2] * a[0]);
    h.put_f32(at(0x1c), p[1] * a[0] - p[0] * a[1]);
    let mut usable = true;
    let zero = h.f32_at(ZERO);
    // `ucomiss`, `jp`: only an ordered zero length takes the perpendicular.
    let length = normalise(h, at(0x14)).await;
    if length == zero {
        h.call("aim source perpendicular 11d000", GuestCall::new(PERPENDICULAR).eax(at(0x14)).ecx(at(0x20))).await;
        let length = normalise(h, at(0x14)).await;
        if length == zero {
            usable = false;
        }
    }
    // The aim vector replaces the direction whether or not the cross was usable.
    for i in 0..3 {
        let v = h.read_u32(at(0x20 + 4 * i));
        h.write_u32(out.wrapping_add(4 * i), v);
    }
    if !usable {
        return;
    }
    let n = [h.f32_at(at(0x14)), h.f32_at(at(0x18)), h.f32_at(at(0x1c))];
    // The direction is now the aim vector.
    let p = [h.f32_at(out), h.f32_at(out.wrapping_add(4)), h.f32_at(out.wrapping_add(8))];
    let c = h.f32_at(THRESHOLD);
    let c2 = h.f32_at(SCALE_A);
    let c3 = h.f32_at(SCALE_B);
    let d = (p[2] * n[2] + p[1] * n[1] + p[0] * n[0]) * c2;
    let t0 = p[1] * n[2] - p[2] * n[1];
    let t1 = p[2] * n[0] - p[0] * n[2];
    let t2 = p[0] * n[1] - p[1] * n[0];
    let x = d * n[0] + p[0] * c - t0 * c3;
    let y = n[1] * d + p[1] * c - t1 * c3;
    let z = n[2] * d + p[2] * c - t2 * c3;
    h.put_f32(out, x);
    h.put_f32(out.wrapping_add(4), y);
    h.put_f32(out.wrapping_add(8), z);
}
