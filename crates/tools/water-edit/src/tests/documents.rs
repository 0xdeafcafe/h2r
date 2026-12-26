use super::{body, lake, river};
use crate::{Error, Level, Look, Op, Shape, Under, Waters};

fn some() -> Waters {
    let own = Look { name: "tar".into(), ..Look::presets().remove(0) };
    Waters {
        bodies: vec![lake([1.0, 2.0], 3.0), river(&[([0.0, 0.0], 2.0), ([9.0, 0.0], 3.0)], 1.0)],
        looks: vec![own],
        ..Waters::default()
    }
}

#[test]
fn every_edit_is_undone_by_the_op_it_gives() {
    let rectangle = Shape::Rectangle { at: [0.0, 0.0], size: [4.0, 2.0], turn: 30.0, z: 1.0 };
    let tar = Look { clarity: 0.1, ..some().looks[0].clone() };
    let ops = [
        Op::Level { level: Level { past: 100.0, ..Level::default() } },
        Op::Put { body: body("pool", rectangle.clone()), at: None },
        Op::Put { body: body("pool", rectangle.clone()), at: Some(1) },
        // In the place of the lake there is.
        Op::Put { body: body("lake-1", rectangle), at: None },
        Op::Remove { id: "lake-1".into() },
        Op::PutLook { look: tar, at: None },
        Op::PutLook { look: Look { name: "sea".into(), ..some().looks[0].clone() }, at: Some(0) },
        Op::RemoveLook { name: "tar".into() },
    ];
    for op in ops {
        let mut waters = some();
        let undo = waters.apply(&op).unwrap_or_else(|e| panic!("{op:?}: {e}"));
        assert!(waters != some(), "{op:?}");
        let after = waters.clone();
        let again = waters.apply(&undo).expect("undone");
        assert_eq!(waters, some(), "{op:?}");
        waters.apply(&again).expect("done again");
        assert_eq!(waters, after, "{op:?}");
    }
}

#[test]
fn water_that_cannot_be_is_refused_and_changes_nothing() {
    let shape = |shape| Op::Put { body: body("new", shape), at: None };
    let square = vec![[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
    let crossed = vec![[0.0, 0.0], [4.0, 4.0], [4.0, 0.0], [0.0, 4.0]];
    let named = |id: &str| Op::Put { body: body(id, Shape::Outline { points: square.clone(), z: 0.0 }), at: None };
    let mut dull = lake([0.0; 2], 0.0);
    dull.look = "none such".into();
    for op in [
        named(""),
        named("a b"),
        named("level"),
        Op::Put { body: dull, at: None },
        shape(Shape::Outline { points: crossed, z: 0.0 }),
        shape(Shape::Outline { points: square[..2].to_vec(), z: 0.0 }),
        shape(Shape::Rectangle { at: [0.0; 2], size: [0.0, 4.0], turn: 0.0, z: 0.0 }),
        shape(Shape::Lake { at: [0.0; 2], z: f32::NAN }),
        Op::Put { body: river(&[([0.0, 0.0], 2.0)], 1.0), at: None },
        Op::Put { body: river(&[([0.0, 0.0], 2.0), ([0.0, 0.0], 2.0)], 1.0), at: None },
        Op::Put { body: river(&[([0.0, 0.0], 2.0), ([9.0, 0.0], 0.0)], 1.0), at: None },
        Op::Remove { id: "none such".into() },
        Op::RemoveLook { name: "lake".into() },
        Op::Level { level: Level { look: "none such".into(), ..Level::default() } },
        Op::Level { level: Level { under: Under { fog: 0.0, ..Under::default() }, ..Level::default() } },
        Op::PutLook { look: Look { clarity: 0.0, ..Look::presets().remove(1) }, at: None },
    ] {
        let mut waters = some();
        assert!(waters.apply(&op).is_err(), "{op:?}");
        assert_eq!(waters, some(), "{op:?}");
    }
    // A look that water has stays.
    let mut waters = some();
    waters.level.look = "tar".into();
    assert!(matches!(waters.apply(&Op::RemoveLook { name: "tar".into() }), Err(Error::Bad { .. })));
}

#[test]
fn a_document_and_an_op_read_back_from_json() {
    let text = serde_json::to_string(&some()).expect("writes");
    assert_eq!(serde_json::from_str::<Waters>(&text).expect("reads"), some());
    // What is not said is what a new map has.
    assert_eq!(serde_json::from_str::<Waters>("{}").expect("reads"), Waters::default());
    let json = r#"{"op":"put","body":{"id":"river-2","look":"river","shape":{"river":{"path":[{"at":[0,0],"width":3},{"at":[9,1],"width":4}],"deep":1,"speed":2}}}}"#;
    let op: Op = serde_json::from_str(json).expect(json);
    some().apply(&op).expect("a river");
    let text = serde_json::to_string(&op).expect("writes");
    assert_eq!(serde_json::from_str::<Op>(&text).expect("reads"), op);
    assert!(serde_json::from_str::<Waters>(r#"{"seas":[]}"#).is_err());
}

#[test]
fn a_new_id_is_one_no_body_has() {
    assert_eq!(some().new_id("lake"), "lake-2");
    assert_eq!(some().new_id("pool"), "pool-1");
}

#[test]
fn every_preset_is_a_look_a_map_can_have() {
    let mut waters = Waters::default();
    for look in Look::presets() {
        assert_eq!(waters.look(&look.name), Some(look.clone()));
        waters.apply(&Op::PutLook { look, at: None }).expect("a look");
    }
}

#[test]
fn an_author_is_told_what_is_not_drawn() {
    let parts = |w: &Waters, level: bool| w.shows(level).iter().map(|r| r.part).collect::<Vec<_>>();
    assert!(parts(&Waters::default(), false).is_empty());
    assert_eq!(parts(&Waters::default(), true), ["level", "look", "foam", "floating", "under water", "split screen"]);
    let all = parts(&some(), false);
    assert_eq!(all, ["lake", "river", "look", "foam", "flow", "floating", "under water", "split screen"]);
    assert!(crate::game::ROWS.iter().all(|r| (r.shows == crate::game::Shows::Yes) == r.needs.is_empty()));
}
