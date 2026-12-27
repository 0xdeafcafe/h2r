//! The rendered preview's pure parts: refusals in words, Studio's
//! particles as mirror births, the camera agreeing with the schematic's,
//! and a particle's **In use**. The GPU draw itself is the game's
//! (`native_render::particle_compute`, tested there).

use map::TagId;

use super::*;
use crate::app::fx::{Event, System as FxSystem};

const SMOKE: TagId = TagId(0xe100_0001);
const SPARK: TagId = TagId(0xe100_0002);

fn system(index: u32, particle: TagId) -> FxSystem {
    FxSystem {
        index,
        element: Vec::new(),
        particle,
        location: 0,
        environment: 0,
        emitters: Vec::new(),
    }
}

fn effect(events: Vec<Vec<FxSystem>>) -> Effect {
    Effect {
        locations: Vec::new(),
        loop_start_event: -1,
        looping_sound: TagId::NULL,
        events: events
            .into_iter()
            .enumerate()
            .map(|(i, systems)| Event {
                index: i as u32,
                element: Vec::new(),
                skip_fraction: 0.0,
                delay: [0.0; 2],
                duration: [1.0; 2],
                parts: Vec::new(),
                beams: 0,
                accelerations: 0,
                systems,
            })
            .collect(),
    }
}

fn dot(event: usize, system: usize, lived: f32) -> Dot {
    Dot {
        position: [1.0, 2.0, 3.0],
        age: lived / 2.0,
        random: [0.1, 0.2, 0.3, 0.9],
        event,
        system,
        emitter: 0,
        life: 2.0,
        lived,
        velocity: [0.0, 0.0, 4.0],
        system_age: 0.75,
    }
}

#[test]
fn the_engine_constants_are_the_executables_values() {
    // `[0x43f17c]` is 0x40c90fdb, `[0x4123ec]` a quarter turn.
    assert_eq!(ANGLE_SCALE.to_bits(), 0x40c9_0fdb);
    assert_eq!(SPIN, std::f32::consts::FRAC_PI_2);
    assert!((TINT_SCALE - 1.0 / 255.0 * 255.0 * 2.0).abs() < 1e-6);
}

#[test]
fn a_refusal_is_said_in_words_and_keeps_its_name() {
    let t = refusal("template_overlay");
    assert!(t.contains("overlay") && t.ends_with("(template_overlay)"), "{t}");
    assert!(refusal("template_unnamed").contains("names no shader template"));
    assert!(refusal("animated_constants").contains("animated"));
    assert!(refusal("something_new").ends_with("(something_new)"));
}

#[test]
fn a_particle_is_born_at_its_own_age_with_its_lanes() {
    let s = birth(&dot(0, 0, 0.5), 3.0, 7);
    assert_eq!(s.position, [1.0, 2.0, 3.0]);
    assert_eq!((s.age, s.lifetime, s.id), (0.5, 2.0, 7));
    assert_eq!(s.velocity, [0.0; 3], "a mirror integrates nothing");
    assert_eq!(s.random, [0.1, 0.2, 0.3, 0.9]);
    assert_eq!(s.axis, [0.0, 0.0, 4.0], "the velocity is the axis");
    assert_eq!(s.tint, WHITE);
    // The held lanes in `HELD_INPUTS` order: 4 the system's age, 7 the
    // location's emission, 8 the clock, 12 and 13 the view terms.
    assert_eq!(HELD_INPUTS[0], 4);
    assert_eq!(s.guest[0], 0.75);
    assert_eq!(s.guest[3], 1.0);
    assert_eq!(s.guest[4], 3.0);
    assert_eq!((s.guest[7], s.guest[8]), (0.5, 0.5));
    // Input 11, the spin phase, wraps the third draw plus the age.
    assert!((s.spin - (0.3 + 0.25f32).fract()).abs() < 1e-6);
    // Still: an axis straight up, not zero.
    let still = Dot { velocity: [0.0; 3], ..dot(0, 0, 0.5) };
    assert_eq!(birth(&still, 0.0, 1).axis, [0.0, 0.0, 1.0]);
}

#[test]
fn the_word_flips_and_picks_from_the_particles_draws() {
    assert_eq!(words([0.0, 0.0, 0.0, 0.0]), 0);
    assert_eq!(words([0.0, 0.0, 0.0, 0.5]), 1);
    assert_eq!(words([0.0, 0.0, 1.0, 0.0]) >> 16, 65535);
}

#[test]
fn births_are_grouped_by_the_particle_their_system_draws() {
    let e = effect(vec![
        vec![system(0, SMOKE), system(1, TagId::NULL)],
        vec![system(0, SPARK), system(1, SMOKE)],
    ]);
    let dots = [dot(1, 0, 0.1), dot(0, 0, 0.2), dot(0, 1, 0.3), dot(1, 1, 0.4), dot(5, 0, 0.5)];
    let by = births_by_particle(&e, &dots, 1.0);
    assert_eq!(particles(&by), [SPARK, SMOKE], "first named first; no particle and no event are skipped");
    let ages: Vec<f32> = by[1].births.iter().map(|s| s.age).collect();
    assert_eq!(ages, [0.2, 0.4], "both of smoke's systems are one draw");
    assert_eq!(by[1].look, Look::ONE);
}

#[test]
fn looks_a_hair_apart_are_drawn_as_one() {
    let look = |alpha, size| Look { alpha, size };
    assert!(look(0.5, 2.0).apart(look(0.52, 2.05)) <= 1.0);
    assert!(look(0.5, 2.0).apart(look(0.6, 2.0)) > 1.0, "a tenth of the alpha is seen");
    assert!(look(0.5, 2.0).apart(look(0.5, 2.5)) > 1.0);
    assert!(look(1.0, 0.0).apart(look(1.0, 0.0)) <= 1.0, "nothing across is no trouble");
}

#[test]
fn a_batch_s_key_is_another_one_for_another_look_or_tint() {
    let key = |b: &Batch| {
        let mut out = Vec::new();
        b.key(&mut out);
        out
    };
    let one = Batch { particle: SMOKE, look: Look::ONE, births: vec![birth(&dot(0, 0, 0.5), 0.0, 1)] };
    let mut other = one.clone();
    assert_eq!(key(&one), key(&other));
    other.births[0].tint = 0x0000_80ff;
    assert_ne!(key(&one), key(&other));
    let fainter = Batch { look: Look { alpha: 0.5, size: 1.0 }, ..one.clone() };
    assert_ne!(key(&one), key(&fainter));
}

#[test]
fn a_strip_crosses_one_life_birth_on_the_left() {
    let s = strip(5, 1.0, 0.5);
    assert_eq!(s.len(), 5);
    assert_eq!(s[0].age, 0.0);
    assert!(s[4].age < 1.0 && s[4].age > 0.99, "the last is just before death");
    assert!(s.windows(2).all(|w| w[1].age > w[0].age));
    assert_eq!(s[0].position[1], 1.0);
    assert_eq!(s[4].position[1], -1.0);
    assert_eq!(strip_y(4.0, 5, 0.5), -1.0);
    // The strip camera looks along +x, so -y is the screen's right.
    let c = strip_camera(5, 0.5, [400, 200]);
    let m = c.view_projection();
    let x = |p: [f32; 3]| {
        let v = frame_scene::transform(&m, [p[0], p[1], p[2], 1.0]);
        v[0] / v[3]
    };
    assert!(x(s[0].position) < 0.0 && x(s[4].position) > 0.0);
    assert!(x(s[0].position) > -0.95 && x(s[4].position) < 0.95, "the strip fits the width");
}

#[test]
fn the_rendered_camera_sees_what_the_schematic_draws() {
    let (yaw, pitch, distance) = (0.6, 0.35, 4.0);
    let c = orbit_camera(yaw, pitch, distance, [256, 256]);
    let m = c.view_projection();
    for p in [[0.0, 0.0, 0.0], [0.5, -0.25, 0.3], [-1.0, 1.0, 0.2]] {
        let v = frame_scene::transform(&m, [p[0], p[1], p[2], 1.0]);
        let ndc = [v[0] / v[3], v[1] / v[3]];
        let ([x, y], z) = preview::project(p, yaw, pitch, distance).expect("in front");
        assert!((0.5 + 0.5 * ndc[0] - x).abs() < 1e-4, "{p:?}: x {ndc:?} vs {x}");
        assert!((0.5 - 0.5 * ndc[1] - y).abs() < 1e-4, "{p:?}: y {ndc:?} vs {y}");
        assert!((v[3] - z).abs() < 1e-3, "the depth is the schematic's");
    }
}

#[test]
fn a_particles_uses_are_the_systems_that_emit_it() {
    let a = TagId(0xe200_0001);
    let b = TagId(0xe200_0002);
    let effects = [
        (a, effect(vec![vec![system(0, SPARK)], vec![system(0, SMOKE), system(3, SMOKE)]])),
        (b, effect(vec![vec![system(0, SPARK)]])),
    ];
    assert_eq!(
        uses(SMOKE, &effects),
        [Use { effect: a, event: 1, system: 0 }, Use { effect: a, event: 1, system: 3 }]
    );
    assert_eq!(uses(SPARK, &effects).len(), 2);
    assert!(uses(TagId(0xe100_0099), &effects).is_empty());
}
