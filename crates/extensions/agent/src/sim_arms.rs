//! `sim.arms` (docs/extensions/agent/agent-api.md, "sim.arms"): one read of every
//! native-sim shadow and authority arm, the gate instrument for turning a
//! sim phase on by default (docs/engine/sim-rewrite.md, section 3). A game
//! method, answered at a tick boundary from process counters, so it needs
//! no guest memory; a subsystem whose switch is off reads zeros.
//!
//! Where a source has no counter for a field the field is 0:
//! * physics and collision count `matched` and `mismatched` only, so
//!   `checked` is their sum, and `answered` is 0;
//! * `anim.manager` reports `differed` for `mismatched`, and no `anim`
//!   arm declines (a decline panics in its hook);
//! * the effect ports (`effects`) count the calls they answered outside
//!   their `supported` check for `declined` and `answered` 0; the
//!   differential tests, not a run-time compare, check them;
//! * `seats` has no switch and no guest arm: each seat body
//!   (`sim.seats.<name>`) counts segments answered, and the `seats.aim`
//!   and `seats.respawn` kernels calls answered (an unported path
//!   panics, so none has a `declined`); the `seats.leaf.*` arms also count unwatched audits as `declined`. It is
//!   clean once something answered and nothing declined or mismatched;

use crate::{Access, Agent};
use agent_proto::sim_arms::{Arm, SimArms, Subsystem, method};
use engine::sim_anim::graph_walk as walk;
use engine::sim_anim::manager::arm as manager;
use sim_collision as world;
use engine::sim_objects::functions::arm as function;
use engine::sim_objects::functions::parity as objects;
use engine::sim_objects::native_walk;
use engine::sim_physics::parity as physics;
use engine::sim_seats::aim::arm as aim;
use engine::sim_seats::respawn;
use engine::sim_seats::leaf;
use hooks::Switches;
use hooks::switches::table::{self, Initial};
use sim_effects::dispatch::Stats as EffectParts;

/// Registers `sim.arms` on `agent`.
pub fn install(agent: &Agent) {
    agent.add_game_method(method::ARMS, Access::Read, |_, _| {
        let switches = Switches::from_env().unwrap_or_default();
        Ok(serde_json::to_value(read(&switches)).expect("arms serialise"))
    });
}

/// Every subsystem's arms from the process counters.
fn read(switches: &Switches) -> SimArms {
    let effect_ports: Vec<Arm> =
        engine::sim_effects::ports().map(|p| Arm { name: p.point.name.to_owned(), ..Arm::default() }).collect();
    SimArms {
        subsystems: vec![
            checked_native("physics", physics_arms()),
            subsystem(switches, "objects", {
                let mut arms = vec![objects_wire(objects::status()), function_wire(function::status())];
                arms.extend(walk_wire(native_walk::stats()));
                arms
            }),
            subsystem(switches, "anim", anim_wire(&walk::stats(), manager::stats())),
            checked_native("collision", collision_arms(&world::stats())),
            native("seats", {
                let mut arms = seat_wire(sim_bridge::sim_seats::stats());
                arms.push(aim_wire(aim::status()));
                arms.push(respawn_wire(respawn::status()));
                arms.extend(leaf::Leaf::ALL.map(|l| leaf_wire(l, leaf::status(l))));
                arms
            }),
            subsystem(switches, "effects", with_outside(effect_ports, &sim_bridge::sim_effects::outside())),
            effects_parts(sim_bridge::sim_effects_parts::status()),
            pools(&sim_effects::drops::all()),
        ],
    }
}

/// `impl.sim.native.<name>` with its verdict over `arms`. A subsystem
/// whose switch is gone (anim, objects, effects) is always on, with
/// `switch` empty.
fn subsystem(switches: &Switches, name: &str, arms: Vec<Arm>) -> Subsystem {
    let switch = format!("impl.sim.native.{name}");
    if table::get(&switch).is_none() {
        return verdict(name, String::new(), true, arms);
    }
    let default = table::get(&switch).is_some_and(|s| s.initial == Initial::On);
    let on = switches.implementation(&switch["impl.".len()..], default);
    verdict(name, switch, on, arms)
}

/// A subsystem with no switch and no guest arm: on, and clean once an
/// arm answered with nothing declined or mismatched.
fn native(name: &str, arms: Vec<Arm>) -> Subsystem {
    let answered: u64 = arms.iter().map(|a| a.answered).sum();
    let declined: u64 = arms.iter().map(|a| a.declined).sum();
    let mismatched: u64 = arms.iter().map(|a| a.mismatched).sum();
    Subsystem {
        name: name.to_owned(),
        switch: String::new(),
        on: true,
        clean: answered > 0 && declined == 0 && mismatched == 0,
        arms,
    }
}

/// The seat bodies, one arm per seat: segments answered.
fn seat_wire(stats: Vec<sim_bridge::sim_seats::Stats>) -> Vec<Arm> {
    stats
        .into_iter()
        .map(|s| Arm { name: s.name.to_owned(), answered: s.answered, ..Arm::default() })
        .collect()
}

/// A subsystem with no switch whose arms check (physics, collision): on,
/// and clean once an arm checked with nothing mismatched.
fn checked_native(name: &str, arms: Vec<Arm>) -> Subsystem {
    verdict(name, String::new(), true, arms)
}

fn verdict(name: &str, switch: String, on: bool, arms: Vec<Arm>) -> Subsystem {
    let checked: u64 = arms.iter().map(|a| a.checked).sum();
    let mismatched: u64 = arms.iter().map(|a| a.mismatched).sum();
    Subsystem {
        name: name.to_owned(),
        switch,
        on,
        arms,
        clean: checked > 0 && mismatched == 0,
    }
}

/// The effects phase in Rust, always on, with no switch (`switch` empty):
/// the parts each class's arm answered (`effects.<class>`), the parts
/// returned from Rust with no leaf (`effects.parts`: `lens`, `MGS2`,
/// `tdtl` and unknown groups). The walk's callees are row 15's callouts
/// (`sim.ledger`).
fn effects_parts(parts: EffectParts) -> Subsystem {
    let wire = |name: &str, answered: u64| Arm { name: name.to_owned(), answered, ..Arm::default() };
    let arms = vec![
        wire("effects.damage", parts.damage),
        wire("effects.object", parts.object),
        wire("effects.sound", parts.sound),
        wire("effects.character", parts.character),
        wire("effects.coln", parts.coln),
        wire("effects.decal", parts.decal),
        wire("effects.decal.gated", parts.decal_gated),
        wire("effects.decal.made", parts.decal_made),
        wire("effects.decal.empty", parts.decal_empty),
        wire("effects.light", parts.light),
        wire("effects.parts", parts.returned + parts.other),
    ];
    verdict("effects-parts", String::new(), true, arms)
}

/// The guest's effect, light and particle arrays: one arm an array
/// (`pools.<name>`), its `declined` the allocations the full array refused
/// this process (`sim_effects::drops`). On, with no switch; clean while
/// nothing was refused.
fn pools(drops: &[(sim_effects::drops::Pool, u64)]) -> Subsystem {
    let arms: Vec<Arm> = drops
        .iter()
        .map(|&(pool, declined)| Arm { name: format!("pools.{}", pool.name()), declined, ..Arm::default() })
        .collect();
    Subsystem {
        name: "pools".to_owned(),
        switch: String::new(),
        on: true,
        clean: arms.iter().all(|a| a.declined == 0),
        arms,
    }
}

/// The effect ports' calls run outside their `supported` check, added to
/// each port's `declined` (`sim_bridge::sim_effects::outside`).
fn with_outside(mut arms: Vec<Arm>, outside: &[(&str, u64)]) -> Vec<Arm> {
    for arm in &mut arms {
        if let Some((_, n)) = outside.iter().find(|(name, _)| *name == arm.name) {
            arm.declined += n;
        }
    }
    arms
}

fn physics_arms() -> Vec<Arm> {
    let mut arms: Vec<Arm> = physics::status()
        .into_iter()
        .map(|(name, matched, mismatched, declined)| Arm {
            name: name.to_owned(),
            checked: matched + mismatched,
            matched,
            mismatched,
            answered: 0,
            declined,
        })
        .collect();
    arms.extend(commit_arms(physics::commit_counts()));
    arms
}

/// The contact commit arm's guest calls (`answered`: the effect calls inside
/// Halo's listener and the listeners and removals no port answers) and stranded calls (`declined`: a kernel
/// decline after a guest call had run).
fn commit_arms((guest_calls, stranded): (u64, u64)) -> Vec<Arm> {
    vec![
        Arm { name: "physics.contact.commit.guest_calls".to_owned(), answered: guest_calls, ..Arm::default() },
        Arm { name: "physics.contact.commit.stranded".to_owned(), declined: stranded, ..Arm::default() },
    ]
}

fn objects_wire(s: objects::Status) -> Arm {
    Arm {
        name: "objects.curve".to_owned(),
        answered: s.answered + s.ported_kind + s.ported_float,
        ..Arm::default()
    }
}

/// The `seats.aim` kernel: calls answered (an unported path panics).
fn aim_wire(s: aim::Status) -> Arm {
    Arm { name: "seats.aim".to_owned(), answered: s.answered, ..Arm::default() }
}

/// The `seats.respawn` kernel: calls answered (an unported path panics).
fn respawn_wire(s: respawn::Status) -> Arm {
    Arm { name: "seats.respawn".to_owned(), answered: s.answered, ..Arm::default() }
}

/// One seat leaf callee's arm (`seats.leaf.<name>`): the calls its kernel
/// answered. No guest run is compared; a call the kernel cannot answer
/// panics.
fn leaf_wire(l: leaf::Leaf, s: leaf::Status) -> Arm {
    Arm { name: format!("seats.leaf.{}", l.name()), answered: s.answered, ..Arm::default() }
}

/// The function value's arm; `dropped` audits count as declined.
fn function_wire(s: function::Status) -> Arm {
    Arm {
        name: "objects.function".to_owned(),
        checked: s.checked,
        matched: s.matched,
        mismatched: s.mismatched,
        answered: s.answered,
        declined: s.declined_total() + s.dropped,
    }
}

/// The walks in Rust, one arm per body (`objects.walk.<entry>`): its
/// segments answered, and its refused calls (every reason) declined.
/// Nothing is compared.
fn walk_wire(bodies: Vec<native_walk::Stats>) -> Vec<Arm> {
    bodies
        .into_iter()
        .map(|s| Arm {
            name: format!("objects.walk.{:08x}", s.entry),
            checked: 0,
            matched: 0,
            mismatched: 0,
            answered: s.segments,
            declined: s.refused.iter().sum(),
        })
        .collect()
}

/// The graph walk compares nothing: its body answers every call (a
/// decline panics), so neither it nor a manager segment declines.
fn anim_wire(body: &walk::Stats, segments: Vec<(u32, manager::Stats)>) -> Vec<Arm> {
    let mut arms = vec![Arm {
        name: "anim.graph_walk".to_owned(),
        answered: body.native,
        ..Arm::default()
    }];
    arms.extend(segments.into_iter().map(|(addr, s)| Arm {
        name: format!("anim.manager.{addr:08x}"),
        checked: s.matched + s.differed,
        matched: s.matched,
        mismatched: s.differed,
        answered: s.answered,
        ..Arm::default()
    }));
    arms
}

fn collision_arms(s: &world::Stats) -> Vec<Arm> {
    let vector = |name: &str, p: &world::VectorParity| Arm {
        name: name.to_owned(),
        checked: p.matched + p.mismatched,
        matched: p.matched,
        mismatched: p.mismatched,
        answered: 0,
        declined: p.unverified.iter().sum(),
    };
    vec![
        vector("collision.vector", &s.vector),
        vector("collision.context", &s.context),
        vector("collision.instance", &s.instance),
        vector("collision.query", &s.query),
        vector("collision.visit", &s.visit),
        vector("collision.flood", &s.flood),
        Arm {
            name: "collision.ray".to_owned(),
            checked: s.ray.matched + s.ray.mismatched,
            matched: s.ray.matched,
            mismatched: s.ray.mismatched,
            answered: 0,
            declined: s.ray.unverified.iter().sum(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arm(name: &str, checked: u64, mismatched: u64) -> Arm {
        Arm {
            name: name.into(),
            checked,
            matched: checked - mismatched,
            mismatched,
            ..Arm::default()
        }
    }

    #[test]
    fn an_idle_process_reads_zeros_and_is_not_clean() {
        let r = read(&Switches::default());
        let names: Vec<_> = r.subsystems.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["physics", "objects", "anim", "collision", "seats", "effects", "effects-parts", "pools"]);
        for s in &r.subsystems {
            assert_eq!(s.switch, "", "{}: no switch", s.name);
            assert!(s.on, "{}: always on", s.name);
            // An idle process refused no allocation: `pools` is the one clean.
            assert_eq!(s.clean, s.name == "pools", "{}", s.name);
            for a in &s.arms {
                assert_eq!(
                    (a.checked, a.matched, a.mismatched, a.answered, a.declined),
                    (0, 0, 0, 0, 0),
                    "{}",
                    a.name
                );
            }
        }
        let seats = &r.subsystems[4];
        let n = engine::sim_seats::SEATS.len();
        assert_eq!(seats.arms.len(), n + 2 + leaf::Leaf::ALL.len());
        assert_eq!(seats.arms[0].name, engine::sim_seats::SEATS[0].name);
        assert_eq!(seats.arms[n].name, "seats.aim");
        assert_eq!(seats.arms[n + 1].name, "seats.respawn");
        assert_eq!(seats.arms[n + 2].name, "seats.leaf.visible");
        // The effects arms name every port, at zero in an idle process.
        let ports: Vec<&str> = engine::sim_effects::ports().map(|p| p.point.name).collect();
        let effects: Vec<&str> = r.subsystems[5].arms.iter().map(|a| a.name.as_str()).collect();
        assert!(!ports.is_empty());
        assert_eq!(effects, ports);
    }

    #[test]
    fn the_commit_arm_reports_guest_and_stranded_calls() {
        let c = commit_arms((7, 2));
        assert_eq!((c[0].name.as_str(), c[0].answered, c[0].declined), ("physics.contact.commit.guest_calls", 7, 0));
        assert_eq!((c[1].name.as_str(), c[1].answered, c[1].declined), ("physics.contact.commit.stranded", 0, 2));
        let names: Vec<String> = physics_arms().into_iter().map(|a| a.name).collect();
        assert!(names.ends_with(&c.iter().map(|a| a.name.clone()).collect::<Vec<_>>()));
    }

    #[test]
    fn the_switch_reads_from_the_features() {
        let r = read(&Switches::default());
        assert!(r.subsystems[0].on, "physics");
        assert!(r.subsystems[3].on, "collision");
    }

    #[test]
    fn a_mismatch_clears_clean_and_a_match_sets_it() {
        let switch = || "impl.sim.native.x".to_owned();
        let clean = verdict("x", switch(), true, vec![arm("a", 5, 0), arm("b", 0, 0)]);
        assert!(clean.clean);
        let dirty = verdict("x", switch(), true, vec![arm("a", 5, 0), arm("b", 3, 1)]);
        assert!(!dirty.clean);
        assert!(!verdict("x", switch(), true, vec![arm("a", 0, 0)]).clean);
    }

    #[test]
    fn sources_map_onto_the_arm_fields() {
        let o = objects_wire(objects::Status { answered: 7, ported_kind: 2, ported_float: 1 });
        assert_eq!((o.checked, o.answered, o.declined), (0, 10, 0));
        let f = function_wire(function::Status {
            checked: 8,
            matched: 8,
            mismatched: 0,
            answered: 5,
            declined: [1, 2, 3, 0, 0, 1],
            dropped: 2,
        });
        assert_eq!((f.name.as_str(), f.checked, f.answered, f.declined), ("objects.function", 8, 5, 9));
        let body = walk::Stats {
            native: 3,
            ..Default::default()
        };
        let seg = manager::Stats {
            matched: 5,
            differed: 1,
            answered: 9,
            ..Default::default()
        };
        let arms = anim_wire(&body, vec![(0x10100, seg)]);
        assert_eq!((arms[0].checked, arms[0].answered, arms[0].declined), (0, 3, 0));
        assert_eq!(arms[1].name, "anim.manager.00010100");
        assert_eq!((arms[1].checked, arms[1].mismatched, arms[1].declined, arms[1].answered), (6, 1, 0, 9));
        let mut stats = world::Stats::default();
        stats.vector.matched = 2;
        stats.ray.mismatched = 1;
        let c = collision_arms(&stats);
        assert_eq!(c.len(), 7);
        assert_eq!((c[0].checked, c[6].checked, c[6].mismatched), (2, 1, 1));
        let w = walk_wire(vec![native_walk::Stats { entry: 0xbd090, segments: 4, refused: [2], ..Default::default() }]);
        assert_eq!(w[0].name, "objects.walk.000bd090");
        assert_eq!((w[0].checked, w[0].mismatched, w[0].answered, w[0].declined), (0, 0, 4, 2));
        let e = effects_parts(EffectParts {
            returned: 4,
            other: 2,
            damage: 3,
            object: 9,
            decal: 5,
            decal_gated: 1,
            decal_made: 3,
            decal_empty: 1,
            ..EffectParts::default()
        });
        let names: Vec<&str> = e.arms.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "effects.damage",
                "effects.object",
                "effects.sound",
                "effects.character",
                "effects.coln",
                "effects.decal",
                "effects.decal.gated",
                "effects.decal.made",
                "effects.decal.empty",
                "effects.light",
                "effects.parts"
            ]
        );
        assert_eq!(e.arms[5].answered, 5);
        assert_eq!((e.arms[6].answered, e.arms[7].answered, e.arms[8].answered), (1, 3, 1));
        assert_eq!((e.arms[0].checked, e.arms[0].answered, e.arms[0].declined), (0, 3, 0));
        assert_eq!((e.arms[1].answered, e.arms[10].answered, e.arms[10].declined), (9, 6, 0));
        assert!(!e.clean);
    }

    #[test]
    fn pools_name_each_array_and_count_its_refusals_as_declined() {
        use sim_effects::drops::Pool;
        let drops: Vec<(Pool, u64)> = Pool::ALL.iter().map(|&p| (p, u64::from(p == Pool::Light) * 3)).collect();
        let p = pools(&drops);
        let names: Vec<&str> = p.arms.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "pools.effect",
                "pools.effect_location",
                "pools.light",
                "pools.particle",
                "pools.particle_emitter",
                "pools.particle_system",
                "pools.particle_location"
            ]
        );
        assert_eq!((p.arms[2].declined, p.arms[2].answered, p.arms[0].declined), (3, 0, 0));
        assert!(p.on && p.switch.is_empty() && !p.clean);
        assert!(pools(&Pool::ALL.map(|p| (p, 0))).clean);
    }

    #[test]
    fn the_wire_shape_is_stable() {
        let v = serde_json::to_value(SimArms {
            subsystems: vec![verdict("objects", "impl.sim.native.objects".into(), true, vec![arm("a", 2, 0)])],
        })
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"subsystems": [{
                "name": "objects", "switch": "impl.sim.native.objects", "on": true, "clean": true,
                "arms": [{"name": "a", "checked": 2, "matched": 2, "mismatched": 0, "answered": 0, "declined": 0}]
            }]})
        );
    }

    #[test]
    fn the_method_is_registered_and_answers_without_a_guest() {
        use agent_proto::Object;
        let a = Agent::new();
        install(&a);
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        let conn = a.connect(tx);
        struct NoGuest;
        impl crate::Reader for NoGuest {
            fn status(&mut self) -> crate::GameStatus {
                crate::GameStatus::default()
            }
            fn objects(&mut self) -> Result<Vec<Object>, String> {
                Ok(Vec::new())
            }
        }
        a.submit(conn, r#"{"jsonrpc":"2.0","id":1,"method":"session.methods"}"#);
        a.between_slices(&mut NoGuest, 0);
        let line = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(line.contains("sim.arms"), "{line}");
        a.submit(conn, r#"{"jsonrpc":"2.0","id":2,"method":"sim.arms"}"#);
        a.between_slices(&mut NoGuest, 0);
        let line = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        let reply: serde_json::Value = serde_json::from_str(&line).unwrap();
        let arms: SimArms = serde_json::from_value(reply["result"].clone()).unwrap();
        assert_eq!(arms.subsystems.len(), 8);
    }
}
