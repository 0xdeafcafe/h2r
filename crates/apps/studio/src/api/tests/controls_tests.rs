//! Exercise the registered API against a real temporary package. The only
//! imported picture is made here, and all previews stay outside the tree.
use super::*;
use crate::app::shell::{LinkPage, Page};

pub(super) fn example(api: &mut Api, app: &mut App, method: &str) {
    call(api, app, m::PACKAGE_NEW, json!({"id":"pointer","name":"Pointer"}));
    call(api, app, m::PACKAGE_TARGET, json!({"id":"pointer"}));
    if method != m::CONTROLS_NEW {
        call(api, app, m::CONTROLS_NEW, json!({"view":"screen","set":"Covenant","name":"Violet"}));
    }
}

fn setup(tag: &str) -> (Temp, App, Api) {
    let t = Temp::new(tag);
    let mut app = App::new();
    app.set_data_root(t.path("data"));
    let mut api = Api::new();
    example(&mut api, &mut app, m::CONTROLS_SET);
    (t, app, api)
}

#[test]
fn controls_cursor_and_headset_share_the_saved_set_and_preview_the_actual_art() {
    let (t, mut app, mut api) = setup("controls-pointer");
    let list = call(&mut api, &mut app, m::CONTROLS_LIST, json!({}));
    assert_eq!(list["package"], "pointer");
    assert_eq!(list["cursors"], json!(["Human","Covenant","Violet"]));
    assert_eq!(list["controls"].as_array().unwrap().len(), 18);
    let source = t.path("pointer.png");
    let opaque = bitmap_edit::encode_png(128, 128, &[255; 128 * 128 * 4]).unwrap();
    std::fs::write(&source, opaque).unwrap();
    call(&mut api, &mut app, m::CONTROLS_SET, json!({"edit":{"png":source}}));
    let clipped = call(&mut api, &mut app, m::CONTROLS_SET, json!({"edit":{"size":32,"hot":[40,8]}}));
    assert!(clipped["cursor"]["warnings"][0].as_str().unwrap().contains("Across"));
    let failed = api.call(&mut app, m::CONTROLS_SAVE, json!({})).unwrap_err();
    assert_eq!(failed.code, code::REFUSED);
    assert!(failed.message.contains("Across"));
    let fixed = call(&mut api, &mut app, m::CONTROLS_SET, json!({"edit":{
        "size":28, "same":true, "hot":[9,9], "elite":true
    }}));
    assert_eq!(fixed["cursor"]["warnings"], json!([]));
    assert_eq!(fixed["cursor"]["hot"], json!([[9,9],[9,9]]));
    let screen = t.path("preview/screen.png");
    let png = call(&mut api, &mut app, m::CONTROLS_PREVIEW, json!({"out":screen}));
    assert_eq!(png["width"], 128);
    assert_eq!(png["height"], 128);
    assert_eq!(std::fs::read(screen).unwrap(), ::content::controls::bake::bake(app.controls.cursor_set(), false).unwrap());
    call(&mut api, &mut app, m::CONTROLS_SET, json!({"view":"headset","edit":{
        "picture":true, "cursor_deg":1.6, "colour":[115,217,255],
        "dominant_left":true, "ray_width_m":0.004, "distance_m":2.0, "width_m":1.6
    }}));
    let opened = call(&mut api, &mut app, m::CONTROLS_OPEN, json!({"view":"headset","both":true,"pressed":true}));
    assert_eq!(app.front_page(), Page::Link(LinkPage::Controls));
    assert_eq!(opened["set"], "Violet");
    assert_eq!(opened["both"], true);
    let eye = t.path("preview/headset.png");
    call(&mut api, &mut app, m::CONTROLS_PREVIEW, json!({"out":eye}));
    assert_eq!(std::fs::read(eye).unwrap(), ::content::controls::bake::headset_png(app.controls.cursor_set(), true).unwrap());
    let saved = call(&mut api, &mut app, m::CONTROLS_SAVE, json!({}));
    assert_eq!(saved["edited"], false);
    let mut reopened = App::new();
    reopened.set_data_root(t.path("data"));
    let read = call(&mut api, &mut reopened, m::CONTROLS_READ, json!({"view":"headset","set":"Violet"}));
    assert_eq!(read["cursor"], fixed["cursor"]);
    assert_eq!(read["headset"], opened["headset"]);
    assert!(read["cursor"].get("rest").is_none());
    call(&mut api, &mut reopened, m::CONTROLS_DELETE, json!({"set":"Violet"}));
    let without = call(&mut api, &mut reopened, m::CONTROLS_LIST, json!({}));
    assert_eq!(without["cursors"], json!(["Human","Covenant"]));
    let restored = call(&mut api, &mut reopened, m::CONTROLS_UNDO, json!({}));
    assert_eq!(restored["set"], "Violet");
}

#[test]
fn controls_buttons_copy_fall_back_swap_and_cancel_capture_when_selection_moves() {
    let (t, mut app, mut api) = setup("controls-buttons");
    call(&mut api, &mut app, m::CONTROLS_NEW, json!({"view":"buttons","set":"PlayStation","name":"Arcade"}));
    let opened = call(&mut api, &mut app, m::CONTROLS_OPEN, json!({"unit":2,"compare":true}));
    assert_eq!(opened["controls"][2]["source"], "playstation");
    assert_eq!(opened["compare"], true);
    let png = t.path("x.png");
    call(&mut api, &mut app, m::CONTROLS_PREVIEW, json!({"out":png}));
    assert!(std::fs::read(&png).unwrap().starts_with(b"\x89PNG"));
    let replaced = call(&mut api, &mut app, m::CONTROLS_SET, json!({"unit":3,"edit":{"png":png}}));
    assert_eq!(replaced["controls"][3]["source"], "png");
    let cleared = call(&mut api, &mut app, m::CONTROLS_SET, json!({"unit":0,"edit":{"clear":true}}));
    assert_eq!(cleared["controls"][0]["fallback"], true);
    assert_eq!(cleared["controls"][0]["source"], "xbox");
    let copied = call(&mut api, &mut app, m::CONTROLS_SET, json!({"edit":{"copy":"Xbox 360"}}));
    assert_eq!(copied["controls"][0]["source"], "xbox360");
    let swapped = call(&mut api, &mut app, m::CONTROLS_SET, json!({"edit":{"device":"Test Pad","physical":1}}));
    assert_eq!(swapped["device"], "Test Pad");
    assert_eq!(swapped["controls"][0]["physical"], 1);
    assert_eq!(swapped["controls"][1]["physical"], 0);
    for _ in 0..2 {
        let start = call(&mut api, &mut app, m::CONTROLS_SET, json!({"edit":{"listen":true}}));
        assert_eq!(start["listening"], true);
    }
    let moved = call(&mut api, &mut app, m::CONTROLS_OPEN, json!({"unit":2}));
    assert_eq!(moved["listening"], false);
    let saved = call(&mut api, &mut app, m::CONTROLS_SAVE, json!({}));
    assert_eq!(saved["edited"], false);
    let mut reopened = App::new();
    reopened.set_data_root(t.path("data"));
    let read = call(&mut api, &mut reopened, m::CONTROLS_READ, json!({"view":"buttons","set":"Arcade"}));
    assert_eq!(read["controls"], saved["controls"]);
    assert_eq!(read["device"], "Test Pad");
    call(&mut api, &mut reopened, m::CONTROLS_DELETE, json!({"set":"Arcade"}));
    let reverted = call(&mut api, &mut reopened, m::CONTROLS_DISCARD, json!({}));
    assert_eq!(reverted["edited"], false);
    let restored = call(&mut api, &mut reopened, m::CONTROLS_READ, json!({"set":"Arcade"}));
    assert_eq!(restored["controls"], saved["controls"]);
}

#[test]
fn controls_bad_selections_and_mixed_edits_leave_the_document_alone() {
    let (_t, mut app, mut api) = setup("controls-refusals");
    let before = app.controls.sets.clone();
    for params in [
        json!({"view":"buttons","unit":18}),
        json!({"view":"buttons","set":"Unknown"}),
        json!({"view":"screen","compare":true}),
    ] {
        let error = api.call(&mut app, m::CONTROLS_OPEN, params).unwrap_err();
        assert_eq!(error.code, code::INVALID_PARAMS);
    }
    let selected = call(&mut api, &mut app, m::CONTROLS_READ, json!({}));
    assert_eq!(selected["set"], "Violet");
    for params in [
        json!({"edit":{"hot":[128,0]}}),
        json!({"edit":{"png":"bad.png","size":1}}),
        json!({"view":"headset","edit":{"smooth_ms":1}}),
        json!({"view":"headset","edit":{"colour":[256,0,0]}}),
        json!({"view":"buttons","edit":{"physical":18}}),
    ] {
        let error = api.call(&mut app, m::CONTROLS_SET, params).unwrap_err();
        assert_eq!(error.code, code::INVALID_PARAMS);
    }
    let error = api.call(&mut app, m::CONTROLS_DELETE, json!({"view":"screen","set":"Human"})).unwrap_err();
    assert_eq!(error.code, code::REFUSED);
    assert_eq!(app.controls.sets, before);
}
