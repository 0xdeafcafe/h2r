use serde_json::json;

use super::*;
use crate::app::package_share::Said;

#[test]
fn a_size_reads_as_a_person_says_it() {
    assert_eq!([weight(12), weight(1500), weight(3_500_000)], ["12 bytes", "2 KB", "3.3 MB"]);
    let c = Check { files: 1, bytes: 12, ..Check::default() };
    assert_eq!(goes(&c), "1 file, 12 bytes");
    assert!(goes(&Check { form: Form::Recipe, ..c }).contains("their own disc"));
}

#[test]
fn status_matches_both_source_and_manifest_index() {
    let source = "sound/engine.wav";
    let why = "The engine sound is one of the game's own files";
    let said = Said { stops: true, words: why.into(), fix: Some(Fix::Item(7)) };
    let check = Check {
        id: "mine".into(),
        file_findings: [(source.into(), vec![said.clone()])].into(),
        said: vec![said, Said { stops: true, words: "Sign in first".into(), fix: Some(Fix::SignIn) }],
        ..Check::default()
    };
    assert_eq!(file_status(&check, &json!({"source": source, "index": 7})), ("Original game file", Some(why.into())));
    assert_eq!(file_status(&check, &json!({"source": source, "index": 0})), ("Ready", None));
    assert_eq!(file_status(&check, &json!({"source": "other.wav", "index": 7})), ("Ready", None));

    let read = json!({"id": "mine", "items": [
        {"source": source, "index": 0, "asset": "item:mine:0"},
        {"source": source, "index": 7, "asset": "item:mine:7"}
    ]});
    assert_eq!(repair_asset(&check, &read, 7), Some("item:mine:7"));
    assert_eq!(repair_asset(&check, &read, 0), None);
}

#[test]
fn clicking_show_it_selects_the_blocked_manifest_item_in_files() {
    use crate::app::package_share::tests::{EDIT_ITEM, package};
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::play::testing::Temp;
    use crate::script::{Button, Step};

    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = Temp::new("sharing-show-it");
    package(&dir.0, "", EDIT_ITEM);
    let source = dir.0.join("packages/mine/edits/kit.yaml");
    let bytes = std::fs::read(&source).unwrap();
    std::fs::write(&source, content::disc_mark::seal(&bytes)).unwrap();

    let mut app = App::new();
    app.set_data_root(dir.0.clone());
    app.live_account = crate::app::live_account::tests::account().0;
    app.dispatch(Action::OpenAsset { asset: "package:mine".into(), map: None });
    app.changes_page.view = View::Sharing;
    for _ in 0..4 {
        h.frame(&mut app, 1.0 / 60.0).unwrap();
    }

    let check = app.share_shown("mine").unwrap();
    let repair = check.said.iter().position(|said| said.stops && said.fix == Some(Fix::Item(0))).unwrap();
    let share = "pane-package-sharing>###package-share";
    assert!(h.scene.find(share).is_ok());
    h.step(&mut app, &Step::Click(share.into(), Button::Left)).unwrap();
    assert!(!app.live_account.busy(), "a blocked share sends nothing");

    let show_it = format!("pane-package-sharing>###package-mend-{repair}");
    h.step(&mut app, &Step::Click(show_it, Button::Left)).unwrap();
    for _ in 0..3 {
        h.frame(&mut app, 1.0 / 60.0).unwrap();
    }
    assert_eq!(app.changes_page.view, View::Files);
    assert_eq!(app.package_document.picked_item.as_deref(), Some("item:mine:0"));
    assert!(h.scene.find(share).is_err());
}
