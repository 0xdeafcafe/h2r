//! `fx.render`'s pure parts: a tag named on another map, the fitted
//! camera, a particle's strip spacing and an effect with nothing to draw.
//! The plan over an emitting effect is `app::fx`'s tests (its invented
//! `effe`); the GPU draw is the game's.

use map::{FourCC, TagId};
use native_render::particle_system::Spawn;

use super::*;

fn particle() -> Particle {
    Particle {
        flags: 0,
        first_sequence: 0,
        sequence_count: 1,
        template: TagId::NULL,
        parameters: Vec::new(),
        props: Vec::new(),
        collision_effect: TagId::NULL,
        death_effect: TagId::NULL,
        systems: Vec::new(),
    }
}

/// Births at `places`, seen `size` across.
fn at(size: f32, places: &[[f32; 3]]) -> [Batch; 1] {
    let births = places.iter().map(|&position| Spawn { position, ..Default::default() }).collect();
    [Batch { particle: TagId(1), look: Look { size, ..Look::ONE }, births }]
}

#[test]
fn a_tag_on_another_map_is_named_by_group_and_path() {
    let k = key("effe:effects/impacts/plasma").unwrap();
    assert_eq!((k.group, k.path.as_str()), (FourCC(*b"effe"), "effects\\impacts\\plasma"));
    let k = key("effects\\impacts\\plasma.prt3").unwrap();
    assert_eq!((k.group, k.path.as_str()), (FourCC(*b"prt3"), "effects\\impacts\\plasma"));
    // A three-letter group is padded, as the files write `sky `.
    assert_eq!(key("sky:sky\\clear").unwrap().group, FourCC(*b"sky "));
    assert!(key("effects\\impacts\\plasma").is_none(), "a path alone names no group");
    assert!(key("").is_none());
}

#[test]
fn the_fitted_camera_holds_the_farthest_birth() {
    assert_eq!(fit_distance(&[]), DISTANCE);
    assert_eq!(fit_distance(&at(1.0, &[[0.0; 3]])), DISTANCE);
    let near = fit_distance(&at(1.0, &[[0.1, 0.0, 0.0]]));
    let far = fit_distance(&at(1.0, &[[0.1, 0.0, 0.0], [0.0, 20.0, 0.0]]));
    assert!(near >= DISTANCE * 0.1 && near < far, "{near} {far}");
    // From `far`, a point 20 out off the view axis is inside the half-angle.
    assert!((20.0f32 / (far - 20.0)).atan() < FOV / 2.0, "{far}");
    assert!(fit_distance(&at(1.0, &[[f32::NAN, 0.0, 0.0]])).is_finite());
    assert!(fit_distance(&at(6.0, &[[0.1, 0.0, 0.0]])) > near, "large ones need more room");
}

#[test]
fn a_particle_alone_is_spaced_by_its_size() {
    let s = alone_spacing(&particle());
    assert!((0.02..=50.0).contains(&s), "{s}");
}

#[test]
fn a_particle_alone_is_a_strip_of_one_life() {
    let p = Subject::Particle { particle: TagId(7), read: particle(), within: None };
    let plan = plan(&p, None, Orbit::default(), [480, 320]);
    assert_eq!(plan.draws.len(), 1);
    assert_eq!(plan.draws[0].particle, TagId(7));
    assert_eq!(plan.particles(), ALONE);
    assert_eq!(plan.length, ALONE_LIFE);
    assert!(matches!(plan.framing, Framing::Alone { n: ALONE, .. }));
    assert!(plan.warnings[0].contains("alone"), "{:?}", plan.warnings);
    // Side on: the camera looks along +x.
    assert_eq!(plan.camera.forward, [1.0, 0.0, 0.0]);
}

#[test]
fn an_effect_with_no_systems_says_so() {
    let e = Effect { locations: Vec::new(), loop_start_event: -1, looping_sound: TagId::NULL, events: Vec::new() };
    assert_eq!(first_burst(&e), None);
    assert_eq!(peak_burst(&e), None);
    let plan = plan(&Subject::Effect(e), None, Orbit::default(), [480, 320]);
    assert!(plan.draws.is_empty());
    assert_eq!(plan.time, 0.0);
    assert!(plan.warnings.iter().any(|w| w.contains("no particle systems")), "{:?}", plan.warnings);
    assert!(matches!(plan.framing, Framing::Orbit { distance: DISTANCE, fitted: true, .. }));
}
