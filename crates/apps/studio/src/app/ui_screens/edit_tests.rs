//! The UI Screens tool's edits without a disc: our screens' sink over the
//! baked docs, a temporary checkout for the save, and the retail sink's
//! refusals.

use std::path::PathBuf;

use super::ours::{self, slots};
use super::*;
use crate::app::screen_kit::ui_kit::input::Input;
use crate::app::{Action, ToolKind};

const SCREEN: &str = "kit.example";

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("h2s-uiedit-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(ours::SCREENS_DIR)).unwrap();
        std::fs::write(
            dir.join(ours::UI_MANIFEST),
            include_str!("../../../../../../content/ui/package.toml"),
        )
        .unwrap();
        Temp(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An app on our example screen's first state, its checkout `t`.
fn app(t: &Temp) -> App {
    app_on(t, SCREEN)
}

/// An app on `screen`'s first state, its checkout `t`.
fn app_on(t: &Temp, screen: &str) -> App {
    let mut app = App::new();
    app.ui_screens.edit.ours.set_checkout(Some(t.0.clone()));
    let state = UiScreens::tree()
        .into_iter()
        .find(|(n, _)| *n == screen)
        .map(|(_, s)| s[0].clone())
        .unwrap();
    app.dispatch(Action::SetTool(ToolKind::UiScreens));
    app.dispatch(Action::UiPick(Pick::Native {
        screen: screen.into(),
        state,
    }));
    assert!(app.ui_screens.shot().is_some(), "{:?}", app.ui_screens.last);
    app
}

fn widget(app: &mut App, id: &str) -> Widget {
    app.ui_screens.edit_widget(id).unwrap()
}

fn edit(app: &mut App, a: EditAction) -> Result<(), String> {
    app.dispatch(Action::UiEdit(a));
    match app.ui_screens.edit.last_error.clone() {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

#[test]
fn a_text_edit_shows_undoes_and_reverts() {
    let t = Temp::new("text");
    let mut app = app(&t);
    let before = widget(&mut app, "title").text().unwrap().to_owned();
    edit(
        &mut app,
        EditAction::SetText {
            id: "title".into(),
            text: "Edited title".into(),
        },
    )
    .unwrap();
    assert_eq!(widget(&mut app, "title").text(), Some("Edited title"));
    assert_eq!(app.ui_screens.edit.selected.as_deref(), Some("title"));
    assert!(app.tool_dirty(ToolKind::UiScreens));
    assert!(app.can_undo());

    app.dispatch(Action::Undo);
    assert_eq!(widget(&mut app, "title").text(), Some(before.as_str()));
    assert!(!app.tool_dirty(ToolKind::UiScreens));
    app.dispatch(Action::Redo);
    assert_eq!(widget(&mut app, "title").text(), Some("Edited title"));

    edit(&mut app, EditAction::Revert(Some("title".into()))).unwrap();
    assert_eq!(widget(&mut app, "title").text(), Some(before.as_str()));
    // The revert is a step of its own.
    app.dispatch(Action::Undo);
    assert_eq!(widget(&mut app, "title").text(), Some("Edited title"));
    edit(&mut app, EditAction::Revert(None)).unwrap();
    assert!(!app.tool_dirty(ToolKind::UiScreens));
}

#[test]
fn a_drag_is_one_step_and_moves_the_widget() {
    let t = Temp::new("move");
    let mut app = app(&t);
    let [top, left, bottom, right] = widget(&mut app, "description").rect;
    for _ in 0..3 {
        edit(
            &mut app,
            EditAction::Move {
                id: "description".into(),
                dx: 2,
                dy: -1,
                merge: true,
            },
        )
        .unwrap();
    }
    edit(&mut app, EditAction::Seal).unwrap();
    // The title sits where the header layout puts it: it can't move.
    assert!(
        edit(
            &mut app,
            EditAction::Move {
                id: "title".into(),
                dx: 1,
                dy: 0,
                merge: false,
            },
        )
        .is_err()
    );
    assert_eq!(
        widget(&mut app, "description").rect,
        [top - 3, left + 6, bottom - 3, right + 6]
    );
    app.dispatch(Action::Undo);
    assert_eq!(widget(&mut app, "description").rect, [top, left, bottom, right]);
    assert!(!app.can_undo(), "the drag was one step");
}

#[test]
fn checks_run_on_the_edited_view() {
    let t = Temp::new("checks");
    let mut app = app(&t);
    let named = |app: &mut App| {
        app.ui_screens
            .shot()
            .unwrap()
            .findings
            .iter()
            .any(|f| f.pieces.iter().any(|i| i == "description"))
    };
    assert!(!named(&mut app));
    // Past the title-safe area's top (204) and left (-272).
    edit(
        &mut app,
        EditAction::SetRect {
            id: "description".into(),
            rect: [236, -316, 212, 24],
            merge: false,
        },
    )
    .unwrap();
    assert!(named(&mut app), "{:?}", app.ui_screens.shot().unwrap().findings);
}

#[test]
fn rust_owned_widgets_are_refused_with_their_owner() {
    let t = Temp::new("refused");
    let mut app = app(&t);
    let value = app
        .ui_screens
        .edit_view()
        .unwrap()
        .widgets
        .iter()
        .find(|w| w.id.ends_with(".value"))
        .map(|w| w.id.clone())
        .expect("the example has a value row");
    let e = edit(
        &mut app,
        EditAction::SetText {
            id: value.clone(),
            text: "x".into(),
        },
    )
    .unwrap_err();
    assert!(e.starts_with("refused") && e.contains("setting"), "{e}");
    let label = value.replace(".value", ".label");
    let e = edit(
        &mut app,
        EditAction::Move {
            id: label,
            dx: 1,
            dy: 0,
            merge: false,
        },
    )
    .unwrap_err();
    assert!(e.contains("layout"), "{e}");
    let e = edit(&mut app, EditAction::Select(Some("nope".into()))).unwrap_err();
    assert!(e.contains("no widget"), "{e}");
    let e = edit(
        &mut app,
        EditAction::SetRect {
            id: "title".into(),
            rect: [0, 10, 20, 0],
            merge: false,
        },
    )
    .unwrap_err();
    assert!(e.contains("top >= bottom"), "{e}");
    assert!(!app.tool_dirty(ToolKind::UiScreens));
}

/// What a list says while it loads is drawn as its first row, and typing over
/// it changes that text and not a row's.
#[test]
fn what_stands_in_for_the_rows_is_typed_over() {
    let t = Temp::new("blank");
    let file = shipped(&t, "layout.list.states");
    let mut app = app_on(&t, "layout.list.states");
    assert_eq!(widget(&mut app, "row.0.label").text(), Some("Loading"));
    let set = |app: &mut App, text: &str| edit(app, EditAction::SetText { id: "row.0.label".into(), text: text.into() });
    assert!(set(&mut app, " ").is_err(), "it says something");
    set(&mut app, "Looking").unwrap();
    assert_eq!(widget(&mut app, "row.0.label").text(), Some("Looking"));
    edit(&mut app, EditAction::Save).unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("Looking\"") && text.contains("No games") && !text.contains("\"Loading\""), "{text}");
}

/// A card's name, its line of numbers and the help of the one picked are the
/// file's. The cards of a row that is bound are its code's.
#[test]
fn a_cards_words_are_typed_over() {
    let set = |app: &mut App, id: &str, text: &str| edit(app, EditAction::SetText { id: id.into(), text: text.into() });
    for screen in ["kit.cards", "layout.cards.grid"] {
        let t = Temp::new(&format!("cards-{screen}"));
        let file = shipped(&t, screen);
        let mut app = app_on(&t, screen);
        assert_eq!(widget(&mut app, "card.1.name").text(), Some("Ascension"));
        assert!(set(&mut app, "card.1.name", " ").is_err(), "a card has a name");
        assert!(set(&mut app, "cards.count", "x").unwrap_err().contains("count of the cards"));
        set(&mut app, "card.1.name", "Relic").unwrap();
        set(&mut app, "card.0.stats", "2 to 4").unwrap();
        set(&mut app, "cards.help", "Say who plays.").unwrap();
        assert_eq!(widget(&mut app, "card.1.name").text(), Some("Relic"));
        assert_eq!(widget(&mut app, "card.0.stats").text(), Some("2 to 4"));
        assert_eq!(widget(&mut app, "cards.help").text(), Some("Say who plays."));
        edit(&mut app, EditAction::Revert(Some("card.1.name".into()))).unwrap();
        assert_eq!(widget(&mut app, "card.1.name").text(), Some("Ascension"));
        assert_eq!(widget(&mut app, "card.0.stats").text(), Some("2 to 4"), "only that one goes back");
        edit(&mut app, EditAction::Save).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("stats: \"2 to 4\"") && text.contains("help: \"Say who plays.\"") && text.contains("Ascension"), "{text}");
    }
    let t = Temp::new("bound-cards");
    let mut app = app_on(&t, "firefight.wavesets");
    assert!(set(&mut app, "row.0.label", "Without end").unwrap_err().contains("the game's code gives"));
}

/// A carousel has its cards' names as the rows of its list, and the help of
/// the one picked as the list's description.
#[test]
fn a_carousels_rows_are_its_cards() {
    use crate::app::screen_kit::ui_kit::{data, view};
    let mut doc = (*data::baked("firefight.wavesets").unwrap()).clone();
    doc.cards.as_mut().unwrap().bind = None;
    let t = Temp::new("carousel");
    let mut app = app_on(&t, "firefight.wavesets");
    let mut like = |id: &str, words: &str| {
        let mut w = widget(&mut app, "title");
        w.id = id.into();
        if let view::Kind::Text { text, .. } = &mut w.kind {
            *text = words.into();
        }
        w
    };
    let (name, help) = (like("row.1.label", "Basin"), like("description", "This map's\nown set."));
    ours::apply("firefight.wavesets", &mut doc, &name, &Change::Text("Hollow".into())).unwrap();
    ours::apply("firefight.wavesets", &mut doc, &help, &Change::Text("The set of this map.".into())).unwrap();
    let card = &doc.cards.as_ref().unwrap().items["card.1"];
    assert_eq!((card.name.as_str(), card.help.as_deref()), ("Hollow", Some("The set of this map.")));
}

/// A picture cuts a name with no room, and what is typed over is all of it.
#[test]
fn a_cut_name_is_typed_over_whole() {
    use crate::app::pieces::Front;
    let t = Temp::new("cut-name");
    let mut app = app_on(&t, "kit.cards");
    let long = "A level with a very long name that no card of any size has the room for";
    edit(&mut app, EditAction::SetText { id: "card.0.name".into(), text: long.into() }).unwrap();
    assert!(widget(&mut app, "card.0.name").text().unwrap().ends_with("..."));
    let pieces = app.pieces(&Front::Ours("kit.cards".into())).unwrap();
    assert_eq!(pieces.iter().find(|p| p.id == "card.0.name").unwrap().text.as_deref(), Some(long));
}

/// The actions of a floating menu are drawn as rows, and are the file's.
#[test]
fn an_action_of_a_floating_menu_is_typed_over() {
    let t = Temp::new("floating");
    let file = shipped(&t, "layout.floating");
    let mut app = app_on(&t, "layout.floating");
    let set = |app: &mut App, text: &str| edit(app, EditAction::SetText { id: "row.1.label".into(), text: text.into() });
    assert_eq!(widget(&mut app, "row.1.label").text(), Some("Action 2"));
    app.ui_screens.press(Input::Down).unwrap();
    assert_eq!(app.ui_screens.spec().unwrap().focus, 1);
    assert!(set(&mut app, "").is_err(), "an action has a label");
    set(&mut app, "Turn round").unwrap();
    assert_eq!(widget(&mut app, "row.1.label").text(), Some("Turn round"));
    assert_eq!(app.ui_screens.spec().unwrap().focus, 1, "the preview keeps its focus");
    let before = app.ui_screens.before().unwrap().view.as_ref().unwrap();
    assert_eq!(before.widget("row.1.label").and_then(Widget::text), Some("Action 2"));
    edit(&mut app, EditAction::Save).unwrap();
    assert!(std::fs::read_to_string(&file).unwrap().contains("text: \"Turn round\""));
    set(&mut app, "Another").unwrap();
    edit(&mut app, EditAction::Revert(Some("row.1.label".into()))).unwrap();
    assert_eq!(widget(&mut app, "row.1.label").text(), Some("Turn round"));
}

/// A settings dialog's header lines edit its `settings:` block (the
/// about line the caller's help when the dialog takes it from there), its
/// help block edits the shown row's help, and none of them moves: the
/// `settings` component places them.
#[test]
fn a_settings_dialogs_header_and_help_edit_its_doc() {
    let t = Temp::new("settings");
    let mut app = app_on(&t, "kit.dialog");
    let set = |app: &mut App, id: &str, text: &str| {
        edit(
            app,
            EditAction::SetText {
                id: id.into(),
                text: text.into(),
            },
        )
    };
    set(&mut app, "header.name", "Example").unwrap();
    set(&mut app, "header.about", "What the example is for.").unwrap();
    assert_eq!(widget(&mut app, "header.name").text(), Some("Example"));
    let base = app.ui_screens.edit.ours.doc("kit.dialog").unwrap().clone();
    let shown = widget(&mut app, "description").text().unwrap().replace('\n', " ");
    let (row, _) = base
        .rows
        .iter()
        .find(|(_, r)| r.help.as_deref() == Some(shown.as_str()))
        .expect("the help block shows a row's help");
    let row = row.clone();
    set(&mut app, "description", "How many play.").unwrap();
    let d = app.ui_screens.edit.ours.doc("kit.dialog").unwrap().clone();
    let st = d.settings.clone().unwrap();
    assert_eq!(st.name.as_deref(), Some("Example"));
    assert_eq!(st.about.as_deref(), Some("What the example is for."));
    assert_eq!(d.rows[&row].help.as_deref(), Some("How many play."));
    for (id, r) in &d.rows {
        if *id != row {
            assert_eq!(r.help, base.rows[id].help, "{id}: only the shown row's help");
        }
    }
    for id in ["header.name", "header.about", "description"] {
        let e = edit(
            &mut app,
            EditAction::SetRect {
                id: id.into(),
                rect: [170, -224, 150, 0],
                merge: false,
            },
        )
        .unwrap_err();
        assert!(e.starts_with("refused") && e.contains("components.settings"), "{id}: {e}");
    }
    let e = set(&mut app, "header.name", " ").unwrap_err();
    assert!(e.starts_with("refused"), "{e}");
    edit(&mut app, EditAction::Revert(Some("header.name".into()))).unwrap();
    edit(&mut app, EditAction::Revert(Some("description".into()))).unwrap();
    let d = app.ui_screens.edit.ours.doc("kit.dialog").unwrap().clone();
    assert_eq!(d.settings.unwrap().name.as_deref(), Some("Name"));
    assert_eq!(d.rows[&row].help, base.rows[&row].help);

    // Clankers takes its about line from the Game Setup row's help.
    let mut app = app_on(&t, "clankers");
    set(&mut app, "header.about", "Bots, in this game.").unwrap();
    let st = app.ui_screens.edit.ours.doc("clankers").unwrap().settings.clone().unwrap();
    assert_eq!(st.about, None);
    assert_eq!(st.caller.unwrap().help, "Bots, in this game.");
}

#[test]
fn save_changes_only_a_screen_source_in_the_ui_package() {
    let t = Temp::new("save");
    let path = t.0.join("content/ui/screens/kit.example.yaml");
    let before = include_str!("../../../../../../content/ui/screens/kit.example.yaml");
    std::fs::write(&path, before).unwrap();
    let mut app = app(&t);
    edit(
        &mut app,
        EditAction::SetText {
            id: "title".into(),
            text: "Saved title".into(),
        },
    )
    .unwrap();
    let old_manifest = std::fs::read(t.0.join(ours::UI_MANIFEST)).unwrap();
    edit(&mut app, EditAction::Save).unwrap();
    assert_eq!(std::fs::read(t.0.join(ours::UI_MANIFEST)).unwrap(), old_manifest);
    assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    assert!(!t.0.join("assets").exists());
    let text = std::fs::read_to_string(&path).unwrap();
    assert_ne!(text, before);
    assert!(text.contains("Saved title"), "{text}");
    assert!(!app.tool_dirty(ToolKind::UiScreens));
    // Read back: the file is what the screen shows from now on.
    app.ui_screens.edit.ours.reload().unwrap();
    assert_eq!(widget(&mut app, "title").text(), Some("Saved title"));

    // No checkout: refused, the edit kept.
    app.ui_screens.edit.ours.set_checkout(None);
    edit(
        &mut app,
        EditAction::SetText {
            id: "title".into(),
            text: "Kept".into(),
        },
    )
    .unwrap();
    let e = edit(&mut app, EditAction::Save).unwrap_err();
    assert!(e.starts_with("refused") && e.contains("checkout"), "{e}");
    assert!(app.tool_dirty(ToolKind::UiScreens));
}

#[test]
fn a_file_changed_on_disk_shows_unless_edited() {
    let t = Temp::new("reload");
    let mut app = app(&t);
    edit(
        &mut app,
        EditAction::SetText {
            id: "title".into(),
            text: "On disk".into(),
        },
    )
    .unwrap();
    let old_manifest = std::fs::read(t.0.join(ours::UI_MANIFEST)).unwrap();
    edit(&mut app, EditAction::Save).unwrap();
    let path = t.0.join("content/ui/screens/kit.example.yaml");
    assert_eq!(std::fs::read(t.0.join(ours::UI_MANIFEST)).unwrap(), old_manifest);
    assert_eq!(std::fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    assert!(!t.0.join("assets").exists());
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("On disk", "Changed outside")).unwrap();
    edit(&mut app, EditAction::Reload).unwrap();
    assert_eq!(widget(&mut app, "title").text(), Some("Changed outside"));
    // With an unsaved edit the edit stays and the change is named.
    edit(
        &mut app,
        EditAction::SetText {
            id: "title".into(),
            text: "Mine".into(),
        },
    )
    .unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("Changed outside", "Again")).unwrap();
    edit(&mut app, EditAction::Reload).unwrap();
    assert_eq!(widget(&mut app, "title").text(), Some("Mine"));
    assert_eq!(app.ui_screens.edit.ours.changed_on_disk(), vec![SCREEN.to_owned()]);
}

#[test]
fn a_filmstrip_spans_the_transition() {
    let t = Temp::new("film");
    let mut app = app(&t);
    let (strip, frames) = app.ui_screens.filmstrip(Transition::Open, 4).unwrap();
    assert_eq!(frames.len(), 4);
    assert_eq!(frames[0].tick, 0);
    assert_eq!(frames[3].tick, Transition::Open.ticks());
    assert_eq!(strip.width, 4 * (320 + 8) + 8);
    assert_eq!(frames[1].x, frames[0].x + frames[0].w + 8);
    assert!(app.ui_screens.filmstrip(Transition::Close, 0).is_err());
}

#[test]
fn retail_edits_need_the_disc_and_the_menu_map() {
    let mut app = App::new();
    app.dispatch(Action::SetTool(ToolKind::UiScreens));
    app.dispatch(Action::UiPick(Pick::retail(r"ui\screens\x")));
    let e = edit(
        &mut app,
        EditAction::Move {
            id: "text.0".into(),
            dx: 1,
            dy: 0,
            merge: false,
        },
    )
    .unwrap_err();
    assert!(e.contains("nothing is shown"), "{e}");
    assert!(!app.ui_can_undo_redo(false));
}

#[test]
fn set_list_rows_is_kept_for_the_picture_and_reverted_with_the_screen() {
    let tag = r"ui\screens\x";
    let mut app = App::new();
    app.dispatch(Action::SetTool(ToolKind::UiScreens));
    app.dispatch(Action::UiPick(Pick::retail(tag)));
    assert_eq!(app.ui_screens.edit.retail_edits(tag).list_rows, None);
    for bad in [0, 13] {
        let e = edit(&mut app, EditAction::SetListRows { rows: bad }).unwrap_err();
        assert!(e.contains("1 to 12"), "{e}");
    }
    edit(&mut app, EditAction::SetListRows { rows: 5 }).unwrap();
    assert_eq!(app.ui_screens.edit.retail_edits(tag).list_rows, Some(5));
    assert_eq!(app.ui_screens.edit.retail_edits(r"ui\screens\y").list_rows, None);
    // Reverting the screen puts the list's own rows back, whatever else
    // the revert says (it has no disc to read here).
    let _ = edit(&mut app, EditAction::Revert(None));
    assert_eq!(app.ui_screens.edit.retail_edits(tag).list_rows, None);
}

#[test]
fn template_slots_are_found() {
    let s = slots("Welcome {gamertag}, {n} of {total} {{x");
    assert_eq!(
        s.into_iter().collect::<Vec<_>>(),
        ["gamertag", "n", "total"]
    );
    assert!(slots("no slots {} here").is_empty());
}

#[test]
fn quitting_with_one_unsaved_screen_lists_it_with_its_own_save() {
    let t = Temp::new("quit-save");
    let path = t.0.join("content/ui/screens/kit.example.yaml");
    std::fs::write(&path, include_str!("../../../../../../content/ui/screens/kit.example.yaml")).unwrap();
    let mut app = app(&t);
    edit(&mut app, EditAction::SetText { id: "title".into(), text: "Quit title".into() }).unwrap();
    app.dispatch(Action::Quit);
    assert!(!app.should_quit());
    // The screen's own question has no Save, so it is the list's row,
    // named by its file.
    let rows = app.pending_list().map(|l| l.edits.clone()).unwrap();
    assert_eq!(rows.len(), 1);
    let row = rows[0].clone();
    assert_eq!(row.label(&app), format!("UI screen · {SCREEN}.yaml"));
    assert!(row.saves_here());
    app.save_pending_row(&row);
    assert!(std::fs::read_to_string(&path).unwrap().contains("Quit title"));
    assert!(!app.tool_dirty(ToolKind::UiScreens));
    assert!(app.should_quit(), "nothing is left, so Quit goes on");
}

/// Writes `screen`'s shipped file into the checkout `t`.
fn shipped(t: &Temp, screen: &str) -> PathBuf {
    let path = ours::file_of(&t.0, screen);
    let text = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../content/ui/screens").join(format!("{screen}.yaml")),
    )
    .unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

/// Shows `screen`'s first state.
fn show(app: &mut App, screen: &str) -> Pick {
    let state = UiScreens::tree()
        .into_iter()
        .find(|(n, _)| *n == screen)
        .map(|(_, s)| s[0].clone())
        .unwrap();
    let pick = Pick::Native { screen: screen.into(), state };
    app.dispatch(Action::UiPick(pick.clone()));
    pick
}

/// Types `text` into widget `id`'s field, as the window's field does,
/// without Enter.
fn type_into(app: &mut App, id: &str, text: &str) {
    let pick = app.ui_screens.pick.clone().unwrap();
    let shown = widget(app, id).text().unwrap().to_owned();
    app.ui_screens.edit.text_field(&pick, id, &shown).text = text.to_owned();
}

/// Text typed and not entered is unsaved, and Save writes it: the file
/// says what the field says (the blind review's finding 1).
#[test]
fn save_writes_the_text_still_in_the_field() {
    let t = Temp::new("typed-save");
    let path = shipped(&t, SCREEN);
    let mut app = app(&t);
    edit(&mut app, EditAction::Select(Some("title".into()))).unwrap();
    type_into(&mut app, "title", "Example One");
    edit(&mut app, EditAction::CommitText).unwrap();
    type_into(&mut app, "title", "Example OneTwo");
    assert!(app.tool_dirty(ToolKind::UiScreens), "typed text is an unsaved edit");
    assert_eq!(app.ui_screens.edit.dirty_screens(), [SCREEN]);
    edit(&mut app, EditAction::Save).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("Example OneTwo"), "{text}");
    assert!(!app.tool_dirty(ToolKind::UiScreens));
    assert_eq!(widget(&mut app, "title").text(), Some("Example OneTwo"));

    // Text the screen refuses (a slot Rust doesn't fill) stops the save
    // and stays in the field.
    type_into(&mut app, "title", "Example {nope}");
    assert!(edit(&mut app, EditAction::Save).unwrap_err().contains("slot"));
    assert_eq!(app.ui_screens.edit.pending_text().map(|d| d.text.as_str()), Some("Example {nope}"));
    assert!(std::fs::read_to_string(&path).unwrap().contains("Example OneTwo"));
}

/// Two screens' `title`s are two fields: what was typed on one is that
/// screen's edit when another is shown, and the other's field starts
/// from its own text (finding 2).
#[test]
fn a_field_is_its_screens_widget_not_any_widget_of_that_id() {
    let t = Temp::new("typed-two");
    let first = shipped(&t, SCREEN);
    let second = shipped(&t, "kit.choices");
    let mut app = app(&t);
    edit(&mut app, EditAction::Select(Some("title".into()))).unwrap();
    type_into(&mut app, "title", "Example One");
    let pick = show(&mut app, "kit.choices");
    assert_eq!(app.ui_screens.edit.selected.as_deref(), Some("title"));
    assert_eq!(app.ui_screens.edit.ours.dirty_screens(), [SCREEN], "committed on its own screen");
    let field = app.ui_screens.edit.text_field(&pick, "title", "Choices");
    assert_eq!(field.text, "Choices");
    field.text.push('X');
    edit(&mut app, EditAction::Save).unwrap();
    assert!(std::fs::read_to_string(&first).unwrap().contains("Example One"));
    let text = std::fs::read_to_string(&second).unwrap();
    assert!(text.contains("ChoicesX") && !text.contains("Example"), "{text}");
}

/// Undo takes back an entered text and one still typed, and the field
/// shows what came back, as a new field (finding 13).
#[test]
fn undo_refills_the_field_with_what_came_back() {
    let t = Temp::new("typed-undo");
    let mut app = app(&t);
    edit(&mut app, EditAction::Select(Some("title".into()))).unwrap();
    let pick = app.ui_screens.pick.clone().unwrap();
    type_into(&mut app, "title", "ExampleABC");
    edit(&mut app, EditAction::CommitText).unwrap();
    let was = app.ui_screens.edit.text_field(&pick, "title", "ExampleABC").generation;
    app.dispatch(Action::Undo);
    assert_eq!(widget(&mut app, "title").text(), Some("Example"));
    let field = app.ui_screens.edit.text_field(&pick, "title", "Example");
    assert_eq!(field.text, "Example");
    assert_ne!(field.generation, was, "a new field, so the window drops what the old one held");

    type_into(&mut app, "title", "ExampleXYZ");
    assert!(app.can_undo());
    app.dispatch(Action::Undo);
    assert_eq!(widget(&mut app, "title").text(), Some("Example"));
    assert_eq!(app.ui_screens.edit.text_field(&pick, "title", "Example").text, "Example");
    assert!(!app.tool_dirty(ToolKind::UiScreens));
    // Escape drops what was typed.
    type_into(&mut app, "title", "Gone");
    edit(&mut app, EditAction::DropText).unwrap();
    assert!(!app.tool_dirty(ToolKind::UiScreens));
}

/// A file changed on disk under unsaved edits: Revert screen puts back
/// the disk's doc, not the one first read, and the next save keeps the
/// change from outside (finding 3).
#[test]
fn revert_after_a_change_on_disk_takes_the_disks() {
    let t = Temp::new("revert-disk");
    let path = shipped(&t, SCREEN);
    let mut app = app(&t);
    edit(&mut app, EditAction::SetText { id: "title".into(), text: "Local draft".into() }).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("\"Example\"", "\"External\"")).unwrap();
    edit(&mut app, EditAction::Reload).unwrap();
    assert_eq!(widget(&mut app, "title").text(), Some("Local draft"));
    assert_eq!(app.ui_screens.edit.ours.changed_on_disk(), [SCREEN]);
    edit(&mut app, EditAction::Revert(None)).unwrap();
    assert_eq!(widget(&mut app, "title").text(), Some("External"));
    assert!(!app.tool_dirty(ToolKind::UiScreens));
    assert!(app.ui_screens.edit.ours.changed_on_disk().is_empty());
    edit(&mut app, EditAction::Move { id: "description".into(), dx: 2, dy: 0, merge: false }).unwrap();
    edit(&mut app, EditAction::Save).unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("External") && !saved.contains("Local draft"), "{saved}");
}

/// Closing UI Screens with two edited screens asks about each file, with
/// its own Save; Discard then drops only what is left (finding 6).
#[test]
fn closing_ui_screens_asks_about_each_edited_file() {
    use crate::app::Answer;
    use crate::app::pending_edits::{Item, PendingEdit};
    let t = Temp::new("close-two");
    let first = shipped(&t, SCREEN);
    let second = shipped(&t, "kit.choices");
    let mut app = app(&t);
    edit(&mut app, EditAction::SetText { id: "title".into(), text: "Example One".into() }).unwrap();
    show(&mut app, "kit.choices");
    edit(&mut app, EditAction::SetText { id: "title".into(), text: "ChoicesX".into() }).unwrap();
    app.dispatch(Action::CloseDoc(crate::app::Doc::Ui));
    let rows = app.pending_list().map(|l| l.edits.clone()).expect("held on the list");
    let screens: Vec<&str> = rows
        .iter()
        .filter_map(|e| match e {
            PendingEdit::Draft(d) => match &d.item {
                Item::UiScreen { screen } => Some(screen.as_str()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(screens, ["kit.choices", SCREEN]);
    app.save_pending_row(&rows[1]);
    assert!(std::fs::read_to_string(&first).unwrap().contains("Example One"));
    assert!(!std::fs::read_to_string(&second).unwrap().contains("ChoicesX"));
    assert_eq!(app.ui_screens.edit.dirty_screens(), ["kit.choices"]);
    assert_eq!(app.pending_list().map(|l| l.edits.len()), Some(1), "kit.choices is still asked about");
    app.resolve(Answer::Discard);
    assert!(!app.tool_dirty(ToolKind::UiScreens));
    assert!(std::fs::read_to_string(&first).unwrap().contains("Example One"));
}

/// File > Save (Cmd+S) on UI Screens is the inspector's Save: on while a
/// screen of ours is edited or typed into, off once saved, and off with
/// why when there is no checkout to write into (finding 12).
#[test]
fn file_save_saves_the_edited_screens() {
    use crate::app::Doc;
    let t = Temp::new("file-save");
    let path = shipped(&t, SCREEN);
    let mut app = app(&t);
    assert!(app.doc_save_action(Doc::Ui).is_none(), "nothing to save yet");
    edit(&mut app, EditAction::Select(Some("title".into()))).unwrap();
    type_into(&mut app, "title", "Example Saved");
    let save = app.doc_save_action(Doc::Ui).expect("an edited screen saves");
    assert!(matches!(save, Action::UiEdit(EditAction::Save)), "{save:?}");
    assert_eq!(app.ui_save_off(), None);
    app.dispatch(save);
    assert!(std::fs::read_to_string(&path).unwrap().contains("Example Saved"));
    assert!(app.doc_save_action(Doc::Ui).is_none());

    app.ui_screens.edit.ours.set_checkout(None);
    edit(&mut app, EditAction::SetText { id: "title".into(), text: "Kept".into() }).unwrap();
    assert!(app.ui_save_off().is_some_and(|why| why.contains("checkout")));
}

/// A refused save says the edits stay, not that the edit failed, and the
/// refusal stays with its screen: another screen shows none (finding 19).
#[test]
fn a_refused_save_keeps_its_edits_and_its_screen() {
    let t = Temp::new("save-refused");
    let mut app = app(&t);
    app.ui_screens.edit.ours.set_checkout(None);
    edit(&mut app, EditAction::SetText { id: "title".into(), text: "Kept".into() }).unwrap();
    assert!(!app.ui_screens.edit.last_error_saving);
    let e = edit(&mut app, EditAction::Save).unwrap_err();
    assert!(e.contains("stay in memory"), "{e}");
    assert!(app.ui_screens.edit.last_error_saving, "a save's refusal");
    assert!(app.tool_dirty(ToolKind::UiScreens));
    show(&mut app, "kit.choices");
    assert_eq!(app.ui_screens.edit.last_error, None, "the refusal was the other screen's");
    assert!(app.tool_dirty(ToolKind::UiScreens));
}

/// The tab's unsaved mark is every screen's edits, so its title names the
/// edited screen while it is not the one open in it (finding 20).
#[test]
fn the_tab_names_the_edited_screen_when_another_shows() {
    use crate::app::Doc;
    let t = Temp::new("tab-title");
    let mut app = app(&t);
    edit(&mut app, EditAction::SetText { id: "title".into(), text: "Example One".into() }).unwrap();
    assert_eq!(app.doc_title(Doc::Ui), format!("Menus and HUD · {SCREEN} changed"));
    open_link(&mut app, SCREEN);
    let edited = app.doc_title(Doc::Ui);
    assert!(edited.starts_with(&format!("{SCREEN} / ")) && !edited.contains("changed"), "the edited screen is the one open: {edited}");
    open_link(&mut app, "kit.choices");
    let title = app.doc_title(Doc::Ui);
    assert!(title.starts_with("kit.choices / "), "{title}");
    assert!(title.ends_with(&format!(" · {SCREEN} changed")), "{title}");
    assert!(app.doc_dirty(Doc::Ui));
}

/// Goes to `screen` by its link, as a press on it anywhere does.
fn open_link(app: &mut App, screen: &str) {
    use crate::app::frame::{Link, NodeType, Scope};
    let address = crate::app::graph::Address::Other { kind: "screen".into(), rest: format!("ui/{screen}") };
    app.frame.chain.hop(Link { address, lens: "primary".into(), selection: None, scope: Scope::Everywhere });
    app.sync_bench();
    assert!(app.frame.chain.current().is_some_and(|link| NodeType::of(&link.address) == NodeType::SCREEN), "the link stays in front");
}

/// Opening the screen that is picked keeps the state it is in. Picking
/// another, or asking for a folder, gives the tab back to all of them.
#[test]
fn a_link_keeps_the_state_picked_and_gives_way_to_another_pick() {
    use crate::app::ui_screens::{Browse, Root};
    let t = Temp::new("leave-screen");
    let mut app = app(&t);
    let states = app.ui_screens.states().0;
    let last = states.last().cloned().flatten().unwrap();
    assert!(states.len() > 1);
    let pick = Pick::Native { screen: SCREEN.into(), state: last };
    app.dispatch(Action::UiPick(pick.clone()));
    open_link(&mut app, SCREEN);
    assert_eq!(app.ui_screens.pick, Some(pick.clone()));
    app.dispatch(Action::UiPick(Pick::Native { screen: SCREEN.into(), state: states[0].clone().unwrap() }));
    assert!(app.frame.chain.current().is_some(), "another state of it");
    show(&mut app, "kit.choices");
    assert!(app.frame.chain.current().is_none());
    open_link(&mut app, "kit.choices");
    app.dispatch(Action::UiBrowse(Some(Browse::root(Root::Ours))));
    assert!(app.frame.chain.current().is_none());
    assert_eq!(app.front_doc(), Some(crate::app::Doc::Ui));
}
