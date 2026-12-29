//! `tag.picture` (docs/apps/studio/field-pictures.md) on the invented
//! weapon: which picture a field has, what it shows, and opening it.
use super::*;
use crate::app::tag_tests;
use ::tags::registry::Registry;

fn pictured() -> &'static Registry {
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
  0x0 f32 skip_fraction
  0x4 f32 value
  0x8 block parts 0xc align 4
    0x0 tagref item groups=itmc
    0x8 f32 weight
",
        )
        .unwrap();
        Registry::build(&schema, &defs)
    })
}

/// The invented weapon with an offset, for the example of `tag.picture`.
pub(super) fn setup(app: &mut App, t: &Temp) {
    static R: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
    let registry = R.get_or_init(|| {
        let schema = ::tags::schema::Schema::parse("group scnr 0x10 align 4\ngroup weap 0x40 align 4\n").unwrap();
        let mut defs = ::tags::defs::Defs::default();
        defs.parse_into("test", "group weap 0x40\n  0x0 unknown 0x10\n  0x10 f32[3] bounding_offset\n  0x1c unknown 0x24\n").unwrap();
        Registry::build(&schema, &defs)
    });
    let map = t.path("weapon.map");
    std::fs::write(&map, tag_tests::map()).unwrap();
    app.tags = crate::app::TagDoc::new(registry);
    app.dispatch(Action::OpenSource(map));
}

#[test]
fn a_fields_picture_is_named_opened_and_closed() {
    let t = Temp::new("tag-picture");
    let (mut app, ..) = tag_tests::app_with_registry(&t.0, tag_tests::map(), pictured());
    let mut api = Api::new();
    let weap = tag_tests::weap_id().0;
    let ask = |more: Value| {
        let mut p = json!({ "tag": weap, "path": "skip_fraction" });
        p.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        p
    };
    let read = call(&mut api, &mut app, m::TAG_PICTURE, ask(json!({})));
    assert_eq!((&read["picture"], &read["open"]), (&json!("chance"), &json!(false)), "{read}");
    assert_eq!(read["shows"][0]["path"], "skip_fraction");
    assert!(read["words"].is_string());
    assert_eq!(call(&mut api, &mut app, m::TAG_PICTURE, ask(json!({"open": true})))["open"], true);
    assert_eq!(call(&mut api, &mut app, m::TAG_PICTURE, ask(json!({})))["open"], true);
    assert_eq!(call(&mut api, &mut app, m::TAG_PICTURE, ask(json!({"open": false})))["open"], false);

    let share = call(&mut api, &mut app, m::TAG_PICTURE, json!({"tag": weap, "path": "parts[0].weight"}));
    assert_eq!(share["picture"], "shares");
    let none = call(&mut api, &mut app, m::TAG_PICTURE, json!({"tag": weap, "path": "value"}));
    assert_eq!((&none["picture"], none["shows"].as_array().unwrap().len()), (&Value::Null, 0));
    let refused = api.call(&mut app, m::TAG_PICTURE, json!({"tag": weap, "path": "value", "open": true}));
    assert_eq!(code_of(refused), code::INVALID_PARAMS);
}
