//! What one local package holds (docs/apps/studio/design/package.md): its
//! patches by tag and its items, each a row, and what rows can do: move to
//! another package or a new one, be taken out, and be turned on or off. A row is a patch (`p-0001`) or an item no patch lowers to, by
//! its source.
//!
//! A move takes the rows' lines out of one package and files them in the
//! other as Save files a draft (`workspace::patches::file_draft`), so a
//! moved field joins the patch the other package already holds for it;
//! a patch whose op is not `set` or `block` and an item move whole, their
//! files copied first. The other package is written before the first loses
//! the rows; both packages' journals record their side of the move
//! (`Moved 3 rows to Reach BR`, `moved_to`; docs/tools/workspace/package-journal.md),
//! and the Log says it. An item moved is its own change in each journal
//! (`Moved rules/slayer.rules to Reach BR`; `package_doc::item_add_as`,
//! `item_remove_as`). A level's document takes the recipes of its paths
//! with it, and replaces the file of one that was taken out of the other
//! package before.
use std::io::ErrorKind;
use std::path::Path;

use ::workspace::TagEdit;
use ::workspace::journal::{self, Change, Note, Row};
use ::workspace::patches::{self, OpKind, Patch};
use ::workspace::picture_names::{Names, all_layer_files};
use content::package::{Item, Kind};
use hostfs as fs;
use serde_json::{Value, json};

use super::package_doc;
use super::patch_store::PatchRow;
use super::path_tool::paths_file_beside;
use crate::App;

/// One row the page can tick.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RowKey {
    /// A patch, by its id.
    Patch(String),
    /// An item, by its source (its kind where it has none).
    Item(String),
}

impl RowKey {
    /// The key as the API says it: `p-0001`, `item:<source>`.
    pub fn word(&self) -> String {
        match self {
            Self::Patch(id) => id.clone(),
            Self::Item(source) => format!("item:{source}"),
        }
    }

    /// [`Self::word`] read back.
    pub fn parse(word: &str) -> Self {
        match word.strip_prefix("item:") {
            Some(source) => Self::Item(source.to_owned()),
            None => Self::Patch(word.to_owned()),
        }
    }
}

/// A tag's patches in one package, a group of rows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TagGroup {
    pub tag: String,
    pub group: Option<map::FourCC>,
    /// The tag in words.
    pub name: String,
    pub patches: Vec<PatchRow>,
}

impl TagGroup {
    /// On while any of its patches is.
    pub fn on(&self) -> bool {
        self.patches.iter().any(|p| p.on)
    }

    pub fn keys(&self) -> Vec<RowKey> {
        self.patches.iter().map(|p| RowKey::Patch(p.id.clone())).collect()
    }
}

/// An item no patch lowers to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemRow {
    pub key: RowKey,
    /// Its kind's word (`rules`, `sound`).
    pub kind: String,
    /// Its file, or its tag, in words.
    pub name: String,
    /// Where it applies, in words.
    pub maps: String,
}

/// What one local package holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PackageRows {
    pub package: String,
    pub groups: Vec<TagGroup>,
    pub items: Vec<ItemRow>,
    pub error: Option<String>,
}

impl PackageRows {
    /// Every row's key, in the page's order.
    pub fn keys(&self) -> Vec<RowKey> {
        self.groups.iter().flat_map(TagGroup::keys).chain(self.items.iter().map(|i| i.key.clone())).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.groups.is_empty() && self.items.is_empty()
    }
}

/// What a move did, for the page, the Log and `change.move`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Moved {
    pub from: String,
    pub to: String,
    /// The rows moved.
    pub rows: usize,
    /// The other package's patches the moved lines were filed in.
    pub patches: Vec<String>,
    /// Rows left where they were, with why.
    pub left: Vec<(RowKey, String)>,
}

impl Moved {
    pub fn json(&self) -> Value {
        json!({
            "from": self.from,
            "to": self.to,
            "rows": self.rows,
            "patches": self.patches,
            "left": self.left.iter().map(|(k, why)| json!({"row": k.word(), "why": why})).collect::<Vec<_>>(),
        })
    }
}

/// An item in a change's name: its source, else its kind.
fn item_label(item: &Item) -> String {
    item.source.clone().unwrap_or_else(|| kind_word(item))
}

/// An item's key: its source, else its kind.
fn item_key(item: &Item) -> RowKey {
    RowKey::Item(item_label(item))
}

pub(crate) fn kind_word(item: &Item) -> String {
    serde_json::to_value(item.kind).ok().and_then(|v| v.as_str().map(str::to_owned)).unwrap_or_default()
}

/// Package `id`'s folder.
fn dir_of(data: &Path, id: &str) -> Result<std::path::PathBuf, String> {
    package_doc::loaded_local(data, id).map(|(_, d)| d).map_err(|e| e.to_string())
}

/// File a moved tag patch the same way a tag draft is filed.
fn file_moved_patch(list: &mut Vec<Patch>, p: &Patch) -> Vec<String> {
    let e = TagEdit { tag: p.tag.clone(), was: None, block: p.block.clone(), set: p.set.clone() };
    let filed = patches::file_draft(list, &[e], &[], &|_| false, &|_| p.maps.clone());
    let ids = filed.blocks.into_iter().map(|(_, id)| id).chain(filed.sets.into_iter().map(|(_, _, id)| id));
    ids.inspect(|id| {
        if let Some(q) = list.iter_mut().find(|q| q.id == *id) {
            q.on = p.on;
        }
    }).collect()
}

/// Take the still-saved rows of this Save out of a copy of the source list.
/// A field can share a patch with fields from earlier or later Saves.
fn take_saved_rows(change: &Change, list: &mut Vec<Patch>) -> Result<Vec<Patch>, String> {
    let mut carried = Vec::new();
    for row in &change.rows {
        match row {
            Row::Field(f) if f.after.is_some() => {
                let p = list.iter_mut().find(|p| p.id == f.patch && p.tag == f.key && p.maps == f.maps)
                    .ok_or_else(|| format!("{} no longer has the scope {} saved", row.what(), change.id))?;
                let index = p.set.iter().position(|l| l.path == f.field)
                    .ok_or_else(|| format!("{} is no longer saved", row.what()))?;
                let mut piece = Patch::set(&p.id, &p.tag, p.maps.clone(), p.set.remove(index));
                piece.on = p.on;
                carried.push(piece);
            }
            Row::Patch(p) if p.after.is_some() => {
                let index = list.iter().position(|q| q.id == p.patch)
                    .ok_or_else(|| format!("{} is no longer saved", row.what()))?;
                if !matches!(list[index].op(), Ok(OpKind::Set | OpKind::Block)) {
                    return Err(format!("{} is not a saved tag field or block", row.what()));
                }
                carried.push(list.remove(index));
            }
            Row::Field(_) | Row::Patch(_) => {}
            Row::File(_) | Row::Header(_) | Row::Item(_) => return Err(format!("{} is not a tag Save", change.id)),
        }
    }
    if carried.is_empty() {
        return Err(format!("{} adds no saved rows to move", change.id));
    }
    list.retain(|p| {
        !p.set.is_empty() || !p.block.is_empty() || p.raw.is_some() || p.new.is_some() || p.take.is_some()
            || !carried.iter().any(|q| q.id == p.id)
    });
    carried.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(carried)
}

/// Whether `item` is a document of a level, at a path that nothing else in
/// a package has (`levels/<map>.level.toml`).
fn is_level_document(item: &Item) -> bool {
    matches!(item.kind, Kind::Level | Kind::Plants | Kind::Fog | Kind::Creatures | Kind::Colours)
}

/// The recipes of a level's paths go where its document `source` goes
/// (`path_tool::paths_file_beside`): they are no part of the item.
fn carry_paths(from: &Path, to: &Path, source: &str) -> Result<(), String> {
    let Some(stem) = source.strip_suffix(".level.toml") else {
        return Ok(());
    };
    let there = paths_file_beside(&to.join(stem));
    match fs::read(paths_file_beside(&from.join(stem))) {
        Ok(bytes) => fs::write(&there, bytes),
        Err(e) if e.kind() == ErrorKind::NotFound => match fs::remove_file(&there) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        },
        Err(e) => Err(e),
    }
    .map_err(|e| format!("{}: {e}", there.display()))
}

/// The files that patch `p` of the package at `dir` is made from, a
/// picture's layers and its smaller copies with it.
fn patch_files(dir: &Path, p: &Patch) -> Vec<String> {
    let mut files: Vec<String> = p.new.iter().map(|n| n.source.clone()).collect();
    if let Some(raw) = &p.raw {
        files.push(raw.source.clone());
        files.extend(raw.inputs.iter().cloned());
        let home = Names::read(dir).ok().and_then(|n| n.held(&p.tag, raw.image.unwrap_or(0), &p.maps));
        files.extend(home.filter(|h| h.ours).into_iter().flat_map(|h| all_layer_files(dir, &h.name)));
    }
    files
}

/// The files of `item` of the package at `dir`, a picture's layers with it.
fn item_files(dir: &Path, item: &Item) -> Vec<String> {
    let mut files: Vec<String> = item.files().map(str::to_owned).collect();
    if item.kind == Kind::Bitmap
        && let Some(tag) = &item.tag
    {
        let home = Names::read(dir).ok().and_then(|n| n.item(tag));
        files.extend(home.filter(|h| h.ours).into_iter().flat_map(|h| all_layer_files(dir, &h.name)));
    }
    files
}

/// Copy the files `rels` from package folder `from` to `to`: all of them, or
/// none when the other package holds one already with other bytes. One that is
/// `left`, a document whose item was taken out and which stays in the folder,
/// is written over.
fn copy_files(from: &Path, to: &Path, rels: &[String], left: bool) -> Result<(), String> {
    for rel in rels {
        if rel.split(['/', '\\']).any(|part| part == "..") {
            return Err(format!("{rel:?} is not a path inside the package"));
        }
        let (src, dst) = (from.join(rel), to.join(rel));
        if let Ok(have) = fs::read(&dst)
            && !left
            && fs::read(&src).is_ok_and(|bytes| bytes != have)
        {
            return Err(format!("the other package has another {rel}"));
        }
    }
    for rel in rels {
        let src = from.join(rel);
        let dst = to.join(rel);
        let bytes = fs::read(&src).map_err(|e| format!("{}: {e}", src.display()))?;
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        fs::write(&dst, bytes).map_err(|e| format!("{}: {e}", dst.display()))?;
    }
    Ok(())
}

/// The rows of the package `view` is of, whose folder is under `data`: see
/// [`App::package_rows`].
pub(super) fn rows_of(view: super::patch_store::PatchView, data: &Path) -> PackageRows {
    let pkg = view.package;
    let mut out = PackageRows { package: pkg.clone(), error: view.error, ..PackageRows::default() };
    for row in view.rows {
        match out.groups.iter_mut().find(|g| g.tag == row.tag) {
            Some(g) => g.patches.push(row),
            None => out.groups.push(TagGroup { tag: row.tag.clone(), group: row.group, name: row.name.clone(), patches: vec![row] }),
        }
    }
    if let Ok(dir) = dir_of(data, &pkg) {
        let (list, manifest) = super::changes::read_dir(&dir);
        for item in manifest.iter().flat_map(|m| m.items.iter()).filter(|i| !patches::is_lowered(&list, i)) {
            let name = item.source.clone().or_else(|| item.tag.clone()).unwrap_or_else(|| kind_word(item));
            out.items.push(ItemRow { key: item_key(item), kind: kind_word(item), name, maps: patches::maps_word(&item.maps) });
        }
    }
    out
}

impl App {
    /// Move only the tag rows a Save wrote, retaining other fields in
    /// the same patches. Use the journal's overlap and current-value
    /// checks before writing either package.
    pub(crate) fn move_tag_save(&mut self, from: &str, to: &str, id: &str) -> Result<(), String> {
        if from == to {
            return Err("from and to are the same package".into());
        }
        let dir = dir_of(&self.data_root(), from)?;
        let journal = journal::read(&dir)?;
        let change = journal.changes.iter().find(|c| c.id == id).ok_or_else(|| format!("no change {id:?}"))?;
        let mut source = self.patches_read(from)?;
        journal::plan_revert(&journal, id, &source, &|_| None)?;
        let carried = take_saved_rows(change, &mut source)?;
        let to = self.save_package(Some(to))?;
        let mut destination = self.patches_read(&to)?;
        for p in &carried {
            file_moved_patch(&mut destination, p);
        }
        let rows = super::frame::plural(carried.len(), "row", "rows");
        let from_name = self.package_name(from);
        let to_name = self.package_name(&to);
        let note = Note { name: Some(format!("Moved {rows} from {from_name}")), moved_from: Some(from.to_owned()), ..Note::default() };
        self.patches_write_as(&to, &destination, note, Vec::new())?;
        let note = Note { name: Some(format!("Moved {rows} to {to_name}")), moved_to: Some(to), ..Note::default() };
        self.patches_write_as(from, &source, note, Vec::new())?;
        self.info(format!("{from_name}: moved {rows} to {to_name}"));
        Ok(())
    }

    /// Package `pkg`'s rows: its patches grouped by tag, in the order
    /// they first appear, then its items no patch lowers to.
    pub fn package_rows(&mut self, pkg: &str) -> PackageRows {
        let view = self.patch_view_of(pkg);
        rows_of(view, &self.data_root())
    }

    /// Move `rows` of package `from` into package `to` (module docs).
    pub fn move_rows(&mut self, from: &str, to: &str, rows: &[RowKey]) -> Result<Moved, String> {
        if from == to {
            return Err("from and to are the same package".into());
        }
        if rows.is_empty() {
            return Err("tick the rows to move first".into());
        }
        let to = self.save_package(Some(to))?;
        let data = self.data_root();
        let (src_dir, dst_dir) = (dir_of(&data, from)?, dir_of(&data, &to)?);
        let mut out = Moved { from: from.to_owned(), to: to.clone(), ..Moved::default() };

        // Patches: filed in the other package, then taken out of this one.
        let mut theirs = self.patches_read(from)?;
        let mut mine = self.patches_read(&to)?;
        let mut gone = Vec::new();
        for key in rows {
            let RowKey::Patch(id) = key else { continue };
            let Some(p) = theirs.iter().find(|p| p.id == *id).cloned() else {
                out.left.push((key.clone(), format!("{from} has no patch {id}")));
                continue;
            };
            match p.op() {
                Ok(OpKind::Set | OpKind::Block) => {
                    out.patches.extend(file_moved_patch(&mut mine, &p));
                }
                _ => {
                    if let Err(why) = copy_files(&src_dir, &dst_dir, &patch_files(&src_dir, &p), false) {
                        out.left.push((key.clone(), why));
                        continue;
                    }
                    let id = patches::next_id(&mine);
                    out.patches.push(id.clone());
                    mine.push(Patch { id, ..p.clone() });
                }
            }
            gone.push(p.id.clone());
        }
        if !gone.is_empty() {
            // Each package's journal records its side of the move, as
            // `App::move_changes` does.
            let rows = super::frame::plural(gone.len(), "row", "rows");
            let (from_name, to_name) = (self.package_name(from), self.package_name(&to));
            let note = Note { name: Some(format!("Moved {rows} from {from_name}")), moved_from: Some(from.to_owned()), ..Note::default() };
            self.patches_write_as(&to, &mine, note, Vec::new())?;
            theirs.retain(|p| !gone.contains(&p.id));
            let note = Note { name: Some(format!("Moved {rows} to {to_name}")), moved_to: Some(to.clone()), ..Note::default() };
            self.patches_write_as(from, &theirs, note, Vec::new())?;
        }
        out.rows += gone.len();

        // Items: their files copied, added to the other package, then
        // taken out of this one, last first so the indexes hold.
        let picked: Vec<&RowKey> = rows.iter().filter(|k| matches!(k, RowKey::Item(_))).collect();
        if !picked.is_empty() {
            let (list, manifest) = super::changes::read_dir(&src_dir);
            let manifest = manifest.ok_or_else(|| format!("{from}'s manifest does not read"))?;
            let held = super::changes::read_dir(&dst_dir).1.map(|m| m.items).unwrap_or_default();
            let mut taken = Vec::new();
            let (from_name, to_name) = (self.package_name(from), self.package_name(&to));
            for key in picked {
                let found = manifest.items.iter().enumerate().find(|(_, i)| !patches::is_lowered(&list, i) && item_key(i) == *key);
                let Some((index, item)) = found else {
                    out.left.push((key.clone(), format!("{from} has no item {}", key.word())));
                    continue;
                };
                let left = is_level_document(item) && !held.iter().any(|i| i.source == item.source);
                let added = copy_files(&src_dir, &dst_dir, &item_files(&src_dir, item), left).and_then(|()| {
                    if item.kind == Kind::Level {
                        carry_paths(&src_dir, &dst_dir, item.source.as_deref().unwrap_or_default())?;
                    }
                    let value = serde_json::to_value(item).map_err(|e| e.to_string())?;
                    let note = Note { name: Some(format!("Moved {} from {from_name}", item_label(item))), moved_from: Some(from.to_owned()), ..Note::default() };
                    package_doc::item_add_as(&data, &to, &value, None, note, manifest.package.built_from_disc)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                });
                match added {
                    Ok(()) => taken.push((index, item_label(item))),
                    Err(why) => out.left.push((key.clone(), why)),
                }
            }
            taken.sort_unstable();
            for (index, label) in taken.iter().rev() {
                let note = Note { name: Some(format!("Moved {label} to {to_name}")), moved_to: Some(to.clone()), ..Note::default() };
                package_doc::item_remove_as(&data, from, *index, note).map_err(|e| e.to_string())?;
            }
            out.rows += taken.len();
        }
        self.packages_changed();
        if out.rows > 0 {
            let rows = super::frame::plural(out.rows, "row", "rows");
            let (a, b) = (self.package_name(from), self.package_name(&to));
            self.info(format!("{a}: moved {rows} to {b}"));
            self.info(format!("{b}: moved {rows} from {a}"));
        }
        Ok(out)
    }

    /// Where in package `pkg`'s manifest item `key` is.
    pub(super) fn item_index(&self, pkg: &str, key: &RowKey) -> Option<usize> {
        let dir = dir_of(&self.data_root(), pkg).ok()?;
        let (list, manifest) = super::changes::read_dir(&dir);
        manifest?.items.iter().position(|i| !patches::is_lowered(&list, i) && item_key(i) == *key)
    }

    /// Take `rows` out of package `pkg`: a patch leaves its list, an item
    /// its manifest (its files stay in the folder). How many went.
    pub fn revert_rows(&mut self, pkg: &str, rows: &[RowKey]) -> Result<usize, String> {
        let ids: Vec<&String> = rows.iter().filter_map(|k| if let RowKey::Patch(id) = k { Some(id) } else { None }).collect();
        let mut n = 0;
        if !ids.is_empty() {
            let gave = self.packages_gave();
            self.patches_edit(pkg, |list| {
                let before = list.len();
                list.retain(|p| !ids.contains(&&p.id));
                n += before - list.len();
                Ok(())
            })?;
            self.follow_packages(gave.map(super::package_follow::Gave::of_tags), "take changes out of a package");
        }
        let data = self.data_root();
        let dir = dir_of(&data, pkg)?;
        let (list, manifest) = super::changes::read_dir(&dir);
        if let Some(m) = manifest {
            let mut drop: Vec<usize> = m
                .items
                .iter()
                .enumerate()
                .filter(|(_, i)| !patches::is_lowered(&list, i) && rows.contains(&item_key(i)))
                .map(|(at, _)| at)
                .collect();
            drop.sort_unstable();
            for at in drop.iter().rev() {
                package_doc::item_remove(&data, pkg, *at).map_err(|e| e.to_string())?;
                n += 1;
            }
        }
        self.packages_changed();
        Ok(n)
    }

    /// Turn the patches among `rows` of package `pkg` on or off. An item
    /// has no switch of its own: the package's does.
    pub fn toggle_rows(&mut self, pkg: &str, rows: &[RowKey], on: bool) -> Result<(), String> {
        let ids: Vec<&String> = rows.iter().filter_map(|k| if let RowKey::Patch(id) = k { Some(id) } else { None }).collect();
        if ids.is_empty() {
            return Ok(());
        }
        self.patches_edit(pkg, |list| {
            for p in list.iter_mut().filter(|p| ids.contains(&&p.id)) {
                p.on = on;
            }
            Ok(())
        })
        .map(|_| ())
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use content::package::Maps;

    use super::*;
    use crate::app::graph::tests::Temp;
    use crate::app::patch_store::SCRATCH;
    use crate::app::patch_store::tests::{TAG, guarded, names, tree};

    fn app(t: &Temp) -> App {
        let mut app = App::new();
        app.set_data_root(t.path("data"));
        tree(&app.tags_root());
        app.start_index();
        app.wait_index();
        package_doc::new(&app.data_root(), "br", "BR").unwrap();
        app
    }

    #[test]
    fn rows_group_a_packages_patches_by_tag_and_list_its_items() {
        let t = Temp::new("changes-rows");
        let mut app = app(&t);
        app.patches_write(SCRATCH, &[guarded("p-0001", Maps::default()), guarded("p-0002", names(&["lockout"]))]).unwrap();
        let rows = app.package_rows(SCRATCH);
        assert_eq!(rows.groups.len(), 1, "{rows:?}");
        assert_eq!(rows.groups[0].tag, TAG);
        assert_eq!(rows.groups[0].keys(), [RowKey::Patch("p-0001".into()), RowKey::Patch("p-0002".into())]);
        assert!(rows.items.is_empty(), "a patch's lowered item is not a row: {:?}", rows.items);
        assert_eq!(RowKey::parse("item:rules/a.rules"), RowKey::Item("rules/a.rules".into()));
        assert_eq!(RowKey::parse(&RowKey::Patch("p-0003".into()).word()), RowKey::Patch("p-0003".into()));
    }

    #[test]
    fn a_move_files_the_rows_in_the_other_package_and_takes_them_out_of_this_one() {
        let t = Temp::new("changes-move");
        let mut app = app(&t);
        app.patches_write(SCRATCH, &[guarded("p-0001", Maps::default()), guarded("p-0002", names(&["lockout"]))]).unwrap();
        let moved = app.move_rows(SCRATCH, "br", &[RowKey::Patch("p-0002".into())]).unwrap();
        assert_eq!((moved.rows, moved.left.len()), (1, 0), "{moved:?}");
        let left = app.patches_read(SCRATCH).unwrap();
        assert_eq!(left.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["p-0001"]);
        let there = app.patches_read("br").unwrap();
        assert_eq!(there.len(), 1);
        assert_eq!(there[0].maps, names(&["lockout"]), "the move keeps the reach");
        assert_eq!(there[0].tag, TAG);
        assert_eq!(moved.json()["to"], "br");
        // Each journal records its side of the move.
        let into = app.change_list("br").unwrap();
        let into = into.last().unwrap();
        assert_eq!((into.name.as_str(), into.moved_from.as_deref()), ("Moved 1 row from Unsorted", Some(SCRATCH)));
        let out = app.change_list(SCRATCH).unwrap();
        let out = out.last().unwrap();
        assert_eq!((out.name.as_str(), out.moved_to.as_deref()), ("Moved 1 row to BR", Some("br")));
        // A row the package does not hold is left, with why.
        let again = app.move_rows(SCRATCH, "br", &[RowKey::Patch("p-0009".into())]).unwrap();
        assert_eq!(again.rows, 0);
        assert!(again.left[0].1.contains("no patch p-0009"), "{again:?}");
        assert!(app.move_rows("br", "br", &[RowKey::Patch("p-0001".into())]).is_err(), "not to itself");
    }

    #[test]
    fn a_moved_patch_keeps_its_packages_disc_mark() {
        let t = Temp::new("changes-move-disc");
        let mut app = app(&t);
        app.patches_write(SCRATCH, &[guarded("p-0001", names(&["lockout"]))]).unwrap();
        let data = app.data_root();
        package_doc::set(&data, SCRATCH, "built_from_disc", &json!(true)).unwrap();
        assert_eq!(app.move_rows(SCRATCH, "br", &[RowKey::Patch("p-0001".into())]).unwrap().rows, 1);
        for value in [json!(false), Value::Null] {
            assert!(package_doc::set(&data, "br", "built_from_disc", &value).is_err());
        }
        assert!(package_doc::manifest_of(&data, "br").unwrap().package.built_from_disc);
        assert!(package_doc::archive::pack(&data, None, "br").unwrap_err().to_string().contains("built from your own disc"));
    }

    #[test]
    fn a_tag_save_move_leaves_the_other_fields_in_its_patch() {
        let earlier = guarded("p-0001", names(&["lockout"]));
        let mut saved = earlier.clone();
        let mut added = earlier.set[0].clone();
        added.path = "rounds_per_second".into();
        saved.set.push(added.clone());
        let rows = journal::diff_patches(&[earlier.clone()], &[saved.clone()]);
        let change = Change {
            id: "c-0002".into(), name: "Rate of fire".into(), at: journal::now(), by: journal::OWNER.into(),
            reverts: None, moved_from: None, moved_to: None, rows,
        };
        let mut source = vec![saved];
        let taken = take_saved_rows(&change, &mut source).unwrap();
        assert!(journal::diff_patches(&[earlier], &source).is_empty());
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].set[0].path, added.path);
        assert_eq!(taken[0].maps, names(&["lockout"]));
    }

    #[test]
    fn revert_and_toggle_act_on_the_ticked_rows_alone() {
        let t = Temp::new("changes-revert");
        let mut app = app(&t);
        app.patches_write("br", &[guarded("p-0001", Maps::default()), guarded("p-0002", names(&["lockout"]))]).unwrap();
        app.toggle_rows("br", &[RowKey::Patch("p-0001".into())], false).unwrap();
        let list = app.patches_read("br").unwrap();
        assert_eq!(list.iter().map(|p| p.on).collect::<Vec<_>>(), [false, true]);
        assert_eq!(app.revert_rows("br", &[RowKey::Patch("p-0002".into())]).unwrap(), 1);
        assert_eq!(app.patches_read("br").unwrap().len(), 1);
    }
}
