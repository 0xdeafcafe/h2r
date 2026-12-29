//! The Presets lens as a person works it, over Slayer with a preset more
//! (no game data).

use super::*;
use crate::app::Doc;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button as Mouse, Step};

const TOOLS: &str = "tools-game-type>";
const LIST: &str = "pane-game-type-presets>";
const PAGE: &str = "pane-game-type-options>";
const PRO: &str = "\npreset \"Pro\" {\n    about \"Fifty kills.\"\n    score_limit = 50\n}\n";

fn step(h: &mut Headless, app: &mut App, step: Step) {
    let said = format!("{step:?}");
    h.step(app, &step).unwrap_or_else(|e| panic!("{said}: {e}"));
    h.frames(app, 3).unwrap();
}

fn press(h: &mut Headless, app: &mut App, part: &str) {
    step(h, app, Step::Click(part.to_owned(), Mouse::Left));
}

/// `test` on the lens, with the preset Pro picked.
fn lens(test: impl FnOnce(&mut Headless, &mut App)) {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let mut app = App::new();
    app.rules.open_starter("Slayer").unwrap();
    let text = format!("{}\n{PRO}", app.rules.text.trim_end());
    app.rules.set_text(text);
    app.game_setup.presets.selected = Some("Pro".into());
    app.dispatch(Action::OpenDoc(Doc::Rules));
    app.dispatch(Action::GameSetup(SetupAction::Lens(Lens::Presets)));
    h.frames(&mut app, 4).unwrap();
    test(&mut h, &mut app);
}

/// Whether Pro, the script's last block, says `line`: Slayer's own presets
/// have limits too.
fn pro_says(app: &App, line: &str) -> bool {
    app.rules.text.split_once("preset \"Pro\"").expect("Pro is there").1.contains(line)
}

/// The form's row that `score_limit` is.
fn score(app: &mut App) -> Line {
    let p = app.preset_selected().unwrap();
    lines::sections(app, Some(&p)).into_iter().flat_map(|s| s.lines).find(|l| l.set && l.value == 50).expect("Pro sets it to 50")
}

#[test]
fn a_changed_value_is_marked_and_the_mark_puts_the_game_types_own_back() {
    lens(|h, app| {
        let line = score(app);
        assert!(line.changed() && pro_says(app, "score_limit = 50"));
        press(h, app, &format!("{PAGE}##{}-mark", line.id));
        assert!(!pro_says(app, "score_limit"), "the line is gone from the script");
        assert!(app.presets_step(true));
        assert!(pro_says(app, "score_limit = 50"), "Undo brings it back");
    });
}

#[test]
fn the_name_is_stored_when_it_is_left_and_escape_leaves_it() {
    lens(|h, app| {
        press(h, app, &format!("{PAGE}##preset-name"));
        step(h, app, Step::Type("Fifty".into()));
        assert_eq!(app.game_setup.presets.selected.as_deref(), Some("Pro"), "not letter by letter");
        step(h, app, Step::Key(Key::Enter, 1));
        assert_eq!(app.game_setup.presets.selected.as_deref(), Some("Fifty"));
        press(h, app, &format!("{PAGE}##preset-name"));
        step(h, app, Step::Type("No".into()));
        step(h, app, Step::Key(Key::Escape, 1));
        assert_eq!(app.game_setup.presets.selected.as_deref(), Some("Fifty"));
    });
}

#[test]
fn the_list_picks_and_the_bar_adds_and_deletes() {
    lens(|h, app| {
        let first = app.presets_listed()[0].name.clone();
        press(h, app, &format!("{LIST}###preset-{first}"));
        assert_eq!(app.game_setup.presets.selected.as_ref(), Some(&first));
        let count = app.presets_listed().len();
        press(h, app, &format!("{LIST}##preset-duplicate"));
        assert_eq!(app.presets_listed().len(), count + 1);
        press(h, app, &format!("{LIST}##preset-delete"));
        assert_eq!(app.presets_listed().len(), count);
        assert!(app.presets_step(true), "Undo brings it back");
        assert_eq!(app.presets_listed().len(), count + 1);
    });
}

#[test]
fn filtering_presets_and_options_keeps_the_pick_and_edits_the_visible_value() {
    lens(|h, app| {
        let first = app.presets_listed()[0].name.clone();
        press(h, app, &format!("{LIST}###preset-{first}"));
        press(h, app, &format!("{LIST}##preset-find"));
        step(h, app, Step::Type("fifty kills".into()));
        assert!(h.scene.find(&format!("{LIST}###preset-{first}")).is_err());
        assert_eq!(app.game_setup.presets.selected.as_ref(), Some(&first));
        press(h, app, &format!("{LIST}###preset-Pro"));
        assert_eq!(app.game_setup.presets.selected.as_deref(), Some("Pro"));

        let line = score(app);
        press(h, app, &format!("{PAGE}##preset-option-find"));
        step(h, app, Step::Type(line.name.clone()));
        assert!(h.scene.find(&format!("{PAGE}###preset-name-name")).is_err());
        let field = format!("{PAGE}###{}-name", line.id);
        assert!(h.scene.find(&field).is_ok());
        press(h, app, &format!("{PAGE}##{}-mark", line.id));
        assert!(!pro_says(app, "score_limit"));
        assert!(h.scene.find(&field).is_ok());
        assert!(app.presets_step(true));
        h.frames(app, 3).unwrap();
        assert_eq!(score(app).value, 50);
        assert!(h.scene.find(&field).is_ok());
    });
}

#[test]
fn only_what_it_changes_leaves_the_rest_out() {
    lens(|h, app| {
        let rows = |h: &Headless| h.scene.items.iter().filter(|i| i.label.contains("###preset-set-") && i.label.ends_with("-name")).count();
        let all = rows(h);
        press(h, app, &format!("{TOOLS}##preset-changed"));
        assert!(rows(h) > 0 && rows(h) < all, "{} of {all}", rows(h));
    });
}

#[test]
fn a_script_that_does_not_build_says_where_and_goes_there() {
    lens(|h, app| {
        let text = app.rules.text.replace("preset \"Pro\" {", "preset \"Pro\" {{");
        app.rules.set_text(text);
        h.frames(app, 3).unwrap();
        assert!(h.scene.find(&format!("{PAGE}###preset-name-name")).is_err(), "no form of it");
        press(h, app, &format!("{PAGE}###presets-error"));
        assert_eq!(app.game_setup.game_type.lens, Lens::Rules);
    });
}

#[test]
fn with_no_preset_options_show_the_script_defaults_and_offer_a_new_preset() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    let mut app = App::new();
    // A script is open once it is started: only then has it a page.
    app.rules.new_blank();
    // A script that scores nothing does not build, and has no values.
    let scores = "on kill(victim, killer) {\n    if killer != none and killer != victim {\n        score(killer, 1)\n    }\n}\n";
    app.rules.set_text(format!("rules \"Defaults\" 1\ntype slayer\nsettings {{ score_limit = 47 }}\n\n{scores}"));
    assert_eq!(app.presets_parsed().problem, None);
    app.dispatch(Action::OpenDoc(Doc::Rules));
    app.dispatch(Action::GameSetup(SetupAction::Lens(Lens::Presets)));
    h.frames(&mut app, 4).unwrap();

    assert!(app.preset_selected().is_none());
    let defaults = lines::sections(&mut app, None);
    let score = defaults.iter().flat_map(|s| &s.lines).find(|l| l.name == "Score to win").unwrap();
    assert_eq!(score.value, 47);
    assert!(!score.changed());
    assert!(h.scene.find(&format!("{PAGE}##preset-option-find")).is_ok());
    press(&mut h, &mut app, &format!("{PAGE}###preset-none"));
    let preset = app.preset_selected().expect("a new preset is selected");
    let score = lines::sections(&mut app, Some(&preset)).into_iter().flat_map(|s| s.lines).find(|l| l.name == "Score to win").unwrap();
    assert_eq!(score.value, 47);
    assert!(!score.set);
}
