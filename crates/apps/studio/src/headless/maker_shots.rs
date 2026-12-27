//! Make with references over an invented map, using the fake image source.

use std::sync::Arc;
use std::time::Duration;

use super::{Headless, ONE_CONTEXT};
use crate::app::graph::tests::Temp;
use crate::app::{App, tag_tests};
use crate::asset_maker::references::{Role, Target};
use crate::imagegen::fake::FakeSource;
use crate::script::{Button, Step};

fn click(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.into(), Button::Left))
        .unwrap();
    h.frames(app, 3).unwrap();
}

#[test]
fn the_make_page_shows_references_before_making_a_picture() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(mut h) = super::gate::renderer([1440.0, 900.0], 1.0) else {
        return;
    };
    let temp = Temp::new("maker-reference-shots");
    let map_dir = temp.path("map");
    std::fs::create_dir_all(&map_dir).unwrap();
    let map = scenario_edit::fixture::fixture_with_textured_bsp();
    let (mut app, ..) =
        tag_tests::app_with_registry(&map_dir, map, tags::registry::Registry::builtin());
    let fake = Arc::new(FakeSource::new());
    app.imagegen.set_source(fake.clone());
    app.imagegen.set_root(temp.path("images"));
    app.make_picture_open(None, false).unwrap();
    app.make_picture_add(
        Target::Bitmap {
            bitmap: r"levels\test\bitmaps\floor".into(),
            image: 0,
            package: None,
        },
        Role::Shape,
    )
    .unwrap();
    let png = bitmap_edit::encode_png(64, 64, &FakeSource::picture("Colour study")).unwrap();
    let style = temp.path("Style study.png");
    std::fs::write(&style, &png).unwrap();
    app.take_file(style);
    app.make_picture_add_bytes("Colour study", &png, Role::Colours)
        .unwrap();
    let draft = app.maker.ui.picture.as_mut().unwrap();
    assert_eq!(draft.references.len(), 3);
    assert!(draft.references[0].words_only);
    assert!(
        draft.references[0].send_pixels,
        "the owner chooses how much to send"
    );
    draft.references[0].send_pixels = false;
    draft.notes = "Draw an original matchmaking badge".into();
    draft.tag = r"ui\icons\matchmaking_badge".into();

    h.frames(&mut app, 4).unwrap();
    for i in 0..3 {
        for part in ["thumb", "role", "send", "remove"] {
            h.scene
                .find(&format!("maker-reference-{part}-{i}"))
                .unwrap();
        }
    }
    assert!(
        fake.requests.lock().unwrap().is_empty(),
        "opening Make only prepares the draft"
    );
    let dir = super::frame_shots::out_dir();
    std::fs::create_dir_all(&dir).unwrap();
    h.screenshot(&mut app, 4, &dir.join("make-references.png"))
        .unwrap();

    click(&mut h, &mut app, "###maker-picture-go");
    let id = app.imagegen.jobs().last().expect("Make starts the job").id;
    assert!(app.imagegen.wait(id, Duration::from_secs(5)));
    h.frames(&mut app, 4).unwrap();
    {
        let requests = fake.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0].references.len(),
            2,
            "the disc picture contributes measurements only"
        );
    }
    h.scene.find("##maker-picture-output-0").unwrap();
    h.screenshot(&mut app, 4, &dir.join("make-result.png"))
        .unwrap();

    // Switching the same reference to pixels takes effect only at a new
    // press of Make. The attachment and receipt both keep its origin.
    let draft = app.maker.ui.picture.as_mut().unwrap();
    draft.references[0].send_pixels = true;
    draft.run = None;
    click(&mut h, &mut app, "###maker-picture-go");
    let sent = app.imagegen.jobs().last().unwrap().id;
    assert_ne!(id, sent);
    assert!(app.imagegen.wait(sent, Duration::from_secs(5)));
    h.frames(&mut app, 4).unwrap();
    let requests = fake.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].references.len(), 3);
    let attached = std::fs::read(&requests[1].references[0]).unwrap();
    assert!(content::disc_mark::holds(&attached));
    let receipt = std::fs::read(requests[1].work_dir.join("make-picture.json")).unwrap();
    let receipt: serde_json::Value = serde_json::from_slice(&receipt).unwrap();
    assert_eq!(receipt["recipient"], "fake");
    assert_eq!(receipt["disc_sent"].as_array().unwrap().len(), 1);
    assert!(receipt["sent_unix"].as_u64().unwrap() > 0);
    drop(requests);

    click(&mut h, &mut app, "##maker-reference-remove-0");
    let draft = app.maker.ui.picture.as_ref().unwrap();
    assert_eq!(draft.references.len(), 2);
    assert!(
        draft.run.is_none(),
        "a changed draft must be made again before Keep"
    );
}
