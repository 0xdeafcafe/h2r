//! Co-op Clankers on invented campaigns: a person, a squad, enemies and
//! the good pickups.

use super::*;
use crate::arms::Gun;
use crate::brain::Observations;
use crate::firefight::ACTOR_ID_BASE;

/// A person on player slot 0.
const HUMAN: u32 = 0;
/// Two actors: datum indices 3 and 4.
const ACTOR_A: u32 = ACTOR_ID_BASE + 3;
const ACTOR_B: u32 = ACTOR_ID_BASE + 4;

fn seen(id: u32, position: Vec3) -> Seen {
    Seen {
        id,
        position,
        team: 0,
    }
}

fn me_at(position: Vec3) -> Me {
    Me {
        position,
        ..Me::default()
    }
}

fn hurt(me: &mut Me) {
    me.shield = 0.0;
    me.health = 0.1;
}

fn context(humans: &[u32]) -> Context {
    Context {
        humans: humans.to_vec(),
        leash: LEASH,
    }
}

fn perception(me: Me, others: Vec<Seen>) -> Perception {
    Perception {
        me: Some(me),
        others,
        teams: true,
        observations: Observations {
            player: Some((0, me.team)),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn weights(aggression: f32, retreat: f32) -> Weights {
    let mut w = [0.5; 12];
    w[3] = aggression;
    w[11] = retreat;
    Weights::from(w)
}

fn pickup(at: Vec3, power: bool) -> Pickup {
    let mut gun = Gun::default();
    gun.profile.trigger = if power {
        crate::arms::Trigger::Single
    } else {
        crate::arms::Trigger::Automatic
    };
    // A rocket's slow projectile against an SMG's fire-while-held: the
    // one a person would want, and the one anybody may take.
    gun.profile.shot_speed = if power { 30.0 } else { 0.0 };
    gun.ammo = crate::arms::Ammo::Rounds {
        loaded: 4,
        capacity: 4,
        reserve: 8,
        reserve_max: 8,
    };
    assert_eq!(gun.rating() >= 4, power, "the fixture");
    Pickup {
        id: 0x2000_0001,
        position: at,
        gun,
    }
}

#[test]
fn a_clanker_without_a_campaign_or_people_is_free() {
    let mut st = State::new(1);
    let me = me_at([20.0, 0.0, 0.0]);
    let p = perception(me, vec![seen(HUMAN, [0.0, 0.0, 0.0])]);
    assert_eq!(st.plan(&p, &me, None), None);
    assert!(!st.defers(&seen(ACTOR_A, [21.0, 0.0, 0.0]), &p, &me, None));
    assert!(!st.leaves(&pickup(me.position, true), &p, &me));
    // A campaign with nobody to assist is the same.
    st.set(Some(context(&[]).into()));
    assert_eq!(st.plan(&p, &me, None), None);
}

#[test]
fn the_formation_fans_around_the_person_by_seed() {
    let person = [0.0, 0.0, 0.0];
    let mut stands = Vec::new();
    for seed in 0..6u64 {
        let mut st = State::new(seed);
        st.set(Some(context(&[HUMAN]).into()));
        let me = me_at([40.0, 0.0, 0.0]);
        let p = perception(me, vec![seen(HUMAN, person)]);
        let Some(Goal::Hold(at, _)) = st.plan(&p, &me, None) else {
            panic!("seed {seed} did not walk back");
        };
        let d = dist(at, person);
        assert!((SCREEN..=LEASH).contains(&d), "seed {seed} stands {d} out");
        assert!(d >= SCREEN, "seed {seed} stands on the person");
        stands.push(at);
    }
    // No two of six seeds stand in the same place: a squad, not a queue.
    for (i, a) in stands.iter().enumerate() {
        for b in stands.iter().skip(i + 1) {
            assert!(dist(*a, *b) > 0.5, "seeds fan onto one point {a:?} {b:?}");
        }
    }
}

#[test]
fn outside_the_leash_it_walks_back_and_is_free_within() {
    let mut st = State::new(3);
    st.set(Some(context(&[HUMAN]).into()));
    // Far from the person: a hold at its own formation place.
    let me = me_at([30.0, 0.0, 0.0]);
    let p = perception(me, vec![seen(HUMAN, [0.0, 0.0, 0.0])]);
    assert!(matches!(st.plan(&p, &me, None), Some(Goal::Hold(_, _))));
    // Beside the person: free to fight, take working guns, roam.
    let me = me_at([3.0, 0.0, 0.0]);
    let mut p = perception(me, vec![seen(HUMAN, [0.0, 0.0, 0.0])]);
    assert_eq!(st.plan(&p, &me, None), None);
    // A person not perceived leaves it free too: it cannot assist
    // what it does not see.
    p.others.clear();
    assert_eq!(st.plan(&p, &me, None), None);
    // An aggressive name ranges wider: its 8.8 is capped at the gather
    // leash of 8, and it is still free at 7.5. A wholly peaceful one
    // holds within 5.6.
    let mut wide = State::new(3);
    wide.set(Some(context(&[HUMAN]).into()));
    let me = me_at([7.5, 0.0, 0.0]);
    let p = perception(me, vec![seen(HUMAN, [0.0, 0.0, 0.0])]);
    assert_eq!(wide.plan(&p, &me, Some(weights(1.0, 0.5))), None);
    let me = me_at([8.5, 0.0, 0.0]);
    let p = perception(me, vec![seen(HUMAN, [0.0, 0.0, 0.0])]);
    assert!(matches!(
        wide.plan(&p, &me, Some(weights(1.0, 0.5))),
        Some(_)
    ));
    let me = me_at([5.0, 0.0, 0.0]);
    let p = perception(me, vec![seen(HUMAN, [0.0, 0.0, 0.0])]);
    assert_eq!(wide.plan(&p, &me, Some(weights(0.0, 0.5))), None);
    let me = me_at([6.0, 0.0, 0.0]);
    let p = perception(me, vec![seen(HUMAN, [0.0, 0.0, 0.0])]);
    assert!(matches!(
        wide.plan(&p, &me, Some(weights(0.0, 0.5))),
        Some(_)
    ));
}

#[test]
fn hurt_falls_back_into_formation_not_away() {
    let mut st = State::new(5);
    st.set(Some(context(&[HUMAN]).into()));
    let mut me = me_at([3.0, 0.0, 0.0]);
    hurt(&mut me);
    let p = perception(me, vec![seen(HUMAN, [0.0, 0.0, 0.0])]);
    let Some(Goal::Hold(at, r)) = st.plan(&p, &me, Some(weights(0.5, 1.0))) else {
        panic!("a hurt Clanker lets go");
    };
    // The place it falls back to is its own formation place, around
    // the person, and a small radius: it backs in, not out.
    let d = dist(at, [0.0, 0.0, 0.0]);
    assert!((SCREEN..=LEASH).contains(&d));
    assert_eq!(r, FALLBACK_RADIUS);
}

#[test]
fn it_leaves_a_persons_fight_and_keeps_its_own() {
    let mut st = State::new(7);
    st.set(Some(context(&[HUMAN]).into()));
    // The person's nearest enemy, close to them and far from the bot:
    // theirs.
    let me = me_at([12.0, 0.0, 0.0]);
    let p = perception(
        me,
        vec![seen(HUMAN, [0.0, 0.0, 0.0]), seen(ACTOR_A, [2.0, 0.0, 0.0])],
    );
    let enemy = &p.others[1];
    assert!(st.defers(enemy, &p, &me, None));
    // The same enemy in the bot's face: its own.
    let me = me_at([3.5, 0.0, 0.0]);
    let p = perception(
        me,
        vec![seen(HUMAN, [0.0, 0.0, 0.0]), seen(ACTOR_A, [2.0, 0.0, 0.0])],
    );
    assert!(!st.defers(&p.others[1], &p, &me, None));
    // A second enemy the person is not nearest to: the bot's to take.
    let me = me_at([12.0, 0.0, 0.0]);
    let p = perception(
        me,
        vec![
            seen(HUMAN, [0.0, 0.0, 0.0]),
            seen(ACTOR_A, [2.0, 0.0, 0.0]),
            seen(ACTOR_B, [11.0, 0.0, 0.0]),
        ],
    );
    assert!(!st.defers(&p.others[2], &p, &me, None));
    // An aggressive name claims nearer the person's kill; a peaceful
    // one stands down sooner. At 6 units out (the person 2 from the
    // enemy) a peaceful name's margin still covers it, an aggressive
    // name's does not.
    let me = me_at([8.0, 0.0, 0.0]);
    let p = perception(
        me,
        vec![seen(HUMAN, [0.0, 0.0, 0.0]), seen(ACTOR_A, [2.0, 0.0, 0.0])],
    );
    assert!(
        !st.defers(&p.others[1], &p, &me, Some(weights(1.0, 0.5))),
        "an aggressive name takes it at 6 units"
    );
    assert!(
        st.defers(&p.others[1], &p, &me, Some(weights(0.0, 0.5))),
        "a peaceful name leaves it at 6 units"
    );
    // A squadmate is never deferred on: only actors are anyone's fight.
    let me = me_at([12.0, 0.0, 0.0]);
    let p = perception(
        me,
        vec![seen(HUMAN, [0.0, 0.0, 0.0]), seen(1, [1.0, 0.0, 0.0])],
    );
    assert!(!st.defers(&p.others[1], &p, &me, None));
}

#[test]
fn the_cool_pickups_are_a_persons_the_working_guns_are_free() {
    let mut st = State::new(11);
    st.set(Some(context(&[HUMAN]).into()));
    let me = me_at([10.0, 0.0, 0.0]);
    let p = perception(me, vec![seen(HUMAN, [0.0, 0.0, 0.0])]);
    // A rocket nearer the person by more than COURTESY: theirs.
    assert!(st.leaves(&pickup([2.0, 0.0, 0.0], true), &p, &me));
    // The same rocket nearer the bot: free.
    assert!(!st.leaves(&pickup([8.0, 0.0, 0.0], true), &p, &me));
    // An ordinary working gun wherever it lies: free, always.
    assert!(!st.leaves(&pickup([2.0, 0.0, 0.0], false), &p, &me));
    assert!(!st.leaves(&pickup([0.5, 0.0, 0.0], false), &p, &me));
}

// ---- the campaign as the brains hold it ----

const RELATIONS_BLOCK: u32 = 0x0081_0000;

/// The team relations block, with bit `a * 16 + b` of its bitset set for
/// each `(a, b)` in `set`.
fn relations(g: &mut guest_layout::testing::FakeGuest, set: &[(i16, i16)]) {
    g.put_u32(guest_layout::global::TEAM_RELATIONS.base, RELATIONS_BLOCK)
        .map(RELATIONS_BLOCK, 0x100);
    for &(a, b) in set {
        let i = i32::from(a) * 16 + i32::from(b);
        let at = RELATIONS_BLOCK + RELATIONS + 4 * (i as u32 >> 5);
        let word = g.u32(at).unwrap_or(0) | 1 << (i & 31);
        g.put_u32(at, word);
    }
}

#[test]
fn the_engine_s_team_relations_decide_who_is_friendly() {
    use guest_layout::testing::FakeGuest;
    let mut g = FakeGuest::new();
    // The players (1) and the Marines (2) are friendly; the Covenant (3)
    // are not; a one-way relation counts either way round.
    relations(&mut g, &[(1, 2), (9, 1)]);
    assert!(friendly(&g, 1, 1).unwrap(), "a team with itself");
    assert!(friendly(&g, 1, 2).unwrap());
    assert!(friendly(&g, 2, 1).unwrap(), "the other way round");
    assert!(!friendly(&g, 1, 3).unwrap());
    assert!(friendly(&g, 9, 1).unwrap());
    assert!(
        friendly(&g, 1, 9).unwrap(),
        "a one-way relation, either way"
    );
    // No team, or one outside the table, is friendly to nobody.
    assert!(!friendly(&g, -1, 1).unwrap());
    assert!(!friendly(&g, 1, 16).unwrap());
    // No block at all: a team is still with itself, and nobody else.
    g.put_u32(guest_layout::global::TEAM_RELATIONS.base, 0);
    assert!(friendly(&g, 1, 1).unwrap());
    assert!(!friendly(&g, 1, 2).unwrap());
}

/// Three living biped actors, on teams 2, 3 and 9: their ids.
fn actors(g: &mut guest_layout::testing::FakeGuest) -> [u32; 3] {
    use guest_layout::datum::layout as dl;
    use guest_layout::handle::DatumHandle;
    use guest_layout::view::{fake, objects};
    const OBJECTS_HEADER: u32 = 0x0062_0000;
    const OBJECTS_DATA: u32 = 0x0062_1000;
    const BODIES: u32 = 0x0063_0000;
    g.put_u32(guest_layout::points::OBJECTS.base, OBJECTS_HEADER);
    g.map(OBJECTS_HEADER, 0x48)
        .put_u32(OBJECTS_HEADER + dl::ELEMENT_SIZE, 0xc)
        .put_u32(OBJECTS_HEADER + dl::HIGH_WATER, 3)
        .put_u32(OBJECTS_HEADER + dl::DATA, OBJECTS_DATA)
        .map(OBJECTS_DATA, 0xc * 3);
    let units: Vec<DatumHandle> = (0..3u32)
        .map(|i| {
            let unit = DatumHandle::new(0xb000 + i as u16, i);
            let (h, body) = (OBJECTS_DATA + i * 0xc, BODIES + i * 0x400);
            g.put_u16(h, unit.salt())
                .put_u8(h + 3, objects::BIPED)
                .put_u32(h + 8, body);
            g.map(body, 0x400);
            for k in 0..3 {
                g.put_f32(body + 0x64 + 4 * k, 10.0 * i as f32 + k as f32);
            }
            unit
        })
        .collect();
    let pool = fake::datums::<guest_layout::actor::Actor>(g, 0x0064_0000, 8);
    g.put_u32(guest_layout::global::ACTORS.base, pool.array.addr);
    let mut ids = [0; 3];
    for (i, unit) in units.iter().enumerate() {
        let (handle, a) = fake::push(g, &pool);
        g.put_u32(a.addr + 0x18, unit.raw())
            .put_u16(a.addr + 0x24, [2, 3, 9][i]);
        ids[i] = crate::firefight::ACTOR_ID_BASE + u32::from(handle.index());
    }
    ids
}

#[test]
fn the_campaign_s_actors_are_enemies_but_the_players_friends() {
    use guest_layout::testing::FakeGuest;
    let mut g = FakeGuest::new();
    relations(&mut g, &[(1, 2)]);
    let ids = actors(&mut g);
    let mut out = vec![seen(HUMAN, [0.0, 0.0, 0.0])];
    read_enemies(&g, &mut out).unwrap();
    // The person already there is kept; the team-2 actor (the players'
    // friends) is left out; the others are enemies whatever their team.
    assert_eq!(
        out,
        vec![
            seen(HUMAN, [0.0, 0.0, 0.0]),
            Seen {
                id: ids[1],
                position: [10.0, 11.0, 12.0],
                team: 3
            },
            Seen {
                id: ids[2],
                position: [20.0, 21.0, 22.0],
                team: 9
            },
        ]
    );
}

#[test]
fn in_a_co_op_campaign_every_player_is_a_teammate() {
    let mut me = me_at([4.0, 0.0, 0.0]);
    me.team = 1;
    let mut p = perception(
        me,
        vec![
            seen(HUMAN, [0.0, 0.0, 0.0]),
            seen(3, [1.0, 0.0, 0.0]),
            Seen {
                id: ACTOR_ID_BASE + 5,
                position: [9.0, 0.0, 0.0],
                team: 3,
            },
        ],
    );
    // Whatever team bytes the engine gave the players.
    p.others[0].team = 7;
    p.others[1].team = 0;
    p.teams = false;
    normalise(&mut p, 1);
    assert!(p.teams);
    assert_eq!((p.others[0].team, p.others[1].team), (1, 1));
    assert_eq!(p.others[2].team, 3, "an actor keeps its team");
    assert_eq!(p.observations.player.map(|(_, t)| t), Some(1));
}

#[test]
fn the_context_is_what_the_game_side_set() {
    set_context(Some(Context {
        humans: vec![0, 1],
        leash: LEASH,
    }));
    assert_eq!(current().map(|c| c.humans.clone()), Some(vec![0, 1]));
    set_context(None);
    assert!(current().is_none());
}
