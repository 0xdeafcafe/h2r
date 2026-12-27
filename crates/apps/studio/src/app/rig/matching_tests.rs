//! The names a match goes by. The match itself is `anim_edit`'s to test, and
//! the calls on a character are tested through `pose.match`
//! (`api/tests/pose_tests.rs`).

use anim_edit::{AnimDoc, Node};

use super::*;

fn skeleton(names: &[Option<&str>]) -> GltfClip {
    let nodes = names.iter().enumerate().map(|(i, n)| Node { name: n.map(str::to_owned), parent: i as i16 - 1 }).collect();
    GltfClip { clip: AnimDoc::new("clip".to_owned(), 2, nodes).unwrap(), rest: Vec::new(), notes: Vec::new() }
}

#[test]
fn no_two_bones_of_a_file_are_called_the_same() {
    let from = skeleton(&[Some("Hips"), None, Some("Tip"), Some("Tip"), Some(" ")]);
    assert_eq!(labels(&from), ["Hips", "bone 1 of 5", "Tip", "Tip (2)", "bone 4 of 5"]);
}

#[test]
fn a_clip_is_called_after_its_file_when_it_is_the_only_one() {
    let clip = |clips: &[&str], clip: usize| Opened {
        path: PathBuf::from("/invented/Big Wave.glb"),
        clips: clips.iter().map(|&c| c.to_owned()).collect(),
        clip,
        from: skeleton(&[Some("Hips")]),
        labels: Vec::new(),
        asked: Vec::new(),
    };
    let one = clip(&["Armature|Action"], 0);
    assert_eq!((one.file().as_str(), one.usual().as_str()), ("Big Wave.glb", "big_wave"));
    assert_eq!(clip(&["Walk", "Run Fast"], 1).usual(), "run_fast");
}

#[test]
fn a_name_says_where_the_clip_goes() {
    let of = |name: &str| {
        let at = placed(name);
        [at.mode, at.class, at.weapon_type, at.action]
    };
    assert_eq!(of("wave"), ["any", "any", "any", "wave"]);
    assert_eq!(of("posing:Big Wave"), ["posing", "any", "any", "big_wave"]);
    assert_eq!(of("combat:rifle:br:melee"), ["combat", "rifle", "br", "melee"]);
}

#[test]
fn a_row_says_why_it_is_as_it_is() {
    let row = |why| Match { source: 0, target: None, why };
    assert_eq!(because(&row(None), "LeftHandPinky1"), "No such finger");
    assert_eq!(because(&row(None), "Tail"), "No such bone");
    assert_eq!(because(&row(Some(Why::Choice)), "Tail"), "Your choice");
}
