//! The VR page as a person works it, on the files and frames the tests hand
//! it: no game runs and no headset is there.

use super::*;
use crate::app::Action;
use crate::app::vr_desk::hold::CM_PER_UNIT;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::play::testing::Temp;
use crate::script::{Button, Step};

const TOOLS: &str = "tools-vr>";
const PAGE: &str = "screen-vr>";

pub(super) fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

pub(super) fn key(h: &mut Headless, app: &mut App, key: Key) {
    h.step(app, &Step::Key(key, 1)).unwrap();
    frames(h, app, 3);
}

pub(super) fn press(h: &mut Headless, app: &mut App, part: &str) {
    h.step(app, &Step::Click(part.to_owned(), Button::Left)).unwrap();
    frames(h, app, 3);
}

/// `test` on the page, with three weapons' files, thirty live frames of
/// which two came late, and the keyboard in the document.
pub(super) fn page(name: &str, test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let dir = Temp::new(name);
    let mut app = App::new();
    app.set_data_root(dir.0.join("data"));
    crate::api::vr_desk::test_setup(&mut app, &dir.0);
    app.vr_desk.discard();
    app.dispatch(Action::OpenEngineVr);
    frames(&mut h, &mut app, 4);
    press(&mut h, &mut app, "win:screen-vr@300,300");
    test(&mut h, &mut app);
}

#[test]
fn the_page_stands_with_its_panes_and_no_game() {
    page("vr-page", |h, app| {
        for part in ["win:screen-vr", "win:pane-vr-headset", "win:pane-vr-comfort"] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        assert!(h.scene.find(&format!("{TOOLS}##vr-start")).is_ok(), "a test can be started");
        assert!(h.scene.find(&format!("{TOOLS}##vr-stop")).is_err(), "nothing runs to stop");
        assert!(h.scene.find("pane-vr-headset>###vr-scene-choose").is_ok());
        assert!(h.scene.find("pane-vr-comfort>###vr-dial-lift_cm-name").is_ok());
        press(h, app, &format!("{TOOLS}##vr-stream"));
        assert!(!h.studio.play.play.vr.on(), "no stream without a game");
        press(h, app, "screen-vr>###vr-look-none");
        assert!(app.home_front(), "the empty preview leads to the level list");
    });
}

/// The one Devices has is the one the pane names, and its page is a press
/// away. One that comes moves nothing.
#[test]
fn the_headset_is_the_one_that_is_here_and_its_page_is_a_press_away() {
    use crate::app::device_hub::stand_in::{board, give};
    use crate::app::shell::{LinkPage, Page};
    page("vr-headset", |h, app| {
        const PAGE_OF_IT: &str = "pane-vr-headset>##vr-its-page";
        let check = |h: &Headless| h.scene.find("pane-vr-headset>###vr-check").unwrap().0;
        assert!(app.devices.headset().is_none(), "none is found");
        let before = check(h);
        give(app, board());
        frames(h, app, 3);
        assert_eq!(app.devices.headset().map(|d| d.id.as_str()), Some("quest"), "not the one asleep");
        assert_eq!(check(h), before);
        app.devices.picked = Some("quest-2".into());
        assert_eq!(app.devices.headset().map(|d| d.id.as_str()), Some("quest-2"), "one picked is the one");
        app.devices.picked = Some("tv".into());
        assert_eq!(app.devices.headset().map(|d| d.id.as_str()), Some("quest"), "a television is no headset");
        press(h, app, PAGE_OF_IT);
        assert_eq!(app.devices.picked.as_deref(), Some("quest"));
        assert_eq!(app.front_page(), Page::Link(LinkPage::Devices));
    });
}

/// What the game refuses is said in a place of its own, and what the
/// headset says of itself fills lines that are there already.
#[test]
fn what_the_game_says_moves_nothing_under_it() {
    page("vr-still", |h, app| {
        let find = |h: &Headless, parts: &[&str]| parts.iter().map(|part| h.scene.find(part).unwrap().0).collect::<Vec<_>>();
        let headset = ["pane-vr-headset>###vr-check", "pane-vr-headset>###vr-scene", "pane-vr-headset>###vr-apps"];
        let before = find(h, &headset);
        h.studio.play.play.vr.usb = "Looked on USB".into();
        frames(h, app, 2);
        assert_eq!(find(h, &headset), before);

        key(h, app, Key::Key4);
        let strip = [&*format!("{PAGE}##vr-gaps")];
        let before = find(h, &strip);
        app.vr_desk.trouble = Some("The game takes no stream now".into());
        frames(h, app, 2);
        assert!(h.scene.find(&format!("{PAGE}###vr-trouble")).is_ok());
        assert_eq!(find(h, &strip), before);
    });
}

#[test]
fn the_views_have_keys_and_bring_their_panes() {
    page("vr-views", |h, app| {
        key(h, app, Key::Key2);
        assert_eq!(app.vr_desk.view, View::Weapons);
        assert!(h.scene.find("win:pane-vr-hold").is_ok() && h.scene.find("win:pane-vr-weapons").is_ok());
        assert!(h.scene.find("pane-vr-hold>###vr-ways-1").is_ok());
        assert!(h.scene.find("win:pane-vr-grip").is_ok());
        assert!(h.scene.find("pane-vr-weapons>###vr-fact-connection").is_ok());
        assert!(h.scene.find("pane-vr-weapons>###vr-check").is_ok());
        assert!(h.scene.find("pane-vr-hold>###vr-position-0").is_ok());
        assert!(h.scene.find("pane-vr-hold>###vr-dial-hud_width_deg-name").is_ok());
        assert!(h.scene.find("pane-vr-hold>###vr-fact-hand-confirmed").is_ok());
        key(h, app, Key::Key3);
        assert_eq!(app.vr_desk.view, View::Controls);
        assert!(h.scene.find("win:pane-vr-controls").is_ok());
        key(h, app, Key::Key4);
        assert_eq!(app.vr_desk.view, View::Speed);
        assert!(h.scene.find("win:pane-vr-late").is_ok());
        assert!(h.scene.find("pane-vr-kept>###vr-check").is_ok());
        assert!(h.scene.find("pane-vr-kept>###vr-ask-seconds-name").is_ok());
        assert!(h.scene.find("pane-vr-kept>###vr-ask-refresh-name").is_err());
        press(h, app, "pane-vr-kept>###vr-simulation");
        assert!(h.scene.find("pane-vr-kept>###vr-ask-refresh-name").is_ok());
        assert!(h.scene.find(&format!("{PAGE}##vr-gaps")).is_ok());
        press(h, app, &format!("{TOOLS}###vr-view-0"));
        assert_eq!((app.vr_desk.view, app.vr_desk.see), (View::Look, See::Here), "it needs no game");
        key(h, app, Key::E);
        assert_eq!(app.vr_desk.see, See::ALL[1]);
    });
}

#[test]
fn look_has_its_own_keys_and_no_game_is_asked_for() {
    page("vr-look-keys", |h, app| {
        let wear = |app: &App| app.vr_desk.wear;
        let was = wear(app);
        key(h, app, Key::N);
        assert_eq!(wear(app).shows, Shows::Menu);
        key(h, app, Key::O);
        key(h, app, Key::H);
        assert_eq!((wear(app).both, wear(app).hud), (!was.both, !was.hud));
        key(h, app, Key::J);
        assert!(wear(app).head_m < 0.0, "seated");
        key(h, app, Key::C);
        assert_eq!(wear(app).head_m, 0.0, "a centred head is a standing player's");
        key(h, app, Key::U);
        assert!(wear(app).feet.is_none(), "no level is open to stand in");
        assert!(!app.vr_desk.dirty() && !h.studio.play.play.is_paired());
    });
}

#[test]
fn pointing_links_to_headset_without_changing_tuning() {
    page("vr-pointing", |h, app| {
        let before = app.vr_desk.tuning;
        app.frame.panes.edit("vr").show("placed", Place::Right);
        frames(h, app, 3);
        let id = "pane-vr-placed>###vr-dial-trigger_press-name";
        assert!(h.scene.find(id).is_err());
        press(h, app, "pane-vr-placed>###vr-pointing");
        assert_eq!(app.vr_desk.tuning, before);
        assert!(h.scene.find(id).is_ok());
        assert!(h.scene.find("###vr-dial-cursor_deg-name").is_err());
        press(h, app, "pane-vr-placed>###vr-pointer-size");
        assert_eq!(app.front_page(), Page::Link(LinkPage::Controls));
        assert_eq!(app.controls.view, crate::app::controls::View::Headset);
        assert!(h.scene.find("win:screen-controls").is_ok());
        assert_eq!(app.vr_desk.tuning, before);
    });
}

#[test]
fn a_starting_set_is_a_step_and_shows_as_not_saved() {
    page("vr-starts", |h, app| {
        let y = |id| h.scene.find(&format!("pane-vr-comfort>###vr-from-{id}")).unwrap().0[1];
        assert_eq!(y("shipped"), y("quick"), "all four presets fit the standard pane");
        press(h, app, "pane-vr-comfort>###vr-from-seated");
        press(h, app, "pane-vr-comfort>###vr-from-seated");
        assert_eq!(app.vr_desk.unsaved(), ["comfort, menus and HUD"]);
        assert_eq!(app.vr_desk.step(true).as_deref(), Some("Start from Seated"));
        assert!(!app.vr_desk.dirty());
    });
}

#[test]
fn speed_can_open_saved_frames_before_starting_a_game() {
    page("vr-open-latest", |h, app| {
        app.vr_desk.frames.follow(Some(2));
        app.vr_desk.frames.follow(None);
        key(h, app, Key::Key4);
        press(h, app, "screen-vr>###vr-no-frames");
        assert_eq!(app.vr_desk.frames.shown, Shown::Kept("1".into()));
        assert!(h.scene.find("screen-vr>##vr-gaps").is_ok());
        assert!(!h.studio.play.play.is_paired());
    });
}

#[test]
fn the_two_fitting_views_share_the_desk_pose_without_a_headset() {
    page("vr-fitting", |h, app| {
        press(h, app, &format!("{TOOLS}###vr-view-1"));
        let pose = app.vr_desk.wear.hands;
        press(h, app, "screen-vr>###vr-fit-hands");
        assert_eq!(app.vr_desk.wear.hands, pose);
        key(h, app, Key::K);
        assert!(h.scene.find("screen-vr>##vr-fit-desk").is_ok());
        key(h, app, Key::J);
        assert!(app.vr_desk.wear.head_m < -0.2);
        let hud = app.vr_desk.wear.hud;
        press(h, app, "screen-vr>###vr-desk-hud");
        assert_ne!(app.vr_desk.wear.hud, hud);
        key(h, app, Key::I);
        assert_eq!(app.vr_desk.wear.hud, hud);
        key(h, app, Key::N);
        assert_eq!(app.vr_desk.wear.shows, Shows::Menu);
        key(h, app, Key::Key1);
        assert_eq!(app.vr_desk.view, View::Look);
        assert_eq!(app.vr_desk.wear.shows, Shows::Menu);
        assert!(h.scene.find("win:pane-vr-grip").is_err());
    });
}

#[test]
fn a_point_is_picked_and_moved_with_the_keys_as_one_step_each() {
    page("vr-hold-keys", |h, app| {
        key(h, app, Key::Key2);
        press(h, app, "win:pane-vr-grip@120,90");
        assert_eq!(app.vr_desk.hold.weapon.as_deref(), Some("battle_rifle"));
        let at = |app: &App, p: Point| p.at(app.vr_desk.hold.docs().unwrap()).unwrap();
        let was = at(app, Point::Hand);
        key(h, app, Key::RightArrow);
        let now = at(app, Point::Hand);
        assert!((now[0] - was[0] - 0.5 / CM_PER_UNIT).abs() < 1e-6, "{was:?} {now:?}");
        assert_eq!(now[1..], was[1..]);
        assert_eq!(app.vr_desk.unsaved(), ["Battle rifle's hold"]);
        assert_eq!(app.vr_desk.step(true).as_deref(), Some("Move right hand"));
        assert_eq!(at(app, Point::Hand), was);

        key(h, app, Key::P);
        assert_eq!(app.vr_desk.hold.point, Point::Support);
        key(h, app, Key::UpArrow);
        press(h, app, "pane-vr-hold>###vr-ways-0");
        assert!(!app.vr_desk.hold.docs().unwrap().two_hands());
        assert_eq!(app.vr_desk.hold.point, Point::Hand, "the left hand is gone, and so is its point");
        assert_eq!(app.vr_desk.step(true).as_deref(), Some("Hold it in one hand"));
        assert_eq!(app.vr_desk.step(true).as_deref(), Some("Move left hand"));
        assert!(!app.vr_desk.dirty());

        key(h, app, Key::W);
        assert_eq!(app.vr_desk.hold.weapon.as_deref(), Some("smg"));
        press(h, app, "pane-vr-hold>###vr-ways-1");
        assert!(!app.vr_desk.hold.docs().unwrap().two_hands(), "with no gun read, where the left hand goes is not known");
    });
}

#[test]
fn the_late_ones_are_gone_through_and_let_go() {
    page("vr-late", |h, app| {
        key(h, app, Key::Key4);
        press(h, app, "win:screen-vr@300,300");
        key(h, app, Key::Escape);
        key(h, app, Key::Period);
        assert_eq!(app.vr_desk.frames.picked, Some(10), "the encoder's");
        assert!(app.vr_desk.frames.held(), "a frame looked at does not run away");
        assert!(h.scene.find(&format!("{PAGE}##vr-frame-ruler")).is_ok(), "where its time went");
        key(h, app, Key::Period);
        assert_eq!(app.vr_desk.frames.picked, Some(21), "the headset's");
        key(h, app, Key::LeftArrow);
        assert_eq!(app.vr_desk.frames.picked, Some(19), "20 was never seen");
        press(h, app, "pane-vr-late>###vr-late-10");
        assert_eq!(app.vr_desk.frames.picked, Some(10));
        key(h, app, Key::Escape);
        assert_eq!(app.vr_desk.frames.picked, None);
        assert!(h.scene.find(&format!("{PAGE}##vr-frame-ruler")).is_err());
    });
}

#[test]
fn the_held_frame_and_measurement_return_on_undo() {
    page("vr-undo-measurement", |h, app| {
        key(h, app, Key::Key4);
        let id = "pane-vr-kept>###vr-run-1";
        press(h, app, id);
        press(h, app, "pane-vr-late>###vr-late-10");
        assert_eq!(app.vr_desk.frames.picked, Some(10));
        h.step(app, &Step::Click(id.into(), Button::Right)).unwrap();
        frames(h, app, 2);
        press(h, app, "###menu-vr-run-delete");
        assert!(app.vr_desk.frames.runs.entry("1").is_none());
        assert!(h.scene.find(id).is_err());
        press(h, app, "tools-vr>##vr-undo-measurement");
        assert_eq!(app.vr_desk.frames.shown, Shown::Kept("1".into()));
        assert_eq!(app.vr_desk.frames.picked, Some(10));
        assert!(app.vr_desk.frames.runs.entry("1").unwrap().path.is_file());
        assert!(h.scene.find(id).is_ok());
        assert!(h.scene.find("screen-vr>##vr-frame-ruler").is_ok());
    });
}

#[test]
fn a_comfort_preset_leaves_the_fixed_rows_in_place() {
    page("vr-speed-comfort", |h, app| {
        key(h, app, Key::Key4);
        let centre = app.vr_desk.centre_ppd();
        press(h, app, "pane-vr-comfort>###vr-from-quick");
        assert_eq!(app.vr_desk.centre_ppd(), centre);
        assert!(app.vr_desk.can_undo());
        for part in ["forward", "turn", "arms", "centre"] {
            assert!(h.scene.find(&format!("pane-vr-comfort>###vr-fixed-{part}")).is_ok());
        }
        assert!(h.scene.find("pane-vr-comfort>###vr-dial-walk_by").is_err());
        assert!(h.scene.find("win:pane-vr-late").is_ok());
    });
}

#[test]
fn frames_are_kept_and_held_against() {
    page("vr-keep", |h, app| {
        key(h, app, Key::Key4);
        press(h, app, "win:screen-vr@300,300");
        key(h, app, Key::K);
        let Shown::Kept(first) = app.vr_desk.frames.shown.clone() else { panic!("what was kept is shown") };
        key(h, app, Key::A);
        assert_eq!(app.vr_desk.frames.against.as_deref(), Some("1"), "the earlier stand-in measurement");
        key(h, app, Key::A);
        assert!(app.vr_desk.frames.against.is_none());
        app.vr_desk.frames.show(Shown::Live);
        frames(h, app, 2);
        press(h, app, "win:screen-vr@300,300");
        key(h, app, Key::A);
        assert_eq!(app.vr_desk.frames.against, Some(first));
        assert!(h.scene.find(&format!("{PAGE}##vr-compare-saved")).is_ok());
        key(h, app, Key::A);
        assert_eq!(app.vr_desk.frames.against, None);
    });
}

#[test]
fn the_hands_fit_a_hold_only_with_a_game_and_say_what_they_do() {
    page("vr-worn-key", |h, app| {
        key(h, app, Key::Key2);
        key(h, app, Key::H);
        assert!(!app.vr_desk.fitting.on, "there is no game to do it in");
        assert!(h.scene.find(&format!("{TOOLS}###vr-worn")).is_ok());
    });
}

#[test]
fn no_two_keys_of_a_view_do_two_things() {
    for (n, (key, only, _)) in KEYS.iter().enumerate() {
        for (other, o, _) in &KEYS[n + 1..] {
            let meet = only.is_none() || o.is_none() || only == o;
            assert!(!(meet && key == other), "{key:?}");
        }
    }
}

#[test]
fn going_between_the_views_moves_none_of_the_games_tools() {
    use crate::ui::screens::steady::{Sides, hold};
    page("vr-steady", |h, app| {
        hold(h, app, &Sides { window: "tools-vr", switch: "vr-view", count: 4, shared: &["##vr-start", "##vr-stream"], last: None });
    });
}
