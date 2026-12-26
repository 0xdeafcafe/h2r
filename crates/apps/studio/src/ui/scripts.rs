//! The Scripts tab of the Map workspace (docs/apps/studio/rich-editors.md,
//! "Scripts"). The list panel searches the globals and scripts (name matches
//! first, then source lines; Up, Down and Enter from the search), and folds
//! the expression box, the builtins, the recordings and the documentation
//! listing under them. The source panel shows the selected definition with
//! every name a link, **Back**, what it refers to and what uses it. **Edit**
//! starts a draft of it, kept while other definitions are shown: **Save**
//! checks it and writes the local map's script tables (`app::script_edit`),
//! **Check** only reports, **Apply to test** updates the active test, and a
//! problem's row puts the cursor on it. "Open in VS Code" and "Open in Zed"
//! write the scripts as a working copy and open it there (`app::external`).
//! **Ask AI** sends the draft and the request to the Chat, which edits
//! through `script.*`. The search, the drafts and the history are
//! `app::scripts::nav`; this file draws.

use dear_imgui_rs::{
    InputTextCallback, InputTextMultilineFlags, ItemHoveredFlags, Key, ListClipper, MouseButton,
    MouseCursor, StyleColor, Ui,
};
use hs::{Item, NameFrom};
use scenario_edit::layout;

use crate::app::panel_state::Panel;
use crate::app::script_edit::{Outcome, Refusal, Report};
use crate::app::external;
use crate::app::scripts::nav::code::{self, Analysis, Language};
use crate::app::scripts::nav::{self, Asked, Draft, Filter, Key as DraftKey};
use crate::app::scripts::{Entry, LinkKind, Loaded, Target};
use crate::app::{Action, App, Doc, ScriptAction};
use crate::theme::{self, Fonts, icon};
use crate::ui::game_script::{self, Caret};
use crate::ui::{controls, states};

#[path = "script_ai.rs"]
mod ai_edit;

/// The tab's own state: the searches and the way back. The drafts are
/// `app::ScriptsTool`'s.
#[derive(Default)]
pub struct ScriptsUi {
    pub filter: String,
    shown: Filter,
    pub builtins: String,
    /// The recording shown under Recordings (an index into the block).
    pub recording: Option<usize>,
    history: nav::History,
    /// The map the history is of.
    map: String,
    /// The definition Ask AI's state is for.
    ai_for: Option<DraftKey>,
    ai: ai_edit::DraftAi,
    /// The expression box (**Evaluate in game**).
    pub expression: String,
    /// A source line to mark: a search hit's, and whether to scroll to it.
    mark: Option<(Item, usize, bool)>,
    /// The language service and what it said of the source showing.
    code: Code,
    insert: InsertPick,
    /// The row to scroll the list to once it is selected (the keys moved
    /// there).
    follow_list: Option<Item>,
}

/// The language service for the map as it is, and the last source it read.
#[derive(Default)]
struct Code {
    /// The map, compiles, undo steps and scenario revision `language` is of.
    stamp: (String, u64, (usize, usize), u64),
    language: Option<Language>,
    /// The definition, the other definitions' headers, the text and its
    /// colours and problems.
    read: Option<(DraftKey, String, String, Analysis)>,
}

impl Code {
    /// The language, the headers ahead of `key`'s text and what `text`
    /// reads as; worked out again only when one of them changed.
    fn read(&mut self, app: &App, l: &Loaded, key: &DraftKey, text: &str) -> (&Language, &str, &Analysis) {
        let depth = app.scripts.edit.as_ref().map_or((0, 0), |d| d.depth());
        let stamp = (l.map.clone(), app.scripts.compiles, depth, app.session.world_rev());
        if self.stamp != stamp || self.language.is_none() {
            self.stamp = stamp;
            self.language = Some(Language::new(external::context(l, app.session.scenario())));
            self.read = None;
        }
        let language = self.language.as_ref().expect("built above");
        if self.read.as_ref().is_none_or(|(k, _, t, _)| k != key || t != text) {
            let ahead = match self.read.take() {
                Some((k, ahead, ..)) if k == *key => ahead,
                _ => language.declarations(l, key),
            };
            let analysis = language.source(&ahead, text).analyse();
            self.read = Some((key.clone(), ahead, text.to_owned(), analysis));
        }
        let (_, ahead, _, analysis) = self.read.as_ref().expect("read above");
        (language, ahead, analysis)
    }
}

/// **Insert**'s search and the row picked.
#[derive(Default)]
struct InsertPick {
    query: String,
    picked: usize,
    focus: bool,
}

/// What a compile of `draft` did, when the last one was its own.
fn outcome_of<'a>(app: &'a App, draft: &Draft) -> Option<&'a Outcome> {
    let asked = draft.asked?;
    (app.scripts.compiles == asked.compile)
        .then_some(app.scripts.compile.as_ref())
        .flatten()
}

/// Brings the drafts up to the map's sources, and the history up to the
/// selection.
fn sync(app: &App, st: &mut ScriptsUi, l: &Loaded) {
    if st.map != l.map {
        st.map.clone_from(&l.map);
        st.history.clear();
        st.mark = None;
    }
    st.history.note(app.scripts.selected);
    for (key, draft) in app.scripts.drafts.borrow_mut().iter_mut() {
        if key.map != l.map {
            continue;
        }
        let Some(e) = l.entries.iter().find(|e| DraftKey::of(&l.map, e) == *key) else {
            continue;
        };
        let saved = app.script_draft_saved(draft);
        if saved || e.source.source != draft.base {
            draft.follow(&e.source.source, saved);
        }
    }
}

/// The list panel: the search, the definitions, and the tools folded
/// under them.
pub fn list(
    ui: &Ui,
    app: &App,
    st: &mut ScriptsUi,
    _fonts: &Fonts,
    dialogs: bool,
    actions: &mut Vec<Action>,
) {
    let l = match app.scripts_loaded() {
        Ok(l) => l,
        Err(_) => {
            // No map, or why its scripts did not read.
            if !states::panel(ui, app, Panel::Scripts) {
                return;
            }
            ui.spacing();
            if theme::fold(ui, "Recordings##scripts-recordings", false) {
                recordings(ui, app, None, st, actions);
            }
            theme::section(ui, "Script documentation");
            doc_row(ui, app, None, dialogs, actions);
            return;
        }
    };
    sync(app, st, l);
    ui.text_disabled(format!(
        "{} scripts · {} globals · {} free nodes",
        l.tables.scripts().len(),
        l.tables.globals().len(),
        l.free_nodes(),
    ));
    if ui.is_item_hovered() {
        ui.tooltip_text(format!(
            "Of {} node slots. Read with {}",
            hs::RETAIL_NODES,
            l.executable
        ));
    }
    external_row(ui, app, l, actions);
    definitions(ui, app, st, l, actions);
    orphaned_drafts(ui, app, l);
    ui.spacing();
    if theme::fold(ui, "Evaluate in game##scripts-eval-fold", false) {
        eval_row(ui, app, st, actions);
    }
    if theme::fold(ui, "Builtins##scripts-builtins", false) {
        builtins(ui, l, st);
    }
    if theme::fold(ui, "Recordings##scripts-recordings", false) {
        recordings(ui, app, Some(l), st, actions);
    }
    if theme::fold(ui, "Script documentation##scripts-doc-fold", false) {
        doc_row(ui, app, Some(l), dialogs, actions);
    }
}

/// Drafts of definitions the map no longer has. No definition shows them,
/// and project history refuses a switch while they are held.
fn orphaned_drafts(ui: &Ui, app: &App, l: &Loaded) {
    let mut drafts = app.scripts.drafts.borrow_mut();
    let gone: Vec<DraftKey> = drafts
        .iter()
        .filter(|(k, d)| {
            k.map == l.map
                && d.changed()
                && !l.entries.iter().any(|e| DraftKey::of(&l.map, e) == **k)
        })
        .map(|(k, _)| k.clone())
        .collect();
    for key in gone {
        ui.text_colored(theme::WARN, format!("{} has a draft but left the map", key.name));
        let id = format!("{}-{}", key.global, key.name);
        if controls::ghost(ui, "Copy draft", &format!("script-orphan-copy-{id}"))
            && let Some(d) = drafts.get(&key)
        {
            crate::ui::interact::set_system_text(ui, &d.text);
        }
        controls::same_line_if_fits(ui, "Discard draft");
        if controls::ghost(ui, "Discard draft", &format!("script-orphan-discard-{id}")) {
            drafts.remove(&key);
        }
    }
}

/// The search, the kind switch and a row for every definition found.
fn definitions(
    ui: &Ui,
    app: &App,
    st: &mut ScriptsUi,
    l: &Loaded,
    actions: &mut Vec<Action>,
) {
    ui.set_next_item_width(-1.0);
    super::interact::find_here(ui, super::interact::Panel::Scripts);
    ui.input_text("##scripts-filter", &mut st.filter)
        .hint(format!("{} Search names and source", icon::SEARCH))
        .build();
    let searching = ui.is_item_active();
    let entered = ui.is_item_deactivated() && ui.is_key_pressed(Key::Enter);
    const KINDS: [Filter; 3] = [Filter::All, Filter::Scripts, Filter::Globals];
    let at = KINDS.iter().position(|k| *k == st.shown).unwrap_or(0);
    if let Some(i) = controls::segmented(ui, &["All", "Scripts", "Globals"], "scripts-kind", at) {
        st.shown = KINDS[i];
    }
    let hits = nav::search(&l.entries, &st.filter, st.shown);
    let selected = app.scripts.selected;
    let moved = if searching && ui.is_key_pressed(Key::DownArrow) {
        nav::step(&hits, selected, 1)
    } else if searching && ui.is_key_pressed(Key::UpArrow) {
        nav::step(&hits, selected, -1)
    } else if entered {
        nav::step(&hits, selected, 0)
    } else {
        None
    };
    if let Some(item) = moved {
        st.follow_list = Some(item);
        st.mark = hits
            .iter()
            .find(|h| h.item == item)
            .and_then(|h| h.line.as_ref())
            .map(|(n, _)| (item, *n, true));
        actions.push(Action::Script(ScriptAction::Select(item)));
    }
    // A scenario with none says so in the source pane, the large one;
    // the list says only that a search hides every row.
    if hits.is_empty() && !l.entries.is_empty() {
        states::empty(ui, "Nothing matches the search");
    }
    let ordered = st.filter.trim().is_empty();
    let mut section = None;
    for h in &hits {
        let e = &l.entries[h.entry];
        let global = matches!(h.item, Item::Global(_));
        // A search orders by how well each matches, across both kinds.
        if ordered && section != Some(global) {
            theme::section(ui, if global { "Globals" } else { "Scripts" });
            section = Some(global);
        }
        let unsaved = app
            .scripts
            .drafts
            .borrow()
            .get(&DraftKey::of(&l.map, e))
            .is_some_and(Draft::changed);
        let meta = if global {
            e.type_name.clone()
        } else {
            format!("{} · {}", e.kind, e.type_name)
        };
        let dot = if unsaved { "\u{2022} " } else { "" };
        let name = format!("{dot}{}", e.source.name);
        let on = selected == Some(h.item);
        let clicked = ui.selectable_config(format!("{name}##script-{:?}", h.item)).selected(on).build();
        // The type is secondary: right-aligned in the row, in a quieter
        // colour, apart from the name.
        {
            let ([x0, y0], [x1, y1]) = (ui.item_rect_min(), ui.item_rect_max());
            let room = x1 - x0 - ui.calc_text_size(&name)[0] - 16.0;
            if room > 24.0 {
                let meta = theme::fit(ui, &meta, room);
                let at = [x1 - ui.calc_text_size(&meta)[0] - 4.0, y0 + ((y1 - y0 - ui.text_line_height()) * 0.5).round()];
                ui.get_window_draw_list().add_text(at, theme::FAINT, &meta);
            }
        }
        if unsaved && ui.is_item_hovered() {
            ui.tooltip_text("It has an unsaved draft");
        }
        if on && st.follow_list == Some(h.item) {
            st.follow_list = None;
            ui.set_scroll_here_y(0.5);
        }
        if let Some((n, text)) = &h.line {
            ui.text_disabled(format!("    {}: {text}", n + 1));
        }
        if clicked {
            st.mark = h.line.as_ref().map(|(n, _)| (h.item, *n, true));
            if !on {
                actions.push(Action::Script(ScriptAction::Select(h.item)));
            }
        }
    }
}

/// The map's recorded animations: each with its length, and for the picked
/// one the scripts that play it, its initial state and every event. Read
/// only (docs/apps/studio/rich-editors.md, "Recordings").
fn recordings(
    ui: &Ui,
    app: &App,
    l: Option<&Loaded>,
    st: &mut ScriptsUi,
    actions: &mut Vec<Action>,
) {
    use crate::app::recordings::NONE;
    let rows = match app.recordings_loaded() {
        Ok(rows) => rows,
        Err(why) => {
            ui.text_disabled(why);
            return;
        }
    };
    if rows.is_empty() {
        ui.text_disabled(NONE);
        return;
    }
    for (i, r) in rows.iter().enumerate() {
        let events = match &r.decoded {
            Ok(d) => format!("{} events", d.events.len()),
            Err(_) => "does not read".to_owned(),
        };
        let label = format!(
            "{}  {} ticks · {events}##recording-{i}",
            r.recorded.name, r.recorded.ticks
        );
        if ui
            .selectable_config(label)
            .selected(st.recording == Some(i))
            .build()
        {
            st.recording = Some(i);
        }
    }
    let Some((i, r)) = st
        .recording
        .and_then(|i| rows.get(i).map(|r| (i, r)))
    else {
        return;
    };
    theme::section(ui, &r.recorded.name);
    ui.text_disabled(format!(
        "stream version {} · control version {} · {} bytes",
        r.recorded.version,
        r.recorded.control_version,
        r.recorded.stream.len()
    ));
    let users = l.map(|l| l.recording_uses(rows, i));
    if users.as_ref().is_none_or(Vec::is_empty) {
        ui.text_disabled(if users.is_some() {
            "No script plays it."
        } else {
            "Which scripts play it needs the scripts, which need the game's executable."
        });
    } else if let Some(users) = users {
        ui.text_disabled(format!(
            "Played by {}",
            users
                .iter()
                .map(|(_, name, n)| format!("{name} ×{n}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    play_row(ui, app, r, actions);
    let d = match &r.decoded {
        Ok(d) => d,
        Err(why) => {
            states::failed(ui, "The recording could not be read", why);
            return;
        }
    };
    ui.text_disabled(format!(
        "Starts from: {}",
        fields_text(&d.initial.fields)
    ));
    let clipper = ListClipper::new(d.events.len()).begin(ui);
    for k in clipper.iter() {
        let e = &d.events[k];
        ui.text(format!(
            "{:>5}  {}  {}",
            e.tick,
            e.name,
            fields_text(&e.fields)
        ));
    }
    if d.trailing > 0 {
        ui.text_disabled(format!("{} bytes follow the end event.", d.trailing));
    }
}

/// **Play on unit** (the first player's): the paired game plays the
/// recording and the Scene viewport draws the path the unit takes.
fn play_row(ui: &Ui, app: &App, r: &crate::app::recordings::Row, actions: &mut Vec<Action>) {
    let paired = app
        .pairing
        .published
        .as_ref()
        .is_some_and(|s| s["state"] == "connected");
    let disabled = theme::off(
        ui,
        if !paired {
            Some("Needs a paired game running")
        } else if r.decoded.is_err() {
            Some("This recording did not decode")
        } else {
            None
        },
    );
    if crate::theme::ButtonKind::Secondary.draw(ui, format!("{} Play on unit##recording-play", icon::RUN)) {
        actions.push(Action::Script(ScriptAction::PlayRecording {
            name: r.recorded.name.clone(),
            player: 0,
        }));
    }
    disabled.end();
    ui.same_line();
    ui.text_disabled(if paired {
        "on player 0, in the paired game"
    } else {
        "pair with a game to play it"
    });
}

fn fields_text(fields: &[hs::recording::Named]) -> String {
    use hs::recording::Value;
    fields
        .iter()
        .map(|(name, v)| {
            let v = match v {
                Value::Unsigned(n) => format!("{n:#x}"),
                Value::Signed(n) => n.to_string(),
                Value::Reals(r) => format!(
                    "({})",
                    r.iter().map(|f| format!("{f:.3}")).collect::<Vec<_>>().join(", ")
                ),
            };
            format!("{name} {v}")
        })
        .collect::<Vec<_>>()
        .join("  ")
}

/// The expression box and **Evaluate in game**: the paired game compiles
/// the expression against the loaded map's scripts and answers its value
/// (`hs.eval`); the last answer shows under the box.
fn eval_row(ui: &Ui, app: &App, st: &mut ScriptsUi, actions: &mut Vec<Action>) {
    let paired = app
        .pairing
        .published
        .as_ref()
        .is_some_and(|s| s["state"] == "connected");
    ui.set_next_item_width(-1.0);
    ui.input_text("##scripts-eval", &mut st.expression)
        .hint(format!("{} An expression, such as (+ 1 2)", icon::RUN))
        .build();
    let disabled = theme::off(
        ui,
        if !paired {
            Some("Needs a paired game running")
        } else if st.expression.trim().is_empty() {
            Some("Type an expression first")
        } else {
            None
        },
    );
    if crate::theme::ButtonKind::Secondary.draw(ui, "Evaluate in game##scripts-eval-run") {
        actions.push(Action::Script(ScriptAction::Eval {
            expression: st.expression.trim().to_owned(),
            ty: None,
        }));
    }
    disabled.end();
    if ui.is_item_hovered() {
        ui.tooltip_text(
            "Compile the expression and run it in the paired game, over a snapshot of the globals",
        );
    }
    // The notice is a banner that starts at the row's left: on its own line.
    if !paired {
        states::stale_line(ui, "No game paired: pair with one to evaluate");
    }
    match &app.scripts.evaluated {
        Some((expression, Ok(value))) => ui.text_wrapped(format!("{expression}  ->  {value}")),
        Some((expression, Err(why))) => {
            states::failed(ui, &format!("The game did not evaluate {expression}"), why);
        }
        None => {}
    }
}

/// "Open in" VS Code or Zed, and the working copy's state.
fn external_row(ui: &Ui, app: &App, l: &Loaded, actions: &mut Vec<Action>) {
    if let Some(_list) = controls::menu(
        ui,
        "Open in",
        "scripts-external-menu",
        "Write every script and global to a working copy and open it in an outside editor",
    ) {
        if ui.selectable("VS Code") {
            actions.push(Action::Script(ScriptAction::OpenInEditor(Some("code"))));
        }
        if ui.selectable("Zed") {
            actions.push(Action::Script(ScriptAction::OpenInEditor(Some("zed"))));
        }
    }
    ui.same_line();
    states::help(
        ui,
        "scripts-external",
        "The working copy opens at the script shown. The extension checks it against this \
         map's builtins and names, and asks ick where a name is used; install it with \
         h2 rules editors install. Each save there comes back here, and Compile working copy \
         writes what it changed into the map.",
    );
    let Some(w) = app.scripts.external.as_ref().filter(|w| w.map == l.map) else {
        return;
    };
    ui.text_disabled(format!("{} {}", icon::FILE, w.path.display()));
    let color = if w.changes.is_empty() { theme::DIM } else { theme::WARN };
    ui.text_colored(color, w.summary());
    if w.stale {
        ui.text_colored(
            theme::WARN,
            "The map's scripts changed since the working copy was written; ick left your edits in it.",
        );
    }
    let nothing = (w.changes.changed.is_empty() && w.changes.added.is_empty())
        .then_some("The working copy holds no edits");
    if controls::action_off(ui, "Compile working copy", "scripts-compile-working", nothing) {
        actions.push(Action::Script(ScriptAction::CompileWorking));
    }
    controls::same_line_if_fits(ui, "Apply to test");
    if controls::action_off(ui, "Apply to test", "apply-working-script", app.can_apply_script_to_test().err()) {
        actions.push(Action::Script(ScriptAction::ApplyWorkingToTest));
    }
    // A compile no draft here asked for is the working copy's (or the
    // API's).
    let drafted = app.scripts
        .drafts
        .borrow()
        .values()
        .any(|d| d.asked.is_some_and(|a| a.compile == app.scripts.compiles));
    if !drafted {
        match &app.scripts.compile {
            None => {}
            Some(Outcome::Done(r)) => report(ui, r),
            Some(Outcome::Failed(Refusal::Problems(messages))) => {
                for m in messages {
                    ui.text_colored(theme::ERROR, format!("{} {m}", icon::ALERT));
                }
            }
            Some(Outcome::Failed(other)) => {
                states::failed(ui, "The script was not compiled", other.line());
            }
        }
    }
}

fn builtins(ui: &Ui, l: &Loaded, st: &mut ScriptsUi) {
    let count = l.naming.len();
    let by =
        |want: fn(Option<NameFrom>) -> bool| (0..count).filter(|&i| want(l.naming.from(i))).count();
    ui.text_disabled(format!(
        "{} named by this scenario's scripts · {} by the documentation · {} unnamed",
        by(|f| f == Some(NameFrom::Map)),
        by(|f| matches!(f, Some(NameFrom::Doc(_)))),
        by(|f| f.is_none()),
    ));
    ui.text_disabled("An unnamed builtin shows as #builtin:<index>; nothing guesses a name.");
    ui.set_next_item_width(-1.0);
    ui.input_text("##scripts-builtins-filter", &mut st.builtins)
        .hint(format!("{} Filter builtins", icon::SEARCH))
        .build();
    let want = st.builtins.to_lowercase();
    let rows: Vec<(usize, String)> = (0..count)
        .filter_map(|i| {
            let call = l.naming.call_form(&l.catalog, i).ok()?;
            let returns = l
                .catalog
                .function(i as u16)
                .ok()
                .and_then(|f| l.catalog.type_name(f.return_type()).ok())
                .unwrap_or("?");
            let row = format!("{call} returns {returns}");
            (want.is_empty() || row.to_lowercase().contains(&want)).then_some((i, row))
        })
        .collect();
    let clipper = ListClipper::new(rows.len()).begin(ui);
    for k in clipper.iter() {
        let (i, row) = &rows[k];
        let from = l.naming.from(*i);
        let color = if from.is_none() {
            theme::DIM
        } else {
            theme::TEXT
        };
        ui.text_colored(color, row);
        if ui.is_item_hovered() {
            let mut tip = match from {
                Some(NameFrom::Map) => "Named by a call in this scenario's scripts.".to_owned(),
                Some(NameFrom::Doc(d)) => {
                    let mut t =
                        "Named by the script documentation: its return and parameter types match."
                            .to_owned();
                    if let Some(Ok(doc)) = l.doc.as_ref().map(|(_, d)| d)
                        && let Some(e) = doc.functions.get(d)
                        && !e.description.is_empty()
                    {
                        t.push_str("\n\n");
                        t.push_str(&e.description);
                    }
                    t
                }
                None => {
                    "No scenario calls it and no documentation entry fits its signature.".to_owned()
                }
            };
            if let Ok(f) = l.catalog.function(*i as u16) {
                if f.flags() & 2 != 0 {
                    tip.push_str("\nIt reads its own arguments: the parameter list is not its whole signature.");
                }
                if let Some(u) = f.usage() {
                    tip.push_str(&format!("\nUsage text in the executable: {u}"));
                }
            }
            ui.set_item_tooltip(tip);
        }
    }
}

/// The script documentation listing: where it is, what it named, and a
/// file picker.
fn doc_row(ui: &Ui, app: &App, l: Option<&Loaded>, dialogs: bool, actions: &mut Vec<Action>) {
    ui.text_wrapped(
        "Names for builtins no script calls can come from the editing kit's script \
         documentation (hs_doc). It is read from your copy each time and never stored.",
    );
    match &app.scripts.doc_path {
        None => ui.text_disabled("None chosen."),
        Some(p) => ui.text_disabled(format!("{} {}", icon::FILE, p.display())),
    }
    match l.and_then(|l| l.doc.as_ref().map(|d| (l, d))) {
        Some((_, (_, Err(e)))) => {
            states::failed(ui, "The documentation file could not be read", e);
        }
        Some((l, (_, Ok(doc)))) => {
            if let Some(r) = &l.naming.report {
                ui.text_disabled(format!(
                    "{} entries ({} without a fixed signature) · {} agree with this scenario · {} builtins named",
                    r.functions, r.without_signature, r.anchors, r.named
                ));
                if !r.disagree.is_empty() {
                    ui.text_colored(
                        theme::WARN,
                        format!(
                            "{} entries name a builtin with other types: {}",
                            r.disagree.len(),
                            r.disagree.join(", ")
                        ),
                    );
                }
            }
            if !doc.unreadable.is_empty() {
                ui.text_disabled(format!(
                    "{} signature lines did not read",
                    doc.unreadable.len()
                ));
            }
        }
        None => {}
    }
    let pick = theme::off_if(ui, !dialogs, "File dialogs are not available here");
    if crate::theme::ButtonKind::Secondary.draw(ui, format!("{} Choose…##scripts-doc", icon::FOLDER_OPEN))
        && let Some(p) = crate::ui::file_dialog::FileDialog::new()
            .set_title("Script documentation (hs_doc)")
            .add_filter("Text", &["txt"])
            .pick_file()
    {
        actions.push(Action::Script(ScriptAction::SetDoc(Some(p))));
    }
    pick.end();
    if app.scripts.doc_path.is_some() {
        ui.same_line();
        if crate::theme::ButtonKind::Secondary.draw(ui, format!("{} Clear##scripts-doc-clear", icon::CLOSE)) {
            actions.push(Action::Script(ScriptAction::SetDoc(None)));
        }
    }
}

/// The source panel: the selected definition, as the map has it or as the
/// draft has it.
pub fn source(
    ui: &Ui,
    app: &App,
    st: &mut ScriptsUi,
    fonts: &Fonts,
    actions: &mut Vec<Action>,
) {
    let l = match app.scripts_loaded() {
        Ok(l) => l,
        Err(_) => {
            states::panel(ui, app, Panel::Inspector);
            return;
        }
    };
    sync(app, st, l);
    if l.entries.is_empty() {
        states::empty(ui, "This scenario has no scripts or globals. Its level runs with no script of its own");
        return;
    }
    let Some(e) = app.scripts.selected.and_then(|i| l.entry(i)) else {
        states::panel(ui, app, Panel::Inspector);
        return;
    };
    let key = DraftKey::of(&l.map, e);
    if st.ai_for.as_ref() != Some(&key) {
        st.ai_for = Some(key.clone());
        st.ai.clear();
    }
    header(ui, app, st, fonts, l, e, &key, actions);
    let drafting = app.scripts.drafts.borrow().contains_key(&key);
    if drafting {
        draft_view(ui, app, st, fonts, l, e, &key, actions);
    } else {
        if controls::action(ui, "Edit", "script-edit") {
            app.scripts.drafts.borrow_mut().insert(key.clone(), Draft::new(&e.source.source));
        }
        if ui.is_item_hovered() {
            ui.tooltip_text("Edit this definition's source here; Save checks it before updating the map");
        }
        undo_row(ui, app, actions);
        ui.separator();
        linked_source(ui, app, st, fonts, l, e, actions);
        outline(ui, app, l, e, actions);
    }
}

/// **Back**, the name, what it is, and where the draft stands.
fn header(
    ui: &Ui,
    app: &App,
    st: &mut ScriptsUi,
    fonts: &Fonts,
    l: &Loaded,
    e: &Entry,
    key: &DraftKey,
    actions: &mut Vec<Action>,
) {
    let back = st.history.last().and_then(|i| l.entry(i));
    if let Some(to) = back {
        if controls::ghost(ui, "Back", "script-back")
            && let Some(item) = st.history.back()
        {
            actions.push(Action::Script(ScriptAction::Select(item)));
        }
        ui.set_item_tooltip(&to.source.name);
        ui.same_line();
    }
    {
        let _font = ui.push_font(fonts.bold);
        ui.text(&e.source.name);
    }
    ui.same_line();
    ui.text_disabled(format!("{} · {} · {} nodes", e.kind, e.type_name, e.nodes));
    let drafts = app.scripts.drafts.borrow();
    if drafts.get(key).is_some_and(Draft::changed) {
        ui.text_colored(theme::WARN, format!("Unsaved draft · Save writes it to {}", l.map));
    } else {
        ui.text_disabled(format!("As {} has it", l.map));
    }
    if ui.is_item_hovered() {
        ui.tooltip_text(
            "Decompiling loses comments, formatting and the source filename",
        );
    }
    // The other drafts with changes, one press away.
    let others: Vec<(Item, &str)> = drafts
        .iter()
        .filter(|(k, d)| *k != key && k.map == l.map && d.changed())
        .filter_map(|(k, _)| l.entries.iter().find(|x| DraftKey::of(&l.map, x) == *k))
        .map(|x| (x.source.item, x.source.name.as_str()))
        .collect();
    for (i, (item, name)) in others.iter().enumerate() {
        if i > 0 {
            controls::same_line_if_fits(ui, name);
        }
        if controls::ghost(ui, &format!("\u{2022} {name}"), &format!("script-draft-{item:?}")) {
            actions.push(Action::Script(ScriptAction::Select(*item)));
        }
        ui.set_item_tooltip("It also has an unsaved draft");
    }
}

/// The compiles are the map document's steps while the Scripts surface
/// shows it (docs/apps/studio/studio-flow.md, "Shared patterns"): Undo and
/// Redo run on that document, as Cmd+Z does.
fn undo_row(ui: &Ui, app: &App, actions: &mut Vec<Action>) {
    let (undo, redo) = app.doc_can(Doc::Map);
    if !undo && !redo {
        return;
    }
    controls::same_line_if_fits(ui, "Undo compile");
    let off = (!undo).then_some("No compile to undo");
    if controls::action_off(ui, "Undo compile", "script-undo", off) {
        actions.push(Action::UndoDoc(Doc::Map));
    }
    controls::same_line_if_fits(ui, "Redo compile");
    let off = (!redo).then_some("No compile to redo");
    if controls::action_off(ui, "Redo compile", "script-redo", off) {
        actions.push(Action::RedoDoc(Doc::Map));
    }
}

/// The draft: its buttons, the text, and the problems.
fn draft_view(
    ui: &Ui,
    app: &App,
    st: &mut ScriptsUi,
    fonts: &Fonts,
    l: &Loaded,
    e: &Entry,
    key: &DraftKey,
    actions: &mut Vec<Action>,
) {
    let mut drafts = app.scripts.drafts.borrow_mut();
    let Some(d) = drafts.get_mut(key) else {
        return;
    };
    let mut close = false;
    let mut compile = None;
    let unchanged = (!d.changed()).then_some("The draft is the map's source");
    if controls::primary_action_off(ui, "Save script", "script-compile", unchanged) {
        compile = Some(true);
    }
    ui.set_item_tooltip("Check the source and save it into the local map as one undo step");
    controls::same_line_if_fits(ui, "Check");
    if controls::action(ui, "Check", "script-check") {
        compile = Some(false);
    }
    ui.set_item_tooltip("Report what saving would change (Cmd+Return)");
    controls::same_line_if_fits(ui, "Apply to test");
    let test = app.can_apply_script_to_test().err();
    if controls::action_off(ui, "Apply to test", "script-test-apply", test) {
        actions.push(Action::Script(ScriptAction::ApplyToTest { source: d.text.clone() }));
        d.asked = Some(Asked { compile: app.scripts.compiles + 1, revision: d.revision, apply: true });
    }
    if test.is_none() {
        ui.set_item_tooltip("Save the draft and reload the active test with it");
    }
    controls::same_line_if_fits(ui, "Insert");
    insert_picker(ui, &mut st.insert, &mut st.code, app, l, key, d);
    controls::same_line_if_fits(ui, "Revert");
    if controls::action_off(ui, "Revert", "script-revert", unchanged) {
        d.take_map(&e.source.source);
        st.ai.clear();
    }
    let leave = if d.changed() { "Discard draft" } else { "Close" };
    controls::same_line_if_fits(ui, leave);
    if controls::ghost(ui, leave, "script-edit-close") {
        close = true;
    }
    undo_row(ui, app, actions);
    if d.conflict {
        ui.text_colored(theme::WARN, "The map's version changed while you edited.");
        if controls::action(ui, "Take the map's", "script-take") {
            d.take_map(&e.source.source);
        }
        controls::same_line_if_fits(ui, "Keep mine");
        if controls::action(ui, "Keep mine", "script-keep") {
            d.keep(&e.source.source);
        }
    }

    // The text takes the room left over the problems.
    let rows = match outcome_of(app, d) {
        Some(Outcome::Failed(Refusal::Problems(m))) => m.len(),
        _ => st.code.read.as_ref().map_or(0, |r| r.3.problems.len()),
    };
    let line = ui.text_line_height_with_spacing();
    let below = (rows.min(6) as f32 + 3.0) * line;
    let height = (ui.content_region_avail()[1] - below).max(8.0 * line);
    let mut check = false;
    crate::theme::code_pane(ui, "script-code", height, || {
        check = editor(ui, fonts, &mut st.code, app, l, key, d);
    });
    if check {
        compile = Some(false);
    }
    if let Some(apply) = compile {
        actions.push(Action::Script(ScriptAction::Compile { source: d.text.clone(), apply }));
        d.asked = Some(Asked { compile: app.scripts.compiles + 1, revision: d.revision, apply });
    }
    st.ai.draw(ui, app, e, d, actions);
    problems(ui, app, &mut st.code, l, key, d);
    if close {
        drafts.remove(key);
        st.ai.clear();
    }
}

/// The draft's text: coloured, numbered and underlined, with completion at
/// the caret (as you type, or Ctrl+Space), hover and the signature of the
/// call being typed. Returns whether Cmd+Return asked for a check.
fn editor(
    ui: &Ui,
    fonts: &Fonts,
    code: &mut Code,
    app: &App,
    l: &Loaded,
    key: &DraftKey,
    d: &mut Draft,
) -> bool {
    let code_font = ui.push_font_with_size(Some(fonts.code), theme::EDITOR_CODE_SIZE);
    let lh = ui.text_line_height();
    let pad = ui.clone_style().frame_padding();
    let lines = d.text.split('\n').count().max(1);
    let widest = d.text.split('\n').map(|x| ui.calc_text_size(x)[0]).fold(0.0f32, f32::max);
    let gutter = game_script::gutter_width(ui, lines, pad[0]);
    let width = game_script::code_width(ui, gutter, widest, pad[0]);
    // One line more than the text, so the widget never scrolls itself: the
    // pane scrolls, and the colouring stays where the glyphs are.
    let height = ((lines + 1) as f32 * lh + 2.0 * pad[1]).max(ui.content_region_avail()[1] - 1.0);

    let io = ui.io();
    let cmd = io.key_ctrl() || io.key_super();
    let was_typing = d.caret.typing;
    let escape = was_typing && ui.is_key_pressed(Key::Escape);
    let keep = escape.then(|| d.text.clone());
    let menu_was_open = d.caret.menu.is_some();
    let mut swallow = None;
    let mut hold = None;
    if was_typing {
        if io.key_ctrl() && ui.is_key_pressed(Key::Space) {
            swallow = Some(' ');
            if menu_was_open {
                d.caret.menu = None;
            } else {
                let (language, ahead, _) = code.read(app, l, key, &d.text);
                d.caret.menu = language.source(ahead, &d.text).open(d.caret.at, true);
            }
        }
        if let Some(menu) = &mut d.caret.menu {
            if ui.is_key_pressed(Key::UpArrow) {
                menu.step(-1);
                hold = Some(d.caret.at);
            }
            if ui.is_key_pressed(Key::DownArrow) {
                menu.step(1);
                hold = Some(d.caret.at);
            }
        }
    }
    let accept = was_typing
        .then(|| d.caret.menu.as_ref().and_then(|m| m.choices.get(m.selected)).map(|c| c.edit.clone()))
        .flatten();

    // A change from outside the widget (an insertion, a completion clicked,
    // a problem) gives it the keyboard and is brought into view.
    let pending = d.caret.edit.is_some();
    let reveal = std::mem::take(&mut d.caret.reveal) || pending;
    if pending && !was_typing {
        ui.set_keyboard_focus_here();
    }
    let before = (d.text.clone(), d.caret.at);
    let mut accepted = false;
    let mut typed = None;
    let mut want = None;
    let [x, y] = ui.cursor_pos();
    {
        let _text = ui.push_style_color(StyleColor::Text, theme::HIDDEN_TEXT);
        let _frame = ui.push_style_color(StyleColor::FrameBg, theme::HIDDEN_TEXT);
        let _frame_hovered = ui.push_style_color(StyleColor::FrameBgHovered, theme::HIDDEN_TEXT);
        let _frame_active = ui.push_style_color(StyleColor::FrameBgActive, theme::HIDDEN_TEXT);
        let _caret = ui.push_style_color(StyleColor::InputTextCursor, theme::TEXT);
        let caret = Caret {
            want: &mut want,
            edit: &mut d.caret.edit,
            cursor: &mut d.caret.at,
            accept,
            accepted: &mut accepted,
            hold,
            swallow,
            typed: &mut typed,
        };
        ui.set_cursor_pos([x + gutter, y]);
        let id = format!("##script-edit-text-{}-{}-{}", key.global, key.name, d.widget);
        ui.input_text_multiline(id, &mut d.text, [width, height])
            .flags(InputTextMultilineFlags::ALLOW_TAB_INPUT | InputTextMultilineFlags::NO_HORIZONTAL_SCROLL)
            .callback(InputTextCallback::ALWAYS | InputTextCallback::CHAR_FILTER, caret)
            .build();
    }
    d.caret.typing = ui.is_item_active();
    // Cmd+Return leaves the widget in the frame it is pressed.
    let check = (d.caret.typing || ui.is_item_deactivated()) && cmd && ui.is_key_pressed(Key::Enter);
    let hovered = ui.is_item_hovered();
    let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
    let origin = [min[0] + pad[0], min[1] + pad[1]];

    // Escape closes the list, or leaves the text; it never throws the
    // typing away (Dear ImGui's Escape reverts a text widget).
    if let Some(kept) = keep {
        d.text = kept;
        d.caret.at = d.caret.at.min(d.text.len());
        if menu_was_open {
            d.caret.menu = None;
            // Back into the text, where the cursor was.
            d.caret.edit = Some(crate::app::rules_edit::Edit::to(d.text.clone(), d.caret.at));
        }
    }
    while !d.text.is_char_boundary(d.caret.at.min(d.text.len())) {
        d.caret.at -= 1;
    }
    d.caret.at = d.caret.at.min(d.text.len());
    let changed = d.text != before.0;
    if changed {
        d.revision += 1;
    }

    let (language, ahead, analysis) = code.read(app, l, key, &d.text);
    let source = language.source(ahead, &d.text);
    if accepted {
        d.caret.menu = None;
    } else if !escape && (changed || d.caret.at != before.1 || typed.is_some()) {
        d.caret.menu = source.menu(d.caret.at, typed, d.caret.menu.as_ref());
    }

    game_script::frame(ui, [min[0] - gutter, min[1]], max);
    game_script::current_line(ui, &d.text, d.caret.at, [min[0] - gutter, origin[1]], max[0], lh);
    let marked: Vec<(usize, &str)> = analysis
        .problems
        .iter()
        .map(|p| (p.line as usize - 1, p.severity))
        .collect();
    game_script::line_numbers(ui, &d.text, d.caret.at, &marked, [min[0] - gutter, origin[1]], gutter, pad[0], lh);
    game_script::paint(ui, &d.text, &analysis.spans, origin, lh);
    let under: Vec<(usize, usize, &str)> =
        analysis.problems.iter().map(|p| (p.start, p.end, p.severity)).collect();
    game_script::underline(ui, &d.text, &under, origin, lh);
    if reveal || (d.caret.typing && d.caret.at != before.1) {
        game_script::follow_caret(ui, &d.text, d.caret.at, origin, lh, reveal);
    }
    let at = game_script::caret_point(ui, &d.text, d.caret.at, origin, lh);
    let under_mouse = (hovered && !ui.is_mouse_down(MouseButton::Left))
        .then(|| game_script::byte_under(ui, &d.text, origin, lh, ui.io().mouse_pos()));
    drop(code_font);

    let mut chosen = None;
    if let Some(menu) = &d.caret.menu {
        let rows: Vec<(&str, &str)> =
            menu.choices.iter().map(|c| (c.label.as_str(), c.detail.as_str())).collect();
        let doc = menu.choices.get(menu.selected).map_or("", |c| c.doc.as_str());
        let follow = hold.is_some() || !menu_was_open;
        chosen = game_script::caret_menu(ui, fonts, "##script-menu", at, None, &rows, menu.selected, follow, doc)
            .and_then(|i| menu.choices.get(i))
            .map(|c| c.edit.clone());
    } else if let Some(byte) = under_mouse {
        let said: Vec<(String, &str)> = analysis
            .problems
            .iter()
            .filter(|p| p.start <= byte && byte <= p.end)
            .map(|p| (p.message.clone(), p.severity))
            .collect();
        let blocks = source
            .hover(byte)
            .map(|h| crate::app::rules_edit::hover_blocks(&h))
            .unwrap_or_default();
        if !said.is_empty() || !blocks.is_empty() {
            ui.tooltip(|| {
                let width = game_script::popup_width(ui);
                for (message, severity) in &said {
                    let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + width);
                    ui.text_colored(theme::severity_colour(severity), message);
                }
                game_script::doc_blocks(ui, fonts, &blocks, width);
            });
        }
    }
    if let Some(edit) = chosen {
        d.apply(edit);
    }
    check
}

/// **Insert**: a search over the scripts, globals, builtins and scenario
/// names; Enter or a click puts the pick in at the cursor, a call with its
/// first argument selected.
fn insert_picker(
    ui: &Ui,
    pick: &mut InsertPick,
    code: &mut Code,
    app: &App,
    l: &Loaded,
    key: &DraftKey,
    d: &mut Draft,
) {
    const POPUP: &str = "##script-insert";
    if controls::picker(ui, "Insert", "script-insert") {
        *pick = InsertPick { focus: true, ..InsertPick::default() };
        crate::ui::controls::open_popup_below(ui, POPUP);
    }
    ui.set_item_tooltip("Search scripts, globals, builtins and names, and put one in at the cursor");
    let Some(_popup) = crate::ui::controls::begin_popup_below(ui, POPUP) else {
        return;
    };
    let width = 460.0f32.min(ui.main_viewport().work_size()[0] * 0.8);
    if std::mem::take(&mut pick.focus) {
        ui.set_keyboard_focus_here();
    }
    ui.set_next_item_width(width);
    let typed = ui
        .input_text("##script-insert-search", &mut pick.query)
        .hint(format!("{} Search what can go here", icon::SEARCH))
        .build();
    let (language, ..) = code.read(app, l, key, &d.text);
    let found = language.insertions(l, &pick.query);
    if typed {
        pick.picked = 0;
    }
    let mut moved = typed;
    if ui.is_key_pressed(Key::DownArrow) {
        pick.picked = (pick.picked + 1).min(found.len().saturating_sub(1));
        moved = true;
    }
    if ui.is_key_pressed(Key::UpArrow) {
        pick.picked = pick.picked.saturating_sub(1);
        moved = true;
    }
    if found.is_empty() {
        ui.text_disabled("Nothing matches.");
        return;
    }
    let mut take = ui.is_key_pressed(Key::Enter).then_some(pick.picked);
    let row = ui.text_line_height_with_spacing();
    theme::bounded_list(ui, "##script-insert-list", width, row, found.len(), 16, || {
        let clipper = ListClipper::new(found.len()).begin(ui);
        for i in clipper.iter() {
            let item = &found[i];
            if ui.selectable_config(format!("{}##insert{i}", item.label)).selected(i == pick.picked).build() {
                take = Some(i);
            }
            if moved && i == pick.picked {
                ui.set_scroll_here_y(0.5);
            }
            ui.same_line();
            ui.text_disabled(&item.detail);
        }
    });
    if let Some(item) = take.and_then(|i| found.get(i)) {
        d.apply(code::insert(&d.text, d.caret.at, &item.snippet));
        ui.close_current_popup();
    }
}

/// The call being typed, then the problems: the compiler's after a check
/// of the text as it is, else the language's as you type. A row's click
/// selects its place.
fn problems(ui: &Ui, app: &App, code: &mut Code, l: &Loaded, key: &DraftKey, d: &mut Draft) {
    let (language, ahead, analysis) = code.read(app, l, key, &d.text);
    if d.caret.typing
        && let Some(signature) = language.source(ahead, &d.text).signature(d.caret.at)
    {
        ui.text_colored(theme::ACCENT_BRIGHT, signature);
    }
    let current = d.asked.is_some_and(|a| a.revision == d.revision);
    let mut rows: Vec<(String, &str, usize, usize)> = Vec::new();
    let mut compiled = false;
    match outcome_of(app, d) {
        Some(Outcome::Done(r)) if current => report(ui, r),
        Some(Outcome::Failed(Refusal::Problems(messages))) if current => {
            compiled = true;
            for m in messages {
                let at = nav::offset(&d.text, m.line, m.column);
                rows.push((m.to_string(), "error", at, at + m.end.saturating_sub(m.start)));
            }
        }
        Some(Outcome::Failed(other)) if current => {
            states::failed(ui, "The script was not compiled", other.line());
        }
        _ => {}
    }
    if !compiled {
        rows = analysis
            .problems
            .iter()
            .map(|p| (format!("{}:{}: {}", p.line, p.column, p.message), p.severity, p.start, p.end))
            .collect();
    }
    if rows.is_empty() {
        return;
    }
    theme::section(ui, if compiled { "Problems from the check" } else { "Problems" });
    let mut go = None;
    for (i, (text, severity, from, to)) in rows.iter().enumerate() {
        let glyph = if *severity == "error" { icon::ALERT } else { icon::ALERT_TRIANGLE };
        let _c = ui.push_style_color(StyleColor::Text, theme::severity_colour(severity));
        if ui.selectable(format!("{glyph} {text}##script-problem-{i}")) {
            go = Some((*from, *to));
        }
    }
    if let Some((from, to)) = go {
        d.select(from, to);
    }
}

/// A compile's report, in a line.
fn report(ui: &Ui, r: &Report) {
    let names: Vec<&str> = r.definitions.iter().map(|(n, _)| n.as_str()).collect();
    ui.text_wrapped(format!(
        "{} {}: {} nodes ({} reused, {} added), {} new string bytes, {} free nodes{}",
        if r.applied { "Compiled" } else { "Checked" },
        names.join(", "),
        r.nodes,
        r.reused,
        r.grown,
        r.new_strings,
        r.free_nodes,
        if r.grows { "; a table grows" } else { "" },
    ));
}

/// The map's source, a numbered and coloured line at a time, every name a
/// link, in a pane that scrolls both ways.
fn linked_source(
    ui: &Ui,
    app: &App,
    st: &mut ScriptsUi,
    fonts: &Fonts,
    l: &Loaded,
    e: &Entry,
    actions: &mut Vec<Action>,
) {
    let item = e.source.item;
    let text = &e.source.source;
    let key = DraftKey::of(&l.map, e);
    let (_, _, analysis) = st.code.read(app, l, &key, text);
    let count = text.lines().count();
    let rows = (count as f32 + 1.0) * ui.text_line_height_with_spacing();
    let height = rows.min((ui.content_region_avail()[1] * 0.65).max(8.0 * ui.text_line_height_with_spacing()));
    let mark = &mut st.mark;
    crate::theme::code_pane(ui, "script-source", height, || {
        let _code = ui.push_font(fonts.code);
        let scenario = app.session.scenario();
        let digits = count.to_string().len();
        let links: Vec<(usize, usize)> = e.links.iter().map(|k| (k.start, k.end)).collect();
        let mut at = 0;
        for (number, line) in text.split_inclusive('\n').enumerate() {
            let end = at + line.len();
            let body = if line.ends_with('\n') { end - 1 } else { end };
            let marked = mark.is_some_and(|(i, n, _)| i == item && n == number);
            ui.text_colored(
                if marked { theme::ACCENT } else { theme::FAINT },
                format!("{:>digits$}  ", number + 1),
            );
            if marked && mark.is_some_and(|m| m.2) {
                ui.set_scroll_here_y(0.3);
                *mark = Some((item, number, false));
            }
            let spans: Vec<_> = analysis.spans.iter().filter(|s| s.line == number).copied().collect();
            for run in code::runs((at, body), &links, &spans) {
                ui.same_line_with_spacing(0.0, 0.0);
                let piece = &text[run.start..run.end];
                let Some(k) = run.link else {
                    match run.colour {
                        Some(kind) => ui.text_colored(theme::token_colour(kind), piece),
                        None => ui.text(piece),
                    }
                    continue;
                };
                let link = &e.links[k];
                let target = l.resolve(link, scenario);
                let color = if target.is_ok() { theme::ACCENT } else { theme::WARN };
                ui.text_colored(color, piece);
                if ui.is_item_hovered() {
                    ui.set_mouse_cursor(Some(MouseCursor::Hand));
                    ui.set_item_tooltip(match &target {
                        Ok(t) => describe(l, t),
                        Err(why) => format!("{} {}: {why}", link.kind.name(), link.name),
                    });
                    if ui.is_mouse_clicked(MouseButton::Left) {
                        actions.push(Action::Script(ScriptAction::Follow { item, link: k }));
                    }
                }
            }
            at = end;
        }
    });
}

/// What the definition refers to, and the definitions that use it.
fn outline(ui: &Ui, app: &App, l: &Loaded, e: &Entry, actions: &mut Vec<Action>) {
    let item = e.source.item;
    let refs = nav::references(&e.links);
    if !refs.is_empty()
        && theme::fold(ui, format!("Refers to ({})##script-refs", refs.len()), true)
    {
        let scenario = app.session.scenario();
        for r in refs {
            let target = e.links.get(r.link).map(|k| l.resolve(k, scenario));
            let broken = matches!(target, Some(Err(_)));
            let label = format!("{}  {} ×{}##script-ref-{}", r.name, r.kind.name(), r.count, r.link);
            let clicked = {
                let _c = broken.then(|| ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::WARN));
                ui.selectable(label)
            };
            if let Some(Err(why)) = &target
                && ui.is_item_hovered_with_flags(ItemHoveredFlags::ALLOW_WHEN_DISABLED)
            {
                ui.set_item_tooltip(why);
            }
            if clicked {
                actions.push(Action::Script(ScriptAction::Follow { item, link: r.link }));
            }
        }
    }
    let kind = match item {
        Item::Script(_) => LinkKind::Script,
        Item::Global(_) => LinkKind::Global,
    };
    let users = l.uses(kind, &e.source.name);
    if theme::fold(ui, format!("Used by ({})##script-users", users.len()), true) {
        if users.is_empty() {
            states::empty(ui, "No script or global names it");
        }
        for (user, user_name, n) in users {
            if ui.selectable(format!("{user_name}  ×{n}##script-use-{user:?}")) {
                actions.push(Action::Script(ScriptAction::Select(user)));
            }
        }
    }
}

fn describe(l: &Loaded, target: &Target) -> String {
    match *target {
        Target::Item(item) => match l.entry(item) {
            Some(e) if matches!(item, Item::Script(_)) => format!("Show script {}", e.source.name),
            Some(e) => format!("Show global {}", e.source.name),
            None => format!("{item:?}"),
        },
        Target::Placement(kind, index) => {
            format!("Select {} {index} in Scene", layout::block(kind).label)
        }
        Target::Volume(index) => format!("Select trigger volume {index} in Scene"),
        Target::Tag(id) => format!("Open tag {:#010x} in Tags", id.0),
    }
}
