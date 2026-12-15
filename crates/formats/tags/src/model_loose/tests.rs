use super::*;
use crate::defs::{Record, Str, Val};

fn named(name: &str, fields: Vec<(&str, Val)>) -> Record {
    let mut all = vec![("name".to_string(), Val::String(Str::Text(name.into())))];
    all.extend(fields.into_iter().map(|(n, v)| (n.to_string(), v)));
    Record::new(all)
}

fn perm(name: &str, lods: [i64; 6]) -> Record {
    let fields = ["lod0_section", "lod1_section", "lod2_section", "lod3_section", "lod4_section", "lod5_section"]
        .into_iter()
        .zip(lods)
        .map(|(f, s)| (f, Val::Int(s)))
        .collect();
    named(name, fields)
}

fn model(regions: Vec<Vec<Record>>) -> Record {
    let regions = regions
        .into_iter()
        .map(|perms| named("r", vec![("permutations", Val::Block(perms))]))
        .collect();
    Record::new(vec![("regions".into(), Val::Block(regions))])
}

#[test]
fn a_region_draws_its_highest_detail_section() {
    let m = model(vec![vec![perm("base", [0, 1, 2, -1, -1, -1])]]);
    assert_eq!(visible_sections(&m, 3), vec![2]);
}

#[test]
fn a_hidden_permutation_is_skipped_unless_it_is_the_only_one() {
    let m = model(vec![
        vec![perm("hidden_gun", [0, -1, -1, -1, -1, -1]), perm("gun", [1, -1, -1, -1, -1, -1])],
        vec![perm("hidden_only", [2, -1, -1, -1, -1, -1])],
    ]);
    assert_eq!(visible_sections(&m, 3), vec![1, 2]);
}

#[test]
fn a_shared_section_is_listed_once_and_a_bad_index_is_ignored() {
    let m = model(vec![
        vec![perm("a", [0, -1, -1, -1, -1, -1])],
        vec![perm("b", [0, -1, -1, -1, -1, -1])],
        vec![perm("c", [9, 7, -1, -1, -1, -1])],
    ]);
    assert_eq!(visible_sections(&m, 3), vec![0]);
}

#[test]
fn a_node_sits_at_its_parents_rotation_of_its_translation() {
    // The parent turns a quarter about z (x to y); the child is 1 along its x.
    let q = (std::f32::consts::FRAC_PI_4).sin_cos();
    let quarter = [0.0, 0.0, q.0, q.1];
    let nodes = [(-1, quarter, [0.0, 0.0, 0.0]), (0, [0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0])];
    let w = world_transforms(&nodes);
    assert!((w[1].1[0]).abs() < 1e-5 && (w[1].1[1] - 1.0).abs() < 1e-5, "{:?}", w[1].1);
}

#[test]
fn nodes_in_any_order_resolve() {
    let nodes = [(1, [0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0]), (-1, [0.0, 0.0, 0.0, 1.0], [5.0, 0.0, 0.0])];
    let w = world_transforms(&nodes);
    assert_eq!(w[0].1, [5.0, 0.0, 1.0]);
}

#[test]
fn a_flat_triangle_has_its_face_normal() {
    assert_eq!(face_normal([[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]), [0.0, 0.0, 1.0]);
    assert_eq!(face_normal([[0.0; 3]; 3]), [0.0, 0.0, 1.0]);
}

#[test]
fn a_section_with_no_raw_block_is_named() {
    let section = Record::new(vec![("block_raw".into(), Val::Word(0))]);
    let err = block_info(&section).map(drop).unwrap_err();
    assert!(err.contains("raw block"), "{err}");
}
