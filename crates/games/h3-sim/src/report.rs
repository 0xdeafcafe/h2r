//! What `probe.move` reads of a Halo 3 biped (docs/extensions/agent/agent-api.md,
//! "probe"): the [`H3Object`] as named values, through the engine's report
//! seam ([`sim_objects::steps::register_report`]). A new field of the state
//! is added at the end of [`fields`] and listed in the agent API's doc.

use std::any::Any;

use sim_objects::steps::Field;

use crate::H3Store;
use crate::state::{H3Object, LandingKind, Mode, Shields};

/// The report's name in `probe.move`'s `store` object.
pub const NAME: &str = "h3";

/// The biped `handle`'s state in the store `any`, `None` when `any` is not
/// the `H3` store or it holds no state for `handle`.
pub fn read(any: &dyn Any, handle: u32) -> Option<Vec<(&'static str, Field)>> {
    Some(fields(any.downcast_ref::<H3Store>()?.get(handle)?))
}

/// One biped's state as named values.
pub fn fields(o: &H3Object) -> Vec<(&'static str, Field)> {
    vec![
        (
            "mode",
            Field::Text(match o.mode {
                Mode::Ground => "ground",
                Mode::Airborne => "airborne",
                Mode::Dead => "dead",
            }),
        ),
        ("grounded", Field::Bool(o.grounded)),
        ("crouching", Field::Bool(o.crouching)),
        ("airborne_ticks", Field::Int(o.airborne_ticks.into())),
        ("landing", Field::Bool(o.landing_ticks > 0)),
        ("landing_ticks", Field::Int(o.landing_ticks.into())),
        (
            "landing_kind",
            Field::Text(match o.landing_kind {
                LandingKind::None => "none",
                LandingKind::Soft => "soft",
                LandingKind::Hard => "hard",
            }),
        ),
        ("since_jump", Field::Int(o.since_jump.into())),
        ("no_ground_ticks", Field::Int(o.no_ground_ticks.into())),
        ("crouch_ticks", Field::Int(o.crouch_ticks.into())),
        ("lunge_ticks", Field::Int(o.lunge_ticks.into())),
        ("stun_ticks", Field::Int(o.stun_ticks.into())),
        ("recharge_ticks", Field::Int(o.recharge_ticks.into())),
        (
            "shields",
            Field::Text(match o.shields {
                Shields::Full => "full",
                Shields::Stunned => "stunned",
                Shields::Recharging => "recharging",
            }),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(f: &[(&'static str, Field)], name: &str) -> Field {
        f.iter().find(|(n, _)| *n == name).unwrap_or_else(|| panic!("no field {name}")).1.clone()
    }

    #[test]
    fn a_standing_biped_reads_grounded_with_no_landing() {
        let f = fields(&H3Object::standing(9));
        assert_eq!(field(&f, "mode"), Field::Text("ground"));
        assert_eq!(field(&f, "grounded"), Field::Bool(true));
        assert_eq!(field(&f, "landing"), Field::Bool(false));
        assert_eq!(field(&f, "landing_kind"), Field::Text("none"));
        assert_eq!(field(&f, "no_ground_ticks"), Field::Int(0));
        assert_eq!(field(&f, "shields"), Field::Text("full"));
    }

    #[test]
    fn a_landing_airborne_biped_reads_its_counters() {
        let o = H3Object {
            mode: Mode::Airborne,
            landing_ticks: 4,
            landing_kind: LandingKind::Hard,
            since_jump: 12,
            no_ground_ticks: 3,
            ..H3Object::standing(9)
        };
        let f = fields(&o);
        assert_eq!(field(&f, "mode"), Field::Text("airborne"));
        assert_eq!(field(&f, "landing"), Field::Bool(true));
        assert_eq!(field(&f, "landing_kind"), Field::Text("hard"));
        assert_eq!(field(&f, "since_jump"), Field::Int(12));
        assert_eq!(field(&f, "no_ground_ticks"), Field::Int(3));
    }

    #[test]
    fn the_report_reads_the_store_by_handle_and_nothing_else() {
        let mut s = H3Store::new();
        s.create(0x0001_0003, sim_tags::formats::TagFormat::Halo3);
        let f = read(&s, 0x0001_0003).expect("a Halo 3 biped has a report");
        assert_eq!(field(&f, "mode"), Field::Text("ground"));
        assert!(read(&s, 0x0001_0004).is_none());
        assert!(read(&5u32, 0x0001_0003).is_none());
    }
}
