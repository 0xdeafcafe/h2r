//! What a patch gives of the disc's geometry, on the invented level of
//! [`crate::level_rebuild`]'s tests: a 4 by 4 floor with a collision room
//! over it.
use super::*;
use crate::level_rebuild::tests::{Local, bump, cluster, map_bytes, saved, session};
use mesh_edit::{MeshOp, SelectHow};

/// Where `edited` is not `base`, byte for byte, and all of it past its end: a
/// patch that copies nothing from anywhere else.
fn given(base: &[u8], edited: &[u8]) -> Vec<Range<u64>> {
    let differs = base.iter().zip(edited).zip(0u64..).filter(|((a, b), _)| a != b).map(|(_, i)| i..i + 1);
    let mut out: Vec<_> = differs.collect();
    if edited.len() > base.len() {
        out.push(base.len() as u64..edited.len() as u64);
    }
    out
}

fn measured(base: &[u8], edited: &[u8], literal: &[Range<u64>]) -> Held {
    held(base, edited, &mut Local(Vec::new()), literal, &[]).unwrap()
}

/// `s` with the corner at the level's start raised.
fn raised(base: &[u8]) -> Vec<u8> {
    let mut s = session(base);
    let mesh = s.mesh(cluster()).unwrap();
    let v = mesh.vert_ids().find(|&v| mesh.position(v) == [0.0; 3]).unwrap();
    let up = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.3]];
    let ops = [MeshOp::Select { ids: vec![v.0], how: SelectHow::Set }, MeshOp::Transform { matrix: up, pivot: None }];
    s.apply(cluster(), &ops, None).unwrap();
    saved(base, &s.changes().unwrap())
}

#[test]
fn a_corner_moved_in_place_gives_nothing_of_the_discs() {
    let base = map_bytes();
    let edited = raised(&base);
    let h = measured(&base, &edited, &given(&base, &edited));
    assert!(h.given > 0, "{h}");
    assert_eq!((h.bytes(), h.is_the_discs()), (0, false), "{h}");
    assert_eq!(measured(&base, &base, &[]), Held::default());
}

#[test]
fn a_sculpted_level_written_whole_gives_the_discs_corners_planes_and_faces() {
    let base = map_bytes();
    let mut s = session(&base);
    assert!(!s.compiles_collision());
    s.apply(cluster(), &[bump()], None).unwrap();
    assert!(s.compiles_collision());
    let changes = s.changes().unwrap();
    assert!(changes.from_disc && !s.changes_live().unwrap().from_disc);
    let edited = saved(&base, &changes);
    let h = measured(&base, &edited, &given(&base, &edited));
    // The room over the floor is as it was, so its ceiling is there.
    assert!(h.vertices.count >= 4 && h.planes.count >= 5 && h.faces.count >= 1, "{h}");
    assert!(h.bytes() <= h.given && h.is_the_discs(), "{h}");
    // The disc's map has them where it is said to.
    let part = |map: &[u8], from: u64, n: u64| map[from as usize..(from + n) as usize].to_vec();
    assert!(h.known.len() >= h.vertices.count, "{} known", h.known.len());
    for k in &h.known {
        let n = k.at.end - k.at.start;
        assert_eq!(part(&edited, k.at.start, n), part(&base, k.from, n), "{k:?}");
    }
    // A patch that copies them gives none of them.
    let mut left = given(&base, &edited);
    for k in &h.known {
        left = left.into_iter().flat_map(|r| [r.start..r.end.min(k.at.start), r.start.max(k.at.end)..r.end]).filter(|r| r.start < r.end).collect();
    }
    let short = measured(&base, &edited, &left);
    assert!(short.known.is_empty() && short.bytes() < h.bytes() && short.vertices.count == 0, "{h}; {short}");
    // One that copies all of it holds none.
    assert_eq!(measured(&base, &edited, &[]), Held::default());

    s.undo();
    assert!(!s.compiles_collision());
}

#[test]
fn a_corner_the_disc_has_somewhere_else_is_found() {
    // Here the disc has the floor's corner raised. The edit puts it down on
    // the corner of the room, which the disc has in the level's collision.
    let edited = map_bytes();
    let base = raised(&edited);
    let h = measured(&base, &edited, &given(&base, &edited));
    assert_eq!((h.vertices.count, h.faces.count), (1, 0), "{h}");
    assert!((1..=4).contains(&h.vertices.bytes), "only its height was written: {h}");
}

#[test]
fn ranges_are_joined_and_counted_once() {
    let l = Literal::new([8..12, 0..4, 4..6, 20..20, 10..14]);
    assert_eq!(l.0, [0..6, 8..14]);
    assert_eq!((l.within(&(5..9)), l.within(&(6..8)), l.within(&(0..99))), (2, 0, 12));
    assert_eq!(l.of(vec![0..4, 2..9]), 7);
}

#[test]
fn a_corner_is_known_by_its_place_a_plane_from_either_side_and_a_face_by_its_corners() {
    let at = |points: &[Vec3]| Piece::polygon(points.iter().copied(), 0).points;
    let square = [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]];
    let was = Piece { points: at(&square), planes: vec![([0.0, 0.0, 1.0, 1.0], 0..16)], faces: vec![(vec![0, 1, 2, 3], 0..8)], ..Piece::default() };
    let disc = Disc::new(&[was], NEAR);
    // Where it was packed again, a corner is a little off.
    let ids: Vec<_> = [[1.0, 1.00005, 1.0], [0.0, 1.0, 1.0], [0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 0.001, 1.0]].map(|p| disc.find(p)).to_vec();
    assert_eq!(ids.iter().filter(|id| id.is_some()).count(), 4);
    let face = |ring: &[usize]| named(ring, &ids).and_then(corners).is_some_and(|c| disc.faces.contains(&c));
    assert!(face(&[0, 1, 2, 3]) && !face(&[0, 1, 2]) && !face(&[0, 1, 2, 4]) && !face(&[0, 0, 1]));
    assert!(disc.has_plane([0.0, 0.0, 1.0, 1.0]) && disc.has_plane([0.0, 0.0, -1.0, -1.0]));
    assert!(!disc.has_plane([0.0, 0.0, 1.0, 1.01]) && !disc.has_plane([0.0, 1.0, 0.0, 1.0]));
}

#[test]
fn a_few_by_chance_are_under_the_limit() {
    let some = |bytes| Held { vertices: Tally { count: 1, bytes }, ..Held::default() };
    assert!(!some(LIMIT).is_the_discs() && some(LIMIT + 1).is_the_discs());
}
