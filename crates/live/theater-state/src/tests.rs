use film::state::{BlockEncoder, EffectStart, Frame, NONE, Object, Player, Unit};
use frame_scene::effect::EffectMaterial;
use sim_effects::particle::records::Particle;
use sim_effects::particle::stepper::{EmitterSpec, Place, SystemSpec};

use crate::camera::{CameraGap, Mode, Rig};
use crate::capture::{Capture, Tables};
use crate::particles::{EffectDefs, Looks, MAX_LIFE_TICKS, SystemDef};
use crate::playback::{Memory, Playback, Track};
use crate::scene::{self, Model, Models, Part};

const UNIT: u32 = 0xe0ff_0001;
const PLAYER: u32 = 0xec70_0000;
const SPARKS: u32 = 0xe600_0010;
const BIPED_TAG: u32 = 0xe100_0042;

fn unit_at(x: f32) -> Object {
    let mut o = Object::new(UNIT);
    o.tag = BIPED_TAG;
    o.transform.position = [x, 0.0, 0.0];
    o.transform.forward = [1.0, 0.0, 0.0];
    o.transform.up = [0.0, 0.0, 1.0];
    o.transform.scale = 1.0;
    o.sphere = [x, 0.0, 0.5, 1.0];
    let mut root = [0f32; 13];
    root[0] = 1.0;
    root[1] = 1.0;
    root[5] = 1.0;
    root[9] = 1.0;
    root[10] = x;
    o.nodes = vec![film::state::Node(root)];
    o.unit = Some(Unit { player: PLAYER, actor: NONE, team: 0, seat: -1, weapon: NONE, aim: [0.0, 1.0, 0.0] });
    o
}

/// A film of `ticks` ticks: the unit walks along x a tenth a tick, jumps to
/// x = 100 at tick 40, and an effect starts at ticks 5 and 170.
fn frame(tick: u32) -> Frame {
    let x = if tick >= 40 { 100.0 } else { tick as f32 * 0.1 };
    let mut f = Frame {
        tick,
        objects: vec![unit_at(x)],
        players: vec![Player {
            id: PLAYER,
            name: "Arbiter".into(),
            team: 0,
            unit: UNIT,
            local_user: 0,
            camo: 0,
            spawn_grace: 0,
        }],
        ..Default::default()
    };
    if tick == 5 || tick == 170 {
        f.effects.push(EffectStart {
            id: 0xe500_0000 | tick,
            tag: SPARKS,
            object: UNIT,
            position: None,
            direction: Some([0.0, 0.0, 1.0]),
            seed: 0xdead_beef_0000_0000 | u64::from(tick),
        });
    }
    f
}

fn track(ticks: u32) -> Track<Memory> {
    let mut memory = Memory::default();
    let mut enc = BlockEncoder::new();
    for tick in 1..=ticks {
        if enc.is_full() {
            memory.push(enc.finish().unwrap()).unwrap();
        }
        enc.push(&frame(tick)).unwrap();
    }
    memory.push(enc.finish().unwrap()).unwrap();
    Track::new(memory)
}

struct Defs(Vec<SystemDef>);

impl EffectDefs for Defs {
    fn systems(&self, tag: u32) -> Option<&[SystemDef]> {
        (tag == SPARKS).then_some(&self.0[..])
    }
    /// A shape that draws its speed from the start's stream, as retail's
    /// shape stage draws from it.
    fn finish_birth(&self, _: u32, _: usize, _: usize, newborn: &mut Particle, place: &Place, stream: &mut u32) -> bool {
        let speed = 1.0 + 2.0 * (sim_effects::particle::birth::draw(stream) as f32 / 65536.0);
        newborn.position = place.position;
        newborn.velocity = place.direction.map(|d| d * speed);
        true
    }
    fn rest_query(&self, _: &Particle) -> bool {
        false
    }
}

fn defs() -> Defs {
    Defs(vec![SystemDef {
        spec: SystemSpec {
            flags: 0,
            emitters: vec![EmitterSpec { tag: 0xe700_0001, rate: 4.0, lifespan: 1.0, spin: 90.0, emit_ticks: 6 }],
            expire_emitter: false,
            wrap_on_emission: false,
            tag_data: 0,
            emission: 0.0,
        },
        looks: vec![Looks {
            size: 0.1,
            material: EffectMaterial { bitmap: 0xe800_0001, image: 0, blend: 3, flags: 0, map_flags: 0 },
            colour: 0xff_ffa0_40,
        }],
    }])
}

/// The sparks at the clock's tick, unblended.
fn sparks<B: crate::playback::Blocks>(p: &Playback<B>) -> Vec<crate::particles::Spark> {
    p.particles.draw(0.0).collect()
}

#[test]
fn the_same_film_gives_the_same_sparks_at_any_frame_rate() {
    let d = defs();
    let mut runs = Vec::new();
    for fps in [30.0f32, 60.0, 120.0, 144.0] {
        let mut p = Playback::new(track(300), &d).unwrap();
        while p.clock.tick < 20 {
            p.advance(1.0 / fps, &d).unwrap();
        }
        assert_eq!(p.clock.tick, 20, "at {fps} fps");
        runs.push(sparks(&p));
    }
    assert!(!runs[0].is_empty());
    for run in &runs[1..] {
        assert_eq!(run, &runs[0]);
    }
    // A tick at a time, paused, is the same again.
    let mut p = Playback::new(track(300), &d).unwrap();
    p.clock.paused = true;
    for _ in 1..20 {
        p.step(&d).unwrap();
    }
    assert_eq!(sparks(&p), runs[0]);
}

#[test]
fn a_seek_shows_the_sparks_a_straight_run_shows() {
    let d = defs();
    let mut straight = Playback::new(track(400), &d).unwrap();
    for _ in 1..180 {
        straight.step(&d).unwrap();
    }
    assert_eq!(straight.clock.tick, 180);
    let mut jumped = Playback::new(track(400), &d).unwrap();
    jumped.seek(180, &d).unwrap();
    assert_eq!(sparks(&jumped), sparks(&straight));
    assert!(!sparks(&jumped).is_empty());
    // Back to before any start: nothing alive.
    jumped.seek(3, &d).unwrap();
    assert!(jumped.particles.is_empty());
    assert!(MAX_LIFE_TICKS >= 60);
}

#[test]
fn an_unknown_effect_tag_is_named_and_draws_nothing() {
    let none = Defs(Vec::new());
    struct Nothing;
    impl EffectDefs for Nothing {
        fn systems(&self, _: u32) -> Option<&[SystemDef]> {
            None
        }
        fn finish_birth(&self, _: u32, _: usize, _: usize, _: &mut Particle, _: &Place, _: &mut u32) -> bool {
            false
        }
        fn rest_query(&self, _: &Particle) -> bool {
            false
        }
    }
    let mut p = Playback::new(track(50), &none).unwrap();
    p.seek(10, &Nothing).unwrap();
    assert!(p.particles.is_empty());
    assert!(p.particles.missing.contains(&SPARKS));
}

#[test]
fn drawing_blends_between_ticks_and_snaps_a_teleport() {
    let d = defs();
    let mut p = Playback::new(track(100), &d).unwrap();
    p.seek(10, &d).unwrap();
    p.advance(0.5 / 30.0, &d).unwrap();
    let s = p.sample().unwrap();
    let pose = s.object(UNIT).unwrap();
    assert!((pose.transform.position[0] - 1.05).abs() < 1e-3, "{:?}", pose.transform.position);
    assert!((pose.nodes[0][10] - 1.05).abs() < 1e-3);
    // Tick 39 to 40 jumps 96 units: drawn at tick 39's place, not between.
    p.seek(39, &d).unwrap();
    p.advance(0.5 / 30.0, &d).unwrap();
    let pose = p.sample().unwrap().object(UNIT).unwrap();
    assert!((pose.transform.position[0] - 3.9).abs() < 1e-3);
}

#[test]
fn the_clock_holds_at_the_tracks_end() {
    let d = defs();
    let mut p = Playback::new(track(20), &d).unwrap();
    p.advance(10.0, &d).unwrap();
    assert_eq!(p.clock.tick, 20);
    assert!(p.sample().unwrap().next.is_none());
}

#[test]
fn third_person_follows_the_players_unit_and_first_person_waits_on_its_seam() {
    let d = defs();
    let mut p = Playback::new(track(30), &d).unwrap();
    p.seek(10, &d).unwrap();
    let mut rig = Rig::default();
    rig.mode = Mode::ThirdPerson { player: PLAYER };
    let (camera, gap) = rig.camera(&p.sample().unwrap());
    assert_eq!(gap, None);
    // Behind the unit along its aim (+y), above its origin.
    assert!((camera.position[0] - 1.0).abs() < 1e-3 && camera.position[1] < -2.0);
    assert_eq!(camera.forward, [0.0, 1.0, 0.0]);
    rig.mode = Mode::FirstPerson { player: PLAYER };
    let (held, gap) = rig.camera(&p.sample().unwrap());
    assert_eq!(gap, Some(CameraGap::FirstPersonPending));
    assert_eq!(held, camera, "a gap keeps the last camera");
    rig.mode = Mode::ThirdPerson { player: 0x1234 };
    assert_eq!(rig.camera(&p.sample().unwrap()).1, Some(CameraGap::NoPlayer(0x1234)));
}

struct OneModel(Vec<Part>);

impl Models for OneModel {
    fn model(&self, tag: u32, _: &[u8]) -> Option<Model<'_>> {
        (tag == BIPED_TAG).then(|| Model { model: 0xe900_0001, parts: &self.0 })
    }
}

#[test]
fn a_sample_builds_a_scene_with_no_sim() {
    let d = defs();
    let mut p = Playback::new(track(30), &d).unwrap();
    p.seek(12, &d).unwrap();
    let models = OneModel(vec![Part {
        key: frame_scene::ItemKey { record: 0, shader: 0xea00_0001, section: 0, part: 0, implementation: 0 },
        layer: 3,
        flags: frame_scene::PartFlags::NONE,
        rows: vec![[1.0, 0.0, 0.0, 0.0]],
    }]);
    let mut rig = Rig::default();
    let sample = p.sample().unwrap();
    let (camera, _) = rig.camera(&sample);
    let mut builder = frame_scene::SceneBuilder::new(frame_scene::FreeList::new());
    let mut gaps = scene::Gaps::default();
    let id = frame_scene::SceneId { map_epoch: 1, frame: 1, tick: 12 };
    let built = scene::scene(&mut builder, id, camera, &sample, p.particles.draw(sample.alpha), &models, &mut gaps)
        .unwrap()
        .unwrap();
    assert_eq!(built.instances.len(), 1);
    assert_eq!(built.parts.len(), 1);
    assert_eq!(built.views[0].effects.len(), p.particles.len());
    assert!(gaps.missing.is_empty() && gaps.refused == 0);
    // A tag the renderer has not mounted is named, not drawn.
    let mut gaps = scene::Gaps::default();
    struct Nothing;
    impl Models for Nothing {
        fn model(&self, _: u32, _: &[u8]) -> Option<Model<'_>> {
            None
        }
    }
    let id = frame_scene::SceneId { map_epoch: 1, frame: 2, tick: 12 };
    let built = scene::scene(&mut builder, id, camera, &sample, std::iter::empty(), &Nothing, &mut gaps).unwrap().unwrap();
    assert!(built.instances.is_empty());
    assert!(gaps.missing.contains(&BIPED_TAG));
}

#[test]
fn capture_reads_the_objects_through_sim_state() {
    use guest_layout::object::header;
    use guest_layout::{Object as Body, ObjectType};
    let mut pool = sim_objects::synth::Pool::new();
    let id = pool.add(4, 0x8004, ObjectType::Crate, header::ACTIVE);
    let b = pool.body(4);
    b.set(&mut pool.ram, Body::POSITION, [1.0, 2.0, 3.0]).unwrap();
    b.set(&mut pool.ram, Body::FORWARD, [0.0, 1.0, 0.0]).unwrap();
    b.set(&mut pool.ram, Body::UP, [0.0, 0.0, 1.0]).unwrap();
    b.set(&mut pool.ram, Body::SCALE, 1.0).unwrap();
    b.set(&mut pool.ram, Body::BOUND_RADIUS, 0.75).unwrap();
    let players = sim_state::PlayersState::default();
    let tables = Tables { players: &players, events: &[], effects: None, sounds: None };
    let mut capture = Capture::new();
    let frame = capture.frame(&pool.ram, 7, &tables).unwrap();
    assert_eq!(frame.tick, 7);
    let o = frame.object(id.raw()).unwrap();
    assert_eq!(o.kind, ObjectType::Crate as u8);
    assert_eq!(o.transform.position, [1.0, 2.0, 3.0]);
    assert_eq!(o.sphere[3], 0.75);
    assert!(o.unit.is_none() && o.nodes.is_empty());
    // The frame round-trips through a block.
    let mut enc = BlockEncoder::new();
    enc.push(&frame).unwrap();
    let decoded = film::state::decode_block(&enc.finish().unwrap()).unwrap();
    assert_eq!(decoded, vec![frame.quantised()]);
}
