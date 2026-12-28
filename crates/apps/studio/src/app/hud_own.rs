//! The map the HUD tool has open for itself: opened from the source or from
//! a package, its edits kept as patches of the write target, its own Undo,
//! and its save as a patched `.map` (docs/tools/hud-edit/hud-editor.md).
//! The browser has none: it shows the HUDs of the map that is open.

use std::path::Path;
use std::sync::Arc;

use editor_core::packages;
use hud_edit::{HudSession, Mode, Value, WidgetKey, WidgetKind};
use scenario_edit::MapSource as EditSource;

use crate::app::{App, TagWrite};

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Keep a loose/generated map's local reader and save path while supplying
    /// the same Halo 2 shared-cache fallback that scenario previews use.
    pub(crate) fn hud_source(&self, source: EditSource) -> EditSource {
        if source.shared.is_some()
            || source.region.is_some()
            || crate::app::halo2_disc::has_shared_beside(&source.path)
        {
            return source;
        }
        let shared = self
            .shared_caches()
            .filter(|place| {
                place.is_file()
                    || ["shared", "single_player_shared", "mainmenu"]
                        .iter()
                        .any(|name| place.join(format!("{name}.map")).is_file())
            })
            .or_else(|| self.halo2_fallback.as_deref().and_then(crate::app::halo2_disc::shared));
        source.with_shared(shared)
    }

    /// Opens a map of the source in the HUD tool.
    pub(in crate::app) fn hud_open_map(&mut self, name: &str) {
        let Some(source) = self.map_location(name) else {
            self.error("open a disc, map or folder first");
            return;
        };
        let r = source
            .map_err(|e| anyhow::anyhow!("{e}"))
            .and_then(|s| {
                let source = self.hud_source(s);
                self.hud.open(name, None, None, || HudSession::open(source, name))
            });
        match r {
            Ok(n) => self.log_debug(format!("{name}: {n} HUDs")),
            Err(e) => self.error(format!("{name}: {e:#}")),
        }
    }

    /// Opens a package from the Maps list (a converted Halo 1 map) in the
    /// HUD tool: its bytes, with the shared caches from the open disc.
    pub(in crate::app) fn hud_open_package(&mut self, key: &str) {
        let Some(entry) = self.packages.iter().find(|e| e.key() == key).cloned() else {
            self.error(format!("no package {key}"));
            return;
        };
        let maps = self.session.maps_dir();
        let r = packages::read_map(&maps, &entry, None).and_then(|bytes| {
            let anchor = self
                .source
                .as_ref()
                .and_then(|s| s.location("shared").ok())
                .map(|(path, region)| EditSource::region(path, region))
                .unwrap_or_else(|| EditSource::file(maps.join(&entry.dir).join("package.map")));
            let source = EditSource {
                bytes: Some(Arc::from(bytes)),
                ..anchor
            };
            let source = self.hud_source(source);
            let name = entry.label();
            self.hud.open(&name, None, None, || HudSession::open(source, &name))
        });
        match r {
            Ok(n) => self.log_debug(format!("{}: {n} HUDs", entry.label())),
            Err(e) => self.error(format!("{}: {e:#}", entry.label())),
        }
    }

    pub(in crate::app) fn hud_set(&mut self, key: WidgetKey, field: &str, v: Value, merge: bool) {
        if self.hud_put_followed(key, &[(field, v)], field, merge) {
            return;
        }
        let r = match self.hud.session.as_mut() {
            Some(s) => s.set(key, field, v, merge),
            None => Err(anyhow::anyhow!("no HUD open")),
        };
        self.hud_result(r);
        if !merge {
            self.hud_sync_patches();
        }
    }

    pub(in crate::app) fn hud_move(&mut self, key: WidgetKey, mode: Mode, to: (i16, i16), merge: bool) {
        let (across, down) = hud_edit::layout::offset_keys(mode);
        let place = [(across, Value::Int(to.0.into())), (down, Value::Int(to.1.into()))];
        if self.hud_put_followed(key, &place, "place", merge) {
            return;
        }
        let r = match self.hud.session.as_mut() {
            Some(s) => s.move_to(key, mode, to, merge),
            None => Err(anyhow::anyhow!("no HUD open")),
        };
        self.hud_result(r);
        if !merge {
            self.hud_sync_patches();
        }
    }

    /// Keeps the HUD shown as patches of the write target: one `set` for
    /// each field that differs from the map, with the map's value as its
    /// `from`, over the tag's default maps ([`hud_lines`]). A step that
    /// merges (a drag in progress) waits for the step that ends it, so a
    /// drag is one write. Undo and redo run it too: a field back at the
    /// map's value has no patch.
    pub fn hud_sync_patches(&mut self) {
        // The tag document sends its own.
        if self.hud.follows.is_some() {
            return;
        }
        let Some(hud) = self.hud.session.as_ref().and_then(|s| s.hud()) else {
            return;
        };
        let tag = format!("nhdt:{}", hud.name);
        let lines = hud_lines(hud);
        let result = self.patch_sets_replace(&tag, is_hud_patch, lines, "HUD");
        if let Err(e) = result {
            self.error(format!("HUD edits as patches: {e}"));
        }
    }

    pub(in crate::app) fn hud_save_as(&mut self, path: &Path) {
        let Some(s) = self.hud.session.as_mut() else {
            self.error("no HUD open");
            return;
        };
        match s.save_as(path) {
            Ok(n) => self.info(format!("saved {} ({n} bytes)", path.display())),
            Err(e) => self.error(format!("{}: {e:#}", path.display())),
        }
    }

    /// Writes bytes of a widget of the tool's own map, as one step.
    pub(in crate::app) fn hud_write_own(&mut self, w: &TagWrite) {
        let r = match self.hud.session.as_mut() {
            Some(s) => s.write(w.address, &w.bytes, &w.label, w.merge).map(drop),
            None => Err(anyhow::anyhow!("no HUD open")),
        };
        self.hud_result(r);
        if w.merge.is_none() {
            self.hud_sync_patches();
        }
    }

    pub(in crate::app) fn hud_undo_redo(&mut self, undo: bool) -> bool {
        if crate::ui::sandbox::editing(self) {
            return crate::ui::sandbox::step(self, undo);
        }
        // The steps of a HUD of the level are its tag document's.
        if self.hud.follows.is_some() {
            return match self.hud_doc_step(undo) {
                Ok(Some(label)) => {
                    self.info(format!("{} {label}", if undo { "undid" } else { "redid" }));
                    true
                }
                Ok(None) => false,
                Err(why) => {
                    self.error(why);
                    false
                }
            };
        }
        let Some(s) = self.hud.session.as_mut() else {
            return false;
        };
        let on = s.current;
        let done = if undo { s.undo() } else { s.redo() };
        // The step may be of another HUD, which is then the one shown.
        if s.current != on {
            (self.hud.was, self.hud.before) = (None, None);
        }
        match done {
            Some(label) => {
                self.hud.redraw();
                self.hud_sync_patches();
                self.info(format!("{} {label}", if undo { "undid" } else { "redid" }));
                true
            }
            None => false,
        }
    }
}

/// The tag path a HUD tool field is written to, from the layout the HUD
/// tool edits to the `nhdt` definition's (`defs/nhdt.txt`): `(path, None)`
/// for a field of one value, `(path, Some(i))` for the `i`th of a pair.
fn tag_field(kind: WidgetKind, key: &str) -> Option<(String, Option<usize>)> {
    let mode = |n: char| match n {
        '0' => Some("full"),
        '1' => Some("half"),
        '2' => Some("quarter"),
        _ => None,
    };
    let whole = |p: &str| Some((p.to_owned(), None));
    match key {
        "anchor" | "flags" | "special" => return whole(key),
        "justify" if kind == WidgetKind::Text => return whole("justification"),
        _ => {}
    }
    if let Some(n) = key.strip_prefix("in")
        && let Ok(i) = n.parse::<usize>()
        && i < 4
    {
        return whole(&format!("input_{}", i + 1));
    }
    if let Some(w) = key.strip_prefix("show_") {
        return whole(&format!("show_when_{w}"));
    }
    if let Some(w) = key.strip_prefix("hide_") {
        return whole(&format!("hide_when_{w}"));
    }
    let last = key.chars().last()?;
    let m = mode(last)?;
    let head = &key[..key.len() - 1];
    match (kind, head) {
        (WidgetKind::Bitmap, "seq") => whole(&format!("sequence_{m}")),
        (WidgetKind::Text, "font") => whole(&format!("font_{m}")),
        (_, "x") => Some((format!("offset_{m}"), Some(0))),
        (_, "y") => Some((format!("offset_{m}"), Some(1))),
        (WidgetKind::Bitmap, "rx") => Some((format!("registration_{m}"), Some(0))),
        (WidgetKind::Bitmap, "ry") => Some((format!("registration_{m}"), Some(1))),
        _ => None,
    }
}

const ANCHORS: [&str; 5] = ["top_right", "top_left", "bottom_left", "bottom_right", "centre"];
const JUSTIFICATIONS: [&str; 3] = ["start", "centre", "end"];

/// One field's value as the patch's JSON (`None`: a tag reference or a
/// string ID, which the Tags bench edits).
fn field_json(path: &str, v: Value) -> Option<serde_json::Value> {
    use serde_json::json;
    match v {
        Value::Int(i) => Some(match path {
            "anchor" => usize::try_from(i).ok().and_then(|n| ANCHORS.get(n)).map_or(json!(i), |n| json!(n)),
            "justification" => usize::try_from(i).ok().and_then(|n| JUSTIFICATIONS.get(n)).map_or(json!(i), |n| json!(n)),
            _ => json!(i),
        }),
        Value::Float(f) => Some(json!(f)),
        Value::Tag(_) | Value::String(_) => None,
    }
}

/// The `set` lines of the HUD shown: `(path, value, from)` for each field
/// of an edited widget that differs from the map, a pair (an offset, a
/// registration) as one line of both its numbers.
pub(crate) fn hud_lines(
    hud: &hud_edit::model::Hud,
) -> Vec<(String, serde_json::Value, Option<serde_json::Value>)> {
    use std::collections::BTreeSet;

    use serde_json::json;
    let mut out = Vec::new();
    for w in hud.widgets.iter().filter(|w| w.is_dirty()) {
        let mut was = w.clone();
        was.bytes = was.original.clone();
        let block = match w.key.kind {
            WidgetKind::Bitmap => "bitmap_widgets",
            WidgetKind::Text => "text_widgets",
        };
        let fields = w.key.kind.fields();
        let mut pairs = BTreeSet::new();
        for f in fields {
            let Some((path, part)) = tag_field(w.key.kind, f.key) else {
                continue;
            };
            let (now, before) = (w.get_field(f), was.get_field(f));
            if now == before {
                continue;
            }
            match part {
                None => {
                    if let (Some(v), Some(from)) = (field_json(&path, now), field_json(&path, before)) {
                        out.push((format!("{block}[{}].{path}", w.key.index), v, Some(from)));
                    }
                }
                Some(_) => {
                    pairs.insert(path);
                }
            }
        }
        for path in pairs {
            let pair = |of: &hud_edit::model::Widget| -> Vec<serde_json::Value> {
                let mut v = vec![json!(0); 2];
                for f in fields {
                    if let Some((p, Some(i))) = tag_field(w.key.kind, f.key)
                        && p == path
                        && let Some(x) = field_json(&p, of.get_field(f))
                    {
                        v[i] = x;
                    }
                }
                v
            };
            out.push((format!("{block}[{}].{path}", w.key.index), json!(pair(w)), Some(json!(pair(&was)))));
        }
    }
    out
}

/// A patch the HUD tool made: one `set` of a widget's field.
fn is_hud_patch(p: &::workspace::patches::Patch) -> bool {
    p.label.as_deref() == Some("HUD")
        && p.block.is_empty()
        && p.raw.is_none()
        && p.new.is_none()
        && p.take.is_none()
        && p.set.len() == 1
}
