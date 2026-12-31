//! A row of `command.list` as the command pane shows it.
use map::FourCC;
use serde_json::Value;
use tags::repo::TagKey;

use crate::app::kinds;
use crate::ui::kit::find::{Found, Kind};
use crate::ui::kit::icon::Icon;
use crate::ui::native_menu;
use crate::ui::tags::class;
use crate::ui::tags::preview::{self, PeekKind};

/// The row's text under `key`, "" when it has none.
pub(super) fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or("")
}

/// The arguments a row asks for before it runs.
pub(super) fn fields(row: &Value) -> &[Value] {
    row["fields"].as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// A tag row's `tag:<map>:<group>:<path>` id, split.
pub(super) fn tag_parts(id: &str) -> Option<(&str, FourCC, &str)> {
    let rest = id.strip_prefix("tag:")?;
    let mut parts = rest.splitn(3, ':');
    let (map, group, path) = (parts.next()?, parts.next()?, parts.next()?);
    let group = tags::defs::parse_fourcc(&format!("{group:4}"))?;
    Some((map, group, path))
}

/// The tag a row is, when the shown level (`shown`) holds it: one that
/// names no level is the shown one's.
pub(super) fn shown_tag(row: &Value, shown: Option<&str>) -> Option<TagKey> {
    let (map, group, path) = tag_parts(text(row, "id"))?;
    let here = map.is_empty() || shown.is_some_and(|shown| shown.eq_ignore_ascii_case(map));
    here.then(|| TagKey::new(group, path))
}

/// `path` split into its folder and its last part.
pub(super) fn split(path: &str) -> (&str, &str) {
    match path.rfind(['\\', '/']) {
        Some(at) => (&path[..at], &path[at + 1..]),
        None => ("", path),
    }
}

/// A level stem is a short location, even when the folder is deep.
fn place(group: FourCC, map: &str, shown: Option<&str>) -> String {
    let kind = kinds::extension(group).replace('_', " ");
    let mut name = if map.is_empty() { shown.unwrap_or_default() } else { map }.replace('_', " ");
    if name.is_empty() { return kind; }
    if let Some(first) = name.get_mut(..1) { first.make_ascii_uppercase(); }
    format!("{kind}, {name}")
}

/// What a row is among the results.
fn kind(row: &Value) -> Kind {
    match text(row, "kind") {
        "tag" => Kind::Tag,
        "object" => Kind::Placed,
        "field" => Kind::Field,
        "command" | "panel" => Kind::Command,
        "setting" => Kind::Setting,
        "help" | "guide" => Kind::Help,
        "recent" => Kind::Recent,
        "method" => Kind::Method,
        _ => Kind::File,
    }
}

/// A row's picture. A document that was open keeps its own
/// (`recent:<doc id>:<title>`, a tag's doc id `<group>:<path>`, the
/// level's `map`).
fn icon(row: &Value) -> Icon {
    let id = text(row, "id");
    if let Some((_, group, _)) = tag_parts(id) {
        return class::icon(group);
    }
    if let Some(doc) = id.strip_prefix("recent:") {
        let head = doc.split_once(':').map_or(doc, |(head, _)| head);
        if head == "map" {
            return Icon::Level;
        }
        let group = (head.len() <= 4).then(|| tags::defs::parse_fourcc(&format!("{head:4}"))).flatten();
        return group.filter(|g| kinds::extension_known(*g).is_some()).map_or(Icon::Clock, class::icon);
    }
    match text(row, "kind") {
        "level" => Icon::Level,
        "project" => Icon::Folder,
        "package" => Icon::Package,
        "voice" => Icon::Mic,
        "field" => Icon::Label,
        "object" => Icon::Target,
        "panel" => Icon::Layers,
        "setting" => id.strip_prefix("menu:").and_then(native_menu::picture).unwrap_or(Icon::Settings),
        "help" | "guide" => Icon::Help,
        "command" => id.strip_prefix("menu:").and_then(native_menu::picture).unwrap_or(Icon::Console),
        "method" => Icon::Terminal,
        _ => Icon::Crate,
    }
}

/// A row that cannot be used now: where it is, and why.
fn off(detail: &str) -> (String, String) {
    let detail = detail.strip_prefix("On \u{b7} ").or(detail.strip_prefix("Off \u{b7} ")).unwrap_or(detail);
    match detail.split_once(" \u{b7} ") {
        Some((place, why)) => (place.to_owned(), why.to_owned()),
        None => (detail.to_owned(), "Not available right now".to_owned()),
    }
}

/// `row` as a result, over the level `shown`.
pub(super) fn found(row: &Value, shown: Option<&str>) -> Found {
    let (kind, icon) = (kind(row), icon(row));
    let one_line = |s: &str| s.lines().next().unwrap_or("").to_owned();
    if let Some((map, group, path)) = tag_parts(text(row, "id")) {
        let here = shown_tag(row, shown).is_some();
        let sound = matches!(preview::peek_kind(group), PeekKind::Sound { .. });
        return Found {
            beside: here,
            tree: "the Library",
            inside: here,
            used: true,
            copies: true,
            plays: (here && sound).then_some(false),
            tag: if here { format!("{}:{path}", tags::defs::fourcc_text(group)) } else { String::new() },
            ..Found::new(kind, icon, text(row, "label"), place(group, map, shown))
        };
    }
    let field = &row["field"];
    if field.is_object() {
        let mut note = "field".to_owned();
        if let Some(parent) = field["crumbs"].as_array().and_then(|c| c.last()).and_then(Value::as_str) {
            note.push_str(&format!(", {parent}"));
        }
        let value = one_line(text(field, "value"));
        if !value.is_empty() { note.push_str(&format!(" · {}", split(&value).1)); }
        return Found { copies: true, ..Found::new(kind, icon, text(row, "label"), note) };
    }
    let what = text(row, "kind");
    let detail = text(row, "detail");
    let (place, why) = off(detail);
    let note = match what {
        "command" | "setting" if text(row, "id").starts_with("menu:") => {
            let menu = place.split(" › ").next().unwrap_or("");
            if menu.is_empty() { what.to_owned() } else { format!("{what}, {menu}") }
        }
        "object" if shown.is_some() => format!("object, {}", shown.unwrap_or_default()),
        "item" => format!("item, {}", detail.split(" · ").next().unwrap_or("package")),
        "level" => detail.split(" · ").nth(1).map_or_else(|| "level".to_owned(), |where_| format!("level, {where_}")),
        "method" => "API method".to_owned(),
        "help" => "shortcut".to_owned(),
        "recent" => "recent tab".to_owned(),
        "guide" if !detail.is_empty() && detail != "Guide" => format!("guide, {detail}"),
        _ => what.to_owned(),
    };
    let mut found = Found::new(kind, icon, one_line(text(row, "label")), note);
    if what == "command" { found.keys = text(row, "shortcut").to_owned(); }
    if row["enabled"] == false {
        found.off = Some(if what == "panel" { place } else { why });
    }
    found.verb = match what {
        "panel" => "Go to it",
        "help" => "Show every key",
        _ if !fields(row).is_empty() => "Fill in and run",
        _ => "",
    };
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_tag_row_id_splits_into_map_group_and_path() {
        let (map, group, path) = tag_parts("tag:zanzibar:weap:objects\\weapons\\rifle").unwrap();
        assert_eq!((map, group.0, path), ("zanzibar", *b"weap", "objects\\weapons\\rifle"));
        // A group with a trailing space is written trimmed.
        let (_, group, _) = tag_parts("tag::sky:sky\\day").unwrap();
        assert_eq!(group.0, *b"sky ");
        assert!(tag_parts("level:h2:zanzibar").is_none());
        assert!(tag_parts("tag:zanzibar:weap").is_none());
    }

    #[test]
    fn a_tag_of_another_level_says_which_and_stays_shut() {
        let row = json!({"id": "tag:lockout:weap:objects\\weapons\\rifle", "kind": "tag", "label": "rifle"});
        let here = found(&row, Some("Lockout"));
        assert_eq!((here.words.as_str(), here.note.as_str()), ("rifle", "weapon, Lockout"));
        assert!(here.beside && here.inside && here.copies && here.plays.is_none());
        let there = found(&row, Some("zanzibar"));
        assert_eq!(there.note, "weapon, Lockout");
        assert!(!there.beside && !there.inside && there.copies && !there.tree.is_empty());
        // One that names no level is the shown one's.
        let any = json!({"id": "tag::snd!:sound\\boom", "kind": "tag", "label": "boom"});
        assert_eq!(found(&any, None).plays, Some(false));
    }

    #[test]
    fn a_field_reads_its_lists_then_its_value() {
        let row = json!({"id": "field:0x1:parts[0].value", "kind": "field", "label": "Value", "detail": "",
            "field": {"tag": "weap: a\\b", "crumbs": ["Parts 0  kit"], "value": "7", "type": "Whole number", "path": "parts[0].value"}});
        let f = found(&row, None);
        assert_eq!((f.kind, f.words.as_str(), f.note.as_str()), (Kind::Field, "Value", "field, Parts 0  kit · 7"));
    }

    #[test]
    fn a_command_that_is_off_says_where_it_is_and_why() {
        let row = json!({"id": "menu:save", "kind": "command", "label": "Save", "shortcut": "Cmd+S",
            "detail": "File \u{203a} Save \u{b7} Nothing is unsaved", "enabled": false});
        let f = found(&row, None);
        assert_eq!((f.kind, f.icon, f.keys.as_str()), (Kind::Command, Icon::Save, "Cmd+S"));
        assert_eq!((f.note.as_str(), f.off.as_deref()), ("command, File", Some("Nothing is unsaved")));
        let row = json!({"id": "menu:snap-grid", "kind": "setting", "label": "Snap to grid",
            "detail": "Off \u{b7} View \u{203a} Snapping \u{b7} Open the ick window first", "enabled": false});
        let f = found(&row, None);
        assert_eq!((f.kind, f.note.as_str(), f.off.as_deref()), (Kind::Setting, "setting, View", Some("Open the ick window first")));
    }

    #[test]
    fn a_method_says_what_it_asks_for() {
        let row = json!({"id": "method:shell.front", "kind": "method", "label": "shell.front", "detail": "Bring a tab forward",
            "enabled": true, "fields": [{"name": "tab", "shape": "string", "required": false}]});
        let f = found(&row, None);
        assert_eq!((f.kind, f.verb), (Kind::Method, "Fill in and run"));
    }

    #[test]
    fn a_recent_document_keeps_its_picture() {
        let icon = |id: &str| icon(&json!({"id": id, "kind": "recent"}));
        assert_eq!(icon("recent:map:Ascension"), Icon::Level);
        assert_eq!(icon("recent:vehi:objects\\vehicles\\banshee\\banshee:banshee"), Icon::Vehicle);
        assert_eq!(icon("recent:playlists:Playlists"), Icon::Clock);
    }
}
