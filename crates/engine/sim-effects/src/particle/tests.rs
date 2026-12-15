use sim_world::{Handle, Store, World};

use super::birth;
use super::records::{Emitter, Image, NONE, Particle, System, flag, system_flag};
use super::emitter::{BirthEvent, Ground, Interface, Tail};
use super::shape::Retail;
use super::stepper::{Env as StepEnv, Place, Scene, Stepper, SystemSpec, TICK};
use super::table::{EMITTERS, PARTICLES, ParticleLimits, ParticleStore, ParticleTable, Shared, lock};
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
    assert_eq!(p.colour, u32::from_le_bytes(bytes[0x3c..0x40].try_into().unwrap()));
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
    assert_eq!(p.system_age, 0x1234);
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

/// An environment whose one effect has one system with no emitters: the
/// births themselves are checked against the lifted code
/// (`engine/tests/particle_emitter_differential.rs`).
struct Spec;

impl Env for Spec {
    fn rest_query(&mut self, _: &Particle) -> bool {
        false
    }
    fn death(&mut self, _: &Particle, _: Handle, _: Handle) {}
    fn movement(&mut self, _: u32, _: Handle, _: u32, _: f32) {}
}

impl Tail for Spec {
    fn interface(&mut self, _: u32) -> Option<Interface> {
        None
    }
    fn ground(&mut self, _: [f32; 3], _: [f32; 3]) -> Option<Ground> {
        None
    }
    fn event(&mut self, _: BirthEvent) {}
}

impl StepEnv for Spec {
    fn systems(&mut self, effect: u32) -> Option<Vec<SystemSpec>> {
        (effect == 1).then(|| vec![SystemSpec { flags: 0, entry: 0, emitters: vec![], tag_data: 0, span: None }])
    }
    fn child(&mut self, _: u32) -> Option<SystemSpec> {
        None
    }
    fn scene(&self) -> Scene {
        Scene::default()
    }
}

/// An empty retail space.
struct Empty;

impl Retail for Empty {
    fn byte(&self, _: u32) -> u8 {
        0
    }
}

fn place() -> Place {
    Place { position: [10.0, 0.0, 0.0], direction: [0.0, 0.0, 1.0], owner: 5 }
}

#[test]
fn a_start_makes_a_system_and_a_finished_one_is_released() {
    let mut s = Stepper::new();
    let mut env = Spec;
    s.start(&mut env, &Empty, 1, place(), 1);
    assert_eq!(s.systems(), 1);
    assert_eq!(s.table().systems.len(), 1);
    s.tick(&mut env, &Empty);
    assert_eq!(s.systems(), 0);
    let t = s.table();
    assert_eq!((t.particles.len(), t.emitters.len(), t.systems.len()), (0, 0, 0));
}

#[test]
fn an_effect_the_env_does_not_answer_is_a_named_gap() {
    let mut s = Stepper::new();
    s.start(&mut Spec, &Empty, 99, place(), 1);
    assert!(s.gaps.contains(&99));
    assert_eq!(s.systems(), 0);
}

#[test]
fn clear_empties_the_stepper_for_a_rebuild() {
    let mut s = Stepper::new();
    let mut env = Spec;
    s.start(&mut env, &Empty, 1, place(), 1);
    s.clear();
    assert_eq!(s.systems(), 0);
    assert_eq!(s.table().systems.len(), 0);
}

#[test]
fn a_place_is_an_orthonormal_basis_with_the_direction_first() {
    let r = place().record();
    assert_eq!(r.position, [10.0, 0.0, 0.0]);
    assert_eq!(&r.matrix[0..3], &[0.0, 0.0, 1.0]);
    let dot = |a: usize, b: usize| (0..3).map(|i| r.matrix[a * 3 + i] * r.matrix[b * 3 + i]).sum::<f32>();
    assert!(dot(0, 1).abs() < 1e-6 && dot(0, 2).abs() < 1e-6 && dot(1, 2).abs() < 1e-6);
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

#[test]
fn locations_round_trip_through_the_section() {
    let mut t = ParticleTable::with_capacity(8, 8, 8);
    let mut l = super::records::LocationRecord::default();
    l.set_word(4, NONE);
    l.set_emission(0.5);
    let h = t.locations.alloc(l).expect("a free slot");
    let back = t.decode(ParticleTable::VERSION, &t.encode()).expect("decodes");
    assert_eq!(back.locations.get(h).map(|l| l.emission()), Some(0.5));
    assert_eq!(back.locations.get(h).map(|l| l.first()), Some(NONE));
    assert_eq!(back.encode(), t.encode());
}

/// `datum_delete` clears the salt word only: a freed particle keeps its
/// body, with the edits made before the free.
#[test]
fn a_freed_particle_keeps_its_body_and_only_its_salt_clears() {
    use super::table::Slab;
    use guest_layout::{FlatRam, Mem, MemMut};
    const BASE: u32 = 0x004e_0000;
    const GLOBAL: u32 = BASE;
    const HEADER: u32 = BASE + 0x1000;
    const BITMAP: u32 = BASE + 0x1800;
    const DATA: u32 = BASE + 0x2000;
    let size = Particle::SIZE as u32;
    let mut ram = FlatRam::new(BASE, 0x10_0000);
    let w = |ram: &mut FlatRam, at: u32, v: &[u8]| ram.write_bytes(at, v).unwrap();
    w(&mut ram, GLOBAL, &HEADER.to_le_bytes());
    w(&mut ram, HEADER, &0x7061u16.to_le_bytes());
    w(&mut ram, HEADER + 0x20, &8i32.to_le_bytes());
    w(&mut ram, HEADER + 0x24, &(size as i32).to_le_bytes());
    w(&mut ram, HEADER + 0x34, &2i32.to_le_bytes());
    w(&mut ram, HEADER + 0x38, &2i32.to_le_bytes());
    w(&mut ram, HEADER + 0x3c, &2i32.to_le_bytes());
    w(&mut ram, HEADER + 0x40, &0xf063u16.to_le_bytes());
    w(&mut ram, HEADER + 0x44, &DATA.to_le_bytes());
    w(&mut ram, HEADER + 0x48, &BITMAP.to_le_bytes());
    w(&mut ram, BITMAP, &0b11u32.to_le_bytes());
    for (slot, salt) in [(0u32, 0xf061u16), (1, 0xf062)] {
        let at = DATA + slot * size;
        w(&mut ram, at, &salt.to_le_bytes());
        w(&mut ram, at + 2, &vec![slot as u8 + 1; size as usize - 2]);
    }
    let mut slab: Slab<Particle> = Slab::import(&ram, GLOBAL).unwrap().unwrap();
    let h = slab.at_chain(1).unwrap();
    slab.get_mut(h).unwrap().next = 0x1234_5678;
    let want = slab.get(h).unwrap().to_retail();
    slab.free(h).unwrap();
    slab.scatter(&mut ram, GLOBAL).unwrap();
    let mut after = vec![0u8; size as usize];
    ram.read_bytes(DATA + size, &mut after).unwrap();
    assert_eq!(&after[..2], &[0, 0], "the salt clears");
    assert_eq!(&after[2..], &want[2..], "the body, edits included, is not zeroed");
    assert_ne!(&after[2..], &vec![0u8; size as usize - 2][..]);
}

#[test]
fn the_default_table_is_retails_and_the_stepper_holds_more() {
    assert_eq!(ParticleLimits::default(), ParticleLimits::RETAIL);
    assert_eq!(
        ParticleTable::new().limits(),
        ParticleLimits { particles: 1024, emitters: 256, systems: 128, locations: 256 }
    );
    assert_eq!(Stepper::new().table().limits(), ParticleLimits::RAISED);
}

/// A raised table hands out the handles a retail one does, in its order,
/// and goes on past retail's count; a full pool refuses and counts it.
#[test]
fn a_raised_table_allocates_past_retail_with_retails_handles_below_it() {
    let n = ParticleLimits::RETAIL.particles;
    let mut retail = ParticleTable::new();
    let mut raised = ParticleTable::with_limits(ParticleLimits::RAISED);
    let a: Vec<Handle> = (0..n).map(|_| retail.particles.alloc(Particle::default()).unwrap()).collect();
    let b: Vec<Handle> = (0..n + 16).map(|_| raised.particles.alloc(Particle::default()).unwrap()).collect();
    assert_eq!(a[..], b[..n as usize]);
    assert!(b.iter().enumerate().all(|(i, h)| usize::from(h.index()) == i));
    assert_eq!(retail.particles.alloc(Particle::default()), None);
    assert_eq!((retail.particles.dropped(), raised.particles.dropped()), (1, 0));
    // Each pool counts its own refusals.
    for _ in 0..=ParticleLimits::RETAIL.systems {
        retail.systems.alloc(System::default());
    }
    assert_eq!((retail.systems.dropped(), retail.emitters.dropped()), (1, 0));
    // A save and restore keeps every handle; the counts are not state.
    let back = raised.decode(ParticleTable::VERSION, &raised.encode()).unwrap();
    assert_eq!(back.limits(), ParticleLimits::RAISED);
    assert!(b.iter().all(|&h| back.particles.get(h).is_some()));
    assert_eq!(back.particles.dropped(), 0);
}

/// A guest particle array larger than retail's is read and written at its
/// own size; an array not made is retail's, empty.
#[test]
fn a_guest_array_past_retails_size_imports_and_scatters_whole() {
    use guest_layout::{FlatRam, MemMut};
    const HEADER: u32 = 0x0052_0000;
    const BITMAP: u32 = 0x0052_0100;
    const DATA: u32 = 0x0052_1000;
    let capacity = ParticleLimits::RETAIL.particles + 100;
    let mut ram = FlatRam::new(0x0051_0000, 0x10_0000);
    let w = |ram: &mut FlatRam, at: u32, v: &[u8]| ram.write_bytes(at, v).unwrap();
    w(&mut ram, PARTICLES, &HEADER.to_le_bytes());
    w(&mut ram, HEADER, &0x6170u16.to_le_bytes());
    w(&mut ram, HEADER + 0x20, &(capacity as i32).to_le_bytes());
    w(&mut ram, HEADER + 0x24, &(Particle::SIZE as i32).to_le_bytes());
    w(&mut ram, HEADER + 0x40, &0xe170u16.to_le_bytes());
    w(&mut ram, HEADER + 0x44, &DATA.to_le_bytes());
    w(&mut ram, HEADER + 0x48, &BITMAP.to_le_bytes());
    let mut t = ParticleTable::import(&ram).unwrap();
    assert_eq!(t.particles.capacity(), capacity);
    assert_eq!(t.emitters.capacity(), ParticleLimits::RETAIL.emitters);
    let made: Vec<Handle> =
        (0..capacity).map(|i| t.particles.alloc(Particle { age: i as f32, ..Particle::default() }).unwrap()).collect();
    assert_eq!(t.particles.alloc(Particle::default()), None);
    assert_eq!(t.particles.dropped(), 1);
    t.scatter(&mut ram).unwrap();
    let back = ParticleTable::import(&ram).unwrap();
    assert_eq!(back.encode(), t.encode());
    assert_eq!(back.particles.get(made[capacity as usize - 1]).unwrap().age, (capacity - 1) as f32);
    // The emitters' global is still 0: nothing was written for it.
    let mut word = [0u8; 4];
    guest_layout::Mem::read_bytes(&ram, EMITTERS, &mut word).unwrap();
    assert_eq!(word, [0; 4]);
}

// ---- Gaps: a handle or chain word that names a free slot ----

#[test]
fn a_free_slot_is_a_gap_in_the_checked_accessors() {
    let (mut t, _, emitter, handles) = table(system_flag::ACTIVE, &[particle(0.0, 1.0)]);
    let freed = handles[0];
    t.particles.free(freed).unwrap();
    assert!(t.emitters.live(emitter, "test").is_some());
    assert!(t.emitters.chain(emitter.raw(), "test").is_some());
    let live = logging::gap::probe(|| t.particles.live(freed, "test").is_none());
    assert!(live.unwrap_or(true));
    let chain = logging::gap::probe(|| t.particles.chain(freed.raw(), "test").is_none());
    assert!(chain.unwrap_or(true));
    let live_mut = logging::gap::probe(|| t.particles.live_mut(freed, "test").is_none());
    assert!(live_mut.unwrap_or(true));
}

#[test]
fn an_update_of_a_free_system_is_skipped() {
    let (mut t, system, emitter, _) = table(system_flag::ACTIVE, &[particle(0.0, 1.0)]);
    t.systems.free(system).unwrap();
    let mut env = Probe::default();
    let mut bounds = fresh_bounds();
    let c = call(system, emitter, 0.1);
    let got = logging::gap::probe(|| {
        let u = update::update(&mut t, &mut env, &c, &mut bounds);
        (u.died, u.skipped)
    });
    if let Some(got) = got {
        assert_eq!(got, (0, true));
        assert!(env.deaths.is_empty());
    }
}

#[test]
fn an_update_whose_list_reaches_a_free_slot_cuts_the_list_there() {
    let (mut t, system, emitter, handles) = table(system_flag::ACTIVE, &[particle(0.0, 1.0), particle(0.0, 1.0)]);
    t.particles.free(handles[1]).unwrap();
    let mut env = Probe::default();
    let mut bounds = fresh_bounds();
    let c = call(system, emitter, 0.1);
    let got = logging::gap::probe(|| update::update(&mut t, &mut env, &c, &mut bounds).skipped);
    if let Some(skipped) = got {
        assert!(!skipped);
        assert_eq!(t.particles.get(handles[0]).unwrap().next, NONE);
    }
}

#[test]
fn linking_a_location_into_a_free_system_changes_nothing() {
    let (mut t, system, _, _) = table(system_flag::ACTIVE, &[]);
    let loc = t.locations.alloc(Default::default()).unwrap();
    t.systems.free(system).unwrap();
    let done = logging::gap::probe(|| super::clock::link_location(&mut t, system, loc));
    if done.is_some() {
        assert!(t.systems.get(system).is_none());
    }
}
