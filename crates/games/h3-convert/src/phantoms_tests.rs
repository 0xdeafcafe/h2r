//! Phantoms on invented shapes: the flag bits, the hulls and the volumes
//! a Halo 3 physics model's phantoms become. The layouts they are written
//! into are checked in `objects_tests`; the disc tier converts Guardian's
//! man cannons (`h3_store_import_tests`).

use super::*;
use crate::physics_shapes::{PhantomTerms, PhantomVolume, box_points, read_shapes};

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
        material_phantoms: vec![0],
        phantom_types: vec![PhantomTerms { flags: 2, direction: (8.0, 12.5), ..Default::default() }],
        phantoms: vec![PhantomVolume { node: 0, pieces: vec![cube([0.0, 0.0, 4.0], 0)] }],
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
fn a_box_is_a_hull_and_a_flat_triangle_is_a_thin_slab() {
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
    // A flat triangle (a man cannon's trigger) is a thin closed prism: six
    // corners, the plane's normal 0.05 each way, so it still pushes.
    let tri = [[0.0; 3], [4.0, 0.0, 0.0], [0.0, 4.0, 0.0]];
    let (slab, thick) = hull_or_slab(&Piece { points: tri.to_vec(), material: 0, flat: true }).expect("a slab");
    assert!(thick);
    assert_eq!(slab.vertices.len(), 6);
    assert!((slab.volume - 8.0 * 0.1).abs() < 1e-2, "{}", slab.volume);
    let (centre, half) = slab.aabb();
    assert!(centre[2].abs() < 1e-4 && (half[2] - 0.05).abs() < 1e-4, "{centre:?} {half:?}");
    // A solid box is no slab; a line and a point are neither.
    assert!(!hull_or_slab(&cube([0.0; 3], 0)).expect("a box").1);
    assert!(hull_of(&Piece { points: vec![[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]], material: 0, flat: true }).is_none());
    assert!(hull_of(&Piece { points: vec![[1.0; 3]; 3], material: 0, flat: true }).is_none());
}

#[test]
fn a_polyhedron_whose_points_share_a_plane_is_a_slab_too() {
    let square = vec![[0.0, 0.0, 2.0], [3.0, 0.0, 2.0], [3.0, 3.0, 2.0], [0.0, 3.0, 2.0]];
    let (h, thick) = hull_or_slab(&Piece { points: square, material: 0, flat: false }).expect("a slab");
    assert!(thick && h.vertices.len() == 8, "{}", h.vertices.len());
    // Points off one plane, not closing, are not a slab.
    assert!(slab_points(&[[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]).is_none());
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
    // Nothing is lost.
    assert!(losses.is_empty(), "{losses:?}");
}

#[test]
fn a_volume_without_a_material_force_is_named() {
    let mut sh = lift();
    sh.material_phantoms[0] = -1;
    let (ph, losses) = to_phantoms(&sh, &identity);
    assert!(ph.is_none(), "no material names a type");
    assert!(losses.iter().any(|l| l.contains("1 phantom shapes name no phantom type")), "{losses:?}");
}

#[test]
fn a_compound_volume_keeps_each_materials_force() {
    let mut sh = lift();
    sh.material_phantoms = vec![1, 0];
    sh.phantom_types.push(PhantomTerms { marker: "out".into(), ..Default::default() });
    sh.phantoms[0].pieces.push(cube([0.0, 0.0, 1.0], 1));
    sh.phantoms[0].pieces.push(cube([2.0, 0.0, 4.0], 0));
    let (ph, losses) = to_phantoms(&sh, &identity);
    assert!(losses.is_empty(), "{losses:?}");
    let ph = ph.unwrap();
    assert_eq!(ph.bodies.len(), 2);
    assert_eq!((ph.bodies[0].phantom_type, ph.bodies[0].pieces.len()), (1, 2));
    assert_eq!((ph.bodies[1].phantom_type, ph.bodies[1].pieces.len()), (0, 1));
}

/// Guardian stores the exit first on its big lift. Its two man cannons
/// also have different shape orders for their initial and trigger volumes.
#[test]
#[ignore = "reads the Halo 3 disc ($H3_ISO)"]
fn disc_guardian_lift_and_cannons_bind_forces_to_their_materials() {
    let Some(path) = crate::tests::iso_path() else { return };
    let file = std::io::BufReader::new(std::fs::File::open(path).unwrap());
    let mut map = h3_map::disc::open_map(file, "maps/guardian.map").unwrap();
    for (name, expected) in [
        ("holy_light_guardian", &["out", "up"][..]),
        ("man_cannon_guardian_ii", &["out", "up", "out2", "out3"][..]),
        ("man_cannon_guardian_iii", &["up", "out", "out2", "out3"][..]),
    ] {
        let id = map.tags_of_group(h3_map::FourCc::new("phmo").unwrap()).into_iter()
            .find(|id| map.tag_name(*id).and_then(|path| path.rsplit('\\').next()) == Some(name))
            .unwrap_or_else(|| panic!("no {name}.phmo"));
        let tag = map.read_typed(id).unwrap();
        let shapes = read_shapes(&tag.root, &|id| map.string_id(id).unwrap_or("").to_owned()).unwrap();
        let ph = to_phantoms(&shapes, &identity).0.unwrap();
        let markers: Vec<_> = ph.bodies.iter().map(|b| ph.types[b.phantom_type].marker.as_str()).collect();
        assert_eq!(markers, expected, "{name}");
    }
}

#[test]
fn a_type_the_model_lacks_and_an_open_piece_are_named() {
    let mut sh = lift();
    sh.material_phantoms[0] = 3;
    let (ph, losses) = to_phantoms(&sh, &identity);
    assert!(ph.is_none());
    assert!(losses.iter().any(|l| l.contains("a phantom type the model lacks")), "{losses:?}");
    let mut sh = lift();
    sh.phantoms[0].pieces.push(Piece { points: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], material: 0, flat: true });
    let (ph, losses) = to_phantoms(&sh, &identity);
    // The flat triangle is a thin slab: a second piece, named by design.
    assert_eq!(ph.expect("the cube and the slab").bodies[0].pieces.len(), 2);
    assert!(losses.iter().any(|l| l.contains("1 flat phantom pieces") && l.contains("(by design:")), "{losses:?}");
    // A line stays out, named by design.
    let mut sh = lift();
    sh.phantoms[0].pieces.push(Piece { points: vec![[0.0; 3], [1.0, 0.0, 0.0], [2.0, 0.0, 0.0]], material: 0, flat: true });
    let (ph, losses) = to_phantoms(&sh, &identity);
    assert_eq!(ph.expect("the cube stays").bodies[0].pieces.len(), 1);
    assert!(losses.iter().any(|l| l.contains("1 phantom pieces are a line") && l.contains("(by design:")), "{losses:?}");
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
