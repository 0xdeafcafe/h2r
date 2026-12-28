//! The screen over Slayer as it is built in (no game data).

use super::*;
use crate::headless::{Headless, ONE_CONTEXT};
use crate::script::{Button as Mouse, Step};

fn opened(starter: &str) -> App {
    let mut app = App::new();
    app.rules.open_starter(starter).unwrap();
    app.dispatch(Action::OpenDoc(Doc::Rules));
    app
}

fn frames(h: &mut Headless, app: &mut App, n: usize) {
    for _ in 0..n {
        h.frame(app, 1.0 / 60.0).unwrap();
    }
}

fn click(h: &mut Headless, app: &mut App, on: &str) {
    h.step(app, &Step::Click(on.into(), Mouse::Left)).unwrap_or_else(|e| panic!("{on}: {e}"));
    frames(h, app, 3);
}

/// A script with a call of nothing in it.
const WRONG: &str = "rules \"T\" 1\ntype slayer\n\non kill(victim, killer) {\n    nothing_like_it(victim)\n}\n";

#[test]
fn a_script_opens_with_its_options_and_its_problems_beside_it() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = opened("Slayer");
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    frames(&mut h, &mut app, 4);
    assert!(app.rules.drawn.is_some(), "the text is drawn");
    for part in ["tools-game-type>##rules-source", "##rules-reload", "tools-game-type>###game-type-lens-0"] {
        assert!(h.scene.find(part).is_ok(), "{part}");
    }
    assert!(h.scene.items.iter().any(|i| i.label.contains("rules-option-kill_points")), "Slayer declares it");
}

#[test]
fn the_bar_has_the_scripts_views_and_the_rest_in_its_menu() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = opened("Capture the Flag");
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    frames(&mut h, &mut app, 4);
    let mut end = 0.0;
    for label in ["Match###game-type-lens-0", "Script###game-type-lens-1", "###rules-names", "Restart match###rules-restart",
        "##rules-find", "##rules-split", "##rules-source"] {
        let (rect, _) = h.scene.find(&format!("tools-game-type>{label}")).unwrap_or_else(|e| panic!("{label}: {e}"));
        assert!(rect[0] >= end, "{label} overlaps its neighbour");
        end = rect[2];
    }
    assert!(end <= h.scene.find("win:tools-game-type").unwrap().0[2]);
    click(&mut h, &mut app, "tools-game-type>##rules-source");
    for row in ["rules-new", "rules-format", "rules-rename-start", "rules-scenarios", "rules-mode-auto"] {
        assert!(h.scene.items.iter().any(|i| i.label.contains(&format!("menu-{row}"))), "{row}");
    }
    h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
    frames(&mut h, &mut app, 3);
    for id in ["rules-option-info", "rules-declaration", "rules-check-map", "rules-label-0"] {
        assert!(h.scene.find(&format!("pane-game-type-options>##{id}")).is_ok(), "{id}");
    }
    click(&mut h, &mut app, "pane-game-type-options>###rules-declaration");
    assert!(app.rules.analysis.outline.iter().any(|s| s.detail.starts_with("option:") && s.at == app.rules.cursor));
}

#[test]
fn a_new_script_offers_to_save_then_keep_a_test_match() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new();
    app.set_data_root(dir.path().to_owned());
    app.rules.new_blank();
    app.dispatch(Action::OpenDoc(Doc::Rules));
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    frames(&mut h, &mut app, 4);
    assert!(h.scene.find("pane-game-type-scenarios>##rules-cases-run").is_err());
    click(&mut h, &mut app, "pane-game-type-scenarios>Save script###rules-cases-none");
    assert!(app.rules.path.is_some());
    assert!(h.scene.find("pane-game-type-scenarios>Keep a match…###rules-cases-none").is_ok());
}

#[test]
fn the_lenses_change_what_is_in_front_and_take_the_scripts_panes_away() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = opened("Slayer");
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    frames(&mut h, &mut app, 4);
    click(&mut h, &mut app, "tools-game-type>###game-type-lens-0");
    assert_eq!(lens(&app), Lens::Presets);
    assert_eq!(GameType::default().panes(&app).iter().map(|p| p.id).collect::<Vec<_>>(), ["presets", "options", "preset-changes", "history"]);
    assert!(h.scene.find("tools-game-type>##rules-source").is_err());
    click(&mut h, &mut app, "tools-game-type>###game-type-lens-1");
    assert_eq!(lens(&app), Lens::Rules);
    assert!(h.scene.find("tools-game-type>##rules-source").is_ok());
}

#[test]
fn the_scenarios_run_and_their_tab_says_how_many_failed() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = opened("Slayer");
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    frames(&mut h, &mut app, 4);
    click(&mut h, &mut app, "pane-game-type-scenarios>##rules-cases-run");
    assert!(app.rules.cases.ran() > 0);
    assert_eq!(GameType::default().note(&app, "scenarios"), None, "they pass");

    let text = app.rules.text.replace("score(killer, kill_points)", "score(killer, 0)");
    app.rules.set_text(text);
    click(&mut h, &mut app, "pane-game-type-scenarios>##rules-cases-run");
    assert!(GameType::default().note(&app, "scenarios").is_some_and(|n| n.ends_with("failed")));
}

#[test]
fn a_missed_capture_can_be_fixed_and_undone_from_the_script() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = opened("Capture the Flag");
    let correct = app.rules.text.clone();
    let bad = correct.replacen("score(p, flag_points)", "score(p, 2)", 1);
    app.rules.set_text(bad.clone());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    frames(&mut h, &mut app, 4);
    click(&mut h, &mut app, "pane-game-type-scenarios>##rules-cases-run");
    assert_eq!(app.rules.cases.failed(), 1);
    click(&mut h, &mut app, "screen-game-type>##score-use-option");
    assert_eq!(app.rules.text, correct);
    assert_eq!(app.rules.cases.failed(), 0);
    assert!(h.scene.find("screen-game-type>##score-use-option").is_err());
    assert!(app.rules.form_step(true));
    assert_eq!(app.rules.text, bad);
}

#[test]
fn a_handler_is_read_and_changed_as_steps_over_its_text() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = opened("Slayer");
    let before = app.rules.text.clone();
    let at = before.find("score(").unwrap();
    app.rules.look(at);
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    frames(&mut h, &mut app, 4);
    assert!(!h.scene.items.iter().any(|i| i.label.contains("rules-step-0")));
    click(&mut h, &mut app, "tools-game-type>###rules-view-1");
    assert!(h.scene.items.iter().any(|i| i.label.contains("rules-step-0")), "the handler's steps show");
    assert!(h.scene.find("screen-game-type>##rules-text").is_ok(), "over its text");
    h.into_sight(&mut app, "##rules-steps", "##rules-add-do");
    click(&mut h, &mut app, "##rules-add-do");
    click(&mut h, &mut app, "###menu-rules-add-score");
    assert_eq!(rules_steps::gaps(&app.rules.text).len(), 1, "{}", app.rules.text);
    assert!(!app.rules.typing, "the keyboard stays with the steps");
    h.pick_menu_item(&app, "undo", false);
    frames(&mut h, &mut app, 3);
    assert_eq!(app.rules.text, before, "a step is one undo step");
}

#[test]
fn the_split_page_shows_the_script_twice() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = opened("Slayer");
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    frames(&mut h, &mut app, 4);
    click(&mut h, &mut app, "tools-game-type>##rules-split");
    let mine = h.scene.find("screen-game-type>##rules-text").unwrap().0;
    let other = h.scene.find("screen-game-type>##rules-text-beside").unwrap().0;
    assert!(mine[2] <= other[0], "side by side: {mine:?} {other:?}");
    click(&mut h, &mut app, "tools-game-type>##rules-split");
    assert!(h.scene.find("screen-game-type>##rules-text-beside").is_err());
}

#[test]
fn help_and_properties_say_what_the_cursor_is_on() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = opened("Slayer");
    let at = app.rules.text.find("score(").unwrap();
    app.rules.look(at + 1);
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    frames(&mut h, &mut app, 4);
    app.rules.ask_pane = Some("help");
    frames(&mut h, &mut app, 3);
    assert!(h.scene.find("win:pane-game-type-help").is_ok());
    assert!(!h.scene.items.iter().any(|i| i.label.contains("rules-help-none")), "score is explained");
    app.rules.ask_pane = Some("about");
    frames(&mut h, &mut app, 3);
    assert!(h.scene.items.iter().any(|i| i.label.contains("rules-here-kind")), "the handler has its facts");
}

#[test]
fn what_is_wrong_is_counted_and_a_press_goes_to_it() {
    let mut app = opened("Slayer");
    app.rules.refresh();
    let screen = GameType::default();
    let cell = |app: &App, id: &str| screen.status(app).cells.into_iter().find(|c| c.id == id);
    assert_eq!(cell(&app, "problems").map(|c| (c.words, c.acts)), Some(("No problems".to_owned(), false)));
    assert!(cell(&app, "restart").is_none(), "no match was started again");

    app.rules.set_text(WRONG.to_owned());
    app.rules.refresh();
    let (errors, others) = wrong(&app.rules);
    assert!(errors > 0);
    assert_eq!(cell(&app, "problems").map(|c| c.words), Some(count(errors, "error")));
    assert_eq!(screen.note(&app, "problems"), Some((errors + others).to_string()));
    assert_eq!(screen.note(&app, "check"), Some("does not ship".to_owned()));
}

#[test]
fn where_save_writes_is_said() {
    let mut app = opened("Slayer");
    let said = saves(&mut app);
    assert!(said.starts_with("Saves to") && said.contains("rules/slayer.rules"), "{said}");
}

#[test]
fn map_setup_says_what_a_map_has_for_it_or_that_it_needs_nothing() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    for (starter, part) in [("Slayer", "rules-map-none"), ("Firefight", "firefight-off")] {
        let mut app = opened(starter);
        frames(&mut h, &mut app, 4);
        click(&mut h, &mut app, "tools-game-type>###game-type-lens-2");
        assert_eq!(lens(&app), Lens::MapSetup);
        assert!(h.scene.items.iter().any(|i| i.label.contains(part)), "{starter}: {part}");
        assert!(h.scene.find("tools-game-type>##rules-map-show").is_err(), "no level to show it on");
    }
}

/// On a Mac the system menu has the keys first. With the caret in the
/// script its own rows still answer: Cmd+S saves it and Shift+Cmd+O lists
/// its names. In that list's search box the menu keeps its own.
#[test]
fn the_menus_keys_are_the_scripts_while_it_is_typed_in() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let t = crate::play::testing::Temp::new("script-menu-keys");
    let mut app = opened("Slayer");
    app.set_data_root(t.0.join("data"));
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    frames(&mut h, &mut app, 4);
    app.rules.want_cursor = Some(0);
    frames(&mut h, &mut app, 3);
    assert!(app.rules.typing, "the caret is in the script");
    h.step(&mut app, &Step::Type(" ".into())).unwrap();
    frames(&mut h, &mut app, 2);
    assert!(app.rules.dirty());

    let typed = app.rules.text.clone();
    h.pick_menu_item(&app, "undo", false);
    frames(&mut h, &mut app, 2);
    assert!(!app.rules.dirty(), "Edit > Undo takes the script edit");
    h.pick_menu_item(&app, "redo", false);
    frames(&mut h, &mut app, 2);
    assert_eq!(app.rules.text, typed, "Edit > Redo restores the script edit");

    h.pick_menu_item(&app, "save", true);
    frames(&mut h, &mut app, 3);
    assert!(!app.rules.dirty(), "the script is saved");
    assert!(app.rules.path.as_ref().is_some_and(|p| p.starts_with(&t.0)), "{:?}", app.rules.path);
    assert!(app.rules.typing, "and typed in still");

    let names = |h: &Headless| h.scene.items.iter().any(|i| i.label.contains("rules-symbols-search"));
    assert!(!names(&h));
    h.pick_menu_item(&app, "maps", true);
    frames(&mut h, &mut app, 3);
    assert!(names(&h), "the script's names are listed");
    assert!(!app.dialog_open("scenarios"), "and not the scenarios");

    // The caret goes into the box in the frame after the list opens, and
    // Dear ImGui says it wants letters in the one after that.
    frames(&mut h, &mut app, 2);
    assert!(!app.rules.typing, "the caret is in the search box");
    h.pick_menu_item(&app, "maps", true);
    frames(&mut h, &mut app, 1);
    assert!(app.dialog_open("scenarios"), "a search box is no script");
}

#[test]
fn the_match_clock_writes_the_script_and_undo_restores_the_level_light() {
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = opened("Slayer");
    let before = app.rules.text.clone();
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    frames(&mut h, &mut app, 4);
    click(&mut h, &mut app, "tools-game-type>###game-type-lens-0");
    let reset = h.scene.find("screen-game-type>###match-default").unwrap().0;
    let strip = h.scene.find("screen-game-type>##match-hour").unwrap().0;
    assert!(reset[3] <= strip[1], "the time controls belong above the strip");
    click(&mut h, &mut app, "screen-game-type>##match-hour");
    assert!(app.rules.form_read().light.iter().any(|l| l.name == "time_of_day" && l.value == Some(12)));
    assert!(h.scene.items.iter().any(|i| i.label.contains("match-default")));
    click(&mut h, &mut app, "screen-game-type>###match-moves");
    assert!(app.rules.text.contains("day_night = true"));
    assert!(app.presets_step(true));
    assert!(app.presets_step(true));
    frames(&mut h, &mut app, 3);
    assert_eq!(before, app.rules.text);
    assert!(h.scene.find("screen-game-type>##match-hour").is_ok());
}

#[test]
fn going_between_match_script_and_map_setup_keeps_the_switch_whole() {
    use crate::ui::screens::steady::{Sides, hold};
    let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
    let mut app = opened("Slayer");
    let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
    frames(&mut h, &mut app, 4);
    hold(&mut h, &mut app, &Sides { window: "tools-game-type", switch: "game-type-lens", count: 3, shared: &[], last: None });
}
