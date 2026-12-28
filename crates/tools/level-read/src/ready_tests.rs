use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

/// A folder with a map in it that is no map.
fn disc(byte: u8) -> (tempfile::TempDir, MapSource, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let maps = dir.path().join("maps");
    std::fs::create_dir_all(&maps).unwrap();
    std::fs::write(maps.join("lockout.map"), [byte; 5000]).unwrap();
    let out = dir.path().join("out");
    (dir, MapSource::Folder(maps), out)
}

fn write(files: &Files) {
    keep(&files.pieces, "lockout", &Kept::default().to_bytes()).unwrap();
    keep(&files.whole, "lockout", &Stock::default().to_bytes().unwrap()).unwrap();
}

#[test]
fn a_level_that_is_there_is_not_read_again() {
    let (_dir, source, out) = disc(1);
    let files = Files::new(&source, "lockout", &out).unwrap();
    // The map is no map: reading it fails, and leaves nothing behind.
    assert!(prepare(&source, "lockout", &out, &|| false).is_err());
    assert!(!files.pieces.exists() && !files.whole.exists());
    write(&files);
    let done = prepare(&source, "lockout", &out, &|| false).unwrap();
    assert_eq!(done, Prepared::AsKept);
    let shelf = Shelf::new(&source, &["lockout".into(), "nowhere".into()], &out);
    assert!(shelf.has("lockout") && !shelf.has("nowhere"));
    assert_eq!(shelf.ready(&["lockout".into(), "nowhere".into()]), [1, 2]);
    assert_eq!(shelf.pieces("lockout"), Some(Kept::default()));
}

#[test]
fn another_disc_has_files_of_its_own_and_the_old_ones_go() {
    let (dir, source, out) = disc(1);
    let first = Files::new(&source, "lockout", &out).unwrap();
    assert_eq!(first, Files::new(&source, "lockout", &out).unwrap());
    write(&first);
    std::fs::write(dir.path().join("maps/lockout.map"), [2u8; 5000]).unwrap();
    let second = Files::new(&source, "lockout", &out).unwrap();
    assert_ne!(first, second);
    assert!(!second.are_there());
    write(&second);
    assert!(second.are_there() && !first.pieces.exists() && !first.whole.exists());
}

#[test]
fn it_stops_when_it_is_told_to_and_leaves_nothing_half_done() {
    let (_dir, source, out) = disc(1);
    let done = prepare(&source, "lockout", &out, &|| true).unwrap();
    assert_eq!(done, Prepared::Stopped);
    let files = Files::new(&source, "lockout", &out).unwrap();
    assert!(!files.are_there());
    // Also while it waits for another that has the level.
    let held = hold(&files, &|| false).unwrap();
    let asked = AtomicUsize::new(0);
    let stop = || asked.fetch_add(1, Ordering::Relaxed) >= 2;
    assert_eq!(prepare(&source, "lockout", &out, &stop).unwrap(), Prepared::Stopped);
    assert!(asked.load(Ordering::Relaxed) >= 2);
    drop(held);
}

#[test]
fn the_same_material_of_two_structures_is_one() {
    let material = building_kit::Material::new("stone_walls", false);
    let one = |area, colour| Kept {
        modules: Vec::new(),
        materials: vec![(material.clone(), area, colour)],
    };
    let all = together(vec![one(2.0, Some([1, 2, 3])), one(3.0, None)]);
    assert_eq!(all.materials, [(material, 5.0, Some([1, 2, 3]))]);
}
