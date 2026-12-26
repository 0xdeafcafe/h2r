//! `tag.outline` and `tag.view`'s `location` (docs/apps/studio/tag-editing.md,
//! "The outline"), on the invented weapon of `app/tag_tests.rs`.
use super::*;
use crate::app::tag_tests;

/// The sections first, the type's own last; a block's children are its
/// shown element; a key not in the outline is refused.
#[test]
fn tag_outline_answers_one_level_at_a_time() {
    let t = Temp::new("tag-outline");
    let (mut app, ..) = tag_tests::app(&t.0);
    let mut api = Api::new();
    let weap = format!("{:#010x}", tag_tests::weap_id().0);
    let root = call(&mut api, &mut app, m::TAG_OUTLINE, json!({"tag": weap}));
    let nodes = root["nodes"].as_array().unwrap();
    assert!(!nodes.is_empty());
    assert!(nodes.iter().all(|n| n["kind"] == "section" && n["depth"] == 0), "{root}");
    assert_eq!(root["own_first"], false, "what it is built on comes first");
    let own = &nodes.last().unwrap()["key"];
    let section = call(&mut api, &mut app, m::TAG_OUTLINE, json!({"tag": weap, "at": own}));
    let parts = section["nodes"].as_array().unwrap().iter().find(|n| n["key"] == "b:parts").cloned().expect("the parts block");
    assert!(parts["count"].as_u64().is_some_and(|n| n >= 2), "{parts}");
    let block = call(&mut api, &mut app, m::TAG_OUTLINE, json!({"tag": weap, "at": "b:parts"}));
    assert_eq!(block["nodes"][0]["kind"], "element");
    assert_eq!(block["nodes"][0]["path"], "parts[0]");
    assert!(app.tag_views.live.outline_open.is_empty(), "reading does not open the tab's nodes");
    assert_eq!(
        code_of(api.call(&mut app, m::TAG_OUTLINE, json!({"tag": weap, "at": "b:nothing"}))),
        code::INVALID_PARAMS
    );
}
