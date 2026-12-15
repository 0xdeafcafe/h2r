//! The Changes account of a tag (docs/apps/studio/tag-editing.md, "Save
//! and live"): the one list of what differs, from the edit records
//! (`App::tag_records`), never a walk of the form. It is the tag's
//! **Changes** lens (in place of Patches; a patch is a column), the
//! narrow page's **Changes** drawer, and the second pane beside the form
//! on a wide page. Each row is a field, a list element or a data payload
//! with its Disc, Saved and Draft values, its state and where it is kept;
//! a click takes the form to it. Above the rows: the scope (**This tag**
//! or **All tags**), one filter per state with its count, **Checkpoint…**
//! and **Copy to…**, and the tag's checkpoints as a strip.
//!
//! The counts are [`Counts`] of the same records: the lens label, the
//! drawer button and the write chip's `● 3 unsaved` are one number
//! ([`unsaved`]).

use std::time::{Duration, Instant};

use dear_imgui_rs::{TableColumnFlags, TableColumnWidth, Ui};
use map::TagId;
use serde_json::Value;

use crate::app::tag_changes::{Counts, Record, SaveReceipt, State};
use crate::app::{Action, App, NavAction, edit_lines, tags_side};
use crate::theme;
use crate::ui::controls;

/// How long a Changes account with the packages' lines is kept before it
/// is read again: a package's patches can change outside the draft (a
/// patch turned off, another session's Save).
const FRESH: Duration = Duration::from_secs(1);

/// What a cached account was read for.
#[derive(Clone, Debug, PartialEq)]
struct Key {
    only: Option<TagId>,
    saved: bool,
    rev: u64,
    for_rev: Option<u64>,
    /// The map browsed, when the account is a browsed map's.
    browsing: Option<String>,
    receipt: Option<SaveReceipt>,
}

struct Entry {
    key: Key,
    at: Instant,
    records: Vec<Record>,
}

/// The accounts the page read this frame, kept until the draft, the map
/// or the last Save changes: the head, the drawer, the lens and the
/// search read the same records without reading them again.
#[derive(Default)]
pub struct Cache {
    entries: Vec<Entry>,
}

/// The Changes account of `only` (or every tag), with the packages' Saved
/// lines when `saved`: `App::tag_records`, cached in `cache`.
pub fn records<'c>(app: &mut App, cache: &'c mut Cache, only: Option<TagId>, saved: bool) -> &'c [Record] {
    let key = Key {
        only,
        saved,
        rev: app.shown_tags().rev(),
        for_rev: app.shown_tags().for_rev,
        browsing: app.browsing().map(str::to_owned),
        receipt: app.save_receipt().cloned(),
    };
    let at = cache.entries.iter().position(|e| e.key.only == only && e.key.saved == saved);
    let stale = |e: &Entry| e.key != key || (saved && e.at.elapsed() >= FRESH);
    let i = match at {
        Some(i) if !stale(&cache.entries[i]) => i,
        Some(i) => {
            cache.entries[i] = Entry { records: app.tag_records(only, saved), key, at: Instant::now() };
            i
        }
        None => {
            if cache.entries.len() >= 6 {
                cache.entries.remove(0);
            }
            cache.entries.push(Entry { records: app.tag_records(only, saved), key, at: Instant::now() });
            cache.entries.len() - 1
        }
    };
    &cache.entries[i].records
}

/// The changes of `id` its draft holds that no package does: what the
/// write chip's `● 3 unsaved`, the drawer's **Changes 3** and the
/// outline's foot say, of the tag of the document the Tags tool shows.
pub fn unsaved(app: &mut App, cache: &mut Cache, id: TagId) -> usize {
    if app.shown_tags().tag(id).is_none() {
        return 0;
    }
    Counts::of(records(app, cache, Some(id), false)).not_clean()
}

/// Where the account is drawn: its columns follow the room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
    /// The lens: every column.
    Lens,
    /// The second pane beside the form: every column, narrower.
    Pane,
    /// The narrow page's drawer: Field, Draft and State; a row opens to
    /// its three values.
    Drawer,
}

/// The states a filter chip keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Only {
    Unsaved,
    Saved,
    Skipped,
    NeedsExport,
}

impl Only {
    const ALL: [Only; 4] = [Only::Unsaved, Only::Saved, Only::Skipped, Only::NeedsExport];

    fn word(self) -> &'static str {
        match self {
            Only::Unsaved => "Unsaved",
            Only::Saved => "Saved",
            Only::Skipped => "Skipped",
            Only::NeedsExport => "Needs export",
        }
    }

    fn count(self, c: &Counts) -> usize {
        match self {
            Only::Unsaved => c.unsaved + c.failed,
            Only::Saved => c.saved + c.off,
            Only::Skipped => c.skipped,
            Only::NeedsExport => c.needs_export,
        }
    }

    fn keeps(self, s: &State) -> bool {
        matches!(
            (self, s),
            (Only::Unsaved, State::Unsaved | State::Failed(_))
                | (Only::Saved, State::Saved | State::Off)
                | (Only::Skipped, State::Skipped(_))
                | (Only::NeedsExport, State::NeedsExport(_))
        )
    }
}

/// The account's own choices: the scope, the state filter, the row opened
/// in the drawer, and the open popups' fields.
#[derive(Default)]
pub struct View {
    /// **All tags** in place of **This tag**.
    pub all: bool,
    pub only: Option<Only>,
    /// The drawer's opened row, by its path.
    open: Option<String>,
    checkpoint: String,
    /// The last **Copy to…**: its receipt, the package it copied from
    /// and the tag (`<group>:<path>`), so **Remove from …** can follow.
    copied: Option<(SaveReceipt, String, String)>,
}

/// A value in the row's display form: a list element's `added` or
/// `removed`, a data payload's length, an array's items, `—` for none.
pub fn value_words(v: &Value) -> String {
    match v {
        Value::Null => "\u{2014}".to_owned(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() => format!("{:.4}", f),
            _ => n.to_string(),
        },
        Value::Array(items) => items.iter().map(value_words).collect::<Vec<_>>().join(", "),
        Value::Object(o) => match (o.get("element"), o.get("length")) {
            (Some(Value::String(e)), _) => e.clone(),
            (_, Some(n)) => format!("{n} bytes"),
            _ => v.to_string(),
        },
    }
}

/// A state in words: `Unsaved`, `Saved p-0001`, `Skipped: map has 4`.
pub fn state_words(r: &Record) -> String {
    match &r.state {
        State::Unsaved => "Unsaved".to_owned(),
        State::Saved => match &r.patch {
            Some(p) => format!("Saved {p}"),
            None => "Saved".to_owned(),
        },
        State::Skipped(why) => format!("Skipped: {why}"),
        State::NeedsExport(why) => format!("Needs export: {why}"),
        State::Off => "Off".to_owned(),
        State::Failed(why) => format!("Failed: {why}"),
    }
}

/// Where a change is kept: `→ tag-a` for the package the next Save
/// writes, the package's name for a saved one.
fn where_words(r: &Record) -> String {
    match (&r.state, &r.package) {
        (State::Saved | State::Off | State::Skipped(_), Some(p)) => p.clone(),
        (_, Some(p)) => format!("\u{2192} {p}"),
        (_, None) => String::new(),
    }
}

/// The mark at a row's left: amber for unsaved, the accent for saved, red
/// for one a package could not take.
fn mark(s: &State) -> [f32; 4] {
    match s {
        State::Unsaved => theme::WARN,
        State::Saved => theme::ACCENT,
        State::Off => theme::FAINT,
        State::Skipped(_) | State::NeedsExport(_) | State::Failed(_) => theme::ERROR,
    }
}

/// The field in words, with the other owners of shared data:
/// `Parameters 0 › Self illum colour ⧉ banshee_oil_cab`.
fn field_words(app: &App, r: &Record) -> String {
    let mut s = r.addr.path.words();
    if s.is_empty() {
        s = "The tag".to_owned();
    }
    let others: Vec<String> = r
        .owners
        .iter()
        .filter(|t| **t != r.addr.tag)
        .map(|t| short_name(app, *t))
        .collect();
    if !others.is_empty() {
        s = format!("\u{29c9} {s} \u{b7} also {}", others.join(", "));
    }
    s
}

/// A tag's leaf name (`banshee_oil_cab.shad`).
fn short_name(app: &App, id: TagId) -> String {
    app.tags.tag(id).map_or_else(
        || format!("{:#010x}", id.0),
        |t| {
            let leaf = t.name.rsplit('\\').next().unwrap_or(&t.name);
            format!("{leaf}.{}", tags::defs::fourcc_text(t.group))
        },
    )
}

/// The account of `id` as `fit` has room for. `cache` holds the records
/// the page read this frame.
pub fn body(ui: &Ui, app: &mut App, cache: &mut Cache, view: &mut View, id: TagId, fit: Fit, actions: &mut Vec<Action>) {
    let mine: Vec<Record> = records(app, cache, Some(id), true).to_vec();
    let all: Vec<Record> = if view.all { records(app, cache, None, true).to_vec() } else { Vec::new() };
    let shown = if view.all { &all } else { &mine };
    let counts = Counts::of(shown);
    filters(ui, view, Counts::of(&mine).not_clean() + Counts::of(&mine).saved, &counts, fit);
    tools(ui, app, view, id, &mine);
    checkpoints(ui, app, id);
    let rows: Vec<&Record> = shown.iter().filter(|r| view.only.is_none_or(|o| o.keeps(&r.state))).collect();
    if rows.is_empty() {
        ui.text_disabled(match (shown.is_empty(), view.all) {
            (true, false) => "No changes to this tag: what you change is listed here, with where it is kept.",
            (true, true) => "No changes to the map's tags.",
            (false, _) => "No changes in this state.",
        });
        return;
    }
    let mut go = None;
    if view.all {
        let mut tags: Vec<TagId> = rows.iter().map(|r| r.addr.tag).collect();
        tags.sort();
        tags.dedup();
        for t in tags {
            let _id = ui.push_id(t.0 as i32);
            if controls::ghost(ui, &short_name(app, t), "changes-tag") {
                actions.push(Action::Navigate(NavAction::Go { tag: t, path: None, element: None }));
            }
            let group: Vec<&Record> = rows.iter().copied().filter(|r| r.addr.tag == t).collect();
            if let Some(r) = table(ui, app, view, &group, fit) {
                go = Some(r);
            }
        }
    } else if let Some(r) = table(ui, app, view, &rows, fit) {
        go = Some(r);
    }
    if let Some((tag, path)) = go {
        super::go_to(app, tag, &path, actions);
    }
}

/// The scope switch and one chip per state, each with its count.
fn filters(ui: &Ui, view: &mut View, mine: usize, counts: &Counts, fit: Fit) {
    let scope = [format!("This tag {mine}"), "All tags".to_owned()];
    let labels: Vec<&str> = scope.iter().map(String::as_str).collect();
    if let Some(i) = controls::segmented(ui, &labels, "changes-scope", usize::from(view.all)) {
        view.all = i == 1;
    }
    if fit != Fit::Drawer {
        ui.same_line();
    }
    for (i, o) in Only::ALL.into_iter().enumerate() {
        let n = o.count(counts);
        if n == 0 && view.only != Some(o) {
            continue;
        }
        if i > 0 || fit != Fit::Drawer {
            ui.same_line();
        }
        let on = view.only == Some(o);
        let kind = if on { theme::ButtonKind::Secondary } else { theme::ButtonKind::Ghost };
        if kind.draw(ui, format!("{} {n}###changes-only-{i}", o.word())) {
            view.only = if on { None } else { Some(o) };
        }
    }
}

const CHECKPOINT: &str = "Checkpoint##changes-checkpoint";
const COPY: &str = "Copy changes to##changes-copy";

/// **Checkpoint…** and **Copy to…**, and the last copy's receipt.
fn tools(ui: &Ui, app: &mut App, view: &mut View, id: TagId, mine: &[Record]) {
    if controls::ghost(ui, "Checkpoint\u{2026}", "changes-checkpoint-open") {
        view.checkpoint.clear();
        crate::ui::controls::open_popup_below(ui, CHECKPOINT);
    }
    ui.set_item_tooltip("Name this tag's draft as it is now, to come back to it in one step");
    // A copy moves Saved lines: the packages that hold this tag's.
    let mut from: Vec<String> = mine
        .iter()
        .filter(|r| matches!(r.state, State::Saved | State::Skipped(_)) && r.patch.is_some())
        .filter_map(|r| r.package.clone())
        .collect();
    from.sort();
    from.dedup();
    ui.same_line();
    let off = ui.begin_disabled_with_cond(from.is_empty());
    if controls::ghost(ui, "Copy to\u{2026}", "changes-copy-open") {
        crate::ui::controls::open_popup_below(ui, COPY);
    }
    off.end();
    ui.set_item_tooltip(if from.is_empty() {
        "No package holds a saved change of this tag"
    } else {
        "Write this tag's saved changes to another package, verified, then offer to remove them from the first"
    });
    if let Some(_p) = crate::ui::controls::begin_popup_below(ui, CHECKPOINT) {
        ui.text("Name the draft as it is now");
        ui.set_next_item_width(240.0);
        let done = ui.input_text("##changes-checkpoint-name", &mut view.checkpoint).enter_returns_true(true).build();
        let take = controls::action(ui, "Take", "changes-checkpoint-take");
        if (done || take) && !view.checkpoint.trim().is_empty() {
            match app.checkpoint_add(id, &view.checkpoint) {
                Ok(_) => ui.close_current_popup(),
                Err(e) => app.error(e),
            }
        }
    }
    if let Some(_p) = crate::ui::controls::begin_popup_below(ui, COPY) {
        let packages = app.local_packages();
        let tag_ref = edit_lines::tag_ref(&app.tags, id);
        for f in &from {
            ui.text_disabled(format!("From {f}"));
            for (to, name) in packages.iter().filter(|(p, _)| p != f) {
                if ui.menu_item(format!("{name}##copy-{f}-{to}"))
                    && let Some(tag) = &tag_ref
                {
                    match app.copy_changes(tag, f, to) {
                        Ok(receipt) => view.copied = Some((receipt, f.clone(), tag.clone())),
                        Err(e) => app.error(e),
                    }
                }
            }
        }
    }
    let mut clear = false;
    if let Some((receipt, from, tag)) = &view.copied {
        let tone = if receipt.clean() { theme::OK } else { theme::WARN };
        ui.text_colored(tone, format!("Copied: {}", receipt.line()));
        if receipt.clean() {
            ui.same_line();
            if controls::ghost(ui, &format!("Remove from {from}"), "changes-copy-remove") {
                let (from, tag) = (from.clone(), tag.clone());
                let r = app.patches_edit(&from, |l| {
                    l.retain(|p| !(p.tag == tag && p.on));
                    Ok(())
                });
                if let Err(e) = r {
                    app.error(e);
                }
                clear = true;
            }
            ui.set_item_tooltip("The copy is verified: take this tag's changes out of the first package");
        }
        ui.same_line();
        if controls::ghost(ui, "Close", "changes-copy-close") {
            clear = true;
        }
    }
    if clear {
        view.copied = None;
    }
}

/// The tag's checkpoints as a strip: `◆ before recoil pass · 5 min ago ·
/// 3 changes · Restore`.
fn checkpoints(ui: &Ui, app: &mut App, id: TagId) {
    let list: Vec<(String, u64, usize)> = app
        .checkpoints()
        .iter()
        .filter(|c| c.tag == id)
        .map(|c| (c.name.clone(), c.at, c.changed))
        .collect();
    if list.is_empty() {
        return;
    }
    let now = tags_side::now();
    let mut restore = None;
    for (i, (name, at, changed)) in list.iter().enumerate() {
        let _id = ui.push_id(i as i32);
        ui.align_text_to_frame_padding();
        let bytes = if *changed == 1 { "1 byte changed".to_owned() } else { format!("{changed} bytes changed") };
        ui.text_colored(theme::FAINT, format!("\u{25c6} {name} \u{b7} {} \u{b7} {bytes}", tags_side::opened_ago(now, *at)));
        ui.same_line();
        if controls::ghost(ui, "Restore", "changes-checkpoint-restore") {
            restore = Some(name.clone());
        }
        ui.set_item_tooltip("Put this tag's draft back as it was then: one undo step");
    }
    if let Some(name) = restore
        && let Err(e) = app.checkpoint_restore(id, &name)
    {
        app.error(e);
    }
}

/// The rows as `fit` has room for. Answers the row clicked: its tag and
/// path.
fn table(ui: &Ui, app: &App, view: &mut View, rows: &[&Record], fit: Fit) -> Option<(TagId, String)> {
    let columns: &[(&str, f32)] = match fit {
        Fit::Drawer => &[("Field", 2.0), ("Draft", 1.0), ("State", 1.0)],
        Fit::Lens | Fit::Pane => &[("Field", 2.4), ("Disc", 1.0), ("Saved", 1.0), ("Draft", 1.0), ("State", 1.4), ("Where", 1.0)],
    };
    let mut go = None;
    let id = format!("##changes-rows-{}", rows.first().map_or(0, |r| r.addr.tag.0));
    let Some(_t) = ui.begin_table_with_flags(&id, columns.len(), theme::table_flags()) else {
        return None;
    };
    for (name, w) in columns {
        ui.table_setup_column(name, TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(*w)));
    }
    theme::table_head(ui, &[]);
    for (i, r) in rows.iter().enumerate() {
        let _id = ui.push_id(i as i32);
        let path = r.addr.path.as_str().to_owned();
        ui.table_next_row();
        ui.table_next_column();
        let [x, y] = ui.cursor_screen_pos();
        let h = ui.text_line_height();
        ui.get_window_draw_list().add_rect([x - 4.0, y], [x - 2.0, y + h], mark(&r.state)).filled(true).build();
        let field = field_words(app, r);
        if ui.selectable_config(format!("{field}##row")).build() {
            if fit == Fit::Drawer {
                view.open = if view.open.as_deref() == Some(path.as_str()) { None } else { Some(path.clone()) };
            }
            go = Some((r.addr.tag, path.clone()));
        }
        ui.set_item_tooltip(format!("{field}\n{path}"));
        let state = state_words(r);
        match fit {
            Fit::Drawer => {
                ui.table_next_column();
                ui.text(value_words(&r.draft));
                ui.table_next_column();
                ui.text_colored(mark(&r.state), &state);
                if view.open.as_deref() == Some(path.as_str()) {
                    ui.table_next_row();
                    ui.table_next_column();
                    ui.text_disabled(format!(
                        "Disc {} \u{b7} Saved {} \u{b7} Draft {}",
                        value_words(&r.disc),
                        value_words(&r.saved),
                        value_words(&r.draft)
                    ));
                    ui.text_disabled(where_words(r));
                }
            }
            Fit::Lens | Fit::Pane => {
                for v in [&r.disc, &r.saved, &r.draft] {
                    ui.table_next_column();
                    ui.text(value_words(v));
                }
                ui.table_next_column();
                ui.text_colored(mark(&r.state), &state);
                ui.table_next_column();
                ui.text_disabled(where_words(r));
            }
        }
    }
    go
}

/// The Changes body in the second pane beside the form (a page 1700
/// points wide and up): its own account and choices.
pub struct Beside {
    pub tag: TagId,
    cache: Cache,
    view: View,
    pub closed: bool,
}

impl Beside {
    pub fn new(tag: TagId) -> Self {
        Self { tag, cache: Cache::default(), view: View::default(), closed: false }
    }
}

impl super::SecondPane for Beside {
    fn id(&self) -> &'static str {
        "changes"
    }

    fn draw(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        ui.text("Changes");
        ui.same_line();
        if controls::ghost(ui, "Hide", "changes-beside-hide") {
            self.closed = true;
        }
        ui.set_item_tooltip("Give the room back to the form; the Changes lens keeps the list");
        body(ui, app, &mut self.cache, &mut self.view, self.tag, Fit::Pane, actions);
    }

    fn closed(&self) -> bool {
        self.closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_read_in_the_rows_own_words() {
        assert_eq!(value_words(&Value::Null), "\u{2014}");
        assert_eq!(value_words(&json!(0.21)), "0.2100");
        assert_eq!(value_words(&json!(4)), "4");
        assert_eq!(value_words(&json!(["loud", "quiet"])), "loud, quiet");
        assert_eq!(value_words(&json!({"element": "added"})), "added");
        assert_eq!(value_words(&json!({"length": 80, "sha256": "ab"})), "80 bytes");
    }

    #[test]
    fn each_filter_keeps_its_states_and_counts_them() {
        let c = Counts { unsaved: 2, saved: 1, skipped: 1, needs_export: 0, off: 1, failed: 1 };
        assert_eq!(Only::Unsaved.count(&c), 3);
        assert_eq!(Only::Saved.count(&c), 2);
        assert!(Only::Skipped.keeps(&State::Skipped("map has 4".into())));
        assert!(!Only::Unsaved.keeps(&State::Saved));
        assert!(Only::NeedsExport.keeps(&State::NeedsExport("grown".into())));
    }

    /// The write chip, the drawer button and the outline's foot read one
    /// count, the Changes account's, which the lens's chips add up to.
    #[test]
    fn the_chip_and_the_lens_count_the_same_changes() {
        let dir = std::env::temp_dir().join(format!("h2-changes-count-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = crate::app::tag_tests::app(&dir);
        let weap = crate::app::tag_tests::weap_id();
        let mut cache = Cache::default();
        assert_eq!(unsaved(&mut app, &mut cache, weap), 0);
        let a = crate::app::tag_api::set_field(&app.tags, weap, "parts[1].value", &json!(12)).unwrap();
        app.dispatch(Action::Tag(a));
        let chip = unsaved(&mut app, &mut cache, weap);
        assert_eq!(chip, 1, "one field changed");
        let lens = Counts::of(records(&mut app, &mut cache, Some(weap), true));
        assert_eq!(Only::Unsaved.count(&lens) + Only::Skipped.count(&lens) + Only::NeedsExport.count(&lens), chip);
        assert_eq!(lens.not_clean(), chip);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
