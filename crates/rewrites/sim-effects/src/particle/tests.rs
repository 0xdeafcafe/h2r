use sim_world::{Handle, Store, World};

use super::birth;
use super::records::{Emitter, Image, NONE, Particle, System, flag, system_flag};
use super::stepper::{Birth, EmitterSpec, Env as StepEnv, Place, Stepper, SystemSpec, TICK};
use super::table::{ParticleStore, ParticleTable, Shared, lock};
use super::update::{self, Call, Env, include_in_bounds};

#[derive(Default)]
struct Probe {
    deaths: Vec<Particle>,
    rest_answer: bool,
    rest_asked: u32,
    moved: Vec<(u32, f32)>,
}

impl Env for Probe {
    fn rest_query(&mut self, _: &Particle) -> bool {
        self.rest_asked += 1;
        self.rest_answer
    }
    fn death(&mut self, p: &Particle, _: Handle, _: Handle) {
        self.deaths.push(*p);
    }
    fn movement(&mut self, first: u32, _: Handle, _: u32, dt: f32) {
        self.moved.push((first, dt));
    }
}

fn fresh_bounds() -> [f32; 6] {
    [f32::MAX, -f32::MAX, f32::MAX, -f32::MAX, f32::MAX, -f32::MAX]
}

/// A table with one active system, one emitter and the given particles
/// linked in order.
fn table(system_flags: u16, particles: &[Particle]) -> (ParticleTable, Handle, Handle, Vec<Handle>) {
    let mut t = ParticleTable::new();
    let mut s = System::default();
    s.set_flags(system_flags);
    let system = t.systems.alloc(s).unwrap();
    let mut e = Emitter::default();
    e.set_first(NONE);
    e.set_next(NONE);
    let emitter = t.emitters.alloc(e).unwrap();
    let handles: Vec<Handle> = particles.iter().map(|p| t.particles.alloc(*p).unwrap()).collect();
    for (i, h) in handles.iter().enumerate() {
        let next = handles.get(i + 1).map_or(NONE, |n| n.raw());
        t.particles.get_mut(*h).unwrap().next = next;
    }
    t.emitters.get_mut(emitter).unwrap().set_first(handles.first().map_or(NONE, |h| h.raw()));
    (t, system, emitter, handles)
}

fn call(system: Handle, emitter: Handle, dt: f32) -> Call {
    Call { emitter, system, tag_data: 0, expire_emitter: false, wrap_on_emission: false, emission: 0.0, location: 7, dt }
}

fn particle(age: f32, rate: f32) -> Particle {
    Particle { age, rate, position: [1.0, 2.0, 3.0], velocity: [2.0, 4.0, 6.0], spin: 0.5, angle: 0.25, flags: flag::CHECK_SPEED, ..Particle::default() }
}

#[test]
fn a_particle_round_trips_its_retail_bytes() {
    let mut bytes = vec![0u8; 0x40];
    for (i, b) in bytes.iter_mut().enumerate().skip(2) {
        *b = (i * 7 + 3) as u8;
    }
    let p = Particle::from_retail(&bytes);
    assert_eq!(p.to_retail(), bytes);
    assert_eq!(p.flags, u16::from_le_bytes([bytes[2], bytes[3]]));
    assert_eq!(p.owner, u32::from_le_bytes(bytes[0x3c..0x40].try_into().unwrap()));
}

#[test]
fn a_live_particle_ages_and_moves() {
    let (mut t, system, emitter, h) = table(system_flags(), &[particle(0.25, 1.0)]);
    let mut env = Probe::default();
    let mut bounds = fresh_bounds();
    let r = update::update(&mut t, &mut env, &call(system, emitter, 0.5), &mut bounds);
    assert_eq!(r.died, 0);
    let p = t.particles.get(h[0]).unwrap();
    assert_eq!(p.age, 0.75);
    assert_eq!(p.position, [2.0, 4.0, 6.0]);
    assert_eq!(p.angle, 0.5);
    assert_eq!(p.flags & flag::CHECK_SPEED, 0, "moving clears the check-speed bit");
    assert_eq!(bounds, [2.0, 2.0, 4.0, 4.0, 6.0, 6.0]);
}

fn system_flags() -> u16 {
    system_flag::ACTIVE
}

#[test]
fn a_particle_past_its_life_dies_and_unlinks() {
    let ps = [particle(0.25, 0.1), particle(0.75, 1.0), particle(0.25, 0.1)];
    let (mut t, system, emitter, h) = table(system_flags(), &ps);
    let mut env = Probe::default();
    let mut bounds = fresh_bounds();
    let r = update::update(&mut t, &mut env, &call(system, emitter, 0.5), &mut bounds);
    assert_eq!(r.died, 1);
    assert_eq!(env.deaths.len(), 1);
    assert_eq!(env.deaths[0].age, 1.25);
    assert!(t.particles.get(h[1]).is_none(), "the dead slot is free");
    assert_eq!(t.particles.get(h[0]).unwrap().next, h[2].raw(), "the predecessor skips it");
    assert_eq!(t.particles.len(), 2);
}

#[test]
fn the_first_particle_dying_moves_the_emitters_head() {
    let ps = [particle(0.75, 1.0), particle(0.25, 0.1)];
    let (mut t, system, emitter, h) = table(system_flags(), &ps);
    update::update(&mut t, &mut Probe::default(), &call(system, emitter, 0.5), &mut fresh_bounds());
    assert_eq!(t.emitters.get(emitter).unwrap().first(), h[1].raw());
}

#[test]
fn a_looping_system_wraps_the_age() {
    let flags = system_flag::ACTIVE | system_flag::LOOPS | system_flag::WRAP;
    let (mut t, system, emitter, h) = table(flags, &[particle(0.75, 1.0)]);
    let r = update::update(&mut t, &mut Probe::default(), &call(system, emitter, 0.5), &mut fresh_bounds());
    assert_eq!(r.died, 0);
    assert_eq!(t.particles.get(h[0]).unwrap().age, 0.25);
}

#[test]
fn emission_above_zero_wraps_a_definition_that_asks() {
    let (mut t, system, emitter, h) = table(system_flags(), &[particle(0.75, 1.0)]);
    let mut c = call(system, emitter, 0.5);
    c.wrap_on_emission = true;
    c.emission = 0.0;
    update::update(&mut t, &mut Probe::default(), &c, &mut fresh_bounds());
    assert!(t.particles.get(h[0]).is_none(), "no emission: it expires");
    let (mut t, system, emitter, h) = table(system_flags(), &[particle(0.75, 1.0)]);
    let mut c = call(system, emitter, 0.5);
    c.wrap_on_emission = true;
    c.emission = 1.0;
    update::update(&mut t, &mut Probe::default(), &c, &mut fresh_bounds());
    assert_eq!(t.particles.get(h[0]).unwrap().age, 0.25);
}

#[test]
fn a_slow_particle_comes_to_rest_then_asks_the_tag() {
    let mut p = particle(0.25, 0.1);
    p.velocity = [0.1, 0.0, 0.0];
    let (mut t, system, emitter, h) = table(system_flags(), &[p]);
    let mut env = Probe::default();
    update::update(&mut t, &mut env, &call(system, emitter, 0.5), &mut fresh_bounds());
    let at_rest = t.particles.get(h[0]).unwrap();
    assert_ne!(at_rest.flags & flag::INACTIVE, 0);
    assert_eq!(at_rest.position, [1.0, 2.0, 3.0], "it did not move");
    assert_eq!(env.rest_asked, 0);
    // The next tick it asks, and a yes expires it.
    env.rest_answer = true;
    let r = update::update(&mut t, &mut env, &call(system, emitter, 0.5), &mut fresh_bounds());
    assert_eq!(env.rest_asked, 1);
    assert_eq!(r.died, 1);
}

#[test]
fn an_inactive_system_changes_nothing() {
    let (mut t, system, emitter, h) = table(0, &[particle(0.25, 1.0)]);
    let mut env = Probe::default();
    let before = *t.particles.get(h[0]).unwrap();
    let r = update::update(&mut t, &mut env, &call(system, emitter, 0.5), &mut fresh_bounds());
    assert!(r.skipped);
    assert!(t.particles.get(h[0]).unwrap().same(&before));
}

#[test]
fn the_movement_stage_runs_with_a_tag_and_a_list_and_the_emitter_can_end_the_system() {
    let (mut t, system, emitter, h) = table(system_flags(), &[particle(0.25, 1.0)]);
    let mut env = Probe::default();
    let mut c = call(system, emitter, 0.5);
    c.tag_data = 1;
    update::update(&mut t, &mut env, &c, &mut fresh_bounds());
    assert_eq!(env.moved, vec![(h[0].raw(), 0.5)]);
    // An expiry with `expire_emitter` clears the system's active bit.
    let (mut t, system, emitter, _) = table(system_flags(), &[particle(0.75, 1.0)]);
    let mut c = call(system, emitter, 0.5);
    c.expire_emitter = true;
    update::update(&mut t, &mut Probe::default(), &c, &mut fresh_bounds());
    assert_eq!(t.systems.get(system).unwrap().flags() & system_flag::ACTIVE, 0);
}

#[test]
fn bounds_keep_the_old_end_on_a_tie_and_ignore_nan() {
    let mut b = fresh_bounds();
    include_in_bounds(&mut b, [1.0, 2.0, 3.0]);
    include_in_bounds(&mut b, [-1.0, 5.0, 3.0]);
    assert_eq!(b, [-1.0, 1.0, 2.0, 5.0, 3.0, 3.0]);
    let mut n = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
    include_in_bounds(&mut n, [f32::NAN, 0.0, 0.0]);
    assert_eq!(n[0], 0.0, "the low end stays on an unordered compare");
    assert!(n[1].is_nan(), "the high end takes the point on an unordered compare");
}

#[test]
fn truncation_is_the_integer_indefinite_out_of_range() {
    assert_eq!(update::truncate(1.75), 1);
    assert_eq!(update::truncate(-1.75), -1);
    assert_eq!(update::truncate(f32::NAN), i32::MIN);
    assert_eq!(update::truncate(3.0e9), i32::MIN);
}

#[test]
fn a_birth_links_at_the_head_and_draws_five_times() {
    let (mut t, _system, emitter, _) = table(system_flags(), &[]);
    let mut stream = 0u32;
    let a = birth::new_particle(&mut t, emitter, &mut stream, 0x1234).unwrap();
    // Five draws of the LCG from 0.
    let mut check = 0u32;
    for _ in 0..5 {
        check = check.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
    }
    assert_eq!(stream, check);
    let first_draw = 0x3c6e_f35fu32 >> 16;
    let p = t.particles.get(a).unwrap();
    assert_eq!(p.flags, 4 | ((((first_draw * 5) >> 16) as u16) << 13));
    assert_eq!(p.tag, 0x1234);
    assert_eq!(p.next, NONE);
    assert_eq!(t.emitters.get(emitter).unwrap().first(), a.raw());
    let b = birth::new_particle(&mut t, emitter, &mut stream, 0x1234).unwrap();
    assert_eq!(t.particles.get(b).unwrap().next, a.raw());
    assert_eq!(t.emitters.get(emitter).unwrap().first(), b.raw());
    // The first short is the second draw back, give or take the scale's
    // rounding (the first draw chose the variant).
    let mut s = 0;
    let _ = birth::draw(&mut s);
    let d = birth::draw(&mut s);
    let r0 = t.particles.get(a).unwrap().random[0];
    assert!((i32::from(r0) - d as i32).abs() <= 1, "{r0} against {d}");
}

#[test]
fn a_full_pool_draws_nothing() {
    let mut t = ParticleTable::with_capacity(1, 4, 4);
    let mut e = Emitter::default();
    e.set_first(NONE);
    let emitter = t.emitters.alloc(e).unwrap();
    let mut stream = 0;
    assert!(birth::new_particle(&mut t, emitter, &mut stream, 1).is_some());
    let before = stream;
    assert!(birth::new_particle(&mut t, emitter, &mut stream, 1).is_none());
    assert_eq!(stream, before);
}

#[test]
fn lifespan_and_spin_follow_the_prologue_of_the_shape_stage() {
    let mut p = Particle::default();
    birth::finish(&mut p, 2.0, 360.0);
    assert_eq!(p.rate, 0.5);
    assert_eq!(p.spin, 360.0 * birth::TURNS_PER_DEGREE);
    birth::finish(&mut p, 0.0, 0.0);
    assert_eq!(p.rate, 1.0 / birth::LIFESPAN_FLOOR, "a short life is held to the floor");
}

#[test]
fn the_accumulator_owes_whole_births() {
    let mut acc = 0.0;
    assert_eq!(birth::owed(&mut acc, 0.4), 0);
    assert_eq!(birth::owed(&mut acc, 0.4), 0);
    assert_eq!(birth::owed(&mut acc, 0.4), 1, "1.2 owes one");
    assert!((acc - 0.2).abs() < 1e-6);
    let mut acc = 0.0;
    assert_eq!(birth::owed(&mut acc, 2.5), 2);
}

/// An environment of one system of one emitter, born moving along the
/// start's direction.
struct Spec {
    rest: bool,
}

impl Env for Spec {
    fn rest_query(&mut self, _: &Particle) -> bool {
        self.rest
    }
    fn death(&mut self, _: &Particle, _: Handle, _: Handle) {}
    fn movement(&mut self, _: u32, _: Handle, _: u32, _: f32) {}
}

impl StepEnv for Spec {
    fn systems(&mut self, effect: u32) -> Option<Vec<SystemSpec>> {
        (effect == 1).then(|| {
            vec![SystemSpec {
                flags: 0,
                emitters: vec![EmitterSpec { tag: 9, rate: 2.0, lifespan: 0.2, spin: 90.0, emit_ticks: 3 }],
                expire_emitter: false,
                wrap_on_emission: false,
                tag_data: 0,
                emission: 0.0,
            }]
        })
    }
    fn finish_birth(&mut self, newborn: &mut Particle, birth: Birth<'_>) -> bool {
        // A shape that draws from the start's stream, as the retail one does.
        let speed = birth::draw(birth.stream) as f32 / 65536.0;
        newborn.position = birth.place.position;
        newborn.velocity = birth.place.direction.map(|d| d * speed);
        true
    }
}

fn place() -> Place {
    Place { position: [10.0, 0.0, 0.0], direction: [0.0, 0.0, 1.0], owner: 5 }
}

fn views(s: &Stepper) -> Vec<(u32, [f32; 3], u16)> {
    s.read().map(|v| (v.handle, v.position, v.random[0])).collect()
}

#[test]
fn the_same_start_and_seed_give_the_same_particles_whenever_they_are_stepped() {
    let run = |seed: u64| {
        let mut s = Stepper::new();
        let mut env = Spec { rest: false };
        s.start(&mut env, 1, place(), seed);
        for _ in 0..4 {
            s.tick(&mut env);
        }
        views(&s)
    };
    assert_eq!(run(7), run(7));
    assert_ne!(run(7), run(8), "another seed gives other draws");
    assert!(!run(7).is_empty());
}

#[test]
fn particles_move_by_their_velocity_and_the_read_gives_the_previous_place() {
    let mut s = Stepper::new();
    let mut env = Spec { rest: false };
    s.start(&mut env, 1, place(), 3);
    s.tick(&mut env);
    let first: Vec<_> = s.read().collect();
    assert_eq!(first.len(), 2, "a rate of two births two");
    assert!(first.iter().all(|v| v.owner == 5 && v.tag == 9 && v.effect == 1));
    s.tick(&mut env);
    for v in s.read() {
        if first.iter().any(|f| f.handle == v.handle) {
            let f = first.iter().find(|f| f.handle == v.handle).unwrap();
            assert_eq!(v.previous, f.position, "the previous place is last tick's");
        }
    }
    assert!(s.read().count() >= 2);
}

#[test]
fn a_finished_system_is_released_and_the_table_empties() {
    let mut s = Stepper::new();
    let mut env = Spec { rest: false };
    s.start(&mut env, 1, place(), 1);
    for _ in 0..200 {
        s.tick(&mut env);
    }
    assert_eq!(s.systems(), 0);
    assert!(s.is_empty());
    let t = s.table();
    assert_eq!((t.particles.len(), t.emitters.len(), t.systems.len()), (0, 0, 0));
}

#[test]
fn an_effect_the_env_does_not_answer_is_a_named_gap() {
    let mut s = Stepper::new();
    s.start(&mut Spec { rest: false }, 99, place(), 1);
    assert!(s.gaps.contains(&99));
    assert_eq!(s.systems(), 0);
}

#[test]
fn clear_empties_the_stepper_for_a_rebuild() {
    let mut s = Stepper::new();
    let mut env = Spec { rest: false };
    s.start(&mut env, 1, place(), 1);
    s.tick(&mut env);
    s.clear();
    assert!(s.is_empty());
    assert_eq!(s.systems(), 0);
    s.start(&mut env, 1, place(), 1);
    s.tick(&mut env);
    assert!(!s.is_empty());
}

#[test]
fn the_tick_is_the_games() {
    assert_eq!(TICK, 1.0f32 / 30.0);
}

#[test]
fn the_table_saves_and_restores_through_its_store() {
    let shared: Shared = Default::default();
    {
        let mut t = lock(&shared);
        let mut e = Emitter::default();
        e.set_first(NONE);
        t.emitters.alloc(e).unwrap();
        t.particles.alloc(particle(0.5, 1.0)).unwrap();
        t.systems.alloc(System::default()).unwrap();
    }
    let mut world = World::default();
    world.attach(Box::new(ParticleStore(shared.clone()))).unwrap();
    let saved = world.save();
    let hash = world.sim_hash();
    // Change the table, then restore the save over it.
    lock(&shared).particles.alloc(particle(0.9, 1.0)).unwrap();
    assert_ne!(world.sim_hash(), hash);
    world.restore_into(&saved).unwrap();
    assert_eq!(world.sim_hash(), hash);
    assert_eq!(lock(&shared).particles.len(), 1);
    let store = ParticleStore(shared);
    assert_eq!(store.kind(), sim_world::kind::PARTICLES);
}
