//! The read of a disc's levels for names, over invented files.

use hs::fixture::Exe;

use super::*;

fn disc(files: &[&str]) -> DiscBytes {
    DiscBytes::new(files.iter().map(|name| ((*name).to_owned(), 4096, None)).collect(), 1 << 20)
}

#[test]
fn one_read_does_for_every_level_of_a_disc() {
    let mut names = Names::default();
    assert!(!names.begin(&disc(&["Yard.map", "pier.map", "default.xbe"])));
    assert_eq!(names.reading().as_deref(), Some("Reading names from the other maps, 0 of 2"));
    names.reading = None;
    names.begin(&disc(&["pier.map", "yard.map", "default.xbe"]));
    assert!(names.reading().is_none(), "the same disc with another level open is not read again");
    names.begin(&disc(&["pier.map", "tower.map"]));
    assert!(names.reading().is_some(), "another disc is");
}

#[test]
fn a_map_by_itself_says_there_are_no_others() {
    let mut names = Names::default();
    names.begin(&disc(&["yard.map"]));
    assert!(names.reading().is_none());
    assert!(names.failed().is_some_and(|why| why.contains("open a Halo 2 disc")));
}

#[test]
fn levels_that_do_not_read_are_passed_and_said() {
    let bytes = disc(&["pier.map", "yard.map"]);
    let mut names = Names::default();
    names.begin(&bytes);
    let mut reading = names.reading.take().unwrap();
    let catalog = Exe { types: vec!["void".into()], ..Exe::default() }.catalog();
    // The files are not laid over the page's, so neither opens.
    assert!(reading.step(&catalog) && reading.done == 1);
    assert!(!reading.step(&catalog));
    let problems = names.end(reading);
    assert!(names.failed().is_some_and(|why| why.contains("pier: ")), "{:?}", names.failed());
    assert!(problems.len() == 1 && problems[0].starts_with("yard: "), "{problems:?}");
}
