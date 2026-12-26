use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use ::workspace::journal::{self, Change, Row};
use ::workspace::patches::Patch;
use content::package::{Item, MapScope, Maps};
use dear_imgui_rs::{ChildFlags, TableColumnFlags, TableColumnWidth, Ui, WindowFlags};

use crate::App;
use crate::app::edit_target::maps_words;
use crate::app::package_journal::{ChangeRef, dir_of};
use crate::theme::{self, ButtonKind, icon};
use crate::ui::{controls, controls::drawer, tags::changes::value_words};

#[derive(Default)]
pub(super) struct History {
    cache: Option<((PathBuf, String, u64), Result<Vec<Entry>, String>)>,
    agents: bool,
    selected: Option<String>,
    reveal: bool,
    detail: Option<(String, Vec<DiffRow>)>,
    error: Option<String>,
    rename: Option<Rename>,
}

impl History {
    pub(super) fn select(&mut self, id: Option<&str>) {
        self.selected = id.map(str::to_owned);
        self.reveal = true;
        self.error = None;
        self.rename = None;
    }

    pub(super) fn open(&mut self, id: &str) {
        self.agents = false;
        self.select(Some(id));
    }

    fn reverted(&mut self, result: Result<Change, String>) {
        match result {
            Ok(c) => self.open(&c.id),
            Err(error) => self.error = Some(error),
        }
    }
}

struct Entry {
    change: Change,
    maps: String,
}

fn visible(entries: &[Entry], agents: bool) -> impl Iterator<Item = &Entry> {
    entries.iter().rev().filter(move |e| !agents || e.change.by != journal::OWNER)
}

pub(in crate::ui) fn author(by: &str) -> &str {
    match by {
        journal::OWNER => "You",
        "agent" => "Agent",
        "chat" => "Chat",
        "director" => "Director",
        _ => by,
    }
}

pub(in crate::ui) fn when(at: &str) -> String {
    match (at.get(..10), at.get(11..19)) {
        (Some(date), Some(time)) if at.len() == 20 && at.ends_with('Z') => format!("{date} {time} UTC"),
        _ => at.to_owned(),
    }
}

fn file_item<'a>(f: &'a journal::FileRow, items: &'a [Item]) -> Option<&'a Item> {
    f.item.as_ref().or_else(|| {
        items.iter().find(|i| i.source.as_deref() == Some(f.file.as_str()) || i.inputs.contains(&f.file))
    })
}

fn reach(change: &Change, items: &[Item]) -> String {
    if change.rows.iter().all(|r| matches!(r, Row::Header(_))) {
        return "package details".into();
    }
    let mut scopes = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut unknown = false;
    for row in &change.rows {
        let maps: Vec<&Maps> = match row {
            Row::Field(f) => vec![&f.maps],
            Row::Patch(p) => p.before.iter().chain(&p.after).map(|p| &p.maps).collect(),
            Row::File(f) => file_item(f, items).map(|i| vec![&i.maps]).unwrap_or_default(),
            Row::Item(i) => i.before.iter().chain(&i.after).map(|i| &i.maps).collect(),
            // The package's name, credits or order: no map of its own.
            Row::Header(_) => continue,
        };
        unknown |= maps.is_empty();
        for m in maps {
            match m {
                Maps::Scope(MapScope::All) => return maps_words(m),
                Maps::Scope(_) => { scopes.insert(maps_words(m)); }
                Maps::Names(n) => names.extend(n.iter().cloned()),
            }
        }
    }
    if !names.is_empty() {
        scopes.insert(maps_words(&Maps::Names(names.into_iter().collect())));
    }
    if unknown || scopes.is_empty() {
        scopes.insert("map reach unrecorded".into());
    }
    scopes.into_iter().collect::<Vec<_>>().join(", ")
}

fn items(dir: &Path) -> Vec<Item> {
    crate::app::changes::read_dir(dir).1.map_or_else(Vec::new, |manifest| manifest.items)
}

fn entries(app: &App, dir: Option<&Path>, package: &str) -> Result<Vec<Entry>, String> {
    let items = dir.map_or_else(Vec::new, items);
    Ok(app.change_list(package)?.into_iter().map(|change| Entry { maps: reach(&change, &items), change }).collect())
}

pub(super) fn draw(ui: &Ui, app: &mut App, state: &mut History, package: &str) {
    let key = (app.data_root(), package.to_owned(), app.package_sets.rev());
    if state.cache.as_ref().is_none_or(|(cached, _)| cached != &key) {
        let loaded = dir_of(&key.0, package).and_then(|dir| entries(app, dir.as_deref(), package));
        state.cache = Some((key, loaded));
        state.detail = None;
    }
    let (_, entries) = state.cache.as_ref().expect("loaded above");
    let entries = match entries {
        Ok(entries) => entries,
        Err(error) => {
            error_text(ui, error);
            return;
        }
    };

    ui.align_text_to_frame_padding();
    ui.text_disabled("Show");
    ui.same_line();
    if let Some(filter) = controls::segmented(ui, &["All", "by agents"], "history-show", usize::from(state.agents)) {
        state.agents = filter == 1;
        state.reveal = true;
    }

    let list: Vec<&Entry> = visible(entries, state.agents).collect();
    let Some(open) = list.iter().copied().find(|e| state.selected.as_deref() == Some(e.change.id.as_str())).or_else(|| list.first().copied()) else {
        drawer::empty(ui, icon::DIFF, if state.agents { "No changes by agents" } else { "No saved changes" }, "", None);
        return;
    };
    if state.selected.as_deref() != Some(open.change.id.as_str()) {
        state.selected = Some(open.change.id.clone());
        state.error = None;
        state.rename = None;
    }

    let mut choose = None;
    let width = ui.content_region_avail()[0];
    let side_by_side = width >= 590.0;
    let list_width = (width * 0.35).clamp(195.0, 330.0);
    let reveal = std::mem::take(&mut state.reveal);
    let mut list_body = || {
        for entry in &list {
            let selected = entry.change.id == open.change.id;
            if list_row(ui, entry, selected) {
                choose = Some(entry.change.id.clone());
            }
            if reveal && selected {
                ui.set_scroll_here_y(0.5);
            }
        }
    };
    if side_by_side {
        theme::scroll_region(ui, "##history-list", [list_width, 0.0], WindowFlags::empty(), ChildFlags::NONE, "Package journal list", || {
            let _face = theme::panel_face(ui, false);
            list_body();
        });
        drawer::beside(ui);
    } else {
        theme::bounded_list(ui, "##history-list", 0.0, theme::row_h() + ui.text_line_height_with_spacing() * 2.0, list.len(), 3, list_body);
        ui.separator();
    }

    let open = choose.as_ref().and_then(|id| list.iter().copied().find(|e| e.change.id == *id)).unwrap_or(open);
    if choose.is_some() {
        state.selected = choose;
        state.error = None;
        state.rename = None;
    }
    let change = &open.change;
    let id = format!("{package}/{}", change.id);
    let _id = ui.push_id(id.as_str());
    if state.detail.as_ref().is_none_or(|(id, _)| id != &change.id) {
        let dir = dir_of(&app.data_root(), package).ok().flatten();
        let package_items = dir.as_deref().map_or_else(Vec::new, items);
        let rows = change.rows.iter().map(|row| diff_row(row, dir.as_deref(), &package_items)).collect();
        state.detail = Some((change.id.clone(), rows));
    }
    let mut revert = false;
    theme::panel_body(ui, "##history-detail", || {
        {
            let _weight = theme::push_medium(ui);
            ui.text_wrapped(&change.name);
            controls::record(controls::Kind::Readout, &change.name);
        }
        let _colour = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::DIM);
        ui.text_wrapped(format!("{} · {} · {} · {}", change.id, when(&change.at), author(&change.by), open.maps));
        drop(_colour);
        controls::action_group(ui, |row| {
            if row.button("Rename###history-rename", ButtonKind::Secondary) {
                state.rename = Some(Rename::new(ChangeRef::new(package, change)));
            }
            revert = row.button("Revert this change###history-revert", ButtonKind::Danger);
        });
        if let Some(error) = &state.error {
            error_text(ui, error);
            controls::record(controls::Kind::Readout, error);
        }
        if let Some((_, rows)) = &state.detail {
            diff_table(ui, rows);
        }
    });
    if revert {
        let result = app.change_revert(package, &change.id);
        state.reverted(result);
        if state.error.is_none() {
            state.cache = None;
        }
    }
    let _ = rename_dialog(ui, app, &mut state.rename);
}

fn list_row(ui: &Ui, entry: &Entry, selected: bool) -> bool {
    let c = &entry.change;
    let id = format!("##history-{}", c.id);
    let count = crate::app::frame::plural(c.rows.len(), "row", "rows");
    let identity = format!("{} · {}", when(&c.at), author(&c.by));
    let scope = format!("{count} · {}", entry.maps);
    let hit = drawer::Row::new(&id, &c.name).selected(selected).draw(ui);
    controls::tooltip_data(ui, &[c.name.as_str(), &identity, &scope, &c.id]);
    let _colour = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::DIM);
    ui.text_wrapped(identity);
    ui.text_wrapped(scope);
    ui.separator();
    hit.clicked
}

fn error_text(ui: &Ui, error: &str) {
    let _colour = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::ERROR);
    ui.text_wrapped(error);
}

const RENAME: &str = "Rename change##rename-journal-change";

pub(in crate::ui) struct Rename {
    change: ChangeRef,
    name: String,
    error: Option<String>,
    opening: bool,
}

impl Rename {
    pub(in crate::ui) fn new(change: ChangeRef) -> Self {
        Self { name: change.name.clone(), change, error: None, opening: true }
    }
}

pub(in crate::ui) fn rename_dialog(ui: &Ui, app: &mut App, slot: &mut Option<Rename>) -> Option<Change> {
    let mut rename = slot.take()?;
    if rename.opening {
        ui.open_popup(RENAME);
    }
    let mut open = true;
    let Some(_modal) = controls::auto_dialog(ui, RENAME, Some(&mut open)) else {
        if open && ui.is_popup_open(RENAME) {
            *slot = Some(rename);
        }
        return None;
    };
    ui.text("Change name");
    let enter = controls::name_input(ui, "##history-change-name", &mut rename.name, "Name", controls::dialog_width(ui, 410.0), std::mem::take(&mut rename.opening));
    if let Some(error) = &rename.error {
        error_text(ui, error);
    }
    let (cancel, save) = controls::action_group(ui, |row| {
        let cancel = row.button("Cancel###history-rename-cancel", ButtonKind::Ghost);
        let save = row.button("Rename###history-rename-save", ButtonKind::Primary);
        (cancel, save)
    });
    if cancel || ui.is_key_pressed(dear_imgui_rs::Key::Escape) {
        ui.close_current_popup();
        return None;
    }
    if enter || save {
        match app.change_rename(&rename.change.package, &rename.change.id, &rename.name) {
            Ok(change) => {
                ui.close_current_popup();
                return Some(change);
            }
            Err(error) => rename.error = Some(error),
        }
    }
    drop(_modal);
    if open {
        *slot = Some(rename);
    }
    None
}

#[derive(Debug, PartialEq, Eq)]
struct DiffRow {
    cells: [String; 4],
    text: Option<Result<Vec<String>, String>>,
}

pub(super) const MISSING: &str = "\u{2014}";

pub(super) fn field_value(value: Option<&serde_yaml_ng::Value>) -> String {
    value.map_or_else(|| MISSING.into(), |v| {
        serde_json::to_value(v).map_or_else(
            |_| serde_yaml_ng::to_string(v).unwrap_or_default().trim_end().to_owned(),
            |json| value_words(&json),
        )
    })
}

fn patch_value(patch: Option<&Patch>) -> String {
    patch.map_or_else(|| MISSING.into(), |p| {
        let kind = p.op().map_or("patch", |kind| kind.word());
        let on = if p.on { "on" } else { "off" };
        let mut words = format!("{kind} · {on} · {}", maps_words(&p.maps));
        if let Some(label) = &p.label {
            words.push_str(&format!(" · {label}"));
        }
        words
    })
}

/// A manifest item in words: its kind, its map reach, its tag.
fn item_value(item: Option<&Item>) -> String {
    item.map_or_else(|| MISSING.into(), |i| {
        let mut words = format!("{} · {}", crate::app::changes_rows::kind_word(i), maps_words(&i.maps));
        if let Some(tag) = &i.tag {
            words.push_str(&format!(" · {tag}"));
        }
        words
    })
}

fn diff_row(row: &Row, dir: Option<&Path>, items: &[Item]) -> DiffRow {
    let mut text = None;
    let cells = match row {
        Row::Field(f) => [
            format!("{}\n{}", journal::short(&f.key), crate::app::field_addr::FieldPath(f.field.clone()).words()),
            field_value(f.disc.as_ref()), field_value(f.before.as_ref()), field_value(f.after.as_ref()),
        ],
        Row::Patch(p) => {
            let dump = |p: Option<&Patch>| p.map(serde_yaml_ng::to_string).transpose().map(|s| s.unwrap_or_default());
            text = Some(dump(p.before.as_ref()).and_then(|before| {
                dump(p.after.as_ref()).map(|after| line_diff(&before, &after))
            }).map_err(|e| e.to_string()));
            [row.what(), MISSING.into(), patch_value(p.before.as_ref()), patch_value(p.after.as_ref())]
        }
        Row::Header(h) => [format!("Package\n{}", h.field), MISSING.into(), field_value(h.before.as_ref()), field_value(h.after.as_ref())],
        Row::Item(i) => {
            // The whole entry as a line diff where a field changed.
            if let (Some(before), Some(after)) = (&i.before, &i.after) {
                let dump = |i: &Item| serde_yaml_ng::to_string(i).map_err(|e| e.to_string());
                text = Some(dump(before).and_then(|before| dump(after).map(|after| line_diff(&before, &after))));
            }
            [format!("{}\nitem · {}", i.label(), i.op.word()), MISSING.into(), item_value(i.before.as_ref()), item_value(i.after.as_ref())]
        }
        Row::File(f) => {
            let ext = Path::new(&f.file).extension().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
            let item = file_item(f, items);
            let kind = item.map(crate::app::changes_rows::kind_word)
                .unwrap_or_else(|| if ext.is_empty() { "file".into() } else { ext.clone() });
            if matches!(ext.as_str(), "rules" | "yaml" | "yml" | "toml" | "json" | "txt" | "hsc" | "h2script") {
                text = Some(file_diff(dir, f));
            }
            let size = |bytes: Option<u64>| bytes.map_or_else(|| MISSING.into(), |n| format!("{n} bytes"));
            [format!("{}\n{kind} · {}", f.file, f.op.word()), MISSING.into(), size(f.size_before), size(f.size_after)]
        }
    };
    DiffRow { cells, text }
}

fn file_diff(dir: Option<&Path>, file: &journal::FileRow) -> Result<Vec<String>, String> {
    let dir = dir.ok_or("Package folder unavailable")?;
    let read = |sha: Option<&str>| -> Result<String, String> {
        let Some(sha) = sha else { return Ok(String::new()) };
        let bytes = journal::blob(dir, sha)?;
        String::from_utf8(bytes).map_err(|_| format!("{} is not UTF-8 text", file.file))
    };
    Ok(line_diff(&read(file.before.as_deref())?, &read(file.after.as_deref())?))
}

/// A line edit script. Keep the common ends and find matching lines in
/// the changed span. For large rewrites, show that span as a replacement.
fn line_diff(before: &str, after: &str) -> Vec<String> {
    let before: Vec<_> = before.split_inclusive('\n').collect();
    let after: Vec<_> = after.split_inclusive('\n').collect();
    let common = before.iter().zip(&after).take_while(|(a, b)| a == b).count();
    let tail = before[common..].iter().rev().zip(after[common..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (a, b) = (&before[common..before.len() - tail], &after[common..after.len() - tail]);
    let mut out = Vec::new();
    let word = |prefix: char, line: &str| format!("{prefix} {}", line.trim_end_matches(['\r', '\n']));
    out.extend(before[..common].iter().map(|line| word(' ', line)));
    let stride = b.len() + 1;
    if !a.is_empty() && !b.is_empty() && (a.len() + 1).saturating_mul(stride) <= 1_000_000 {
        let mut lengths = vec![0u32; (a.len() + 1) * stride];
        for i in (0..a.len()).rev() {
            for j in (0..b.len()).rev() {
                let at = i * stride + j;
                lengths[at] = if a[i] == b[j] {
                    lengths[at + stride + 1] + 1
                } else {
                    lengths[at + stride].max(lengths[at + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < a.len() && j < b.len() {
            if a[i] == b[j] {
                out.push(word(' ', a[i]));
                i += 1;
                j += 1;
            } else if lengths[(i + 1) * stride + j] >= lengths[i * stride + j + 1] {
                out.push(word('-', a[i]));
                i += 1;
            } else {
                out.push(word('+', b[j]));
                j += 1;
            }
        }
        out.extend(a[i..].iter().map(|line| word('-', line)));
        out.extend(b[j..].iter().map(|line| word('+', line)));
    } else {
        out.extend(a.iter().map(|line| word('-', line)));
        out.extend(b.iter().map(|line| word('+', line)));
    }
    out.extend(before[before.len() - tail..].iter().map(|line| word(' ', line)));
    out
}

fn diff_table(ui: &Ui, rows: &[DiffRow]) {
    let Some(_table) = ui.begin_table_with_flags("##history-diff", 4, theme::table_flags()) else { return };
    for (name, width) in [("Field", 2.0), ("Disc", 1.0), ("Before", 1.0), ("After", 1.0)] {
        ui.table_setup_column(name, TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(width)));
    }
    theme::table_head(ui, &[]);
    for row in rows {
        ui.table_next_row();
        for cell in &row.cells {
            ui.table_next_column();
            ui.text_wrapped(cell);
        }
    }
    drop(_table);
    for row in rows {
        if let Some(text) = &row.text {
            theme::section(ui, row.cells[0].lines().next().unwrap_or_default());
            match text {
                Ok(lines) => {
                    for line in lines {
                        super::super::history::diff_line(ui, line, true);
                    }
                }
                Err(error) => error_text(ui, error),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use journal::{FieldRow, Note};

    fn field(before: f64, after: f64) -> Row {
        Row::Field(FieldRow {
            patch: "p-0001".into(),
            key: "weap:objects\\battle_rifle".into(),
            field: "rounds_per_second".into(),
            maps: Maps::Names(vec!["lockout".into()]),
            disc: Some(serde_yaml_ng::to_value(2.4).unwrap()),
            before: Some(serde_yaml_ng::to_value(before).unwrap()),
            after: Some(serde_yaml_ng::to_value(after).unwrap()),
        })
    }

    fn entry(id: &str, by: &str) -> Entry {
        let change = Change {
            id: id.into(), name: id.into(), at: "2026-12-16T14:02:00Z".into(), by: by.into(),
            reverts: None, moved_from: None, moved_to: None, rows: vec![field(2.4, 3.0)],
        };
        Entry { maps: reach(&change, &[]), change }
    }

    #[test]
    fn history_lists_later_journal_entries_first_even_at_the_same_time() {
        let entries = [entry("c-0001", "owner"), entry("c-0002", "agent:br")];
        let ids: Vec<_> = visible(&entries, false).map(|e| e.change.id.as_str()).collect();
        assert_eq!(ids, ["c-0002", "c-0001"]);
        assert_eq!(entries[0].maps, "lockout only");
    }

    #[test]
    fn history_by_agents_includes_chat_and_director_and_excludes_the_owner() {
        let entries = [entry("c-0001", "agent:br"), entry("c-0002", "chat"), entry("c-0003", "owner"), entry("c-0004", "director")];
        let by: Vec<_> = visible(&entries, true).map(|e| e.change.by.as_str()).collect();
        assert_eq!(by, ["director", "chat", "agent:br"]);
    }

    #[test]
    fn history_diff_rows_show_field_values_text_edits_and_file_sizes() {
        let field = diff_row(&field(2.8, 3.0), None, &[]);
        assert_eq!(field.cells, ["battle_rifle\nRounds per second", "2.4000", "2.8000", "3.0000"]);
        assert_eq!(field.text, None);

        let temp = crate::app::graph::tests::Temp::new("history-diff");
        let dir = temp.path("package");
        std::fs::create_dir_all(&dir).unwrap();
        let text = journal::file_row(&dir, "rules.yaml", None, Some(b"mode: slayer\nscore: 25\n"), Some(b"mode: slayer\nscore: 50\n")).unwrap().unwrap();
        let text = diff_row(&text, Some(&dir), &[]);
        assert_eq!(text.cells, ["rules.yaml\nyaml · replace", MISSING, "23 bytes", "23 bytes"]);
        assert_eq!(text.text.unwrap().unwrap(), ["  mode: slayer", "- score: 25", "+ score: 50"]);
        assert_eq!(line_diff("old\nkeep\nold\n", "new\nkeep\nnew\n"), ["- old", "+ new", "  keep", "- old", "+ new"]);

        let binary = journal::file_row(&dir, "shot.wav", None, None, Some(b"1234")).unwrap().unwrap();
        let binary = diff_row(&binary, Some(&dir), &[]);
        assert_eq!(binary.cells, ["shot.wav\nwav · add", MISSING, MISSING, "4 bytes"]);
        assert_eq!(binary.text, None);
    }

    #[test]
    fn history_shows_a_package_field_and_an_item_before_and_after() {
        let header = Row::Header(journal::HeaderRow { field: "credit.release".into(), before: None, after: Some("2".into()) });
        assert_eq!(diff_row(&header, None, &[]).cells, ["Package\ncredit.release", MISSING, MISSING, "2"]);
        let item = |maps: Maps| Item {
            kind: content::package::Kind::Sound, source: Some("shot.wav".into()), inputs: Vec::new(), tag: None,
            maps, replaces: None, was: None, like: None, preset: None,
        };
        let row = Row::Item(journal::ItemRow {
            op: journal::Op::Replace, at: 0, before: Some(item(Maps::default())), after: Some(item(Maps::Names(vec!["lockout".into()]))),
        });
        let shown = diff_row(&row, None, &[]);
        assert_eq!(shown.cells, ["shot.wav\nitem · replace", MISSING, "sound · every map", "sound · lockout only"]);
        assert!(shown.text.unwrap().unwrap().iter().any(|l| l.starts_with("+ ")));
        let change = |rows| Change {
            id: "c-0001".into(), name: "a".into(), at: String::new(), by: "owner".into(),
            reverts: None, moved_from: None, moved_to: None, rows,
        };
        assert_eq!(reach(&change(vec![header]), &[]), "package details");
        assert_eq!(reach(&change(vec![row]), &[]), "every map");
    }

    #[test]
    fn history_keeps_the_full_revert_refusal_on_the_open_change() {
        let temp = crate::app::graph::tests::Temp::new("history-refused");
        let mut app = App::new();
        app.set_data_root(temp.path("data"));
        crate::app::package_doc::new(&app.data_root(), "br", "Reach BR").unwrap();
        let dir = dir_of(&app.data_root(), "br").unwrap().unwrap();
        for (name, before, after) in [("First tuning", 2.4, 2.8), ("Later tuning", 2.8, 3.0)] {
            let note = Note { name: Some(name.into()), ..Note::default() };
            journal::record(&dir, "owner", "2026-12-16T14:02:00Z", note, vec![field(before, after)]).unwrap();
        }

        let mut state = History::default();
        state.open("c-0001");
        state.reverted(app.change_revert("br", "c-0001"));
        assert_eq!(state.selected.as_deref(), Some("c-0001"));
        assert_eq!(state.error.as_deref(), Some("c-0002 (\"Later tuning\") changed battle_rifle rounds_per_second after c-0001: revert c-0002 first"));
        assert_eq!(app.change_list("br").unwrap().len(), 2);

        state.reverted(Ok(entry("c-0003", "owner").change));
        assert_eq!(state.selected.as_deref(), Some("c-0003"));
        assert_eq!(state.error, None);
    }
}
