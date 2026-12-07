//! What `probe.weapon` reads of a Halo 3 weapon and of a unit's grenades
//! (docs/extensions/agent/agent-api.md, "probe"), through the engine's
//! report seam ([`sim_objects::steps::register_report`]), beside the biped's
//! ([`crate::report`]). A weapon is read under [`WEAPON`], a unit's grenade
//! state under [`GRENADE`]; a new field is added at the end of its list and
//! named in the agent API's doc.
//!
//! The weapon's fields are flat: the weapon-wide ones first, then the
//! triggers' as `t<i>_<field>` for every trigger the weapon has.

use std::any::Any;
use std::sync::OnceLock;

use sim_objects::steps::Field;

use crate::H3Store;
use crate::grenade::state::{GrenadeState, NO_THROW};
use crate::weapon::state::{MAX_TRIGGERS, NO_LOCK, TriggerRec, WeaponState, bits, states};

/// The weapon report's name in `probe.weapon`'s `store` object.
pub const WEAPON: &str = "h3_weapon";
/// The grenade report's name.
pub const GRENADE: &str = "h3_grenade";

/// The weapon `handle`'s state in the store `any`, `None` when `any` is not
/// the `H3` store or it holds no weapon state for `handle` (a weapon the
/// trigger step has not run on yet has none).
pub fn read_weapon(any: &dyn Any, handle: u32) -> Option<Vec<(&'static str, Field)>> {
    Some(weapon_fields(any.downcast_ref::<H3Store>()?.weapon(handle)?))
}

/// The unit `handle`'s grenade state in the store `any`, `None` when `any`
/// is not the `H3` store or the unit has taken no grenade (its slots 2 and
/// 3 are 0 then).
pub fn read_grenade(any: &dyn Any, handle: u32) -> Option<Vec<(&'static str, Field)>> {
    Some(grenade_fields(any.downcast_ref::<H3Store>()?.grenade(handle)?))
}

/// The trigger state's name.
pub fn state_name(state: u8) -> &'static str {
    match state {
        states::IDLE => "idle",
        states::CHARGING => "charging",
        states::CHARGED => "charged",
        states::TRACKING => "tracking",
        states::SPEW => "spew",
        states::ACQUIRING => "acquiring",
        states::LOCKED => "locked",
        states::SEVEN => "seven",
        _ => "unknown",
    }
}

/// The trigger fields' names, per trigger, in order ([`trigger_fields`]).
const TRIGGER_FIELDS: [&str; 14] = [
    "state",
    "state_id",
    "hold",
    "min_hold",
    "countdown",
    "flags",
    "rearm",
    "lock_pressed",
    "lock_grace",
    "first_shot",
    "second_shot",
    "spewing",
    "held_charge",
    "force_down",
];

/// `t<i>_<field>` for every trigger the record can keep, built once.
fn names() -> &'static [[&'static str; TRIGGER_FIELDS.len()]] {
    static NAMES: OnceLock<Vec<[&'static str; TRIGGER_FIELDS.len()]>> = OnceLock::new();
    NAMES.get_or_init(|| {
        (0..MAX_TRIGGERS)
            .map(|i| TRIGGER_FIELDS.map(|f| &*Box::leak(format!("t{i}_{f}").into_boxed_str())))
            .collect()
    })
}

/// One trigger's fields, named by `names` (same order as [`TRIGGER_FIELDS`]).
fn trigger_fields(t: &TriggerRec, names: &[&'static str; TRIGGER_FIELDS.len()]) -> Vec<(&'static str, Field)> {
    let flag = |bit: u16| Field::Bool(t.flags & bit != 0);
    let values = [
        Field::Text(state_name(t.state)),
        Field::Int(t.state.into()),
        Field::Int(t.hold.into()),
        Field::Int(t.min_hold.into()),
        Field::Int(t.countdown.into()),
        Field::Int(t.flags.into()),
        flag(bits::REARM),
        flag(bits::LOCK_PRESSED),
        flag(bits::LOCK_GRACE),
        flag(bits::FIRST_SHOT),
        flag(bits::SECOND_SHOT),
        flag(bits::SPEWING),
        flag(bits::HELD_CHARGE),
        flag(bits::FORCE_DOWN),
    ];
    names.iter().copied().zip(values).collect()
}

/// One weapon's state as named values.
pub fn weapon_fields(w: &WeaponState) -> Vec<(&'static str, Field)> {
    let mut f = vec![
        ("triggers", Field::Int(w.triggers.len() as i64)),
        ("charge", Field::Float(w.charge.into())),
        ("shots", Field::Int(w.shots.into())),
        ("prev", Field::Int(w.prev.into())),
        ("edge", Field::Int(w.edge.into())),
        ("phase", Field::Int(w.phase.into())),
        ("idle", Field::Int(w.idle.into())),
        ("locked", Field::Bool(w.lock != NO_LOCK)),
        ("lock", Field::Int(if w.lock == NO_LOCK { -1 } else { w.lock.into() })),
        ("marker", Field::Int(w.marker.into())),
    ];
    for (t, n) in w.triggers.iter().zip(names()) {
        f.extend(trigger_fields(t, n));
    }
    f
}

/// One unit's grenade state as named values: the counts of the slots the
/// store keeps (2 and 3), and the slot of a throw in flight (`-1` none).
pub fn grenade_fields(g: &GrenadeState) -> Vec<(&'static str, Field)> {
    vec![
        ("slot2", Field::Int(g.high[0].into())),
        ("slot3", Field::Int(g.high[1].into())),
        ("throwing", Field::Int(if g.throwing == NO_THROW { -1 } else { g.throwing.into() })),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(f: &[(&'static str, Field)], name: &str) -> Field {
        f.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("no field {name}")).1.clone()
    }

    #[test]
    fn a_weapon_at_rest_reads_idle_with_no_lock() {
        let f = weapon_fields(&WeaponState::new(5, 2));
        assert_eq!(field(&f, "triggers"), Field::Int(2));
        assert_eq!(field(&f, "charge"), Field::Float(0.0));
        assert_eq!(field(&f, "locked"), Field::Bool(false));
        assert_eq!(field(&f, "lock"), Field::Int(-1));
        assert_eq!(field(&f, "t0_state"), Field::Text("idle"));
        assert_eq!(field(&f, "t1_countdown"), Field::Int(0));
        assert!(f.iter().all(|(n, _)| *n != "t2_state"), "only the weapon's own triggers");
    }

    #[test]
    fn a_locked_charging_weapon_reads_its_timers_and_flags() {
        let mut w = WeaponState::new(5, 2);
        w.charge = 0.5;
        w.lock = 0x0001_0002;
        w.marker = 3;
        w.triggers[0] = TriggerRec {
            state: states::LOCKED,
            hold: 9,
            min_hold: 0,
            countdown: 12,
            flags: bits::LOCK_PRESSED | bits::REARM,
        };
        w.triggers[1] =
            TriggerRec { state: states::CHARGING, countdown: -1, flags: bits::HELD_CHARGE, ..TriggerRec::default() };
        let f = weapon_fields(&w);
        assert_eq!(field(&f, "charge"), Field::Float(0.5));
        assert_eq!(field(&f, "locked"), Field::Bool(true));
        assert_eq!(field(&f, "lock"), Field::Int(0x0001_0002));
        assert_eq!(field(&f, "marker"), Field::Int(3));
        assert_eq!(field(&f, "t0_state"), Field::Text("locked"));
        assert_eq!(field(&f, "t0_state_id"), Field::Int(6));
        assert_eq!(field(&f, "t0_hold"), Field::Int(9));
        assert_eq!(field(&f, "t0_countdown"), Field::Int(12));
        assert_eq!(field(&f, "t0_lock_pressed"), Field::Bool(true));
        assert_eq!(field(&f, "t0_rearm"), Field::Bool(true));
        assert_eq!(field(&f, "t0_held_charge"), Field::Bool(false));
        assert_eq!(field(&f, "t1_state"), Field::Text("charging"));
        assert_eq!(field(&f, "t1_countdown"), Field::Int(-1));
        assert_eq!(field(&f, "t1_held_charge"), Field::Bool(true));
    }

    #[test]
    fn every_trigger_state_has_a_name() {
        for (id, name) in [
            (0, "idle"),
            (1, "charging"),
            (2, "charged"),
            (3, "tracking"),
            (4, "spew"),
            (5, "acquiring"),
            (6, "locked"),
            (7, "seven"),
            (9, "unknown"),
        ] {
            assert_eq!(state_name(id), name);
        }
    }

    #[test]
    fn a_weapon_with_the_most_triggers_names_them_all() {
        let f = weapon_fields(&WeaponState::new(1, MAX_TRIGGERS));
        assert_eq!(f.len(), 10 + MAX_TRIGGERS * TRIGGER_FIELDS.len());
        assert_eq!(field(&f, "t7_force_down"), Field::Bool(false));
    }

    #[test]
    fn a_units_grenades_read_the_store_s_slots_and_the_throw() {
        let mut g = GrenadeState::new(8);
        g.high = [2, 1];
        let f = grenade_fields(&g);
        assert_eq!(field(&f, "slot2"), Field::Int(2));
        assert_eq!(field(&f, "slot3"), Field::Int(1));
        assert_eq!(field(&f, "throwing"), Field::Int(-1));
        g.throwing = 3;
        assert_eq!(field(&grenade_fields(&g), "throwing"), Field::Int(3));
    }

    #[test]
    fn the_reports_read_the_store_by_handle_and_nothing_else() {
        let mut s = H3Store::new();
        s.weapon_mut(0x0001_0003, 1);
        s.grenade_mut(0x0002_0004).high = [1, 0];
        assert!(read_weapon(&s, 0x0001_0003).is_some());
        assert!(read_weapon(&s, 0x0002_0004).is_none());
        assert!(read_grenade(&s, 0x0002_0004).is_some());
        assert!(read_grenade(&s, 0x0001_0003).is_none());
        assert!(read_weapon(&5u32, 0x0001_0003).is_none());
        assert!(read_grenade(&5u32, 0x0002_0004).is_none());
    }
}
