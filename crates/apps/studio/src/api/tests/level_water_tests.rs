//! `level_water.*` over the invented map (docs/apps/studio/water-and-sky.md,
//! "In the editor"): the document is changed a step of Undo at a time, laid on
//! the ground, kept in the package, and given to the game as an item of it.
//! What water does on a ground is `water_edit`'s own test.

use super::*;
use crate::app::environment::level_docs;
use timeline::host_clock::Instant;

fn pool(z: f64) -> Value {
    json!({"op": "put", "body": {"id": "pool", "look": "sea", "shape": {"rectangle": {"at": [0, 0], "size": [12, 8], "z": z}}}})
}

/// Runs the frames in which the water is drawn and given to the game.
fn settle(app: &mut App) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    let later = Instant::now() + std::time::Duration::from_secs(5);
    loop {
        level_docs::tick(app, later);
        if !app.pairing.environment.own.drawing() {
            return;
        }
        assert!(std::time::Instant::now() < deadline, "the water was never drawn");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn given(t: &Temp) -> level_packs::water_authored::Doc {
    let file = t.path("data/packages/scratch/water/example-document.water.yaml");
    let text = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    level_packs::water_authored::Doc::parse(&text).unwrap()
}

#[test]
fn every_level_water_method_has_a_short_one_line_help() {
    let brief = call(&mut Api::new(), &mut App::new(), m::METHODS, json!({"prefix": "level_water.", "brief": true}));
    let brief = brief.as_array().unwrap();
    assert_eq!(brief.len(), 5, "{brief:?}");
    for d in brief {
        let help = d["help"].as_str().unwrap();
        assert!(!help.is_empty() && !help.ends_with('\u{2026}') && help.chars().count() <= 100, "{d}");
    }
}

#[test]
fn a_look_its_strength_and_a_second_one_are_one_step_and_read_back() {
    const LOOK: &str = "level_water.look";
    let t = Temp::new("level-water-look");
    let (mut api, mut app) = (Api::new(), app(&t));
    call(&mut api, &mut app, m::LEVEL_WATER_DO, json!({"ops": [pool(1.5)]}));
    let set = json!({"id": "pool", "look": "river", "strong": 0.5, "mix": "ice melt", "share": 0.25});
    let set = call(&mut api, &mut app, LOOK, set);
    assert_eq!((&set["look"]["name"], &set["strong"], &set["changed"]), (&json!("river"), &json!(0.5), &json!([])));
    assert_eq!(set["mix"], json!({"look": "ice melt", "share": 0.25}));
    assert_eq!(call(&mut api, &mut app, LOOK, json!({"id": "pool"})), set, "it reads the same");
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({}));
    let back = call(&mut api, &mut app, LOOK, json!({"id": "pool"}));
    assert_eq!((&back["look"]["name"], &back["strong"], &back["mix"]), (&json!("sea"), &json!(1.0), &Value::Null), "one step");

    let locked = call(&mut api, &mut app, LOOK, json!({"id": "pool", "locked": ["colour"], "words": "rough"}));
    assert_eq!(locked["locked"], json!(["colour"]));
    for bad in [
        json!({"id": "nobody"}),
        json!({"id": "pool", "look": "soup"}),
        json!({"id": "pool", "mix": "soup"}),
        json!({"id": "pool", "strong": 2}),
        json!({"id": "pool", "locked": ["smell"]}),
        json!({"id": "pool", "look": "sea", "words": "rough"}),
    ] {
        assert_eq!(code_of(api.call(&mut app, LOOK, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
    let next = json!({"look": "sea", "strong": 0.5});
    assert_eq!(code_of(api.call(&mut app, LOOK, next)), code::REFUSED, "the next water has no strength yet");
}

#[test]
fn selects_a_named_body_and_can_clear_it() {
    let t = Temp::new("level-water-select");
    let (mut api, mut app) = (Api::new(), app(&t));
    call(&mut api, &mut app, m::LEVEL_WATER_DO, json!({"ops": [pool(1.5)]}));

    let selected = call(&mut api, &mut app, "level_water.select", json!({"id": "pool"}));
    assert_eq!(selected["selected"], json!("pool"));
    assert_eq!(app.pool().map(|body| body.id.as_str()), Some("pool"));

    let invalid = api.call(&mut app, "level_water.select", json!({"id": "missing"}));
    assert_eq!(code_of(invalid), code::INVALID_PARAMS);
    assert_eq!(app.pool().map(|body| body.id.as_str()), Some("pool"));

    let cleared = call(&mut api, &mut app, "level_water.select", json!({}));
    assert_eq!(cleared["selected"], Value::Null);
    assert!(app.pool().is_none());
    assert!(app.level_water().unwrap().body("pool").is_some());
}

#[test]
fn a_pool_on_a_level_with_no_sheet_is_laid_kept_and_given_to_the_game() {
    let t = Temp::new("level-water-pool");
    let (mut api, mut app) = (Api::new(), app(&t));
    let none = call(&mut api, &mut app, m::LEVEL_WATER_STATE, json!({}));
    assert_eq!((&none["bodies"], &none["level"]), (&json!([]), &Value::Null));
    let beck = json!({"op": "put", "body": {"id": "tarn", "look": "sea", "shape": {"lake": {"at": [0, 0], "z": 2}}}});
    let laid = call(&mut api, &mut app, m::LEVEL_WATER_DO, json!({"ops": [pool(1.5), beck]}));
    let one = &laid["bodies"][0];
    assert_eq!((&one["id"], &one["z"], &one["size"]), (&json!("pool"), &json!(1.5), &json!([12.0, 8.0])));
    assert_eq!(laid["needs_ground"], json!(["tarn"]), "a lake fills a ground");

    let bad = json!({"ops": [pool(3.0), {"op": "remove", "id": "nobody"}]});
    assert_eq!(code_of(api.call(&mut app, m::LEVEL_WATER_DO, bad)), code::INVALID_PARAMS);
    assert_eq!(app.level_water().unwrap().body("pool").unwrap().shape.z(), Some(1.5));

    app.water.reload_outbox = false;
    settle(&mut app);
    let doc = given(&t);
    assert_eq!(doc.sheets.len(), 1);
    assert!(doc.sheets[0].corners.iter().all(|c| c[2] == 1.5) && doc.sky.is_none());
    assert!(app.water.reload_outbox, "a paired game loads its world again");
    let worn = app.pairing.environment.own.dressing().0.expect("Studio's picture has it");
    assert!(worn.sky.is_none() && worn.water.len() == 1);
    assert_eq!(worn.check(), Ok(()));

    // Taken back, there is no file for the game.
    call(&mut api, &mut app, m::LEVEL_SKY_UNDO, json!({}));
    assert!(app.level_water().is_none());
    settle(&mut app);
    assert!(!t.path("data/packages/scratch/water/example-document.water.yaml").exists());
    assert_eq!(app.pairing.environment.own.dressing().0, None);
}

#[test]
fn all_below_the_ground_s_water_level_is_under_water_with_no_document() {
    let t = Temp::new("level-water-level");
    let (mut api, mut app) = (Api::new(), app(&t));
    terrain_tests::setup(&mut api, &mut app);
    call(&mut api, &mut app, m::TERRAIN_DO, json!({"ops": [{"op": "water", "level": 2.0}]}));
    let v = call(&mut api, &mut app, m::LEVEL_WATER_STATE, json!({}));
    assert_eq!((&v["level"], &v["bodies"][0]["id"]), (&json!(2.0), &json!("level")));
    assert_eq!(v["bodies"][0]["depth"], json!(1.0), "the ground is at 1");
    settle(&mut app);
    assert_eq!(app.pairing.environment.own.dressing().0.expect("water").water.len(), 1);
}

/// Low ground the Ground tool puts under water is the Halo picked last.
#[test]
fn low_ground_put_under_water_is_the_halo_picked_last() {
    use water_edit::Halo;
    let t = Temp::new("level-water-low-of");
    let (mut api, mut app) = (Api::new(), app(&t));
    terrain_tests::setup(&mut api, &mut app);
    assert_eq!(app.water_next_of(), Halo::Halo3, "until one is picked");
    call(&mut api, &mut app, "level_water.of", json!({"of": "halo2"}));
    let flood = json!({"ops": [{"op": "water", "level": 2.0}]});
    call(&mut api, &mut app, m::TERRAIN_DO, flood);
    assert_eq!(app.level_water().expect("kept with the level").level.of, Halo::Halo2);
    // Water that is there keeps whose it is when its height moves.
    app.water_next_is(Halo::Halo1).unwrap();
    call(&mut api, &mut app, m::TERRAIN_DO, json!({"ops": [{"op": "water", "level": 2.5}]}));
    assert_eq!(app.level_water().unwrap().level.of, Halo::Halo2);
}

#[test]
fn water_has_the_light_and_the_mirror_of_the_level_s_own_sky() {
    let t = Temp::new("level-water-sky");
    let (mut api, mut app) = (Api::new(), app(&t));
    call(&mut api, &mut app, m::LEVEL_WATER_DO, json!({"ops": [pool(1.5)]}));
    settle(&mut app);
    let plain = given(&t).sheets[0].look.colour;
    call(&mut api, &mut app, m::LEVEL_SKY_START, json!({"preset": "night under the ring"}));
    settle(&mut app);
    let kept = given(&t);
    assert_eq!(kept.sheets[0].look.colour, plain, "the game still has this level's first sky over it");
    assert!(kept.sky.is_none());
    let worn = app.pairing.environment.own.dressing().0.expect("water");
    assert!(worn.sky.is_some(), "the picture has the new one");

    // A level made here has its sky in it.
    let dir = ::content::store::maps_dir(&t.path("data")).join("mine");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("report.json"), r#"{"kind": "multiplayer", "template": "courtyard"}"#).unwrap();
    app.opened_package = Some("mine".into());
    level_docs::tick(&mut app, Instant::now());
    call(&mut api, &mut app, m::LEVEL_WATER_DO, json!({"ops": [pool(1.5)]}));
    call(&mut api, &mut app, m::LEVEL_SKY_START, json!({"preset": "night under the ring"}));
    settle(&mut app);
    let night = given(&t);
    assert!(
        night.sheets[0].look.colour[1] < plain[1] / 2.0,
        "{:?} by night, {plain:?} by itself",
        night.sheets[0].look.colour
    );
    assert!(night.sky.expect("a mirror").bytes().is_ok());
    let worn = app.pairing.environment.own.dressing().0.expect("water");
    assert!(worn.sky.is_some(), "the picture has the level under the sky it was given");
}

#[test]
fn a_placed_rectangle_is_in_the_level_s_picture_until_it_is_taken_out() {
    let t = Temp::new("level-water-placed");
    let (mut api, mut app) = (Api::new(), app(&t));
    let heights = |app: &App| -> Vec<f32> {
        let worn = app.pairing.environment.own.dressing().0;
        worn.map(|w| w.water.iter().map(|p| p.corners[0][2]).collect()).unwrap_or_default()
    };
    call(&mut api, &mut app, m::WATER_ADD, json!({"id": "pond", "rect": [0, 0, 8, 6], "height": 1.5}));
    settle(&mut app);
    // The browser's picture lays it itself.
    let laid = |z: f32| if cfg!(feature = "native") { vec![z] } else { Vec::new() };
    assert_eq!(heights(&app), laid(1.5));
    call(&mut api, &mut app, m::WATER_SET, json!({"id": "pond", "height": 2.5}));
    settle(&mut app);
    assert_eq!(heights(&app), laid(2.5));
    call(&mut api, &mut app, m::WATER_REMOVE, json!({"id": "pond"}));
    settle(&mut app);
    assert!(heights(&app).is_empty());
}
