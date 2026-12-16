use super::*;
use crate::brain::Me;
use crate::los::Walls;
use crate::nav::{Edge, NavMesh, Poly};

const X: Vec3 = [1.0, 0.0, 0.0];

fn me(at: Vec3, aim: Vec3) -> Option<Me> {
    Some(Me {
        position: at,
        aim,
        team: 0,
        ..Me::default()
    })
}
fn enemy(id: u32, at: Vec3) -> Seen {
    Seen {
        id,
        position: at,
        team: 1,
    }
}
fn look(
    m: &mut Mind,
    aim: Vec3,
    others: Vec<Seen>,
    tick: u32,
    map: Option<&MapData>,
) -> HostPadState {
    m.step(
        &Perception {
            quarry: Vec::new(),
            observations: Default::default(),
            me: me([0.0; 3], aim),
            others,
            teams: false,
            tick,
            pickups: vec![],
            objective: None,
            goals: Default::default(),
        },
        map,
    )
}

/// Two floor squares side by side (0..10 and 10..20 in X, 0..10 in Y).
fn floor() -> NavMesh {
    let a = Poly::new(vec![
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [10.0, 10.0, 0.0],
        [0.0, 10.0, 0.0],
    ]);
    let b = Poly::new(vec![
        [10.0, 0.0, 0.0],
        [20.0, 0.0, 0.0],
        [20.0, 10.0, 0.0],
        [10.0, 10.0, 0.0],
    ]);
    let (p, q) = ([10.0, 0.0, 0.0], [10.0, 10.0, 0.0]);
    NavMesh::new(
        vec![a, b],
        vec![
            Edge {
                from: 0,
                to: 1,
                a: p,
                b: q,
                kind: crate::nav::Kind::Walk,
            },
            Edge {
                from: 1,
                to: 0,
                a: p,
                b: q,
                kind: crate::nav::Kind::Walk,
            },
        ],
    )
}

#[test]
fn walking_replaces_a_route_for_a_changed_goal_off_phase() {
    let map = MapData {
        nav: floor(),
        ..Default::default()
    };
    let mut mind = Mind::new(Skill::Normal, 1);
    mind.slot = Some(5);
    let at = [5.0, 5.0, 0.0];
    let east = [14.0, 5.0, 0.0];
    let west = [2.0, 5.0, 0.0];
    let mut pad = HostPadState::default();

    let walk = mind.go(at, east, 1, Some(&map), &mut pad, &[]).unwrap();
    assert!(walk.walk[0] > 0.0);
    let walk = mind.go(at, west, 2, Some(&map), &mut pad, &[]).unwrap();
    assert!(walk.walk[0] < 0.0);
    assert_eq!(mind.follower.as_ref().and_then(Follower::goal), Some(west));
}

#[test]
fn direct_orders_keep_steering_inside_the_ordinary_stopping_radius() {
    use crate::brain::Order;
    let map = MapData {
        nav: floor(),
        ..Default::default()
    };
    let goal = [15.0, 5.0, 0.0];
    let p = Perception {
        me: me([14.8, 5.0, 0.0], X),
        tick: 1,
        ..Default::default()
    };
    for nav in [Some(&map), None] {
        for order in [Order::Go(goal), Order::GoUntilCleared(goal)] {
            let mut mind = Mind::new(Skill::Normal, 1);
            mind.decisions.set_order(Some(order));
            let pad = mind.step(&p, nav);
            assert_eq!(mind.doing, Doing::Play(Goal::Go(goal)));
            assert_eq!(pad.left_stick.1 > 0.0, order == Order::GoUntilCleared(goal));
        }
    }
}

#[test]
fn an_outside_hold_order_is_the_goal_and_plans_to_the_zone() {
    use crate::brain::Order;
    let map = MapData {
        nav: floor(),
        ..Default::default()
    };
    let zone = [15.0, 5.0, 0.0];
    let mut mind = Mind::new(Skill::Normal, 1);
    mind.decisions.set_order(Some(Order::Hold(zone, 1.0)));
    let p = Perception {
        quarry: Vec::new(),
        observations: Default::default(),
        me: me([2.0, 5.0, 0.0], X),
        others: vec![],
        teams: false,
        tick: 1,
        pickups: vec![],
        objective: None,
        goals: Default::default(),
    };
    let pad = mind.step(&p, Some(&map));
    assert_eq!(mind.doing, Doing::Play(Goal::Hold(zone, 1.0)));
    assert_eq!(
        mind.follower.as_ref().and_then(Follower::goal),
        Some(zone),
        "the order plans to the zone"
    );
    assert!(
        pad.left_stick.0.hypot(pad.left_stick.1) > 0.1,
        "walking to the zone: {pad:?}"
    );
}

#[test]
fn a_scripts_goal_for_its_team_is_the_objective_and_plans_to_the_site() {
    use crate::objective::script::{Aim, ScriptGoal, ScriptGoals};
    let map = MapData {
        nav: floor(),
        ..Default::default()
    };
    let site = [15.0, 5.0, 0.0];
    let goal = |team, aim| ScriptGoal {
        team,
        aim,
        zone: 10,
        at: site,
        yaw: 0.0,
        area: game_markers::Area::radius(3.0),
    };
    let mut mind = Mind::new(Skill::Normal, 1);
    let p = Perception {
        quarry: Vec::new(),
        observations: Default::default(),
        me: me([2.0, 5.0, 0.0], X),
        others: vec![],
        teams: true,
        tick: 1,
        pickups: vec![],
        objective: None,
        // Team 0 (the bot's) attacks the site; team 1 defends it.
        goals: ScriptGoals {
            me: 0,
            list: vec![goal(0, Aim::Attack), goal(1, Aim::Defend)],
        },
    };
    let pad = mind.step(&p, Some(&map));
    let middle = [15.0, 5.0, 0.5];
    assert_eq!(mind.doing, Doing::Play(Goal::Go(middle)));
    assert_eq!(mind.follower.as_ref().and_then(Follower::goal), Some(middle));
    assert!(pad.left_stick.0.hypot(pad.left_stick.1) > 0.1, "walking to the site: {pad:?}");
    // An outside order still comes first.
    mind.decisions.set_order(Some(crate::brain::Order::Hold([2.0, 5.0, 0.0], 1.0)));
    mind.step(&Perception { tick: 2, ..p }, Some(&map));
    assert_eq!(mind.doing, Doing::Play(Goal::Hold([2.0, 5.0, 0.0], 1.0)));
}

#[test]
fn freeing_the_order_plays_the_map_again() {
    use crate::brain::Order;
    let map = MapData {
        nav: floor(),
        ..Default::default()
    };
    let zone = [15.0, 5.0, 0.0];
    let mut mind = Mind::new(Skill::Normal, 1);
    let p = Perception {
        quarry: Vec::new(),
        observations: Default::default(),
        me: me([2.0, 5.0, 0.0], X),
        others: vec![],
        teams: false,
        tick: 1,
        pickups: vec![],
        objective: None,
        goals: Default::default(),
    };
    mind.decisions.set_order(Some(Order::Hold(zone, 1.0)));
    mind.step(&p, Some(&map));
    assert_eq!(mind.decisions.order(), Some(Order::Hold(zone, 1.0)));
    // `bot_free`: the order no longer asks anything.
    mind.decisions.set_order(None);
    let p = Perception { tick: 2, ..p };
    mind.step(&p, Some(&map));
    assert_ne!(mind.doing, Doing::Play(Goal::Hold(zone, 1.0)));
    assert!(mind.decisions.order().is_none());
}

/// A wall across X = 5 from Y -20 to 20, Z 0 to 3.
fn wall() -> Walls {
    let q = [
        [5.0, -20.0, 0.0],
        [5.0, 20.0, 0.0],
        [5.0, 20.0, 3.0],
        [5.0, -20.0, 3.0],
    ];
    Walls::from_polygons([&q[..]])
}

#[test]
fn the_skills_get_better_in_order() {
    let a: Vec<Aim> = Skill::ALL.iter().map(|s| s.aim()).collect();
    for w in a.windows(2) {
        assert!(w[1].reaction < w[0].reaction);
        assert!(w[1].error < w[0].error);
        assert!(w[1].lead > w[0].lead);
        assert!(w[1].fire_cone < w[0].fire_cone);
    }
    assert_eq!(Skill::parse(" Heroic "), Some(Skill::Heroic));
    assert_eq!(Skill::parse("hard"), None);
}

#[test]
fn a_wall_hides_an_enemy_and_so_does_its_back() {
    let map = MapData {
        places: Default::default(),
        nav: NavMesh::default(),
        walls: wall(),
    };
    let p = |aim, at| Perception {
        quarry: Vec::new(),
        observations: Default::default(),
        me: me([0.0, 0.0, 0.0], aim),
        others: vec![enemy(1, at)],
        teams: false,
        tick: 0,
        pickups: vec![],
        objective: None,
        goals: Default::default(),
    };
    assert_eq!(
        Mind::visible(&p(X, [8.0, 0.0, 0.0]), Some(&map)).len(),
        0,
        "behind the wall"
    );
    assert_eq!(Mind::visible(&p(X, [4.0, 0.0, 0.0]), Some(&map)).len(), 1);
    assert_eq!(
        Mind::visible(&p([-1.0, 0.0, 0.0], [4.0, 0.0, 0.0]), Some(&map)).len(),
        0,
        "behind the bot"
    );
    assert_eq!(
        Mind::visible(&p([-1.0, 0.0, 0.0], [2.0, 0.0, 0.0]), Some(&map)).len(),
        1,
        "but near"
    );
    assert_eq!(
        Mind::visible(&p(X, [8.0, 0.0, 0.0]), None).len(),
        1,
        "no map: no walls"
    );
}

#[test]
fn it_keeps_moving_and_starts_turning_before_it_may_fire() {
    for skill in Skill::ALL {
        let mut m = Mind::new(skill, 7);
        // Chasing a sighting dead ahead (no map: straight at it).
        m.last_seen = Some((9, [12.0, 0.0, 0.0], 0));
        for tick in 60..70 {
            let pad = look(&mut m, X, vec![], tick, None);
            assert_eq!(m.doing, Doing::Chase([12.0, 0.0, 0.0]), "{skill:?}");
            assert!(
                tick < 63 || pad.left_stick.1 > 0.5,
                "{skill:?} walks: {pad:?}"
            );
        }
        // Someone new off to the left, inside the 40° view: a fresh reaction.
        let at = [5.0, 3.0, 0.0];
        look(&mut m, X, vec![enemy(1, at)], 70, None);
        let (_, ready) = m.target.expect("noticed");
        let delay = ready - 70;
        assert!(
            (tactics::MIN_REACTION..=18).contains(&delay),
            "{skill:?} {delay}"
        );
        let mut turned = false;
        for tick in 71..ready {
            let pad = look(&mut m, X, vec![enemy(1, at)], tick, None);
            assert!(matches!(m.doing, Doing::Fight(1)));
            assert_eq!(pad.right_trigger, 0.0, "{skill:?} tick {tick}");
            assert!(!pad.buttons.contains(MELEE), "{skill:?} tick {tick}");
            // The feet keep the walk they had; the thumb turns left.
            assert!(
                pad.left_stick.0.hypot(pad.left_stick.1) > 0.5,
                "{skill:?} tick {tick}: {pad:?}"
            );
            assert!(pad.right_stick.0 <= 0.0, "{skill:?} tick {tick}: {pad:?}");
            turned |= pad.right_stick.0 < -0.05;
        }
        assert!(turned, "{skill:?}");
    }
}

#[test]
fn shot_from_behind_it_turns_to_the_shooter_within_ten_ticks() {
    for skill in Skill::ALL {
        let mut m = Mind::new(skill, 21);
        let mut aim = X;
        let p = |shield: f32, aim: Vec3, tick: u32| Perception {
            me: Some(Me {
                position: [0.0; 3],
                aim,
                shield,
                ..Me::default()
            }),
            observations: crate::brain::Observations {
                player: Some((0, 0)),
                ..Default::default()
            },
            tick,
            ..Perception::default()
        };
        // Behind and to the left, out of view; its own shots are not it.
        let own = ShotSound {
            at: [0.5, -0.5, EYE],
            tick: 10,
            shooter: Some(0),
        };
        let shot = ShotSound {
            at: [-6.0, 2.0, EYE],
            tick: 9,
            shooter: Some(4),
        };
        m.step_with_cues(&p(1.0, aim, 9), None, &[], &[]);
        // Hit once, at tick 10: the shield stays down after.
        for tick in 10..=20 {
            let pad = m.step_with_cues(&p(0.8, aim, tick), None, &[shot, own], &[]);
            assert!(!matches!(m.doing, Doing::Fight(_)));
            assert_eq!(pad.right_trigger, 0.0);
            if tick <= 12 {
                assert!(pad.right_stick.0 < -0.05, "{skill:?} tick {tick}: {pad:?}");
            }
            aim = crate::grenades::direction(
                aim[1].atan2(aim[0]) - turn_rate(pad.right_stick).0 / TICKS,
                0.0,
            );
        }
        let yaw = aim[1].atan2(aim[0]);
        assert!(yaw > 0.3, "{skill:?} turned left toward it: {yaw}");
        // A sighting now is an alert one.
        assert!(m.alert_until.is_some_and(|until| until > 20));
    }
}

#[test]
fn on_target_it_fires_and_off_target_it_does_not() {
    let mut m = Mind::new(Skill::Legendary, 3);
    look(&mut m, X, vec![enemy(1, [6.0, 0.0, 0.0])], 0, None);
    let on = look(&mut m, X, vec![enemy(1, [6.0, 0.0, 0.0])], 10, None);
    assert_eq!(on.right_trigger, 1.0);
    let mut m = Mind::new(Skill::Legendary, 3);
    let aim_away = [0.7, 0.7, 0.0];
    look(&mut m, aim_away, vec![enemy(1, [6.0, 0.0, 0.0])], 0, None);
    let off = look(&mut m, aim_away, vec![enemy(1, [6.0, 0.0, 0.0])], 10, None);
    assert_eq!(off.right_trigger, 0.0);
}

#[test]
fn it_holds_the_trigger_inside_the_band_and_bursts_past_it_from_normal() {
    // Weapon-blind: the band ends at 15, it fires to 18.75.
    let fire = |skill: Skill, at: f32| {
        let mut m = Mind::new(skill, 3);
        let fired: Vec<bool> = (0..120)
            .map(|t| look(&mut m, X, vec![enemy(1, [at, 0.0, 0.0])], t, None).right_trigger > 0.0)
            .collect();
        let start = fired.iter().position(|f| *f).expect("it fires");
        fired[start..].to_vec()
    };
    for skill in Skill::ALL {
        let close = fire(skill, 6.0);
        assert!(
            close.iter().all(|f| *f),
            "{skill:?} holds inside the band: {close:?}"
        );
    }
    // Past the band, easy still holds; normal bursts, its on time
    // stretched by a nameless bot's middling spray.
    let far = fire(Skill::Easy, 17.0);
    assert!(far.iter().all(|f| *f), "{far:?}");
    let far = fire(Skill::Normal, 17.0);
    let (on, _) = Skill::Normal.aim().burst.unwrap();
    let (on, _) = tactics::hold_pattern(17.0, 15.0, Some((on, 0)), tactics::spray(None)).unwrap();
    let burst = far.iter().take_while(|f| **f).count() as u32;
    assert!((on - 2..=on + 2).contains(&burst), "{far:?}");
    assert!(far.contains(&false) && far.iter().filter(|f| **f).count() > 2 * burst as usize);
}

#[test]
fn it_leads_a_moving_target_more_at_higher_skill() {
    let yaw_after = |skill: Skill| {
        let mut m = Mind::new(skill, 9);
        // Crossing left to right (toward -Y) at 10 wu a second, 15 away.
        for t in 0..=20u32 {
            let y = 2.0 - 10.0 * t as f32 / TICKS;
            look(&mut m, X, vec![enemy(1, [15.0, y, 0.0])], t, None);
        }
        m.tracks[&1].vel
    };
    let v = yaw_after(Skill::Heroic);
    assert!((v[1] + 10.0).abs() < 0.5, "{v:?}");
    let lead = |s: Skill| s.aim().lead;
    assert!(lead(Skill::Legendary) > lead(Skill::Easy));
}

#[test]
fn it_chases_where_it_last_saw_someone_then_forgets() {
    let mut m = Mind::new(Skill::Normal, 1);
    look(&mut m, X, vec![enemy(1, [6.0, 3.0, 0.0])], 0, None);
    let pad = look(&mut m, X, vec![], 5, None);
    assert_eq!(m.doing, Doing::Chase([6.0, 3.0, 0.0]));
    assert!(pad.left_stick.1 > 0.5, "walks there: {:?}", pad.left_stick);
    look(&mut m, X, vec![], 5 + MEMORY_TICKS + 1, None);
    assert_eq!(m.doing, Doing::Roam);
}

#[test]
fn public_death_replaces_the_last_sighting_with_a_fading_possible_spawn() {
    let mut m = Mind::new(Skill::Normal, 17);
    let mut map = MapData::default();
    let possible = [-12., 0., 0.];
    map.places.starts = vec![[10., 0., 0.], possible];
    look(&mut m, X, vec![enemy(1, [5., 0., 0.])], 0, Some(&map));
    let p = Perception {
        me: me([0.; 3], X),
        tick: 1,
        ..Default::default()
    };
    let death = crate::emote::Kill {
        seq: 1,
        tick: 1,
        attacker: Some(2),
        victim: 1,
        betrayal: false,
        at: None,
    };
    m.hear_deaths(&p, &[death], Some(&map));
    assert_eq!(m.last_seen, None);
    assert_eq!(m.search, Some((possible, 1)));
    let pad = m.step(&p, Some(&map));
    assert_eq!(m.doing, Doing::Support(possible));
    assert_eq!(pad.right_trigger, 0.);
    look(&mut m, X, vec![], 2 + MEMORY_TICKS, Some(&map));
    assert_eq!(m.doing, Doing::Roam);
}

#[test]
fn with_a_nav_mesh_it_roams_somewhere_it_can_reach() {
    let map = MapData {
        places: Default::default(),
        nav: floor(),
        walls: Walls::default(),
    };
    let mut m = Mind::new(Skill::Normal, 42);
    let p = Perception {
        quarry: Vec::new(),
        observations: Default::default(),
        me: me([1.0, 1.0, 0.0], X),
        others: vec![],
        teams: false,
        tick: 0,
        pickups: vec![],
        objective: None,
        goals: Default::default(),
    };
    let pad = m.step(&p, Some(&map));
    assert_eq!(m.doing, Doing::Roam);
    let g = m.goal.expect("a goal");
    assert!(g == map.nav.polys[0].center || g == map.nav.polys[1].center);
    let moving = pad.left_stick.0.abs() + pad.left_stick.1.abs();
    assert!(moving > 0.3, "{pad:?}");
}

#[test]
fn a_teammate_is_never_a_target() {
    let mut m = Mind::new(Skill::Legendary, 1);
    let p = Perception {
        quarry: Vec::new(),
        observations: Default::default(),
        me: me([0.0; 3], X),
        others: vec![Seen {
            id: 1,
            position: [3.0, 0.0, 0.0],
            team: 0,
        }],
        teams: true,
        tick: 0,
        pickups: vec![],
        objective: None,
        goals: Default::default(),
    };
    for t in 0..20 {
        let pad = m.step(
            &Perception {
                tick: t,
                ..p.clone()
            },
            None,
        );
        assert_eq!(pad.right_trigger, 0.0);
    }
    assert_eq!(m.doing, Doing::Roam);
}

#[test]
fn a_dead_bot_lets_go_of_everything() {
    let mut m = Mind::new(Skill::Normal, 1);
    look(&mut m, X, vec![enemy(1, [6.0, 0.0, 0.0])], 0, None);
    let pad = m.step(&Perception::default(), None);
    assert_eq!(pad, HostPadState::default());
    assert_eq!(m.doing, Doing::Idle);
}

#[test]
fn unknown_grenade_stock_never_pulls_the_left_trigger() {
    let mut m = Mind::new(Skill::Legendary, 5);
    for t in 0..(60 * 30u32) {
        let pad = look(&mut m, X, vec![enemy(1, [6.0, 0.0, 0.0])], t, None);
        assert_eq!(pad.left_trigger, 0.0);
    }
}

// ---- weapons (section 3.6) ----

use crate::arms::{Ammo, Arms, Gun, Pickup};

const RIFLE: u32 = 0xa001_0001;
const PISTOL: u32 = 0xa002_0002;

#[test]
fn navigation_only_uses_the_coop_mesh_and_ignores_combat_and_pickups() {
    use crate::brain::Order;
    let board = std::sync::Mutex::new(crate::radio::Radio::default());
    let make = || {
        let mut b = crate::Brain::new(Skill::Legendary, 42)
            .without_warmup()
            .with_tuning(crate::tuning::Tuning {
                perception_ticks: Some(0),
                motor_ticks: Some(0),
                button_sigma_ms: Some(0.0),
                ..Default::default()
            });
        b.epoch = crate::radio::lock(&board).epoch;
        b.mind.set_coop(Some(Default::default()));
        b
    };
    let map = MapData {
        nav: floor(),
        ..Default::default()
    };
    let mut walking = make();
    let mut fighting = make();
    let destination = [15.0, 5.0, 0.0];
    let actor = crate::firefight::ACTOR_ID_BASE;
    let mut p = Perception {
        me: Some(Me {
            position: [2.0, 5.0, 0.0],
            arms: Some(armed(rounds(36, 36), None)),
            ..Default::default()
        }),
        others: vec![enemy(actor, [8.0, 5.0, 0.0])],
        teams: true,
        tick: 1,
        ..Default::default()
    };
    walking.set_order(Some(Order::Go(destination)));
    walking.set_engage(false);
    fighting.play(&p, Some(&map), &[], &board);
    assert_eq!(fighting.mind.target.map(|t| t.0), Some(actor));
    p.pickups.push(Pickup {
        id: 10,
        position: [2.0, 5.2, 0.0],
        gun: Gun {
            def: PISTOL,
            ammo: rounds(36, 36),
            ..Default::default()
        },
    });
    for tick in 1..=12 {
        p.tick = tick;
        if tick == 4 {
            let me = p.me.as_mut().unwrap();
            me.shield = 0.0;
            me.arms = Some(armed(rounds(0, 0), None));
        }
        walking.set_engage(false);
        let pad = walking.play(&p, Some(&map), &[], &board);
        assert_eq!(walking.mind.target, None);
        assert_eq!(walking.mind.doing, Doing::Play(Goal::Go(destination)));
        assert_eq!(
            walking.mind.follower.as_ref().and_then(Follower::goal),
            Some(destination)
        );
        assert!(pad.left_stick.1 > 0.0, "{pad:?}");
        assert_eq!((pad.left_trigger, pad.right_trigger), (0.0, 0.0));
        assert_eq!(pad.buttons.bits(), 0);
        assert!(walking.mind.decisions.report.is_none());
    }
    // The caller can ask for a tighter arrival radius than the ordinary
    // navigator. Keep steering through the final 0.2 units in both modes.
    let mut closing = Perception {
        me: me([14.8, 5.0, 0.0], X),
        tick: 13,
        ..Default::default()
    };
    for nav in [Some(&map), None] {
        walking.mind.invalidate_routes();
        let pad = walking.play(&closing, nav, &[], &board);
        assert!(pad.left_stick.1 > 0.0, "short final approach: {pad:?}");
        closing.tick += 1;
    }
    // Changing mode on a live seat drops the previous tick's intent,
    // including a repeated sample for that same tick.
    fighting.set_engage(false);
    p.tick = 1;
    assert_eq!(
        fighting.play(&p, Some(&map), &[], &board),
        HostPadState::default()
    );
    assert_eq!(fighting.mind.target, None);
    fighting.set_engage(true);
    p.pickups.clear();
    p.me.as_mut().unwrap().arms = Some(armed(rounds(36, 36), None));
    p.tick = 13;
    fighting.play(&p, Some(&map), &[], &board);
    assert_eq!(fighting.mind.target.map(|t| t.0), Some(actor));
}

#[test]
fn navigation_only_survives_a_new_mind_and_waits_without_a_movement_order() {
    let board = std::sync::Mutex::new(crate::radio::Radio::default());
    let mut brain = crate::Brain::default().without_warmup();
    brain.set_engage(false);
    brain.reset_mind();
    brain.epoch = crate::radio::lock(&board).epoch;
    brain.set_order(Some(crate::brain::Order::Attack(1)));
    let mut p = Perception {
        me: Some(Me::default()),
        others: vec![enemy(1, [1.5, 0.0, 0.0])],
        ..Default::default()
    };
    for tick in 1..=45 {
        p.tick = tick;
        if tick == 20 {
            brain.set_order(None);
        }
        assert_eq!(brain.play(&p, None, &[], &board), HostPadState::default());
        assert_eq!(brain.mind.doing, Doing::Idle);
        assert!(brain.mind.target.is_none());
    }
}

fn rounds(loaded: i16, reserve: i16) -> Ammo {
    Ammo::Rounds {
        loaded,
        capacity: 36,
        reserve,
        reserve_max: 108,
    }
}
fn armed(held: Ammo, other: Option<Ammo>) -> Arms {
    Arms {
        held: Some(Gun {
            def: RIFLE,
            ammo: held,
            ..Default::default()
        }),
        other: other.map(|ammo| Gun {
            def: PISTOL,
            ammo,
            ..Default::default()
        }),
        grenades: [2, 0],
        ..Arms::default()
    }
}
/// A bot at `at` with these arms, aiming +X.
fn with(
    m: &mut Mind,
    at: Vec3,
    arms: Arms,
    others: Vec<Seen>,
    pickups: Vec<Pickup>,
    tick: u32,
) -> HostPadState {
    m.step(
        &Perception {
            quarry: Vec::new(),
            observations: Default::default(),
            me: Some(Me {
                position: at,
                aim: X,
                arms: Some(arms),
                ..Me::default()
            }),
            others,
            teams: false,
            tick,
            pickups,
            objective: None,
            goals: Default::default(),
        },
        None,
    )
}

#[test]
fn an_empty_magazine_is_reloaded_with_spaced_taps() {
    let mut m = Mind::new(Skill::Normal, 1);
    let a = armed(rounds(0, 40), None);
    let down: Vec<_> = (0..210)
        .map(|t| {
            with(&mut m, [0.0; 3], a, vec![], vec![], t)
                .buttons
                .contains(RELOAD)
        })
        .collect();
    assert_eq!(m.kit, Kit::Reload);
    let starts: Vec<_> = (1..down.len())
        .filter(|&i| !down[i - 1] && down[i])
        .collect();
    assert!(starts.len() >= 3, "{starts:?}");
    assert!((7..=11).contains(&starts[0]), "{starts:?}");
    for &i in starts.iter().take(3) {
        let hold = down[i..].iter().take_while(|d| **d).count();
        assert!((2..=4).contains(&hold), "tick {i}, {hold}");
    }
    for pair in starts.windows(2) {
        assert!(pair[1] - pair[0] >= RELOAD_COOLDOWN as usize, "{starts:?}");
    }
}

#[test]
fn a_low_magazine_waits_for_a_lull_to_reload() {
    let mut m = Mind::new(Skill::Normal, 1);
    let a = armed(rounds(5, 40), None);
    let foe = || vec![enemy(1, [6.0, 0.0, 0.0])];
    let pad = with(&mut m, [0.0; 3], a, foe(), vec![], 0);
    assert!(!pad.buttons.contains(RELOAD));
    assert_eq!(m.kit, Kit::Fine);
    // Gone from view: not calm yet...
    with(&mut m, [0.0; 3], a, vec![], vec![], 10);
    assert_eq!(m.kit, Kit::Fine);
    // ...then calm. It reaches for X after a short delay.
    let t = 10 + CALM_TICKS;
    let pad = with(&mut m, [0.0; 3], a, vec![], vec![], t);
    assert_eq!(m.kit, Kit::Reload);
    assert!(!pad.buttons.contains(RELOAD));
    assert!((t + 1..=t + 11).any(|t| {
        with(&mut m, [0.0; 3], a, vec![], vec![], t)
            .buttons
            .contains(RELOAD)
    }));
}

#[test]
fn a_dry_gun_switches_to_the_loaded_one() {
    let mut m = Mind::new(Skill::Normal, 1);
    let a = armed(rounds(0, 0), Some(Ammo::Battery(0.9)));
    let pad = with(
        &mut m,
        [0.0; 3],
        a,
        vec![enemy(1, [6.0, 0.0, 0.0])],
        vec![],
        0,
    );
    assert_eq!(m.kit, Kit::Switch);
    assert!(!pad.buttons.contains(SWITCH));
    assert!(!pad.buttons.contains(RELOAD));
    let first = (1..=11).find(|&t| {
        let pad = with(
            &mut m,
            [0.0; 3],
            a,
            vec![enemy(1, [6.0, 0.0, 0.0])],
            vec![],
            t,
        );
        assert!(!pad.buttons.contains(RELOAD), "{pad:?}");
        pad.buttons.contains(SWITCH)
    });
    assert!((7..=11).contains(&first.expect("switches after a delay")));
}

#[test]
fn with_nothing_to_shoot_it_runs_in_and_melees() {
    let mut m = Mind::new(Skill::Legendary, 1);
    let a = armed(rounds(0, 0), Some(Ammo::Battery(0.0)));
    let foe = |x| vec![enemy(1, [x, 0.0, 0.0])];
    with(&mut m, [0.0; 3], a, foe(2.0), vec![], 0);
    let pad = with(&mut m, [0.0; 3], a, foe(2.0), vec![], 20);
    assert_eq!(m.kit, Kit::Melee);
    assert_eq!(pad.right_trigger, 0.0, "nothing to fire");
    assert!(pad.left_stick.1 > 0.9, "straight in: {:?}", pad.left_stick);
    // In reach: melee after reaching for the button.
    let pad = with(&mut m, [0.0; 3], a, foe(1.0), vec![], 40);
    assert!(!pad.buttons.contains(MELEE));
    let first = (41..=45).find(|&t| {
        with(&mut m, [0.0; 3], a, foe(1.0), vec![], t)
            .buttons
            .contains(MELEE)
    });
    assert!((42..=45).contains(&first.expect("swings")));
}

#[test]
fn with_both_dry_it_goes_for_a_gun_and_takes_it() {
    let mut m = Mind::new(Skill::Normal, 1);
    let a = armed(rounds(0, 0), None);
    let smg = Pickup {
        id: 77,
        position: [5.0, 0.0, 0.0],
        gun: Gun {
            def: 0xa003_0003,
            ammo: rounds(36, 36),
            ..Default::default()
        },
    };
    let pad = with(&mut m, [0.0; 3], a, vec![], vec![smg], 0);
    assert_eq!(m.doing, Doing::Rearm(smg.position));
    assert!(
        (0.3..=0.5).contains(&pad.left_stick.1),
        "starts toward it: {pad:?}"
    );
    assert!(!pad.buttons.contains(RELOAD));
    // On it: holds the action button...
    let on = [5.0, 0.1, 0.0];
    for t in 1..TAKE_TICKS {
        assert!(
            with(&mut m, on, a, vec![], vec![smg], t)
                .buttons
                .contains(RELOAD),
            "tick {t}"
        );
    }
    // ...and when it does not come, gives it up for another.
    let pad = with(&mut m, on, a, vec![], vec![smg], TAKE_TICKS + 1);
    assert!(!pad.buttons.contains(RELOAD));
    assert!(m.stuck.blocked(smg.position, TAKE_TICKS + 1));
    with(&mut m, on, a, vec![], vec![smg], TAKE_TICKS + 2);
    assert_ne!(m.doing, Doing::Rearm(smg.position));
}

#[test]
fn a_gun_of_the_same_kind_is_walked_over_not_held_on() {
    let mut m = Mind::new(Skill::Normal, 1);
    let a = armed(rounds(0, 0), None);
    let rifle = Pickup {
        id: 78,
        position: [5.0, 0.0, 0.0],
        gun: Gun {
            def: RIFLE,
            ammo: rounds(36, 36),
            ..Default::default()
        },
    };
    let pad = with(&mut m, [4.9, 0.0, 0.0], a, vec![], vec![rifle], 0);
    assert_eq!(m.doing, Doing::Rearm(rifle.position));
    assert!(!pad.buttons.contains(RELOAD));
}

#[test]
fn without_grenades_it_throws_none() {
    let mut m = Mind::new(Skill::Legendary, 5);
    let mut a = armed(rounds(36, 100), None);
    a.grenades = [0, 0];
    for t in 0..(60 * 30u32) {
        let pad = with(
            &mut m,
            [0.0; 3],
            a,
            vec![enemy(1, [6.0, 0.0, 0.0])],
            vec![],
            t,
        );
        assert_eq!(pad.left_trigger, 0.0, "tick {t}");
    }
}

#[test]
fn shields_down_it_backs_off_instead_of_chasing() {
    let mut m = Mind::new(Skill::Normal, 1);
    let p = |shield, others, tick| Perception {
        quarry: Vec::new(),
        observations: Default::default(),
        me: Some(Me {
            position: [0.0; 3],
            aim: X,
            shield,
            ..Me::default()
        }),
        others,
        teams: false,
        tick,
        pickups: vec![],
        objective: None,
        goals: Default::default(),
    };
    m.step(&p(1.0, vec![enemy(1, [6.0, 0.0, 0.0])], 0), None);
    let pad = m.step(&p(0.1, vec![], 5), None);
    assert_eq!(m.doing, Doing::Recover([6.0, 0.0, 0.0]));
    assert!(pad.left_stick.1 < -0.5, "backs away: {:?}", pad.left_stick);
    // Still low (over the line, under the way back): still recovering.
    m.step(&p(0.5, vec![], 10), None);
    assert!(matches!(m.doing, Doing::Recover(_)));
    // Back up: the chase goes on.
    m.step(&p(1.0, vec![], 15), None);
    assert_eq!(m.doing, Doing::Chase([6.0, 0.0, 0.0]));
}

/// A handicap or the variant's shields make the full shield less than 1:
/// the shield thresholds read a fraction of it, so a full quarter shield
/// is not "shields down" for ever.
#[test]
fn shields_down_is_a_fraction_of_the_full_shield() {
    let mut m = Mind::new(Skill::Normal, 1);
    let p = |shield, others, tick| Perception {
        me: Some(Me {
            position: [0.0; 3],
            aim: X,
            shield,
            shield_full: 0.25,
            ..Me::default()
        }),
        others,
        tick,
        ..Perception::default()
    };
    m.step(&p(0.25, vec![enemy(1, [6.0, 0.0, 0.0])], 0), None);
    m.step(&p(0.25, vec![], 5), None);
    assert_eq!(m.doing, Doing::Chase([6.0, 0.0, 0.0]), "full at a quarter");
    assert!(!m.recovering);
    // A fifth of its full shield is down.
    m.step(&p(0.05, vec![], 15), None);
    assert_eq!(m.doing, Doing::Recover([6.0, 0.0, 0.0]));
    // Back to 0.9 of full: the chase goes on.
    m.step(&p(0.23, vec![], 20), None);
    assert_eq!(m.doing, Doing::Chase([6.0, 0.0, 0.0]));
}

/// With no shields the body's vitality stands in: never "recovering" at
/// full health, backing off when hurt.
#[test]
fn without_shields_it_backs_off_on_health_alone() {
    let mut m = Mind::new(Skill::Normal, 1);
    let p = |health, others, tick| Perception {
        me: Some(Me {
            position: [0.0; 3],
            aim: X,
            shield: 0.0,
            health,
            shield_full: 0.0,
            ..Me::default()
        }),
        others,
        tick,
        ..Perception::default()
    };
    m.step(&p(1.0, vec![enemy(1, [6.0, 0.0, 0.0])], 0), None);
    m.step(&p(1.0, vec![], 5), None);
    assert_eq!(m.doing, Doing::Chase([6.0, 0.0, 0.0]), "no shields is not shields down");
    m.step(&p(0.1, vec![], 10), None);
    assert_eq!(m.doing, Doing::Recover([6.0, 0.0, 0.0]));
    m.step(&p(1.0, vec![], 15), None);
    assert_eq!(m.doing, Doing::Chase([6.0, 0.0, 0.0]));
}

#[test]
fn relative_shield_scales_by_the_full_shield_and_keeps_an_overshield() {
    let me = |shield, health, shield_full| Me { shield, health, shield_full, ..Me::default() };
    assert_eq!(relative_shield(me(0.25, 1.0, 0.25)).shield, 1.0);
    assert_eq!(relative_shield(me(0.125, 1.0, 0.25)).shield, 0.5);
    assert_eq!(relative_shield(me(0.5, 1.0, 1.0)).shield, 0.5);
    // Overshields: full is the normal shield, the extra stays over 1.
    assert_eq!(relative_shield(me(2.0, 1.0, 3.0)).shield, 2.0);
    assert_eq!(relative_shield(me(0.0, 0.4, 0.0)).shield, 0.4);
}

// ---- getting unstuck (section 3.2) ----

#[test]
fn a_bot_against_a_wall_sidesteps_jumps_then_gives_up_the_chase() {
    let mut m = Mind::new(Skill::Normal, 1);
    // It saw someone at (13, 0) (out of grenade range), then lost them;
    // it cannot move.
    look(&mut m, X, vec![enemy(1, [13.0, 0.0, 0.0])], 0, None);
    let mut log = Vec::new();
    for t in 1..=(4 * crate::stuck::WINDOW + 2) {
        let pad = look(&mut m, X, vec![], t, None);
        log.push((t, pad, m.doing));
    }
    let w = crate::stuck::WINDOW;
    let at = |t: u32| log.iter().find(|l| l.0 == t).unwrap();
    // Walking at first.
    assert!(at(3).1.left_stick.1 > 0.9);
    // A sidestep: sideways and back after a few ticks, still facing the way.
    let side = at(w + 4).1;
    assert!(side.left_stick.0.abs() > 0.5, "{:?}", side.left_stick);
    assert!(side.left_stick.1 < 0.0, "{:?}", side.left_stick);
    assert!(
        side.right_stick.0.abs() < 0.05,
        "keeps facing: {:?}",
        side.right_stick
    );
    // A jump, then a crouch-jump.
    assert!(at(2 * w + 1).1.buttons.contains(JUMP));
    assert!(at(3 * w + 1).1.buttons.contains(JUMP));
    assert!(at(4 * w - 1).1.buttons.contains(CROUCH));
    // Then it gives up on that point: no more chase.
    assert_eq!(m.stuck.repaths, 1);
    assert_eq!(m.doing, Doing::Roam);
    assert!(m.stuck.blocked([13.0, 0.0, 0.0], 4 * w + 1));
    assert_eq!(at(4 * w + 1).2, Doing::Chase([13.0, 0.0, 0.0]));
}

#[test]
fn a_bot_that_gets_free_walks_on() {
    let mut m = Mind::new(Skill::Normal, 1);
    look(&mut m, X, vec![enemy(1, [13.0, 0.0, 0.0])], 0, None);
    let w = crate::stuck::WINDOW;
    for t in 1..=(w + 2) {
        look(&mut m, X, vec![], t, None);
    }
    assert_eq!(m.stuck.level, crate::stuck::Level::Sidestep);
    // Moved on toward it: walking straight again.
    let pad = m.step(
        &Perception {
            quarry: Vec::new(),
            observations: Default::default(),
            me: me([1.0, 0.0, 0.0], X),
            others: vec![],
            teams: false,
            tick: w + 3,
            pickups: vec![],
            objective: None,
            goals: Default::default(),
        },
        None,
    );
    assert_eq!(m.stuck.level, crate::stuck::Level::Moving);
    let still = look(&mut m, X, vec![], w + 6, None);
    assert!(
        still.left_stick.1 > 0.8,
        "returns to the path: {pad:?} then {still:?}"
    );
}

/// The ring of four squares: from the first to the far corner, by the
/// east square unless that way is blacklisted.
fn ring_map() -> MapData {
    let sq = |x: f32, y: f32| {
        Poly::new(vec![
            [x, y, 0.0],
            [x + 2.0, y, 0.0],
            [x + 2.0, y + 2.0, 0.0],
            [x, y + 2.0, 0.0],
        ])
    };
    let mut edges = Vec::new();
    for (f, t, a, b) in [
        (0, 1, [2.0, 0.0, 0.0], [2.0, 2.0, 0.0]),
        (0, 2, [0.0, 2.0, 0.0], [2.0, 2.0, 0.0]),
        (1, 3, [2.0, 2.0, 0.0], [4.0, 2.0, 0.0]),
        (2, 3, [2.0, 2.0, 0.0], [2.0, 4.0, 0.0]),
    ] {
        for (f, t) in [(f, t), (t, f)] {
            edges.push(Edge {
                from: f,
                to: t,
                a,
                b,
                kind: crate::nav::Kind::Walk,
            });
        }
    }
    MapData {
        places: Default::default(),
        nav: NavMesh::new(
            vec![sq(0.0, 0.0), sq(2.0, 0.0), sq(0.0, 2.0), sq(2.0, 2.0)],
            edges,
        ),
        walls: Walls::default(),
    }
}

#[test]
fn with_a_nav_mesh_a_path_goes_around_where_it_got_stuck() {
    let map = ring_map();
    let mut m = Mind::new(Skill::Normal, 1);
    // Stuck east of the start: the portal into the east square is out.
    m.stuck.blacklist([2.0, 1.0, 0.0], 0);
    let mut pad = HostPadState::default();
    let wp = m
        .go(
            [1.0, 0.5, 0.0],
            [3.5, 3.5, 0.0],
            1,
            Some(&map),
            &mut pad,
            &[],
        )
        .expect("a way");
    let f = m.follower.as_ref().unwrap();
    assert!(
        f.path
            .iter()
            .all(|w| w.at[0] <= 2.0 + 1e-4 || w.at[1] >= 2.0 - 1e-4),
        "{:?}",
        f.path
    );
    // North first.
    assert!(wp.face[1] > wp.face[0].abs(), "{wp:?}");
}

#[test]
fn a_bot_pinned_on_its_way_plans_round_where_it_could_not_pass() {
    // Pinned short of the east portal, walking straight at the goal: the
    // waypoint is the goal itself, so blacklisting it alone leaves the
    // same way open. The point just ahead of the bot closes the portal.
    let map = ring_map();
    let mut m = Mind::new(Skill::Normal, 1);
    let (at, goal) = ([1.6, 0.4, 0.0], [3.5, 3.5, 0.0]);
    let east = |p: &[crate::nav::Waypoint]| {
        p.iter()
            .any(|w| w.at[0] > 2.0 + 1e-4 && w.at[1] < 2.0 - 1e-4)
    };
    let mut before = None;
    let mut after = None;
    for t in 1..=(crate::stuck::PEN_TICKS - 1) {
        let mut pad = HostPadState::default();
        let _ = m.go(at, goal, t, Some(&map), &mut pad, &[]);
        let Some(f) = m.follower.as_ref() else {
            continue;
        };
        if m.stuck.repaths == 0 {
            before.get_or_insert_with(|| (f.path.clone(), f.waypoint()));
        } else if after.is_none() {
            after = Some(f.path.clone());
        }
    }
    let (path, waypoint) = before.expect("a first way");
    assert!(east(&path) || path.len() == 1, "{path:?}");
    assert_eq!(waypoint, Some(goal), "straight at the goal: {path:?}");
    assert_eq!(m.stuck.repaths, 1);
    let path = after.expect("a new way after the repath");
    assert!(!east(&path) && path.len() > 1, "round by the north: {path:?}");
}

// ---- movement (section 3.2: corners, footing, roaming) ----

#[test]
fn roaming_goes_where_it_last_saw_an_enemy() {
    let map = MapData {
        places: Default::default(),
        nav: floor(),
        walls: Walls::default(),
    };
    let mut m = Mind::new(Skill::Legendary, 5);
    let p = |others, tick| Perception {
        quarry: Vec::new(),
        observations: Default::default(),
        me: me([2.0, 5.0, 0.0], X),
        others,
        teams: false,
        tick,
        pickups: vec![],
        objective: None,
        goals: Default::default(),
    };
    m.step(&p(vec![enemy(1, [17.0, 5.0, 0.0])], 0), Some(&map));
    // Long after the chase is forgotten, it roams back there.
    m.step(&p(vec![], MEMORY_TICKS + 100), Some(&map));
    assert_eq!(m.doing, Doing::Roam);
    assert_eq!(m.goal, Some([17.0, 5.0, 0.0]));
}

#[test]
fn it_chases_someone_last_seen_in_the_air() {
    // Seen mid-jump, 2.5 over the floor: the chase goes to the floor under
    // that point instead of giving up for want of a path.
    let map = MapData {
        places: Default::default(),
        nav: floor(),
        walls: Walls::default(),
    };
    let mut m = Mind::new(Skill::Normal, 1);
    let p = |others, tick| Perception {
        quarry: Vec::new(),
        observations: Default::default(),
        me: me([2.0, 5.0, 0.0], X),
        others,
        teams: false,
        tick,
        pickups: vec![],
        objective: None,
        goals: Default::default(),
    };
    let air = [14.0, 5.0, 2.5];
    m.step(&p(vec![enemy(1, air)], 0), Some(&map));
    for t in 5..8 {
        let pad = m.step(&p(vec![], t), Some(&map));
        assert_eq!(m.doing, Doing::Chase(air), "tick {t}");
        assert!(pad.left_stick.1 > 0.5, "tick {t}: {pad:?}");
    }
}

#[test]
fn fighting_on_a_narrow_bridge_it_does_not_strafe_off() {
    let map = bridge_map();
    let mut m = Mind::new(Skill::Legendary, 2);
    let mut walked = 0;
    for t in 0..120 {
        let pad = m.step(
            &Perception {
                quarry: Vec::new(),
                observations: Default::default(),
                me: me([0.0, 0.0, 2.0], X),
                others: vec![enemy(1, [6.0, 0.0, 2.0])],
                teams: false,
                tick: t,
                pickups: vec![],
                objective: None,
                goals: Default::default(),
            },
            Some(&map),
        );
        assert!(matches!(m.doing, Doing::Fight(1)));
        assert!(pad.left_stick.0.abs() < 0.05, "tick {t}: {pad:?}");
        if pad.left_stick.1.abs() > 0.5 {
            walked += 1;
        }
    }
    // Not frozen either: it steps along the bridge instead.
    assert!(walked > 60, "{walked}");
}

/// A bridge 0.8 wide along X at height 2, over a pit floor at 0.
fn bridge_map() -> MapData {
    let quad = |x0: f32, y0: f32, x1: f32, y1: f32, z: f32| {
        Poly::new(vec![[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]])
    };
    MapData {
        places: Default::default(),
        nav: NavMesh::new(
            vec![
                quad(-20.0, -0.4, 20.0, 0.4, 2.0),
                quad(-20.0, -20.0, 20.0, 20.0, 0.0),
            ],
            vec![],
        ),
        walls: Walls::default(),
    }
}

#[test]
fn stuck_on_a_bridge_it_never_sidesteps_off() {
    let map = bridge_map();
    let mut m = Mind::new(Skill::Normal, 1);
    m.slot = Some(5);
    let at = [0.0, 0.0, 2.0];
    let goal = [8.0, 0.0, 2.0];
    let w = crate::stuck::WINDOW;
    // It never moves, so the stuck machine escalates: sidestep, jump,
    // crouch-jump, repath. None of them may leave the bridge.
    for t in 1..=(4 * w + 2) {
        let mut pad = HostPadState::default();
        if let Some(walk) = m.go(at, goal, t, Some(&map), &mut pad, &[]) {
            assert!(walk.walk[1].abs() < 0.05, "tick {t}: {walk:?}");
        }
    }
    assert_eq!(m.stuck.repaths, 1);
}

#[test]
fn a_body_beside_the_path_never_turns_the_walk_off_a_bridge() {
    let map = bridge_map();
    let mut m = Mind::new(Skill::Normal, 1);
    let mut pad = HostPadState::default();
    let bodies = [[0.5, 0.15, 2.0]];
    let walk = m
        .go(
            [0.0, 0.0, 2.0],
            [8.0, 0.0, 2.0],
            1,
            Some(&map),
            &mut pad,
            &bodies,
        )
        .unwrap();
    assert!(walk.walk[0] > 0.5 && walk.walk[1].abs() < 0.05, "{walk:?}");
}

#[test]
fn a_bot_pushed_off_its_route_does_not_walk_or_hop_over_a_gap() {
    let mut map = bridge_map();
    let mut polys = map.nav.polys;
    polys.push(Poly::new(vec![
        [22.0, -2.0, 2.0],
        [28.0, -2.0, 2.0],
        [28.0, 2.0, 2.0],
        [22.0, 2.0, 2.0],
    ]));
    map.nav = NavMesh::new(polys, vec![]);
    let mut m = Mind::new(Skill::Normal, 1);
    let goal = [26.0, 0.0, 2.0];
    let mut pad = HostPadState::default();
    m.go([23.0, 0.0, 2.0], goal, 1, Some(&map), &mut pad, &[])
        .unwrap();

    // The original waypoint is still on the other platform. Both the
    // follower and the stuck machine request hops after waiting here.
    let at = [19.6, 0.0, 2.0];
    for t in 2..=2 * crate::stuck::WINDOW + 2 {
        let mut pad = HostPadState::default();
        let walk = m.go(at, goal, t, Some(&map), &mut pad, &[]).unwrap();
        assert_eq!(walk.walk, [0.0; 2], "tick {t}: {walk:?}");
        assert!(!pad.buttons.contains(JUMP), "tick {t}");
    }
    assert_eq!(m.stuck.level, crate::stuck::Level::Jump);
}

#[test]
fn an_off_mesh_start_can_walk_to_its_snapped_waypoint() {
    let map = MapData {
        places: Default::default(),
        nav: floor(),
        walls: Walls::default(),
    };
    let mut m = Mind::new(Skill::Normal, 1);
    let mut pad = HostPadState::default();
    let walk = m
        .go(
            [-1.5, 5.0, 0.0],
            [5.0, 5.0, 0.0],
            1,
            Some(&map),
            &mut pad,
            &[],
        )
        .unwrap();
    assert!(walk.walk[0] > 0.5, "{walk:?}");
}

#[test]
fn a_planned_drop_off_a_ledge_is_still_walked_off() {
    let quad = |x0: f32, y0: f32, x1: f32, y1: f32, z: f32| {
        Poly::new(vec![[x0, y0, z], [x1, y0, z], [x1, y1, z], [x0, y1, z]])
    };
    let map = MapData {
        places: Default::default(),
        nav: NavMesh::new(
            vec![
                quad(0.0, 0.0, 4.0, 4.0, 1.2),
                quad(4.0, 0.0, 8.0, 4.0, 0.0),
            ],
            vec![Edge {
                from: 0,
                to: 1,
                a: [4.0, 0.0, 1.2],
                b: [4.0, 4.0, 1.2],
                kind: crate::nav::Kind::Drop,
            }],
        ),
        walls: Walls::default(),
    };
    let goal = [7.0, 2.0, 0.0];
    let mut m = Mind::new(Skill::Normal, 1);
    let mut pad = HostPadState::default();
    // Walking to the edge point: the footing check looks no farther than
    // the waypoint, so the edge ahead is fine.
    let walk = m
        .go([3.6, 2.0, 1.2], goal, 1, Some(&map), &mut pad, &[])
        .unwrap();
    assert!(walk.walk[0] > 0.5, "{walk:?}");
    // At the edge the path steps off on purpose: never held back.
    let mut pad = HostPadState::default();
    let walk = m
        .go([3.9, 2.0, 1.2], goal, 2, Some(&map), &mut pad, &[])
        .unwrap();
    assert!(walk.walk[0] > 0.5, "{walk:?}");
}

// ---- objectives (section 3.7) ----

use crate::objective::{Game, Item, Objective, Spot, kind};

const HOME: Vec3 = [2.0, 5.0, 0.0];

/// CTF with our (red, team 0) flag spawn at [`HOME`] and the blue flag
/// carried by `carrier`.
fn carrying(carrier: Option<u32>, at: Vec3) -> Objective {
    Objective {
        state: Default::default(),
        game: Game::Ctf,
        me: 1,
        items: vec![Item {
            id: 0xe000_0101,
            team: 1,
            position: at,
            carrier,
        }],
        spots: vec![Spot {
            kind: kind::CTF_SPAWN,
            team: Some(0),
            position: HOME,
        }],
        hill: None,
    }
}

fn play(
    m: &mut Mind,
    at: Vec3,
    aim: Vec3,
    me: Me,
    others: Vec<Seen>,
    objective: Objective,
    tick: u32,
    map: Option<&MapData>,
) -> HostPadState {
    m.step(
        &Perception {
            quarry: Vec::new(),
            observations: Default::default(),
            me: Some(Me {
                position: at,
                aim,
                ..me
            }),
            others,
            teams: true,
            tick,
            pickups: vec![],
            objective: Some(objective),
            goals: Default::default(),
        },
        map,
    )
}

#[test]
fn the_flag_carrier_walks_home_along_the_nav_mesh() {
    let map = MapData {
        places: Default::default(),
        nav: floor(),
        walls: Walls::default(),
    };
    let mut m = Mind::new(Skill::Normal, 7);
    let (mut at, mut yaw) = ([18.0f32, 5.0, 0.0], 0.0f32);
    let mut reached = None;
    for t in 0..900 {
        let aim = [yaw.cos(), yaw.sin(), 0.0];
        let pad = play(
            &mut m,
            at,
            aim,
            Me::default(),
            vec![],
            carrying(Some(1), at),
            t,
            Some(&map),
        );
        assert_eq!(m.doing, Doing::Carry(HOME), "tick {t}");
        // Never a switch (it drops the flag) or a shot.
        assert!(!pad.buttons.contains(SWITCH), "tick {t}");
        assert_eq!(pad.right_trigger, 0.0);
        // The game's turning and walking, roughly.
        yaw -= pad.right_stick.0 * 0.15;
        let (c, s) = (yaw.cos(), yaw.sin());
        let (right, fwd) = pad.left_stick;
        at[0] += 0.15 * (fwd * c + right * s);
        at[1] += 0.15 * (fwd * s - right * c);
        if dist_xy(at, HOME) < 0.5 {
            reached = Some(t);
            break;
        }
    }
    assert!(reached.is_some(), "stopped at {at:?}");
}

#[test]
fn a_carrier_does_not_back_off_rearm_or_switch_and_melees_who_blocks_it() {
    // Dry arms (the flag in hand reads as not a gun), shields popped and
    // an enemy at arm's length: still home, meleeing.
    let me = Me {
        shield: 0.05,
        arms: Some(armed(Ammo::None, Some(rounds(30, 60)))),
        ..Me::default()
    };
    let enemy = Seen {
        id: 5,
        position: [9.0, 5.0, 0.0],
        team: 1,
    };
    let mut m = Mind::new(Skill::Legendary, 3);
    let mut melee = false;
    for t in 0..40 {
        let at = [10.0, 5.0, 0.0];
        let pad = play(
            &mut m,
            at,
            [-1.0, 0.0, 0.0],
            me,
            vec![enemy],
            carrying(Some(1), at),
            t,
            None,
        );
        assert_eq!(m.doing, Doing::Carry(HOME), "tick {t}");
        assert!(!pad.buttons.contains(SWITCH) && !pad.buttons.contains(RELOAD));
        assert_eq!(pad.right_trigger, 0.0);
        melee |= pad.buttons.contains(MELEE);
    }
    assert!(melee, "the blocker gets the flag");
    assert_eq!(m.kit, Kit::Fine);
}

#[test]
fn without_the_flag_a_dry_bot_still_rearms_first() {
    // The priorities hold for everyone but the carrier.
    let me = Me {
        arms: Some(armed(Ammo::None, None)),
        ..Me::default()
    };
    let gun = Pickup {
        id: 9,
        position: [5.0, 5.0, 0.0],
        gun: Gun {
            def: PISTOL,
            ammo: rounds(10, 10),
            ..Default::default()
        },
    };
    let mut m = Mind::new(Skill::Normal, 3);
    m.step(
        &Perception {
            quarry: Vec::new(),
            observations: Default::default(),
            me: Some(Me {
                position: [10.0, 5.0, 0.0],
                ..me
            }),
            others: vec![],
            teams: true,
            tick: 0,
            pickups: vec![gun],
            objective: Some(carrying(None, [40.0, 5.0, 0.0])),
            goals: Default::default(),
        },
        None,
    );
    assert_eq!(m.doing, Doing::Rearm([5.0, 5.0, 0.0]));
}

#[test]
fn the_objective_comes_before_chasing_and_roaming() {
    let mut m = Mind::new(Skill::Normal, 3);
    // Their flag lies at 40: alone, it attacks.
    play(
        &mut m,
        [10.0, 5.0, 0.0],
        X,
        Me::default(),
        vec![],
        carrying(None, [40.0, 5.0, 0.0]),
        0,
        None,
    );
    assert_eq!(m.doing, Doing::Play(Goal::Go([40.0, 5.0, 0.0])));
}

#[test]
fn the_ball_carrier_runs_from_the_nearest_enemy() {
    let mut m = Mind::new(Skill::Normal, 3);
    let ball = Objective {
        state: Default::default(),
        game: Game::Oddball,
        me: 1,
        items: vec![Item {
            id: 0xe000_0200,
            team: 0,
            position: [0.0; 3],
            carrier: Some(1),
        }],
        spots: vec![],
        hill: None,
    };
    let enemy = Seen {
        id: 5,
        position: [6.0, 0.0, 0.0],
        team: 1,
    };
    // Facing +X, the enemy ahead: it walks back (-X), not at them.
    let pad = play(
        &mut m,
        [0.0; 3],
        X,
        Me::default(),
        vec![enemy],
        ball.clone(),
        0,
        None,
    );
    assert_eq!(m.doing, Doing::Keep);
    assert!(pad.left_stick.1 < -0.3, "{pad:?}");
    assert_eq!(pad.right_trigger, 0.0);
    // Close up: melee with the ball.
    let mut melee = false;
    for t in 1..30 {
        let near = Seen {
            position: [0.8, 0.0, 0.0],
            ..enemy
        };
        let pad = play(
            &mut m,
            [0.0; 3],
            X,
            Me::default(),
            vec![near],
            ball.clone(),
            t,
            None,
        );
        melee |= pad.buttons.contains(MELEE);
    }
    assert!(melee);
}

#[test]
fn in_the_hill_it_stays_and_out_of_it_it_goes_there() {
    let hill = |c: Vec3| Objective {
        state: Default::default(),
        game: Game::Koth,
        me: 1,
        items: vec![],
        spots: vec![],
        hill: Some(crate::objective::Hill {
            corners: vec![
                [c[0] - 3.0, c[1] - 3.0, 0.0],
                [c[0] + 3.0, c[1] - 3.0, 0.0],
                [c[0] + 3.0, c[1] + 3.0, 0.0],
                [c[0] - 3.0, c[1] + 3.0, 0.0],
            ],
            ..Default::default()
        }),
    };
    let mut m = Mind::new(Skill::Normal, 3);
    // In it, near its centre: holds, standing.
    let pad = play(
        &mut m,
        [10.5, 10.0, 0.0],
        X,
        Me::default(),
        vec![],
        hill([10.0, 10.0, 0.0]),
        0,
        None,
    );
    assert!(
        matches!(m.doing, Doing::Play(Goal::Hold(..))),
        "{:?}",
        m.doing
    );
    assert_eq!(pad.left_stick, (0.0, 0.0));
    // The hill moves behind it: it turns back for it.
    let pad = play(
        &mut m,
        [10.5, 10.0, 0.0],
        X,
        Me::default(),
        vec![],
        hill([-20.0, 10.0, 0.0]),
        1,
        None,
    );
    assert_eq!(m.doing, Doing::Play(Goal::Go([-20.0, 10.0, 0.0])));
    assert!(
        (0.1..0.3).contains(&pad.right_stick.0.abs()),
        "starts to turn: {pad:?}"
    );
}

#[test]
fn occluded_positions_never_drive_the_stick_or_projectile_lead() {
    let map = MapData {
        places: Default::default(),
        nav: NavMesh::default(),
        walls: wall(),
    };
    let mut east = Mind::new(Skill::Legendary, 13);
    for tick in 0..=8 {
        look(
            &mut east,
            X,
            vec![enemy(7, [4.0, 0.0, 0.0])],
            tick,
            Some(&map),
        );
    }
    let mut west = east.clone();
    for tick in 9..20 {
        let east_pad = look(
            &mut east,
            X,
            vec![enemy(7, [6.0, 1.5, 0.0])],
            tick,
            Some(&map),
        );
        let west_pad = look(
            &mut west,
            X,
            vec![enemy(7, [6.0, -1.5, 0.0])],
            tick,
            Some(&map),
        );
        assert_eq!(east_pad, west_pad, "tick {tick}");
        assert_eq!(east_pad.right_trigger, 0.0);
        assert!(!east.tracks.contains_key(&7));
    }
    look(
        &mut east,
        X,
        vec![enemy(7, [4.0, 0.0, 0.0])],
        20,
        Some(&map),
    );
    assert_eq!(
        east.tracks[&7].vel, [0.0; 3],
        "no hidden sample enters the lead"
    );
}

#[test]
fn a_gunshot_can_turn_the_head_without_creating_a_target() {
    let mut m = Mind::new(Skill::Normal, 15);
    let report = [ShotSound {
        at: [0.0, 4.0, EYE],
        tick: 0,
        shooter: Some(3),
    }];
    let mut looked = false;
    let mut investigated = false;
    for tick in 0..26 {
        let p = Perception {
            me: me([0.0; 3], X),
            tick,
            ..Perception::default()
        };
        let pad = m.step_with_cues(&p, None, &report, &[]);
        assert_eq!((pad.left_trigger, pad.right_trigger), (0.0, 0.0));
        assert!(!matches!(m.doing, Doing::Fight(_)));
        assert!(m.target.is_none());
        if tick < 5 {
            assert_eq!(pad.right_stick, (0.0, 0.0));
            assert_eq!(pad.left_stick, (0.0, 0.0));
        }
        if let Doing::Support(at) = m.doing {
            assert!(looked, "the glance precedes the search");
            assert!(
                at[1] > at[0].abs(),
                "search along the heard bearing: {at:?}"
            );
            investigated |= pad.left_stick != (0.0, 0.0);
        }
        looked |= pad.right_stick.0 < -0.1;
    }
    assert!(looked);
    assert!(investigated);
}

#[test]
fn a_quiet_objective_approach_uses_partial_crouch_walk() {
    let start = [10.0, 5.0, 0.0];
    let flag = [11.4, 5.0, 0.0];
    let mut m = Mind::new(Skill::Normal, 3);
    let pad = play(
        &mut m,
        start,
        X,
        Me::default(),
        vec![],
        carrying(None, flag),
        0,
        None,
    );
    assert_eq!(m.doing, Doing::Play(Goal::Go(flag)));
    assert!(pad.buttons.contains(CROUCH));
    assert!(!pad.buttons.contains(JUMP));
    assert!((0.2..=0.55).contains(&pad.left_stick.1), "{pad:?}");
}

#[test]
fn duplicate_input_frames_reuse_the_same_simulation_tick_pad() {
    let mut a = Mind::new(Skill::Heroic, 42);
    let mut b = a.clone();
    for tick in 0..100 {
        let at = [6.0, (tick as f32 * 0.19).sin() * 3.0, 0.0];
        let expected = look(&mut a, X, vec![enemy(1, at)], tick, None);
        for _ in 0..3 {
            assert_eq!(look(&mut b, X, vec![enemy(1, at)], tick, None), expected);
        }
    }
}

/// Crouch jumps (a jump, then crouch once A is up) a lone bot does over
/// ten calm minutes with `setting`.
fn hops(setting: crate::glitches::Glitches) -> usize {
    let mut m = Mind::new(Skill::Legendary, 11);
    m.glitches = setting;
    let mut count = 0;
    let mut jumped = false;
    for tick in 0..10 * 60 * 30 {
        let pad = look(&mut m, X, vec![], tick, None);
        if pad.buttons.contains(JUMP) {
            jumped = true;
        } else if jumped && pad.buttons.contains(CROUCH) {
            count += 1;
            jumped = false;
        }
    }
    count
}

#[test]
fn glitches_off_never_shows_off_and_lots_crouch_jumps_often_when_calm() {
    use crate::glitches::Glitches;
    assert_eq!(hops(Glitches::Off), 0);
    let lots = hops(Glitches::Lots);
    assert!(lots >= 20, "{lots}");
    assert!(hops(Glitches::Some) < lots);
}

#[test]
fn glitches_run_only_fighting_or_roaming_on_foot() {
    use crate::glitches::{Glitches, Run, Trick, plan};
    // An allowlist: a vehicle's Mount, Drive and Ride (and anything else
    // added later) are never on it.
    let goal = crate::objective::Goal::Go([0.0; 3]);
    for (d, ok) in [
        (Doing::Fight(1), true),
        (Doing::Roam, true),
        (Doing::Idle, false),
        (Doing::Chase([1.0; 3]), false),
        (Doing::HoldAngle([1.0; 3]), false),
        (Doing::Support([1.0; 3]), false),
        (Doing::Supply([1.0; 3]), false),
        (Doing::Rearm([1.0; 3]), false),
        (Doing::Recover([1.0; 3]), false),
        (Doing::Carry([1.0; 3]), false),
        (Doing::Keep, false),
        (Doing::Play(goal), false),
        (Doing::Mount(100), false),
        (Doing::Drive(100), false),
        (Doing::Ride(100), false),
    ] {
        assert_eq!(glitch_doing(d), ok, "{d:?}");
    }
    // A show-off under way stops when the bot turns to something else.
    let hop = || Stunt::Hop(Run::new(plan(Trick::CrouchJump), 0));
    let mut m = Mind::new(Skill::Legendary, 4);
    m.glitches = Glitches::Lots;
    look(&mut m, X, vec![enemy(1, [6.0, 3.0, 0.0])], 0, None);
    m.stunt = Some(hop());
    look(&mut m, X, vec![], 5, None);
    assert_eq!(m.doing, Doing::HoldAngle([6.0, 3.0, 0.0]));
    assert!(m.stunt.is_none());
    // The hook a seat's pad calls stops both kinds.
    m.stunt = Some(hop());
    m.drop_glitches();
    assert!(m.stunt.is_none() && !m.combo.tricking());
    // In a seat `ride` makes the whole pad, and drops them first.
    m.stunt = Some(hop());
    let mut g = crate::vehicle::tests::ghost(100, [0.0; 3]);
    crate::vehicle::tests::sit(&mut g, 0, 0, 0);
    m.see_vehicles(crate::vehicle::Sight {
        riding: Some(crate::vehicle::Riding {
            vehicle: 100,
            seat: 0,
            role: crate::vehicle::SeatRole::Driver,
        }),
        vehicles: vec![g],
    });
    look(&mut m, X, vec![], 6, None);
    assert_eq!(m.doing, Doing::Drive(100));
    assert!(m.stunt.is_none() && !m.combo.tricking());
}

#[test]
fn temperament_showboats_attempt_risky_melee_but_still_reach_for_the_button() {
    let mut careful = Mind::new(Skill::Legendary, 1);
    careful.decisions.personality.showboating = 0.15;
    let mut showboat = careful.clone();
    showboat.decisions.personality.showboating = 0.9;
    let foe = || vec![enemy(1, [1.0, 0.0, 0.0])];
    let mut first = None;
    for tick in 0..30 {
        let pad = look(&mut showboat, X, foe(), tick, None);
        assert!(
            !look(&mut careful, X, foe(), tick, None)
                .buttons
                .contains(MELEE)
        );
        if pad.buttons.contains(MELEE) {
            first.get_or_insert(tick);
            assert_eq!(pad.right_trigger, 0.0);
        }
    }
    assert!((3..30).contains(&first.expect("showboat tries the melee")));
}

/// A strip of eight 10-unit squares end to end (0 to 80 in X, 0 to 10 in
/// Y): a large map's worth of polygons, all reachable from one another.
fn strip() -> NavMesh {
    let mut polys = Vec::new();
    let mut edges = Vec::new();
    for i in 0..8u32 {
        let x = i as f32 * 10.0;
        polys.push(Poly::new(vec![
            [x, 0.0, 0.0],
            [x + 10.0, 0.0, 0.0],
            [x + 10.0, 10.0, 0.0],
            [x, 10.0, 0.0],
        ]));
        if i > 0 {
            let (a, b) = ([x, 0.0, 0.0], [x, 10.0, 0.0]);
            for (from, to) in [(i - 1, i), (i, i - 1)] {
                edges.push(Edge {
                    from,
                    to,
                    a,
                    b,
                    kind: crate::nav::Kind::Walk,
                });
            }
        }
    }
    NavMesh::new(polys, edges)
}

/// With nobody in view and nothing heard, roaming is the only thing left,
/// and on a large map its random polygons spread the team out. A
/// teammate's radio call is the one piece of knowledge that says where a
/// fight is at any range, so it must become the roam goal (docs/game/
/// bots.md §3.2: "Legendary goes where the fight is").
#[test]
fn a_teammates_call_far_across_a_large_map_becomes_the_roam_goal() {
    let map = MapData {
        nav: strip(),
        ..MapData::default()
    };
    let contact = [75.0, 5.0, 0.0];
    for seed in 0..8u64 {
        let mut m = Mind::new(Skill::Legendary, seed);
        m.decisions.inbox = vec![crate::decisions::radio::Call {
            sender: 1,
            team: 0,
            target: 2,
            at: contact,
            tick: 90,
            help: false,
        }];
        m.step(
            &Perception {
                quarry: Vec::new(),
                observations: Default::default(),
                me: me([5.0, 5.0, 0.0], X),
                others: vec![],
                teams: true,
                tick: 91,
                pickups: vec![],
                objective: None,
                goals: Default::default(),
            },
            Some(&map),
        );
        assert_eq!(m.doing, Doing::Roam, "seed {seed}");
        assert_eq!(m.goal, Some(contact), "the call draws it, seed {seed}");
        assert!(
            m.roam.sightings.contains(&(contact, 90)),
            "kept as a sighting, seed {seed}"
        );
    }
}

/// The kill feed retires the bot's target and guesses at the respawn. On
/// a large map the walk there outlasts the search's short confidence
/// window, so the guess must also be a roam sighting or the hunt ends at
/// the window's edge (§3.2).
#[test]
fn a_killed_targets_respawn_guess_hunts_past_the_search_window() {
    let mut map = MapData {
        nav: strip(),
        ..MapData::default()
    };
    // Both spawns out of the bot's sight: the far one down the strip
    // behind it (aim -X), the near one at its own feet (always in
    // view). The far one is the guess.
    map.places.starts = vec![[5.0, 5.0, 0.0], [75.0, 5.0, 0.0]];
    let far = [75.0, 5.0, 0.0];
    let mut m = Mind::new(Skill::Legendary, 1);
    m.last_seen = Some((1, [5.0, 5.0, 0.0], 5));
    let p = Perception {
        quarry: Vec::new(),
        observations: Default::default(),
        me: me([5.0, 5.0, 0.0], [-1.0, 0.0, 0.0]),
        others: vec![],
        teams: true,
        tick: 5,
        pickups: vec![],
        objective: None,
        goals: Default::default(),
    };
    m.hear_deaths(
        &p,
        &[crate::emote::Kill {
            seq: 1,
            tick: 5,
            victim: 1,
            attacker: Some(0),
            betrayal: false,
            at: None,
        }],
        Some(&map),
    );
    assert_eq!(m.search, Some((far, 5)));
    assert!(
        m.roam.sightings.contains(&(far, 5)),
        "the guess is kept as a sighting"
    );
    // Within the window the search walks it there; long after the window
    // (the search's confidence is gone by tick 200) the sighting still
    // holds the hunt across the strip.
    let mut late = p.clone();
    late.tick = 210;
    m.step(&late, Some(&map));
    assert_eq!(m.doing, Doing::Roam);
    assert_eq!(m.goal, Some(far), "the sighting carries the hunt");
}

#[test]
fn radar_use_is_sampled_per_glance_with_the_names_probability() {
    let scans = |chance: f32| {
        let mut mind = Mind::new(Skill::Normal, 41);
        let mut p = Perception::default();
        let at = [0., 4., 0.];
        let mut seen = 0;
        for scan in 0..256 {
            p.tick = 10 * scan;
            p.observations.radar = vec![at];
            mind.glance_at_tracker(&p, 10, chance);
            let looked = mind.radar;
            seen += usize::from(looked.is_some());
            // A different dot between glances gives no extra rolls.
            p.observations.radar = vec![[4., 0., 0.]];
            for _ in 1..10 {
                p.tick += 1;
                mind.glance_at_tracker(&p, 10, chance);
                assert_eq!(mind.radar, looked);
            }
        }
        seen
    };
    let low = scans(0.2);
    let high = scans(0.8);
    assert!(low > 0 && high > low + 80 && high < 256, "{low} vs {high}");
    assert_eq!(scans(0.8), high);
}

// ---- finishing fights (bots.md §3.3, "Finishing and breaking off") ----

#[test]
fn a_target_with_its_shield_down_is_run_down_not_strafed() {
    let map = MapData {
        nav: floor(),
        ..MapData::default()
    };
    let mut auto = armed(rounds(36, 108), None);
    auto.held.as_mut().unwrap().profile = crate::arms::Profile {
        trigger: crate::arms::Trigger::Automatic,
        pellets: 1,
        shot_speed: 400.0,
        ..Default::default()
    };
    // Inside the band, even the pressing one's: only the finish closes.
    let forward = |shield: f32| {
        let mut m = Mind::new(Skill::Legendary, 5);
        (0..40u32)
            .map(|tick| {
                let mut p = Perception {
                    me: Some(Me {
                        position: [5.0, 5.0, 0.0],
                        arms: Some(auto),
                        ..Me::default()
                    }),
                    others: vec![enemy(1, [7.5, 5.0, 0.0])],
                    tick,
                    ..Perception::default()
                };
                p.observations.contacts = vec![crate::brain::Contact {
                    weapon: None,
                    id: 1,
                    aim: [-1.0, 0.0, 0.0],
                    shield: Some(shield),
                    empty_magazine: false,
                    crouching: false,
                }];
                m.step(&p, Some(&map)).left_stick.1
            })
            .collect::<Vec<_>>()
    };
    let soft = forward(0.1);
    assert!(soft[30..].iter().all(|&f| f > 0.8), "runs in: {soft:?}");
    let full = forward(1.0);
    assert!(full[30..].iter().all(|&f| f.abs() < 0.3), "strafes: {full:?}");
}

#[test]
fn recovering_out_of_sight_it_stands_and_watches_instead_of_walking_off() {
    let mut m = Mind::new(Skill::Normal, 1);
    let p = |shield, others, tick| Perception {
        me: Some(Me {
            position: [0.0; 3],
            aim: X,
            shield,
            ..Me::default()
        }),
        others,
        tick,
        ..Perception::default()
    };
    m.step(&p(1.0, vec![enemy(1, [6.0, 0.0, 0.0])], 0), None);
    let pad = m.step(&p(0.1, vec![], 5), None);
    assert!(pad.left_stick.1 < -0.5, "backs away: {:?}", pad.left_stick);
    let mut pad = pad;
    for tick in 6..RECOVER_BACK_TICKS + 30 {
        pad = m.step(&p(0.1, vec![], tick), None);
        assert_eq!(m.doing, Doing::Recover([6.0, 0.0, 0.0]), "tick {tick}");
    }
    assert!(
        pad.left_stick.0.hypot(pad.left_stick.1) < 0.05,
        "stands: {:?}",
        pad.left_stick
    );
}

#[test]
fn a_weapon_stood_on_that_does_not_come_is_given_up_for_a_while() {
    let mut m = Mind::new(Skill::Normal, 1);
    let a = armed(rounds(0, 0), None);
    // Same kind: walked over, not held on. The test's arms never refill,
    // as a walk-over that gives nothing would leave them.
    let rifle = Pickup {
        id: 79,
        position: [5.0, 0.0, 0.0],
        gun: Gun {
            def: RIFLE,
            ammo: rounds(36, 36),
            ..Default::default()
        },
    };
    let at = [4.8, 0.0, 0.0];
    for t in 0..errand::ON_IT_TICKS {
        with(&mut m, at, a, vec![], vec![rifle], t);
        assert_eq!(m.doing, Doing::Rearm(rifle.position), "tick {t}");
    }
    // The tick it is given up on still walks it; the next plans without it.
    with(&mut m, at, a, vec![], vec![rifle], errand::ON_IT_TICKS);
    for t in errand::ON_IT_TICKS + 1..errand::ON_IT_TICKS + 400 {
        with(&mut m, at, a, vec![], vec![rifle], t);
        assert_ne!(m.doing, Doing::Rearm(rifle.position), "tick {t}");
    }
    // Refused for a while, not for ever.
    with(&mut m, at, a, vec![], vec![rifle], errand::ON_IT_TICKS + errand::REFUSE_TICKS + 5);
    assert_eq!(m.doing, Doing::Rearm(rifle.position));
}

fn juggernaut(me: u32, mask: u16) -> Objective {
    Objective {
        game: Game::Juggernaut,
        state: crate::objective::State::Juggernauts(mask),
        me,
        items: vec![],
        spots: vec![],
        hill: None,
    }
}

#[test]
fn hunters_go_for_the_marked_juggernaut_and_it_hunts_only_whom_it_sees() {
    // The Juggernaut (slot 2) behind, out of sight: its waypoint shows it.
    let behind = [-20.0, 0.0, 0.0];
    let p = |me_slot: u32, mask: u16| Perception {
        me: me([0.0; 3], X),
        others: vec![Seen {
            id: if me_slot == 1 { 2 } else { 1 },
            team: 0,
            position: behind,
        }],
        objective: Some(juggernaut(me_slot, mask)),
        ..Perception::default()
    };
    let mut hunter = Mind::new(Skill::Legendary, 4);
    hunter.step(&p(1, 1 << 2), None);
    assert_eq!(hunter.doing, Doing::Play(Goal::Hunt(2, behind)));
    // The Juggernaut has no mark on the others: nobody in view, no hunt.
    let mut big = Mind::new(Skill::Legendary, 4);
    big.step(&p(2, 1 << 2), None);
    assert!(!matches!(big.doing, Doing::Play(_)), "{:?}", big.doing);
}

// ---- the motion tracker (mind::tracker) ----

#[test]
fn a_missed_glance_keeps_the_dot() {
    let mut mind = Mind::new(Skill::Normal, 41);
    let mut p = Perception {
        me: me([0.0; 3], X),
        ..Perception::default()
    };
    p.observations.radar = vec![[0.0, 6.0, 0.0]];
    assert!(mind.glance_at_tracker(&p, 10, 1.0));
    // Missed glances read nothing new and forget nothing.
    for tick in [10, 20, 30, 40] {
        p.tick = tick;
        assert!(!mind.glance_at_tracker(&p, 10, 0.0));
        assert_eq!(mind.radar, None);
        assert_eq!(
            mind.tracker.nearest([0.0; 3], tick),
            Some([0.0, 6.0, 0.0]),
            "tick {tick}"
        );
    }
    assert_eq!(
        mind.tracker.nearest([0.0; 3], tracker::KEEP_TICKS + 1),
        None
    );
}

#[test]
fn a_dot_behind_stops_the_reload_and_turns_it() {
    let a = armed(rounds(5, 40), None);
    let run = |dot: Option<Vec3>| {
        let mut m = Mind::new(Skill::Legendary, 1);
        if let Some(at) = dot {
            m.tracker.saw(&[at], None, 0, 15);
        }
        let (mut reloaded, mut turned) = (false, false);
        for tick in 0..90 {
            let mut p = Perception {
                me: Some(Me {
                    position: [0.0; 3],
                    aim: X,
                    arms: Some(a),
                    ..Me::default()
                }),
                tick,
                ..Perception::default()
            };
            p.observations.radar = dot.into_iter().collect();
            let pad = m.step(&p, None);
            reloaded |= m.kit == Kit::Reload || pad.buttons.contains(RELOAD);
            turned |= pad.right_stick.0 < -0.3;
        }
        (reloaded, turned)
    };
    assert!(run(None).0, "calm, it reloads");
    // Two units behind and a little left: on its guard, it turns to it.
    assert_eq!(run(Some([-2.0, 0.5, 0.0])), (false, true));
}

#[test]
fn a_dot_makes_the_next_sighting_alert() {
    let ready = |dot: bool| {
        let mut m = Mind::new(Skill::Easy, 9);
        if dot {
            m.tracker.saw(&[[-2.0, 2.0, 0.0]], None, 0, 15);
        }
        look(&mut m, X, vec![], 0, None);
        look(&mut m, X, vec![enemy(1, [6.0, 0.0, 0.0])], 1, None);
        m.target.expect("noticed").1
    };
    assert_eq!(ready(true) + 2, ready(false));
}

#[test]
fn nothing_at_the_dot_checks_the_floor_above() {
    let square = |z: f32| {
        Poly::new(vec![
            [0.0, 0.0, z],
            [10.0, 0.0, z],
            [10.0, 10.0, z],
            [0.0, 10.0, z],
        ])
    };
    let map = MapData {
        nav: NavMesh::new(vec![square(0.0), square(3.0)], vec![]),
        ..Default::default()
    };
    let mut m = Mind::new(Skill::Normal, 2);
    // The dot is at its own height, where nobody is: the floor above.
    m.tracker.saw(&[[5.5, 5.0, 0.0]], None, 0, 15);
    let p = Perception {
        me: me([5.0, 5.0, 0.0], X),
        tick: 1,
        ..Perception::default()
    };
    m.step(&p, Some(&map));
    assert_eq!(m.doing, Doing::Support([5.5, 5.0, 3.0]));
}

// ---- looking where it walks ----

#[test]
fn chasing_round_a_corner_it_looks_at_the_corner_not_the_wall() {
    // A corridor east, then north round a corner; walls on the inside of
    // the corner. The enemy went out of view up the north leg.
    let a = Poly::new(vec![
        [0.0, 0.0, 0.0],
        [12.0, 0.0, 0.0],
        [12.0, 2.0, 0.0],
        [0.0, 2.0, 0.0],
    ]);
    let b = Poly::new(vec![
        [10.0, 2.0, 0.0],
        [12.0, 2.0, 0.0],
        [12.0, 12.0, 0.0],
        [10.0, 12.0, 0.0],
    ]);
    let (p, q) = ([10.0, 2.0, 0.0], [12.0, 2.0, 0.0]);
    let edge = |from, to| Edge {
        from,
        to,
        a: p,
        b: q,
        kind: crate::nav::Kind::Walk,
    };
    let inside = [
        [-1.0, 2.0, 0.0],
        [10.0, 2.0, 0.0],
        [10.0, 2.0, 3.0],
        [-1.0, 2.0, 3.0],
    ];
    let side = [
        [10.0, 2.0, 0.0],
        [10.0, 13.0, 0.0],
        [10.0, 13.0, 3.0],
        [10.0, 2.0, 3.0],
    ];
    let map = MapData {
        nav: NavMesh::new(vec![a, b], vec![edge(0, 1), edge(1, 0)]),
        walls: Walls::from_polygons([&inside[..], &side[..]]),
        ..Default::default()
    };
    let at = [2.0, 1.0, 0.0];
    let last = [11.0, 6.0, 0.0];
    let mut m = Mind::new(Skill::Normal, 4);
    m.last_seen = Some((9, last, 0));
    let step = |m: &mut Mind, aim: Vec3, tick: u32| {
        let p = Perception {
            me: me(at, aim),
            tick,
            ..Perception::default()
        };
        m.step(&p, Some(&map))
    };
    step(&mut m, X, 60);
    assert_eq!(m.doing, Doing::Chase(last));
    let face = m.last_walk.expect("walking").face;
    // The old cone would have stared at the wall the enemy is behind.
    assert!(tactics::pre_aim(at, last, Some(face)).is_some());
    assert!(!map.walls.clear(up(at, EYE), up(last, CHEST)));
    // Facing the way it walks, it is asked to turn nowhere.
    let l = face[0].hypot(face[1]);
    let aim = [face[0] / l, face[1] / l, 0.0];
    for tick in 61..69 {
        let pad = step(&mut m, aim, tick);
        assert_eq!(m.doing, Doing::Chase(last));
        assert!(pad.right_stick.0.abs() < 0.15, "tick {tick}: {pad:?}");
    }
}

#[test]
fn a_glance_at_the_tracker_ends() {
    use crate::brain::Order;
    let map = MapData {
        nav: floor(),
        ..Default::default()
    };
    let mut m = Mind::new(Skill::Legendary, 6);
    m.decisions.set_order(Some(Order::Go([18.0, 5.0, 0.0])));
    // A new dot three units to the right of the walk.
    m.tracker.saw(&[[2.0, 2.0, 0.0]], None, 0, 15);
    let mut right = false;
    for tick in 0..45 {
        // Walking east along the route.
        let at = [2.0 + 0.07 * tick as f32, 5.0, 0.0];
        let p = Perception {
            me: me(at, X),
            tick,
            ..Perception::default()
        };
        let pad = m.step(&p, Some(&map));
        assert!(matches!(m.doing, Doing::Play(_)), "{:?}", m.doing);
        if tick < 10 {
            right |= pad.right_stick.0 > 0.2;
        }
        if tick >= 25 {
            assert!(pad.right_stick.0.abs() < 0.1, "tick {tick}: {pad:?}");
        }
    }
    assert!(right, "it glanced at the dot");
}

#[test]
fn along_an_l_shaped_route_it_faces_the_way_it_walks() {
    // Two corridors 25 long at a right angle; the bot walks the route
    // with its own thumbs (the game's turning as the hand models it).
    const WALK: f32 = 2.25;
    let a = Poly::new(vec![
        [0.0, 0.0, 0.0],
        [26.0, 0.0, 0.0],
        [26.0, 3.0, 0.0],
        [0.0, 3.0, 0.0],
    ]);
    let b = Poly::new(vec![
        [23.0, 3.0, 0.0],
        [26.0, 3.0, 0.0],
        [26.0, 28.0, 0.0],
        [23.0, 28.0, 0.0],
    ]);
    let (p, q) = ([23.0, 3.0, 0.0], [26.0, 3.0, 0.0]);
    let edge = |from, to| Edge {
        from,
        to,
        a: p,
        b: q,
        kind: crate::nav::Kind::Walk,
    };
    let map = MapData {
        nav: NavMesh::new(vec![a, b], vec![edge(0, 1), edge(1, 0)]),
        ..Default::default()
    };
    let goal = [24.5, 27.0, 0.0];
    let mut m = Mind::new(Skill::Normal, 3);
    let mut at = [1.0, 1.5, 0.0];
    let mut yaw = 0.0f32;
    let (mut walking, mut aligned) = (0u32, 0u32);
    for tick in 0..1200 {
        // The search it is on stays fresh: it investigates up the route.
        m.search = Some((goal, tick));
        let p = Perception {
            me: me(at, [yaw.cos(), yaw.sin(), 0.0]),
            tick,
            ..Perception::default()
        };
        let pad = m.step(&p, Some(&map));
        // The left stick back into the world: the walk it made.
        let (lx, ly) = pad.left_stick;
        let (s, c) = yaw.sin_cos();
        let w = [lx * s + ly * c, -lx * c + ly * s];
        let speed = w[0].hypot(w[1]);
        if speed > 0.3 && matches!(m.doing, Doing::Support(_)) {
            walking += 1;
            let off = wrap(w[1].atan2(w[0]) - yaw).abs();
            aligned += u32::from(off < 30f32.to_radians());
        }
        at = [
            at[0] + w[0] * WALK / TICKS,
            at[1] + w[1] * WALK / TICKS,
            0.0,
        ];
        yaw -= turn_rate(pad.right_stick).0 / TICKS;
        if dist_xy(at, goal) < 1.0 {
            break;
        }
    }
    assert!(dist_xy(at, goal) < 1.0, "got there: {at:?}");
    assert!(walking > 300, "{walking}");
    assert!(aligned * 10 >= walking * 9, "{aligned} of {walking}");
}

// ---- verticality ----

#[test]
fn it_does_not_walk_under_the_ledge() {
    // A floor, a ramp up at its far north end, and a ledge 3 up east of
    // the floor: the ledge's cliff faces the floor.
    let quad = |v: [[f32; 3]; 4]| Poly::new(v.to_vec());
    let floor = quad([
        [0.0, 0.0, 0.0],
        [10.0, 0.0, 0.0],
        [10.0, 14.0, 0.0],
        [0.0, 14.0, 0.0],
    ]);
    let ramp = quad([
        [10.0, 12.0, 0.0],
        [14.0, 12.0, 3.0],
        [14.0, 14.0, 3.0],
        [10.0, 14.0, 0.0],
    ]);
    let ledge = quad([
        [14.0, 0.0, 3.0],
        [30.0, 0.0, 3.0],
        [30.0, 14.0, 3.0],
        [14.0, 14.0, 3.0],
    ]);
    let mut edges = Vec::new();
    for (from, to, a, b) in [
        (0, 1, [10.0, 12.0, 0.0], [10.0, 14.0, 0.0]),
        (1, 2, [14.0, 12.0, 3.0], [14.0, 14.0, 3.0]),
    ] {
        for (f, t) in [(from, to), (to, from)] {
            edges.push(Edge {
                from: f,
                to: t,
                a,
                b,
                kind: crate::nav::Kind::Walk,
            });
        }
    }
    let map = MapData {
        nav: NavMesh::new(vec![floor, ramp, ledge], edges),
        ..Default::default()
    };
    let foe = [28.0, 5.0, 3.0];
    let mut m = Mind::new(Skill::Legendary, 8);
    let mut routed = None;
    for tick in 0..30 {
        let p = Perception {
            me: me([4.0, 5.0, 0.0], X),
            others: vec![enemy(1, foe)],
            tick,
            ..Perception::default()
        };
        m.step(&p, Some(&map));
        assert_eq!(m.doing, Doing::Fight(1));
        if let Some(goal) = m.follower.as_ref().and_then(Follower::goal) {
            routed = Some((goal, m.last_walk.expect("walking").walk));
            break;
        }
    }
    let (goal, walk) = routed.expect("it takes the route");
    assert_eq!(goal, foe);
    // Toward the ramp to the north, not east under the cliff.
    assert!(walk[1] > walk[0].abs() * 0.5, "{walk:?}");
}

/// A bot on a long straight run: the most stick it pushed, and whether
/// it hopped.
fn run(weights: Option<crate::name_profile::Weights>) -> (f32, bool) {
    use crate::brain::Order;
    let map = MapData {
        nav: NavMesh::new(
            vec![Poly::new(vec![
                [0.0, 0.0, 0.0],
                [80.0, 0.0, 0.0],
                [80.0, 10.0, 0.0],
                [0.0, 10.0, 0.0],
            ])],
            vec![],
        ),
        ..Default::default()
    };
    let mut m = Mind::new(Skill::Legendary, 6);
    m.profile_weights = weights;
    m.decisions.set_order(Some(Order::Go([78.0, 5.0, 0.0])));
    let (mut most, mut hopped) = (0.0f32, false);
    for tick in 0..900 {
        let at = [2.0 + 0.07 * tick as f32, 5.0, 0.0];
        let p = Perception {
            me: me(at, X),
            tick,
            ..Perception::default()
        };
        let pad = m.step(&p, Some(&map));
        assert!(matches!(m.doing, Doing::Play(_)), "{:?}", m.doing);
        most = most.max(pad.left_stick.0.hypot(pad.left_stick.1));
        hopped |= pad.buttons.contains(JUMP);
    }
    (most, hopped)
}

#[test]
fn a_named_bot_runs_at_full_stick_and_hops_as_its_name_likes() {
    let named = |jump| {
        let mut w = crate::name_profile::Weights::from([0.5; 12]);
        w.jump = jump;
        Some(w)
    };
    let (most, hopped) = run(named(1.0));
    assert!(most > 0.99, "{most}");
    assert!(hopped);
    let (_, hopped) = run(named(0.0));
    assert!(!hopped);
    // Without a name the thumb keeps its own pace and the route's cruise.
    let (most, hopped) = run(None);
    assert!(most < 0.97, "{most}");
    assert!(!hopped);
}

/// Live games (bot-train-r4): bots fell out of Lockout and Ascension on
/// show-off bounces, the same bot at the same site more than once a
/// match. A death once a show-off has left the ground there rules the
/// site out for the match; a death on the walk to it does not.
#[test]
fn a_bot_that_dies_on_a_show_off_bounce_never_shows_off_there_again() {
    let spot = crate::glitches::Bounce {
        map: "",
        name: "test",
        stand: [10.0, 0.0, 0.0],
        spread: 0.03,
        drift: [1.0, 0.0],
        source: "scan",
        takeoff: None,
        landing: None,
    };
    let mut m = Mind::new(Skill::Normal, 1);
    m.bounces = vec![spot];

    m.stunt = Some(Stunt::Bounce(spot, None));
    m.release(1);
    assert!(m.deadly.is_empty(), "shot on the walk there");
    assert!(matches!(m.pick_stunt([0.0; 3], 2), Some(Stunt::Bounce(..))));

    let mut run = crate::glitches::BounceRun::new(spot, 3, 1, 7);
    let mut tick = 1;
    while !run.left_ground() {
        assert!(tick < 200, "the run never jumped");
        run.step(spot.stand, tick);
        tick += 1;
    }
    m.stunt = Some(Stunt::Bounce(spot, Some(run)));
    m.release(tick);
    assert_eq!(m.deadly, vec![spot.stand]);
    assert!(m.stunt.is_none());
    // The next dead frame adds nothing.
    m.release(tick + 1);
    assert_eq!(m.deadly.len(), 1);
    // The only spot is ruled out: the crouch jump instead.
    assert!(matches!(
        m.pick_stunt([0.0; 3], tick + 2),
        Some(Stunt::Hop(_))
    ));
    assert!(!m.is_deadly([12.0, 0.0, 0.0]));
}

#[test]
fn a_bot_remembers_its_last_deadly_sites_only() {
    let mut m = Mind::new(Skill::Normal, 1);
    for i in 0..=DEADLY_SITES {
        m.mark_deadly([i as f32 * 5.0, 0.0, 0.0]);
    }
    assert_eq!(m.deadly.len(), DEADLY_SITES);
    assert!(!m.is_deadly([0.0; 3]), "the oldest went first");
    assert!(m.is_deadly([DEADLY_SITES as f32 * 5.0, 0.0, 0.0]));
    // Another floor over or under the same point is another site.
    assert!(!m.is_deadly([5.0, 0.0, 4.0]));
}
