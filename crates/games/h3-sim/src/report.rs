//! What `probe.move` reads of a Halo 3 biped (docs/extensions/agent/agent-api.md,
//! "probe"): the [`H3Object`] as named values, through the engine's report
//! seam ([`sim_objects::steps::register_report`]). A new field of the state
//! is added at the end of [`fields`] and listed in the agent API's doc.

use std::any::Any;

use sim_objects::steps::Field;

use crate::H3Store;
use crate::state::{H3Object, LandingKind, Mode, Shields};
use crate::trace::{Branch, StepTrace};

/// The report's name in `probe.move`'s `store` object.
pub const NAME: &str = "h3";

/// The biped `handle`'s state in the store `any`, `None` when `any` is not
/// the `H3` store or it holds no state for `handle`.
pub fn read(any: &dyn Any, handle: u32) -> Option<Vec<(&'static str, Field)>> {
    let store = any.downcast_ref::<H3Store>()?;
    let mut out = fields(store.get(handle)?);
    if let Some(t) = store.trace(handle) {
        out.extend(trace_fields(t));
    }
    Some(out)
}

/// The step's last tick as named values: the branch it took (`step`:
/// `none`, `ground`, `airborne` or `unported`, with the `step_reason` when
/// unported), the root motion it sampled and the throttle it read, the
/// animation velocity and speed scale it chose, the velocity it wanted
/// (`desired_*`, `desired_speed`; absent when the ground mode did not run)
/// and the velocity read and left.
pub fn trace_fields(t: &StepTrace) -> Vec<(&'static str, Field)> {
    let f = |v: f32| Field::Float(f64::from(v));
    let mut out = vec![
        (
            "step",
            Field::Text(match t.branch {
                Branch::None => "none",
                Branch::Ground => "ground",
                Branch::Airborne => "airborne",
                Branch::Unported => "unported",
            }),
        ),
        ("step_reason", Field::Text(t.reason)),
    ];
    for (name, v) in [
        ("root_motion", t.root_motion),
        ("throttle", t.throttle),
        ("animation_velocity", t.animation_velocity),
        ("velocity_before", t.velocity_before),
        ("velocity_after", t.velocity_after),
    ] {
        out.extend(axes(name, v).into_iter().map(|(k, x)| (k, f(x))));
    }
    out.push(("speed_scale", f(t.speed_scale)));
    if let Some(d) = t.desired_velocity {
        out.extend(axes("desired_velocity", d).into_iter().map(|(k, x)| (k, f(x))));
        out.push(("desired_speed", f((d[0] * d[0] + d[1] * d[1]).sqrt())));
    }
    out
}

/// A vector as three named floats.
fn axes(name: &'static str, v: [f32; 3]) -> [(&'static str, f32); 3] {
    let n = match name {
        "root_motion" => ["root_motion_x", "root_motion_y", "root_motion_z"],
        "throttle" => ["throttle_x", "throttle_y", "throttle_z"],
        "animation_velocity" => ["animation_velocity_x", "animation_velocity_y", "animation_velocity_z"],
        "velocity_before" => ["velocity_before_x", "velocity_before_y", "velocity_before_z"],
        "velocity_after" => ["velocity_after_x", "velocity_after_y", "velocity_after_z"],
        _ => ["desired_velocity_x", "desired_velocity_y", "desired_velocity_z"],
    };
    [(n[0], v[0]), (n[1], v[1]), (n[2], v[2])]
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
    fn a_traced_biped_reports_the_branch_and_the_numbers_it_chose() {
        let mut s = H3Store::new();
        s.create(0x0001_0003, sim_tags::formats::TagFormat::Halo3);
        assert!(read(&s, 0x0001_0003).unwrap().iter().all(|(n, _)| *n != "step"), "no tick, no trace");
        let t = StepTrace {
            branch: Branch::Unported,
            reason: "why not",
            root_motion: [0.075, 0.0, 0.0],
            throttle: [1.0, 0.0, 0.0],
            speed_scale: 1.0,
            ..StepTrace::default()
        };
        s.set_trace(0x0001_0003, t);
        let f = read(&s, 0x0001_0003).unwrap();
        assert_eq!(field(&f, "step"), Field::Text("unported"));
        assert_eq!(field(&f, "step_reason"), Field::Text("why not"));
        assert_eq!(field(&f, "throttle_x"), Field::Float(1.0));
        assert_eq!(field(&f, "root_motion_x"), Field::Float(f64::from(0.075f32)));
        assert!(f.iter().all(|(n, _)| !n.starts_with("desired")), "an unported tick wanted nothing");
        s.set_trace(0x0001_0003, StepTrace { desired_velocity: Some([0.0, 2.25, 0.0]), ..t });
        let f = read(&s, 0x0001_0003).unwrap();
        assert_eq!(field(&f, "desired_velocity_y"), Field::Float(2.25));
        assert_eq!(field(&f, "desired_speed"), Field::Float(2.25));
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
