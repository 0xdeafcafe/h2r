//! The biped post-physics update's step systems (docs/engine/
//! sim-world-design.md, slice K3): the forced-crouch test `e0dc0`, the
//! ground surface test `ddf60`, the landing update `e4330`, the crouch step
//! `dd7d0`, the crouch height `dd8e0`, the jump update `e4680` and the
//! contact update `e2fa0`. Each reads and writes the biped's record;
//! `dd990` (the post update, in [`update`]) calls these systems. The ground
//! probe `e30c0` is in [`probe`] and the physics input `dd0d0` in [`input`].
//! The jetpack cheat's tail of the jump update is in [`jetpack`].

pub mod input;
pub mod jetpack;
pub mod probe;
pub mod update;

use super::{BipedHost, NONE, core, part, set_part, unit};
use crate::biped_leaves::{Airborne, airborne, seconds_to_ticks};
use crate::damage::guest::GuestMem;
use crate::fields::{Fields, kind_part};
use crate::kinds::biped::tail;
use crate::unit_update::fistp;
use crate::{BipedPart, ObjectCore, UnitPart};
use guest_layout::{actor::Actor, points};
use sim_tags::generated::layout::{Bipd, SbspCollisionBsp, SbspCollisionBspSurfaces as Surface};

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

/// Body `+348` read as the word retail reads: the flags byte, then the
/// marks byte.
fn flag_word(host: &impl BipedHost, object: u32) -> u16 {
    u16::from(part(host, object, BipedPart::FLAGS)) | (u16::from(part(host, object, BipedPart::MARKS)) << 8)
}

/// `e4050`: the biped is airborne for the landing.
pub fn landing_test(host: &impl BipedHost, object: u32) -> bool {
    host.rec(object).biped_landing(|| ticks_of(host, LANDING_SECONDS))
}

/// `e4050` inside a movement kernel. Its body is live in guest memory
/// until the kernel returns to the object table.
pub(super) fn landing_at(h: &impl GuestMem, body: u32) -> bool {
    let biped = Airborne {
        physics_flags: h.field(body, ObjectCore::PHYSICS_FLAGS_2),
        flags_348: h.field(kind_part(body), BipedPart::FLAGS),
        counter: h.field(kind_part(body), BipedPart::AIRBORNE_TICKS),
        state: h.field(kind_part(body), BipedPart::STATE),
        parent: h.field(body, ObjectCore::PARENT).0,
    };
    airborne(&biped, || {
        let clock = h.read_u32(points::GAME_TIME.base);
        seconds_to_ticks(h.read_u16(clock.wrapping_add(2)) as i16, h.f32_at(LANDING_SECONDS))
    })
}

/// `e57e0`: a jump counts as airborne immediately, including on the launch tick.
pub(super) async fn mark_airborne(host: &mut impl BipedHost, object: u32) {
    let flags = part(host, object, BipedPart::FLAGS) | 1;
    set_part(host, object, BipedPart::FLAGS, flags);
    let counter = ticks_of(host, LANDING_SECONDS);
    set_part(host, object, BipedPart::AIRBORNE_TICKS, counter as i8);
    host.settle(object).await;
}

/// `e0dc0 (object: eax) -> al`: state 6, `crouch_forced` (body `+3f8`)
/// non-zero and `+348` bit 13 is set.
pub fn crouch_forced(host: &impl BipedHost, object: u32) -> bool {
    crouch_mask(
        part(host, object, BipedPart::STATE),
        || core(host, object, tail::CROUCH_FORCED),
        || flag_word(host, object),
    )
    .is_some()
}

/// On success the crouch walk consumes the full shifted word in ECX.
fn crouch_mask(state: u8, forced: impl FnOnce() -> u8, flags: impl FnOnce() -> u16) -> Option<u32> {
    if state != 6 || forced() == 0 {
        return None;
    }
    let bits = u32::from(flags() >> 13);
    (bits & 1 != 0).then_some(bits)
}

pub(super) fn crouch_at(h: &impl GuestMem, body: u32) -> Option<u32> {
    crouch_mask(
        h.field(kind_part(body), BipedPart::STATE),
        || h.field(body, tail::CROUCH_FORCED),
        || u16::from(h.field(kind_part(body), BipedPart::FLAGS)) | u16::from(h.field(kind_part(body), BipedPart::MARKS)) << 8,
    )
}

/// `ddf60 (object: eax) -> al`: with no contact structure (`ground_structure`
/// none), a surface and no ground object, bit 0 of the surface's flags
/// (`[[4e0340] + 2c] + 8 × surface + 4`).
pub fn ground_flag(host: &impl BipedHost, object: u32) -> bool {
    if part(host, object, BipedPart::GROUND_STRUCTURE) != NONE {
        return false;
    }
    let surface = part(host, object, BipedPart::GROUND_SURFACE);
    if surface == NONE || part(host, object, BipedPart::GROUND_OBJECT) != NONE {
        return false;
    }
    surface_flag(host, host.read32(SURFACES), surface)
}

/// Bit zero marks a two-sided collision surface.
fn surface_flag(host: &impl BipedHost, bsp: u32, surface: u32) -> bool {
    let table = host.read32(SbspCollisionBsp::at(bsp).addr_of(SbspCollisionBsp::SURFACES));
    let row = Surface::at(table.wrapping_add(surface.wrapping_mul(Surface::SIZE)));
    host.read8(row.addr_of(Surface::FLAGS)) & 1 != 0
}

/// `e4330 (object: eax)`, with a speed in `xmm2`. From the definition's
/// three speeds `a` `+204`, `b` `+208`, `c` `+20c` and two times `+1fc`,
/// `+200`: with `+348` bit 6 set (cleared here), kind 1 and the fraction
/// `c / (c − b)` of `+200`; else nothing below `a`, kind 0 and
/// `(speed − a) / (b − a)` of `+1fc` below `b`, otherwise kind 1 and
/// `speed / (c − b)` of `+200`. The fraction is clamped to `[0, [45dbc0]]`,
/// the time is in ticks (`fistp`). A positive tick count stores the kind
/// in `landing_kind`, 0 in `landing_phase` and the count (at most `7f`) in
/// `landing_ticks`.
pub fn landing_update(host: &mut impl BipedHost, object: u32, speed: f32) {
    let d = super::object_definition::<Bipd>(host, object);
    let a = f(host, d.addr_of(Bipd::MINIMUM_SOFT_LANDING_VELOCITY));
    let bb = f(host, d.addr_of(Bipd::MINIMUM_HARD_LANDING_VELOCITY));
    let c = f(host, d.addr_of(Bipd::MAXIMUM_HARD_LANDING_VELOCITY));
    // The numerator, the denominator, the time, the kind.
    let (numerator, denominator, seconds, kind);
    if (part(host, object, BipedPart::FLAGS) >> 6) & 1 != 0 {
        numerator = c;
        denominator = c - bb;
        seconds = f(host, d.addr_of(Bipd::MAXIMUM_HARD_LANDING_TIME));
        kind = 1u16;
        let v = part(host, object, BipedPart::FLAGS) & 0xbf;
        set_part(host, object, BipedPart::FLAGS, v);
    } else if a > speed {
        return;
    } else if below_or_equal(bb, speed) {
        numerator = speed;
        denominator = c - bb;
        seconds = f(host, d.addr_of(Bipd::MAXIMUM_HARD_LANDING_TIME));
        kind = 1;
    } else {
        numerator = speed - a;
        denominator = bb - a;
        seconds = f(host, d.addr_of(Bipd::MAXIMUM_SOFT_LANDING_TIME));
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
        set_part(host, object, BipedPart::LANDING_KIND, kind);
        set_part(host, object, BipedPart::LANDING_PHASE, 0);
        set_part(host, object, BipedPart::LANDING_TICKS, ticks.min(0x7f) as u8);
    }
}

/// `dd7d0 (object: eax) -> xmm0`. The definition's rate `+250`, which an
/// actor (the unit's `actor`, its record `+858` set) may scale through
/// `25aad0`, times the tick length is the step: toward 1 (at most
/// `[45dbc0]` less the unit's `crouch`) when the unit flags' bit 23 is set,
/// else toward 0 (at least `-crouch`); in state 6 with the forced crouch and
/// `+348` bit 13, at most `[45dbc0] - crouch` below one.
pub async fn crouch_step<H: BipedHost>(host: &mut H, object: u32) -> f32 {
    let d = super::object_definition::<Bipd>(host, object);
    let mut rate = host.read32(d.addr_of(Bipd::CROUCH_TRANSITION_VELOCITY));
    let actor = unit(host, object, UnitPart::ACTOR).raw();
    if actor != NONE {
        let data = host.read32(host.read32(points::ACTORS.base).wrapping_add(guest_layout::datum::layout::DATA));
        let record = data.wrapping_add((actor & 0xffff).wrapping_mul(Actor::SIZE));
        if host.read32(record.wrapping_add(Actor::COMMAND_SCRIPT)) != NONE {
            rate = host.crouch_rate(actor, data, rate).await;
        }
    }
    let fraction = unit(host, object, UnitPart::CROUCH);
    let one = f(host, K_45DBC0);
    let mut step = tick_seconds(host) * f32::from_bits(rate);
    if (unit(host, object, UnitPart::FLAGS) >> 23) & 1 != 0 {
        let room = one - fraction;
        if step > room {
            step = room;
        }
    } else {
        let low = if step > fraction { fraction } else { step };
        step = 0.0 - low;
    }
    if crouch_forced(host, object) {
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
    let d = super::object_definition::<Bipd>(host, object);
    let step = crouch_step(host, object).await;
    if (host.read32(d.addr_of(Bipd::PHYSICS_FLAGS)) >> 1) & 1 != 0 {
        return None;
    }
    if !(landing_test(host, object) || crouch_forced(host, object)) {
        return None;
    }
    // `ucomiss` then `jp`: equal only when ordered and exactly equal.
    if step == f(host, K_45DBD8) {
        return None;
    }
    let height = f(host, d.addr_of(Bipd::HEIGHT_STANDING)) - f(host, d.addr_of(Bipd::HEIGHT_CROUCHING));
    Some(height * f32::from(rate(host)) * step)
}

/// `e4680 (object: edi) -> al`. `jump_ticks` counts up to `7f`. With the
/// control flags' bit 1: the ticks of `[44ae90]` seconds; with no target
/// (the controlling player) or `jump_gate` at least that, `jump_ticks` past
/// `[45dd74]` seconds, not landing (`e4050`) and `landing_kind` not 1,
/// `e4770`; when it answers, `jump_gate` = the ticks and the answer is true.
/// `jump_gate` counts up to `7f` (without bit 1 it is cleared instead).
/// With the jetpack cheat on ([`BipedHost::jetpack`]), [`jetpack::fly`]
/// runs after all of that on either path, and the answer is the jump's.
pub async fn jump_update<H: BipedHost>(host: &mut H, object: u32) -> bool {
    let did = jump_and_gate(host, object).await;
    if host.jetpack() {
        jetpack::fly(host, object).await;
    }
    did
}

/// [`jump_update`]'s retail body.
async fn jump_and_gate<H: BipedHost>(host: &mut H, object: u32) -> bool {
    let counter = part(host, object, BipedPart::JUMP_TICKS);
    if (counter as i8) < 0x7f {
        set_part(host, object, BipedPart::JUMP_TICKS, counter.wrapping_add(1));
    }
    if (unit(host, object, UnitPart::CONTROL_FLAGS) >> 1) & 1 == 0 {
        set_part(host, object, BipedPart::JUMP_GATE, 0);
        return false;
    }
    let ticks = ticks_of(host, K_44AE90);
    let mut did = false;
    let mut try_jump = true;
    if unit(host, object, UnitPart::PLAYER).raw() != NONE
        && !(i32::from(part(host, object, BipedPart::JUMP_GATE) as i8) < ticks)
    {
        try_jump = false;
    }
    if try_jump {
        let held = f32::from(part(host, object, BipedPart::JUMP_TICKS) as i8) * tick_seconds(host);
        if !below_or_equal(held, f(host, K_45DD74))
            && !landing_test(host, object)
            && part(host, object, BipedPart::LANDING_KIND) != 1
        {
            let body = host.body_addr(object);
            if host.jump(object, body).await {
                set_part(host, object, BipedPart::JUMP_GATE, ticks as u8);
                did = true;
            }
        }
    }
    let n = part(host, object, BipedPart::JUMP_GATE);
    if (n as i8) < 0x7f {
        set_part(host, object, BipedPart::JUMP_GATE, n.wrapping_add(1));
    }
    did
}

/// `e2fa0 (object: eax, contact: ebx, unused: stack 0)`. The counter
/// `contact_counter`: while negative it counts up, or with a contact is set
/// to minus the ticks of `[45dbbc]` seconds. Otherwise, with a contact that
/// `badc0` accepts: `1c9c00`; and when the biped has a target or `1fb6f0`
/// answers, a new contact is stored in `contact_last` with the counter
/// cleared, and the same contact counts the counter up until it passes
/// `[45dc68]` seconds, when it is set to minus the ticks again.
pub async fn contact_update<H: BipedHost>(host: &mut H, object: u32, contact: u32) {
    let counter = part(host, object, BipedPart::CONTACT_COUNTER);
    let minus_ticks = |host: &H| 0u8.wrapping_sub(ticks_of(host, K_45DBBC) as u8);
    if (counter as i8) < 0 {
        let v = if contact == NONE { counter.wrapping_add(1) } else { minus_ticks(host) };
        set_part(host, object, BipedPart::CONTACT_COUNTER, v);
        return;
    }
    if contact == NONE || host.contact_accepts(contact).await == 0 {
        return;
    }
    host.contact_notice(object, contact).await;
    if unit(host, object, UnitPart::PLAYER).raw() == NONE && !host.contact_target(object).await {
        return;
    }
    if part(host, object, BipedPart::CONTACT_LAST) != contact {
        set_part(host, object, BipedPart::CONTACT_LAST, contact);
        set_part(host, object, BipedPart::CONTACT_COUNTER, 0);
        return;
    }
    let n = part(host, object, BipedPart::CONTACT_COUNTER).wrapping_add(1);
    set_part(host, object, BipedPart::CONTACT_COUNTER, n);
    if !below_or_equal(f32::from(n as i8) * tick_seconds(host), f(host, K_45DC68)) {
        let v = minus_ticks(host);
        host.contact_bumped(object, contact, v).await;
        set_part(host, object, BipedPart::CONTACT_COUNTER, v);
    }
}

#[cfg(test)]
mod tests {
    use super::super::fake::{Fake, block_on};
    use super::*;
    use crate::biped::{set_core, set_unit};

    /// Ticks per second 2, a tick of a half second, one second of landing.
    fn timed() -> Fake {
        let mut f = Fake::default();
        f.put(points::GAME_TIME.base, 0x8000);
        f.write16(0x8002, 2);
        f.put(0x8004, 0.5f32.to_bits());
        f.put(LANDING_SECONDS, 1.0f32.to_bits());
        f.put(K_45DBBC, 3.0f32.to_bits());
        f.put(K_45DC68, 2.0f32.to_bits());
        f
    }

    #[test]
    fn the_landing_test_reads_the_record_and_the_image_seconds() {
        let mut f = timed();
        let o = f.biped();
        set_part(&mut f, o, BipedPart::FLAGS, 1);
        set_part(&mut f, o, BipedPart::STATE, 1);
        set_part(&mut f, o, BipedPart::AIRBORNE_TICKS, 2);
        set_core(&mut f, o, ObjectCore::PARENT, guest_layout::Datum::NONE);
        assert!(landing_test(&f, o), "two ticks of airtime reach the one second's two");
        set_part(&mut f, o, BipedPart::AIRBORNE_TICKS, 1);
        assert!(!landing_test(&f, o));
    }

    #[test]
    fn a_jump_marks_the_biped_airborne_for_the_landing_delay() {
        let mut f = timed();
        let o = f.biped();
        block_on(mark_airborne(&mut f, o));
        assert_eq!(part(&f, o, BipedPart::FLAGS) & 1, 1);
        assert_eq!(part(&f, o, BipedPart::AIRBORNE_TICKS), 2);
        assert_eq!(f.log, [format!("settle({o:#x})")]);
    }

    #[test]
    fn the_crouch_is_forced_in_state_6_by_the_byte_and_bit_13() {
        let mut f = timed();
        let o = f.biped();
        set_part(&mut f, o, BipedPart::STATE, 6);
        set_core(&mut f, o, tail::CROUCH_FORCED, 1);
        assert!(!crouch_forced(&f, o));
        set_part(&mut f, o, BipedPart::MARKS, 1 << 5);
        assert!(crouch_forced(&f, o), "bit 13 of the word is bit 5 of the marks byte");
        set_part(&mut f, o, BipedPart::STATE, 5);
        assert!(!crouch_forced(&f, o));
    }

    #[test]
    fn the_ground_flag_reads_the_surface_table_when_only_a_surface_is_held() {
        let mut f = timed();
        let o = f.biped();
        for (field, v) in [
            (BipedPart::GROUND_STRUCTURE, NONE),
            (BipedPart::GROUND_OBJECT, NONE),
            (BipedPart::GROUND_SURFACE, 3),
        ] {
            set_part(&mut f, o, field, v);
        }
        f.put(SURFACES, 0x9000);
        f.put(0x9000 + 0x2c, 0xa000);
        f.write8(0xa000 + 3 * 8 + 4, 1);
        assert!(ground_flag(&f, o));
        set_part(&mut f, o, BipedPart::GROUND_OBJECT, 7);
        assert!(!ground_flag(&f, o), "a ground object stops it");
    }

    #[test]
    fn the_contact_counter_counts_a_contact_and_resets_to_minus_the_ticks() {
        let mut f = timed();
        let o = f.biped();
        set_unit(&mut f, o, UnitPart::PLAYER, guest_layout::Datum(1));
        // A contact the fake accepts is not scripted: `badc0` answers 0, so
        // nothing is stored.
        block_on(contact_update(&mut f, o, 9));
        assert_eq!(part(&f, o, BipedPart::CONTACT_LAST), 0);
        // A negative counter counts up with no contact, and is reset to
        // minus the ticks (six) with one.
        set_part(&mut f, o, BipedPart::CONTACT_COUNTER, 0xfd);
        block_on(contact_update(&mut f, o, NONE));
        assert_eq!(part(&f, o, BipedPart::CONTACT_COUNTER), 0xfe);
        block_on(contact_update(&mut f, o, 5));
        assert_eq!(part(&f, o, BipedPart::CONTACT_COUNTER), 0xfa, "minus six");
    }

    #[test]
    fn the_host_hears_of_the_bump_with_the_counter_it_resets_to() {
        let mut f = timed();
        let o = f.biped();
        set_unit(&mut f, o, UnitPart::PLAYER, guest_layout::Datum(1));
        f.accepts = 1;
        // A new contact is stored with the counter cleared.
        block_on(contact_update(&mut f, o, 5));
        assert_eq!(part(&f, o, BipedPart::CONTACT_LAST), 5);
        // Four more ticks reach two seconds, `[45dc68]`, which is not past it.
        for _ in 0..4 {
            block_on(contact_update(&mut f, o, 5));
        }
        assert_eq!(part(&f, o, BipedPart::CONTACT_COUNTER), 4);
        assert!(f.bumped.is_empty());
        // The fifth passes it: the host is told, then the counter goes to minus six.
        block_on(contact_update(&mut f, o, 5));
        assert_eq!(f.bumped, [(o, 5, 0xfa)]);
        assert_eq!(part(&f, o, BipedPart::CONTACT_COUNTER), 0xfa);
    }

    #[test]
    fn the_landing_update_stores_a_kind_and_the_ticks() {
        let mut f = timed();
        let o = f.biped();
        f.put(points::TAG_ENTRIES.base, 0x6000);
        f.put(0x6000 + 8, 0x7000);
        set_core(&mut f, o, ObjectCore::DEFINITION, guest_layout::Datum(0));
        f.put(0x7000 + 0x204, 1.0f32.to_bits());
        f.put(0x7000 + 0x208, 3.0f32.to_bits());
        f.put(0x7000 + 0x20c, 5.0f32.to_bits());
        f.put(0x7000 + 0x1fc, 4.0f32.to_bits());
        f.put(0x7000 + 0x200, 8.0f32.to_bits());
        f.put(K_45DBC0, 1.0f32.to_bits());
        // Below the first speed: nothing.
        landing_update(&mut f, o, 0.5);
        assert_eq!(part(&f, o, BipedPart::LANDING_TICKS), 0);
        // Between a and b: kind 0, (2 - 1) / (3 - 1) of 4 s at 2 ticks/s.
        landing_update(&mut f, o, 2.0);
        assert_eq!((part(&f, o, BipedPart::LANDING_KIND), part(&f, o, BipedPart::LANDING_TICKS)), (0, 4));
        // Past b: kind 1, 4 / (5 - 3) clamped to 1 of 8 s.
        landing_update(&mut f, o, 4.0);
        assert_eq!((part(&f, o, BipedPart::LANDING_KIND), part(&f, o, BipedPart::LANDING_TICKS)), (1, 16));
    }
}
