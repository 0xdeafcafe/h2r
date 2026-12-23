//! The weapon aim source `1fddd0` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at its address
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
use guest_layout::Off;

use super::barrel::words;
use super::NONE;
use crate::callout::Callout;
use crate::damage::guest::IMAGE_ZERO;
use crate::fields::Fields;

/// `sub esp, 0x20` and three pushes.
pub const FRAME: u32 = 0x2c;

/// The guest functions the aim source calls.
pub mod callee {
    /// `(eax: player, ecx: out)`, the player's aim vector.
    pub const PLAYER_AIM: u32 = 0x001f_e120;
    /// `(eax: out, ecx: vector)`, a vector perpendicular to `ecx` (`VECTOR_PERPENDICULAR`).
    pub const PERPENDICULAR: u32 = 0x0011_d000;
}

/// The guest globals the aim source reads.
pub mod global {
    /// The players' array's pointer; the data at `+0x44`, records of `0x888` bytes.
    pub const PLAYERS: u32 = 0x004f_55f0;
    /// The other array's pointer (records of `0x3c` bytes at `+0x44`).
    pub const TARGETS: u32 = 0x0050_2418;
    /// `[45dfd8]`, the dot threshold and the position scale.
    pub const THRESHOLD: u32 = 0x0045_dfd8;
    /// `[45e2a8]`, the rotation's scale of the dot.
    pub const SCALE_A: u32 = 0x0045_e2a8;
    /// `[45dbbc]`, the rotation's scale of the cross product.
    pub const SCALE_B: u32 = 0x0045_dbbc;
}

use callee::*;
use global::*;

guest_layout::layout! {
    /// The aim source's frame (`esp` once its registers are pushed).
    pub struct Frame: 0x2c {
        /// Set to one in the two modes that answer.
        ANSWERED answered @ 0x0f: u8,
        /// The target's id, none unless the target is taken.
        ID id @ 0x10: u32,
        /// The cross product of the direction and the aim vector.
        CROSS cross @ 0x14: [f32; 3],
        /// The player's aim vector (`1fe120`).
        AIM aim @ 0x20: [f32; 3],
    }
}

guest_layout::layout! {
    /// A player's record in the players' array, the fields the aim source
    /// reads.
    pub struct Player: 0x888 {
        /// The aim mode: 4 answers with no target, 2 with the record's aim.
        MODE mode @ 0x6fe: u16,
        /// Whether the record's target is one of the other array's.
        TARGET_KIND target_kind @ 0x722: u16,
        /// The target's handle in the other array.
        TARGET target @ 0x724: u32,
        /// The point the aim goes at.
        POINT point @ 0x79c: [f32; 3],
        /// Whether the record stores its own direction.
        HAS_DIRECTION has_direction @ 0x7a8: u8,
        /// The stored direction's aim word.
        DIRECTION_AIM direction_aim @ 0x7ac: u32,
        /// The stored direction.
        DIRECTION direction @ 0x7b0: [f32; 3],
        /// The angle word the call passes back.
        ANGLE angle @ 0x7bc: u32,
    }
}

guest_layout::layout! {
    /// A record in the other array.
    pub struct Target: 0x3c {
        /// The target's id.
        ID id @ 0x20: u32,
        /// A count that must be at least one for the id to be taken.
        COUNT count @ 0x24: i16,
    }
}

/// The array header's data pointer.
const DATA: Off<u32> = Off::new(0x44);
/// [`Player::MODE`]s.
const MODE_NO_TARGET: u16 = 4;
const MODE_AIMED: u16 = 2;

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
    let data = h.field(h.read_u32(PLAYERS), DATA);
    let record = data.wrapping_add((player & 0xffff).wrapping_mul(Player::SIZE));
    let mode = h.field(record, Player::MODE);
    let mut id = NONE;
    let mut result = 0u8;
    h.set_field(s, Frame::ID, NONE);
    if mode == MODE_NO_TARGET {
        result = 1;
        h.set_field(s, Frame::ANSWERED, 1);
    } else if mode == MODE_AIMED {
        result = 1;
        h.set_field(s, Frame::ANSWERED, 1);
        if h.field(record, Player::TARGET_KIND) == 1 {
            let target = h.field(record, Player::TARGET);
            if target != NONE {
                let base = h.field(h.read_u32(TARGETS), DATA);
                let t = base.wrapping_add((target & 0xffff).wrapping_mul(Target::SIZE));
                if h.field(t, Target::COUNT) >= 1 {
                    id = h.field(t, Target::ID);
                }
            }
        }
        direction(h, s, player, out, reference, record, a).await;
        let angle = h.field(record, Player::ANGLE);
        h.write_u32(a.angle, angle);
    }
    if a.id != 0 {
        h.write_u32(a.id, id);
    }
    result
}

/// The direction into `out` and, in mode 2, the turn toward the aim vector.
async fn direction<H: Callout>(h: &mut H, s: u32, player: u32, out: u32, reference: u32, record: u32, a: Args) {
    if h.field(record, Player::HAS_DIRECTION) != 0 {
        for i in 0..3 {
            let v = h.element(record, words(Player::DIRECTION), i);
            h.write_u32(out.wrapping_add(4 * i), v);
        }
        if a.aim != 0 {
            let v = h.field(record, Player::DIRECTION_AIM);
            h.write_u32(a.aim, v);
        }
    } else {
        for i in 0..3 {
            let v = h.element(record, Player::POINT, i) - h.f32_at(reference.wrapping_add(4 * i));
            h.put_f32(out.wrapping_add(4 * i), v);
        }
        h.call("aim source normalise 30bf0", GuestCall::new(super::eye::callee::NORMALIZE).eax(out)).await;
    }
    h.call("aim source player aim 1fe120", GuestCall::new(PLAYER_AIM).eax(player).ecx(Frame::AIM.at(s))).await;
    let p = [h.f32_at(out), h.f32_at(out.wrapping_add(4)), h.f32_at(out.wrapping_add(8))];
    let ax = h.field(s, Frame::AIM);
    let dot = p[2] * ax[2] + p[1] * ax[1] + p[0] * ax[0];
    let threshold = h.f32_at(THRESHOLD);
    // `comiss`, `jbe`: an unordered dot, or one at least the threshold, skips the turn.
    if threshold > dot {
        turn(h, s, out, p, ax).await;
    }
}

/// `30bf0` on the vector at `v`: the length it answers in `xmm0`.
async fn normalise<H: Callout>(h: &mut H, v: u32) -> f32 {
    let r = h.call("aim source normalise 30bf0", GuestCall::new(super::eye::callee::NORMALIZE).eax(v)).await;
    f32::from_bits(r.xmm0 as u32)
}

/// The turn: the cross product of the direction and the aim vector (when it
/// has length), the aim vector into `out` and a rotation about the cross.
async fn turn<H: Callout>(h: &mut H, s: u32, out: u32, p: [f32; 3], a: [f32; 3]) {
    h.set_field(s, Frame::CROSS, [p[2] * a[1] - p[1] * a[2], p[0] * a[2] - p[2] * a[0], p[1] * a[0] - p[0] * a[1]]);
    let mut usable = true;
    let zero = h.f32_at(IMAGE_ZERO);
    // `ucomiss`, `jp`: only an ordered zero length takes the perpendicular.
    let length = normalise(h, Frame::CROSS.at(s)).await;
    if length == zero {
        h.call("aim source perpendicular 11d000", GuestCall::new(PERPENDICULAR).eax(Frame::CROSS.at(s)).ecx(Frame::AIM.at(s))).await;
        let length = normalise(h, Frame::CROSS.at(s)).await;
        if length == zero {
            usable = false;
        }
    }
    // The aim vector replaces the direction whether or not the cross was usable.
    for i in 0..3 {
        let v = h.element(s, words(Frame::AIM), i);
        h.write_u32(out.wrapping_add(4 * i), v);
    }
    if !usable {
        return;
    }
    let n = h.field(s, Frame::CROSS);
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
