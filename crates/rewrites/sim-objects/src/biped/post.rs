//! The biped post-physics update's step systems (docs/engine/
//! sim-world-design.md, slice K3): the forced-crouch test `e0dc0`, the
//! ground surface test `ddf60`, the landing update `e4330`, the crouch step
//! `dd7d0`, the crouch height `dd8e0`, the jump update `e4680` and the
//! contact update `e2fa0`. Each reads and writes the biped's body in place;
//! `dd990` (the post update, in [`update`]) is their only caller; the ground
//! probe `e30c0` is in [`probe`] and the physics input `dd0d0` in [`input`].

pub mod input;
pub mod probe;
pub mod update;

use super::{BipedHost, NONE};
use crate::biped_leaves::{self, Airborne};
use crate::unit_update::fistp;
use guest_layout::points;

/// `.rdata` constants: f32 at `45dbc0` (the crouch fraction's upper clamp,
/// one), `45dbd8` (the crouch height's test), `44ae90` and `45dbbc` (times
/// in seconds), `45dd74` (a grounded time), `45dc68` (the contact's time)
/// and `45df20` (the landing test's time).
pub const K_45DBC0: u32 = 0x0045_dbc0;
pub const K_45DBD8: u32 = 0x0045_dbd8;
pub const K_44AE90: u32 = 0x0044_ae90;
pub const K_45DD74: u32 = 0x0045_dd74;
pub const K_45DBBC: u32 = 0x0045_dbbc;
pub const K_45DC68: u32 = 0x0045_dc68;
const LANDING_SECONDS: u32 = 0x0045_df20;
/// Holds the structure surface flags `ddf60` reads (`+2c`, 8 bytes each).
pub const SURFACES: u32 = 0x004e_0340;

fn f(host: &impl BipedHost, addr: u32) -> f32 {
    f32::from_bits(host.read32(addr))
}

/// `comiss a, b; jbe` is taken: `a` is below or equal to `b`, or either is
/// not a number.
fn below_or_equal(a: f32, b: f32) -> bool {
    !(a > b)
}

/// `[GAME_TIME]`, the game time record.
fn time(host: &impl BipedHost) -> u32 {
    host.read32(points::GAME_TIME.base)
}

/// The ticks per second (`[time + 2]`, signed) as the float retail converts.
fn rate(host: &impl BipedHost) -> i16 {
    host.read16(time(host).wrapping_add(2)) as i16
}

/// The tick length (`[time + 4]`).
fn tick_seconds(host: &impl BipedHost) -> f32 {
    f(host, time(host).wrapping_add(4))
}

/// The ticks of the seconds at `seconds` (`fistp` of the rate times it).
fn ticks_of(host: &impl BipedHost, seconds: u32) -> i32 {
    fistp(f32::from(rate(host)) * f(host, seconds))
}

/// `e4050`: the biped is airborne for the landing.
pub fn landing_test(host: &impl BipedHost, object: u32) -> bool {
    let b = host.body(object);
    let a = Airborne {
        physics_flags: host.read8(b.wrapping_add(0xc1)),
        flags_348: host.read8(b.wrapping_add(0x348)),
        counter: host.read8(b.wrapping_add(0x399)) as i8,
        state: host.read8(b.wrapping_add(0x3dc)),
        parent: host.read32(b.wrapping_add(0x14)),
    };
    biped_leaves::airborne(&a, || ticks_of(host, LANDING_SECONDS))
}

/// `e57e0`: a jump counts as airborne immediately, including on the launch tick.
pub(super) async fn mark_airborne(host: &mut impl BipedHost, object: u32) {
    let body = host.body(object);
    let flags = host.read8(body.wrapping_add(0x348)) | 1;
    host.write8(body.wrapping_add(0x348), flags);
    let counter = ticks_of(host, LANDING_SECONDS);
    host.write8(body.wrapping_add(0x399), counter as u8);
    host.settle(object).await;
}

/// `e0dc0 (object: eax) -> al`: body `+3dc` is state 6, `+3f8` is non-zero
/// and `+348` bit 13 is set.
pub fn crouch_forced(host: &impl BipedHost, object: u32) -> bool {
    let b = host.body(object);
    host.read8(b.wrapping_add(0x3dc)) == 6
        && host.read8(b.wrapping_add(0x3f8)) != 0
        && (host.read16(b.wrapping_add(0x348)) >> 13) & 1 != 0
}

/// `ddf60 (object: eax) -> al`: with no contact object (body `+35c` none), a
/// surface (`+354`) and no second object (`+360` none), bit 0 of the
/// surface's flags (`[[4e0340] + 2c] + 8 × surface + 4`).
pub fn ground_flag(host: &impl BipedHost, object: u32) -> bool {
    let b = host.body(object);
    if host.read32(b.wrapping_add(0x35c)) != NONE {
        return false;
    }
    let surface = host.read32(b.wrapping_add(0x354));
    if surface == NONE || host.read32(b.wrapping_add(0x360)) != NONE {
        return false;
    }
    let table = host.read32(host.read32(SURFACES).wrapping_add(0x2c));
    host.read8(table.wrapping_add(surface.wrapping_mul(8)).wrapping_add(4)) & 1 != 0
}

/// `e4330 (object: eax)`, with a speed in `xmm2`. From the definition's
/// three speeds `a` `+204`, `b` `+208`, `c` `+20c` and two times `+1fc`,
/// `+200`: with `+348` bit 6 set (cleared here), kind 1 and the fraction
/// `c / (c − b)` of `+200`; else nothing below `a`, kind 0 and
/// `(speed − a) / (b − a)` of `+1fc` below `b`, otherwise kind 1 and
/// `speed / (c − b)` of `+200`. The fraction is clamped to `[0, [45dbc0]]`,
/// the time is in ticks (`fistp`). A positive tick count stores the kind at
/// body `+34c`, 0 at `+34e` and the count (at most `7f`) at `+34f`.
pub fn landing_update(host: &mut impl BipedHost, object: u32, speed: f32) {
    let b = host.body(object);
    let d = host.tag_data(host.read32(b));
    let (a, bb, c) = (f(host, d.wrapping_add(0x204)), f(host, d.wrapping_add(0x208)), f(host, d.wrapping_add(0x20c)));
    // The numerator, the denominator, the time, the kind.
    let (numerator, denominator, seconds, kind);
    if (host.read8(b.wrapping_add(0x348)) >> 6) & 1 != 0 {
        numerator = c;
        denominator = c - bb;
        seconds = f(host, d.wrapping_add(0x200));
        kind = 1u16;
        let v = host.read8(b.wrapping_add(0x348)) & 0xbf;
        host.write8(b.wrapping_add(0x348), v);
    } else if a > speed {
        return;
    } else if below_or_equal(bb, speed) {
        numerator = speed;
        denominator = c - bb;
        seconds = f(host, d.wrapping_add(0x200));
        kind = 1;
    } else {
        numerator = speed - a;
        denominator = bb - a;
        seconds = f(host, d.wrapping_add(0x1fc));
        kind = 0;
    }
    if below_or_equal(denominator, 0.0) {
        return;
    }
    let mut fraction = numerator / denominator;
    if 0.0 > fraction {
        fraction = 0.0;
    } else if fraction > f(host, K_45DBC0) {
        fraction = f(host, K_45DBC0);
    }
    let ticks = fistp(seconds * fraction * f32::from(rate(host)));
    if ticks > 0 {
        host.write16(b.wrapping_add(0x34c), kind);
        host.write8(b.wrapping_add(0x34e), 0);
        host.write8(b.wrapping_add(0x34f), ticks.min(0x7f) as u8);
    }
}

/// `dd7d0 (object: eax) -> xmm0`. The definition's rate `+250`, which an
/// actor (body `+12c`, its record `+858` set) may scale through `25aad0`,
/// times the tick length is the step: toward 1 (at most `[45dbc0]` less
/// body `+2c4`) when body `+134` bit 23 is set, else toward 0 (at least
/// `-[+2c4]`); in state 6 with `+3f8` set and `+348` bit 13, at most
/// `[45dbc0] - [+2c4]` below one.
pub async fn crouch_step<H: BipedHost>(host: &mut H, object: u32) -> f32 {
    let b = host.body(object);
    let d = host.tag_data(host.read32(b));
    let mut rate = host.read32(d.wrapping_add(0x250));
    let actor = host.read32(b.wrapping_add(0x12c));
    if actor != NONE {
        let data = host.read32(host.read32(points::ACTORS.base).wrapping_add(guest_layout::datum::layout::DATA));
        let record = data.wrapping_add((actor & 0xffff).wrapping_mul(0x888));
        if host.read32(record.wrapping_add(0x858)) != NONE {
            rate = host.crouch_rate(actor, data, rate).await;
        }
    }
    let fraction = f(host, b.wrapping_add(0x2c4));
    let one = f(host, K_45DBC0);
    let mut step = tick_seconds(host) * f32::from_bits(rate);
    if (host.read32(b.wrapping_add(0x134)) >> 23) & 1 != 0 {
        let room = one - fraction;
        if step > room {
            step = room;
        }
    } else {
        let low = if step > fraction { fraction } else { step };
        step = 0.0 - low;
    }
    if host.read8(b.wrapping_add(0x3dc)) == 6
        && host.read8(b.wrapping_add(0x3f8)) != 0
        && (host.read16(b.wrapping_add(0x348)) >> 13) & 1 != 0
    {
        let room = one - fraction;
        step = if one > room { room } else { one };
    }
    step
}

/// `dd8e0 (object: edi, out: stack 0) -> al`. Unless definition `+264` bit
/// 1, when the biped is landing (`e4050`) or forced to crouch (`e0dc0`) and
/// the step is not `[45dbd8]`: the height (definition `+268` − `+26c`) ×
/// the tick rate × the step.
pub async fn crouch_height<H: BipedHost>(host: &mut H, object: u32) -> Option<f32> {
    let b = host.body(object);
    let d = host.tag_data(host.read32(b));
    let step = crouch_step(host, object).await;
    if (host.read32(d.wrapping_add(0x264)) >> 1) & 1 != 0 {
        return None;
    }
    if !(landing_test(host, object) || crouch_forced(host, object)) {
        return None;
    }
    // `ucomiss` then `jp`: equal only when ordered and exactly equal.
    if step == f(host, K_45DBD8) {
        return None;
    }
    let height = f(host, d.wrapping_add(0x268)) - f(host, d.wrapping_add(0x26c));
    Some(height * f32::from(rate(host)) * step)
}

/// `e4680 (object: edi) -> al`. The counter at body `+39c` counts up to
/// `7f`. With body `+148` bit 1: the ticks of `[44ae90]` seconds; with no
/// target (`+13c`) or the counter `+39e` at least that, the counter `+39c`
/// past `[45dd74]` seconds, not landing (`e4050`) and `+34c` not 1,
/// `e4770`; when it answers, `+39e` = the ticks and the answer is true.
/// `+39e` counts up to `7f` (without bit 1 it is cleared instead).
pub async fn jump_update<H: BipedHost>(host: &mut H, object: u32) -> bool {
    let b = host.body(object);
    let counter = host.read8(b.wrapping_add(0x39c));
    if (counter as i8) < 0x7f {
        host.write8(b.wrapping_add(0x39c), counter.wrapping_add(1));
    }
    if (host.read32(b.wrapping_add(0x148)) >> 1) & 1 == 0 {
        host.write8(b.wrapping_add(0x39e), 0);
        return false;
    }
    let ticks = ticks_of(host, K_44AE90);
    let mut did = false;
    let mut try_jump = true;
    if host.read32(b.wrapping_add(0x13c)) != NONE && !(i32::from(host.read8(b.wrapping_add(0x39e)) as i8) < ticks) {
        try_jump = false;
    }
    if try_jump {
        let held = f32::from(host.read8(b.wrapping_add(0x39c)) as i8) * tick_seconds(host);
        if !below_or_equal(held, f(host, K_45DD74))
            && !landing_test(host, object)
            && host.read16(b.wrapping_add(0x34c)) != 1
            && host.jump(object, b).await
        {
            host.write8(b.wrapping_add(0x39e), ticks as u8);
            did = true;
        }
    }
    let n = host.read8(b.wrapping_add(0x39e));
    if (n as i8) < 0x7f {
        host.write8(b.wrapping_add(0x39e), n.wrapping_add(1));
    }
    did
}

/// `e2fa0 (object: eax, contact: ebx, unused: stack 0)`. The counter at
/// body `+398`: while negative it counts up, or with a contact is set to
/// minus the ticks of `[45dbbc]` seconds. Otherwise, with a contact that
/// `badc0` accepts: `1c9c00`; and when the biped has a target (`+13c`) or
/// `1fb6f0` answers, a new contact is stored at `+394` with the counter
/// cleared, and the same contact counts the counter up until it passes
/// `[45dc68]` seconds, when it is set to minus the ticks again.
pub async fn contact_update<H: BipedHost>(host: &mut H, object: u32, contact: u32) {
    let b = host.body(object);
    let counter = host.read8(b.wrapping_add(0x398));
    let minus_ticks = |host: &H| 0u8.wrapping_sub(ticks_of(host, K_45DBBC) as u8);
    if (counter as i8) < 0 {
        let v = if contact == NONE { counter.wrapping_add(1) } else { minus_ticks(host) };
        host.write8(b.wrapping_add(0x398), v);
        return;
    }
    if contact == NONE || host.contact_accepts(contact).await == 0 {
        return;
    }
    host.contact_notice(contact).await;
    if host.read32(b.wrapping_add(0x13c)) == NONE && !host.contact_target(object).await {
        return;
    }
    if host.read32(b.wrapping_add(0x394)) != contact {
        host.write32(b.wrapping_add(0x394), contact);
        host.write8(b.wrapping_add(0x398), 0);
        return;
    }
    let n = host.read8(b.wrapping_add(0x398)).wrapping_add(1);
    host.write8(b.wrapping_add(0x398), n);
    if !below_or_equal(f32::from(n as i8) * tick_seconds(host), f(host, K_45DC68)) {
        let v = minus_ticks(host);
        host.write8(b.wrapping_add(0x398), v);
    }
}
