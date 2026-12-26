use crate::doc::Cinematic;
use crate::timeline::{Kind, MAIN};
use crate::{File, History, Ripple};

/// As a person writes one, with a comment, short forms and whole numbers.
const BY_HAND: &str = r"# The arrival, first pass.
format: 1
title: The arrival
script: the_arrival
map: example
points: [{name: a, position: [0, 0, 2], orientation: [0, 0, 0]}]
flags: [{name: mark, position: [4, 0, 0], facing: [0, 0]}]
titles: [{name: title_0, text: Chapter one, tick: 30, seconds: [0.5, 2, 0.5]}]
shots:
- {kind: cut, point: a, ticks: 75, travel: 0}
- {kind: animation, source: dolly.jma, anchor: mark, keys: [{position: [0, 0, 1], orientation: [0, 0, 0]}]}
";

#[test]
fn a_document_nobody_changed_is_saved_as_it_was() {
    let mut file = File::open(BY_HAND).unwrap();
    let doc = file.doc().clone();
    assert!(!file.is_changed(&doc));
    assert_eq!(file.save(&doc), Ok(BY_HAND));

    // Looking at it as tracks, and an edit taken back, change nothing.
    let mut history = History::new(doc);
    history
        .edit_timeline("Look", |line| Ok(line.main.tracks.len()))
        .unwrap();
    history
        .edit_timeline("Move", |line| {
            let title = line.main.tracks[1].clips[0].id;
            line.edit(MAIN)?.move_clips(&[title], 5, None, Ripple::Off)
        })
        .unwrap();
    assert!(file.is_changed(history.doc()));
    history.undo();
    assert_eq!(file.save(history.doc()), Ok(BY_HAND));
}

#[test]
fn a_changed_document_is_written_and_opens_again() {
    let mut file = File::open(BY_HAND).unwrap();
    let mut history = History::new(file.doc().clone());
    history
        .edit_timeline("Add track", |line| {
            line.edit(MAIN)?.add_track("Music", Kind::Sound, None)
        })
        .unwrap();
    let text = file.save(history.doc()).unwrap().to_owned();
    assert_ne!(text, BY_HAND);
    let again = File::open(&text).unwrap();
    assert_eq!(again.doc(), history.doc());
    assert!(again.doc().shots.is_empty(), "the shots are clips now");
    assert!(!file.is_changed(history.doc()));
}

#[test]
fn a_document_that_cannot_play_is_not_written() {
    let mut file = File::open(BY_HAND).unwrap();
    let mut doc: Cinematic = file.doc().clone();
    doc.points.clear();
    assert!(file.save(&doc).unwrap_err().contains("no camera point"));
    let was = file.doc().clone();
    assert_eq!(file.save(&was), Ok(BY_HAND));
    assert!(File::open("format: 2").is_err());
}
