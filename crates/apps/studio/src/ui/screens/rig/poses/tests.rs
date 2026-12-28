use super::*;

fn preset(name: &str) -> Preset {
    Preset { name: name.to_owned(), from: String::new(), nodes: Vec::new() }
}

#[test]
fn the_shelf_groups_matching_poses_in_compact_rows() {
    let saved = [preset("Standing guard"), preset("Thumbs up"), preset("Hands raised")];
    assert_eq!(
        lines(&saved, &[], "", [false; 2], 2),
        [vec![Line::Saved], vec![Line::Kept(0), Line::Kept(1)], vec![Line::Kept(2)]],
    );
    assert_eq!(lines(&saved, &[], "", [true, false], 2), [vec![Line::Saved]]);
    assert_eq!(lines(&saved, &[], "UP thumbs", [true; 2], 2), [vec![Line::Saved], vec![Line::Kept(1)]]);
    assert!(lines(&saved, &[], "sitting", [false; 2], 2).is_empty());
}

#[test]
fn a_clip_is_named_in_words() {
    assert_eq!(spoken("combat:rifle:idle"), "combat, rifle, idle");
}

#[test]
fn replacing_a_saved_pose_changes_its_picture_revision() {
    use crate::app::pose::PresetNode;
    let mut saved = preset("Hands raised");
    saved.nodes.push(PresetNode { node: "hand".into(), rotation: None, translation: Some([1.0, 0.0, 0.0]) });
    let revision = saved_revision(&saved, (4, 1));
    saved.nodes[0].translation = Some([2.0, 0.0, 0.0]);
    assert_ne!(saved_revision(&saved, (4, 1)), revision);
    assert_ne!(saved_revision(&saved, (4, 1)), saved_revision(&saved, (4, 2)));
}

#[test]
fn a_thumbnail_projects_the_pose_instead_of_the_rest_skeleton() {
    use tags::anim_sample::NodeDefault;

    let rest = NodeDefault { parent: -1, rotation: [0.0, 0.0, 0.0, 1.0], translation: [0.0; 3], scale: 1.0 };
    let c = Character {
        object: map::TagId::NULL, graph: map::TagId::NULL, name: String::new(), group: String::new(), map: None, doc: 1,
        rest: vec![rest, NodeDefault { parent: 0, translation: [0.0, 0.0, 1.0], ..rest }],
    };
    let mut start = ShelfPose { sample: crate::app::anim::player::rest(2), unmatched: Vec::new() };
    let at_rest = thumbs::project(&c, &start).unwrap();
    start.sample.nodes[1].translation = [0.0, 1.0, 0.0];
    start.sample.nodes[1].has_translation = true;
    assert_ne!(thumbs::project(&c, &start).unwrap(), at_rest);
}

#[cfg(feature = "native")]
#[test]
fn shelf_controls_preview_then_apply_saved_pose_and_clip_in_one_undo_each() {
    use crate::app::shell::LinkPage;
    use crate::app::{shell_tests::Temp, tag_tests};
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button as Mouse, Step};

    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = Temp::new("pose-shelf");
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let (mut app, ..) = tag_tests::app_with_registry(
        &tmp.0, crate::api::anim::tests::anim_map(true), tag_tests::registry(),
    );
    let object = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"bipd").unwrap().id;
    h.frames(&mut app, 3).unwrap();
    app.pose_open(object).unwrap();
    app.pose_set(1, None, Some([0.0, 0.0, 1.0])).unwrap();
    app.pose_preset_save("Shelf test").unwrap();
    let saved = app.pose_local(1).unwrap();
    app.pose_set(1, None, Some([0.0, 0.0, 2.0])).unwrap();
    let working = app.pose_local(1).unwrap();
    let serial = app.pose_serial();
    app.open_link_page(LinkPage::Pose);
    h.frames(&mut app, 4).unwrap();

    let row = "Shelf test###pose-Shelf test";
    let clip = "combat, idle###pose-clip-combat:idle";
    let ([_, top, _, foot], _) = h.scene.find(row).unwrap();
    assert!((foot - top - Card::swatch_height(size::POSE_CARD[1])).abs() < 1.0);
    h.step(&mut app, &Step::Hover(row.into())).unwrap();
    assert_eq!(app.pose_local(1).unwrap(), working);
    assert_eq!(app.pose_serial(), serial);
    h.step(&mut app, &Step::Move("##poses-add".into())).unwrap();
    assert_eq!(app.pose_local(1).unwrap(), working);

    h.step(&mut app, &Step::Click(row.into(), Mouse::Left)).unwrap();
    assert_eq!(app.pose_local(1).unwrap(), saved);
    assert!(app.pose_undo(false).unwrap());
    assert_eq!(app.pose_local(1).unwrap(), working);
    h.step(&mut app, &Step::Key(Key::Enter, 1)).unwrap();
    assert_eq!(app.pose_local(1).unwrap(), saved);
    assert!(app.pose_undo(false).unwrap());
    assert_eq!(app.pose_local(1).unwrap(), working);

    h.step(&mut app, &Step::Move(row.into())).unwrap();
    h.step(&mut app, &Step::Wheel(-6.0)).unwrap();
    h.step(&mut app, &Step::Click(clip.into(), Mouse::Left)).unwrap();
    assert_eq!(app.pose_step_title(true).as_deref(), Some("Apply combat, idle"));
    assert!(app.pose_undo(false).unwrap());
    assert_eq!(app.pose_local(1).unwrap(), working);

    h.step(&mut app, &Step::Wheel(6.0)).unwrap();
    h.step(&mut app, &Step::Move(row.into())).unwrap();
    h.step(&mut app, &Step::Down).unwrap();
    h.step(&mut app, &Step::Move("###rig-picture".into())).unwrap();
    assert_eq!(app.pose_local(1).unwrap(), working);
    h.step(&mut app, &Step::Up).unwrap();
    assert_eq!(app.pose_local(1).unwrap(), saved);
    assert!(app.pose_undo(false).unwrap());
    assert_eq!(app.pose_local(1).unwrap(), working);
}
