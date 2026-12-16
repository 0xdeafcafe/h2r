use super::*;

const SCNR: &str = r"scnr:scenarios\test\example";

fn row(palette: i64, at: [f32; 3]) -> JsonMap<String, Value> {
    let mut m = JsonMap::new();
    m.insert("palette_index".into(), json!(palette));
    m.insert("position".into(), json!(at));
    m
}

fn base() -> Fixtures {
    Fixtures {
        rows: vec![row(0, [1.0, 2.0, 3.0]), row(1, [4.0, 5.0, 6.0])],
        palette: vec![Some(r"ligh:lights\lamp".into()), Some(r"ligh:lights\torch".into())],
    }
}

fn block(id: &str, path: &str, op: Op, like: Option<usize>, index: Option<usize>) -> Patch {
    Patch {
        id: id.into(),
        label: None,
        tag: SCNR.into(),
        maps: Maps::Names(vec!["example".into()]),
        on: true,
        block: vec![BlockLine { path: path.into(), op, like, index, to: None }],
        set: Vec::new(),
        raw: None,
        new: None,
        take: None,
    }
}

fn set(id: &str, path: &str, value: Value) -> Patch {
    let line = ::workspace::SetLine::from_json(path, &value).unwrap();
    Patch::set(id, SCNR, Maps::Names(vec!["example".into()]), line)
}

/// The tool's own patches, in order, lie over the tag document's rows: a
/// duplicate copies its row, a set replaces one field, a remove shifts
/// the rows after it. Patches it did not write, or of another level or
/// tag, are already in the rows or not this level's.
#[test]
fn the_tools_patches_lie_over_the_placements_in_order() {
    let list = vec![
        block("p-0001", "light_fixtures", Op::Add, Some(0), None),
        set("p-0002", "light_fixtures[2].position", json!([9.0, 9.0, 9.0])),
        block("p-0003", "light_fixtures", Op::Remove, None, Some(0)),
        set("p-0004", "light_fixtures[0].position", json!([7.0, 7.0, 7.0])),
        // Not the tool's: left alone.
        set("p-0009", "light_fixtures[0].position", json!([0.0, 0.0, 0.0])),
    ];
    let made: Vec<String> = ["p-0001", "p-0002", "p-0003", "p-0004"].map(String::from).to_vec();
    let f = overlay(base(), &list, &made, SCNR, "example");
    assert_eq!(f.rows.len(), 2);
    assert_eq!(vec3_of(&f.rows[0]["position"]), Some([7.0, 7.0, 7.0]), "the torch moved");
    assert_eq!(f.tag_of(0), Some(r"ligh:lights\torch"));
    assert_eq!(vec3_of(&f.rows[1]["position"]), Some([9.0, 9.0, 9.0]), "the copy of the lamp, moved");
    assert_eq!(f.tag_of(1), Some(r"ligh:lights\lamp"));

    // Another level's patch, or one turned off, is not laid over.
    let mut off = set("p-0005", "light_fixtures[0].position", json!([5.0, 5.0, 5.0]));
    off.on = false;
    let mut elsewhere = set("p-0006", "light_fixtures[1].position", json!([6.0, 6.0, 6.0]));
    elsewhere.maps = Maps::Names(vec!["other".into()]);
    let made = vec!["p-0005".to_owned(), "p-0006".to_owned()];
    assert_eq!(overlay(base(), &[off, elsewhere], &made, SCNR, "example"), base());
}

/// A new palette entry and a blank placement naming it.
#[test]
fn a_new_palette_entry_and_a_blank_row_read_as_a_placement_of_its_tag() {
    let list = vec![
        block("p-0001", "light_fixture_palette", Op::Add, None, None),
        set("p-0002", "light_fixture_palette[2].light", json!(r"ligh:lights\new")),
        block("p-0003", "light_fixtures", Op::Add, None, None),
        set("p-0004", "light_fixtures[2].palette_index", json!(2)),
    ];
    let made: Vec<String> = list.iter().map(|p| p.id.clone()).collect();
    let f = overlay(base(), &list, &made, SCNR, "example");
    assert_eq!(f.palette_of(r"ligh:lights\new"), Some(2));
    assert_eq!(f.tag_of(2), Some(r"ligh:lights\new"));
}

/// A placement's lightmap type is its own unless it takes its tag's.
#[test]
fn baked_or_dynamic_comes_from_the_placement_else_its_tag() {
    assert_eq!(Bake::of_tag("lightmaps_only"), Some(Bake::Baked));
    assert_eq!(Bake::of_placement("use_light_tag_setting", Some(Bake::Both)), Some(Bake::Both));
    assert_eq!(Bake::of_placement("dynamic_only", Some(Bake::Baked)), Some(Bake::Dynamic));
    for b in Bake::ALL {
        assert_eq!(Bake::of_placement(b.placement_word(), None), Some(b));
        assert_eq!(Bake::parse(b.name()), Some(b));
    }
    for k in LightKind::ALL {
        assert_eq!(LightKind::parse(k.name()), Some(k));
    }
}

/// The intensity's pair and the colour's lower end keep their shape.
#[test]
fn an_intensity_or_colour_keeps_its_lower_end_in_proportion() {
    assert_eq!(scale_pair(&json!([0.5, 1.0]), 2.0), json!([1.0, 2.0]));
    assert_eq!(scale_pair(&json!(null), 3.0), json!([3.0, 3.0]));
    let c = scale_colour(Some([0.5, 0.0, 0.25]), Some([1.0, 0.0, 0.5]), [0.8, 0.4, 1.0]);
    assert!((c[0] - 0.4).abs() < 1e-6 && (c[1] - 0.4).abs() < 1e-6 && (c[2] - 0.5).abs() < 1e-6, "{c:?}");
}

/// A pick's light nearest the one asked for gives its number.
#[test]
fn the_pick_names_the_lights_number_by_its_place() {
    let picked = vec![
        json!({"n": 4, "position": [10.0, 0.0, 0.0]}),
        json!({"n": 7, "position": [1.05, 2.0, 3.0]}),
        json!({"position": [1.0, 2.0, 3.0]}),
    ];
    assert_eq!(number_of(&picked, [1.0, 2.0, 3.0]), Some(7));
    assert_eq!(number_of(&picked, [50.0, 0.0, 0.0]), None);
}

/// Solo turns every other number off; a mute one; all on turns each back.
#[test]
fn solo_and_mute_switch_the_numbers_off_and_back() {
    let mut e = Editor::default();
    let before = e.off();
    e.muted.insert(3);
    e.switch_to(&before);
    assert_eq!(e.toggles, vec![(3, false)]);
    e.toggles.clear();
    let before = e.off();
    e.solo = Some(5);
    e.switch_to(&before);
    assert_eq!(e.toggles.len() as u32, SOLO_SPAN - 2, "all but 5, and 3 is already off");
    assert!(!e.toggles.contains(&(5, false)));
    e.toggles.clear();
    e.all_on();
    assert_eq!(e.toggles.len() as u32, SOLO_SPAN - 1);
    assert!(e.toggles.iter().all(|(_, on)| *on));
    assert!(e.off().is_empty());
}

/// In view: in front of the camera, within its picture and its reach.
#[test]
fn in_view_is_in_front_within_the_picture() {
    let mut camera = scenario_edit::geometry::Camera::default();
    camera.target = [0.0, 0.0, 0.0];
    let eye = camera.eye();
    let f = camera.forward();
    let ahead = [eye[0] + f[0] * 10.0, eye[1] + f[1] * 10.0, eye[2] + f[2] * 10.0];
    let behind = [eye[0] - f[0] * 10.0, eye[1] - f[1] * 10.0, eye[2] - f[2] * 10.0];
    let far = [eye[0] + f[0] * 1000.0, eye[1] + f[1] * 1000.0, eye[2] + f[2] * 1000.0];
    assert!(in_view(&camera, ahead));
    assert!(!in_view(&camera, behind));
    assert!(!in_view(&camera, far));
}

#[test]
fn a_tags_path_reads_as_its_last_part() {
    assert_eq!(short_name(r"ligh:objects\lights\lamp_blue"), "lamp_blue");
    assert_eq!(split_path("light_fixtures[3].position"), Some(("light_fixtures", 3, "position")));
    assert_eq!(split_path("light_fixtures"), None);
}
