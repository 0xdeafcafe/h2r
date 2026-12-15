//! A field's range over the agent API (docs/apps/studio/tag-editing.md,
//! "Ranges"): `tag.fields` gives it and flags a value outside, `tag.set`
//! refuses a value outside with the range unless `force`, on the invented
//! weapon of `app/tag_tests.rs` (speed 2.5; the kit's part has value 7).
use super::*;
use crate::app::tag_tests;
use ::tags::registry::Registry;

fn ranged() -> &'static Registry {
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
  0x0 f32 speed unit=world_units_per_second min=0 max=10 step=0.5
  0x4 flags16 flags bits=loud|quiet
  0x6 enum16 mode values=off|on|auto
  0x8 block parts 0xc align 4
    0x0 tagref item groups=itmc
    0x8 u32 value max=5
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    })
}

fn row(api: &mut Api, app: &mut App, weap: &str, path: &str) -> Value {
    let (at, name) = path.rsplit_once('.').map_or((None, path), |(a, n)| (Some(a), n));
    let p = match at {
        Some(a) => json!({"tag": weap, "path": a}),
        None => json!({"tag": weap}),
    };
    let rows = call(api, app, m::TAG_FIELDS, p);
    let want = path.to_string();
    rows["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["path"] == json!(want) || r["name"] == json!(name))
        .cloned()
        .unwrap_or_else(|| panic!("no row {path}: {rows}"))
}

/// `tag.fields` names the range, and a disc value outside it is flagged,
/// not clamped.
#[test]
fn tag_fields_gives_the_range_and_flags_a_value_outside_it() {
    let t = Temp::new("range-fields");
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, tag_tests::map(), ranged());
    let mut api = Api::new();
    let weap = format!("{:#010x}", tag_tests::weap_id().0);
    let speed = row(&mut api, &mut app, &weap, "speed");
    assert_eq!(speed["range"]["min"], 0.0, "{speed}");
    assert_eq!(speed["range"]["max"], 10.0, "{speed}");
    assert_eq!(speed["range"]["step"], 0.5, "{speed}");
    assert_eq!(speed["range"]["words"], "0 to 10 world units per second", "{speed}");
    assert_eq!(speed["out_of_range"], false, "{speed}");
    let value = row(&mut api, &mut app, &weap, "parts[0].value");
    assert_eq!((value["value"].clone(), value["out_of_range"].clone()), (json!(7), json!(true)), "{value}");
    assert_eq!(value["range"]["words"], "at most 5", "{value}");
    let mode = row(&mut api, &mut app, &weap, "mode");
    assert_eq!(mode["range"], Value::Null, "{mode}");
}

/// `tag.set` refuses a value outside the range with the range in the
/// message and writes nothing; `force: true` writes it.
#[test]
fn tag_set_refuses_a_value_out_of_range_unless_forced() {
    let t = Temp::new("range-set");
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, tag_tests::map(), ranged());
    let mut api = Api::new();
    let weap = format!("{:#010x}", tag_tests::weap_id().0);
    let refused = api
        .call(&mut app, m::TAG_SET, json!({"tag": weap, "path": "speed", "value": 12.0}))
        .unwrap_err();
    assert_eq!(refused.code, code::REFUSED);
    assert!(refused.message.contains("12 is out of range: 0 to 10"), "{}", refused.message);
    assert!(refused.message.contains("force: true"), "{}", refused.message);
    assert!(!app.is_dirty(), "nothing written");
    let low = api.call(&mut app, m::TAG_SET, json!({"tag": weap, "path": "speed", "value": -1.0})).unwrap_err();
    assert!(low.message.contains("-1 is out of range"), "{}", low.message);
    // The ends are in range.
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": weap, "path": "speed", "value": 10.0}));
    assert_eq!(row(&mut api, &mut app, &weap, "speed")["value"], 10.0);
    // Forced, the value is written and flagged.
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": weap, "path": "speed", "value": 12.0, "force": true}));
    let speed = row(&mut api, &mut app, &weap, "speed");
    assert_eq!((speed["value"].clone(), speed["out_of_range"].clone()), (json!(12.0), json!(true)), "{speed}");
    // An integer's bound, and a value back in range clears the flag.
    let int = api
        .call(&mut app, m::TAG_SET, json!({"tag": weap, "path": "parts[0].value", "value": 6}))
        .unwrap_err();
    assert!(int.message.contains("at most 5"), "{}", int.message);
    call(&mut api, &mut app, m::TAG_SET, json!({"tag": weap, "path": "parts[0].value", "value": 5}));
    assert_eq!(row(&mut api, &mut app, &weap, "parts[0].value")["out_of_range"], false);
}
