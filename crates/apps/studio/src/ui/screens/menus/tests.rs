//! The page as a person works it: the list, the pictures, the bar everything
//! is drawn by and the three views, and what a press on each does.

use super::*;
use crate::app::menus::Size;
use crate::app::menus::moments::Moment;
use crate::app::screen_kit::ui_kit::input::Input;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button, Step};
use dear_imgui_rs::Key;

/// One of ours with more states than one.
const OURS: &str = "signin-code";

pub(in crate::ui::screens) fn frames(h: &mut Headless, app: &mut App, count: usize) {
    for _ in 0..count {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

pub(in crate::ui::screens) fn press(h: &mut Headless, app: &mut App, part: &str, button: Button) {
    h.step(app, &Step::Click(part.to_owned(), button)).unwrap_or_else(|e| panic!("{part}: {e}"));
    frames(h, app, 3);
}

/// `test` on the page, with no disc.
pub(in crate::ui::screens) fn page(test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let mut app = App::new();
    app.ui_screens.edit.ours.set_checkout(None);
    app.open_page("ui").unwrap();
    frames(&mut h, &mut app, 4);
    test(&mut h, &mut app);
}

fn find(h: &mut Headless, app: &mut App, words: &str) {
    press(h, app, "pane-menus-screens>##menus-find", Button::Left);
    h.step(app, &Step::Type(words.into())).unwrap();
    frames(h, app, 3);
}

fn picked(app: &App) -> Option<(&str, &str)> {
    match app.ui_screens.pick.as_ref()? {
        Pick::Native { screen, state } => Some((screen, state)),
        Pick::Retail { .. } => None,
    }
}

fn pick(app: &mut App, name: &str) {
    app.dispatch(Action::Menus(MenusAction::Pick(Front::Ours(name.to_owned()))));
}

#[test]
fn the_page_has_one_large_and_everything_round_it() {
    page(|h, app| {
        assert!(app.menus_picked().is_some(), "the first one a player meets");
        for part in [
            "tools-menus>##menus-view-0",
            "tools-menus>##ui-new",
            "screen-menus>##menus-size",
            "pane-menus-screens>###menus-place-main-menu",
            "pane-menus-screens>###menus-place-hud",
            "win:pane-menus-properties",
        ] {
            assert!(h.scene.find(part).is_ok(), "{part}");
        }
        assert!(h.scene.items.iter().any(|i| i.label.contains("###menus-plate-")), "the others of its place");
        assert_eq!(app.doc_title(Doc::Ui), "Menus and HUD");
    });
}

#[test]
fn a_press_shows_a_screen_large_and_a_double_press_opens_it() {
    page(|h, app| {
        find(h, app, OURS);
        let row = format!("pane-menus-screens>###menus-pick-{OURS}");
        press(h, app, &row, Button::Left);
        assert_eq!(picked(app).unwrap().0, OURS);
        assert_eq!(app.menus_view(), View::Screens, "one press only picks it");

        press(h, app, "pane-menus-properties>###ui-state-1", Button::Left);
        let state = picked(app).unwrap().1.to_owned();
        assert_eq!(app.ui_screens.states().0[1].as_deref(), Some(state.as_str()));

        press(h, app, &row, Button::Double);
        assert_eq!(app.menus_open(), Some(Front::Ours(OURS.into())), "it is open");
        assert_eq!(picked(app).unwrap(), (OURS, state.as_str()), "in the state it was picked in");

        press(h, app, "tools-menus>##menus-view-1", Button::Left);
        assert_eq!(app.menus_view(), View::Screens);
        assert_eq!(app.menus_picked(), Some(Front::Ours(OURS.into())), "it is still the one picked");
    });
}

#[test]
fn showing_every_screen_opens_the_group_in_place() {
    page(|h, app| {
        app.ui_screens.made.extend((0..22).map(|n| format!("test-menu-{n}")));
        frames(h, app, 4);
        let count = |h: &Headless| h.scene.items.iter().filter(|item| item.label.contains("###menus-pick-")).count();
        let first = count(h);
        let on = app.menus_picked();
        press(h, app, "pane-menus-screens>###menus-all-main-menu", Button::Left);
        assert_eq!(app.menus_picked(), on);
        assert!(count(h) > first);
        find(h, app, "test-menu-21");
        assert!(h.scene.find("###menus-pick-test-menu-21").is_ok());
    });
}

#[test]
fn a_search_with_nothing_offers_the_way_back() {
    page(|h, app| {
        find(h, app, "no such screen");
        // The HUDs are read once their place is open, so it stands.
        press(h, app, "pane-menus-screens>##menus-find", Button::Left);
        h.step(app, &Step::Key(Key::Escape, 1)).unwrap();
        frames(h, app, 3);
        assert!(h.scene.items.iter().any(|i| i.label.contains("###menus-pick-")), "every screen is listed again");
    });
}

#[test]
fn the_size_and_the_words_are_kept_from_one_screen_to_the_next() {
    page(|h, app| {
        for field in ["##menus-size", "##menus-language", "##menus-players", "##menus-ids-0", "##menus-ids-1"] {
            assert!(h.scene.find(field).is_ok(), "{field} in Preview settings");
        }
        press(h, app, "##menus-size", Button::Left);
        press(h, app, "###menu-menus-size-21:9", Button::Left);
        assert_eq!(app.menus.size, Size::Wide);
        press(h, app, "screen-menus>##menus-ids-1", Button::Left);
        assert!(app.menus.ids);
        pick(app, OURS);
        frames(h, app, 3);
        assert_eq!((app.menus.size, app.menus.ids), (Size::Wide, true));
        app.dispatch(Action::Menus(MenusAction::View(View::Design)));
        frames(h, app, 3);
        assert!(h.scene.find("screen-menus>##menus-size").is_ok(), "the same bar is over it");
        assert_eq!(app.menus.size, Size::Wide);
    });
}

#[test]
fn the_page_of_the_huds_says_so_where_there_are_none() {
    page(|h, app| {
        app.open_page("hud").unwrap();
        frames(h, app, 4);
        assert_eq!(app.menus_view(), View::Screens);
        assert!(h.scene.find("win:screen-menus").is_ok());
        assert!(app.menus_open().is_none(), "nothing empty is open");
    });
}

#[test]
fn it_plays_and_another_pick_stands_still() {
    page(|h, app| {
        pick(app, "kit.choices");
        frames(h, app, 3);
        let rest = app.ui_screens.shot().unwrap().rev;
        press(h, app, "pane-menus-timeline>##ui-round", Button::Left);
        // Why the window goes on drawing, once the small pictures are there.
        let moves = |h: &mut Headless, app: &mut App| {
            for _ in 0..600 {
                if h.studio.busy() != Some("menus") {
                    break;
                }
                frames(h, app, 1);
            }
            h.studio.busy()
        };
        assert_ne!(moves(h, app), Some("menus-moment"), "nothing moves until it is played");
        press(h, app, "pane-menus-timeline>##ui-play", Button::Left);
        assert_eq!(moves(h, app), Some("menus-moment"), "it moves");
        assert!(app.menus.play.on && app.menus.play.shows);
        assert_eq!(app.ui_screens.shot().unwrap().rev, rest, "the picture at rest is left alone");
        pick(app, OURS);
        frames(h, app, 3);
        assert!(!matches!(moves(h, app), Some("menus-moment" | "menus")), "the next one waits to be played");
    });
}

#[test]
fn another_moment_is_picked_and_rest_is_one_press_away() {
    page(|h, app| {
        pick(app, "kit.choices");
        frames(h, app, 3);
        app.menus.play.pick(Moment::Close);
        app.menus.play.hold(0.1);
        frames(h, app, 2);
        assert!(h.scene.items.iter().any(|i| i.label.starts_with("100 of ") && i.label.ends_with(" ms###menus-time")));
        assert!(timeline::ticks(app, &Front::Ours("kit.choices".into())).unwrap().starts_with("3 of "));
        assert!(h.scene.find("Timing set by the kit###menus-fixed").is_ok());
        assert!(h.studio.busy() != Some("menus-moment"), "it is held");
        press(h, app, "pane-menus-timeline>##ui-rest", Button::Left);
        assert!(!app.menus.play.shows);
        assert!(h.scene.items.iter().any(|i| i.label.ends_with(" ms###menus-time")));
        assert!(!timeline::ticks(app, &Front::Ours("kit.choices".into())).unwrap().contains(" of "));
        let motion = app.menus_motion(&Front::Ours("kit.choices".into())).unwrap();
        assert!(motion.fixed.is_some() && motion.length > 0.0, "the kit's code has its times");
        assert!(motion.lines.iter().any(|l| l.id == "pane"), "{:?}", motion.lines);
    });
}

/// Draws until the walk has come to the next screen: two seconds at most, and
/// no longer than it takes, for a frame may take a second where there is no
/// graphics card.
fn walked(h: &mut Headless, app: &mut App) {
    assert!(app.menus.walk.going(), "the press leads to another screen: {}", app.menus.walk.said);
    for _ in 0..120 {
        frames(h, app, 1);
        if !app.menus.walk.going() {
            // The one that came is drawn as it opens.
            return frames(h, app, 3);
        }
    }
    panic!("the screen before is still closing after 120 frames");
}

#[test]
fn the_menus_are_gone_through_with_the_keys() {
    page(|h, app| {
        pick(app, "kit.choices");
        frames(h, app, 3);
        press(h, app, "screen-menus>##menus-walk", Button::Left);
        assert!(app.menus.walk.on);
        app.dispatch(Action::Menus(MenusAction::Take(Front::Ours(OURS.into()))));
        walked(h, app);
        assert_eq!(app.menus_picked(), Some(Front::Ours(OURS.into())), "the first one closes, and the next is there");
        app.dispatch(Action::Menus(MenusAction::Press(Input::B)));
        walked(h, app);
        assert_eq!(app.menus_picked(), Some(Front::Ours("kit.choices".into())), "and back");
        press(h, app, "screen-menus>##menus-walk-end", Button::Left);
        assert!(!app.menus.walk.on);
        assert_eq!(app.menus_picked(), Some(Front::Ours("kit.choices".into())), "it stays where the walk ended");
    });
}

/// A screen of ours open in Design.
fn design(test: impl FnOnce(&mut Headless, &mut App, Front)) {
    page(|h, app| {
        pick(app, "kit.example");
        app.dispatch(Action::Menus(MenusAction::View(View::Design)));
        frames(h, app, 4);
        test(h, app, Front::Ours("kit.example".into()));
    });
}

#[test]
fn it_is_measured_by_its_button_and_by_a_key() {
    design(|h, app, front| {
        press(h, app, "tools-menus>##hud-measure", Button::Left);
        assert!(app.menus.measure);
        app.dispatch(App::piece_pick(&front, Some("title")));
        frames(h, app, 3);
        assert!(h.scene.items.iter().any(|i| i.label.contains("hud-margin-0")), "its margins are numbers");
        press(h, app, "tools-menus>##hud-measure", Button::Left);
        assert!(!app.menus.measure);
    });
}

#[test]
fn a_margin_moves_the_piece() {
    design(|_, app, front| {
        use crate::app::menus::measure;
        let at = |app: &mut App| app.pieces(&front).unwrap().iter().find(|p| p.id == "description").unwrap().clone();
        let was = at(app);
        let gap = measure::gaps(was.at, &[], None, measure::SCREEN)[0];
        let put = app.piece_put(&front, &was, measure::margin(was.at, &gap, gap.px + 10.0), None, false).unwrap();
        app.dispatch(put);
        assert_eq!(at(app).at[0], was.at[0] + 10.0);
        assert_eq!(at(app).at[2], was.at[2] + 10.0, "it keeps its size");
    });
}

#[test]
fn the_layers_come_apart_and_the_pieces_are_listed_by_them() {
    design(|h, app, front| {
        press(h, app, "tools-menus>##hud-apart", Button::Left);
        assert!(app.menus.apart && app.menus.by_layer);
        let stack = app.menus_stack(&front).unwrap();
        assert!(stack.sheets > 1);
        assert!(h.scene.items.iter().any(|i| i.label.contains("hud-piece-title")), "every piece is listed");
        press(h, app, "tools-menus>##hud-apart", Button::Left);
        assert!(!app.menus.apart);
    });
}

#[test]
fn a_piece_dragged_off_the_screen_is_marked_and_mended() {
    design(|h, app, front| {
        let description = app.pieces(&front).unwrap().iter().find(|p| p.id == "description").unwrap().clone();
        let wide = description.at[2] - description.at[0];
        let off = [-wide * 0.5, description.at[1], wide * 0.5, description.at[3]];
        let put = app.piece_put(&front, &description, off, None, false).unwrap();
        app.dispatch(put);
        frames(h, app, 3);
        let faults: Vec<_> = app.piece_checks(&front).into_iter().filter(|c| c.marked() && c.pieces.iter().any(|id| id == "description")).collect();
        assert!(!faults.is_empty(), "it is off the screen");
        let mend = faults.iter().flat_map(|c| &c.mends).next().expect("a way to put it right").clone();
        app.dispatch(Action::Menus(MenusAction::Mend(front.clone(), mend.fix)));
        frames(h, app, 3);
        let left = app.piece_checks(&front).into_iter().filter(|c| c.marked() && c.kind == faults[0].kind && c.pieces == faults[0].pieces).count();
        assert_eq!(left, 0, "{faults:?}");
    });
}

fn kit(h: &mut Headless, app: &mut App, tab: Tab, name: &str) {
    app.menus.kit = Some(Ask { tab, name: Some(name.to_owned()) });
    // It is laid out, brought in front, and its picture drawn.
    frames(h, app, 12);
}

fn view_of(app: &mut App, name: &str) -> (Option<String>, usize) {
    let doc = app.ui_screens.edit.ours.doc(name).unwrap();
    (doc.view.clone(), doc.options.len())
}

#[test]
fn the_kit_puts_a_screen_on_a_view_and_its_options_are_among_its_values() {
    page(|h, app| {
        pick(app, "layout.list");
        app.dispatch(Action::Menus(MenusAction::View(View::Design)));
        kit(h, app, Tab::Views, "list");
        assert!(h.scene.find("pane-menus-design-kit>###menus-kit-view-list").is_ok());
        assert!(app.ui_screens.sample("list", &Default::default()).is_some(), "it is drawn once it is in sight");
        assert!(h.scene.items.iter().any(|i| i.label.contains("kit-open-place")), "with no piece picked its options are its values");
        app.dispatch(Action::UiEdit(crate::app::ui_screens::edit::EditAction::SetOption { name: "place".into(), value: Some("left".into()) }));
        frames(h, app, 3);
        press(h, app, "pane-menus-design-kit>###menus-kit-use-view", Button::Left);
        assert_eq!(view_of(app, "layout.list"), (Some("list".to_owned()), 0), "as the view has it, with nothing tried");
        app.ui_screens.edit.ours.undo().unwrap();
        assert_eq!(view_of(app, "layout.list").1, 1, "it was one step");
    });
}

#[test]
fn an_icon_is_found_by_its_name_and_says_where_it_goes() {
    page(|h, app| {
        pick(app, "clankers");
        frames(h, app, 3);
        kit(h, app, Tab::Icons, "crown");
        assert!(h.scene.find("pane-menus-kit>##menus-kit-icon-crown").is_ok(), "it is in sight");
        press(h, app, "pane-menus-kit>###menus-kit-use-icon", Button::Left);
        let icon = app.ui_screens.edit.ours.doc("clankers").unwrap().settings.clone().unwrap().icon;
        assert_eq!(icon.as_deref(), Some("crown"));
        press(h, app, "pane-menus-kit>##menus-kit-icon", Button::Left);
        h.step(app, &Step::Type("no such icon".into())).unwrap();
        frames(h, app, 3);
        press(h, app, "pane-menus-kit>###menus-kit-no-icon", Button::Left);
        assert!(h.scene.items.iter().any(|i| i.label.contains("##menus-kit-icon-")), "every icon is listed again");
    });
}

fn parts_on(app: &mut App, name: &str) -> usize {
    app.ui_screens.edit.ours.doc(name).unwrap().parts.len()
}

#[test]
fn a_dialog_caption_can_be_resized_and_removed_without_moving_the_help() {
    use crate::app::ui_screens::edit::EditAction;
    page(|h, app| {
        let front = Front::Ours("variant-quick".into());
        pick(app, "variant-quick");
        app.dispatch(Action::Menus(MenusAction::View(View::Design)));
        kit(h, app, Tab::Parts, "caption");
        press(h, app, "pane-menus-design-kit>###menus-kit-put-part", Button::Left);
        assert_eq!(app.piece_picked(&front).as_deref(), Some("caption"));
        let pieces = app.pieces(&front).unwrap();
        let caption = pieces.iter().find(|p| p.id == "caption").unwrap();
        let help = pieces.iter().find(|p| p.id == "description").unwrap();
        assert!(caption.keeps.is_none() && caption.stays.is_none() && help.stays.is_some());
        let put = app.piece_put(&front, caption, [76.0, 320.0, 300.0, 344.0], None, false).unwrap();
        app.dispatch(put);
        app.dispatch(Action::UiEdit(EditAction::SetText { id: "caption".into(), text: "Host only".into() }));
        frames(h, app, 4);
        let doc = app.ui_screens.edit.ours.doc("variant-quick").unwrap();
        assert_eq!(doc.widgets["caption"].size, Some([224, 24]));
        assert_eq!(doc.widgets["caption"].text.as_deref(), Some("Host only"));
        assert!(app.pieces(&front).unwrap().iter().any(|p| p.id == "description" && p.at == help.at));
        press(h, app, "##hud-delete", Button::Left);
        assert!(!app.pieces(&front).unwrap().iter().any(|p| p.id == "caption"));
        app.ui_screens.edit.ours.undo().unwrap();
        assert_eq!(app.ui_screens.edit.ours.doc("variant-quick").unwrap().widgets["caption"].text.as_deref(), Some("Host only"));
    });
}

#[test]
fn a_part_is_put_on_the_screen_picked_and_taken_off_with_delete() {
    use crate::app::screen_kit::ui_kit::views::{OptionValue, Options};
    page(|h, app| {
        pick(app, "layout.list");
        let left: Options = [("place".to_owned(), OptionValue::Choice("left".to_owned()))].into_iter().collect();
        app.dispatch(Action::UiEdit(crate::app::ui_screens::edit::EditAction::SetView { view: "list".into(), options: left }));
        app.dispatch(Action::Menus(MenusAction::View(View::Design)));
        kit(h, app, Tab::Parts, "note");
        assert!(h.scene.find("pane-menus-design-kit>###menus-kit-part-note").is_ok());
        let key = app.ui_screens.part_key("note");
        assert!(app.ui_screens.page(&key).is_some(), "it is drawn once it is in sight");
        press(h, app, "pane-menus-design-kit>###menus-kit-put-part", Button::Left);
        assert_eq!(parts_on(app, "layout.list"), 1, "{:?}", app.ui_screens.edit.last_error);
        let front = Front::Ours("layout.list".into());
        let on = app.piece_picked(&front).expect("it is picked");
        assert!(h.scene.items.iter().any(|i| i.label.contains("hud-part-show")), "its values say which part it is");
        app.dispatch(Action::UiEdit(crate::app::ui_screens::edit::EditAction::Hide { id: on }));
        frames(h, app, 3);
        assert_eq!(parts_on(app, "layout.list"), 0);
        app.ui_screens.edit.ours.undo().unwrap();
        assert_eq!(parts_on(app, "layout.list"), 1, "it was one step");
    });
}

#[test]
fn a_part_of_a_hud_is_put_on_it_from_the_kit() {
    let dir = std::env::temp_dir().join(format!("h2studio-kit-hud-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("content/ui/huds")).unwrap();
    std::fs::create_dir_all(dir.join("content/ui/screens")).unwrap();
    std::fs::write(dir.join("content/ui/package.toml"), include_str!("../../../../../../../content/ui/package.toml")).unwrap();
    let hud = "name: tried\nelements:\n  - id: tried.words\n    kind: text\n    longest: \"Words\"\n    at: {anchor: top-left, full: [10, 20]}\n";
    std::fs::write(dir.join("content/ui/huds/tried.hud.yaml"), hud).unwrap();
    page(|h, app| {
        app.ui_screens.edit.ours.set_checkout(Some(dir.clone()));
        app.dispatch(Action::Menus(MenusAction::Design(Front::Package("tried".into()))));
        kit(h, app, Tab::Parts, "meter");
        assert!(h.scene.find("pane-menus-design-kit>###menus-kit-part-meter").is_ok());
        assert!(h.scene.find("pane-menus-design-kit>###menus-kit-part-note").is_err(), "a page's parts are not a HUD's");
        assert!(app.package_huds.part_picture("meter", app.kit_fonts()).is_some(), "it is drawn once it is in sight");
        press(h, app, "pane-menus-design-kit>###menus-kit-put-part", Button::Left);
        assert_eq!(app.package_huds.all(), ["tried.meter"]);
        assert!(h.scene.items.iter().any(|i| i.label.contains("package-part-show")), "its values say which part it is");
    });
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_changed_screen_is_said_at_the_foot_and_a_press_goes_to_it() {
    page(|h, app| {
        pick(app, "kit.example");
        app.dispatch(Action::UiEdit(crate::app::ui_screens::edit::EditAction::SetText { id: "title".into(), text: "Example One".into() }));
        pick(app, "kit.choices");
        frames(h, app, 3);
        press(h, app, "##status-row>###changed", Button::Left);
        assert_eq!(picked(app).unwrap().0, "kit.example");
    });
}

#[test]
fn a_search_takes_every_word() {
    assert!(fits("Main menu", "menu main") && fits("x", " "));
    assert!(!fits("Main menu", "main lobby"));
}

#[test]
fn a_missing_hud_replaces_the_last_menu_and_offers_levels() {
    page(|h, app| {
        let mut api = crate::api::Api::new();
        app.dispatch(Action::Menus(MenusAction::Design(Front::Ours(OURS.into()))));
        frames(h, app, 4);
        let hud = r"hud:ui\hud\masterchief";
        let reply = api.call(app, "menus.set", serde_json::json!({"view":"design","screen":hud})).unwrap();
        frames(h, app, 4);
        assert_eq!(reply["screen"], hud);
        assert_eq!(reply["open"], false);
        assert!(app.menus_open().is_none());
        let front = app.menus_picked().unwrap();
        assert!(app.menus_seen(&front).unwrap().is_err());
        assert!(h.scene.find("###hud-piece-").is_err());
        press(h, app, "screen-menus>###menus-open-level", Button::Left);
        assert!(app.home_front());
    });
}

#[test]
fn unavailable_menu_previews_explain_what_to_open() {
    page(|_, app| {
        let mut api = crate::api::Api::new();
        let missing = api.call(app, "menus.set", serde_json::json!({"view":"screens","query":"pickup"})).unwrap_err();
        assert_eq!(missing.code, studio_proto::code::REFUSED);
        assert!(missing.message.contains("Open a level"));
        let camera = api.call(app, "menus.set", serde_json::json!({"backdrop":true})).unwrap_err();
        assert_eq!(camera.code, studio_proto::code::REFUSED);
        assert!(!app.board.backdrop_pending());
    });
}

#[test]
fn clearing_the_inspected_button_keeps_the_screen() {
    page(|_, app| {
        let mut api = crate::api::Api::new();
        let before = api.call(app, "menus.set", serde_json::json!({"view":"flow","screen":"ours:mods"})).unwrap();
        app.menus.flow_button = Some("row.1".into());
        let after = api.call(app, "menus.set", serde_json::json!({"button":null})).unwrap();
        assert!(after["button"].is_null());
        assert_eq!(before["screen"], after["screen"]);
    });
}

#[test]
fn changing_from_a_hud_to_a_named_screen_changes_the_picture_too() {
    page(|h, app| {
        let mut api = crate::api::Api::new();
        app.dispatch(Action::Menus(MenusAction::Design(Front::Package("tried".into()))));
        assert!(matches!(app.menus_open(), Some(Front::Package(_))));
        let reply = api.call(app, "menus.set", serde_json::json!({"view":"screens","screen":"ours:mods"})).unwrap();
        frames(h, app, 4);
        assert_eq!(reply["screen"], "ours:mods");
        assert_eq!(reply["view"], "screens");
        assert_eq!(reply["open"], false);
        assert_eq!(app.menus_picked(), Some(Front::Ours("mods".into())));
        assert_eq!(picked(app).unwrap().0, "mods");
        assert!(app.menus_seen(&Front::Ours("mods".into())).unwrap().is_ok());
        assert!(h.scene.find("pane-menus-screens>###menus-pick-mods").is_ok());
        assert!(h.scene.find("win:screen-menus").is_ok());
    });
}

#[test]
fn a_property_has_one_caption_and_a_bare_working_tick() {
    use crate::ui::kit::{form::Property, tips::Tip, tokens::size};
    use dear_imgui_rs::Condition;
    let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([400.0, 200.0], 1.0).unwrap();
    let mut values = [false; 2];
    let draw = |h: &mut Headless, values: &mut [bool; 2]| {
        h.draw(|ui| {
            ui.window("Menu switches").position([0.0; 2], Condition::Always)
                .size([390.0, 180.0], Condition::Always).build(|| {
                    for ((id, name), on) in [("ui-scene-on", "Show it"), ("state-follow", "Follow")].into_iter().zip(values) {
                        let tip = Tip::new(name, "Change the preview");
                        Property { id, tip, fixed: true, ..Property::default() }.tick(ui, on);
                    }
                });
        }).unwrap();
    };
    draw(&mut h, &mut values);
    for (id, name) in [("ui-scene-on", "Show it"), ("state-follow", "Follow")] {
        let caption = format!("{name}###{id}-name");
        let (label, _) = h.scene.find(&caption).unwrap();
        let tick = format!("###{id}");
        let (rect, point) = h.scene.find(&tick).unwrap();
        assert!(h.scene.items.iter().any(|item| item.label == tick), "the tick has no caption");
        assert!(label[2] <= rect[0], "the caption stands beside the tick");
        assert_eq!(rect[2] - rect[0], size::CHECK, "no second label beside the tick");
        h.mouse(point, true);
        draw(&mut h, &mut values);
        h.mouse(point, false);
        draw(&mut h, &mut values);
    }
    assert_eq!(values, [true; 2]);
}
