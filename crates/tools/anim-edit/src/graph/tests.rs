//! A made-up graph, built by the document's own calls, read and edited.

use std::sync::Arc;

use serde_json::json;

use super::*;

#[test]
fn a_graph_lists_each_name_it_plays_by_once() {
    let play = |name: &str| Play { name: name.into(), clip: ClipRef { graph: -1, clip: 0 } };
    let kind = |name: &str, actions: &[&str], overlays: &[&str]| Type {
        name: name.into(),
        actions: actions.iter().map(|name| play(name)).collect(),
        overlays: overlays.iter().map(|name| play(name)).collect(),
        ..Type::default()
    };
    let class = |name: &str, types| Class { name: name.into(), types, ik: Vec::new() };
    let mode = |name: &str, classes| Mode { name: name.into(), classes, ik: Vec::new() };
    let graph = Graph {
        modes: vec![
            mode("crouch", vec![class("rifle", vec![kind("any", &["idle", "melee"], &[])])]),
            mode("combat", vec![class("rifle", vec![kind("any", &["idle"], &["aim_still"]), kind("br", &["idle", ""], &[])])]),
        ],
        ..Graph::default()
    };
    let names = graph.names(false);
    assert_eq!((names.modes, names.classes), (vec!["combat".into(), "crouch".into()], vec!["rifle".to_owned()]));
    assert_eq!((names.types, names.plays), (vec!["any".into(), "br".into()], vec!["idle".into(), "melee".to_owned()]));
    assert_eq!(graph.names(true).plays, ["aim_still"]);
}

#[test]
fn a_clip_is_seen_in_the_set_that_plays_it_else_the_one_it_is_named_for() {
    let kind = |name: &str, clip: usize| Type {
        name: name.into(),
        actions: vec![Play { name: "idle".into(), clip: ClipRef::own(clip) }],
        ..Type::default()
    };
    let class = |name: &str, types| Class { name: name.into(), types, ik: Vec::new() };
    let mode = |name: &str, classes| Mode { name: name.into(), classes, ik: Vec::new() };
    let clip = |name: &str| Clip {
        name: name.into(),
        kind: ClipType::Base,
        frames: 9,
        loop_from: 0,
        weight: 1.0,
        next: None,
        first: None,
        movement: 0,
        events: Vec::new(),
    };
    let graph = Graph {
        clips: ["airborne", "combat:rifle:idle", "combat:rifle:melee", "combat:rifle:br:melee", "nod"].map(clip).into(),
        modes: vec![
            mode("any", vec![class("any", vec![kind("any", 0)])]),
            mode("combat", vec![class("any", vec![kind("any", 1)]), class("rifle", vec![kind("any", 1), kind("br", 0)])]),
        ],
        ..Graph::default()
    };
    assert_eq!(graph.set_of(0), Some([0, 0, 0]));
    assert_eq!(graph.set_of(1), Some([1, 1, 0]), "both play it, and this one it is named for");
    assert_eq!(graph.set_of(2), Some([1, 1, 0]), "nothing plays it");
    assert_eq!(graph.set_of(3), Some([1, 1, 1]));
    assert_eq!(graph.set_of(4), None);
    assert_eq!(graph.set_of(9), None);
}

const BASE: u32 = 0x8000_1000;
const ROOT: u32 = BASE + 0x10;

fn blank() -> GraphDoc {
    let strings: Arc<[Option<String>]> =
        vec![Some(String::new()), Some("idle".into()), None].into();
    GraphDoc::new(
        vec![0; 0x10 + schema::GRAPH.size as usize],
        BASE,
        ROOT,
        strings,
    )
    .unwrap()
}

fn edits(json: serde_json::Value) -> Vec<Edit> {
    serde_json::from_value(json).unwrap()
}

/// Reopened from its bytes, as an editor would: nothing to undo.
fn reopened(doc: &GraphDoc) -> GraphDoc {
    let own = [Some(String::new()), Some("idle".to_owned()), None];
    let strings: Vec<_> = own
        .into_iter()
        .chain(doc.new_strings().iter().cloned().map(Some))
        .collect();
    GraphDoc::new(doc.bytes().to_vec(), BASE, ROOT, strings.into()).unwrap()
}

/// Four clips, `combat:rifle:any` with a transition into a crouch that
/// `crouch:any:any` holds, and a kill in `combat:any:any`.
fn sample() -> GraphDoc {
    let mut doc = blank();
    for (i, (name, frames)) in [
        ("rifle idle", 30),
        ("walk", 20),
        ("to crouch", 10),
        ("aim", 5),
    ]
    .iter()
    .enumerate()
    {
        assert_eq!(doc.add("animations"), Ok(i as u32));
        doc.set(&format!("animations[{i}].name"), Value::Name(name))
            .unwrap();
        doc.set(&format!("animations[{i}].frame_count"), Value::Int(*frames))
            .unwrap();
        for link in ["linked_animation_a", "linked_animation_b"] {
            doc.set(&format!("animations[{i}].{link}"), Value::Int(-1))
                .unwrap();
        }
    }
    doc.add("sound_references").unwrap();
    doc.edit(&edits(json!([
        {"do": "add_state", "set": "combat:rifle:any", "name": "idle", "clip": "rifle idle"},
        {"do": "add_state", "set": "combat:rifle:any", "name": "move_front", "clip": 1},
        {"do": "add_state", "set": "combat:rifle:any", "name": "aim_still_up", "overlay": true, "clip": "aim"},
        {"do": "add_state", "set": "crouch:any:any", "name": "idle", "clip": 0},
        {"do": "add_transition", "set": "combat:rifle:any", "from": "idle", "to": "crouch:idle", "clip": "to crouch"},
        {"do": "add_state", "set": "combat:any:any", "name": "idle", "clip": 0},
        {"do": "add_event", "clip": "walk", "frame": 11, "event": "left_foot"},
        {"do": "add_event", "clip": "walk", "frame": 4, "sound": 0, "marker": "left foot"},
    ])))
    .unwrap();
    let graph = doc.graph().unwrap();
    let (any, _) = graph.set(&Set::new("combat", ANY, ANY)).unwrap();
    let list = format!("{any}.death_and_damage");
    doc.add(&list).unwrap();
    doc.set(&format!("{list}[0].label"), Value::Name("h_kill"))
        .unwrap();
    for side in 0..DIRECTIONS.len() {
        doc.add(&format!("{list}[0].directions")).unwrap();
        for part in 0..PARTS.len() {
            let parts = format!("{list}[0].directions[{side}].regions");
            doc.add(&parts).unwrap();
            for field in ["graph_index", "animation_index"] {
                doc.set(&format!("{parts}[{part}].{field}"), Value::Int(-1))
                    .unwrap();
            }
        }
    }
    doc.settle().unwrap();
    reopened(&doc)
}

fn rifle() -> Set {
    Set::new("combat", "rifle", ANY)
}

#[test]
fn a_graph_reads_as_sets_states_transitions_and_events() {
    let g = sample().graph().unwrap();
    let sets: Vec<String> = g.sets().iter().map(|(s, ..)| s.to_string()).collect();
    assert_eq!(
        sets,
        ["combat:any:any", "combat:rifle:any", "crouch:any:any"]
    );
    let (_, kind) = g.set(&rifle()).unwrap();
    assert_eq!(
        kind.actions[0],
        Play {
            name: "idle".into(),
            clip: ClipRef::own(0)
        }
    );
    assert_eq!(
        kind.overlays[0],
        Play {
            name: "aim_still_up".into(),
            clip: ClipRef::own(3)
        }
    );
    let way = &kind.transitions[0].to[0];
    assert_eq!(
        (way.name.as_str(), way.clip),
        ("combat:rifle:idle:2:crouch:idle", ClipRef::own(2))
    );
    let events: Vec<_> = g.clips[1]
        .events
        .iter()
        .map(|e| (e.frame, e.what.words()))
        .collect();
    assert_eq!(
        events,
        [
            (4, "sound 0 at left foot".to_owned()),
            (11, "left_foot".to_owned())
        ]
    );
    assert_eq!(g.problems(), []);
    assert_eq!(g.unused(), Vec::<usize>::new());
}

#[test]
fn a_state_is_looked_for_exactly_and_then_in_any() {
    let g = sample().graph().unwrap();
    let br = Set::new("combat", "rifle", "br");
    let tried: Vec<String> = br.tried().iter().take(5).map(Set::to_string).collect();
    assert_eq!(
        tried,
        [
            "combat:rifle:br",
            "combat:rifle:any",
            "combat:any:br",
            "combat:any:any",
            "any:rifle:br"
        ]
    );
    assert_eq!(g.find(&br, false, "move_front").unwrap().set, rifle());
    let pistol = Set::new("combat", "pistol", "mg");
    assert_eq!(
        g.find(&pistol, false, "idle").unwrap().set,
        Set::new("combat", ANY, ANY)
    );
    assert_eq!(g.find(&pistol, false, "move_front"), None);
    assert_eq!(
        g.find(&br, false, "aim_still_up"),
        None,
        "an overlay is not an action"
    );
}

#[test]
fn an_untouched_or_undone_graph_gives_back_the_same_bytes() {
    let mut doc = sample();
    let before = doc.bytes().to_vec();
    assert!(!doc.is_changed());
    doc.edit(&edits(
        json!([{"do": "loop_from", "clip": "walk", "frame": 3}]),
    ))
    .unwrap();
    assert_eq!(
        doc.bytes().len(),
        before.len(),
        "a field is written where it lies"
    );
    doc.edit(&edits(json!([
        {"do": "add_state", "set": "warthog_d:any:any", "name": "idle", "clip": "walk"},
        {"do": "remove", "at": {"set": "combat:rifle:any", "state": "idle"}},
    ])))
    .unwrap();
    let after = doc.bytes().to_vec();
    let names = doc.new_strings().to_vec();
    assert_eq!(names, ["warthog_d"]);
    assert_eq!(doc.undo().as_deref(), Some("2 graph edits"));
    assert_eq!(doc.undo().as_deref(), Some("walk repeats from frame 3"));
    assert_eq!(doc.undo(), None);
    assert_eq!(doc.bytes(), before);
    assert!(!doc.is_changed() && doc.new_strings().is_empty());
    doc.redo().unwrap();
    doc.redo().unwrap();
    assert_eq!((doc.bytes(), doc.new_strings()), (&after[..], &names[..]));
}

#[test]
fn a_batch_is_all_or_none() {
    let mut doc = sample();
    let before = doc.bytes().to_vec();
    let bad = doc.edit(&edits(json!([
        {"do": "add_state", "set": "combat:rifle:br", "name": "reload_1", "clip": "walk"},
        {"do": "play", "at": {"set": "combat:rifle:any", "state": "swim"}, "clip": "walk"},
    ])));
    assert_eq!(
        bad.unwrap_err(),
        "edit 1: no state \"swim\" (there is idle, move_front)"
    );
    assert_eq!(doc.bytes(), before);
    assert!(doc.new_strings().is_empty() && doc.undo().is_none());
}

/// The lists the game searches stay in its order, and its own reader takes
/// what comes out.
#[test]
fn new_entries_go_where_the_games_search_finds_them() {
    let mut doc = sample();
    doc.edit(&edits(json!([
        {"do": "add_state", "set": "zz:any:any", "name": "z", "clip": "walk"},
        {"do": "add_state", "set": "combat:rifle:any", "name": "a", "clip": "aim"},
        {"do": "add_state", "set": "combat:bow:any", "name": "idle", "clip": "aim"},
    ])))
    .unwrap();
    let ids = |names: Vec<tags::StringId>| {
        let ids: Vec<i32> = names.iter().map(|n| n.0 as i32).collect();
        assert!(ids.is_sorted(), "{ids:x?}");
        ids.len()
    };
    let g = tags::anim::AnimationGraph::decode_in(doc.bytes(), BASE, ROOT).unwrap();
    assert_eq!(ids(g.modes.iter().map(|m| m.name).collect()), 3);
    for mode in &g.modes {
        ids(mode.classes.iter().map(|c| c.name).collect());
        for class in &mode.classes {
            ids(class.types.iter().map(|t| t.name).collect());
            for kind in &class.types {
                ids(kind.actions.iter().map(|a| a.name).collect());
                ids(kind.overlays.iter().map(|a| a.name).collect());
            }
        }
    }
    let g = doc.graph().unwrap();
    assert_eq!(
        g.find(&Set::new("zz", ANY, ANY), false, "z").unwrap().clip,
        ClipRef::own(1)
    );
    assert_eq!(
        g.find(&Set::new("combat", "bow", "x"), false, "idle")
            .unwrap()
            .clip,
        ClipRef::own(3)
    );
    assert_eq!(
        g.set(&rifle()).unwrap().1.transitions.len(),
        1,
        "what was there came along"
    );
}

#[test]
fn a_renamed_state_or_mode_takes_its_transitions() {
    let mut doc = sample();
    let done = doc.edit(&edits(json!([
        {"do": "rename", "at": {"set": "crouch:any:any", "state": "idle"}, "name": "rest"},
        {"do": "rename", "at": {"set": "combat:rifle:any", "state": "idle"}, "name": "stand"},
        {"do": "rename", "at": {"set": "crouch"}, "name": "low"},
    ])));
    assert_eq!(
        done.unwrap()[0],
        "crouch:any:any idle renamed rest, with 1 transition"
    );
    let g = doc.graph().unwrap();
    let from = &g.set(&rifle()).unwrap().1.transitions[0];
    assert_eq!(
        (from.state.as_str(), from.name.as_str()),
        ("stand", "stand")
    );
    assert_eq!(
        (from.to[0].mode.as_str(), from.to[0].state.as_str()),
        ("low", "rest")
    );
    let taken = doc.edit(&edits(
        json!([{"do": "rename", "at": {"set": "low"}, "name": "combat"}]),
    ));
    assert_eq!(taken.unwrap_err(), "the graph already has combat");
}

#[test]
fn a_removed_place_takes_the_transitions_that_lead_nowhere() {
    let mut doc = sample();
    let done = doc
        .edit(&edits(json!([{"do": "remove", "at": {"set": "crouch"}}])))
        .unwrap();
    assert_eq!(done, ["crouch removed, with 1 transition"]);
    let g = doc.graph().unwrap();
    assert!(g.set(&rifle()).unwrap().1.transitions.is_empty());
    assert_eq!(
        g.unused(),
        [2],
        "the clip on the way there is no longer played"
    );
    doc.undo().unwrap();
    let way = json!([{"do": "remove", "at": {"set": "combat:rifle:any", "state": "idle", "to": "crouch:idle"}}]);
    doc.edit(&edits(way)).unwrap();
    let g = doc.graph().unwrap();
    assert!(
        g.set(&rifle()).unwrap().1.transitions.is_empty(),
        "no transition is left without a way"
    );
    assert_eq!(g.modes.len(), 2);
}

#[test]
fn a_set_is_copied_with_everything_it_plays() {
    let mut doc = sample();
    doc.edit(&edits(json!([
        {"do": "copy_set", "set": "combat:any:any", "to": "combat:any:br"},
        {"do": "copy_set", "set": "combat:rifle:any", "to": "sprint:rifle:any"},
        {"do": "play", "at": {"set": "combat:any:br", "damage": "h_kill", "from": "back", "part": "head"}, "clip": "walk"},
    ])))
    .unwrap();
    let g = doc.graph().unwrap();
    let hit = |kind: &str| g.set(&Set::new("combat", ANY, kind)).unwrap().1.damage[0].hits[3][2];
    assert_eq!(
        (hit("br"), hit(ANY)),
        (ClipRef::own(1), ClipRef::NONE),
        "the copy has lists of its own"
    );
    let (_, sprint) = g.set(&Set::new("sprint", "rifle", ANY)).unwrap();
    let (_, rifle) = g.set(&rifle()).unwrap();
    assert_eq!(sprint, rifle);
    doc.edit(&edits(
        json!([{"do": "copy_set", "set": "combat:any:br", "to": "crouch:any:br"}]),
    ))
    .unwrap();
    let g = doc.graph().unwrap();
    let (_, crouch) = g.set(&Set::new("crouch", ANY, "br")).unwrap();
    let (_, combat) = g.set(&Set::new("combat", ANY, "br")).unwrap();
    assert_eq!(crouch, combat, "damage and all");
}

#[test]
fn events_are_added_moved_and_removed_inside_their_clip() {
    let mut doc = sample();
    doc.edit(&edits(json!([
        {"do": "add_event", "clip": "walk", "frame": 19, "event": 10},
        {"do": "move_event", "clip": "walk", "list": "frame", "index": 0, "frame": 12},
        {"do": "remove_event", "clip": "walk", "list": "sound", "index": 0},
    ])))
    .unwrap();
    let g = doc.graph().unwrap();
    let events: Vec<_> = g.clips[1]
        .events
        .iter()
        .map(|e| (e.frame, e.what.words()))
        .collect();
    assert_eq!(
        events,
        [(12, "left_foot".to_owned()), (19, "event 10".to_owned())]
    );
    let refused =
        |doc: &mut GraphDoc, edit: serde_json::Value| doc.edit(&edits(json!([edit]))).unwrap_err();
    let late = refused(
        &mut doc,
        json!({"do": "add_event", "clip": "walk", "frame": 20, "event": "left_foot"}),
    );
    assert_eq!(late, "walk has frames 0 to 19, not 20");
    let sound = refused(
        &mut doc,
        json!({"do": "add_event", "clip": "walk", "frame": 2, "sound": 1}),
    );
    assert!(sound.starts_with("no sound 1: the graph lists 1"));
    let both = refused(
        &mut doc,
        json!({"do": "add_event", "clip": "walk", "frame": 2, "sound": 0, "effect": 0}),
    );
    assert_eq!(both, "give one of event, sound and effect");
}

#[test]
fn a_place_that_cannot_play_is_a_problem() {
    let mut doc = sample();
    let (path, _) = doc
        .graph()
        .unwrap()
        .set(&rifle())
        .map(|(p, k)| (p, k.clone()))
        .unwrap();
    doc.set(&format!("{path}.actions[0].animation_index"), Value::Int(9))
        .unwrap();
    doc.set("animations[1].frame_events[0].frame", Value::Int(40))
        .unwrap();
    let words: Vec<String> = doc
        .graph()
        .unwrap()
        .problems()
        .into_iter()
        .map(|p| p.words)
        .collect();
    assert_eq!(
        words,
        [
            "combat:rifle:any idle plays clip 9, and the graph has 4",
            "walk: left_foot at frame 40, and the clip has 20",
        ]
    );
    assert!(GraphDoc::new(vec![0xff; 0x200], BASE, BASE, Vec::new().into()).is_err());
}

#[test]
fn a_transition_is_tied_to_a_change_point_and_let_go() {
    let mut doc = sample();
    let way = json!({"set": "combat:rifle:any", "state": "idle", "to": "crouch:idle"});
    let link = |doc: &GraphDoc| {
        let g = doc.graph().unwrap();
        g.set(&rifle()).unwrap().1.transitions[0].to[0].link
    };
    let done = doc
        .edit(&edits(json!([{"do": "link", "at": way, "link": 2}])))
        .unwrap();
    assert!(done[0].ends_with("waits for event 6"), "{}", done[0]);
    assert_eq!(link(&doc), 2);
    doc.undo().unwrap();
    assert_eq!(link(&doc), LINK_NONE);
    let far = doc.edit(&edits(json!([{"do": "link", "at": way, "link": 5}])));
    assert_eq!(
        far.unwrap_err(),
        "no link 5: 0 is any time, 1 to 4 a change point"
    );
    let state = json!({"set": "combat:rifle:any", "state": "idle"});
    let state = doc.edit(&edits(json!([{"do": "link", "at": state, "link": 1}])));
    assert!(state.unwrap_err().contains("is not a transition"));
}

#[test]
fn a_clip_says_where_a_tied_transition_can_leave_it() {
    let mut doc = sample();
    doc.edit(&edits(json!([
        {"do": "add_event", "clip": "walk", "frame": 14, "event": 6},
        {"do": "add_event", "clip": "walk", "frame": 4, "event": 6},
    ])))
    .unwrap();
    let g = doc.graph().unwrap();
    assert_eq!(g.clips[1].change_frames(2), [4, 14]);
    assert!(g.clips[1].change_frames(1).is_empty());
    assert!(g.clips[1].change_frames(LINK_NONE).is_empty());
}
