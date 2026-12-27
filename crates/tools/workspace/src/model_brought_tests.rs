//! A mesh file brought in, as a package's `model` item: on
//! `content_kit::fixture`'s invented map, with an invented crate.
use std::io::Cursor;

use content::package::MapScope;
use content_kit::fixture::fixture;
use map::Map;
use map::build::TagSet;
use structure_import::Up;
use structure_import::model::{Take, keep_bytes};

use super::*;
use crate::tests::pkg;
use crate::{Loaded, Target, build_map, check_package};

/// A crate a unit each way, Z up.
const CRATE: &[u8] = b"o crate
v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
v 0 0 1
v 1 0 1
v 1 1 1
v 0 1 1
f 4 3 2 1
f 5 6 7 8
f 1 2 6 5
f 2 3 7 6
f 3 4 8 7
f 4 1 5 8
";

pub(crate) fn kept(take: &Take) -> Vec<u8> {
    keep_bytes(CRATE, "obj", None, take).unwrap()
}

pub(crate) fn plain() -> Take {
    Take { up: Some(Up::Z), scale: Some(1.0), ..Take::default() }
}

fn court() -> Target<'static> {
    Target { name: "court", scope: MapScope::Multiplayer }
}

fn package(items: &[(&str, &str, &[u8])]) -> Loaded {
    let rows: Vec<_> = items.iter().map(|(source, tag, _)| ("model", *source, Some(*tag), "all")).collect();
    let files: Vec<_> = items.iter().map(|(source, _, bytes)| (*source, *bytes)).collect();
    pkg("mine", &[], &rows, &files)
}

#[test]
fn a_mesh_file_is_a_model_and_all_it_is_made_of() {
    let glb = kept(&plain());
    let p = package(&[("models/crate.glb", r"mine\crate", &glb)]);
    assert_eq!(check_package(&p), vec![]);
    let (built, report) = build_map(&fixture(0), &[p], &court()).unwrap();
    // A picture and a shader, and the four shapes.
    assert_eq!(report.added.len(), 6, "{:?}", report.added);
    let mut map = Map::from_reader(Cursor::new(built.as_slice())).unwrap();
    let set = TagSet::from_map(&mut map).unwrap();
    for group in [b"mode", b"coll", b"phmo", b"hlmt"] {
        assert!(set.find(FourCC(*group), r"mine\crate").is_some(), "{}", FourCC(*group));
    }
}

#[test]
fn it_takes_the_bones_of_a_model_the_map_has() {
    let (first, second) = (kept(&plain()), kept(&Take { bones: Some(r"hlmt:mine\crate".into()), ..plain() }));
    let p = package(&[("models/crate.glb", r"mine\crate", &first), ("models/lid.glb", r"mine\lid", &second)]);
    let (_, report) = build_map(&fixture(0), &[p], &court()).unwrap();
    assert_eq!(report.added.len(), 12);
}

#[test]
fn one_from_the_disc_says_so_in_the_package_and_in_the_map() {
    let marked = disc_mark::seal_glb(&kept(&plain())).unwrap();
    let glb = keep_bytes(&marked, "glb", None, &plain()).unwrap();
    assert!(disc_mark::holds(&glb));
    let built = |glb: &[u8]| build_map(&fixture(0), &[package(&[("models/crate.glb", r"mine\crate", glb)])], &court()).unwrap().0;
    assert!(disc_mark::holds(&built(&glb)));
    assert!(!disc_mark::holds(&built(&kept(&plain()))), "one of the player's own does not");
}

#[test]
fn bones_the_map_does_not_have_are_refused() {
    let glb = kept(&Take { bones: Some(r"hlmt:mine\nobody".into()), ..plain() });
    let p = package(&[("models/crate.glb", r"mine\crate", &glb)]);
    // The package by itself is sound: whose bones they are is the map's.
    assert_eq!(check_package(&p), vec![]);
    let why = build_map(&fixture(0), &[p], &court()).unwrap_err().to_string();
    assert!(why.contains(r"hlmt:mine\nobody"), "{why}");
}
