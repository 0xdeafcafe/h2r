//! The biped update's state systems (docs/engine/sim-world-design.md, slice
//! K3), each over a biped's body read in place: the timer update `e2d80`,
//! the action request `e68c0`, the fall update `e45e0` and the animation
//! state update `e4c50`.

use super::{BipedHost, NONE};
use guest_layout::points;

/// `.rdata` constants: f32 at `45dc68` (a time in seconds), `45dbc0`,
/// `45dc6c`, `44ac38`.
pub const K_45DC68: u32 = 0x0045_dc68;
pub const K_45DBC0: u32 = 0x0045_dbc0;
pub const K_45DC6C: u32 = 0x0045_dc6c;
pub const K_44AC38: u32 = 0x0044_ac38;
/// The `imm32`s of the four `push imm32` at `e2e02`..`e2e11` (string IDs),
/// in push order.
pub const TIMER_PUSHES: [u32; 4] = [0x000e_2e03, 0x000e_2e08, 0x000e_2e0d, 0x000e_2e12];
/// The `imm32`s of `cmp ecx, imm32` at `e4c98` and `e4ca0` (string IDs).
pub const STATE_NAME_A: u32 = 0x000e_4c9a;
pub const STATE_NAME_B: u32 = 0x000e_4ca2;
/// The `imm32` of `push imm32` at `e465d` (a float).
pub const FALL_PUSH: u32 = 0x000e_465e;

fn f(host: &impl BipedHost, addr: u32) -> f32 {
    f32::from_bits(host.read32(addr))
}

/// `host`'s game time record (`[GAME_TIME]`): `+4` the length of a tick in
/// seconds.
fn tick_seconds(host: &impl BipedHost) -> f32 {
    f32::from_bits(host.read32(host.read32(points::GAME_TIME.base).wrapping_add(4)))
}

/// `comiss a, b; jbe` is taken: `a` is below or equal to `b`, or either is
/// not a number.
fn below_or_equal(a: f32, b: f32) -> bool {
    !(a > b)
}

/// `e68c0 (action: ecx, object: stack 0)`; `ret 4`: an eight-word request,
/// its first word the action, handed to `e6900`.
pub async fn action<H: BipedHost>(host: &mut H, object: u32, action: u32) {
    host.request_action(object, [action, 0, 0, 0, 0, 0, 0, 0]).await;
}

/// `e2d80 (object: stack 0) -> al`; `ret 4`. With the counter at body
/// `+39d` exactly 1, state `+3dc` 3, definition `+1f0` bit 10 and body
/// `+10a` bit 2 clear: `e5930`, then `10f430` (`eax` 2, the object and six
/// words, four of them string IDs read from the image); then, with a node
/// word at `+112`, `bfa40` when body `+4` bit 29 is set and that bit
/// cleared. State 2 calls `1faf30` on body `+3ec`. Last, a non-zero
/// counter is decremented and the answer is true.
pub async fn timer_update<H: BipedHost>(host: &mut H, object: u32) -> bool {
    let body = host.body(object);
    let counter = host.read8(body.wrapping_add(0x39d));
    let ready = counter != 0 && host.read8(body.wrapping_add(0x3dc)) == 3 && {
        let definition = host.tag_data(host.read32(body));
        (host.read32(definition.wrapping_add(0x1f0)) >> 10) & 1 != 0
            && (host.read8(body.wrapping_add(0x10a)) >> 2) & 1 == 0
            && counter == 1
    };
    if ready {
        host.timer_begin(object).await;
        let names = TIMER_PUSHES.map(|a| host.read32(a));
        host.timer_notice(object, names).await;
        if object != NONE {
            // The body again: the callees may move the array.
            let b = host.body(object);
            if host.read16(b.wrapping_add(0x112)) != 0xffff {
                if (host.read32(b.wrapping_add(4)) >> 29) & 1 != 0 {
                    host.timer_unwake(object).await;
                }
                let v = host.read32(b.wrapping_add(4)) & 0xdfff_ffff;
                host.write32(b.wrapping_add(4), v);
            }
        }
        if host.read8(body.wrapping_add(0x3dc)) == 2 {
            host.timer_state_two(body.wrapping_add(0x3ec)).await;
        }
    }
    let counter = host.read8(body.wrapping_add(0x39d));
    if counter != 0 {
        host.write8(body.wrapping_add(0x39d), counter.wrapping_sub(1));
        return true;
    }
    false
}

/// `e45e0 (object: esi)`; `ret`. When the counter at body `+39a` times the
/// tick length exceeds `[45dc68]`: the root velocity (`ba1d0`) and, when its
/// squared length exceeds `[45dbc0]`, `e4d90` (kind 2, a float read from the
/// image).
pub async fn fall_update<H: BipedHost>(host: &mut H, object: u32) {
    let body = host.body(object);
    let counter = f32::from(host.read8(body.wrapping_add(0x39a)) as i8);
    if below_or_equal(counter * tick_seconds(host), f(host, K_45DC68)) {
        return;
    }
    let [x, y, z] = host.root_velocity(object).await.map(f32::from_bits);
    let length = (z * z + y * y) + x * x;
    if below_or_equal(length, f(host, K_45DBC0)) {
        return;
    }
    let weight = host.read32(FALL_PUSH);
    host.fall_impact(object, 2, weight).await;
}

/// `e4c50 (object: edi)`; `ret`. By the animation kind at body `+34a`: 0
/// counts `+39b` up while positive and, past `[45dc68]` seconds, clears it
/// and reports; 1 sets it to 1; any other clears it. Then, when the
/// animation block's name (body `+ [+12a] + 7c`) is one of two string IDs
/// read from the image and the block is unset or its scaled `+1c` is zero
/// (a report skips both tests),
/// the weight `[45dbc0]` (or, when reporting, `+39f` scaled by `[44ac38]`
/// and clamped to 0..1) goes to `e4d90` (kind 3) and `+39f` is cleared.
pub async fn animation_state<H: BipedHost>(host: &mut H, object: u32) {
    let body = host.body(object);
    let mut report = false;
    let kind = host.read8(body.wrapping_add(0x34a)) as i8;
    match kind {
        0 => {
            let n = host.read8(body.wrapping_add(0x39b));
            if (n as i8) > 0 {
                let n = n.wrapping_add(1);
                host.write8(body.wrapping_add(0x39b), n);
                if !below_or_equal(f32::from(n as i8) * tick_seconds(host), f(host, K_45DC68)) {
                    host.write8(body.wrapping_add(0x39b), 0);
                    report = true;
                }
            }
        }
        1 => host.write8(body.wrapping_add(0x39b), 1),
        _ => host.write8(body.wrapping_add(0x39b), 0),
    }
    // A report jumps from `e4d56` straight to `e4cd2`, past the name and
    // block tests.
    if !report {
        let block = body.wrapping_add(host.read16(body.wrapping_add(0x12a)) as i16 as i32 as u32);
        let name = host.read32(block.wrapping_add(0x7c));
        if name != host.read32(STATE_NAME_A) && name != host.read32(STATE_NAME_B) {
            return;
        }
        let proceed = host.read32(block) == NONE
            || host.read16(block.wrapping_add(6)) == 0xffff
            // `ucomiss` of the scaled `+1c` with zero: only an exact zero.
            || f(host, block.wrapping_add(0x1c)) * f(host, K_45DC6C) == 0.0;
        if !proceed {
            return;
        }
    }
    let one = host.read32(K_45DBC0);
    let weight = if report {
        let x = f32::from(host.read8(body.wrapping_add(0x39f)) as i8) * f(host, K_44AC38);
        if below_or_equal(0.0, x) {
            // Not below zero (or not a number): above one clamps to one.
            if below_or_equal(x, f32::from_bits(one)) { x.to_bits() } else { one }
        } else {
            0.0f32.to_bits()
        }
    } else {
        one
    };
    host.fall_impact(object, 3, weight).await;
    host.write8(body.wrapping_add(0x39f), 0);
}
