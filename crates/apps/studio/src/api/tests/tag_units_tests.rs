//! Units, sensible ranges and drag steps over the agent API
//! (docs/apps/studio/tag-fields.md, "Units, sliders and drags"), and an
//! angle written back as it was read, on the invented weapon.
use super::*;
use crate::app::tag_tests;
use ::tags::registry::Registry;

/// The weapon with a pair of angles in place of its speed and flags.
fn angled() -> &'static Registry {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let schema = ::tags::schema::Schema::parse(
            "group scnr 0x10 align 4\ngroup weap 0x10 align 4\n  0x8 block 0xc align 4\n    0x0 tagref\n",
        )
        .unwrap();
        let mut defs = ::tags::defs::Defs::default();
        defs.parse_into(
            "test",
            "\
group weap 0x10
  0x0 f32[2] pitch_range unit=degrees
  0x8 block parts 0xc align 4
    0x0 tagref item groups=itmc
    0x8 f32 reload_time
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    })
}

/// A kind's numbers, with no map open.
#[test]
fn a_kinds_numbers_say_their_unit_range_and_step() {
    let mut app = App::new();
    let mut api = Api::new();
    let all = call(&mut api, &mut app, m::TAG_UNITS, json!({"group": "weap", "query": "barrels fire_recovery"}));
    let row = &all["fields"][0];
    assert_eq!(row["path"], "barrels.fire_recovery_time", "{all}");
    assert_eq!((&row["unit"], &row["word"], &row["from"]), (&json!("seconds"), &json!("seconds"), &json!("table")));
    assert_eq!((&row["min"], &row["max"], &row["step"]), (&json!(0.0), &json!(3.0), &json!(0.01)));
    assert_eq!(row["fills"], true);
    let turn = call(&mut api, &mut app, m::TAG_UNITS, json!({"group": "proj", "query": "guided_angular_velocity_upper"}));
    assert_eq!(turn["fields"][0]["word"], "\u{b0} a second");
    assert_eq!(turn["fields"][0]["from"], "definition");
    for bad in [json!({"group": "zzzz"}), json!({"group": ""}), json!({"group": 3})] {
        assert_eq!(code_of(api.call(&mut app, m::TAG_UNITS, bad.clone())), code::INVALID_PARAMS, "{bad}");
    }
}

/// `tag.data` gives a tag's own rows the same, by an entry's path.
#[test]
fn a_row_says_how_to_drag_it() {
    let t = Temp::new("units-row");
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, tag_tests::map(), angled());
    let mut api = Api::new();
    let part = call(&mut api, &mut app, m::TAG_DATA, json!({"tag": "weap", "path": "parts[1]"}));
    let rows = part["fields"].as_array().unwrap();
    let time = rows.iter().find(|r| r["name"] == "reload_time").unwrap();
    assert_eq!((&time["drag"]["word"], &time["drag"]["from"]), (&json!("seconds"), &json!("name")), "{time}");
    assert_eq!(time["drag"]["fills"], false, "only the unit's own span");
    let item = rows.iter().find(|r| r["name"] == "item").unwrap();
    assert_eq!(item["drag"], Value::Null);
}

/// Degrees set to what the row shows leave the stored radians as they
/// are, bit for bit, each of a pair by itself.
#[test]
fn an_angle_written_back_unchanged_keeps_its_bits() {
    let t = Temp::new("units-exact");
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, tag_tests::map(), angled());
    let mut api = Api::new();
    let bits = |app: &App| app.tags.read(tag_tests::weap_id(), tag_tests::WEAP, 8).unwrap();
    let stored = json!([1.2345678_f32, 0.3456789_f32]);
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": "weap", "path": "pitch_range", "value": stored, "raw": true}));
    let before = bits(&app);
    assert_eq!(before[..4], 1.2345678_f32.to_le_bytes());
    let rows = call(&mut api, &mut app, m::TAG_DATA, json!({"tag": "weap"}));
    let shown = rows["fields"].as_array().unwrap().iter().find(|r| r["name"] == "pitch_range").unwrap()["value"].clone();
    // The degrees shown alone are another single.
    let nearest = crate::fields::row::radians_json(&shown);
    assert_ne!(nearest[0].as_f64().unwrap() as f32, 1.2345678_f32, "{shown}");

    let steps = app.tags.undo_len();
    let set = |value: Value| json!({"tag": "weap", "path": "pitch_range", "value": value});
    call(&mut api, &mut app, m::TAG_SET, set(shown.clone()));
    assert_eq!(bits(&app), before);
    assert_eq!(app.tags.undo_len(), steps, "nothing changed");
    call(&mut api, &mut app, m::TAG_SET, set(json!([shown[0], 30.0])));
    let after = bits(&app);
    assert_eq!(after[..4], before[..4]);
    assert_eq!(after[4..], 30.0_f32.to_radians().to_le_bytes());
}
