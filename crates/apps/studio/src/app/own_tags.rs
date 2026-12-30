//! **Only here**: a tag of its own for one use of it on the open map
//! (docs/apps/studio/click-to-edit.md, "Only here, everywhere on this map,
//! in every map").
//!
//! A tag is the level's, or every level's, and each thing that uses it
//! changes with it. [`App::make_own`] gives one use a copy: of the tag, and
//! of the tags between the use and it, for each of those has to name the
//! copy below it. The rest stay shared. The copies are the document's
//! (`TagDoc::copy_tag`), so they are edited, undone and saved like the
//! thing with a health of its own (`model_view::own_health`), and named
//! after the map ([`own_path`]). [`App::share_again`] is the way back.
//!
//! [`App::own_look`] says who uses a tag, which of them is meant, and what
//! a copy would take, without changing anything.
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use map::{CacheTarget, FourCC, TagId};
use content::package::unmade;
use scenario_edit::edit::{Command, Op, SetField};
use scenario_edit::{BlockKind, FieldType, Role, Scenario, TagRef, Value, layout};
use serde_json::json;
use tags::registry::Kind;

use super::edit_lines;
use super::edit_target::TagsOf;
use super::frame::plural;
use super::level_values::Reach;
use super::map_tags::size_text;
use super::model_view::named;
use super::tag_api::{self, UsesIndex};
use super::tag_doc::TagDoc;
use super::tag_tree::leaf;
use super::shell::Doc;
use crate::App;

/// Between a shared tag's path and the map's name in the path of its copy.
const OF: &str = "__";
/// The lists of a structure that say what its faces are made of.
const FACES: [&str; 2] = ["materials", "collision_materials"];
const SBSP: [u8; 4] = *b"sbsp";

/// The path of copy `n` (from 1) of the tag at `like`, for `map`. It is
/// outside any package's folder: `App::copy_tag_to` puts it in one.
pub fn own_path(like: &str, map: &str, n: u32) -> String {
    let clean = |c: char| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' };
    let like = unmade(like);
    let map: String = map.trim_end_matches(".map").chars().map(clean).collect();
    if n < 2 { format!("{like}{OF}{map}") } else { format!("{like}{OF}{map}_{n}") }
}

/// The path of the tag that the one at `path` was copied from, going by its
/// name.
fn shared_path(path: &str) -> Option<String> {
    unmade(path).rsplit_once(OF).map(|(like, _)| like.to_owned()).filter(|like| !like.is_empty())
}

/// The shared tag that `id` is the map's own copy of. A map that was built
/// with its copies holds them as tags like any other: their names say it.
pub(crate) fn shared_of(doc: &TagDoc, id: TagId) -> Option<TagId> {
    if doc.brought_as(id).is_some() {
        return None;
    }
    if doc.copied(id).is_some() {
        return Some(doc.root_like(id)).filter(|like| *like != id);
    }
    let tag = doc.tag(id)?;
    let like = shared_path(&tag.name)?;
    doc.tags().iter().find(|t| t.group == tag.group && unmade(&t.name).eq_ignore_ascii_case(&like)).map(|t| t.id)
}

/// One thing of the open map that has a tag, itself or through others.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Use {
    /// A row the level places.
    Placed { block: BlockKind, index: usize },
    /// The faces of a structure with the shader `names` ([`FACES`]), or an
    /// entry of another of its lists that names it.
    Structure { tag: TagId, list: String, names: TagId },
    /// A field of the level itself: a sky, a squad's character.
    Level { field: String },
    /// A tag nothing on the level names, as the game's own globals.
    Tag { tag: TagId },
}

impl Use {
    /// Whether it can have a tag of its own.
    pub fn takes_own(&self) -> bool {
        matches!(self, Use::Placed { .. } | Use::Structure { .. })
    }
}

/// The list and entry of a structure's field, or its faces.
fn list_of(path: &str) -> String {
    let list = path.split_once('[').map_or(path, |(list, _)| list);
    if FACES.contains(&list) {
        return FACES[0].to_owned();
    }
    path.rsplit_once('.').map_or(path, |(entry, _)| entry).to_owned()
}

/// The words of a field's path: `background_sound_palette[3]`.
fn words(path: &str) -> String {
    path.replace(['_', '.'], " ").replace('[', " ").replace(']', "").trim().to_owned()
}

/// What uses the tags of the open map, read once for many questions.
struct Reader<'a> {
    doc: &'a TagDoc,
    level: &'a Scenario,
    index: Arc<UsesIndex>,
    rows: Vec<(BlockKind, usize, Vec<TagId>)>,
    /// What the level itself names, and where.
    named: Vec<(TagId, String)>,
    /// What stands in a palette: listed, and so far no use.
    listed: HashSet<TagId>,
    /// [`Self::uses`], as asked.
    seen: RefCell<HashMap<TagId, Arc<Vec<Use>>>>,
}

impl<'a> Reader<'a> {
    fn new(doc: &'a TagDoc, level: &'a Scenario) -> Self {
        let rows = level.blocks.iter().flat_map(|b| {
            let kind = b.def.kind;
            (0..b.len()).map(move |i| (kind, i, level.placed_tags(kind, i).into_iter().map(|t| t.id).collect::<Vec<_>>()))
        });
        let named = doc.level_refs(level).into_iter().map(|link| (link.tag, link.via));
        Self {
            doc,
            level,
            index: doc.reverse_index(Some(level.tag)),
            rows: rows.filter(|(.., tags)| !tags.is_empty()).collect(),
            named: named.filter(|(tag, _)| doc.tag(*tag).is_some_and(|t| t.group.0 != SBSP)).collect(),
            listed: level.blocks.iter().flat_map(|b| &b.palette).map(|t| t.id).collect(),
            seen: RefCell::default(),
        }
    }

    fn group(&self, tag: TagId) -> [u8; 4] {
        self.doc.tag(tag).map_or([0; 4], |t| t.group.0)
    }

    fn name(&self, tag: TagId) -> &'a str {
        self.doc.tag(tag).map_or("a tag the map lacks", |t| leaf(&t.name))
    }

    /// Everything on the map that has `tag`, in the level's order.
    fn uses(&self, tag: TagId) -> Arc<Vec<Use>> {
        if let Some(has) = self.seen.borrow().get(&tag) {
            return has.clone();
        }
        let reaching = self.index.reaching(tag);
        let mut out: BTreeSet<Use> = BTreeSet::new();
        for (block, index, tags) in &self.rows {
            if tags.iter().any(|t| reaching.contains(t)) {
                out.insert(Use::Placed { block: *block, index: *index });
            }
        }
        for at in &reaching {
            for (from, path) in self.index.names(*at) {
                if self.group(*from) == SBSP {
                    out.insert(Use::Structure { tag: *from, list: list_of(path), names: *at });
                }
            }
        }
        for (_, field) in self.named.iter().filter(|(t, _)| reaching.contains(t)) {
            out.insert(Use::Level { field: field.clone() });
        }
        for at in reaching.iter().filter(|at| **at != tag && self.index.names(**at).is_empty()) {
            let elsewhere = self.listed.contains(at)
                || self.group(*at) == SBSP
                || self.named.iter().any(|(t, _)| t == at)
                || self.rows.iter().any(|(.., tags)| tags.contains(at));
            if !elsewhere {
                out.insert(Use::Tag { tag: *at });
            }
        }
        let out = Arc::new(out.into_iter().collect::<Vec<_>>());
        self.seen.borrow_mut().insert(tag, out.clone());
        out
    }

    /// The tags `of` names that `reaching` has.
    fn roots(&self, of: &Use, reaching: &HashSet<TagId>) -> Vec<TagId> {
        match of {
            Use::Placed { block, index } => {
                let row = self.rows.iter().find(|(b, i, _)| b == block && i == index);
                row.map_or_else(Vec::new, |(.., tags)| tags.iter().copied().filter(|t| reaching.contains(t)).collect())
            }
            Use::Structure { names, .. } => vec![*names],
            Use::Level { .. } | Use::Tag { .. } => Vec::new(),
        }
    }

    /// What `of` is, for a person.
    fn says(&self, of: &Use) -> String {
        match of {
            Use::Placed { block, index } => {
                format!("{} {}", layout::block(*block).label, tag_api::placement_label(self.level, *block, *index))
            }
            Use::Structure { tag, list, names } if *list == FACES[0] => {
                format!("The faces made of {} in {}", self.name(*names), self.name(*tag))
            }
            Use::Structure { tag, list, .. } => format!("{} of {}", words(list), self.name(*tag)),
            Use::Level { field } => format!("The level itself: {}", words(field)),
            Use::Tag { tag } => {
                let class = self.doc.tag(*tag).map_or_else(String::new, |t| crate::fields::row::kind_name(self.doc, t.group));
                format!("{} ({class})", self.name(*tag))
            }
        }
    }

    /// Whether the map has `tag` for itself.
    fn is_own(&self, tag: TagId) -> bool {
        shared_of(self.doc, tag).is_some()
    }

    /// The fields of `from` that name `to`, checked to be fields that can be
    /// changed.
    fn fields(&self, from: TagId, to: TagId) -> Result<Vec<String>, String> {
        let paths = self.index.names(to).iter().filter(|(f, _)| *f == from).map(|(_, path)| path);
        paths
            .map(|path| {
                let field = tag_api::resolve(self.doc, from, path).ok().map(|(.., f)| f.kind);
                let reads = field.is_some_and(|k| matches!(k, Kind::TagRef { .. } | Kind::Datum { .. })) && named(self.doc, from, path) == Some(to);
                if !reads {
                    return Err(format!("{} names {} in bytes that no field describes ({path}), so it can't name a copy", self.name(from), self.name(to)));
                }
                if self.group(from) == SBSP && path.matches('[').count() != 1 {
                    return Err(format!("{} names {} deep in its lists ({path}), where a build can't change it", self.name(from), self.name(to)));
                }
                Ok(path.clone())
            })
            .collect()
    }

    /// What giving `here` a `tag` of its own takes.
    fn plan(&self, map: &str, tag: TagId, here: &[Use]) -> Result<Plan, String> {
        let uses = self.uses(tag);
        if uses.is_empty() {
            return Err(format!("Nothing on this map uses {}: place something that has it first", self.name(tag)));
        }
        if here.is_empty() {
            return Err(if uses.iter().any(Use::takes_own) {
                format!("{} use {}: pick which one is meant", plural(uses.len(), "thing", "things"), self.name(tag))
            } else {
                format!("Only the level itself uses {}, and what it names can't have a tag of its own: change it everywhere on this map", self.name(tag))
            });
        }
        if let Some(not) = here.iter().find(|u| !uses.contains(u)) {
            return Err(format!("{} does not use {}", self.says(not), self.name(tag)));
        }
        if let Some(not) = here.iter().find(|u| !u.takes_own()) {
            return Err(format!("{} can't have a tag of its own: change it everywhere on this map", self.says(not)));
        }
        let others: Vec<Use> = uses.iter().filter(|u| !here.contains(u)).cloned().collect();
        let mut plan = Plan { tag, here: here.to_vec(), others, own: self.is_own(tag), copies: Vec::new(), points: Vec::new() };
        if plan.others.is_empty() {
            return Ok(plan);
        }

        // Every tag on a way from here to it, and what each names there.
        let reaching = self.index.reaching(tag);
        let mut below: HashMap<TagId, Vec<TagId>> = HashMap::new();
        for at in &reaching {
            for (from, _) in self.index.names(*at) {
                if *from != tag && reaching.contains(from) {
                    let list = below.entry(*from).or_default();
                    if !list.contains(at) {
                        list.push(*at);
                    }
                }
            }
        }
        let mut on: Vec<TagId> = Vec::new();
        for root in here.iter().flat_map(|u| self.roots(u, &reaching)) {
            if !on.contains(&root) {
                on.push(root);
            }
        }
        let mut next = 0;
        while let Some(at) = on.get(next).copied() {
            next += 1;
            let mut under = below.get(&at).cloned().unwrap_or_default();
            under.sort_unstable();
            under.into_iter().for_each(|t| if !on.contains(&t) { on.push(t) });
        }

        // One the map has for this use alone stays, if it can name what is
        // copied under it: only a tag the package makes can.
        let alone = |t: TagId| self.is_own(t) && self.uses(t).iter().all(|u| here.contains(u));
        let mut stays: HashSet<TagId> = on.iter().copied().filter(|t| alone(*t)).collect();
        loop {
            let goes = |t: &TagId| {
                self.doc.copied(*t).is_none() && below.get(t).into_iter().flatten().any(|c| on.contains(c) && !stays.contains(c))
            };
            let Some(not) = stays.iter().copied().find(goes) else { break };
            stays.remove(&not);
        }

        let mut taken: BTreeSet<(FourCC, String)> = BTreeSet::new();
        for at in on.iter().copied().filter(|t| !stays.contains(t)) {
            if self.doc.brought_as(at).is_some() {
                return Err(format!("{} was brought in from a file, and one file is one tag: bring the file in again for another", self.name(at)));
            }
            if let Some(why) = self.doc.copying_refusal(at) {
                return Err(format!("{why}, so it can't be copied"));
            }
            let t = self.doc.tag(at).ok_or("no such tag")?;
            let like = shared_of(self.doc, at).and_then(|s| self.doc.tag(s)).map_or(t.name.as_str(), |s| s.name.as_str());
            let free = |p: &String| {
                !taken.contains(&(t.group, p.to_ascii_lowercase()))
                    && !self.doc.tags().iter().any(|o| o.group == t.group && unmade(&o.name).eq_ignore_ascii_case(p))
            };
            let path = (1..).map(|n| own_path(like, map, n)).find(free).ok_or("no free name")?;
            taken.insert((t.group, path.to_ascii_lowercase()));
            let bytes = self.doc.copy_size(at)?.next_multiple_of(16);
            plan.copies.push(NewTag { like: at, path, bytes });
        }
        let copied = |t: &TagId| plan.copies.iter().any(|c| c.like == *t);
        let mut points = Vec::new();
        for from in &on {
            for to in below.get(from).into_iter().flatten().filter(|t| copied(t)) {
                points.extend(self.fields(*from, *to)?.into_iter().map(|path| Point { from: *from, path, to: *to }));
            }
        }
        for u in here {
            let Use::Structure { tag: from, list, names } = u else { continue };
            if copied(names) {
                let paths = self.fields(*from, *names)?.into_iter().filter(|p| list_of(p) == *list);
                points.extend(paths.map(|path| Point { from: *from, path, to: *names }));
            }
        }
        plan.points = points;
        Ok(plan)
    }

    /// What giving `tag` back to the shared one takes.
    fn back(&self, tag: TagId) -> Result<Back, String> {
        let to = shared_of(self.doc, tag).ok_or_else(|| format!("{} is shared already", self.name(tag)))?;
        let mut instead: BTreeMap<TagId, TagId> = BTreeMap::from([(tag, to)]);
        // One above it that was copied only to name it is the shared one
        // again too.
        loop {
            let above = instead.keys().flat_map(|t| self.index.names(*t)).map(|(from, _)| *from);
            let again = above.filter(|t| !instead.contains_key(t)).find_map(|t| {
                let like = shared_of(self.doc, t)?;
                (self.lines(t, &instead)? == self.lines(like, &BTreeMap::new())?).then_some((t, like))
            });
            let Some((t, like)) = again else { break };
            instead.insert(t, like);
        }
        // And one under it that nothing else names goes with it.
        let mut goes: Vec<TagId> = instead.keys().copied().collect();
        loop {
            let left = |t: TagId| {
                let named = self.index.names(t);
                !named.is_empty() && named.iter().all(|(from, _)| goes.contains(from)) && self.is_own(t)
            };
            let used = |t: TagId| self.rows.iter().any(|(.., tags)| tags.contains(&t)) || self.named.iter().any(|(n, _)| *n == t);
            let next = self.doc.tags().iter().map(|t| t.id).find(|t| !goes.contains(t) && left(*t) && !used(*t));
            let Some(next) = next else { break };
            goes.push(next);
        }
        let mut points = Vec::new();
        let mut rows = Vec::new();
        for (own, shared) in &instead {
            let from: BTreeSet<TagId> = self.index.names(*own).iter().map(|(from, _)| *from).filter(|f| !goes.contains(f)).collect();
            for from in from {
                points.extend(self.fields(from, *own)?.into_iter().map(|path| Point { from, path, to: *shared }));
            }
            let placed = self.rows.iter().filter(|(.., tags)| tags.contains(own));
            rows.extend(placed.map(|(block, index, _)| Row { block: *block, index: *index, was: *own, to: *shared }));
        }
        if let Some((_, field)) = self.named.iter().find(|(t, _)| instead.contains_key(t)) {
            return Err(format!("The level itself names it ({}), and that can't be changed here", words(field)));
        }
        let (drops, stays) = goes.into_iter().partition(|t| self.doc.copied(*t).is_some());
        Ok(Back { tag, to, drops, stays, points, rows })
    }

    /// All of `tag` in lines, with the tags `instead` stands for others by
    /// those names.
    fn lines(&self, tag: TagId, instead: &BTreeMap<TagId, TagId>) -> Option<String> {
        let (edit, left) = edit_lines::whole(self.doc, tag)?;
        if !left.is_empty() {
            return None;
        }
        let mut text = serde_json::to_string(&(edit.block, edit.set)).ok()?;
        for (own, shared) in instead {
            let name = |t: TagId| edit_lines::tag_ref(self.doc, t).map(|n| json!(n).to_string());
            text = text.replace(&name(*own)?, &name(*shared)?);
        }
        Some(text)
    }
}

/// A copy to make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewTag {
    pub like: TagId,
    pub path: String,
    /// The tag memory it takes.
    pub bytes: u32,
}

/// A field to name another tag: the copy of `to`, where one is made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Point {
    pub from: TagId,
    pub path: String,
    pub to: TagId,
}

/// A placement that gets another tag for `was`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Row {
    block: BlockKind,
    index: usize,
    was: TagId,
    to: TagId,
}

/// What [`App::make_own`] does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub tag: TagId,
    pub here: Vec<Use>,
    /// Who keeps the tag as it is. With none there is nothing to copy.
    pub others: Vec<Use>,
    /// The tag is the map's own already.
    pub own: bool,
    pub copies: Vec<NewTag>,
    pub points: Vec<Point>,
}

/// What [`App::share_again`] does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Back {
    /// The copy to give back.
    pub tag: TagId,
    /// The shared tag its uses get.
    pub to: TagId,
    /// The copies that go.
    pub drops: Vec<TagId>,
    /// Those a build put in the map's file: nothing uses them any more, and
    /// they stay in it.
    pub stays: Vec<TagId>,
    pub points: Vec<Point>,
    rows: Vec<Row>,
}

impl Back {
    /// The placements that get the shared tag.
    pub fn placed(&self) -> BTreeSet<(BlockKind, usize)> {
        self.rows.iter().map(|r| (r.block, r.index)).collect()
    }
}

/// The tag memory the copies are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Room {
    /// What the copies to make take.
    pub needs: u32,
    /// The most tag memory the map may have.
    pub limit: u32,
    /// What is left of it with them in.
    pub left: i64,
    /// The same on the original Xbox, for an export to it.
    pub xbox_left: Option<i64>,
}

/// Who uses a tag of the open map, and what a copy of it takes.
#[derive(Clone, Debug)]
pub struct Look {
    pub tag: TagId,
    pub uses: Arc<Vec<Use>>,
    /// What each of them is.
    pub says: Vec<String>,
    /// The ones meant by "here".
    pub here: Vec<Use>,
    pub plan: Result<Plan, String>,
    pub room: Option<Room>,
    /// The shared tag it is a copy of, when it is the map's own.
    pub shared: Option<TagId>,
}

impl Look {
    /// `5 things use it here`, or what has it when one does.
    pub fn count(&self) -> String {
        match self.uses.as_slice() {
            [] => "Nothing on this map uses it".to_owned(),
            [_] => format!("Used by one thing: {}", self.says[0]),
            many => format!("{} on this map use it", plural(many.len(), "thing", "things")),
        }
    }
}

/// What [`App::make_own`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Made {
    /// The tag to edit: the copy, or the tag itself when nothing else has it.
    pub tag: TagId,
    /// The copies made.
    pub copies: Vec<TagId>,
}

/// A tag the open map has for itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnTag {
    pub tag: TagId,
    /// The shared one it is a copy of.
    pub shared: TagId,
    /// What has it.
    pub says: Vec<String>,
    /// A build put it in the map's file: only its name says what it is.
    pub built: bool,
}

/// What the pages ask for ([`super::Action::Own`]).
#[derive(Clone, Debug, PartialEq)]
pub enum OwnAction {
    /// [`App::make_own`], and the tag it made in front.
    Make { tag: TagId, here: Option<Vec<Use>> },
    /// [`App::share_again`], and the shared tag in front where the copy was.
    Share(TagId),
}

/// What [`Look`] was last read for, and the use picked in its list.
#[derive(Default)]
pub struct OwnState {
    look: Option<(Stamp, Arc<Look>)>,
    picked: Option<(TagId, Vec<Use>)>,
    /// The packages' lines of the copies Save took out, for an undo after
    /// it: each with its package.
    pub(super) out: Vec<(String, ::workspace::patches::Patch)>,
}

/// What a [`Look`] depends on.
type Stamp = (TagId, u64, u64, u64, Vec<Use>);

impl App {
    /// Why no use on the open map can have a tag of its own.
    pub fn own_refusal(&self) -> Option<String> {
        #[cfg(feature = "native")]
        if self.browsing().is_some() {
            return Some("This level is not open: open it to give one thing on it a tag of its own".into());
        }
        if !self.session.is_open() {
            return Some("Open a level to give one thing on it a tag of its own".into());
        }
        #[cfg(not(feature = "native"))]
        if !self.kept_in_package() {
            return Some("The copy goes in a package, and this level is not kept in one here".into());
        }
        None
    }

    /// The use picked for `tag` in its list, over what is selected on the
    /// level. None of them: what is selected again.
    pub fn pick_use(&mut self, tag: TagId, here: Vec<Use>) {
        self.edits.own.picked = Some((tag, here)).filter(|(_, here)| !here.is_empty());
    }

    /// What is selected on the level, as uses.
    fn selected_uses(&self) -> Vec<Use> {
        let rows: Vec<Use> = self.session.selection().into_iter().map(|(block, index)| Use::Placed { block, index }).collect();
        if !rows.is_empty() {
            return rows;
        }
        // A piece of the level picked in the picture.
        #[cfg(feature = "native")]
        if let Some(picked) = self.world_picked() {
            let of = || {
                let bsp = usize::from(picked.record.bsp?);
                let tag = *self.session.scenario()?.structure_bsps().ok()?.get(bsp)?;
                Some(Use::Structure { tag, list: FACES[0].to_owned(), names: picked.source.tag? })
            };
            return of().into_iter().collect();
        }
        let wall = || {
            let surface = self.session.selected_surface_data()?;
            let tag = *self.session.scenario()?.structure_bsps().ok()?.get(surface.bsp)?;
            let field = |f: &str| named(&self.tags, tag, &format!("{}[{}].{f}", FACES[1], surface.material));
            let names = field("shader").or_else(|| field("old_shader"))?;
            Some(Use::Structure { tag, list: FACES[0].to_owned(), names })
        };
        wall().into_iter().collect()
    }

    /// Who uses `tag` on the open map, and what giving `here` one of its own
    /// takes: `None` for the use picked, the one selected on the level, or
    /// the only one.
    pub fn own_look(&mut self, tag: TagId, here: Option<&[Use]>) -> Result<Arc<Look>, String> {
        if let Some(why) = self.own_refusal() {
            return Err(why);
        }
        self.sync_tags();
        let asked = match here {
            Some(here) => here.to_vec(),
            None => match &self.edits.own.picked {
                Some((of, picked)) if *of == tag => picked.clone(),
                _ => self.selected_uses(),
            },
        };
        let stamp = (tag, self.tags.rev(), self.session.world_rev(), self.session.placement_rev(), asked.clone());
        // What is asked for by name is refused by name, and never kept.
        let picking = here.is_none();
        if picking
            && let Some((of, look)) = &self.edits.own.look
            && *of == stamp
        {
            return Ok(look.clone());
        }
        let level = self.session.scenario().ok_or("no level is open")?;
        let map = self.session.map_name().unwrap_or("map");
        self.tags.tag(tag).ok_or("no such tag")?;
        let read = Reader::new(&self.tags, level);
        let uses = read.uses(tag);
        let here = match here {
            Some(_) => asked,
            None => match asked.into_iter().filter(|u| uses.contains(u)).collect::<Vec<_>>() {
                some if !some.is_empty() => some,
                _ if uses.len() == 1 && uses[0].takes_own() => vec![uses[0].clone()],
                _ => Vec::new(),
            },
        };
        let mut plan = read.plan(map, tag, &here);
        let room = plan.as_ref().ok().and_then(|p| self.own_room(p.copies.iter().map(|c| c.bytes).sum()));
        if let (Ok(p), Some(room)) = (&plan, &room)
            && room.left < 0
            && !p.copies.is_empty()
        {
            let had = room.left + i64::from(room.needs);
            plan = Err(format!(
                "{} takes {} of tag memory, and {map} has {} left of its {}",
                match p.copies.len() {
                    1 => format!("A copy of {}", read.name(tag)),
                    n => format!("A copy of {} and the {} that lead to it", read.name(tag), plural(n - 1, "tag", "tags")),
                },
                size_text(room.needs),
                if had > 0 { size_text(u32::try_from(had).unwrap_or(u32::MAX)) } else { "none".to_owned() },
                size_text(room.limit),
            ));
        }
        let look = Arc::new(Look {
            tag,
            says: uses.iter().map(|u| read.says(u)).collect(),
            uses,
            here,
            plan,
            room,
            shared: shared_of(&self.tags, tag),
        });
        if picking {
            self.edits.own.look = Some((stamp, look.clone()));
        }
        Ok(look)
    }

    /// The map's tag memory with `needs` more bytes of copies in it. `None`
    /// for a map whose limits are not known.
    fn own_room(&self, needs: u32) -> Option<Room> {
        let memory = self.session.tag_memory()?;
        let takes = i64::from(self.tags.copies_size()) + i64::from(needs);
        let xbox = self.session.cache_type().and_then(|kind| CacheTarget::Xbox.metadata_limit(kind).ok());
        Some(Room {
            needs,
            limit: memory.limit,
            left: memory.room() - takes,
            xbox_left: xbox.map(|limit| i64::from(limit) - i64::from(memory.source) - i64::from(memory.appended) - takes),
        })
    }

    /// Give `here` (`None`: as [`Self::own_look`] has it) a copy of `tag`, as
    /// one undo step. With nothing else on the map that uses the tag nothing
    /// is copied: its edits are for this map alone from here on.
    pub fn make_own(&mut self, tag: TagId, here: Option<&[Use]>) -> Result<Made, String> {
        let plan = self.own_look(tag, here)?.plan.clone()?;
        if plan.others.is_empty() {
            if !plan.own {
                self.set_reach(Reach::Level)?;
            }
            return Ok(Made { tag, copies: Vec::new() });
        }
        let name = self.tags.tag(tag).map_or_else(String::new, |t| leaf(&t.name).to_owned());
        let label = format!("only here: {name}");
        let made = self.as_one_step(label.clone(), |app| {
            let mut new: HashMap<TagId, TagId> = HashMap::new();
            app.tag_step(label, |app| {
                for copy in &plan.copies {
                    new.insert(copy.like, app.copy_tag_to(copy.like, &copy.path)?);
                }
                let points = plan.points.iter().map(|p| Point { from: new.get(&p.from).copied().unwrap_or(p.from), path: p.path.clone(), to: new[&p.to] });
                app.point_at(&points.collect::<Vec<_>>())
            })?;
            app.for_this_map(&plan.points)?;
            let mut rows = Vec::new();
            if let Some(level) = app.session.scenario() {
                for u in &plan.here {
                    let Use::Placed { block, index } = u else { continue };
                    let named: BTreeSet<TagId> = level.placed_tags(*block, *index).into_iter().map(|t| t.id).collect();
                    rows.extend(named.into_iter().filter_map(|was| Some(Row { block: *block, index: *index, was, to: *new.get(&was)? })));
                }
            }
            app.place_own(&rows, format!("only here: {name}"))?;
            let copies = plan.copies.iter().filter_map(|c| new.get(&c.like).copied()).collect();
            Ok(Made { tag: new.get(&tag).copied().unwrap_or(tag), copies })
        })?;
        self.edits.own.picked = None;
        Ok(made)
    }

    /// Do `action` and say what came of it. The tag to open, if one is to
    /// come in front.
    pub(super) fn own_action(&mut self, action: OwnAction) -> Option<TagId> {
        let called = |app: &Self, tag: TagId| app.tags.tag(tag).map_or("the tag", |t| leaf(&t.name)).to_owned();
        match action {
            OwnAction::Make { tag, here } => match self.make_own(tag, here.as_deref()) {
                Ok(made) => {
                    let name = called(self, made.tag);
                    self.info(if made.copies.is_empty() {
                        format!("Nothing else on this map uses {name}: what you change of it stays on this map")
                    } else {
                        format!("{name} is for this one alone: what you change of it leaves the others as they are")
                    });
                    Some(made.tag)
                }
                Err(why) => {
                    self.error(format!("Only here: {why}"));
                    None
                }
            },
            OwnAction::Share(tag) => {
                let front = self.front_doc() == Some(Doc::Tag(tag));
                match self.share_again(tag) {
                    Ok(back) => {
                        let left = match back.stays.len() {
                            0 => String::new(),
                            n => format!(". {} in the map's file, and nothing uses {}", plural(n, "copy stays", "copies stay"), if n == 1 { "it" } else { "them" }),
                        };
                        self.info(format!("It has the shared {} again{left}", called(self, back.to)));
                        Some(back.to).filter(|_| front)
                    }
                    Err(why) => {
                        self.error(format!("Back to shared: {why}"));
                        None
                    }
                }
            }
        }
    }

    /// The tag in front, or the one the thing selected on the level is.
    pub(crate) fn own_target(&self) -> Option<TagId> {
        self.front_tag_doc().or_else(|| {
            let (block, index) = *self.session.selection().first()?;
            self.session.scenario()?.placed_tags(block, index).first().map(|t| t.id)
        })
    }

    /// Every tag the open map has for itself, by path.
    pub fn own_tags(&mut self) -> Result<Vec<OwnTag>, String> {
        if let Some(why) = self.own_refusal() {
            return Err(why);
        }
        self.sync_tags();
        let level = self.session.scenario().ok_or("no level is open")?;
        let read = Reader::new(&self.tags, level);
        let mut own: Vec<(&str, OwnTag)> = self
            .tags
            .tags()
            .iter()
            .filter_map(|t| {
                let shared = shared_of(&self.tags, t.id)?;
                let says = read.uses(t.id).iter().map(|u| read.says(u)).collect();
                Some((t.name.as_str(), OwnTag { tag: t.id, shared, says, built: self.tags.copied(t.id).is_none() }))
            })
            .collect();
        own.sort_by(|a, b| a.0.cmp(b.0));
        Ok(own.into_iter().map(|(_, own)| own).collect())
    }

    /// What [`Self::share_again`] would do.
    pub fn back_look(&mut self, tag: TagId) -> Result<Back, String> {
        if let Some(why) = self.own_refusal() {
            return Err(why);
        }
        self.sync_tags();
        self.tags.tag(tag).ok_or("no such tag")?;
        let level = self.session.scenario().ok_or("no level is open")?;
        Reader::new(&self.tags, level).back(tag)
    }

    /// Give what has the map's own `tag` the shared one again, and drop the
    /// copy with those that were made for it, as one undo step.
    pub fn share_again(&mut self, tag: TagId) -> Result<Back, String> {
        let back = self.back_look(tag)?;
        let name = self.tags.tag(back.to).map_or_else(String::new, |t| leaf(&t.name).to_owned());
        let label = format!("back to shared: {name}");
        self.as_one_step(label.clone(), |app| {
            app.place_own(&back.rows, label.clone())?;
            app.tag_step(label, |app| {
                app.point_at(&back.points)?;
                app.tags.drop_copies(&back.drops)
            })?;
            app.for_this_map(&back.points)
        })?;
        self.edits.own.picked = None;
        Ok(back)
    }

    /// Edits of tags and placements as one step called `label`: all of them,
    /// or none.
    fn as_one_step<T>(&mut self, label: String, edit: impl FnOnce(&mut Self) -> Result<T, String>) -> Result<T, String> {
        let since = self.step_clock_now();
        let trial = self.try_edits();
        match edit(self) {
            Ok(done) => {
                self.keep_together(since, label);
                Ok(done)
            }
            Err(why) => {
                self.take_back_edits(trial)?;
                Err(why)
            }
        }
    }

    fn point_at(&mut self, points: &[Point]) -> Result<(), String> {
        for p in points {
            let name = edit_lines::tag_ref(&self.tags, p.to).ok_or("the map gives the tag no path")?;
            let action = tag_api::set_field(&self.tags, p.from, &p.path, &json!(name))?;
            self.tag_edit(action)?;
        }
        Ok(())
    }

    /// A structure's field names this map's tag, whatever its other edits
    /// are for.
    fn for_this_map(&mut self, points: &[Point]) -> Result<(), String> {
        for p in points {
            if self.tags.tag(p.from).is_some_and(|t| t.group.0 == SBSP) {
                self.ask_reach(p.from, &p.path, Reach::Level)?;
            }
        }
        Ok(())
    }

    /// Place each of `rows` as the tag it is to have.
    fn place_own(&mut self, rows: &[Row], label: String) -> Result<(), String> {
        if rows.is_empty() {
            return Ok(());
        }
        let level = self.session.scenario().ok_or("no level is open")?;
        let mut ops: Vec<Op> = Vec::new();
        let mut slots: HashMap<TagId, i16> = HashMap::new();
        let mut longer: HashMap<BlockKind, i16> = HashMap::new();
        for row in rows {
            let def = layout::block(row.block);
            if let Some(field) = def.role(Role::PaletteIndex) {
                let index = match slots.get(&row.to) {
                    Some(index) => *index,
                    None => {
                        let slot = level.palette_slot(row.to).filter(|s| s.kind == row.block);
                        let slot = slot.ok_or_else(|| format!("{} can't be placed as one of these", def.label))?;
                        if let Some(why) = self.session.palette_slot_refusal(&slot) {
                            return Err(why.to_owned());
                        }
                        let mut index = slot.index;
                        if let Some(op) = slot.op() {
                            let more = longer.entry(row.block).or_default();
                            index = index.checked_add(*more).ok_or("the palette is full")?;
                            *more += 1;
                            ops.push(op);
                        }
                        slots.insert(row.to, index);
                        index
                    }
                };
                ops.push(Op::Set(SetField { block: row.block, index: row.index, field: field.name, value: Value::Int(index.into()) }));
                continue;
            }
            for field in def.fields.iter().filter(|f| f.ty == FieldType::TagRef) {
                if let Ok(Value::Tag(has)) = level.get(row.block, row.index, field.name)
                    && has.id == row.was
                {
                    let value = Value::Tag(TagRef { id: row.to, ..has });
                    ops.push(Op::Set(SetField { block: row.block, index: row.index, field: field.name, value }));
                }
            }
        }
        self.session.apply(Command { label, ops, merge: None }).map_err(|e| e.to_string())
    }

    /// The copies a package makes for a use that nothing on the level is any
    /// more, by name: an undo after a Save leaves them.
    pub(super) fn unused_own(&self) -> Vec<String> {
        let Some(map) = self.map_of(TagsOf::Open) else { return Vec::new() };
        let end = own_path("", &map, 1);
        let own = |t: TagId| self.tags.tag(t).is_some_and(|t| t.name.contains(&end));
        let filed: Vec<TagId> = self.tags.copies().into_iter().filter(|(id, c)| c.filed && own(*id)).map(|(id, _)| id).collect();
        let Some(level) = self.session.scenario().filter(|_| !filed.is_empty()) else { return Vec::new() };
        let read = Reader::new(&self.tags, level);
        let spare = filed.into_iter().filter(|id| read.uses(*id).is_empty());
        spare.filter_map(|id| edit_lines::tag_ref(&self.tags, id)).collect()
    }
}

#[cfg(test)]
#[path = "own_tags_tests.rs"]
pub(crate) mod tests;
