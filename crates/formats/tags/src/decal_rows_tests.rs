//! A structure of two clusters, one each side of `x = 0`, laid out by hand.
use super::*;

const BASE: u32 = 0x8000_0000;

fn put(out: &mut [u8], at: usize, words: &[u32]) {
    for (i, w) in words.iter().enumerate() {
        out[at + 4 * i..at + 4 * i + 4].copy_from_slice(&w.to_le_bytes());
    }
}

/// An `sbsp` whose clusters have `runs` of `rows`.
fn structure(rows: &[Row], runs: [[i16; 2]; 2]) -> Vec<u8> {
    let mut out = vec![0; 0x23c];
    let array = |out: &mut Vec<u8>, field: usize, count: usize, bytes: &[u8]| {
        let at = out.len();
        out.extend_from_slice(bytes);
        out.resize(out.len().next_multiple_of(4), 0);
        put(out, field, &[count as u32, BASE + at as u32]);
        at
    };
    let collision = array(&mut out, SBSP_COLLISION_FIELD, 1, &[0; Bsp::STRUCTURE_SIZE]);
    // The plane, then the leaf behind it and the one before it.
    array(&mut out, collision, 1, &[0, 0, 0, 0, 0x80, 1, 0, 0x80]);
    let mut plane = [0; 16];
    put(&mut plane, 0, &[1.0f32.to_bits()]);
    array(&mut out, collision + 8, 1, &plane);
    array(&mut out, collision + 16, 2, &[0; 16]);
    let mut leaves = [0; 16];
    leaves[LEAF] = 1;
    array(&mut out, LEAVES_FIELD, 2, &leaves);
    let mut clusters = vec![0; 2 * Cluster::SIZE];
    for (cluster, run) in clusters.chunks_exact_mut(Cluster::SIZE).zip(runs) {
        cluster[RUN..RUN + 2].copy_from_slice(&run[0].to_le_bytes());
        cluster[RUN + 2..RUN + 4].copy_from_slice(&run[1].to_le_bytes());
    }
    array(&mut out, CLUSTERS_FIELD, 2, &clusters);
    if !rows.is_empty() {
        array(&mut out, FIELD, rows.len(), &rows.concat());
    }
    out
}

fn read(bytes: &[u8]) -> StructureDecals {
    StructureDecals::read(&TagView::new(bytes, BASE)).unwrap()
}

const FLOOR: [i8; 2] = [0, -127];

fn is_near(a: [f32; 3], b: [f32; 3]) {
    assert!(
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.02),
        "{a:?} {b:?}"
    );
}

#[test]
fn a_decal_faces_into_the_surface_it_is_on() {
    assert_eq!(turn_onto([0.0, 0.0, 1.0]), FLOOR);
    assert_eq!(turn_onto([0.0, 0.0, -3.0]), [0, 127]);
    assert_eq!(turn_onto([-1.0, 0.0, 0.0]), [0, 0]);
    assert_eq!(turn_onto([0.0, -1.0, 0.0]), [64, 0]);
    for normal in [
        [0.6, 0.0, 0.8],
        [-0.48, 0.64, 0.6],
        [0.0, 0.6, -0.8],
        [1.0, 0.0, 0.0],
    ] {
        is_near(direction(turn_onto(normal)), normal.map(|v| -v));
    }
}

#[test]
fn a_structures_row_starts_out_of_the_surface() {
    let of = built(&row(3, [64, -63], [1.0, 2.0, 3.0])).unwrap();
    is_near(floats(&of, 0), [1.0, 1.93, 3.07]);
    assert_eq!(of[0xc..], [3, 0, 64, 193]);
    assert_eq!(built(&row(-1, FLOOR, [0.0; 3])), None);
    assert_eq!(built(&row(256, FLOOR, [0.0; 3])), None);
}

#[test]
fn a_row_is_as_new_as_it_is_not_there_before() {
    let [a, b, c] = [1.0, 2.0, 3.0].map(|x| row(0, FLOOR, [x, 0.0, 0.0]));
    assert_eq!(changed(&[a, b], &[b, a]), (vec![], vec![]));
    assert_eq!(changed(&[a, a, b], &[a, c]), (vec![a, b], vec![c]));
}

#[test]
fn a_new_decal_goes_in_the_cluster_it_is_in_and_the_runs_follow() {
    let [west, east, more] = [-4.0, 4.0, -8.0].map(|x| row(1, FLOOR, [x, 0.0, 0.0]));
    let bare = structure(&[], [[-1, 0], [0, 0]]);
    let mut of = read(&bare);
    let mut laid = [false; 2];
    assert!(of.change(&[], &[east, west], &mut laid));
    assert_eq!(laid, [true; 2]);
    assert_eq!(of.rows(), [built(&west).unwrap(), built(&east).unwrap()]);
    let runs = of.runs().unwrap();
    assert_eq!(runs, [[0, 0, 1, 0], [1, 0, 1, 0]]);
    let moved = of.moved_runs(&TagView::new(&bare, BASE)).unwrap();
    assert_eq!(
        moved,
        [(RUN, runs[0]), (Cluster::SIZE + RUN, runs[1])],
        "both are other than they were"
    );

    // Read again as it was written, one is taken out and one laid.
    let mut of = read(&structure(&of.rows(), [[0, 1], [1, 1]]));
    assert!(of.change(&[east], &[more], &mut laid));
    assert_eq!(of.rows(), [built(&west).unwrap(), built(&more).unwrap()]);
    assert_eq!(of.runs().unwrap(), [[0, 0, 2, 0], [255, 255, 0, 0]]);
    assert!(!of.change(&[east], &[], &mut []));
}

#[test]
fn a_decal_on_the_wall_between_two_clusters_is_on_the_side_it_faces() {
    let on_wall = |normal| row(0, turn_onto(normal), [0.0, 0.0, 0.0]);
    let mut of = read(&structure(&[], [[-1, 0]; 2]));
    of.change(&[], &[on_wall([1.0, 0.0, 0.0])], &mut [false]);
    assert_eq!(of.runs().unwrap()[1], [0, 0, 1, 0]);
    of.change(&[], &[on_wall([-1.0, 0.0, 0.0])], &mut [false]);
    assert_eq!(of.runs().unwrap(), [[0, 0, 1, 0], [1, 0, 1, 0]]);
}

#[test]
fn decals_no_cluster_has_stay_and_a_run_past_the_end_is_refused() {
    let [a, b] = [1.0, 2.0].map(|x| built(&row(0, FLOOR, [x, 0.0, 0.0])).unwrap());
    let of = read(&structure(&[a, b], [[-1, 0], [1, 1]]));
    assert_eq!(of.rows(), [b, a]);
    let bytes = structure(&[a], [[-1, 0], [0, 2]]);
    assert!(StructureDecals::read(&TagView::new(&bytes, BASE)).is_err());
}

#[test]
fn an_array_moved_out_of_the_structure_is_seen() {
    let mut bytes = structure(&[], [[-1, 0]; 2]);
    assert_eq!(first_moved(&bytes, BASE), None);
    put(&mut bytes, FIELD, &[2, BASE + 0x9000]);
    assert_eq!(first_moved(&bytes, BASE), Some(BASE + 0x9000));
}
