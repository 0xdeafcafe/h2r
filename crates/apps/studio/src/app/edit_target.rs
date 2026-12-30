//! Edits go to the edit target at Save (docs/apps/studio/editor-tags.md,
//! "The document"). The edit target is a local package
//! (`<data>/packages/target.txt`, `package_doc::target`); without one,
//! edits go to the local package `scratch` (`App::patch_package`), made on
//! the first Save and named in the global bar all the same.
//!
//! The open map's tags have three layers: the disc, Saved (the disc with
//! the patches the enabled local packages apply on the map, folded in on
//! open, [`App::apply_saved_baseline`]) and the draft, what the tabs show.
//! A change stays in the draft until Save: after each write, undo and redo
//! the draft's lines ([`edit_lines`]) go to the recovery file
//! `<data>/drafts/<map>.yaml` (the same line format as a patch), which the
//! next open of the map sets aside to restore or discard when the run did
//! not end ([`App::restore_draft`], [`App::discard_draft`]). A level closed
//! without its changes takes the file along ([`App::drop_level_draft`]).
//!
//! Save ([`App::save_tags`]) files the draft's lines in the package
//! (`workspace::patch_layers`): each tag's `block` lines as one new patch, each
//! `set` line for every map or for the open one alone, as its edit was made
//! (`app/level_values.rs`), and a field
//! taken back to the disc's value out of the package when no other package
//! gives it. Save then reads the package's build receipt for the open map
//! ([`SaveReceipt`]): a line the build applies is Saved (the tag's draft
//! settles into Saved, `TagDoc::settle_tag`); one it skips, one that is off
//! or misses the map, and one the write failed are named and stay in the
//! draft; a change no line can say needs Export map.
//!
//! Choosing another package writes nothing: the draft stays the draft, and
//! the next Save files it in the package chosen then.
//!
//! A map browsed in the Tags tool (`app/tag_browse.rs`) is a second document
//! on the same path ([`TagsOf::Browsed`]): its three layers, its draft
//! lines, its Changes account and its Save are these, with the map it is
//! of and new patches scoped to that map alone; only the session hand-off
//! and the recovery file are the open map's.
//!
//! The browser's Studio runs this too, over the packages in the page's own
//! files (docs/apps/studio-web/web-editor.md, "Packages"). It has no map
//! browsed beside the open one ([`browsed`]) and reads no mesh file.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use ::workspace::patches::{MapReceipt, Patch, next_id};
use ::workspace::{Op, TagEdit};
use content::package::{MapScope, Maps};
use hostfs::{self as fs, PathExt};
use map::TagId;
use tags::registry::Kind;

use super::edit_lines::{self, LineKind, Lines};
use super::level_values::Reach;
pub use super::slug::slug_of;
pub use super::working_package::{EditChoice, NewPackage, Picker, new_package};
pub(super) use super::tag_run::run_on;
pub use super::tag_run::TagsOf;
use super::package_doc;
use super::tag_api;
use super::tag_changes::{Record, SaveReceipt, State};
use super::tag_doc::{BlockOp, TagAction, TagDoc, TagWrite};
use crate::App;

#[cfg(feature = "native")]
mod browsed;

/// A recovery file's comment that names a line for every map: the tag, a
/// tab, the line's path.
const EVERYWHERE: &str = "# everywhere: ";

/// Where edits go, and what is waiting for it.
#[derive(Default)]
pub struct EditState {
    /// Whether edits go to the target: the Studio sets it
    /// ([`App::edits_to_target`]); a document held in a test without a data
    /// root of its own does not touch the user's packages.
    armed: bool,
    /// The package picker, open from the bar's **New package...**.
    pub picker: Option<Picker>,
    #[cfg(feature = "native")]
    pub(crate) new_tag: Option<super::assets::NewTagDraft>,
    /// The open map's draft notes; a browsed map's are its own
    /// (`tag_browse::Browse::notes`).
    pub(super) open: DraftNotes,
    /// Save left edits a package cannot hold: the window offers Export
    /// map... for them (`App::take_export_offer`).
    export_offer: bool,
    /// A recovery file an earlier run left for the map named, set aside.
    pub(super) recovered: Option<(String, PathBuf)>,
    /// The open map's checkpoints (`app/tag_checkpoint.rs`).
    pub(super) checkpoints: super::tag_checkpoint::Checkpoints,
    /// A write into shared data waiting for the tab's **Edit both**
    /// (`app/tag_shared.rs`).
    pub(super) shared_ask: Option<super::tag_shared::SharedAsk>,
    /// The last tag edit refused for another reason, by the tag it named
    /// (`App::tag_refusal`): the side panel's inspector says it under the
    /// tag's fields, so a refusal never needs another page.
    pub(super) refused: Option<(map::TagId, String)>,
    /// The header's last choice for each map: everywhere, or that level
    /// (`app/level_values.rs`).
    pub(super) reach: BTreeMap<String, Reach>,
    /// What the packages give a map, by layer, for the packages' revision.
    pub(super) level_index: Option<(String, u64, std::sync::Arc<super::level_values::LevelIndex>)>,
    /// Tags of one use's own (`app/own_tags.rs`).
    pub(super) own: super::own_tags::OwnState,
}

/// What Save and the Changes account keep of one tag document's draft:
/// the notices said, the last Save's receipt and what it left.
#[derive(Default)]
pub struct DraftNotes {
    /// The document load the notes are for.
    rev: Option<u64>,
    /// Notices already shown, so each is said once.
    said: BTreeSet<String>,
    /// The last Save's receipt, for the document it saved.
    pub(super) receipt: Option<SaveReceipt>,
    /// What the last Save could not make Saved, by `(tag, line path)`: the
    /// state the Changes account gives the line while the draft still
    /// holds it.
    pub(super) left: BTreeMap<(String, String), State>,
    /// Which maps each edit was for (`app/level_values.rs`).
    pub(super) reaches: super::level_values::ReachNotes,
}

impl EditState {
    pub(super) fn uses_target(&self) -> bool {
        self.armed
    }

    /// Open the package picker, its name field taking the keyboard.
    pub fn open_picker(&mut self) {
        Picker::open(&mut self.picker);
    }
}

/// The recovery file of map `map`'s draft: `<data>/drafts/<map>.yaml`.
pub fn draft_file(data: &Path, map: &str) -> PathBuf {
    data.join("drafts").join(format!("{map}.yaml"))
}

/// The tag `<group>:<path>` names in `doc`.
pub(super) fn tag_by_ref(doc: &TagDoc, r: &str) -> Option<TagId> {
    doc.tags()
        .iter()
        .map(|t| t.id)
        .find(|&id| edit_lines::tag_ref(doc, id).as_deref() == Some(r))
}

/// Apply the lines of `e` to `doc`: its `block` lines in order, then its
/// `set` lines (a field by value, `+0x` bytes, a `#data` payload). Each
/// line is its own step; no guard is checked (the build's receipt did, or
/// the lines are the draft's own). One into data other tags hold was allowed
/// when it was made, and is not asked about again. Answers what did not
/// apply, with why.
pub(super) fn apply_edit(doc: &mut TagDoc, e: &TagEdit) -> Vec<String> {
    let Some(tag) = tag_by_ref(doc, &e.tag) else {
        return vec![format!("{}: the map has no such tag", e.tag)];
    };
    doc.answered(tag, |doc| apply_lines(doc, tag, e))
}

fn apply_lines(doc: &mut TagDoc, tag: TagId, e: &TagEdit) -> Vec<String> {
    let mut failed = Vec::new();
    // A build has a list for each look, where the document may have one for
    // several: each line goes to its own look alone.
    let looks = doc.tag(tag).is_some_and(|t| t.group.0 == *b"hlmt");
    let in_look = |path: &str| looks && path.starts_with("variants[");
    for b in &e.block {
        let r = (|| -> Result<(), String> {
            if in_look(&b.path) {
                doc.own_lists(tag, &b.path)?;
            }
            let (at, _, f) = tag_api::resolve(doc, tag, &b.path)?;
            let Kind::Block(child) = &f.kind else {
                return Err("not a list".into());
            };
            let pair = at + f.offset;
            let index = |i: Option<usize>| i.map(|i| i as u32).ok_or_else(|| "no index".to_owned());
            match b.op {
                Op::Add => match b.like {
                    None => doc.block_op(tag, pair, child, &BlockOp::Add),
                    Some(i) => {
                        // A copy appended: the duplicate lands after its
                        // source, then moves to the end.
                        doc.block_op(tag, pair, child, &BlockOp::Duplicate(i as u32))?;
                        let (n, _) = doc.block(tag, pair, child).ok_or("the list is unreadable")?;
                        if i as u32 + 1 < n - 1 {
                            doc.move_element(tag, pair, child, i as u32 + 1, n - 1, &f.name)?;
                        }
                        Ok(())
                    }
                },
                Op::Remove => doc.block_op(tag, pair, child, &BlockOp::Remove(index(b.index)?)),
                Op::Move => doc.move_element(tag, pair, child, index(b.index)?, index(b.to)?, &f.name),
            }
        })();
        if let Err(why) = r {
            failed.push(format!("{} {} ({:?}): {why}", e.tag, b.path, b.op));
        }
    }
    let mut owned = BTreeSet::new();
    for l in &e.set {
        let r = (|| -> Result<(), String> {
            let list = l.path.rfind('[').map_or("", |end| &l.path[..end]);
            if in_look(&l.path) && owned.insert(list) {
                doc.own_lists(tag, l.path.strip_suffix(super::field_addr::FieldPath::DATA).unwrap_or(&l.path))?;
            }
            let v = serde_json::to_value(&l.value).map_err(|e| e.to_string())?;
            let path = super::field_addr::FieldPath::new(l.path.as_str());
            if !path.is_data() && path.offset().is_some() {
                // `+0x<offset>`: the bytes there, hex.
                let (at, _, f) = tag_api::resolve(doc, tag, &l.path)?;
                let bytes = ::workspace::hex_bytes(&l.value)?;
                if bytes.len() as u32 != f.kind.width() {
                    return Err(format!("{} bytes for a {}-byte field", bytes.len(), f.kind.width()));
                }
                return doc.write(TagWrite {
                    tag,
                    address: at + f.offset,
                    bytes,
                    label: l.path.clone(),
                    merge: None,
                });
            }
            match tag_api::set_kept(doc, tag, &l.path, &v)? {
                TagAction::ResizeData { tag, element, layout, field, bytes, label } => {
                    doc.resize_data_apart(tag, element, &layout, field, &bytes, &label)
                }
                action => run_on(doc, action),
            }
        })();
        if let Err(why) = r {
            failed.push(format!("{} {}: {why}", e.tag, l.path));
        }
    }
    doc.seal();
    failed
}

/// The lists `lines` change, in the order they first do, each with what
/// was done to its entries: `2 added, 1 removed`.
fn list_words(lines: &[::workspace::BlockLine]) -> Vec<(&str, String)> {
    let mut lists: Vec<(&str, [usize; 3])> = Vec::new();
    for l in lines {
        let i = lists.iter().position(|(path, _)| *path == l.path).unwrap_or_else(|| {
            lists.push((&l.path, [0; 3]));
            lists.len() - 1
        });
        let of = match l.op {
            Op::Add => 0,
            Op::Remove => 1,
            Op::Move => 2,
        };
        lists[i].1[of] += 1;
    }
    let said = |n: [usize; 3]| {
        let parts = n.into_iter().zip(["added", "removed", "moved"]).filter(|(n, _)| *n > 0);
        parts.map(|(n, did)| format!("{n} {did}")).collect::<Vec<_>>().join(", ")
    };
    lists.into_iter().map(|(path, n)| (path, said(n))).collect()
}

/// What [`file_copies`] put in a package's list.
#[derive(Default)]
struct FiledCopies {
    /// The tags, and the patch that makes each. A model brought in is
    /// several of one patch.
    tags: Vec<(TagId, String)>,
    /// The mesh files its patches name, by their path in the package.
    files: Vec<(String, std::sync::Arc<[u8]>)>,
}

/// Put the copies of `doc` that no package makes yet in `list`, before
/// everything else in it: each starts from the tag as the disc has it, and
/// its own lines say the rest. A model brought in is made of its file.
fn file_copies(doc: &TagDoc, map: &str, list: &mut Vec<Patch>) -> Result<FiledCopies, String> {
    let mut out = FiledCopies::default();
    let maps = || Maps::Names(vec![map.to_owned()]);
    for (id, copied) in doc.copies() {
        if copied.filed {
            continue;
        }
        let mesh = doc.brought_as(id);
        if mesh.is_some_and(|m| m.root() != Some(id)) {
            continue;
        }
        let name = |id: TagId| edit_lines::tag_ref(doc, id).ok_or("the map gives the tag no path");
        let (tag, like) = (name(id)?, name(copied.like)?);
        let path = tag.split_once(':').map_or(tag.as_str(), |(_, path)| path);
        if let Some(patch) = list.iter_mut().find(|p| p.new.is_some() && p.tag.eq_ignore_ascii_case(&tag)) {
            let Some(mesh) = mesh.filter(|m| m.vehicle() == Some(id)) else {
                return Err(format!("the package makes {tag} already"));
            };
            let new = patch.new.as_mut().filter(|n| n.is_mesh()).ok_or_else(|| format!("the package makes {tag} another way"))?;
            let digest = content_hash::Sha256::of(&mesh.glb);
            let file = format!("models/vehicle-{digest}.glb");
            new.source = file.clone();
            out.files.push((file, mesh.glb.clone()));
            out.tags.extend(mesh.all_tags().filter_map(|(_, _, id)| {
                doc.copied(*id).filter(|c| !c.filed).map(|_| (*id, patch.id.clone()))
            }));
            continue;
        }
        let new = next_id(list);
        let brought = match mesh {
            Some(mesh) => {
                let file = mesh_file(path, list);
                out.files.push((file.clone(), mesh.glb.clone()));
                out.tags.extend(mesh.all_tags().filter_map(|(_, _, id)| {
                    doc.copied(*id).filter(|c| !c.filed).map(|_| (*id, new.clone()))
                }));
                Some(Patch::bring(&new, &tag, &file, maps())?)
            }
            None => None,
        };
        let patch = match brought {
            Some(patch) => patch,
            None => {
                out.tags.push((id, new.clone()));
                Patch::new_from(&new, &like, path, maps())?
            }
        };
        // After the copies it may be a copy of.
        let at = if mesh.is_some_and(|m| m.vehicle().is_some()) {
            list.iter().rposition(|p| p.new.is_some() || p.take.is_some()).map_or(0, |i| i + 1)
        } else {
            list.iter().take_while(|p| p.new.is_some()).count()
        };
        list.insert(at, patch);
    }
    Ok(out)
}

/// What [`App::file_own`] did to a package's patches.
#[derive(Default)]
struct FiledOwn {
    changed: bool,
    /// The copies an undo left with no use, which the document still holds.
    unused: Vec<String>,
    /// What other packages still make.
    elsewhere: Vec<String>,
}

/// Of a structure's changes, those a build can make stay in `lines`: which
/// tag an entry of its lists names (docs/tools/workspace/tag-workspace.md,
/// "A structure's references"). The rest need the map's own file.
fn structure_lines_only(doc: &TagDoc, lines: &mut Lines) {
    const SBSP: &str = "sbsp:";
    let points = |tag: &str, path: &str| {
        let one = path.matches('[').count() == 1 && path.matches('.').count() == 1;
        let kind = tag_by_ref(doc, tag).filter(|_| one).and_then(|id| tag_api::resolve(doc, id, path).ok());
        kind.is_some_and(|(.., f)| matches!(f.kind, Kind::TagRef { .. }))
    };
    for i in lines.items.iter_mut().filter(|i| i.tag_ref.starts_with(SBSP) && i.needs_export.is_none()) {
        if i.kind != LineKind::Set || !points(&i.tag_ref, &i.line) {
            i.needs_export = Some("a package can only change which tags a level's structure names".to_owned());
        }
    }
    for e in lines.edits.iter_mut().filter(|e| e.tag.starts_with(SBSP)) {
        e.block.clear();
        let tag = e.tag.clone();
        e.set.retain(|l| points(&tag, &l.path));
        e.set.iter_mut().for_each(|l| l.from = None);
    }
    lines.edits.retain(|e| !e.set.is_empty() || !e.block.is_empty());
}

/// The models made of files with parts that were changed (`app::modeling`'s
/// `own`), in the files `filed` puts in the package `list` is of.
#[derive(Default)]
struct FiledShapes {
    models: Vec<TagId>,
    /// The files that were in the package already, and are written again.
    again: Vec<String>,
    /// What was not put in, and why.
    failed: Vec<String>,
}

fn file_shapes(doc: &TagDoc, shapes: Vec<super::modeling::OwnShape>, list: &[Patch], filed: &mut FiledCopies) -> FiledShapes {
    let mut out = FiledShapes::default();
    for shape in shapes {
        let name = edit_lines::tag_ref(doc, shape.model).unwrap_or_default();
        let patch = list.iter().find(|p| p.tag.eq_ignore_ascii_case(&name) && p.new.as_ref().is_some_and(|n| n.is_mesh()));
        let there = patch.and_then(|p| Some((p, &p.new.as_ref()?.source)));
        let new = there.and_then(|(_, file)| filed.files.iter_mut().find(|(f, _)| f == file));
        if new.is_none() && !shape.unsaved {
            continue;
        }
        let glb = match shape.glb {
            Ok(glb) => glb,
            Err(why) => {
                out.failed.push(format!("the shape of {name}: {why}"));
                continue;
            }
        };
        match (new, there) {
            (Some((_, bytes)), _) => *bytes = glb,
            (None, Some((patch, file))) => {
                out.again.push(file.clone());
                filed.files.push((file.clone(), glb));
                filed.tags.push((shape.model, patch.id.clone()));
            }
            (None, None) => {
                out.failed.push(format!("the shape of {name}: another package makes it. Have edits go to that one, and save again"));
                continue;
            }
        }
        out.models.push(shape.model);
    }
    out
}

/// Take what the page does not show out of `patches`, and say it once for
/// each package. What is placed is read as the level opens
/// (`App::read_level_patches`), and a line for every map is not for one that
/// lacks the tag.
#[cfg(not(feature = "native"))]
fn not_shown(doc: &TagDoc, patches: &mut Vec<(String, Patch)>) -> Vec<String> {
    let mut said: BTreeMap<String, usize> = BTreeMap::new();
    let mut copies: BTreeSet<String> = BTreeSet::new();
    patches.retain(|(pkg, p)| {
        // A mouth is read from its file as its sound is
        // (`App::sound_mouth_given`).
        let mouth = p.raw.as_ref().is_some_and(|raw| raw.source.ends_with(sound_edit::mouths::EXTENSION));
        if mouth || super::level_patches::places(p) {
            return false;
        }
        if p.tag.starts_with("scnr:") {
            *said.entry(pkg.clone()).or_default() += 1;
            return false;
        }
        if p.new.is_some() {
            copies.insert(p.tag.clone());
        }
        copies.contains(&p.tag) || matches!(p.maps, Maps::Names(_)) || tag_by_ref(doc, &p.tag).is_some()
    });
    let line = |(pkg, n): (String, usize)| {
        format!("{}: {} of the level itself. h2studio shows it", super::patch_store::package_label(&pkg), super::frame::plural(n, "change", "changes"))
    };
    said.into_iter().map(line).collect()
}

/// Move the draft at `path` to `to`. One that is there and was not answered
/// keeps its lines, before this one's: both files are lists of lines.
fn move_draft(path: &Path, to: &Path) -> std::io::Result<()> {
    if !to.fs_is_file() {
        return fs::rename(path, to);
    }
    let mut lines = fs::read_to_string(to)?;
    if !lines.is_empty() && !lines.ends_with('\n') {
        lines.push('\n');
    }
    lines.push_str(&fs::read_to_string(path)?);
    ::content::store::write_atomic(to, lines.as_bytes())?;
    fs::remove_file(path)
}

/// The file of a package a mesh for the model at `path` goes in: one no
/// patch of `list` names.
fn mesh_file(path: &str, list: &[Patch]) -> String {
    let name = path.rsplit('\\').next().unwrap_or(path).to_ascii_lowercase();
    let name: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let taken = |file: &str| list.iter().any(|p| p.new.as_ref().is_some_and(|n| n.source.eq_ignore_ascii_case(file)));
    let more = (2..).map(|n| format!("models/{name}_{n}.glb"));
    std::iter::once(format!("models/{name}.glb")).chain(more).find(|f| !taken(f)).unwrap_or_default()
}

/// Why the build does not apply patch `id` of `list` on `map` (`on_map`,
/// the receipt's entry for it); `None` when it does.
fn verdict(list: &[Patch], on_map: Option<&MapReceipt>, id: &str, map: &str) -> Option<String> {
    let Some(p) = list.iter().find(|p| p.id == id) else {
        return Some("the patch is not in the package".into());
    };
    if !p.on {
        return Some("the patch is off".into());
    }
    let Some(r) = on_map else {
        return Some(format!("it does not reach {map}"));
    };
    if r.applies.iter().any(|a| a == id) {
        return None;
    }
    Some(match r.skips.iter().find(|s| s.patch == id) {
        Some(s) => s.why.clone(),
        None if r.lacks.iter().any(|l| l == id) => format!("{map} lacks the tag"),
        None => format!("it does not reach {map}"),
    })
}

/// "1 tag edit", "3 tag edits".
pub(super) fn tag_edits(n: usize) -> String {
    if n == 1 { "1 tag edit".to_owned() } else { format!("{n} tag edits") }
}

/// The maps a scope reaches, in words: `every map`, `ascension only`.
pub fn maps_words(m: &Maps) -> String {
    match m {
        Maps::Scope(MapScope::All) => "every map".to_owned(),
        Maps::Scope(s) => format!("every {s:?} map").to_lowercase(),
        Maps::Names(n) if n.len() == 1 => format!("{} only", n[0]),
        Maps::Names(n) => n.join(", "),
    }
}

impl App {
    /// Take back the tag steps past `mark` (an undo-length mark) for a
    /// command that was refused after it changed something, and write the
    /// draft again: a refused command leaves the tags, the session's
    /// patches and the recovery file as they were.
    pub(crate) fn roll_back_tags(&mut self, mark: usize) {
        self.roll_back_tags_of(TagsOf::Open, mark);
    }

    /// [`Self::roll_back_tags`] on document `of`.
    pub(crate) fn roll_back_tags_of(&mut self, of: TagsOf, mark: usize) {
        let of = self.resolve_of(of);
        let doc = self.tags_of_mut(of);
        if doc.undo_len() > mark {
            doc.rollback(mark);
            if of == TagsOf::Open {
                self.push_tag_patches();
            }
        }
    }

    /// The notes of document `of`, emptied when they are another load's.
    pub(super) fn fresh_notes(&mut self, of: TagsOf) -> &mut DraftNotes {
        let for_rev = self.tags_of(of).for_rev;
        let notes = self.notes_of(of);
        if notes.rev != for_rev {
            *notes = DraftNotes { rev: for_rev, ..DraftNotes::default() };
        }
        notes
    }

    /// Make edits go to the edit target: the Studio's setting.
    pub fn edits_to_target(&mut self) {
        self.edits.armed = true;
    }

    /// Make edits stay in the open map, and what the packages hold stay out
    /// of the ones opened from here on: an assistant's copy has it already
    /// (`api::tools::copy`), and a second time would double what it adds.
    pub(crate) fn edits_stay_here(&mut self) {
        self.edits.armed = false;
    }

    /// Why an edit cannot be made. An edit with no write target goes to the
    /// local `scratch` package, so there is none.
    pub fn edit_refusal(&self) -> Option<&'static str> {
        None
    }

    /// A change of the tag editor on its way in: handed back to run. With no
    /// write target it is written to `scratch` (`App::patch_package`); no
    /// picker is asked first.
    pub(super) fn gate_tag_action(&mut self, action: TagAction) -> Option<TagAction> {
        Some(action)
    }

    /// Whether Save asked for Export map... (it left edits a package
    /// cannot hold); asking clears it, so the window opens it once.
    pub fn take_export_offer(&mut self) -> bool {
        std::mem::take(&mut self.edits.export_offer)
    }

    pub(super) fn offer_export(&mut self) {
        self.edits.export_offer = true;
    }

    /// Write the open map's draft to its recovery file (module docs): the
    /// unsaved lines, or no file when there are none. Does nothing for a
    /// document whose edits go to no package (a test's).
    pub(super) fn sync_edit_lines(&mut self) {
        if !self.tags.is_open() || !self.edits.armed {
            return;
        }
        let Some(map) = self.map_of(TagsOf::Open) else {
            return;
        };
        let lines = self.doc_lines(None);
        // A patch's line says no maps: the ones for every map are named in
        // comments, the rest are the level's.
        let everywhere: Vec<(String, String)> = if lines.edits.is_empty() {
            Vec::new()
        } else {
            let index = self.level_index(&map);
            let of = self.line_reaches(TagsOf::Open, &index, &lines);
            of.into_iter().filter(|(_, r)| *r == Reach::Everywhere).map(|(k, _)| k).collect()
        };
        let path = draft_file(&self.data_root(), &map);
        let r = if lines.edits.is_empty() && self.edits_checkpoint_names().is_empty() {
            match fs::remove_file(&path) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            }
        } else {
            ::workspace::edits_text(&lines.edits).and_then(|text| {
                // The checkpoints are named in comments: the lines stay a
                // patch's lines.
                let mut head = String::new();
                for name in self.edits_checkpoint_names() {
                    head.push_str(&format!("# checkpoint: {name}\n"));
                }
                for (tag, path) in &everywhere {
                    head.push_str(&format!("{EVERYWHERE}{tag}\t{path}\n"));
                }
                if let Some(dir) = path.parent() {
                    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                }
                content::store::write_atomic(&path, format!("{head}{text}").as_bytes()).map_err(|e| e.to_string())
            })
        };
        if let Err(e) = r {
            self.error(format!("the draft's recovery file {}: {e}", path.display()));
        }
    }

    fn edits_checkpoint_names(&self) -> Vec<String> {
        self.checkpoints().iter().map(|c| format!("{} ({})", c.name, c.tag_ref)).collect()
    }

    /// The draft's lines (of tag `only`, or of every tag), each change a
    /// line cannot say named in the log once, as a notice: the change itself
    /// is done, and the command that made it is answered as done.
    pub(crate) fn doc_lines(&mut self, only: Option<TagId>) -> Lines {
        self.doc_lines_of(TagsOf::Open, only)
    }

    /// [`Self::doc_lines`] of document `of`.
    pub(crate) fn doc_lines_of(&mut self, of: TagsOf, only: Option<TagId>) -> Lines {
        let of = self.resolve_of(of);
        self.fresh_notes(of);
        let doc = self.tags_of(of);
        let now = match only {
            Some(tag) => edit_lines::of_one(doc, tag),
            None => edit_lines::of_doc(doc),
        };
        for why in &now.skipped {
            if self.notes_of(of).said.insert(why.clone()) {
                self.notice(format!("needs {} (no edit line says it): {why}", super::tag_changes::NEEDS));
            }
        }
        now
    }

    /// The patches the enabled local packages give `map`, each with its
    /// package, in load order as the build's receipt applies them. The
    /// placement patches read into the open level are its rows, and not
    /// among them (`App::read_level_patches`).
    pub(super) fn patches_on(&mut self, map: &str) -> Vec<(String, Patch)> {
        let open = self.session.map_name().is_some_and(|m| m.eq_ignore_ascii_case(map));
        let mut out = Vec::new();
        for pkg in self.stack_packages() {
            if self.patches_read(&pkg).map_or(true, |l| l.is_empty()) {
                continue;
            }
            let Ok((list, receipt)) = self.patches_receipt(&pkg) else {
                continue;
            };
            let on_map = receipt.maps.iter().find(|(m, _)| m.eq_ignore_ascii_case(map)).map(|(_, r)| r);
            for p in &list {
                let read = open && self.level_file.has_patch(&pkg, &p.id);
                if !read && verdict(&list, on_map, &p.id, map).is_none() {
                    out.push((pkg.clone(), p.clone()));
                }
            }
        }
        out
    }

    /// The local packages that are on, in load order, with the write
    /// target (or `scratch`) when it is there and not listed.
    pub(crate) fn stack_packages(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .package_set()
            .listed
            .iter()
            .filter(|l| l.on && l.dir.is_some())
            .map(|l| l.id.clone())
            .collect();
        let target = self.patch_package(None);
        if !out.contains(&target) && package_doc::read(&self.data_root(), &target).is_ok() {
            out.push(target);
        }
        out
    }

    /// Save the draft of document `of`'s tags, or of tag `only`, to package
    /// `pkg` (module docs). Every line is for `reach` (a list of other maps:
    /// its new patches are), else for the maps its edit was for.
    /// Answers the receipt, verified from the package's build receipt for
    /// the document's map; an `Err` is a package that does not read
    /// (nothing was written).
    pub(crate) fn save_tags(
        &mut self,
        of: TagsOf,
        pkg: &str,
        only: Option<TagId>,
        reach: Option<Maps>,
    ) -> Result<SaveReceipt, String> {
        let of = self.resolve_of(of);
        let map = self.map_of(of).ok_or("open a map first")?;
        let mut lines = self.doc_lines_of(of, only);
        let mut list = self
            .patches_read(pkg)
            .map_err(|e| format!("{pkg}'s patches do not read, so nothing was saved: {e}"))?;
        let own = match of {
            TagsOf::Open => self.file_own(pkg, &mut list),
            TagsOf::Browsed => FiledOwn::default(),
        };
        let spare = |tag: &str| own.unused.iter().any(|name| name.eq_ignore_ascii_case(tag));
        lines.edits.retain(|e| !spare(&e.tag));
        lines.items.retain(|i| !spare(&i.tag_ref));
        structure_lines_only(self.tags_of(of), &mut lines);
        let mut filed_copies = file_copies(self.tags_of(of), &map, &mut list)?;
        let shapes = match of {
            TagsOf::Open => file_shapes(self.tags_of(of), self.own_shapes(), &list, &mut filed_copies),
            TagsOf::Browsed => FiledShapes::default(),
        };
        let FiledCopies { tags: copies, files: meshes } = filed_copies;
        // The package makes a copy, so no value of the disc's stands under
        // its lines.
        for e in &mut lines.edits {
            if tag_by_ref(self.tags_of(of), &e.tag).is_some_and(|id| self.tags_of(of).copied(id).is_some()) {
                e.set.iter_mut().for_each(|l| l.from = None);
            }
        }
        let class = self.map_class(&map);
        let reaches = |m: &Maps| match m {
            Maps::Scope(MapScope::All) => true,
            Maps::Scope(s) => class.is_none_or(|c| c == *s),
            Maps::Names(n) => n.iter().any(|x| x.eq_ignore_ascii_case(&map)),
        };
        // A field the draft took back to the disc's value comes out of the
        // package; when another package gives it, a line saying the disc's
        // value goes in instead.
        let index = self.level_index(&map);
        let held_elsewhere = |tag: &str, path: &str| index.without(&(tag.to_owned(), path.to_owned()), pkg).is_some();
        // Asked for every map or for this one, a Save is a choice of layer; for
        // a list of others, the new patches take that list.
        let forced = match &reach {
            Some(Maps::Scope(MapScope::All)) => Some(Reach::Everywhere),
            Some(Maps::Names(n)) if n.len() == 1 && n[0].eq_ignore_ascii_case(&map) => Some(Reach::Level),
            _ => None,
        };
        let by_layer = reach.is_none() || forced.is_some();
        let mut edits = lines.edits.clone();
        let mut resets = Vec::new();
        for it in lines.items.iter().filter(|i| i.reset && i.kind == LineKind::Set) {
            if held_elsewhere(&it.tag_ref, &it.line) {
                continue;
            }
            resets.push((it.tag_ref.clone(), it.line.clone()));
            if by_layer {
                continue;
            }
            for e in edits.iter_mut().filter(|e| e.tag == it.tag_ref) {
                e.set.retain(|l| l.path != it.line);
            }
        }
        edits.retain(|e| !e.set.is_empty() || !e.block.is_empty());
        let scope: BTreeMap<String, Maps> = edits
            .iter()
            .map(|e| {
                let maps = reach.clone().unwrap_or_else(|| match of {
                    // A browsed map's edit is that map's: the bench's
                    // scope is the open map's.
                    TagsOf::Browsed => Maps::Names(vec![map.clone()]),
                    TagsOf::Open => self.default_maps(&e.tag),
                });
                (e.tag.clone(), maps)
            })
            .collect();
        let maps_for = |tag: &str| scope.get(tag).cloned().unwrap_or_else(|| Maps::Names(vec![map.clone()]));
        let mut out = SaveReceipt {
            package: pkg.to_owned(),
            reach: scope
                .values()
                .next()
                .map_or_else(|| maps_words(&maps_for("")), maps_words),
            ..SaveReceipt::default()
        };
        out.failed.extend(shapes.failed.iter().cloned());
        let mut left: BTreeMap<(String, String), State> = BTreeMap::new();
        for i in &lines.items {
            if let Some(why) = &i.needs_export {
                out.needs_export.push(format!("{} {}: {why}", i.tag_ref, i.addr.path));
                left.insert((i.tag_ref.clone(), i.addr.path.as_str().to_owned()), State::NeedsExport(why.clone()));
            }
        }
        // Each value to the maps its edit was for (`app/level_values.rs`).
        let filed = if !by_layer {
            ::workspace::patches::file_draft(&mut list, &edits, &resets, &reaches, &maps_for)
        } else {
            let (filed, words) =
                self.file_layers(of, &map, pkg, &mut list, &lines, &index, &resets, &reaches, forced);
            out.reach = words;
            filed
        };
        let mut settled: BTreeSet<String> = edits.iter().map(|e| e.tag.clone()).collect();
        settled.extend(resets.iter().map(|(t, _)| t.clone()));
        settled.extend(own.unused.iter().cloned());
        if own.changed || !(copies.is_empty() && filed.sets.is_empty() && filed.blocks.is_empty() && filed.reset.is_empty()) {
            let wrote = self.put_meshes(pkg, &meshes);
            match wrote.and_then(|()| self.patches_write_recorded(pkg, &list, Default::default(), Vec::new())) {
                Ok((receipt, change)) => {
                    out.change = change;
                    self.shapes_filed(pkg, &shapes, &mut out);
                    let on_map = receipt.maps.iter().find(|(m, _)| m.eq_ignore_ascii_case(&map)).map(|(_, r)| r);
                    let mut said = BTreeSet::new();
                    for (tag, id) in &copies {
                        let (why, first) = (verdict(&list, on_map, id, &map), said.insert(id));
                        if why.is_none() {
                            self.tags_of_mut(of).copy_filed(*tag);
                            out.applied += usize::from(first);
                        }
                        out.skipped.extend(why.filter(|_| first).map(|why| format!("{id}: {why}")));
                    }
                    for (tag, id) in &filed.blocks {
                        let n = edits.iter().filter(|e| e.tag == *tag).map(|e| e.block.len()).sum::<usize>();
                        match verdict(&list, on_map, id, &map) {
                            None => out.applied += n,
                            Some(why) => {
                                out.skipped.push(format!("{id} (the lists of {tag}): {why}"));
                                settled.remove(tag);
                                for e in edits.iter().filter(|e| e.tag == *tag) {
                                    for b in &e.block {
                                        left.insert((tag.clone(), b.path.clone()), State::Skipped(why.clone()));
                                    }
                                }
                            }
                        }
                    }
                    for (tag, path, id) in &filed.sets {
                        match verdict(&list, on_map, id, &map) {
                            None => out.applied += 1,
                            Some(why) => {
                                out.skipped.push(format!("{id} ({path} of {tag}): {why}"));
                                settled.remove(tag);
                                left.insert((tag.clone(), path.clone()), State::Skipped(why));
                            }
                        }
                    }
                    out.applied += filed.reset.len();
                }
                Err(e) => {
                    out.failed.push(format!("writing {pkg}: {e}"));
                    for (tag, path, _) in &filed.sets {
                        left.insert((tag.clone(), path.clone()), State::Failed(e.clone()));
                    }
                    settled.clear();
                }
            }
        }
        // A tag is Saved only when the build applies all of it.
        for i in &lines.items {
            if i.needs_export.is_some() {
                settled.remove(&i.tag_ref);
            }
        }
        for tag in &settled {
            let doc = self.tags_of_mut(of);
            if let Some(id) = tag_by_ref(doc, tag) {
                doc.settle_tag(id);
                self.notes_of(of).reaches.settle(id);
            }
        }
        // Saved changes of these tags that another package holds.
        let mut also: BTreeMap<String, usize> = BTreeMap::new();
        if !settled.is_empty() {
            for other in self.stack_packages() {
                if other == pkg {
                    continue;
                }
                let n = self
                    .patches_read(&other)
                    .unwrap_or_default()
                    .iter()
                    .filter(|p| p.on && settled.contains(&p.tag))
                    .map(|p| p.set.len() + p.block.len())
                    .sum::<usize>();
                if n > 0 {
                    also.insert(other, n);
                }
            }
        }
        out.elsewhere = also.into_iter().map(|(p, n)| format!("also changed by {p} ({n})")).chain(own.elsewhere).collect();
        let notes = self.notes_of(of);
        notes.left.retain(|(t, _), _| !settled.contains(t));
        notes.left.extend(left);
        notes.receipt = Some(out.clone());
        if of == TagsOf::Open {
            self.sync_edit_lines();
            #[cfg(feature = "native")]
            self.unpackaged_saved();
        }
        Ok(out)
    }

    /// Fold what the enabled local packages give the open map into its
    /// Saved layer (module docs): their patches, in load order, as the
    /// build's receipt applies them. Done on open; never undo steps. A
    /// change of the session's map from it is not an unsaved one.
    pub(crate) fn apply_saved_baseline(&mut self) {
        if !self.edits.armed || !self.tags.is_open() {
            return;
        }
        let Some(map) = self.map_of(TagsOf::Open) else {
            return;
        };
        // First, before this document writes its own (empty) draft.
        self.set_aside_draft(&map);
        let was_dirty = self.session.is_dirty();
        let mut doc = std::mem::take(&mut self.tags);
        let failed = self.fold_saved(&mut doc, &map);
        self.tags = doc;
        #[cfg(feature = "native")]
        let failed = {
            let mut failed = failed;
            failed.extend(self.lay_saved_pictures(&map));
            failed
        };
        self.push_tag_patches();
        if !was_dirty {
            self.session.mark_saved();
        }
        for why in failed {
            self.notice(format!("not in Saved: {why}"));
        }
    }

    /// Apply every patch the enabled local packages give `map`, in load
    /// order as the build's receipt applies them, to `doc`, and fold the
    /// result into its Saved layer: the open map's on open, a browsed map's
    /// as it is browsed (`App::open_browse`). The placement patches read
    /// into the open level are not among them. Answers what did not apply.
    /// A document whose edits go to no package (a test's) is left alone.
    pub(super) fn fold_saved(&mut self, doc: &mut TagDoc, map: &str) -> Vec<String> {
        if !self.edits.armed {
            return Vec::new();
        }
        let mut patches = self.patches_on(map);
        let mut failed = self.fold_first(doc, map, &mut patches);
        for (pkg, p) in patches {
            if let Some(like) = p.new.as_ref().and_then(|n| n.like.as_deref()) {
                if let Err(why) = self.open_copy(doc, map, &p.tag, like) {
                    failed.push(format!("{pkg} {}: {why}", p.id));
                }
                continue;
            }
            // One taken from another map is named by the level that places it.
            if p.set.is_empty() && p.block.is_empty() {
                continue;
            }
            let e = TagEdit { tag: p.tag, was: None, block: p.block, set: p.set };
            failed.extend(apply_edit(doc, &e).into_iter().map(|w| format!("{pkg} {}: {w}", p.id)));
        }
        doc.fold_base();
        failed
    }

    /// What of `patches` is not made line by line: the models that packages
    /// make of mesh files. The page takes out what it does not show too.
    fn fold_first(&mut self, doc: &mut TagDoc, map: &str, patches: &mut Vec<(String, Patch)>) -> Vec<String> {
        let meshes: Vec<_> = patches
            .iter()
            .filter_map(|(pkg, p)| Some((pkg.clone(), p.tag.clone(), p.new.as_ref().filter(|n| n.is_mesh())?.source.clone())))
            .collect();
        #[cfg_attr(feature = "native", allow(unused_mut))]
        let mut failed = self.open_brought(doc, map, &meshes);
        #[cfg(not(feature = "native"))]
        failed.extend(not_shown(doc, patches));
        failed
    }

    /// The files of `shapes` are in package `pkg`, and its patches with them.
    fn shapes_filed(&mut self, pkg: &str, shapes: &FiledShapes, out: &mut SaveReceipt) {
        for model in &shapes.models {
            self.own_shape_saved(*model);
        }
        if shapes.again.is_empty() {
            return;
        }
        // The patches are what they were, so nothing else says these files
        // are not.
        let locked = package_doc::local_dir(&self.data_root(), pkg).and_then(|dir| package_doc::relock(&dir));
        out.failed.extend(locked.err().map(|e| format!("{pkg}: {e}")));
        for file in &shapes.again {
            self.note_reload(pkg, file);
        }
    }

    /// Put the mesh files `files` in package `pkg`, for the patches that name
    /// them.
    fn put_meshes(&self, pkg: &str, files: &[(String, std::sync::Arc<[u8]>)]) -> Result<(), String> {
        if files.is_empty() {
            return Ok(());
        }
        let data = self.data_root();
        if pkg == super::patch_store::SCRATCH {
            package_doc::ensure_unsorted(&data).map_err(|e| e.to_string())?;
        }
        let dir = package_doc::local_dir(&data, pkg).map_err(|e| e.to_string())?;
        for (rel, bytes) in files {
            let path = dir.join(rel);
            let said = |e: std::io::Error| format!("{}: {e}", path.display());
            path.parent().map_or(Ok(()), fs::create_dir_all).map_err(said)?;
            ::content::store::write_atomic(&path, bytes).map_err(said)?;
        }
        Ok(())
    }

    /// Take the copies that were given back (`app/own_tags.rs`), and those
    /// an undo after a Save left with no use, out of `list`, the patches of
    /// `pkg`; and put back any that an undo brought back.
    fn file_own(&mut self, pkg: &str, list: &mut Vec<Patch>) -> FiledOwn {
        let same = |p: &Patch, name: &str| p.tag.eq_ignore_ascii_case(name);
        let filed: Vec<String> = {
            let copies = self.tags.copies().into_iter().filter(|(_, c)| c.filed);
            copies.filter_map(|(id, _)| edit_lines::tag_ref(&self.tags, id)).collect()
        };
        let unused = self.unused_own();
        let gone = self.tags.taken_out().into_iter().filter(|name| !filed.iter().any(|f| f.eq_ignore_ascii_case(name)));
        let gone: Vec<String> = gone.chain(unused.iter().cloned()).collect();
        let mut changed = false;
        for name in &gone {
            let (out, stay): (Vec<Patch>, Vec<Patch>) = std::mem::take(list).into_iter().partition(|p| same(p, name));
            *list = stay;
            if !out.is_empty() {
                changed = true;
                self.edits.own.out.retain(|(of, p)| of != pkg || !same(p, name));
                self.edits.own.out.extend(out.into_iter().map(|p| (pkg.to_owned(), p)));
            }
        }
        for name in filed.iter().filter(|name| !unused.contains(name)) {
            if list.iter().any(|p| p.new.is_some() && same(p, name)) {
                continue;
            }
            let back = self.edits.own.out.iter().filter(|(of, p)| of == pkg && same(p, name)).map(|(_, p)| p.clone());
            for mut p in back.collect::<Vec<_>>() {
                if list.iter().any(|q| q.id == p.id) {
                    p.id = next_id(list);
                    let group = p.tag.split(':').next().unwrap_or_default();
                    let source = ::workspace::patches::derived_tag_source(&p.id, group);
                    p.new.iter_mut().for_each(|new| new.source.clone_from(&source));
                }
                let at = if p.new.is_some() { list.iter().take_while(|q| q.new.is_some()).count() } else { list.len() };
                list.insert(at, p);
                changed = true;
            }
        }
        let mut still = Vec::new();
        for other in self.stack_packages().into_iter().filter(|o| o != pkg && !gone.is_empty()) {
            let makes = self.patches_read(&other).unwrap_or_default();
            still.extend(gone.iter().filter(|name| makes.iter().any(|p| p.new.is_some() && same(p, name))).map(|name| {
                format!("{other} still makes {name}, which nothing uses: take it out there")
            }));
        }
        FiledOwn { changed, unused, elsewhere: still }
    }

    /// Put the copy `tag` of `like` that a package makes for `map` in `doc`.
    fn open_copy(&mut self, doc: &mut TagDoc, map: &str, tag: &str, like: &str) -> Result<(), String> {
        let from = tag_by_ref(doc, like).ok_or_else(|| format!("{like}: the map has no such tag"))?;
        let path = tag.split_once(':').map_or(tag, |(_, path)| path);
        let group = doc.tag(from).ok_or("no such tag")?.group;
        let id = self.copy_id(doc, map, group, path);
        // A map a package was built into has it already.
        if doc.tag(id).is_some_and(|t| t.name.eq_ignore_ascii_case(path)) {
            return Ok(());
        }
        doc.copy_tag(from, id, path, true)
    }

    /// Put the copy that patch `id` of `pkg` makes, written since the level
    /// was opened, among its tags: it is found and edited from here on, with
    /// no reopening. One that is not for this level is left out.
    #[cfg(feature = "native")]
    pub(super) fn open_new_copy(&mut self, pkg: &str, id: &str) -> Result<(), String> {
        self.sync_tags();
        if !self.edits.armed || !self.tags.is_open() {
            return Ok(());
        }
        let Some(map) = self.map_of(TagsOf::Open) else { return Ok(()) };
        let made = self.patches_on(&map).into_iter().find(|(of, p)| of == pkg && p.id == id);
        let Some((_, patch)) = made else { return Ok(()) };
        let Some(like) = patch.new.and_then(|new| new.like) else { return Ok(()) };
        let path = patch.tag.split_once(':').map_or(patch.tag.as_str(), |(_, path)| path);
        let from = tag_by_ref(&self.tags, &like).ok_or_else(|| format!("{like}: the map has no such tag"))?;
        let group = self.tags.tag(from).ok_or("no such tag")?.group;
        // The level read the package as it opened, and has it already.
        if tag_by_ref(&self.tags, &patch.tag).is_some() {
            return Ok(());
        }
        let was_dirty = self.session.is_dirty();
        let to = self.session.expect_tag(group, path).unwrap_or_else(|_| self.tags.copy_id());
        self.tags.copy_packaged(from, to, path)?;
        self.push_tag_patches();
        if !was_dirty {
            self.session.mark_saved();
        }
        Ok(())
    }

    /// The id a copy at `path` has in `doc`, the tags of `map`: the one the
    /// open level places it by, so both name the same tag.
    pub(super) fn copy_id(&mut self, doc: &TagDoc, map: &str, group: map::FourCC, path: &str) -> TagId {
        let open = self.session.map_name().is_some_and(|m| m.eq_ignore_ascii_case(map));
        let placed = open.then(|| self.session.expect_tag(group, path).ok()).flatten();
        placed.unwrap_or_else(|| doc.copy_id())
    }

    /// A recovery file a run left for `map` (it did not end): set aside
    /// under `<data>/drafts/recovered/`, for [`Self::restore_draft`] or
    /// [`Self::discard_draft`]. One of another map that nobody answered goes
    /// back to where that map's next open asks about it.
    fn set_aside_draft(&mut self, map: &str) {
        if let Some((of, left)) = self.edits.recovered.take_if(|(of, _)| !of.eq_ignore_ascii_case(map)) {
            self.put_back_draft(&of, &left);
        }
        let path = draft_file(&self.data_root(), map);
        let dir = self.data_root().join("drafts/recovered");
        // The page is left whenever the visitor likes, so one that was not
        // answered before is asked about again: there is one name for it,
        // and a newer one goes on it.
        #[cfg(not(feature = "native"))]
        let to = dir.join(format!("{map}.yaml"));
        #[cfg(not(feature = "native"))]
        if !path.fs_is_file() && to.fs_is_file() {
            self.edits.recovered = Some((map.to_owned(), to));
            return;
        }
        if !path.fs_is_file() {
            return;
        }
        #[cfg(feature = "native")]
        let to = dir.join(format!("{map}-{}.yaml", super::dates::now()));
        let r = fs::create_dir_all(&dir).and_then(|_| move_draft(&path, &to));
        match r {
            Ok(()) => {
                // The status bar has a cell of its own for it.
                self.log_only(format!("{map} has changes that were not saved the last time it was open: Restore or Discard them"));
                self.edits.recovered = Some((map.to_owned(), to));
            }
            Err(e) => self.error(format!("setting aside {}: {e}", path.display())),
        }
    }

    /// The set-aside draft `left` of `map` as that map's recovery file again.
    #[cfg(feature = "native")]
    fn put_back_draft(&mut self, map: &str, left: &Path) {
        if let Err(why) = move_draft(left, &draft_file(&self.data_root(), map)) {
            self.error(format!("{map} will not offer its unsaved changes again: {} could not be put back: {why}", left.display()));
        }
    }

    /// In the browser the set-aside file is found by the map's name.
    #[cfg(not(feature = "native"))]
    fn put_back_draft(&mut self, _map: &str, _left: &Path) {}

    /// Removes the open level's recovery file, as the level closes: what was
    /// not saved was saved or let go, so there is nothing to ask about at its
    /// next open. A crash, a kill and an end with no answer never come here.
    #[cfg(feature = "native")]
    pub(super) fn drop_level_draft(&mut self) {
        // Until its tags are read the file is of a run before this one, which
        // is still to be asked about.
        if !self.edits.armed || !self.tags.is_open() || self.tags.for_rev != Some(self.session.world_rev()) {
            return;
        }
        let Some(map) = self.map_of(TagsOf::Open) else {
            return;
        };
        let path = draft_file(&self.data_root(), &map);
        if let Err(why) = fs::remove_file(&path)
            && why.kind() != std::io::ErrorKind::NotFound
        {
            self.error(format!("{map} will offer the changes you let go when it is opened again: {} could not be removed: {why}", path.display()));
        }
    }

    /// The draft a run left for the open map, set aside on open.
    pub fn recovered_draft(&self) -> Option<&Path> {
        self.edits.recovered.as_ref().map(|(_, path)| path.as_path())
    }

    /// Apply the set-aside draft to the open map's draft, one step a line;
    /// answers the lines applied. What does not apply is named, and the
    /// file goes either way.
    pub fn restore_draft(&mut self) -> Result<usize, String> {
        let (_, path) = self.edits.recovered.take().ok_or("there is no draft to restore")?;
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let edits = ::workspace::parse_edits(&text).map_err(|e| format!("{}: {}", path.display(), e.why))?;
        let mut n = 0;
        let mut failed = Vec::new();
        for (e, _) in &edits {
            let lost = apply_edit(&mut self.tags, e);
            n += e.block.len() + e.set.len() - lost.len().min(e.block.len() + e.set.len());
            failed.extend(lost);
        }
        let _ = fs::remove_file(&path);
        for (tag, line) in text.lines().filter_map(|l| l.strip_prefix(EVERYWHERE)?.split_once('\t')) {
            let of = TagsOf::Open;
            if let Some(id) = tag_by_ref(&self.tags, tag)
                && let Ok(a) = tag_api::addr(&self.tags, id, line)
            {
                self.fresh_notes(of).reaches.everywhere(id, a.at, a.len);
            }
        }
        self.push_tag_patches();
        if !failed.is_empty() {
            self.error(format!("restored {n} lines; not restored: {}", failed.join("; ")));
        }
        Ok(n)
    }

    /// Drop the set-aside draft.
    pub fn discard_draft(&mut self) {
        if let Some((_, path)) = self.edits.recovered.take() {
            let _ = fs::remove_file(path);
        }
    }

    /// The Changes account (`app/tag_changes.rs`) of tag `only`, or of
    /// every tag of the document the Tags tool shows: each unsaved change
    /// of the draft, then, with `saved`, each line the local packages give
    /// its map.
    pub fn tag_records(&mut self, only: Option<TagId>, saved: bool) -> Vec<Record> {
        let of = self.shown_of();
        let lines = self.doc_lines_of(of, only);
        let target = self.patch_package(None);
        let left = self.notes_of(of).left.clone();
        let index = self.map_of(of).map(|m| self.level_index(&m)).unwrap_or_default();
        let reaches = self.line_reaches(of, &index, &lines);
        let doc = self.tags_of(of);
        let mut out: Vec<Record> = lines
            .items
            .iter()
            .map(|i| {
                let key = (i.tag_ref.clone(), if i.kind == LineKind::Set { i.line.clone() } else { i.addr.path.as_str().to_owned() });
                let state = match &i.needs_export {
                    Some(why) => State::NeedsExport(why.clone()),
                    None => left.get(&key).cloned().unwrap_or(State::Unsaved),
                };
                Record {
                    addr: i.addr.clone(),
                    reach: reaches.get(&key).copied(),
                    disc: i.disc.clone(),
                    saved: i.saved.clone(),
                    draft: i.draft.clone(),
                    state,
                    package: Some(target.clone()),
                    patch: None,
                    owners: doc.owners(i.addr.tag, i.addr.at, i.addr.len).tags,
                }
            })
            .collect();
        if !saved {
            return out;
        }
        let Some(map) = self.map_of(of) else {
            return out;
        };
        for pkg in self.stack_packages() {
            let Ok((list, receipt)) = self.patches_receipt(&pkg) else {
                continue;
            };
            let on_map = receipt.maps.iter().find(|(m, _)| m.eq_ignore_ascii_case(&map)).map(|(_, r)| r.clone());
            let doc = self.tags_of(of);
            for p in &list {
                let Some(tag) = tag_by_ref(doc, &p.tag) else {
                    continue;
                };
                if only.is_some_and(|o| o != tag) {
                    continue;
                }
                let state = match verdict(&list, on_map.as_ref(), &p.id, &map) {
                    None => State::Saved,
                    Some(_) if !p.on => State::Off,
                    Some(why) => State::Skipped(why),
                };
                let reach = Some(match p.maps {
                    Maps::Names(_) => Reach::Level,
                    Maps::Scope(_) => Reach::Everywhere,
                });
                for (list, did) in list_words(&p.block) {
                    let Ok(addr) = tag_api::addr(doc, tag, list) else {
                        continue;
                    };
                    out.push(Record {
                        reach,
                        owners: doc.owners(tag, addr.at, addr.len).tags,
                        addr,
                        disc: serde_json::Value::Null,
                        saved: serde_json::json!({ "list": did }),
                        draft: serde_json::json!({ "list": did }),
                        state: state.clone(),
                        package: Some(pkg.clone()),
                        patch: Some(p.id.clone()),
                    });
                }
                for l in &p.set {
                    let Ok(addr) = tag_api::addr(doc, tag, &l.path) else {
                        continue;
                    };
                    // A field the draft changes again is its unsaved record.
                    // A saved value for the level and one for everywhere are
                    // two: both stand.
                    let both = |r: &Record| r.reach != reach && state == State::Saved;
                    if out.iter().any(|r| r.addr.tag == tag && r.addr.path == addr.path && !both(r)) {
                        continue;
                    }
                    let read = |b: Option<Vec<u8>>| b.map_or(serde_json::Value::Null, |b| serde_json::json!(::workspace::hex_text(&b)));
                    let disc = read(doc.read_disc(tag, addr.at, addr.len));
                    let now = read(doc.read(tag, addr.at, addr.len));
                    out.push(Record {
                        reach,
                        owners: doc.owners(tag, addr.at, addr.len).tags,
                        addr,
                        disc,
                        saved: serde_json::to_value(&l.value).unwrap_or_default(),
                        draft: now,
                        state: state.clone(),
                        package: Some(pkg.clone()),
                        patch: Some(p.id.clone()),
                    });
                }
            }
        }
        out
    }

    /// Copy the Saved lines of tag `tag` (`<group>:<path>`) from package
    /// `from` to package `to`, then verify them in `to`'s receipt for the
    /// open map. Answers the receipt; `from` keeps its lines.
    pub fn copy_changes(&mut self, tag: &str, from: &str, to: &str) -> Result<SaveReceipt, String> {
        self.copy_changes_as(tag, from, to, |_| ::workspace::journal::Note::default())
    }

    /// [`Self::copy_changes`] with the note `to`'s journal records, made
    /// from the number of rows the copy writes (`App::move_changes`).
    pub(crate) fn copy_changes_as(
        &mut self,
        tag: &str,
        from: &str,
        to: &str,
        note: impl FnOnce(usize) -> ::workspace::journal::Note,
    ) -> Result<SaveReceipt, String> {
        if from == to {
            return Err("from and to are the same package".into());
        }
        let map = self.map_of(TagsOf::Open).ok_or("open a map first")?;
        let theirs: Vec<Patch> = self.patches_read(from)?.into_iter().filter(|p| p.tag == tag && p.on).collect();
        if theirs.is_empty() {
            return Err(format!("{from} has no change of {tag}"));
        }
        let mut list = self.patches_read(to)?;
        let mut out = SaveReceipt { package: to.to_owned(), ..SaveReceipt::default() };
        let mut ids = Vec::new();
        for p in theirs {
            let e = TagEdit { tag: p.tag.clone(), was: None, block: p.block.clone(), set: p.set.clone() };
            let maps = p.maps.clone();
            out.reach = maps_words(&maps);
            let filed = ::workspace::patches::file_draft(&mut list, &[e], &[], &|_| false, &|_| maps.clone());
            ids.extend(filed.blocks.into_iter().map(|(_, id)| id));
            ids.extend(filed.sets.into_iter().map(|(_, _, id)| id));
        }
        ids.sort();
        ids.dedup();
        let n = super::package_journal::rows_between(&self.patches_read(to)?, &list);
        let receipt = self.patches_write_as(to, &list, note(n), Vec::new())?;
        let on_map = receipt.maps.iter().find(|(m, _)| m.eq_ignore_ascii_case(&map)).map(|(_, r)| r);
        for id in &ids {
            let n = list.iter().find(|p| p.id == *id).map_or(0, |p| p.set.len() + p.block.len());
            match verdict(&list, on_map, id, &map) {
                None => out.applied += n,
                Some(why) => out.skipped.push(format!("{id}: {why}")),
            }
        }
        Ok(out)
    }

    /// Why the changes of tag `id` of the document shown cannot go in the
    /// package.
    pub fn put_refusal(&self, id: TagId) -> Option<&'static str> {
        if !self.edits.uses_target() {
            Some("Edits do not go to a package here")
        } else if !self.shown_tags().is_changed(id) {
            Some("The tag has no unsaved change")
        } else {
            None
        }
    }

    /// **Put in the package**: save tag `id`'s changes in the package edits
    /// go to, and leave every other tag's unsaved. The receipt says what a
    /// Save's does.
    pub fn put_in_package(&mut self, id: TagId) {
        if let Some(why) = self.put_refusal(id) {
            return self.error(why);
        }
        self.put_tag(self.shown_of(), id);
    }

    /// [`Self::put_in_package`] for tag `id` of document `of`.
    pub(crate) fn put_tag(&mut self, of: TagsOf, id: TagId) {
        let package = match self.save_package(None) {
            Ok(package) => package,
            Err(why) => return self.error(why),
        };
        let name = self.package_name(&package);
        match self.save_tags(of, &package, Some(id), None) {
            Ok(receipt) if receipt.clean() => self.info(receipt.line_to(&name)),
            Ok(receipt) => self.error(receipt.line_to(&name)),
            Err(why) => self.error(why),
        }
    }

    /// The last Save's receipt for the document the Tags tool shows.
    pub fn save_receipt(&self) -> Option<&SaveReceipt> {
        self.notes_ref(self.shown_of()).receipt.as_ref()
    }

    pub(crate) fn rename_save_receipt(&mut self, saved: &super::package_journal::ChangeRef, name: String) {
        let of = self.shown_of();
        if let Some(change) = self.notes_of(of).receipt.as_mut().and_then(|r| r.change.as_mut())
            && change.package == saved.package && change.id == saved.id
        {
            change.name = name;
        }
    }

    /// The open map's last Save receipt, as a Save that wrote `r` leaves
    /// it: the headless shots draw the receipt band from it.
    #[cfg(test)]
    pub(crate) fn set_save_receipt(&mut self, r: SaveReceipt) {
        self.edits.open.rev = self.tags.for_rev;
        self.edits.open.receipt = Some(r);
    }
}

#[cfg(test)]
mod tests {
    use super::{EditChoice, NewPackage, maps_words, new_package, slug_of};
    use crate::app::{Action, package_doc};

    #[test]
    fn a_new_name_says_its_id_and_a_taken_one_offers_the_package_and_a_free_id() {
        fn known(rows: &[(&str, &str, bool)]) -> Vec<(String, String, bool)> {
            rows.iter().map(|(i, n, l)| (i.to_string(), n.to_string(), *l)).collect()
        }
        assert_eq!(new_package("  ", &[]), NewPackage::Empty);
        assert_eq!(new_package("  ", &[]).refusal().as_deref(), Some("Enter a package name"));
        assert_eq!(new_package("My day", &[]), NewPackage::Free("my-day".into()));
        let taken = new_package("Review", &known(&[("review", "Review", true), ("review-2", "Other", true)]));
        assert_eq!(
            taken,
            NewPackage::Taken { id: "review".into(), name: "Review".into(), local: true, free: "review-3".into() }
        );
        assert_eq!(taken.refusal().as_deref(), Some("Package ID review already exists"));
        // Studio's own ids are taken though no listed package has them.
        assert!(matches!(new_package("Core", &[]), NewPackage::Taken { local: false, .. }));
        // Two long names that cap to the same id: the free one still fits.
        let long = format!("{}One", "1".repeat(40));
        let id = slug_of(&long);
        let NewPackage::Taken { free, .. } = new_package(&long, &known(&[(id.as_str(), "First", true)])) else {
            panic!("the capped id is taken");
        };
        assert!(free.len() <= 40 && free.ends_with("-2") && content::package::valid_slug(&free), "{free}");
    }

    #[test]
    fn a_create_that_fails_keeps_the_typed_name_and_says_why() {
        let t = crate::app::map_cards_tests::Temp::new("edit-target-dup");
        let mut app = crate::App::new();
        app.set_data_root(t.0.join("data"));
        package_doc::new(&app.data_root(), "review", "Review").unwrap();
        app.edits.open_picker();
        app.dispatch(Action::ChooseEditTarget(EditChoice::New("Review".into())));
        let picker = app.edits.picker.as_ref().expect("the picker stays open");
        assert_eq!(picker.new_name, "Review");
        assert!(picker.error.as_deref().is_some_and(|e| e.contains("review")), "{picker:?}");
        assert!(picker.focus, "the name takes the keyboard again");

        app.dispatch(Action::ChooseEditTarget(EditChoice::NewAs("Review".into(), "review-2".into())));
        assert!(app.edits.picker.is_none());
        assert_eq!(app.edit_target().as_deref(), Some("review-2"));
    }

    #[test]
    fn a_draft_goes_on_one_that_was_not_answered() {
        let t = crate::app::map_cards_tests::Temp::new("draft-moved");
        let (draft, kept) = (t.0.join("a.yaml"), t.0.join("kept.yaml"));
        for tag in ["weap:one", "weap:two"] {
            let set = vec![::workspace::SetLine::from_json("speed", &serde_json::json!(1)).unwrap()];
            let edit = ::workspace::TagEdit { tag: tag.to_owned(), was: None, block: Vec::new(), set };
            let text = ::workspace::edits_text(&[edit]).unwrap();
            std::fs::write(&draft, format!("# checkpoint: {tag}\n{text}")).unwrap();
            super::move_draft(&draft, &kept).unwrap();
            assert!(!draft.exists());
        }
        let text = std::fs::read_to_string(&kept).unwrap();
        let tags: Vec<_> = ::workspace::parse_edits(&text).unwrap().into_iter().map(|(e, _)| e.tag).collect();
        assert_eq!(tags, ["weap:one", "weap:two"], "{text}");
    }

    #[test]
    fn a_name_becomes_a_package_id() {
        assert_eq!(slug_of("My Edits!"), "my-edits");
        assert_eq!(slug_of("  "), "my-edits");
        assert_eq!(slug_of("Pogo 2"), "pogo-2");
        assert!(content::package::valid_slug(&slug_of("A very long name ".repeat(10).as_str())));
    }

    #[test]
    fn a_reach_reads_in_words() {
        use content::package::{MapScope, Maps};
        assert_eq!(maps_words(&Maps::Scope(MapScope::All)), "every map");
        assert_eq!(maps_words(&Maps::Names(vec!["ascension".into()])), "ascension only");
        assert_eq!(maps_words(&Maps::Names(vec!["a".into(), "b".into()])), "a, b");
    }
}
