//! The Changes page (docs/apps/studio/changes-page.md): the link page
//! `LinkPage::Packages` (`pkg:` addresses), opened
//! from the package chip. The packages at the left (Unsorted first, the
//! working one marked, a filter), then the shown package's tabs: **Now**
//! (the unsaved edits and the package's rows, each with a tick, and what
//! the ticked rows can do), **History**, **Against disc** (coming), and
//! **Stack** (the load order, `package_bar::stack_body`).
//!
//! The rows and what they do are `app::changes_rows`'; this file draws
//! them and keeps what is ticked.
use std::cell::RefCell;
use std::collections::BTreeSet;

use dear_imgui_rs::{ChildFlags, Ui, WindowFlags};

use crate::app::changes::Summary;
use crate::app::changes_rows::{PackageRows, RowKey};
use crate::app::graph::Address;
use crate::app::package_journal::ChangeRef;
use crate::app::{Action, App, EditChoice};
use crate::theme::{self, ButtonKind, icon};
use crate::ui::controls::{self, drawer};

pub(super) mod history;

/// The Move dialog's popup.
const MOVE: &str = "Move rows##changes-move";

/// The left column's width.
const LIST_W: f32 = 240.0;

/// The tabs, in order.
const TABS: [&str; 4] = ["Now", "History", "Against disc", "Stack"];

/// What the page keeps between frames.
#[derive(Default)]
pub struct PageState {
    /// The package shown; the working one when none is picked.
    shown: Option<String>,
    filter: String,
    tab: usize,
    /// The ticked rows of the shown package.
    ticked: BTreeSet<RowKey>,
    /// The tags whose rows are open.
    open: BTreeSet<String>,
    moving: Option<MoveOpen>,
    /// The `pkg:` address last drawn: a new one shows the package it names.
    address: (Option<String>, Option<String>),
    history: history::History,
}

/// The Move dialog while it is open.
pub(super) struct MoveOpen {
    from: String,
    selection: MoveSelection,
    /// The package picked; empty for a new one.
    to: String,
    new_name: String,
    error: Option<String>,
}

enum MoveSelection {
    Rows(Vec<RowKey>),
    Save { id: String, rows: Vec<String> },
}

impl MoveOpen {
    fn new(app: &App, from: &str, selection: MoveSelection) -> Self {
        let working = app.working_summary().id;
        let to = if working != from {
            working
        } else {
            app.package_summaries().iter().find(|s| s.id != from).map_or_else(String::new, |s| s.id.clone())
        };
        Self { from: from.to_owned(), to, selection, new_name: String::new(), error: None }
    }

    pub(super) fn from_save(app: &App, saved: &ChangeRef) -> Result<Self, String> {
        use ::workspace::journal::Row;
        let change = app.change_read(&saved.package, &saved.id)?;
        let rows: Vec<_> = change.rows.iter().filter(|row| match row {
            Row::Field(f) => f.after.is_some(),
            Row::Patch(p) => p.after.is_some(),
            Row::File(_) => false,
        }).map(Row::what).collect();
        if rows.is_empty() {
            return Err(format!("{} adds no saved rows to move", saved.id));
        }
        Ok(Self::new(app, &saved.package, MoveSelection::Save { id: saved.id.clone(), rows }))
    }
}

thread_local! {
    static STATE: RefCell<PageState> = RefCell::new(PageState::default());
}

/// What a frame's clicks ask.
enum Ask {
    Show(String),
    Tab(usize),
    Tick(Vec<RowKey>, bool),
    Fold(String),
    Toggle(Vec<RowKey>, bool),
    Revert(Vec<RowKey>),
    Move(Vec<RowKey>),
    SaveAll,
    Open(crate::app::pending_edits::PendingEdit),
    Working(String),
}

/// The package shown: the one picked while it is there, else the working one.
fn shown(st: &PageState, list: &[Summary], working: &str) -> String {
    st.shown.clone().filter(|id| list.iter().any(|s| s.id == *id)).unwrap_or_else(|| working.to_owned())
}

/// The page's second line for package `s`: `working · on · 12 changes · v2`.
pub(crate) fn status_line(s: &Summary, working: bool) -> String {
    let mut parts = Vec::new();
    if working {
        parts.push("working".to_owned());
    }
    parts.push(if s.on { "on" } else { "off" }.to_owned());
    parts.push(s.line());
    if s.unsorted() {
        parts.push("cannot be released".to_owned());
    }
    parts.join(" \u{b7} ")
}

fn heading_status(s: &Summary, working: bool) -> String {
    let mut status = format!("{} · {}", s.name, status_line(s, working));
    if s.unsorted() {
        status.push_str(" · Move saved changes to a named package to release them. On Now, tick rows and choose Move to…");
    }
    status
}

/// The page, in the Bench. `named` is the package its `pkg:` address names.
pub(super) fn screen(ui: &Ui, app: &mut App, named: Option<&str>, lens: &str, dialogs: bool, actions: &mut Vec<Action>) {
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        let change = lens.strip_prefix("change/");
        if (st.address.0.as_deref(), st.address.1.as_deref()) != (named, change) {
            st.address = (named.map(str::to_owned), change.map(str::to_owned));
            if let Some(id) = named.filter(|id| !id.is_empty()) {
                st.ticked.clear();
                st.history.select(None);
                st.shown = Some(id.to_owned());
            }
            if let Some(change) = change {
                st.tab = 1;
                st.history.open(change);
            }
        }
        draw(ui, app, &mut st, dialogs, actions);
    });
}

/// Open the exact journal entry, even when two packages use the same id.
pub(super) fn open_change(app: &mut App, package: &str, change: &str) {
    STATE.with(|s| s.borrow_mut().address = (None, None));
    let address = Address::Other { kind: "pkg".into(), rest: package.into() };
    app.hop_to(address, &format!("change/{change}"));
}

fn draw(ui: &Ui, app: &mut App, st: &mut PageState, dialogs: bool, actions: &mut Vec<Action>) {
    let list = app.package_summaries();
    let working = app.working_summary();
    let id = shown(st, &list, &working.id);
    if st.shown.as_deref() != Some(id.as_str()) {
        st.ticked.clear();
        st.history.select(None);
    }
    st.shown = Some(id.clone());
    let summary = list.iter().find(|s| s.id == id).cloned().unwrap_or_else(|| working.clone());
    let path = heading_status(&summary, summary.id == working.id);
    let commands = [
        controls::HeadAction { text: "Import\u{2026}", id: "changes-import", kind: ButtonKind::Secondary, off: (!dialogs).then_some("File pickers open in the window only") },
        controls::HeadAction { text: "New package\u{2026}", id: "changes-new", kind: ButtonKind::Secondary, off: None },
    ];
    match controls::page_header(ui, &controls::PageHead { glyph: (icon::DIFF, theme::DIM), title: "Changes", kind: "", path: &path, write: None, actions: &commands }) {
        Some(0) => super::package_bar::ask_import(app, dialogs, actions),
        Some(1) => app.edits.open_picker(),
        _ => {}
    }
    let mut ask = None;
    let h = ui.content_region_avail()[1].max(1.0);
    let width = (ui.content_region_avail()[0] * 0.21).clamp(128.0, LIST_W);
    theme::scroll_region(ui, "##changes-packages", [width, h], WindowFlags::empty(), ChildFlags::NONE, "Package picker", || {
        let _face = theme::panel_face(ui, false);
        packages(ui, st, &list, &working.id, &id, &mut ask);
    });
    drawer::beside(ui);
    theme::scroll_region(ui, "##changes-body", [0.0, h], WindowFlags::empty(), ChildFlags::NONE, "Selected package", || {
        if let Some(t) = controls::section_tabs(ui, "changes-tabs", &TABS, st.tab) {
            ask = Some(Ask::Tab(t));
        }
        match st.tab {
            0 => now(ui, app, st, &summary, &working, &mut ask),
            1 => history::draw(ui, app, &mut st.history, &id),
            2 => coming(ui, "Against disc", "Everything this package does to each map, against the disc. Coming next."),
            _ => super::package_bar::stack_body(ui, app, dialogs, actions),
        }
    });
    if let Some(ask) = ask {
        run(app, st, &id, ask);
    }
    if move_dialog(ui, app, &mut st.moving) {
        st.ticked.clear();
    }
}

/// A tab that is not built yet: what it will hold.
fn coming(ui: &Ui, title: &str, hint: &str) {
    drawer::empty(ui, icon::DIFF, &format!("{title}: coming"), hint, None);
}

/// The packages at the left: a filter, Unsorted first, the working one
/// marked, each with its count.
fn packages(ui: &Ui, st: &mut PageState, list: &[Summary], working: &str, shown: &str, ask: &mut Option<Ask>) {
    drawer::section(ui, "Packages", Some(list.len()));
    theme::search(ui, "changes-filter", "Filter", &mut st.filter, ui.content_region_avail()[0]);
    let needle = st.filter.trim().to_lowercase();
    for s in list.iter().filter(|s| needle.is_empty() || s.name.to_lowercase().contains(&needle) || s.id.contains(&needle)) {
        let _id = ui.push_id(s.id.as_str());
        let count = s.changes.to_string();
        let (glyph, tone) = if s.id == working {
            (icon::CHECK, theme::ACCENT)
        } else if s.unsorted() && s.changes > 0 {
            (icon::INBOX, theme::WARN)
        } else {
            (icon::PACKAGE, if s.on { theme::DIM } else { theme::FAINT })
        };
        let tip = format!("{}: {}", s.name, status_line(s, s.id == working));
        let hit = drawer::Row::new("##changes-pkg", &s.name)
            .glyph(glyph, tone)
            .meta(&count, if s.unsorted() && s.changes > 0 { theme::WARN } else { theme::FAINT })
            .selected(s.id == shown)
            .tip(&tip)
            .draw(ui);
        if hit.clicked {
            *ask = Some(Ask::Show(s.id.clone()));
        }
    }
}

/// The Now tab: the unsaved edits (on the working package), then the
/// package's rows with ticks and what the ticked ones can do.
fn now(ui: &Ui, app: &mut App, st: &PageState, s: &Summary, working: &Summary, ask: &mut Option<Ask>) {
    let unsaved = app.unsaved_rows();
    drawer::section(ui, &format!("Unsaved \u{2192} {}", working.name), Some(unsaved.len()));
    if unsaved.is_empty() {
        ui.text_disabled("Nothing unsaved: an edit waits here until it is saved.");
    } else {
        if controls::action(ui, "Save all", "changes-save-all") {
            *ask = Some(Ask::SaveAll);
        }
        ui.set_item_tooltip(&format!("Save every unsaved edit to {}", working.name));
        let open_w = theme::action_width(ui, "Open###changes-unsaved-open", ButtonKind::Ghost);
        for (i, (edit, label)) in unsaved.iter().enumerate() {
            let _id = ui.push_id(i);
            let hit = drawer::Row::new("##changes-unsaved", label).glyph(icon::SAVE, theme::WARN).trailing(drawer::trailing_width(&[open_w])).draw(ui);
            hit.trailing(ui);
            if controls::ghost(ui, "Open", "changes-unsaved-open") || hit.clicked {
                *ask = Some(Ask::Open(edit.clone()));
            }
            ui.set_item_tooltip("Open it where it is edited");
            hit.end(ui);
        }
    }
    let rows = app.package_rows(&s.id);
    in_package(ui, st, s, working, &rows, ask);
}

/// "In this package": the ticked count and the commands, then each tag's
/// patches (a tick for the tag and each patch, the tag's switch) and each
/// item.
fn in_package(ui: &Ui, st: &PageState, s: &Summary, working: &Summary, rows: &PackageRows, ask: &mut Option<Ask>) {
    let all = rows.keys();
    let ticked: Vec<RowKey> = all.iter().filter(|k| st.ticked.contains(k)).cloned().collect();
    let note = if ticked.is_empty() { String::new() } else { format!("{} ticked", ticked.len()) };
    drawer::section_note(ui, "In this package", Some(all.len()), &note);
    if let Some(e) = &rows.error {
        crate::ui::message::line(ui, "changes-error", e, theme::ERROR);
    }
    if rows.is_empty() {
        let hint = if s.id == working.id { "Save an edit and it is listed here." } else { "Move rows here from another package, or make it the working package and save." };
        drawer::empty(ui, icon::PACKAGE, "Nothing in this package yet", hint, None);
        if s.id != working.id && controls::action(ui, "Make it the working package", "changes-working") {
            *ask = Some(Ask::Working(s.id.clone()));
        }
        return;
    }
    let none = (ticked.is_empty()).then_some("Tick rows first");
    let picked = controls::action_group(ui, |row| {
        let mv = row.action_off("Move to\u{2026}", "changes-move-to", none);
        let rv = row.action_off("Revert", "changes-revert", none);
        let on = row.action_off("Turn on", "changes-on", none);
        let off = row.action_off("Turn off", "changes-off", none);
        (mv, rv, on, off)
    });
    match picked {
        (true, ..) => *ask = Some(Ask::Move(ticked.clone())),
        (_, true, ..) => *ask = Some(Ask::Revert(ticked.clone())),
        (_, _, true, _) => *ask = Some(Ask::Toggle(ticked.clone(), true)),
        (.., true) => *ask = Some(Ask::Toggle(ticked.clone(), false)),
        _ => {}
    }
    let switch_w = controls::switch_width(ui, "");
    for g in &rows.groups {
        let _id = ui.push_id(g.tag.as_str());
        let keys = g.keys();
        let mut all_on = keys.iter().all(|k| st.ticked.contains(k));
        if theme::checkbox(ui, "##tick-tag", &mut all_on) {
            *ask = Some(Ask::Tick(keys.clone(), all_on));
        }
        ui.same_line();
        let open = st.open.contains(&g.tag);
        let glyph = g.group.map_or((icon::FILE, theme::DIM), theme::type_glyph::tag);
        let meta = format!("{} \u{b7} {}", g.count(), g.reach());
        let hit = drawer::Row::new("##changes-tag", &g.name)
            .fold(open)
            .glyph(glyph.0, if g.on() { glyph.1 } else { theme::FAINT })
            .ink(if g.on() { theme::TEXT } else { theme::DIM })
            .meta(&meta, theme::FAINT)
            .tip(&g.tag)
            .trailing(drawer::trailing_width(&[switch_w]))
            .draw(ui);
        if hit.clicked {
            *ask = Some(Ask::Fold(g.tag.clone()));
        }
        hit.trailing(ui);
        if controls::switch(ui, "", "tag-on", g.on()) {
            *ask = Some(Ask::Toggle(keys.clone(), !g.on()));
        }
        ui.set_item_tooltip(if g.on() { "On: its changes apply. Click to turn them off" } else { "Off. Click to apply its changes again" });
        hit.end(ui);
        if !open {
            continue;
        }
        for p in &g.patches {
            let _id = ui.push_id(p.id.as_str());
            ui.dummy([18.0, 0.0]);
            ui.same_line();
            let key = RowKey::Patch(p.id.clone());
            let mut on = st.ticked.contains(&key);
            if theme::checkbox(ui, "##tick", &mut on) {
                *ask = Some(Ask::Tick(vec![key.clone()], on));
            }
            ui.same_line();
            let what = if p.what.is_empty() { p.op.to_owned() } else { p.what.clone() };
            let meta = format!("{} \u{b7} {}", p.reach, p.id);
            let hit = drawer::Row::new("##changes-patch", &what)
                .ink(if p.on { theme::TEXT } else { theme::DIM })
                .meta(&meta, if p.level_only { theme::WARN } else { theme::FAINT })
                .tip(&p.summary)
                .trailing(drawer::trailing_width(&[switch_w]))
                .draw(ui);
            hit.trailing(ui);
            if controls::switch(ui, "", "on", p.on) {
                *ask = Some(Ask::Toggle(vec![key], !p.on));
            }
            hit.end(ui);
        }
    }
    for item in &rows.items {
        let _id = ui.push_id(item.name.as_str());
        let mut on = st.ticked.contains(&item.key);
        if theme::checkbox(ui, "##tick-item", &mut on) {
            *ask = Some(Ask::Tick(vec![item.key.clone()], on));
        }
        ui.same_line();
        let meta = format!("{} \u{b7} {}", item.kind, item.maps);
        drawer::Row::new("##changes-item", &item.name).glyph(icon::FILE, theme::DIM).meta(&meta, theme::FAINT).draw(ui);
    }
}

fn run(app: &mut App, st: &mut PageState, pkg: &str, ask: Ask) {
    let done = match ask {
        Ask::Show(id) => {
            st.shown = Some(id);
            st.ticked.clear();
            st.history.select(None);
            Ok(())
        }
        Ask::Tab(t) => {
            st.tab = t;
            Ok(())
        }
        Ask::Tick(keys, on) => {
            for k in keys {
                if on {
                    st.ticked.insert(k);
                } else {
                    st.ticked.remove(&k);
                }
            }
            Ok(())
        }
        Ask::Fold(tag) => {
            if !st.open.remove(&tag) {
                st.open.insert(tag);
            }
            Ok(())
        }
        Ask::Toggle(keys, on) => app.toggle_rows(pkg, &keys, on),
        Ask::Revert(keys) => app.revert_rows(pkg, &keys).map(|n| {
            st.ticked.clear();
            app.info(format!("{}: reverted {}", app.package_name(pkg), crate::app::frame::plural(n, "row", "rows")));
        }),
        Ask::Move(rows) => {
            st.moving = Some(MoveOpen::new(app, pkg, MoveSelection::Rows(rows)));
            Ok(())
        }
        Ask::SaveAll => {
            let edits = app.pending_edits(crate::app::pending_edits::Scope::Exit);
            let left = app.save_pending(&edits);
            for (_, why) in left {
                app.error(why);
            }
            Ok(())
        }
        Ask::Open(edit) => {
            app.review_pending(&edit);
            Ok(())
        }
        Ask::Working(id) => {
            app.dispatch(Action::ChooseEditTarget(EditChoice::Existing(id)));
            Ok(())
        }
    };
    if let Err(e) = done {
        app.error(e);
    }
}

/// **Move N rows**: from, to (another package or a new one), and Move.
pub(super) fn move_dialog(ui: &Ui, app: &mut App, slot: &mut Option<MoveOpen>) -> bool {
    let Some(mut open) = slot.take() else { return false };
    if !ui.is_popup_open(MOVE) {
        ui.open_popup(MOVE);
    }
    let mut shown = true;
    let done = {
        controls::auto_dialog(ui, MOVE, Some(&mut shown)).map(|_modal| move_body(ui, app, &mut open))
    };
    if done.is_none_or(|(closed, _)| !closed) && shown {
        *slot = Some(open);
    }
    done.is_some_and(|(_, moved)| moved)
}

/// The Move dialog's body. Whether it closed and whether it moved rows.
fn move_body(ui: &Ui, app: &mut App, open: &mut MoveOpen) -> (bool, bool) {
    let wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + controls::dialog_width(ui, 420.0));
    let (n, words): (_, Vec<String>) = match &open.selection {
        MoveSelection::Rows(rows) => (rows.len(), rows.iter().take(4).map(RowKey::word).collect()),
        MoveSelection::Save { rows, .. } => (rows.len(), rows.iter().take(4).cloned().collect()),
    };
    theme::section(ui, format!("Move {}", crate::app::frame::plural(n, "row", "rows")));
    let more = n.saturating_sub(4);
    ui.text_disabled(if more > 0 { format!("{} and {more} more", words.join(", ")) } else { words.join(", ") });
    ui.text(format!("From  {}", app.package_name(&open.from)));
    let list = app.package_summaries();
    let preview = if open.to.is_empty() { "New package\u{2026}".to_owned() } else { app.package_name(&open.to) };
    ui.text("To   ");
    ui.same_line();
    if let Some(_c) = theme::combo(ui, "##move-to", &preview, 260.0) {
        for s in list.iter().filter(|s| s.id != open.from) {
            if theme::MenuEntry::new(&format!("{}##move-to-{}", s.name, s.id)).checked(s.id == open.to).show(ui) {
                open.to = s.id.clone();
            }
        }
        if theme::MenuEntry::new("New package\u{2026}##move-to-new").checked(open.to.is_empty()).show(ui) {
            open.to.clear();
        }
    }
    if open.to.is_empty() {
        controls::name_input(ui, "##move-new-name", &mut open.new_name, "New package name", controls::dialog_width(ui, 260.0), false);
    }
    ui.text_disabled("The rows leave one package and join the other. Both say it in the Log.");
    if let Some(e) = &open.error {
        ui.text_colored(theme::ERROR, e);
    }
    drop(wrap);
    ui.separator();
    let off = (open.to.is_empty() && open.new_name.trim().is_empty()).then_some("Name the new package");
    let (cancel, go) = controls::action_group(ui, |row| {
        let cancel = row.button("Cancel##move-cancel", ButtonKind::Ghost) || ui.is_key_pressed(dear_imgui_rs::Key::Escape);
        let go = row.primary_action_off("Move", "move-go", off);
        (cancel, go)
    });
    if cancel {
        ui.close_current_popup();
        return (true, false);
    }
    if !go {
        return (false, false);
    }
    let to = if open.to.is_empty() {
        let name = open.new_name.trim().to_owned();
        let id = crate::app::edit_target::slug_of(&name);
        if let Err(e) = crate::app::package_doc::new(&app.data_root(), &id, &name) {
            open.error = Some(e.to_string());
            return (false, false);
        }
        app.packages_changed();
        id
    } else {
        open.to.clone()
    };
    let result = match &open.selection {
        MoveSelection::Rows(rows) => app.move_rows(&open.from, &to, rows).map(|moved| {
            let mut errors = Vec::new();
            for (k, why) in &moved.left {
                errors.push(format!("{}: {why}", k.word()));
            }
            for e in errors {
                app.error(e);
            }
        }),
        MoveSelection::Save { id, .. } => app.move_tag_save(&open.from, &to, id),
    };
    match result {
        Ok(()) => {
            ui.close_current_popup();
            (true, true)
        }
        Err(e) => {
            open.error = Some(e);
            (false, false)
        }
    }
}

/// Tick `keys` on the page, for the shots and tests.
#[cfg(test)]
pub(crate) fn tick(keys: &[RowKey], open: &[&str]) {
    STATE.with(|s| {
        let mut st = s.borrow_mut();
        st.ticked.extend(keys.iter().cloned());
        st.open.extend(open.iter().map(|t| (*t).to_owned()));
    });
}

/// Show package `id` on the page, for the shots.
#[cfg(test)]
pub(crate) fn show(id: &str) {
    STATE.with(|s| s.borrow_mut().shown = Some(id.to_owned()));
}

/// Forget what the page kept, between shots.
#[cfg(test)]
pub(crate) fn reset() {
    STATE.with(|s| *s.borrow_mut() = PageState::default());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::patch_store::SCRATCH;

    #[test]
    fn the_status_line_says_working_on_and_the_count() {
        let s = Summary { id: "br".into(), name: "Reach BR".into(), changes: 12, on: true, release: Some("2".into()), written: None };
        assert_eq!(status_line(&s, true), "working \u{b7} on \u{b7} 12 changes \u{b7} v2");
        let u = Summary { id: SCRATCH.into(), name: "Unsorted".into(), changes: 1, on: true, release: None, written: None };
        assert_eq!(status_line(&u, false), "on \u{b7} 1 change \u{b7} cannot be released");
    }

    #[test]
    fn the_unsorted_heading_explains_how_to_release_saved_changes() {
        let unsorted = Summary { id: SCRATCH.into(), name: "Unsorted".into(), changes: 0, on: true, release: None, written: None };
        assert_eq!(
            heading_status(&unsorted, true),
            "Unsorted · working · on · 0 changes · cannot be released · Move saved changes to a named package to release them. On Now, tick rows and choose Move to…"
        );
        let named = Summary { id: "br".into(), name: "Reach BR".into(), ..unsorted };
        assert_eq!(heading_status(&named, true), "Reach BR · working · on · 0 changes");
    }
}
