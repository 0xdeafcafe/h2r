use scenario_edit::fixture;

use super::super::level_file::tests::{Temp, said};
use super::*;

/// The invented level's one light tag, which no palette lists.
const LAMP: &str = r"ligh:objects\test\kit";

fn level_with_a_light_tag(name: &str) -> (Temp, App) {
    let t = Temp::with(name, &fixture::fixture_with_spare(*b"ligh"));
    let app = t.open();
    (t, app)
}

fn at(app: &App) -> Vec<[f32; 3]> {
    placed(app).iter().map(|p| p.position).collect()
}

fn palette(app: &App) -> usize {
    app.session.scenario().unwrap().block(LIGHTS).palette.len()
}

/// A light added is a row of the open level, with the palette entry it
/// needs, in one undo step. Save keeps it in the package's level and
/// writes no patch.
#[test]
fn an_added_light_is_a_row_of_the_level_and_saved_with_it() {
    let (t, mut app) = level_with_a_light_tag("light-add");
    assert_eq!((at(&app).len(), palette(&app)), (0, 0));
    assert_eq!(add(&mut app, LAMP, [1.0, 2.0, 3.0]).unwrap(), "placed:0");
    assert_eq!(add(&mut app, LAMP, [4.0, 5.0, 6.0]).unwrap(), "placed:1");
    assert_eq!(at(&app), [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]]);
    assert_eq!(palette(&app), 1, "the second takes the first's entry");
    assert_eq!(rows(&mut app)[0].tag.as_deref(), Some(LAMP));

    assert!(app.session.undo() && app.session.undo());
    assert_eq!((at(&app).len(), palette(&app)), (0, 0), "one step a light, its palette entry in it");
    assert!(app.session.redo());

    app.dispatch(Action::Save);
    assert!(said(&app).contains("placements in mine"), "{}", said(&app));
    assert!(app.patches_read("mine").unwrap().is_empty());
    let again = t.open();
    assert_eq!(at(&again), [[1.0, 2.0, 3.0]]);
    assert!(!again.is_dirty());
}

/// A move, a bake choice, a copy and a delete are each one undo step of the
/// level. A gizmo's drag moves only what the list shows until it ends.
#[test]
fn a_move_a_bake_a_copy_and_a_delete_are_undo_steps_of_the_level() {
    let (_t, mut app) = level_with_a_light_tag("light-edit");
    add(&mut app, LAMP, [1.0, 2.0, 3.0]).unwrap();
    let to = Edit { position: Some([7.0, 8.0, 9.0]), ..Edit::default() };
    assert!(edit(&mut app, "placed:0", &to, true).unwrap().is_empty());
    assert_eq!(at(&app), [[1.0, 2.0, 3.0]]);
    assert_eq!(rows(&mut app)[0].position, Some([7.0, 8.0, 9.0]));
    let wrote = edit(&mut app, "placed:0", &to, false).unwrap();
    assert_eq!(wrote, [json!({"to": "level", "path": "light_fixtures[0].position", "value": [7.0, 8.0, 9.0]})]);
    assert_eq!(at(&app), [[7.0, 8.0, 9.0]]);

    let bake = Edit { bake: Some(Bake::Baked), ..Edit::default() };
    edit(&mut app, "placed:0", &bake, false).unwrap();
    assert_eq!(placed(&app)[0].lightmap, 3);
    assert_eq!(rows(&mut app)[0].bake, Some(Bake::Baked));

    assert_eq!(duplicate(&mut app, 0).unwrap(), "placed:1");
    assert_eq!(at(&app), [[7.0, 8.0, 9.0], [7.5, 8.0, 9.0]]);
    assert_eq!(placed(&app)[1].lightmap, 3, "a copy is like its light");
    delete(&mut app, 0).unwrap();
    assert_eq!(at(&app), [[7.5, 8.0, 9.0]]);
    assert!(delete(&mut app, 1).is_err());

    for want in [vec![[7.0, 8.0, 9.0], [7.5, 8.0, 9.0]], vec![[7.0, 8.0, 9.0]], vec![[7.0, 8.0, 9.0]], vec![[1.0, 2.0, 3.0]], vec![]] {
        assert!(app.session.undo());
        assert_eq!(at(&app), want);
    }
    assert!(app.patches_read("mine").unwrap_or_default().is_empty());
}

/// A colour, a strength and a reach set at once are fields of the light's
/// tag: one Undo takes all of them back, and one Redo makes them again.
#[test]
fn an_edit_of_several_fields_is_one_undo_step() {
    // A light tag as long as the game's: the invented one has no fields.
    let mut map = fixture::fixture_with_spare(*b"ligh");
    fixture::put(&mut map, fixture::INDEX + 32 + 4 * 12 + 3 * 16 + 12, 0xe4);
    let t = Temp::with("light-one-step", &map);
    let mut app = t.open();
    add(&mut app, LAMP, [1.0, 2.0, 3.0]).unwrap();
    let look = |app: &mut App| {
        let row = rows(app).remove(0);
        (row.colour, row.intensity, row.radius)
    };
    let was = look(&mut app);
    let all = Edit { colour: Some([1.0, 0.25, 0.5]), intensity: Some(2.5), radius: Some(12.0), ..Edit::default() };
    assert!(edit(&mut app, "placed:0", &all, false).unwrap().len() > 2);
    let red = look(&mut app);
    assert_ne!(red, was);
    app.dispatch(Action::UndoIn(crate::app::ToolKind::Tags));
    assert_eq!(look(&mut app), was);
    app.dispatch(Action::RedoIn(crate::app::ToolKind::Tags));
    assert_eq!(look(&mut app), red);
}

/// A placement's lightmap type is its own unless it takes its tag's.
#[test]
fn baked_or_dynamic_comes_from_the_placement_else_its_tag() {
    assert_eq!(Bake::of_tag("lightmaps_only"), Some(Bake::Baked));
    assert_eq!(Bake::of_placement(0, Some(Bake::Both)), Some(Bake::Both));
    assert_eq!(Bake::of_placement(1, Some(Bake::Baked)), Some(Bake::Dynamic));
    for b in Bake::ALL {
        assert_eq!(Bake::of_placement(b.placement_value(), None), Some(b));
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

/// One that is not turned shines straight up. A roll of half a turn, as most
/// of the disc's have it, shines down, and a target counts only ahead of it.
#[test]
fn a_placed_cone_shines_along_the_up_axis_of_its_turn() {
    let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-5);
    let over = [0.0, 0.0, std::f32::consts::PI];
    assert!(near(aim([0.0; 3], [0.0; 3], None), [0.0, 0.0, 1.0]));
    assert!(near(aim([0.0; 3], over, None), [0.0, 0.0, -1.0]));
    assert!(near(aim([1.0, 0.0, 5.0], over, Some([4.0, 0.0, 1.0])), [0.6, 0.0, -0.8]));
    assert!(near(aim([1.0, 0.0, 5.0], over, Some([4.0, 0.0, 9.0])), [0.0, 0.0, -1.0]));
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
}
