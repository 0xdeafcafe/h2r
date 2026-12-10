//! Phantoms on invented shapes: the flag bits, the hulls and the volumes
//! a Halo 3 physics model's phantoms become. The layouts they are written
//! into are checked in `objects_tests`; the disc tier converts Guardian's
//! man cannons (`h3_store_import_tests`).

use super::*;
use crate::physics_shapes::{PhantomTerms, PhantomVolume, box_points};

const IDENTITY: [[f32; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

fn cube(at: [f32; 3], material: i16) -> Piece {
    Piece { points: box_points([1.0, 1.0, 1.0], &IDENTITY, at), material, flat: false }
}

fn identity(_: i16) -> Transform {
    Transform::IDENTITY
}

fn lift() -> Shapes {
    Shapes {
        materials: vec![("m".into(), "g".into())],
        material_phantoms: vec![-1],
        phantom_types: vec![PhantomTerms { flags: 2, direction: (8.0, 12.5), ..Default::default() }],
        phantoms: vec![PhantomVolume { node: 0, pieces: vec![cube([0.0, 0.0, 4.0], 0)], type_index: 0 }],
        ..Default::default()
    }
}

#[test]
fn flag_bits_that_both_games_list_stay_and_the_others_move_or_are_named() {
    // Players (3), terminals (9), sound scenery (14), crates (15), creatures
    // (16), giants (17), localizes physics (24), no linear damping (25) and
    // reciprocal acceleration (28).
    let h3 = 1 << 3 | 1 << 9 | 1 << 14 | 1 << 15 | 1 << 16 | 1 << 17 | 1 << 24 | 1 << 25 | 1 << 28;
    let (h2, lost) = h2_flags(h3);
    assert_eq!(h2, 1 << 3 | 1 << 15 | 1 << 16 | 1 << 17 | 1 << 24 | 1 << 25);
    assert_eq!(lost, ["ignores_terminals", "ignores_giants", "reciprocal_acceleration"]);
    assert_eq!(h2_flags(0), (0, Vec::new()));
}

#[test]
fn a_box_is_a_hull_and_a_flat_triangle_is_not() {
    let h = hull_of(&Piece { points: box_points([1.0, 2.0, 3.0], &IDENTITY, [10.0, 0.0, 0.0]), material: 0, flat: false })
        .expect("a box");
    assert!((h.volume - 48.0).abs() < 1e-2, "{}", h.volume);
    assert_eq!((h.vertices.len(), h.planes.len()), (8, 6));
    for p in &h.planes {
        let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        assert!((len - 1.0).abs() < 1e-4, "unit normals: {p:?}");
        // Every vertex is on or inside every plane.
        assert!(h.vertices.iter().all(|v| p[0] * v[0] + p[1] * v[1] + p[2] * v[2] + p[3] <= 1e-3), "{p:?}");
    }
    assert!(hull_of(&Piece { points: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], material: 0, flat: true }).is_none());
}

#[test]
fn a_volume_becomes_a_phantom_body_in_the_object_s_space_with_its_type_s_terms() {
    let mut sh = lift();
    sh.phantom_types[0].flags = 1 << 1 | 1 << 14;
    sh.phantom_types[0].sizes = [1, 4];
    sh.phantom_types[0].marker = "lift".into();
    sh.phantom_types[0].hooke = 0.5;
    sh.phantom_types[0].alignment = [1.0, 2.0, 3.0];
    let up = |_: i16| Transform { t: [10.0, 0.0, 0.0], ..Transform::IDENTITY };
    let (ph, losses) = to_phantoms(&sh, &up);
    let ph = ph.expect("a phantom");
    assert_eq!(ph.types.len(), 1);
    let t = &ph.types[0];
    assert_eq!((t.flags, t.sizes, t.marker.as_str()), (1 << 1 | 1 << 15, [1, 4], "lift"));
    assert_eq!((t.direction, t.hookes_law_e, t.alignment), ((8.0, 12.5), 0.5, [1.0, 2.0, 3.0]));
    assert_eq!(ph.bodies.len(), 1);
    let b = &ph.bodies[0];
    assert_eq!((b.node, b.phantom_type, b.pieces.len()), (-1, 0, 1));
    // The cube (centre (0, 0, 4)) moved by the node's translation.
    let (centre, half) = b.pieces[0].aabb();
    assert!((centre[0] - 10.0).abs() < 1e-4 && (centre[2] - 4.0).abs() < 1e-4, "{centre:?}");
    assert!((half[0] - 1.0).abs() < 1e-4, "{half:?}");
    // The terms are named as copied, once; nothing else is lost.
    assert_eq!(losses, [TERMS_COPIED]);
}

#[test]
fn a_shape_with_no_type_takes_its_material_s_and_one_with_neither_is_named() {
    let mut sh = lift();
    sh.phantoms[0].type_index = -1;
    let (ph, losses) = to_phantoms(&sh, &identity);
    assert!(ph.is_none(), "no material names a type");
    assert!(losses.iter().any(|l| l.contains("1 phantom shapes name no phantom type")), "{losses:?}");
    sh.material_phantoms = vec![0];
    let (ph, _) = to_phantoms(&sh, &identity);
    assert_eq!(ph.expect("by its material").bodies[0].phantom_type, 0);
}

#[test]
fn a_type_the_model_lacks_and_an_open_piece_are_named() {
    let mut sh = lift();
    sh.phantoms[0].type_index = 3;
    let (ph, losses) = to_phantoms(&sh, &identity);
    assert!(ph.is_none());
    assert!(losses.iter().any(|l| l.contains("a phantom type the model lacks")), "{losses:?}");
    let mut sh = lift();
    sh.phantoms[0].pieces.push(Piece { points: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], material: 0, flat: true });
    let (ph, losses) = to_phantoms(&sh, &identity);
    assert_eq!(ph.expect("the cube stays").bodies[0].pieces.len(), 1);
    assert!(losses.iter().any(|l| l.contains("1 phantom pieces are flat")), "{losses:?}");
}

#[test]
fn dropped_flag_bits_and_orbit_terms_are_named_on_their_type() {
    let mut sh = lift();
    sh.phantom_types[0].flags = 1 << 9 | 1 << 31;
    sh.phantom_types[0].orbit = (1.0, 2.0);
    let (ph, losses) = to_phantoms(&sh, &identity);
    assert!(ph.is_some());
    assert!(
        losses.iter().any(|l| l.starts_with("phantom type 0: Halo 3's ignores_terminals") || l.contains("mirrored_axis")),
        "{losses:?}"
    );
    assert!(losses.iter().any(|l| l.contains("orbit")), "{losses:?}");
}

#[test]
fn a_model_with_no_phantom_gives_none_and_no_loss() {
    let (ph, losses) = to_phantoms(&Shapes::default(), &identity);
    assert!(ph.is_none() && losses.is_empty());
}
