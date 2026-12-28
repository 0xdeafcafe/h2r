//! What the map's `clds` and `wrld` tags share in Studio
//! (docs/apps/studio/light-lens.md, "Clouds and the world as tags";
//! docs/engine/native-render/post/clouds.md, "The cloud tag"): finding the
//! map's tag in the open map's tag document and the `content/sky` item
//! whose source gives it, editing a source's `fields` lines in place, and
//! adding an item for a map that has none. `app::clouds` and
//! `app::world_tag` build on these.
//!
//! A map holds at most one tag of each group (the game takes the first,
//! whatever its path); its source is `tags/<name>.clds.yaml` or
//! `.wrld.yaml` of the last `tag` item whose `maps` take the map, the rule
//! the package build follows.
use std::path::{Path, PathBuf};

use content::package::{Kind, MANIFEST_FILE, Manifest, Maps};
use map::TagId;

pub use crate::app::clouds::yaml_num;
use crate::app::{App, TagDoc, TagWrite};
use crate::play::look::{self, FileChange, SavePlan};

/// One of the two groups: its word, its path by convention, its source's
/// suffix, and words for the plan's lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    pub word: [u8; 4],
    /// The tag path an added item gives it (`sky\clouds`).
    pub path: &'static str,
    /// The source's suffix: `clds.yaml`.
    pub suffix: &'static str,
    /// What it is, in words: `cloud layer`.
    pub noun: &'static str,
    /// The button that adds one: `Add clouds`.
    pub add: &'static str,
}

pub const CLDS: Group = Group {
    word: sky_clouds::tag::GROUP,
    path: "sky\\clouds",
    suffix: "clds.yaml",
    noun: "cloud layer",
    add: "Add clouds",
};

pub const WRLD: Group = Group {
    word: sky_light::world::tag::GROUP,
    path: "sky\\world",
    suffix: "wrld.yaml",
    noun: "world",
    add: "Add world",
};

/// The `content/sky` item that gives a map its tag.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// The package's folder.
    pub dir: PathBuf,
    /// The source, under `dir` (`tags/coagulation.clds.yaml`).
    pub source: String,
    /// The maps the item names: other maps that take the same source
    /// change with it.
    pub maps: Maps,
}

impl Item {
    pub fn file(&self) -> PathBuf {
        self.dir.join(&self.source)
    }

    /// The package, in words: its folder's name (`sky`).
    pub fn package(&self) -> String {
        self.dir.file_name().map_or_else(|| self.dir.display().to_string(), |n| n.to_string_lossy().into_owned())
    }

    /// The other maps the item takes, in words; `None` for this map alone.
    pub fn shared(&self, map: &str) -> Option<String> {
        match &self.maps {
            Maps::Names(names) => {
                let others: Vec<String> =
                    names.iter().map(|n| look::bare(n)).filter(|n| n != map).collect();
                (!others.is_empty()).then(|| others.join(", "))
            }
            Maps::Scope(s) => Some(format!("every {} map", s.word())),
        }
    }
}

/// The `content/sky` package Studio reads and writes: the one the paired
/// game read, else the checkout's.
pub fn sky_dir(app: &App) -> Option<PathBuf> {
    app.pairing.engine.sky_dir()
}

/// The last `tag` item of `dir`'s manifest whose source ends in the
/// group's suffix and whose `maps` take `map` (a bare name); `None` when no
/// item does. Refused when the manifest cannot be read.
pub fn item_of(dir: &Path, map: &str, group: Group) -> Result<Option<Item>, String> {
    let path = dir.join(MANIFEST_FILE);
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let manifest = Manifest::from_toml(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let map = look::bare(map);
    Ok(manifest
        .items
        .iter()
        .rfind(|i| {
            i.kind == Kind::Tag
                && i.source.as_deref().is_some_and(|s| s.ends_with(group.suffix))
                && look::takes(&i.maps, &map)
        })
        .map(|i| Item { dir: dir.to_path_buf(), source: i.source.clone().unwrap_or_default(), maps: i.maps.clone() }))
}

/// The open map's tag of `group` when the tag document is the map `map`
/// (a bare name): the first of the group, as the game takes it.
pub fn doc_tag(app: &App, map: &str, group: Group) -> Option<TagId> {
    let open = app.session.map_name().map(look::bare)?;
    if open != map || !app.tags.is_open() {
        return None;
    }
    first_of(&app.tags, group)
}

/// The document's first tag of `group` with data.
pub fn first_of(doc: &TagDoc, group: Group) -> Option<TagId> {
    doc.tags().iter().find(|t| t.group.0 == group.word && t.size > 0).map(|t| t.id)
}

/// The first `len` bytes of the tag's root in the document.
pub fn root(doc: &TagDoc, tag: TagId, len: usize) -> Option<Vec<u8>> {
    let t = doc.tag(tag)?;
    doc.read(tag, t.address, u32::try_from(len).ok()?)
}

/// The tag's root up to `len` bytes, or all of a shorter one (a tag built
/// before its group's last fields).
pub fn root_upto(doc: &TagDoc, tag: TagId, len: usize) -> Option<Vec<u8>> {
    let t = doc.tag(tag)?;
    let n = (t.size as usize).min(len);
    doc.read(tag, t.address, u32::try_from(n).ok()?)
}

/// The merge key of one gesture's writes to the group's tag: a drag's
/// frames merge into one undo step.
fn merge_key(group: Group) -> u64 {
    u64::from(u32::from_be_bytes(group.word)) | 0x5ca1_0000_0000_0000
}

/// Writes `bytes` over the start of the tag's root in the tag document, as
/// any field edit is: an undo step (`begin` starts a new one, else it
/// merges with the last of the same gesture), handed to the session and,
/// on a paired game, sent as an `edit.batch` at the next tick
/// (docs/apps/studio/realtime-edits.md); the game puts the tag in force at
/// its next frame (`game_core::sky_tag_store::written`).
pub fn write_root(app: &mut App, tag: TagId, group: Group, bytes: Vec<u8>, label: &str, begin: bool) -> Result<(), String> {
    write_root_at(app, tag, group, &[(0, bytes)], label, begin)
}

/// [`write_root`] of several spans of the root, each `(offset, bytes)`,
/// as one undo step (the spans skip what is not written, such as a
/// block's count and address).
pub fn write_root_at(app: &mut App, tag: TagId, group: Group, spans: &[(usize, Vec<u8>)], label: &str, begin: bool) -> Result<(), String> {
    let address = root_of(app, tag)?;
    if begin {
        app.tags.seal();
    }
    for (at, bytes) in spans {
        let at = u32::try_from(*at).map_err(|_| "a span past the root".to_owned())?;
        app.tags.write(TagWrite { tag, address: address + at, bytes: bytes.clone(), label: label.to_owned(), merge: Some(merge_key(group)) })?;
    }
    app.push_tag_patches();
    Ok(())
}

/// Takes the gesture that made the map's newest step on the group's tag back
/// and forgets it. `false` when the newest step is another's.
pub fn take_back(app: &mut App, group: Group) -> bool {
    let taken = app.tags.take_back(merge_key(group));
    if taken {
        app.push_tag_patches();
    }
    taken
}

/// [`write_root_at`] with no undo step: the caller has it in one of its own.
pub fn write_root_unlisted(app: &mut App, tag: TagId, spans: &[(usize, Vec<u8>)], label: &str) -> Result<(), String> {
    let address = root_of(app, tag)?;
    let at = |at: usize| u32::try_from(at).map(|at| address + at).map_err(|_| "a span past the root".to_owned());
    let writes = spans.iter().map(|(from, bytes)| Ok((tag, at(*from)?, bytes.clone()))).collect::<Result<_, String>>()?;
    app.tags.write_unlisted(label, writes)?;
    app.push_tag_patches();
    Ok(())
}

/// Where the tag's root is, for an edit of the open level's sky.
fn root_of(app: &App, tag: TagId) -> Result<u32, String> {
    if app.browsing().is_some() {
        // The sky is the open level's: the World and a paired game draw it.
        return Err("the sky is edited on the level the World shows: open the map in the Scenario tool".to_owned());
    }
    Ok(app.tags.tag(tag).ok_or("the tag left the document")?.address)
}

/// The top-level `fields:` mapping's lines in `lines`: the header's index
/// and one past its last indented line.
fn fields_span(lines: &[String]) -> Option<(usize, usize)> {
    let head = lines.iter().position(|l| l.trim_end() == "fields:")?;
    let mut end = head + 1;
    for (i, l) in lines.iter().enumerate().skip(head + 1) {
        if l.trim().is_empty() {
            continue;
        }
        if !l.starts_with([' ', '\t']) {
            break;
        }
        end = i + 1;
    }
    Some((head, end))
}

/// A `fields` line's key, unquoted.
fn key_of(line: &str) -> Option<&str> {
    let t = line.trim_start();
    if t.starts_with('#') || t.starts_with('-') {
        return None;
    }
    let (k, _) = t.split_once(':')?;
    Some(k.trim().trim_matches(['"', '\'']))
}

/// `text` (a tag source) with `fields.<key>` set to `value`, or taken out
/// with `None`: the line rewritten in place (a comment after it kept, a
/// block list under it folded into the value), else added after the last
/// field. A source with no `fields` gets one. Answers the value it had.
pub fn set_field(text: &str, key: &str, value: Option<&str>) -> (String, Option<String>) {
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    if fields_span(&lines).is_none() {
        lines.push("fields:".to_owned());
    }
    let (head, end) = fields_span(&lines).expect("added");
    let at = (head + 1..end).find(|&i| lines[i].starts_with([' ', '\t']) && key_of(&lines[i]) == Some(key));
    let before = match at {
        Some(i) => {
            let indent: String = lines[i].chars().take_while(|c| c.is_whitespace()).collect();
            let rest = lines[i].trim_start()[..].split_once(':').map(|(_, r)| r.to_owned()).unwrap_or_default();
            let (old, comment) = match rest.find(" #") {
                Some(c) => (rest[..c].trim().to_owned(), rest[c..].to_owned()),
                None => (rest.trim().to_owned(), String::new()),
            };
            let mut old = old;
            if old.is_empty() {
                let mut items = Vec::new();
                while i + 1 < lines.len()
                    && lines[i + 1].len() - lines[i + 1].trim_start().len() > indent.len()
                    && lines[i + 1].trim_start().starts_with('-')
                {
                    items.push(lines.remove(i + 1).trim_start().trim_start_matches('-').trim().to_owned());
                }
                old = format!("[{}]", items.join(", "));
            }
            match value {
                Some(v) => lines[i] = format!("{indent}{key}: {v}{comment}"),
                None => {
                    lines.remove(i);
                }
            }
            Some(old)
        }
        None => {
            if let Some(v) = value {
                lines.insert(end, format!("  {key}: {v}"));
            }
            None
        }
    };
    let mut out = lines.join("\n");
    out.push('\n');
    (out, before)
}

/// The plan of a save of `item`'s source from `before` (its text now) to
/// `after`, with a line per field changed.
pub fn plan_edit(map: &str, item: &Item, before: String, after: String, changes: Vec<String>) -> SavePlan {
    let file = item.file();
    SavePlan { map: map.to_owned(), file: file.clone(), changes, new_item: false, files: vec![FileChange { path: file, before: Some(before), after }] }
}

/// The plan that gives `map` its own tag of `group`: a source
/// `tags/<map>.<suffix>` with `text`, and an item naming the map alone
/// added last to `dir`'s manifest. Refused when the manifest would not
/// read.
pub fn plan_add(dir: &Path, map: &str, group: Group, text: String, changes: Vec<String>) -> Result<SavePlan, String> {
    let manifest_path = dir.join(MANIFEST_FILE);
    let on_disk = std::fs::read_to_string(&manifest_path).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let parsed = Manifest::from_toml(&on_disk).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let tags = dir.join("tags");
    let stem = group.suffix.trim_end_matches(".yaml");
    // The map's own source a Remove left (no item names it): taken back
    // as it is, with its tuning.
    let own = format!("tags/{map}.{}", group.suffix);
    let orphan = dir.join(&own).is_file() && !parsed.items.iter().any(|i| i.source.as_deref() == Some(own.as_str()));
    let source = if orphan { own } else { format!("tags/{}", look::free_name(&tags, map, stem)) };
    let mut manifest = on_disk.clone();
    if !manifest.ends_with('\n') {
        manifest.push('\n');
    }
    manifest.push_str(&format!(
        "\n# {map}: its own {}, added in ick (Sky tool, {}).\n[[item]]\nkind = \"tag\"\nsource = \"{source}\"\ntag = '{}'\nmaps = [\"{map}\"]\n",
        group.noun, group.add, group.path
    ));
    Manifest::from_toml(&manifest).map_err(|e| format!("the manifest would not read: {e}"))?;
    let file = dir.join(&source);
    let mut files = Vec::new();
    let mut changes = changes;
    if orphan {
        changes = vec![format!("{map} takes {source} back (its {} as it was removed)", group.noun)];
    } else {
        files.push(FileChange { path: file.clone(), before: None, after: text });
    }
    files.push(FileChange { path: manifest_path, before: Some(on_disk), after: manifest });
    Ok(SavePlan { map: map.to_owned(), file, changes, new_item: true, files })
}

/// The plan that takes `map`'s tag of `group` away from it
/// (docs/apps/studio/light-lens.md, "Clouds and the world as tags"):
/// `item` (the one that gives it the tag) names the map no more. An item
/// that names other maps keeps them; an item of the map alone goes from
/// the manifest with the comment lines over it, and its source stays on
/// disc, so Add takes it back ([`plan_add`]). Refused for an item whose
/// `maps` is a scope (`multiplayer`, `all`): it names no map to take out.
/// The map draws none from its next build (no `clds`: no clouds; no
/// `wrld`: a planet whose noon sun is the sky tag's).
pub fn plan_remove(map: &str, item: &Item, group: Group) -> Result<SavePlan, String> {
    let manifest_path = item.dir.join(MANIFEST_FILE);
    let on_disk = std::fs::read_to_string(&manifest_path).map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let after = without_map(&on_disk, &item.source, map)?;
    let parsed = Manifest::from_toml(&after).map_err(|e| format!("the manifest would not read: {e}"))?;
    let still = parsed
        .items
        .iter()
        .rfind(|i| i.kind == Kind::Tag && i.source.as_deref().is_some_and(|s| s.ends_with(group.suffix)) && look::takes(&i.maps, map))
        .and_then(|i| i.source.clone());
    let mut changes = vec![match item.shared(map) {
        Some(others) => format!("{map} no longer takes {} ({others} keep it)", item.source),
        None => format!("the item of {} goes; the file stays for Add to take back", item.source),
    }];
    if let Some(other) = still {
        changes.push(format!("{map} then takes its {} from {other}", group.noun));
    }
    Ok(SavePlan {
        map: map.to_owned(),
        file: manifest_path.clone(),
        changes,
        new_item: false,
        files: vec![FileChange { path: manifest_path, before: Some(on_disk), after }],
    })
}

/// `manifest` (a `package.toml`'s text) with `map` taken out of the `maps`
/// of the item whose source is `source`, or that item's block gone (with
/// the comment lines just over it) when it names the map alone.
fn without_map(manifest: &str, source: &str, map: &str) -> Result<String, String> {
    let lines: Vec<&str> = manifest.lines().collect();
    let starts: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.trim_start().starts_with("[[")).map(|(i, _)| i).collect();
    let is_source = |l: &str| {
        let t = l.trim();
        t.strip_prefix("source").map(str::trim_start).and_then(|r| r.strip_prefix('=')).is_some_and(|v| v.trim().trim_matches(['"', '\'']) == source)
    };
    let (start, end) = starts
        .iter()
        .enumerate()
        .filter(|(_, s)| lines[**s].trim() == "[[item]]")
        .map(|(n, s)| (*s, starts.get(n + 1).copied().unwrap_or(lines.len())))
        .find(|(s, e)| lines[*s..*e].iter().any(|l| is_source(l)))
        .ok_or_else(|| format!("no item in package.toml has the source {source}"))?;
    let at = (start..end)
        .find(|&i| lines[i].trim_start().starts_with("maps") && lines[i].contains('='))
        .ok_or_else(|| format!("the item of {source} names no maps"))?;
    let value = lines[at].split_once('=').map(|(_, v)| v.trim()).unwrap_or_default();
    let Some(list) = value.strip_prefix('[').and_then(|v| v.split(']').next()) else {
        return Err(format!("the item of {source} takes every {} map: it names none to take {map} out of", value.trim_matches('"')));
    };
    let names: Vec<&str> = list.split(',').map(|n| n.trim().trim_matches(['"', '\''])).filter(|n| !n.is_empty()).collect();
    if !names.iter().any(|n| look::bare(n) == map) {
        return Err(format!("the item of {source} does not name {map}"));
    }
    let kept: Vec<String> = names.iter().filter(|n| look::bare(n) != map).map(|n| format!("\"{n}\"")).collect();
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    if kept.is_empty() {
        // The block goes, with its comment lines and one blank line over it.
        let mut from = start;
        while from > 0 && lines[from - 1].trim_start().starts_with('#') {
            from -= 1;
        }
        if from > 0 && lines[from - 1].trim().is_empty() {
            from -= 1;
        }
        let mut to = end;
        // The blank lines ending the block stay with the next one.
        while to > start + 1 && lines[to - 1].trim().is_empty() && to < lines.len() {
            to -= 1;
        }
        out.extend(lines[..from].iter().map(|l| (*l).to_owned()));
        out.extend(lines[to..].iter().map(|l| (*l).to_owned()));
    } else {
        let indent: String = lines[at].chars().take_while(|c| c.is_whitespace()).collect();
        out.extend(lines.iter().map(|l| (*l).to_owned()));
        out[at] = format!("{indent}maps = [{}]", kept.join(", "));
    }
    let mut text = out.join("\n");
    text.push('\n');
    Ok(text)
}

/// Writes a plan, making the source's folder first.
pub fn write(plan: &SavePlan) -> Result<(), String> {
    for f in &plan.files {
        if let Some(parent) = f.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
    }
    look::write_files(&plan.files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_line_is_set_in_place_added_or_taken_out() {
        let text = "# Delta\nblock:\n  - {path: painted_clouds, op: add}\nfields:\n  coverage: 0.4 # thin\n  # the wind\n  wind: [4.0, -2.4]\n  flags:\n    - full_res\n  \"painted_clouds[0].shader\": 'shad:a'\n";
        let (t, old) = set_field(text, "coverage", Some("0.55"));
        assert_eq!(old.as_deref(), Some("0.4"));
        assert!(t.contains("  coverage: 0.55 # thin\n"), "{t}");
        let (t, old) = set_field(&t, "flags", None);
        assert_eq!(old.as_deref(), Some("[full_res]"), "a block list folds");
        assert!(!t.contains("flags") && !t.contains("- full_res"), "{t}");
        let (t, old) = set_field(&t, "altitude", Some("900.0"));
        assert_eq!(old, None);
        assert!(t.ends_with("  \"painted_clouds[0].shader\": 'shad:a'\n  altitude: 900.0\n"), "after the last field: {t}");
        assert!(t.starts_with("# Delta\nblock:\n  - {path: painted_clouds, op: add}\nfields:\n"), "the head stays: {t}");
        let (t, _) = set_field("# no fields\n", "kind", Some("ring"));
        assert_eq!(t, "# no fields\nfields:\n  kind: ring\n");
        assert_eq!((yaml_num(600.0), yaml_num(0.1), yaml_num(-2.4)), ("600.0".into(), "0.1".into(), "-2.4".into()));
    }

    #[test]
    fn the_item_is_the_last_tag_item_that_takes_the_map() {
        let d = std::env::temp_dir().join(format!("h2e-sky-tags-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("tags")).unwrap();
        std::fs::write(
            d.join(MANIFEST_FILE),
            "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n\n[[item]]\nkind = \"tag\"\nsource = \"tags/mp.clds.yaml\"\ntag = 'sky\\clouds'\nmaps = [\"coagulation\", \"headlong\"]\n\n[[item]]\nkind = \"tag\"\nsource = \"tags/delta.wrld.yaml\"\ntag = 'sky\\world'\nmaps = [\"05a_deltaapproach\"]\n",
        )
        .unwrap();
        let mp = item_of(&d, "maps/Headlong.map", CLDS).unwrap().unwrap();
        assert_eq!(mp.source, "tags/mp.clds.yaml");
        assert_eq!(mp.shared("headlong").as_deref(), Some("coagulation"));
        assert_eq!(item_of(&d, "05a_deltaapproach", CLDS).unwrap(), None, "a wrld item is not a clds one");
        assert_eq!(item_of(&d, "05a_deltaapproach", WRLD).unwrap().unwrap().shared("05a_deltaapproach"), None);

        let plan = plan_add(&d, "ascension", CLDS, "fields:\n  coverage: 0.35\n".into(), vec![]).unwrap();
        assert!(plan.new_item);
        assert_eq!(plan.file, d.join("tags/ascension.clds.yaml"));
        write(&plan).unwrap();
        let added = item_of(&d, "ascension", CLDS).unwrap().unwrap();
        assert_eq!(added.source, "tags/ascension.clds.yaml");
        assert!(std::fs::read_to_string(d.join(MANIFEST_FILE)).unwrap().contains("tag = 'sky\\clouds'\nmaps = [\"ascension\"]\n"));
        assert!(write(&plan).is_err(), "a file changed since the plan: refused");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Remove takes the map out of a shared item's `maps`, takes a map's
    /// own item out whole and leaves its source, which Add takes back;
    /// an item of a scope is refused.
    #[test]
    fn remove_takes_the_map_out_and_add_takes_its_source_back() {
        let d = std::env::temp_dir().join(format!("h2e-sky-remove-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("tags")).unwrap();
        let head = "[package]\nformat = 1\nid = \"sky\"\nname = \"Sky\"\n";
        let shared = "\n# Open skies.\n[[item]]\nkind = \"tag\"\nsource = \"tags/mp.clds.yaml\"\ntag = 'sky\\clouds'\nmaps = [\"coagulation\", \"headlong\"]\n";
        let wide = "\n[[item]]\nkind = \"tag\"\nsource = \"tags/all.wrld.yaml\"\ntag = 'sky\\world'\nmaps = \"multiplayer\"\n";
        std::fs::write(d.join(MANIFEST_FILE), format!("{head}{shared}{wide}")).unwrap();
        std::fs::write(d.join("tags/mp.clds.yaml"), "fields:\n  coverage: 0.4\n").unwrap();

        // A shared item keeps its other maps.
        let item = item_of(&d, "coagulation", CLDS).unwrap().unwrap();
        let plan = plan_remove("coagulation", &item, CLDS).unwrap();
        assert!(plan.changes[0].contains("headlong keep it"), "{:?}", plan.changes);
        write(&plan).unwrap();
        assert_eq!(item_of(&d, "coagulation", CLDS).unwrap(), None, "coagulation draws no clouds");
        assert_eq!(item_of(&d, "headlong", CLDS).unwrap().unwrap().source, "tags/mp.clds.yaml");

        // Its own item, added, then removed whole; the file stays.
        let added = plan_add(&d, "coagulation", CLDS, "fields:\n  coverage: 0.7\n".into(), vec![]).unwrap();
        write(&added).unwrap();
        let own = item_of(&d, "coagulation", CLDS).unwrap().unwrap();
        assert_eq!(own.source, "tags/coagulation.clds.yaml");
        let manifest_before = std::fs::read_to_string(d.join(MANIFEST_FILE)).unwrap();
        write(&plan_remove("coagulation", &own, CLDS).unwrap()).unwrap();
        let manifest = std::fs::read_to_string(d.join(MANIFEST_FILE)).unwrap();
        assert!(!manifest.contains("coagulation"), "the item and its comment go: {manifest}");
        assert!(manifest.contains("[\"headlong\"]") && manifest.contains("maps = \"multiplayer\""), "{manifest}");
        assert!(d.join("tags/coagulation.clds.yaml").is_file(), "the source stays");

        // Add takes the same source back, untouched.
        let back = plan_add(&d, "coagulation", CLDS, "fields:\n  coverage: 0.1\n".into(), vec![]).unwrap();
        assert_eq!(back.files.len(), 1, "the manifest alone");
        write(&back).unwrap();
        assert_eq!(item_of(&d, "coagulation", CLDS).unwrap().unwrap().source, "tags/coagulation.clds.yaml");
        assert_eq!(std::fs::read_to_string(d.join("tags/coagulation.clds.yaml")).unwrap(), "fields:\n  coverage: 0.7\n");
        assert_eq!(std::fs::read_to_string(d.join(MANIFEST_FILE)).unwrap(), manifest_before);

        // A scope names no map to take out.
        let all = item_of(&d, "coagulation", WRLD).unwrap().unwrap();
        assert!(plan_remove("coagulation", &all, WRLD).unwrap_err().contains("every multiplayer map"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
