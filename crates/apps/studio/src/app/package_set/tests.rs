use std::time::Instant;

use ::workspace::{CACHE_DIR, PACKAGES_DIR};

use super::*;

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("studio-set-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join(PACKAGES_DIR).join("pogo")).unwrap();
    std::fs::write(dir.join(PACKAGES_DIR).join("pogo").join("package.toml"), "a").unwrap();
    dir
}

fn empty(_: &Path) -> GameSet {
    GameSet::default()
}

fn write(root: &Path, text: &str) {
    std::fs::write(root.join(PACKAGES_DIR).join("pogo").join("item.yaml"), text).unwrap();
}

#[test]
fn the_set_is_read_again_only_after_a_write_or_for_another_root() {
    let (a, b) = (temp("rev-a"), temp("rev-b"));
    let cache = Cache::default();
    let first = cache.get(&a, empty);
    assert!(Arc::ptr_eq(&first, &cache.get(&a, empty)));
    assert_eq!(cache.reads.get(), 1);
    // Studio may have written, and did not: the same set, and nothing made
    // from it is made again.
    let written = cache.written.get();
    cache.changed();
    assert!(Arc::ptr_eq(&first, &cache.get(&a, empty)));
    assert_eq!((cache.reads.get(), cache.written.get()), (1, written));
    // It wrote: the next read has it at once.
    write(&a, "b");
    cache.changed();
    assert!(!Arc::ptr_eq(&first, &cache.get(&a, empty)));
    assert_eq!((cache.reads.get(), cache.written.get()), (2, written + 1));
    cache.get(&b, empty);
    cache.get(&b, empty);
    assert_eq!(cache.reads.get(), 3);
    let _ = std::fs::remove_dir_all(a);
    let _ = std::fs::remove_dir_all(b);
}

#[test]
fn a_write_outside_studio_changes_the_stamp_but_the_maps_cache_does_not() {
    let root = temp("stamp");
    let before = stamp(&root);
    assert_eq!(stamp(&root), before);
    // A built map under the cache folder is not a package change.
    std::fs::create_dir_all(root.join(PACKAGES_DIR).join(CACHE_DIR)).unwrap();
    std::fs::write(root.join(PACKAGES_DIR).join(CACHE_DIR).join("x.map"), "map").unwrap();
    assert_eq!(stamp(&root), before);
    // A new file in a package is.
    write(&root, "b");
    let added = stamp(&root);
    assert_ne!(added, before);
    // So is a longer file.
    write(&root, "bigger");
    assert_ne!(stamp(&root), added);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn what_an_action_or_another_program_wrote_is_read_by_the_thread() {
    let root = temp("watch");
    let cache = Cache::default();
    let first = cache.get(&root, empty);
    let command = cache.command_revision();
    let rev = cache.rev();
    cache.acted();
    assert_ne!(cache.rev(), rev);
    assert!(Arc::ptr_eq(&first, &cache.get(&root, empty)));
    assert_eq!(cache.command_revision(), command, "navigation does not rebuild the command index");
    write(&root, "b");
    cache.acted();
    let start = Instant::now();
    while Arc::ptr_eq(&first, &cache.get(&root, empty)) {
        assert!(start.elapsed().as_secs() < 30, "it lands");
        std::thread::yield_now();
    }
    assert_eq!(cache.reads.get(), 1, "the asking thread read nothing");
    assert_ne!(cache.command_revision(), command);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn an_action_that_writes_nothing_keeps_the_package_set() {
    let root = temp("app");
    let mut app = App::new();
    app.set_data_root(root.clone());
    let first = app.package_set();
    let (rev, written) = (app.package_sets.rev(), app.packages_written());
    app.dispatch(crate::app::Action::Undo);
    assert_ne!(app.package_sets.rev(), rev);
    assert!(Arc::ptr_eq(&first, &app.package_set()));
    assert_eq!(app.packages_written(), written);
    write(&root, "b");
    app.dispatch(crate::app::Action::Undo);
    assert!(!Arc::ptr_eq(&first, &app.package_set()));
    let _ = std::fs::remove_dir_all(root);
}
