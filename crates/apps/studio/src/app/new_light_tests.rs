use std::collections::BTreeMap;

use scenario_edit::{fixture, geometry};

use super::super::Action;
use super::super::level_file::tests::{Temp, said};
use super::*;

/// The invented level's one light tag, which no palette lists.
const LAMP: &str = r"ligh:objects\test\kit";

fn open(name: &str) -> (Temp, App) {
    let t = Temp::with(name, &fixture::fixture_with_spare(*b"ligh"));
    let app = t.open();
    (t, app)
}

fn a_new(spec: Spec, toward: Option<[f32; 3]>) -> New {
    New {
        at: [1.0, 2.0, 3.0],
        toward,
        spec,
        tag: None,
        own_shape: false,
        bake: None,
        name: None,
        gel: None,
        beam_colour: None,
        beam_like: None,
    }
}

fn counts(app: &App) -> (usize, usize) {
    let block = app.session.scenario().unwrap().block(LIGHTS);
    (block.len(), block.palette.len())
}

fn check(source: &str, text: &str) {
    let item = ::content::package::Item {
        kind: Kind::Tag,
        source: Some(source.into()),
        inputs: Vec::new(),
        tag: Some(r"lights\example\light_1".into()),
        maps: Maps::default(),
        replaces: None,
        was: None,
        like: None,
        preset: None,
    };
    let builder = ::workspace::builder(Kind::Tag).unwrap();
    let job = ::workspace::Job { item: &item, source: text.as_bytes(), files: &BTreeMap::new() };
    if let Err(e) = (builder.check)(&job) {
        panic!("{source}: {}\n{text}", e.why);
    }
}

/// Every preset is a light the game can have, in a source its tag's
/// definition takes, and is named once.
#[test]
fn every_preset_is_a_light_the_package_builds() {
    let mut names = std::collections::BTreeSet::new();
    for p in PRESETS {
        assert!(names.insert(p.name), "{} is there twice", p.name);
        assert_eq!(p.spec.refusal(), None, "{}", p.name);
        let doc = light_source(&p.spec, Some(SOFT_GELS[0]), Some(BEAM_LIKE)).unwrap();
        check("tags/light_1.ligh.yaml", &yaml_text(&doc).unwrap());
        if let Some(b) = &p.spec.beam {
            check("tags/light_1.MGS2.yaml", &beam_source(b, p.spec.colour, BEAM_LIKE).unwrap());
        }
    }
    assert!(PRESETS.iter().any(|p| p.spec.beam.is_some()) && PRESETS.iter().any(|p| p.spec.flicker.is_some()));
}

/// A flicker goes between its two ends of the brightness, at its rate.
#[test]
fn a_flicker_is_the_games_wave_over_the_brightness() {
    let f = Flicker { style: style("pulse").unwrap(), hertz: 2.0, low: 0.25, high: 0.75 };
    let read = Function::parse(&flicker_function(&f).unwrap().to_bytes()).unwrap();
    assert_eq!((read.kind, read.sub_types, read.range), (FunctionType::Periodic, [2, 2], [0.25, 0.75]));
    assert!(!read.is_ranged() && !read.is_raw_output());
    assert_eq!(read.set_values(0), Some(Set::Periodic { frequency: 2.0, phase: 0.0, minimum: 0.0, maximum: 1.0 }));
}

/// The rotation written points the placement's forward at the target.
#[test]
fn a_light_faces_the_point_it_is_aimed_at() {
    let from = [1.0, 2.0, 3.0];
    for to in [[5.0, 2.0, 3.0], [1.0, -4.0, 3.0], [1.0, 2.0, 0.0], [1.0, 2.0, 9.0], [-3.0, 7.0, 1.5]] {
        let shines = geometry::rotation(facing(from, to).unwrap())[2];
        let want = geometry::normalize(std::array::from_fn(|i| to[i] - from[i]));
        for i in 0..3 {
            assert!((shines[i] - want[i]).abs() < 1e-5, "{to:?}: {shines:?} is not {want:?}");
        }
    }
    assert_eq!(facing(from, from), None);
}

/// A new light is one undo step of the level, its tag a file of the level's
/// package. The tool lists it, an edit of its look changes the file, and it
/// is there when the saved level opens again.
#[test]
fn a_new_light_is_in_the_level_and_its_tag_in_the_package() {
    let (t, mut app) = open("new-light");
    let lamp = preset("street_lamp").unwrap().spec;
    let made = make(&mut app, &a_new(lamp, Some([1.0, 2.0, 0.0]))).unwrap();
    let tag = r"ligh:halo2\user\mine-00000001\lights\example\spot_1";
    assert_eq!((made["id"].as_str(), made["tag"].as_str(), made["package"].as_str()), (Some("placed:0"), Some(tag), Some("mine")));
    assert_eq!(made["files"], json!(["tags/lights/example/spot_1.ligh.yaml"]));
    assert_eq!(counts(&app), (1, 1));

    let row = lighting::find(&mut app, "placed:0").unwrap();
    assert!(row.to_come && row.own_shape && row.read_only.is_none(), "{row:?}");
    assert_eq!((row.radius, row.falloff, row.shape.as_deref()), (Some(6.0), Some(4.5), Some("frustum")));
    assert_eq!((row.colour, row.bake), (Some(lamp.colour), Some(Bake::Dynamic)));
    assert!(row.cone.is_some_and(|c| (c - 60.0).abs() < 1e-3));
    assert!(lighting::rows(&mut app).iter().any(|r| r.id == r"tag:halo2\user\mine-00000001\lights\example\spot_1" && r.placed == 1));

    let file = t.package("mine").join("tags/lights/example/spot_1.ligh.yaml");
    let edit = lighting::Edit { colour: Some([1.0, 0.5, 0.25]), ..Default::default() };
    lighting::edit(&mut app, "placed:0", &edit, true).unwrap();
    assert_eq!(lighting::find(&mut app, "placed:0").unwrap().colour, Some([1.0, 0.5, 0.25]));
    let text = || std::fs::read_to_string(&file).unwrap();
    assert!(!text().contains("0.25"), "a drag writes when it ends");
    lighting::seal(&mut app);
    assert!(text().contains("0.25"), "{}", text());
    assert_eq!(counts(&app), (1, 1));

    // A second one takes the next name.
    let ball = Spec { reach: 3.0, ..Spec::plain(SPHERE) };
    assert_eq!(make(&mut app, &a_new(ball, None)).unwrap()["tag"], r"ligh:halo2\user\mine-00000001\lights\example\light_1");
    assert_eq!(lighting::find(&mut app, "placed:1").unwrap().radius, Some(3.0));
    assert!(app.session.undo());
    assert_eq!(counts(&app), (1, 1), "the row and its palette entry are one step");
    assert_eq!(make(&mut app, &a_new(ball, None)).unwrap()["tag"], r"ligh:halo2\user\mine-00000001\lights\example\light_2", "the first's tag is still in the package");
    assert!(app.session.undo());

    app.dispatch(Action::Save);
    assert!(said(&app).contains("placements in mine"), "{}", said(&app));
    let mut again = t.open();
    assert_eq!(counts(&again), (1, 1));
    let row = lighting::find(&mut again, "placed:0").unwrap();
    assert!(row.to_come, "{row:?}");
    assert_eq!((row.tag.as_deref(), row.colour), (Some(tag), Some([1.0, 0.5, 0.25])));
    assert!(!again.is_dirty());
}

/// A level that is a map package of its own holds its new light's tag: Save
/// builds it in, with the look it has by then. The map is laid out as retail's,
/// since only such a map is rebuilt.
#[test]
fn a_new_light_of_a_level_with_its_own_map_is_saved_in_that_map() {
    let t = Temp::with("new-light-own", &fixture::fixture_retail_with_spare(*b"ligh"));
    let mut app = t.open();
    let form = app.session.form_defaults();
    app.save_map_package(&form);
    let dir = app.session.package_dir().unwrap().to_owned();
    let made = make(&mut app, &a_new(preset("street_lamp").unwrap().spec, Some([1.0, 2.0, 0.0]))).unwrap();
    let tag = r"ligh:lights\example\spot_1";
    assert_eq!((made["tag"].as_str(), made["files"].clone(), made["package"].is_null()), (Some(tag), json!([]), true));
    let taken = New { name: Some("spot_1".into()), ..a_new(Spec::plain(SPHERE), None) };
    assert!(make(&mut app, &taken).unwrap_err().contains("already"));

    let save = |app: &mut App| {
        app.dispatch(Action::Save);
        app.wait_saves();
        assert!(!app.session.is_dirty(), "{}", said(app));
        let (source, _) = scenario_edit::package::open_package(&app.session.maps_dir(), &dir, app.session.source().unwrap()).unwrap();
        let mut map = source.open().unwrap();
        let level = scenario_edit::Scenario::read(&mut map).unwrap();
        let mut doc = crate::app::tag_doc::TagDoc::new(::tags::registry::Registry::builtin());
        doc.load(&mut map).unwrap();
        let lights = level.block(LIGHTS);
        assert_eq!((lights.len(), lights.palette.len()), (1, 1));
        let id = lights.palette[0].id;
        assert_eq!(doc.tag(id).map(|t| (t.group, t.name.as_str())), Some((LIGH, r"lights\example\spot_1")));
        field(&doc, id, "diffuse_colour_upper")
    };
    save(&mut app);
    let edit = lighting::Edit { colour: Some([1.0, 0.5, 0.25]), ..Default::default() };
    lighting::edit(&mut app, "placed:0", &edit, false).unwrap();
    assert!(app.session.is_dirty(), "the map has the light as it was");
    assert_eq!(save(&mut app), json!([1.0, 0.5, 0.25]));
}

/// Taking the flicker off takes its block and its function out of the source.
#[test]
fn a_flicker_is_taken_off_a_light_whose_tag_is_to_come() {
    let (t, mut app) = open("new-light-flicker");
    make(&mut app, &a_new(preset("sparking_cable").unwrap().spec, None)).unwrap();
    assert_eq!(lighting::find(&mut app, "placed:0").unwrap().flicker, Some(true));
    let off = lighting::Edit { flicker: Some(false), ..Default::default() };
    lighting::edit(&mut app, "placed:0", &off, false).unwrap();
    assert_eq!(lighting::find(&mut app, "placed:0").unwrap().flicker, Some(false));
    let text = std::fs::read_to_string(t.package("mine").join("tags/lights/example/light_1.ligh.yaml")).unwrap();
    assert!(!text.contains("brightness_animation"), "{text}");
    check("tags/light_1.ligh.yaml", &text);
}

/// With a tag of the map only the row is new, and it takes the tag's shape
/// unless it is given one.
#[test]
fn a_light_of_a_tag_the_map_has_is_a_row_alone() {
    let (_t, mut app) = open("new-light-tag");
    let of = |own_shape, bake| New { tag: Some(LAMP.into()), own_shape, bake, ..a_new(Spec { reach: 2.0, ..Spec::plain(SPHERE) }, None) };
    let made = make(&mut app, &of(false, None)).unwrap();
    assert_eq!((made["files"].clone(), made["package"].is_null()), (json!([]), true));
    make(&mut app, &of(true, Some(Bake::Both))).unwrap();
    let rows = lighting::placed(&app);
    assert_eq!((rows[0].own_shape, rows[0].lightmap), (false, 0));
    assert_eq!((rows[1].own_shape, rows[1].cutoff, rows[1].lightmap), (true, 2.0, 2));
    assert_eq!(counts(&app), (2, 1));
}

/// A light that is refused says why and leaves the level and the package as
/// they were.
#[test]
fn a_refused_light_leaves_nothing_behind() {
    let (t, mut app) = open("new-light-refused");
    let (ball, cone) = (Spec::plain(SPHERE), Spec::plain(FRUSTUM));
    let up = Some([1.0, 2.0, 9.0]);
    let beam = Some(Beam { length: 1.0, start: 0.1, end: 0.5, strength: 0.1, seen: [40.0, 50.0] });
    for (new, why) in [
        (a_new(ball, up), "leave out toward"),
        (a_new(cone, None), "give toward"),
        (a_new(cone, Some([1.0, 2.0, 3.0])), "own place"),
        (a_new(Spec { falloff: 9.0, ..cone }, up), "falloff"),
        (a_new(Spec { reach: 0.0, ..ball }, None), "reach"),
        (New { gel: Some(Some(r"bitm:no\such".into())), ..a_new(cone, up) }, "is not in this map"),
        (a_new(Spec { beam, ..cone }, up), "MGS2"),
        (New { name: Some("a:b".into()), ..a_new(ball, None) }, "cannot"),
        (New { tag: Some(r"ligh:no\such".into()), ..a_new(ball, None) }, "not a light tag"),
    ] {
        let said = make(&mut app, &new).unwrap_err();
        assert!(said.contains(why), "{said:?} does not say {why:?}");
        assert_eq!(counts(&app), (0, 0));
        assert!(!t.package("mine").join("tags").join("lights").join("example").exists(), "{why}");
    }
    assert!(app.lighting_tool.coming.is_empty() && !app.is_dirty());
}

/// A play copy has the light's tag built in, as the tool holds it, and is
/// made again when it changes. One that cannot be built is left out and said.
#[test]
fn a_play_copy_is_given_the_new_lights_the_level_places() {
    let (_t, mut app) = open("new-light-play");
    app.sync_play_tags();
    let scenario = |app: &App| app.session.scenario().unwrap().clone();
    assert!(scenario(&app).play_tags().is_none());
    make(&mut app, &a_new(preset("street_lamp").unwrap().spec, Some([1.0, 2.0, 0.0]))).unwrap();
    assert_eq!(scenario(&app).left_out_of_play().len(), 1, "until the copy asks");
    app.sync_play_tags();
    let first = scenario(&app).play_tags().cloned().unwrap();
    assert_eq!(first.tags, [(LIGH, r"halo2\user\mine-00000001\lights\example\spot_1".to_owned())]);
    let play = scenario(&app).playable().unwrap().unwrap();
    assert_eq!((play.block(LIGHTS).len(), play.left_out_of_play().len()), (1, 0));
    assert_eq!(play.block(LIGHTS).palette[0].id, ::map::build::new_tag_id(4).unwrap());
    app.play_copy_made();
    assert!(!app.play_lights_changed());

    // An edit of its look, a drag that has not ended included.
    let edit = lighting::Edit { colour: Some([1.0, 0.5, 0.25]), ..Default::default() };
    lighting::edit(&mut app, "placed:0", &edit, true).unwrap();
    assert!(app.play_lights_changed());
    app.sync_play_tags();
    let second = scenario(&app).play_tags().cloned().unwrap();
    assert!(second != first && second.tags == first.tags);
    app.sync_play_tags();
    assert_eq!(scenario(&app).play_tags(), Some(&second));

    // One that names a tag nobody has.
    let id = coming_id(&app, r"ligh:halo2\user\mine-00000001\lights\example\spot_1").unwrap();
    app.lighting_tool.coming.get_mut(&id).unwrap().set("gel", &json!(r"bitm:no\such")).unwrap();
    app.sync_play_tags();
    assert!(scenario(&app).play_tags().is_none());
    assert_eq!(scenario(&app).left_out_of_play().len(), 1);
    app.play_copy_made();
    assert!(said(&app).contains(r"no\such"), "{}", said(&app));

    // Without its row there is nothing to build.
    app.session.undo();
    app.sync_play_tags();
    assert!(scenario(&app).playable().unwrap().is_none());
}

#[test]
fn a_cone_takes_the_first_soft_gel_its_map_holds() {
    assert_eq!(soft_gel(|_| true).as_deref(), Some(SOFT_GELS[0]));
    assert_eq!(soft_gel(|key| key.contains("masterchief")).as_deref(), Some(SOFT_GELS[2]));
    assert_eq!(soft_gel(|_| false), None);
}
