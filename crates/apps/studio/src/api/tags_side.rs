//! `tags.side` (docs/apps/studio/editor-tags.md, "The side"): what fills the
//! Tags home beside the library tree. It reads the same state the panel
//! draws (`app::tags_side`): which of the empty Inspector, a folder's gallery or a
//! tag's own preview is up, the levels Continue offers, and the gallery's
//! cards with the state of each picture. It starts no picture: the window
//! asks for the ones on view.
use serde_json::{Value, json};
use studio_proto::{code, method as m};

use super::bench::library_tags;
use super::{MethodDef, P, Provider, Reply, def, err};
use crate::App;
use crate::app::tags_side::{self, CardKind, Opened, RECENT_SHOWN, SideView};

const SIDE: MethodDef = def(
    m::TAGS_SIDE,
    "What fills the Tags home beside the library tree (docs/apps/studio/editor-tags.md, \"The side\"). `view` is `empty` (nothing selected), `folder` (a folder of the tree was clicked) or `tag` (a tag is in front: its own preview, unchanged). `folder` picks a folder as a click on the tree would, `clear` drops it. Home’s `continue` is `{level, recent}`: the level last opened (its `title`, `line`, `opened_at`, `opened_ago`, whether it has a `picture`, `current`) and up to five more, newest first, each with how to open it; levels whose source is gone are left out. `gallery` (a folder is up) is `{folder, count, cards}`: the tags under the folder, its own first, each with `kind` (`bitmap`, `model`, `waveform` or `glyph`), `picture` (`unasked`, `pending`, `ready`, `failed`) and, when ready, `key`: the map checksum and tag id the picture is kept under (memory and `<cache dir>/studio/tag-thumbs`). The gallery here lists every tag under the folder; the window lists the tree's filtered ones. Needs the Index for a gallery (NOT_YET while it builds)",
    r#"{"folder?":"string (a folder path, `\\`-joined)","clear?":"boolean","limit?":"integer (cards; default 200)"}"#,
    r#"{"view":"empty|folder|tag","folder":"string|null","tag":"string|null","continue":"{level:Level|null,recent:[Level]}","gallery":"{folder,count,pending,cards:[{address,name,group,kind,picture,key?}]}|null"}"#,
    r#"{"folder":"objects\\weapons"}"#,
);

pub struct TagsSideApi;

impl Provider for TagsSideApi {
    fn methods(&self) -> Vec<MethodDef> {
        vec![SIDE]
    }

    fn call(&mut self, app: &mut App, method: &str, params: &Value) -> Option<Reply> {
        (method == m::TAGS_SIDE).then(|| side(app, &P(params)))
    }
}

fn level_json(s: &tags_side::Shown<'_, '_>, now: u64) -> Value {
    json!({
        "title": s.entry.title,
        "line": s.entry.line,
        "opened_at": s.recent.at,
        "opened_ago": tags_side::opened_ago(now, s.recent.at),
        "picture": s.entry.picture.is_some(),
        "current": s.entry.current,
        "open": Opened::of(&s.with).to_json_pub(),
    })
}

fn side(app: &mut App, p: &P) -> Reply {
    let front = app.side_front();
    if p.get("clear").and_then(Value::as_bool) == Some(true) {
        app.frame.side.clear_folder();
    }
    if let Some(folder) = p.opt_str("folder")? {
        let folder = folder.replace('/', "\\");
        app.frame.side.pick_folder(folder.trim_matches('\\'), front.as_deref());
    }
    app.frame.side.settle(front.as_deref());
    let view = app.frame.side.view(front.as_deref());
    let limit = p.opt_usize("limit")?.unwrap_or(200);
    let now = tags_side::now();

    let recent = app.recent_levels();
    let (level, more) = {
        let catalog = app.level_catalog("");
        let shown = tags_side::resolve(&recent, &catalog);
        let mut levels = shown.iter().map(|s| level_json(s, now));
        let level = levels.next().unwrap_or(Value::Null);
        (level, levels.take(RECENT_SHOWN).collect::<Vec<_>>())
    };

    let gallery = match &view {
        SideView::Folder(folder) => Some(gallery(app, folder, limit)?),
        _ => None,
    };
    Ok(json!({
        "view": view.word(),
        "folder": match &view { SideView::Folder(f) => json!(f), _ => Value::Null },
        "tag": match &view { SideView::Tag(a) => json!(a), _ => Value::Null },
        "continue": {"level": level, "recent": more},
        "gallery": gallery,
    }))
}

/// The tags under `folder` as the gallery lists them: its own first, then
/// its subfolders', each by name.
fn gallery(app: &mut App, folder: &str, limit: usize) -> Reply {
    let rows = library_tags(app, None, None, None).map_err(|e| err(code::NOT_YET, e))?;
    let cards = under(folder, rows.iter().map(|r| (r.path.as_str(), r.group.as_str(), r.address.as_str())));
    let total = cards.len();
    let cards: Vec<Value> = cards
        .into_iter()
        .take(limit)
        .map(|(path, group, address)| {
            let code = crate::ui::library::group_code(group);
            let thumb = app.frame.side.thumbs.get(address);
            let kind = CardKind::of(code);
            let mut card = json!({
                "address": address,
                "name": crate::app::tag_tree::leaf(path),
                "group": group,
                "kind": kind.word(),
                "picture": if kind == CardKind::Glyph { "glyph" } else { thumb.word() },
            });
            if let Some(key) = app.frame.side.thumbs.key_of(address) {
                card["key"] = json!(key.text());
            }
            card
        })
        .collect();
    Ok(json!({
        "folder": folder,
        "count": total,
        "pending": app.frame.side.thumbs.pending(),
        "cards": cards,
    }))
}

/// `(path, group, address)` of the tags under `folder`, its own first and
/// then the subfolders', each by lower-cased path.
pub(crate) fn under<'a>(
    folder: &str,
    tags: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
) -> Vec<(&'a str, &'a str, &'a str)> {
    let prefix = format!("{folder}\\");
    let mut found: Vec<_> = tags
        .filter_map(|(path, group, address)| {
            let rest = path.replace('/', "\\");
            let rest = rest.strip_prefix(&prefix)?.to_owned();
            Some((rest.contains('\\'), rest.to_lowercase(), (path, group, address)))
        })
        .collect();
    found.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    found.into_iter().map(|(_, _, t)| t).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folders_own_tags_come_before_its_subfolders() {
        let all = [
            ("objects\\weapons\\rifle\\rifle", "weap", "a"),
            ("objects\\weapons\\pistol", "weap", "b"),
            ("objects\\weapons\\Alpha", "weap", "c"),
            ("objects\\vehicles\\hog", "vehi", "d"),
            ("objects\\weapons2\\x", "weap", "e"),
            ("objects/weapons/smg", "weap", "f"),
        ];
        let got: Vec<_> = under("objects\\weapons", all.into_iter()).into_iter().map(|t| t.2).collect();
        assert_eq!(got, ["c", "b", "f", "a"]);
        assert!(under("objects\\nothing", all.into_iter()).is_empty());
    }
}
