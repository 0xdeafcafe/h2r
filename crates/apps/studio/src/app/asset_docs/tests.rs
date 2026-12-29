//! An asset made, changed, saved and opened again; its model brought in and
//! reshaped; and a picture of the game that stays here.

use super::*;
use crate::app::graph::tests::Temp;

/// A box body and four boxes for wheels, each an object of its own.
fn truck() -> String {
    let mut text = String::new();
    let mut first = 1;
    let mut block = |name: &str, at: [f32; 3], half: [f32; 3]| {
        text.push_str(&format!("o {name}\nusemtl {name}\n"));
        for n in 0..8 {
            let side = |axis: usize| if n >> axis & 1 == 1 { at[axis] + half[axis] } else { at[axis] - half[axis] };
            text.push_str(&format!("v {} {} {}\n", side(0), side(1), side(2)));
        }
        for face in [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]] {
            text.push_str(&format!("f {} {} {} {}\n", first + face[0], first + face[1], first + face[2], first + face[3]));
        }
        first += 8;
    };
    block("body", [0.0, 1.0, 0.0], [2.0, 0.6, 0.9]);
    for (name, x, z) in [("wheel_fl", 1.3, -0.9), ("wheel_fr", 1.3, 0.9), ("wheel_bl", -1.3, -0.9), ("wheel_br", -1.3, 0.9)] {
        block(name, [x, 0.4, z], [0.4, 0.4, 0.15]);
    }
    text
}

fn app(t: &Temp) -> App {
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    package_doc::new(&app.data_root(), "mine", "Mine").unwrap();
    std::fs::write(t.path("truck.obj"), truck()).unwrap();
    app
}

fn picture(t: &Temp, name: &str) -> PathBuf {
    // Four dark blocks on white paper: a sheet of four views.
    let (w, h) = (80, 80);
    let dark = |n: u32| (n % 40) > 8 && (n % 40) < 32;
    let rgba: Vec<u8> = (0..w * h).flat_map(|i| if dark(i % w) && dark(i / w) { [40, 60, 40, 255] } else { [255; 4] }).collect();
    let path = t.path(name);
    std::fs::write(&path, bitmap_edit::encode_png(w, h, &rgba).unwrap()).unwrap();
    path
}

#[test]
fn an_asset_is_a_file_of_its_package_and_opens_again_as_it_was() {
    let t = Temp::new("asset-made");
    let mut app = app(&t);
    let id = app.asset_make("mine", "farm_truck", Kind::Vehicle, Start::Scratch).unwrap();
    assert!(t.path("data/packages/mine/assets/farm_truck/asset.yaml").is_file());
    assert!(app.asset_make("mine", "farm_truck", Kind::Vehicle, Start::Scratch).unwrap_err().contains("already"));
    assert!(app.asset_make("mine", "farm truck", Kind::Vehicle, Start::Scratch).is_err());

    app.asset_change(id, "Words", |a| a.concept.words = "a farm truck".into()).unwrap();
    assert!(app.asset_docs.get(id).unwrap().history.dirty());
    assert!(app.asset_undo_redo(id, true).unwrap());
    assert_eq!(app.asset_docs.get(id).unwrap().asset().concept.words, "");
    assert!(app.asset_undo_redo(id, false).unwrap());
    app.asset_save(id).unwrap();
    assert!(!app.asset_docs.get(id).unwrap().history.dirty());

    app.asset_close(id);
    let again = app.asset_open("mine", "farm_truck").unwrap();
    assert_eq!(app.asset_docs.get(again).unwrap().asset().concept.words, "a farm truck");
    assert_eq!(app.assets_there().len(), 1);
}

#[test]
fn what_it_starts_from_lends_what_it_has_none_of() {
    let t = Temp::new("asset-lent");
    let mut app = app(&t);
    let from = "vehi:objects\\vehicles\\warthog\\warthog";
    let id = app.asset_make("mine", "truck", Kind::Vehicle, Start::From(from.into())).unwrap();
    let asset = app.asset_docs.get(id).unwrap().asset();
    assert_eq!(asset.borrowed.get("engine_sound").map(String::as_str), Some(from));
    // A gun does not start from a car.
    assert!(app.asset_make("mine", "gun", Kind::Weapon, Start::From(from.into())).is_err());
}

#[test]
fn a_model_comes_in_turns_and_is_undone_in_one_step_each() {
    let t = Temp::new("asset-model");
    let mut app = app(&t);
    let id = app.asset_make("mine", "truck", Kind::Vehicle, Start::Scratch).unwrap();
    app.asset_model_file(id, &t.path("truck.obj")).unwrap();
    let open = app.asset_docs.get(id).unwrap();
    assert!(open.model_fault().is_none());
    assert_eq!(open.loaded().unwrap().triangles(), 60);
    assert!(open.asset().model.parts.iter().any(|p| p.name.contains("wheel")));

    app.asset_guess(id, false).unwrap();
    let marks = app.asset_docs.get(id).unwrap().asset().physics.marks.clone();
    assert!(!marks.is_empty());
    let steps = app.asset_docs.get(id).unwrap().history.steps();
    app.asset_model_turned(id).unwrap();
    assert_eq!(app.asset_docs.get(id).unwrap().history.steps(), steps + 1);
    assert_ne!(app.asset_docs.get(id).unwrap().asset().physics.marks, marks);
    app.asset_undo_redo(id, true).unwrap();
    assert_eq!(app.asset_docs.get(id).unwrap().asset().physics.marks, marks);
}

#[test]
fn a_cut_is_made_whole_or_not_at_all() {
    let t = Temp::new("asset-cut");
    let mut app = app(&t);
    let id = app.asset_make("mine", "truck", Kind::Vehicle, Start::Scratch).unwrap();
    app.asset_model_file(id, &t.path("truck.obj")).unwrap();
    let was = app.asset_docs.get(id).unwrap().asset().clone();
    let steps = app.asset_docs.get(id).unwrap().history.steps();
    // A box has the fewest triangles there are already.
    let why = app.asset_cut(id, 10).unwrap_err();
    assert!(why.contains("left as it is") && why.contains("60 triangles"), "{why}");
    let open = app.asset_docs.get(id).unwrap();
    assert_eq!((open.asset(), open.history.steps()), (&was, steps));

    // A roof of two flat halves, 12 squares by 12.
    let mut roof = String::from("o roof\n");
    for n in 0..13 * 13 {
        let (x, z) = (n % 13, n / 13);
        roof.push_str(&format!("v {x} {} {z}\n", x.min(12 - x)));
    }
    for n in 0..12 * 12 {
        let a = n / 12 * 13 + n % 12 + 1;
        roof.push_str(&format!("f {a} {} {} {}\n", a + 13, a + 14, a + 1));
    }
    std::fs::write(t.path("roof.obj"), roof).unwrap();
    app.asset_model_file(id, &t.path("roof.obj")).unwrap();
    let steps = app.asset_docs.get(id).unwrap().history.steps();
    app.asset_cut(id, 100).unwrap();
    app.asset_model_turn(id);
    let open = app.asset_docs.get(id).unwrap();
    assert!((1..=100).contains(&open.loaded().unwrap().triangles()));
    assert_eq!(open.history.steps(), steps + 1);
}

#[test]
fn a_model_wears_the_pictures_its_materials_have() {
    let t = Temp::new("asset-worn");
    let mut app = app(&t);
    let id = app.asset_make("mine", "truck", Kind::Vehicle, Start::Scratch).unwrap();
    app.asset_model_file(id, &t.path("truck.obj")).unwrap();
    app.asset_colour(id, "body", &picture(&t, "paint.png")).unwrap();
    app.asset_model_turn(id);
    let open = app.asset_docs.get(id).unwrap();
    let paint = Arc::new(Picture { width: 1, height: 1, rgba: vec![9; 4] });
    let has = |materials: &[::structure_import::Material]| -> Vec<String> {
        materials.iter().filter(|m| m.picture.as_ref().is_some_and(|p| p.rgba == [9; 4])).map(|m| m.name.clone()).collect()
    };
    let mut asset = open.asset().clone();
    assert_eq!(has(&open.loaded().unwrap().materials(&asset.materials, |_| Some(paint.clone()))), ["body"]);
    assert!(has(&open.loaded().unwrap().materials(&asset.materials, |_| None)).is_empty(), "it is not read yet");
    asset.materials.get_mut("body").unwrap().shader = Some("shad:a".into());
    assert!(has(&open.loaded().unwrap().materials(&asset.materials, |_| Some(paint.clone()))).is_empty(), "a shader of the game colours it");
}

#[test]
fn a_sheet_finds_its_views_and_takes_its_scale_from_one_line() {
    let t = Temp::new("asset-sheet");
    let mut app = app(&t);
    let id = app.asset_make("mine", "truck", Kind::Vehicle, Start::Scratch).unwrap();
    app.asset_own_sheet(id, &picture(&t, "sheet.png")).unwrap();
    let sheet = app.asset_docs.get(id).unwrap().asset().concept.sheet.clone().unwrap();
    assert!(sheet.missing().is_empty());
    // The left view is 23 pixels long, and all of it is 4.6 m.
    let long = app.asset_scale(id, [9.0, 20.0], [32.0, 20.0], 4.6).unwrap();
    assert!((long - 4.6).abs() < 0.05, "{long}");
    assert!(app.asset_scale(id, [9.0, 20.0], [9.0, 20.0], 4.6).is_err());
}

#[test]
fn a_picture_of_the_game_goes_nowhere_without_a_press() {
    let t = Temp::new("asset-private");
    let mut app = app(&t);
    app.imagegen.set_source(Arc::new(crate::imagegen::fake::FakeSource::new()));
    app.imagegen.set_root(t.path("imagegen"));
    let id = app.asset_make("mine", "truck", Kind::Vehicle, Start::Scratch).unwrap();
    app.asset_change(id, "Words", |a| a.concept.words = "a farm truck".into()).unwrap();
    let path = picture(&t, "game.png");
    let marked = crate::app::asset_maker::picture_references::marked_picture(&std::fs::read(&path).unwrap()).unwrap();
    std::fs::write(&path, marked).unwrap();
    app.asset_like_file(id, &path).unwrap();
    app.asset_pictures(id, 4, None, false).unwrap_err();
    assert!(app.asset_docs.get(id).unwrap().asked.is_empty());
}

#[test]
fn what_stops_it_is_said_before_it_is_tried() {
    let t = Temp::new("asset-try");
    let mut app = app(&t);
    let id = app.asset_make("mine", "truck", Kind::Vehicle, Start::Scratch).unwrap();
    let why = app.asset_try_off(id).unwrap();
    assert_eq!(app.asset_try(id).unwrap_err(), why);
}

#[test]
fn a_saved_asset_is_listed_with_what_its_tags_are_built_from() {
    let t = Temp::new("asset-listed");
    let mut app = app(&t);
    let id = app.asset_make("mine", "truck", Kind::Vehicle, Start::Scratch).unwrap();
    app.asset_own_picture(id, &picture(&t, "own.png")).unwrap();
    app.asset_model_file(id, &t.path("truck.obj")).unwrap();
    app.asset_save(id).unwrap();
    let asset = app.asset_docs.get(id).unwrap().asset().clone();
    let (loaded, _) = package_doc::loaded_local(&app.data_root(), "mine").unwrap();
    let text = loaded.files.get(&asset.file()).expect("the document is listed");
    assert_eq!(serde_yaml_ng::from_slice::<Asset>(text).unwrap(), asset);
    assert!(loaded.files.contains_key(asset.model.file.as_ref().unwrap()));
    // The concept is the maker's own: it stays in the folder alone.
    assert!(!loaded.files.contains_key(&asset.picture().unwrap().picture));
}
