//! The Clip screen as a person works it, over the invented two-bone body of
//! `anim.*`'s own tests: what stands in it, and what a press and a key do.

use dear_imgui_rs::Key;

use super::*;
use crate::api::anim::tests::anim_map;
use crate::app::{Action, Doc, tag_tests};
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button, Step};

const ARM: usize = 1;

fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.to_owned(), Button::Left)).unwrap();
    frames(h, app, 3);
}

fn key(h: &mut Headless, app: &mut App, key: Key) {
    h.step(app, &Step::Key(key, 1)).unwrap();
    frames(h, app, 3);
}

/// `test` on the page of the invented graph.
fn page(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = Temp::new(name);
    let (mut app, ..) = tag_tests::app_with_registry(&dir.0, anim_map(true), tags::registry::Registry::builtin());
    let tag = app.shown_tags().tags().iter().find(|t| t.group.0 == *b"jmad").expect("the invented graph").id;
    app.dispatch(Action::SetAllowGrowth(true));
    app.dispatch(Action::OpenDoc(Doc::Tag(tag)));
    frames(&mut h, &mut app, 4);
    assert!(app.clip_in_front(), "a graph opens on its clips");
    test(&mut h, &mut app);
}

fn showing(app: &mut App) -> Showing {
    app.clip_showing().expect("a clip is shown")
}

fn keyed(app: &mut App) -> BTreeSet<usize> {
    let s = showing(app);
    keyed_here(app, &s)
}

#[test]
fn the_page_has_its_picture_its_tracks_and_its_panes() {
    page("clip-parts", |h, _app| {
        for part in [
            "win:screen-clip",
            "win:pane-clip-bones",
            "win:pane-clip-timeline",
            "win:pane-clip-properties",
            "tools-clip>##clip-key-here",
            "tools-clip>##clip-both",
            "pane-clip-timeline>##clip-play",
            "pane-clip-timeline>##clip-only",
        ] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
    });
}

#[test]
fn a_new_clip_asks_how_it_starts_until_he_is_keyed() {
    page("clip-start", |h, app| {
        act(app, &clips::new());
        frames(h, app, 3);
        let card = "screen-clip>##clip-start-pose";
        assert!(h.scene.find(card).is_ok(), "the cards are up");
        let s = showing(app);
        assert!(nothing_keyed(app, &s));
        press(h, app, card);
        assert!(h.scene.find(card).is_err(), "and go, to pose him");
        key(h, app, Key::K);
        assert!(!keyed(app).is_empty(), "K keys the whole body");
    });
}

#[test]
fn the_keys_are_the_buttons() {
    page("clip-keys", |h, app| {
        press(h, app, "tools-clip>##clip-both");
        assert!(app.anim.bench.hands.mirror);
        for (typed, tool) in [(Key::Q, Does::Pick), (Key::W, Does::Move), (Key::R, Does::Size), (Key::E, Does::Turn)] {
            key(h, app, typed);
            assert_eq!(app.anim.bench.hands.tool, tool, "{typed:?}");
        }
        let was = app.anim.bench.hands;
        for typed in [Key::A, Key::G, Key::H] {
            key(h, app, typed);
        }
        let now = app.anim.bench.hands;
        assert_eq!([now.key_as_i_go, now.hold, now.bones], [!was.key_as_i_go, !was.hold, !was.bones]);
        for lit in [false, true] {
            key(h, app, Key::Z);
            assert_eq!(app.lit(), lit);
        }
        key(h, app, Key::End);
        assert_eq!(app.anim.bench.frame(), 2, "three frames");
        key(h, app, Key::Home);
        assert_eq!(app.anim.bench.frame(), 0);
    });
}

#[test]
fn a_bone_picked_in_the_tree_is_picked_everywhere() {
    page("clip-pick", |h, app| {
        press(h, app, &format!("pane-clip-bones>arm###clip-bone-{ARM}"));
        assert_eq!((app.anim.bench.lead, app.anim.bench.bones.len()), (Some(ARM), 1));
        for part in ["clip-turn-row", "clip-between"] {
            assert!(h.scene.find(&format!("pane-clip-properties>###{part}")).is_ok(), "{part}");
        }
        key(h, app, Key::Escape);
        assert_eq!(app.anim.bench.lead, None, "Escape lets go of it");
    });
}

#[test]
fn the_part_that_repeats_goes_round_to_its_own_start() {
    let mut app = App::new();
    app.anim.bench.range = Some([10, 20]);
    app.anim.bench.head.scrub(19.5, 60);
    app.anim.bench.head.toggle(60);
    advance(&mut app, 1.0 / 30.0, 60);
    let at = app.anim.bench.head.frame;
    assert!((10.0..12.0).contains(&at), "{at}");
    app.anim.bench.head.frame = 30.0;
    advance(&mut app, 1.0 / 30.0, 60);
    assert_eq!(app.anim.bench.head.frame, 31.0, "past it, it plays on");
}
