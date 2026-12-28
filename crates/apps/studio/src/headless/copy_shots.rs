//! What an assistant made in a copy of the level, in History, and
//! the switch for copies in Settings
//! (docs/apps/studio/agent-api/studio-tools.md, "A copy of its own"), as
//! pictures at 1440x900 and 1100x760 in `<temp>/studio-package-shots/`:
//! `copy-review-<w>.png` (one field changed on both sides),
//! `copy-taken-<w>.png` (the change taken over it) and
//! `copy-setting-<w>.png`.
use serde_json::json;

use super::package_shots::{SIZES, click, shots};
use super::*;
use crate::app::change_sets::{ChangeSet, Entry};
use crate::app::review::{Kind, ReviewAction, State, Target};
use crate::app::{Action, App};
use crate::script::Step;

const BLASTER: &str = r"weap:objects\test\blaster";

/// A set of three edits, the first of a speed the owner has changed since.
fn offered(app: &mut App) -> u64 {
    crate::api::Api::new().call(app, studio_proto::method::TAG_SET, json!({"tag": BLASTER, "path": "speed", "value": 3.0})).unwrap();
    let entry = |edit, was, now| Entry { edit, was, now, stood: Vec::new(), held: None, added: None, take: false, out: false };
    let set = ChangeSet {
        id: "shot".into(),
        title: "A quicker blaster by the flag".into(),
        level: app.loaded_map().unwrap().to_owned(),
        package: "scratch".into(),
        entries: vec![
            entry(json!({"id": BLASTER, "path": "speed", "value": 4.0}), json!(2.5), json!(4.0)),
            entry(json!({"id": BLASTER, "path": "mode", "value": "off"}), json!("auto"), json!("off")),
            entry(json!({"id": "netgame_flags[0]", "position": [7.0, 8.0, 9.0]}), json!([3.0, 3.0, 3.0]), json!([7.0, 8.0, 9.0])),
        ],
        left_out: 0,
    };
    app.keep_change_set(&set).unwrap();
    app.review_add(Kind::ChangeSet, &set.title, "It felt slow, and nobody found the flag.", Some(Target::ChangeSet(set.id.clone())), None).unwrap()
}

#[test]
fn a_change_set_is_looked_at_and_taken_in_history() {
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    for size in SIZES {
        let Some(mut h) = super::gate::renderer(size, 1.0) else {
            return;
        };
        let w = size[0];
        let t = crate::play::testing::Temp::new(&format!("copy-shots-{w}"));
        let (mut app, ..) = crate::app::tag_tests::app(&t.0);
        h.frames(&mut app, 4).unwrap();
        let review = offered(&mut app);
        app.dispatch(Action::Review(ReviewAction::Open(review)));
        h.frames(&mut app, 4).unwrap();
        click(&mut h, &mut app, "##history-review-detail");
        h.frames(&mut app, 2).unwrap();
        let detail = "win:##review-item";
        let take = "##review-item>###change-set-shot-0-1";
        let bottom = h.scene.find(detail).unwrap().0[3];
        // Review details in History scroll. A probe can see a clipped button, so
        // bring it into reach before capturing it or pressing it.
        if h.scene.find(take).unwrap().0[3] > bottom {
            h.step(&mut app, &Step::Move(detail.into())).unwrap();
            for _ in 0..4 {
                h.step(&mut app, &Step::Wheel(-1.0)).unwrap();
                if h.scene.find(take).unwrap().0[3] <= bottom {
                    break;
                }
            }
        }
        h.screenshot(&mut app, 6, &shots().join(format!("copy-review-{w}.png"))).unwrap();
        for row in [1, 2] {
            assert!(h.scene.find(&format!("###change-set-shot-{row}-1")).is_err(), "{w}: only a clash is chosen on");
        }
        click(&mut h, &mut app, take);
        assert!(app.change_set("shot").unwrap().entries[0].take, "{w}");
        h.screenshot(&mut app, 4, &shots().join(format!("copy-taken-{w}.png"))).unwrap();
        app.dispatch(Action::Review(ReviewAction::Resolve { id: review, verdict: State::Accepted, comment: None }));
        assert_eq!(app.reviews.get(review).unwrap().state, State::Accepted, "{w}");
        assert!(app.edit_steps(true, 1)[0].contains("quicker blaster"), "{w}: Undo names it");

        app.open_page("settings").unwrap();
        h.screenshot(&mut app, 6, &shots().join(format!("copy-setting-{w}.png"))).unwrap();
        assert!(h.scene.find("##settings-assistant-copy-on").is_ok(), "{w}");
    }
}
