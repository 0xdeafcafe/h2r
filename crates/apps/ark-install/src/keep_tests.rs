//! A small store moved from folder to folder.
use super::*;

const ALL: [(&str, &str); 4] = [("repo.txt", "h2 tag repository"), ("halo3/index", "one"), ("halo3/levels/guardian.toml", "level"), ("raw/ab/abcd", "pixels")];

/// A data root with a store, and an empty folder to move it to.
fn store() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let base = fs::canonicalize(t.path()).unwrap();
    let (data, big) = (base.join("data"), base.join("big"));
    fs::create_dir_all(&big).unwrap();
    for (file, text) in ALL {
        put(&data.join("tags").join(file), text);
    }
    (t, data, big)
}

fn put(file: &Path, text: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

fn read(data: &Path, file: &str) -> Option<String> {
    fs::read_to_string(data.join("tags").join(file)).ok()
}

fn whole(data: &Path) -> bool {
    ALL.iter().all(|(file, text)| read(data, file).as_deref() == Some(*text))
}

/// As it is done to another disk, which copies.
fn far_away(data: &Path, stop: &AtomicBool, say: &mut dyn FnMut(Far)) -> Result<End, String> {
    copies(data, unfinished(data).ok_or("Nothing is being moved")?, stop, say)
}

fn go(data: &Path) -> Result<End, String> {
    far_away(data, &AtomicBool::new(false), &mut |_| {})
}

/// Go on until `files` more were done, then stop.
fn part(data: &Path, files: usize) -> End {
    let (stop, mut said) = (AtomicBool::new(false), 0);
    far_away(data, &stop, &mut |_| {
        said += 1;
        stop.store(said > files, Ordering::Relaxed);
    })
    .unwrap()
}

#[test]
fn it_is_read_from_the_new_folder_and_nothing_stays_at_the_old_one() {
    let (_t, data, big) = store();
    assert_eq!(place(&data), Place { path: data.join("tags"), elsewhere: false, there: true });
    let mut far = Vec::new();
    begin(&data, Some(&big)).unwrap();
    assert_eq!(far_away(&data, &AtomicBool::new(false), &mut |f| far.push(f)).unwrap(), End::Done);
    assert_eq!(place(&data), Place { path: big.join(FOLDER), elsewhere: true, there: true });
    assert!(whole(&data) && unfinished(&data).is_none());
    assert!(!data.join(LEAVING).exists() && !data.join(RECEIPT).exists());
    let copied = far.iter().rfind(|f| !f.clearing).unwrap();
    assert_eq!(copied.done, copied.total);
    // What is written through the data root is in the new folder.
    put(&data.join("tags/halo1/index"), "new");
    assert_eq!(fs::read_to_string(big.join(FOLDER).join("halo1/index")).unwrap(), "new");
}

#[test]
fn on_one_disk_the_folder_itself_goes_and_nothing_is_copied() {
    let (_t, data, big) = store();
    let other = big.with_file_name("other");
    fs::create_dir_all(&other).unwrap();
    for to in [Some(&big), Some(&other), None] {
        begin(&data, to.map(PathBuf::as_path)).unwrap();
        let ended = run(&data, &AtomicBool::new(false), &mut |f| panic!("{f:?} was copied"));
        assert_eq!(ended.unwrap(), End::Done);
        let goes = to.map_or(data.join("tags"), |to| to.join(FOLDER));
        assert_eq!(place(&data), Place { path: goes, elsewhere: to.is_some(), there: true });
        assert!(whole(&data) && unfinished(&data).is_none());
    }
    assert!(!big.join(FOLDER).exists() && !other.join(FOLDER).exists() && !data.join(COMING).exists());
}

#[test]
fn one_that_ended_between_the_folder_and_its_link_is_gone_on_from() {
    let (_t, data, big) = store();
    begin(&data, Some(&big)).unwrap();
    Move { stage: Stage::Carry, ..unfinished(&data).unwrap() }.write(&data).unwrap();
    fs::remove_dir(big.join(FOLDER)).unwrap();
    fs::rename(data.join("tags"), big.join(FOLDER)).unwrap();
    let on = || run(&data, &AtomicBool::new(false), &mut |f| panic!("{f:?} was copied"));
    assert_eq!(on().unwrap(), End::Done);
    assert!(whole(&data) && place(&data).elsewhere);

    // On the way back: the link is gone, and then the folder is there too.
    for moved in [false, true] {
        begin(&data, None).unwrap();
        Move { stage: Stage::Carry, ..unfinished(&data).unwrap() }.write(&data).unwrap();
        unlink(&data.join("tags")).unwrap();
        if moved {
            fs::rename(big.join(FOLDER), data.join("tags")).unwrap();
        }
        assert_eq!(on().unwrap(), End::Done);
        assert!(whole(&data) && !place(&data).elsewhere && !data.join(COMING).exists());
        if !moved {
            begin(&data, Some(&big)).unwrap();
            assert_eq!(on().unwrap(), End::Done);
        }
    }
}

#[test]
fn it_can_go_on_to_another_folder_and_back() {
    let (_t, data, big) = store();
    let other = big.with_file_name("other");
    fs::create_dir_all(&other).unwrap();
    for to in [Some(&big), Some(&other), None] {
        begin(&data, to.map(PathBuf::as_path)).unwrap();
        assert_eq!(go(&data).unwrap(), End::Done);
        assert!(whole(&data));
    }
    assert!(!place(&data).elsewhere);
    assert!(!big.join(FOLDER).exists() && !other.join(FOLDER).exists() && big.exists(), "the folder that was chosen stays");
}

#[test]
fn one_that_was_stopped_goes_on_and_takes_what_changed_with_it() {
    let (_t, data, big) = store();
    begin(&data, Some(&big)).unwrap();
    assert_eq!(part(&data, 2), End::Stopped);
    assert!(whole(&data) && !place(&data).elsewhere, "it is used where it was until all is there");

    // Meanwhile a level was deleted, one was added and one file grew.
    fs::remove_file(data.join("tags/halo3/levels/guardian.toml")).unwrap();
    put(&data.join("tags/halo3/levels/chill.toml"), "new");
    put(&data.join("tags/raw/ab/abcd"), "more pixels");
    put(&big.join(FOLDER).join("mine.txt"), "mine");
    let mut far = Vec::new();
    assert_eq!(far_away(&data, &AtomicBool::new(false), &mut |f| far.push(f)).unwrap(), End::Done);
    assert_eq!(far[0].done, 3, "`one` is there, and is not copied twice");
    assert!(big.join(FOLDER).join("mine.txt").exists(), "only what ick copied goes from there");
    assert_eq!(read(&data, "halo3/levels/guardian.toml"), None);
    assert_eq!(read(&data, "halo3/levels/chill.toml").as_deref(), Some("new"));
    assert_eq!(read(&data, "raw/ab/abcd").as_deref(), Some("more pixels"));
}

#[test]
fn one_that_stopped_while_it_cleared_is_done_already() {
    let (_t, data, big) = store();
    begin(&data, Some(&big)).unwrap();
    // The first word and each of the four copies, then one that goes.
    assert_eq!(part(&data, 5), End::Stopped);
    assert_eq!(unfinished(&data).unwrap().stage, Stage::Clear);
    assert!(whole(&data) && place(&data).elsewhere);
    assert!(leave(&data).unwrap_err().contains("already"));
    assert!(begin(&data, None).is_err(), "one at a time");
    assert_eq!(go(&data).unwrap(), End::Done);
    assert!(whole(&data) && !data.join(LEAVING).exists());
}

#[test]
fn a_stop_in_the_middle_of_the_switch_is_gone_on_from() {
    let (_t, data, big) = store();
    begin(&data, Some(&big)).unwrap();
    copy_all(&data, &data.join("tags"), &big.join(FOLDER), &AtomicBool::new(false), &mut |_| {}).unwrap();
    Move { stage: Stage::Switch, ..unfinished(&data).unwrap() }.write(&data).unwrap();
    fs::rename(data.join("tags"), data.join(LEAVING)).unwrap();
    assert_eq!(go(&data).unwrap(), End::Done);
    assert!(whole(&data));

    // On the way back the link is gone and the folder not yet in its place.
    begin(&data, None).unwrap();
    copy_all(&data, &data.join("tags"), &data.join(COMING), &AtomicBool::new(false), &mut |_| {}).unwrap();
    Move { stage: Stage::Switch, ..unfinished(&data).unwrap() }.write(&data).unwrap();
    unlink(&data.join("tags")).unwrap();
    assert_eq!(go(&data).unwrap(), End::Done);
    assert!(whole(&data) && !place(&data).elsewhere);
}

#[test]
fn left_where_it_was_only_the_copies_go() {
    let (_t, data, big) = store();
    begin(&data, Some(&big)).unwrap();
    assert_eq!(part(&data, 2), End::Stopped);
    put(&big.join(FOLDER).join("mine.txt"), "mine");
    leave(&data).unwrap();
    assert!(whole(&data) && unfinished(&data).is_none());
    assert_eq!(files(&big).unwrap().len(), 1, "what somebody put there stays");
}

#[test]
fn a_folder_that_is_away_is_waited_for_or_found() {
    let (_t, data, big) = store();
    begin(&data, Some(&big)).unwrap();
    go(&data).unwrap();
    let moved = big.with_file_name("renamed");
    fs::rename(&big, &moved).unwrap();
    assert!(!place(&data).there);
    assert!(begin(&data, None).unwrap_err().contains("can't be reached"));
    assert!(fs::create_dir_all(data.join("tags/halo3")).is_err(), "nothing is written where it was");
    assert!(found(&data, &data).unwrap_err().contains("no converted levels"));
    found(&data, &moved).unwrap();
    assert!(whole(&data));
}

#[test]
fn a_folder_that_will_not_do_is_refused_and_nothing_is_begun() {
    let (_t, data, big) = store();
    assert!(begin(&data, None).unwrap_err().contains("already"));
    assert!(begin(&data, Some(&data.join("tags/raw"))).unwrap_err().contains("ick's own"));
    assert!(begin(&data, Some(&big.join("nowhere"))).is_err());
    put(&big.join(FOLDER).join("mine.txt"), "mine");
    assert!(begin(&data, Some(&big)).unwrap_err().contains("already"));
    assert!(unfinished(&data).is_none() && go(&data).is_err());
    fs::remove_dir_all(data.join("tags")).unwrap();
    assert!(begin(&data, Some(&big)).unwrap_err().contains("nothing to move"));
}
