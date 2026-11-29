//! `c49b0 (unit) -> al`: the unit's control update, as the values retail
//! computes. Field names are ours and likely (L); the answer is whether
//! anything changed.

use guest_layout::Datum;

use super::{UnitHost, fistp, rec, rec_mut};
use crate::table::ObjectTable;
use crate::unit_part::UnitPart;
use crate::{ObjectCore, ObjectRecord};

/// Definition flags bit 11: the unit takes no timed or linked control.
const DEF_STOPS: u32 = 1 << 11;
/// Definition flags bit 28: the ramp runs.
const DEF_RAMP: u32 = 1 << 28;
/// Unit flags bit 21: the seat's facing is the unit's; bit 1: the unit's
/// facing is kept; bit 22: no linked control.
const SEAT_FACING: u32 = 1 << 21;
const KEEPS_FACING: u32 = 1 << 1;
const NO_LINKS: u32 = 1 << 22;
/// Control flags bit 16: the timed toggle; bit 11 (`0x800`): the ramp is
/// held up.
const TOGGLE: u32 = 1 << 16;
const RAMP_UP: u32 = 1 << 11;
/// Damage flags bit 2: the unit's links are not followed.
const DAMAGED: u16 = 1 << 2;
/// The unit's body kind that asks `f42f0` for the ramp.
const RAMP_KIND: u8 = 1;

/// `comiss a, b; jbe`: `a` is not above `b`, unordered included.
fn not_above(a: f32, b: f32) -> bool {
    !(a > b)
}

/// The float at body offset `at` of `r`; outside the body is a named panic.
fn body_f32(r: &ObjectRecord, at: i64) -> f32 {
    let w = usize::try_from(at).ok().and_then(|a| r.body.get(a..a + 4)).unwrap_or_else(|| {
        panic!("unit_update::control: the node matrix word at body{at:+#x} is outside the {:#x}-byte body", r.body.len())
    });
    f32::from_le_bytes(w.try_into().expect("four bytes"))
}

/// The unit's forward vector, turned by the matrix of the parent's node
/// it rides (or as it is with no parent).
fn parent_facing(t: &ObjectTable, unit: u32) -> [f32; 3] {
    let r = rec(t, "control", unit);
    let parent = r.field(ObjectCore::PARENT);
    let [x, y, z] = r.field(ObjectCore::FORWARD);
    if parent.is_none() {
        return [x, y, z];
    }
    let node = i64::from(r.field(ObjectCore::PARENT_NODE));
    let p = rec(t, "control", parent.raw());
    let m = i64::from(p.field(ObjectCore::NODES_OFFSET)) + node * 0x34;
    let f = |k: i64| body_f32(p, m + k);
    [
        f(0x1c) * z + f(0x10) * y + f(4) * x,
        f(0x20) * z + f(0x14) * y + f(8) * x,
        f(0x24) * z + f(0x18) * y + f(0xc) * x,
    ]
}

fn damaged(r: &ObjectRecord) -> bool {
    r.field(ObjectCore::DAMAGE_FLAGS) & DAMAGED != 0
}

/// The unit's control update.
pub async fn control<H: UnitHost>(h: &mut H, unit: Datum) -> bool {
    let u = unit.raw();
    let def = rec(h.table(), "control", u).field(ObjectCore::DEFINITION);
    let def_flags = h.unit_def_flags(def);
    let mut did = false;

    h.control_read(unit).await;
    let flags = rec(h.table(), "control", u).unit_field(UnitPart::FLAGS);
    if flags & SEAT_FACING != 0 {
        h.seat_facing(unit).await;
        let a8 = h.vector_a8();
        let r = rec_mut(h.table_mut(), "control", u);
        let facing = r.unit_field(UnitPart::DESIRED_FACING);
        r.set_unit_field(UnitPart::DESIRED_AIM, facing);
        r.set_unit_field(UnitPart::DESIRED_LOOK, facing);
        r.set_unit_field(UnitPart::THROTTLE, a8);
        r.set_unit_field(UnitPart::CONTROL_FLAGS, 0);
        did = true;
    } else if flags & KEEPS_FACING != 0 {
        did = true;
    } else {
        let v = parent_facing(h.table(), u);
        let a4 = h.vector_a4();
        let r = rec_mut(h.table_mut(), "control", u);
        r.set_unit_field(UnitPart::DESIRED_LOOK, v);
        r.set_unit_field(UnitPart::DESIRED_AIM, v);
        r.set_unit_field(UnitPart::DESIRED_FACING, v);
        r.set_unit_field(UnitPart::THROTTLE, a4);
        r.set_unit_field(UnitPart::CONTROL_FLAGS, 0);
    }

    if def_flags & DEF_STOPS == 0 {
        did |= timed(h, unit);
        let no_links = rec(h.table(), "control", u).unit_field(UnitPart::FLAGS) & NO_LINKS != 0;
        if !no_links {
            did |= links(h, unit).await;
        }
    }

    // The ramp.
    let ramp_kind = rec(h.table(), "control", u).field(ObjectCore::BODY_KIND) == RAMP_KIND;
    let up = if ramp_kind && h.unit_f42f0(unit).await {
        true
    } else {
        rec(h.table(), "control", u).unit_field(UnitPart::CONTROL_FLAGS) & RAMP_UP != 0
    };
    if def_flags & DEF_RAMP == 0 {
        return did;
    }
    let (mut a, b) = {
        let r = rec(h.table(), "control", u);
        (r.unit_field(UnitPart::RAMP_A), r.unit_field(UnitPart::RAMP_B))
    };
    if !up && not_above(a, 0.0) {
        return did;
    }
    let dt = h.tick_seconds();
    if b != 0.0 || b.is_nan() {
        // Falling: the level drops by the tick, to 0 and the hold with it.
        let x = a - dt;
        let below = 0.0 < x || x.is_nan();
        let r = rec_mut(h.table_mut(), "control", u);
        if below {
            r.set_unit_field(UnitPart::RAMP_A, x);
        } else {
            r.set_unit_field(UnitPart::RAMP_A, 0.0);
            r.set_unit_field(UnitPart::RAMP_B, 0.0);
        }
        return true;
    }
    let [d4, d8, dc, de] = h.unit_ramp(def);
    let x2 = d8 + d4;
    if up {
        a = dt + a;
        rec_mut(h.table_mut(), "control", u).set_unit_field(UnitPart::RAMP_A, a);
        if x2 > a {
            return true;
        }
    }
    let (mut x0, x1);
    if not_above(x2, a) {
        x1 = dc;
        x0 = de;
    } else {
        x1 = if not_above(d4, a) { dc } else { a / d4 * dc };
        x0 = (a + x1) * de / (dc + x2);
    }
    if h.unit_cc380(unit).await {
        x0 = h.small();
    }
    let r = rec_mut(h.table_mut(), "control", u);
    r.set_unit_field(UnitPart::RAMP_A, x0 + x1);
    r.set_unit_field(UnitPart::RAMP_B, x0);
    true
}

/// The timed control bits: while `weapon_count` is above 0 they are ORed
/// into the control flags, the toggle bit follows the count's remainder
/// against a tick-rate period, `weapon_value` goes to 1 or 0, and the
/// count falls, clearing the bits at 0. Answers whether it ran.
fn timed<H: UnitHost>(h: &mut H, unit: Datum) -> bool {
    let u = unit.raw();
    let (count, bits) = {
        let r = rec(h.table(), "control", u);
        (r.unit_field(UnitPart::WEAPON_COUNT), r.unit_field(UnitPart::TIMED_BITS))
    };
    if count <= 0 {
        return false;
    }
    let period = if bits & TOGGLE != 0 {
        let n = fistp(f32::from(h.tick_rate()) * h.rate_scale());
        if n == 0 || (count == i32::MIN && n == -1) {
            panic!("unit_update::control: the toggle's period is {n} (a divide error at c4c19)");
        }
        Some(count % n)
    } else {
        None
    };
    let r = rec_mut(h.table_mut(), "control", u);
    let mut control = r.unit_field(UnitPart::CONTROL_FLAGS) | bits;
    let mut value = 0.0;
    if let Some(rem) = period {
        control = if rem == 0 { control | TOGGLE } else { control & !TOGGLE };
        value = 1.0;
    }
    r.set_unit_field(UnitPart::CONTROL_FLAGS, control);
    let mut v = r.unit_field(UnitPart::WEAPON_VALUE);
    v[0] = value;
    r.set_unit_field(UnitPart::WEAPON_VALUE, v);
    let count = count - 1;
    r.set_unit_field(UnitPart::WEAPON_COUNT, count);
    if count == 0 {
        r.set_unit_field(UnitPart::TIMED_BITS, 0);
    }
    true
}

/// The two linked units, the driver then the gunner, lend the unit their
/// control; a high control flag stamps the game time. Answers whether
/// anything was lent or stamped.
async fn links<H: UnitHost>(h: &mut H, unit: Datum) -> bool {
    let u = unit.raw();
    let mut did = false;

    let driver = rec(h.table(), "control", u).unit_field(UnitPart::DRIVER);
    if !driver.is_none() && !damaged(rec(h.table(), "control", u)) {
        let name = h.link_name(driver).await;
        let lend = if h.link_test(driver).await {
            let state = h.link_state(driver).await;
            let player = !rec(h.table(), "control", driver.raw()).unit_field(UnitPart::PLAYER).is_none();
            if !player || h.player_globals_flag() { state == 1 } else { state != 2 }
        } else {
            let (a, b) = h.driver_names();
            if name == a || name == b { h.link_state(driver).await == 2 } else { true }
        };
        if lend {
            let (control, facing, throttle) = {
                let d = rec(h.table(), "control", driver.raw());
                (
                    d.unit_field(UnitPart::CONTROL_FLAGS),
                    d.unit_field(UnitPart::DESIRED_FACING),
                    d.unit_field(UnitPart::THROTTLE),
                )
            };
            let r = rec_mut(h.table_mut(), "control", u);
            let mine = r.unit_field(UnitPart::CONTROL_FLAGS);
            r.set_unit_field(UnitPart::CONTROL_FLAGS, mine | (control & 0xffff));
            r.set_unit_field(UnitPart::DESIRED_FACING, facing);
            r.set_unit_field(UnitPart::THROTTLE, throttle);
        }
        did = true;
    }

    let gunner = rec(h.table(), "control", u).unit_field(UnitPart::GUNNER);
    if !gunner.is_none() && !damaged(rec(h.table(), "control", u)) && h.unit_1143d0(unit).await {
        let name = h.link_name(gunner).await;
        // `held` and `idle`: the two bytes the tests leave.
        let (mut held, mut idle) = (false, false);
        if h.link_test(gunner).await {
            let state = h.link_state(gunner).await;
            idle = state == 2 || state == 0;
        } else {
            let (a, b) = h.gunner_names();
            if name == a || name == b {
                let state = h.link_state(gunner).await;
                held = state == 1 || state == 0;
            }
        }
        let player = !rec(h.table(), "control", gunner.raw()).unit_field(UnitPart::PLAYER).is_none();
        let (aim, rest) = if player && !h.player_globals_flag() {
            (!held, !held && !idle)
        } else if !held && !idle {
            (true, true)
        } else {
            (false, false)
        };
        let (g_aim, g_control, g_value) = {
            let g = rec(h.table(), "control", gunner.raw());
            (
                g.unit_field(UnitPart::DESIRED_AIM),
                g.unit_field(UnitPart::CONTROL_FLAGS),
                g.unit_field(UnitPart::WEAPON_VALUE)[0],
            )
        };
        let r = rec_mut(h.table_mut(), "control", u);
        if aim {
            r.set_unit_field(UnitPart::DESIRED_AIM, g_aim);
            r.set_unit_field(UnitPart::DESIRED_LOOK, g_aim);
        }
        if rest {
            let mine = r.unit_field(UnitPart::CONTROL_FLAGS) | (g_control & 0xffff_0000);
            r.set_unit_field(UnitPart::CONTROL_FLAGS, mine | (g_control & 0x20));
            let mut v = r.unit_field(UnitPart::WEAPON_VALUE);
            v[0] = g_value;
            r.set_unit_field(UnitPart::WEAPON_VALUE, v);
        }
        did = true;
    }

    if rec(h.table(), "control", u).unit_field(UnitPart::CONTROL_FLAGS) & 0xffff_0000 != 0 {
        let time = h.game_time();
        rec_mut(h.table_mut(), "control", u).set_unit_field(UnitPart::CONTROL_STAMP, time);
        did = true;
    }
    did
}
