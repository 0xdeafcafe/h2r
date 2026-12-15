//! The field search's results at the three reference windows
//! (docs/apps/studio/tag-editing.md, "Finding a field"): 900x640 (in the
//! form), 1280x800 and 1920x1080 (in the outline column). A result's
//! label and value never meet, and picking one takes the form there and
//! keeps the list.
use super::*;
use crate::app::{Action, App, Doc};
use crate::script::Step;
use crate::ui::tags::search::GUTTER;

/// The reference windows.
const SIZES: [[f32; 2]; 3] = [[900.0, 640.0], [1280.0, 800.0], [1920.0, 1080.0]];

/// The weapon's page in front on its Tag data tab, as a hop from Here.
fn open_weapon(h: &mut Headless, app: &mut App) {
    let key = ::tags::repo::TagKey::new(map::FourCC(*b"weap"), "objects\\test\\blaster");
    app.frame.chain.restore(None);
    app.frame.chain.hop(crate::app::frame::Link {
        address: crate::app::graph::Address::tag(&key),
        lens: "data".into(),
        selection: None,
        scope: crate::app::frame::Scope::Everywhere,
    });
    h.frames(app, 2).unwrap();
    let weapon = Doc::Tag(crate::app::tag_tests::weap_id());
    if app.front_doc() != Some(weapon) {
        app.dispatch(Action::OpenDoc(weapon));
    }
    h.frames(app, 4).unwrap();
}

#[test]
fn a_result_keeps_its_value_off_its_label_and_the_list_stays_when_picked() {
    let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("h2studio-tag-search-{}-{}", size[0], std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = crate::app::tag_tests::app(&dir);
        h.frames(&mut app, 4).unwrap();
        open_weapon(&mut h, &mut app);
        // `value` names a field both parts hold (one name hit, `2
        // elements`) and the parts' values.
        app.tag_fields.search = "value".into();
        h.frames(&mut app, 4).unwrap();
        let shots = super::frame_shots::out_dir();
        let _ = std::fs::create_dir_all(&shots);
        h.screenshot(&mut app, 2, &shots.join(format!("tag-search-{}x{}.png", size[0], size[1]))).unwrap();
        let rows = h.studio.tags.search_drawn.rows.clone();
        assert!(!rows.is_empty(), "{size:?}: the results are drawn");
        for (label, value) in &rows {
            let empty = value[2] <= value[0];
            assert!(
                empty || label[2] + GUTTER <= value[0] + 0.5,
                "{size:?}: a value stands over its label: {label:?} {value:?}"
            );
            assert!(label[0] <= label[2] && value[2] <= size[0] + 0.5, "{size:?}: {label:?} {value:?}");
        }
        // Pick the first result: the form goes there, the list stays.
        let first = h
            .scene
            .items
            .iter()
            .find(|i| i.label.starts_with("##hit-"))
            .map(|i| i.label.clone())
            .expect("a result row");
        let at = h.scene.find(&first).unwrap();
        h.mouse(at.1, false);
        h.step(&mut app, &Step::Click(first.clone(), crate::script::Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.tag_fields.search, "value", "{size:?}: the query is kept");
        assert!(app.tag_views.live.find.selected.is_some(), "{size:?}: the pick is selected");
        assert!(!h.studio.tags.search_drawn.rows.is_empty(), "{size:?}: the list stays");
        let _ = std::fs::remove_dir_all(&dir);
    }
    drop(turn);
}
