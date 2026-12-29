//! Faces made by hand kept through a build, over an invented square.
use super::*;

/// A triangle on the ground from `x`, facing up.
fn face(x: f32, shader: &str) -> Face {
    let corner = |x: f32, y: f32| [x, y, 0.0, x, y];
    Face { shader: shader.into(), corners: [corner(x, 0.0), corner(x + 2.0, 0.0), corner(x, 2.0)] }
}

fn same(was: &[Face]) -> Vec<Now> {
    was.iter().enumerate().map(|(i, f)| Now { face: f.clone(), from: Some(i), by_hand: false }).collect()
}

#[test]
fn only_what_a_person_made_is_kept() {
    let was = vec![face(0.0, "rock")];
    let mut now = same(&was);
    now.push(Now { face: face(10.0, "rock"), from: None, by_hand: true });
    // A face of the level that was cut is no face made by hand.
    now.push(Now { face: face(20.0, "rock"), from: None, by_hand: false });
    let made = Made::default().after(&[Changed { was, now }]);
    assert_eq!(made.faces, [face(10.0, "rock")]);
}

#[test]
fn one_kept_before_stays_goes_or_moves_with_the_mesh_it_is_in() {
    let made = Made { faces: vec![face(0.0, "rock"), face(10.0, "rock")], ..Made::default() };
    let was = vec![face(10.0, "rock"), face(30.0, "rock")];
    let unchanged = Changed { was: was.clone(), now: same(&was) };
    assert_eq!(made.after(&[unchanged]), made, "nothing happened to it");
    assert_eq!(made.after(&[]), made);

    let deleted = Changed { was: was.clone(), now: same(&was).split_off(1) };
    assert_eq!(made.after(&[deleted]).faces, [face(0.0, "rock")], "and the one of a mesh nobody opened stays");

    let mut now = same(&was);
    now[0].face = face(12.0, "moss");
    let moved = made.after(&[Changed { was, now }]);
    assert_eq!(moved.faces, [face(0.0, "rock"), face(12.0, "moss")]);
}

/// A build cuts a face where two rooms meet.
#[test]
fn a_face_is_known_by_its_parts() {
    let whole = face(0.0, "rock");
    let part = Face { corners: [[0.0, 0.0, 0.0, 0.0, 0.0], [1.0, 0.0, 0.0, 1.0, 0.0], [0.0, 1.0, 0.0, 0.0, 1.0]], ..whole.clone() };
    assert!(whole.holds(&part) && !part.holds(&face(10.0, "rock")));
    let mut back = part.clone();
    back.corners.reverse();
    assert!(!whole.holds(&back), "that one faces down");
    let mut above = part.clone();
    above.corners.iter_mut().for_each(|c| c[2] += 0.5);
    assert!(!whole.holds(&above));

    let made = Made { faces: vec![whole.clone()], ..Made::default() };
    let was = vec![part.clone()];
    assert_eq!(made.after(&[Changed { now: same(&was), was: was.clone() }]), made);
    assert!(made.after(&[Changed { was, now: Vec::new() }]).is_empty());
}

#[test]
fn they_stand_in_the_next_build_drawn_and_solid_with_the_look_they_had() {
    let wall = |name: &str, colour: [f32; 4]| Material { name: name.into(), colour, picture: None, two_sided: false, cut_out: false };
    let mut base = crate::takes::empty();
    base.materials = vec![wall(r"scenarios\shaders\Old Rock%", [0.5; 4]), wall("grass", [1.0; 4])];
    let made = Made { faces: vec![face(0.0, r"scenarios\custom\yard\shaders\import\old_rock_2"), face(4.0, r"shaders\none")], ..Made::default() };
    let scene = made.stand_in(base.clone(), &Options::default()).unwrap();
    let [drawn, solid] = scene.meshes.as_slice() else { panic!("{:?}", scene.meshes) };
    assert_eq!((drawn.name.as_str(), solid.name.as_str()), ("made by hand", structure_import::level::COLLISION_MESH));
    assert_eq!((drawn.triangles.len(), solid.triangles.len()), (2, 2));
    assert_eq!(drawn.normals[0], [0.0, 0.0, 1.0]);
    let worn = |i: usize| &scene.materials[drawn.triangles[i].material.unwrap() as usize];
    assert_eq!((worn(0).name.as_str(), worn(0).colour), (r"scenarios\shaders\old rock", [0.5; 4]));
    assert_eq!(worn(1).name, r"shaders\none");
    assert_eq!(Made::default().stand_in(base.clone(), &Options::default()).unwrap(), base, "a map with none builds as it did");
}

#[test]
fn a_map_keeps_them_beside_its_ground() {
    let dir = tempfile::tempdir().unwrap();
    assert!(read(dir.path()).unwrap().is_empty());
    let made = Made { faces: vec![face(0.0, "rock")], ..Made::default() };
    write(dir.path(), &made).unwrap();
    assert_eq!(read(dir.path()).unwrap(), made);
    write(dir.path(), &Made::default()).unwrap();
    assert!(!dir.path().join(FILE).exists());
    std::fs::write(dir.path().join(FILE), "{}").unwrap();
    assert!(read(dir.path()).is_err(), "what does not read is not taken for none");
}
