//! Every name of the map (docs/apps/studio/string-ids.md): where it comes
//! from, what uses it, and a new, renamed or merged one everywhere at once.
//!
//! A string ID joins things by name: a seat to the animations and markers
//! called the same. So a rename changes every field that holds the name,
//! as one undo step, and says what it cannot take with it
//! ([`Warning`]): fields of tags that are not written here, names built
//! from this one, a marker the game's own code asks for.
//!
//! - [`Index`] is every string ID field of every tag that has a name, kept
//!   in the document until an edit writes one of them
//!   ([`TagDoc::string_uses`]). A level has thousands of tags to read, so
//!   the window never waits for it: it counts on a thread of its own, or a
//!   few tags at a time in the browser, which has none, and what is shown
//!   fills in ([`TagDoc::string_uses_kept`]).
//! - [`names`] lists the map's names, [`plan`] works out a rename or a
//!   merge with nothing changed, and [`App::string_apply`] runs it.
//! - The game finds some lists' entries by binary search over their string
//!   IDs ([`SORTED`]); every edit of one of those
//!   names puts its list back in order in the same step ([`keep_order`]).
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use map::TagId;
use serde_json::{Value, json};
use tags::registry::{Kind, Layout};

use super::index_links::place;
use super::tag_doc::{Access, TagDoc, TagWrite};
use super::tag_structure::{self as structure, Command, Op};
use super::{App, tag_api};
use crate::fields::row;

/// Lists whose entries the game finds by binary search over the string ID
/// they start with (E `0x001dd560` from the animation lookup `0x001db170`;
/// `0x0013ddd0` from the damage lookup `0x000d5bc0`), by group and place:
/// an entry out of order is not found. `tag-repo-build` lays the same ones
/// out in order (`sort_graph_lookups`, `sort_damage_table`).
pub const SORTED: &[([u8; 4], &str)] = &[
    (*b"jmad", "modes"),
    (*b"jmad", "modes.classes"),
    (*b"jmad", "modes.classes.types"),
    (*b"jmad", "modes.classes.types.actions"),
    (*b"jmad", "modes.classes.types.overlays"),
    (*b"jmad", "modes.classes.types.death_and_damage"),
    (*b"matg", "damage_table.damage_groups"),
    (*b"matg", "damage_table.damage_groups.armor_modifiers"),
];

/// Uses a warning names; its count says how many there are.
const NAMED: usize = 8;

/// A field that holds a name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    pub tag: TagId,
    /// Its `tag.set` path.
    pub path: String,
    pub address: u32,
}

impl Use {
    /// The field in words: `Seats 0 › Label`.
    pub fn place(&self) -> String {
        words(&self.path)
    }

    pub fn json(&self, doc: &TagDoc) -> Value {
        let tag = doc.tag(self.tag);
        json!({
            "tag": format!("{:#010x}", self.tag.0),
            "group": tag.map(|t| tags::defs::fourcc_text(t.group)),
            "name": tag.map(|t| &t.name),
            "display_name": tag_api::display_name(doc, self.tag),
            "path": self.path,
            "place": self.place(),
        })
    }
}

/// A field's path in words: `seats[0].label` is `Seats 0 › Label`.
pub fn words(path: &str) -> String {
    let step = |s: &str| match s.strip_suffix(']').and_then(|s| s.split_once('[')) {
        Some((name, i)) => format!("{} {i}", row::words(name)),
        None => row::words(s),
    };
    path.split('.').map(step).collect::<Vec<_>>().join(" \u{203a} ")
}

/// How many tags `uses` are in.
pub fn tags_of(uses: &[Use]) -> usize {
    uses.iter().map(|u| u.tag.0).collect::<BTreeSet<_>>().len()
}

/// Every use of every name, by the name's string ID.
#[derive(Default)]
pub struct Index {
    uses: HashMap<u32, Vec<Use>>,
    /// Tags of the map whose data is in a shared map: what they use is not
    /// known here.
    pub unread: usize,
    /// Where it read, by address: the fields and the counts of the lists
    /// they are in. A write anywhere else leaves it as it is.
    reads: Vec<(u32, u32)>,
    /// Which count of the document's this is: another number, other uses.
    pub turn: u64,
}

/// How often this thread read a whole level for its names' uses: what the
/// tests hold the window's thread to.
#[cfg(test)]
thread_local! {
    pub(crate) static SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Index {
    fn build(doc: &TagDoc) -> Self {
        #[cfg(test)]
        SCANS.with(|n| n.set(n.get() + 1));
        let mut index = Self::default();
        index.read(doc, 0, usize::MAX);
        index.reads.sort_unstable();
        index
    }

    /// Read `many` of `doc`'s tags, from the one at `from`.
    fn read(&mut self, doc: &TagDoc, from: usize, many: usize) {
        let mut walk = Walk { doc, named: HashMap::new(), index: self };
        for t in doc.tags().iter().skip(from).take(many) {
            if matches!(t.access, Access::None(_)) {
                walk.index.unread += 1;
            } else if let Some(layout) = doc.layout(t.id) {
                walk.element(t.id, t.address, layout, "", 0);
            }
        }
    }

    pub fn uses(&self, value: u32) -> &[Use] {
        self.uses.get(&value).map_or(&[], Vec::as_slice)
    }

    /// Whether it read any of `len` bytes at `address`. Its reads are in
    /// order, and none is longer than a list's count and address.
    fn read_at(&self, address: u32, len: u32) -> bool {
        const LONGEST: u32 = 8;
        let end = address.saturating_add(len);
        let from = self.reads.partition_point(|(at, _)| at.saturating_add(LONGEST) <= address);
        self.reads[from..].iter().take_while(|(at, _)| *at < end).any(|(at, n)| at.saturating_add(*n) > address)
    }
}

/// The uses of every name of a document, as they are counted
/// (`TagDoc::string_uses_cache`).
#[derive(Default)]
pub struct Counting {
    /// The last count.
    done: Option<Arc<Index>>,
    /// Whether it is of the document as it stands.
    fresh: bool,
    /// The count on its way.
    job: Option<Job>,
    /// The shape of the document as last seen ([`TagDoc::shape_rev`]), and
    /// the one whose count came to nothing.
    shape: u64,
    stuck: Option<u64>,
    turns: u64,
}

/// A count under way, over a copy of the document.
struct Job {
    work: Work,
    shape: u64,
    /// What was written since it began.
    since: BTreeSet<(u32, u32)>,
}

enum Work {
    /// On a thread of its own.
    Thread(Receiver<Index>),
    /// Here, [`SLICE`] tags each time it is looked at: where there are no
    /// threads.
    Here(Box<Slices>),
}

/// How many tags one look reads.
const SLICE: usize = 24;

struct Slices {
    doc: TagDoc,
    at: usize,
    index: Index,
}

impl Work {
    fn look(&mut self) -> Result<Index, TryRecvError> {
        match self {
            Self::Thread(index) => index.try_recv(),
            Self::Here(s) => {
                s.index.read(&s.doc, s.at, SLICE);
                s.at += SLICE;
                if s.at < s.doc.tags().len() {
                    return Err(TryRecvError::Empty);
                }
                s.index.reads.sort_unstable();
                Ok(std::mem::take(&mut s.index))
            }
        }
    }
}

impl Counting {
    /// The document wrote `len` bytes at `address`.
    pub(super) fn wrote(&mut self, address: u32, len: u32) {
        self.fresh &= self.done.as_ref().is_some_and(|index| !index.read_at(address, len));
        if let Some(job) = &mut self.job {
            job.since.insert((address, len));
        }
    }

    fn keep(&mut self, mut index: Index, fresh: bool) {
        self.turns += 1;
        index.turn = self.turns;
        (self.done, self.fresh, self.job) = (Some(Arc::new(index)), fresh, None);
    }

    /// Take the count that came in, if one did.
    fn look(&mut self, shape: u64) {
        self.fresh &= self.shape == shape;
        self.shape = shape;
        let Some(job) = &mut self.job else { return };
        match job.work.look() {
            Ok(index) => {
                let fresh = job.shape == shape && !job.since.iter().any(|&(at, n)| index.read_at(at, n));
                self.keep(index, fresh);
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => (self.job, self.stuck) = (None, Some(shape)),
        }
    }

    fn begin(&mut self, work: Work) {
        self.job = Some(Job { work, shape: self.shape, since: BTreeSet::new() });
    }

    fn start(&mut self, doc: TagDoc) {
        if cfg!(target_arch = "wasm32") {
            return self.begin(Work::Here(Box::new(Slices { doc, at: 0, index: Index::default() })));
        }
        let (tx, index) = mpsc::channel();
        let run = move || {
            let _ = tx.send(Index::build(&doc));
        };
        match std::thread::Builder::new().name("studio-string-uses".into()).spawn(run) {
            Ok(_) => self.begin(Work::Thread(index)),
            Err(_) => self.stuck = Some(self.shape),
        }
    }
}

/// What [`TagDoc::string_uses_kept`] has without counting.
#[derive(Clone, Default)]
pub struct Kept {
    /// The last count, of the document as it stands or as it was.
    pub index: Option<Arc<Index>>,
    /// Another is on its way: the uses are not known yet, or are older than
    /// the last edit.
    pub counting: bool,
}

impl Kept {
    /// How many places use the name `value`, once they are counted.
    pub fn used(&self, value: u32) -> Option<usize> {
        self.index.as_ref().map(|i| i.uses(value).len())
    }

    /// Which count this is: another number, other uses.
    pub fn turn(&self) -> u64 {
        self.index.as_ref().map_or(0, |i| i.turn)
    }
}

struct Walk<'w> {
    doc: &'w TagDoc,
    /// Whether a layout has a string ID in it or in a list under it.
    named: HashMap<*const Layout, bool>,
    index: &'w mut Index,
}

impl Walk<'_> {
    fn has_names(&mut self, layout: &Layout, depth: u32) -> bool {
        let key = std::ptr::from_ref(layout);
        if let Some(&known) = self.named.get(&key) {
            return known;
        }
        let has = depth < 16
            && layout.fields.iter().any(|f| match &f.kind {
                Kind::StringId => true,
                Kind::Block(child) => self.has_names(child, depth + 1),
                _ => false,
            });
        self.named.insert(key, has);
        has
    }

    fn element(&mut self, tag: TagId, at: u32, layout: &Layout, prefix: &str, depth: u32) {
        if depth > 16 || !self.has_names(layout, 0) {
            return;
        }
        for f in &layout.fields {
            match &f.kind {
                Kind::StringId => {
                    let address = at + f.offset;
                    let Some(value) = self.doc.read(tag, address, 4).map(|b| word(&b)) else { continue };
                    self.index.reads.push((address, 4));
                    // The same text under another index is the same name.
                    let name = self.doc.string(value).filter(|s| !s.is_empty()).and_then(|s| self.doc.string_id(s));
                    if let Some(value) = name {
                        let path = format!("{prefix}{}", tag_api::step_name(layout, f));
                        self.index.uses.entry(value).or_default().push(Use { tag, path, address });
                    }
                }
                Kind::Block(child) if self.has_names(child, 0) => {
                    self.index.reads.push((at + f.offset, 8));
                    let Some((n, a)) = self.doc.block(tag, at + f.offset, child) else { continue };
                    let step = tag_api::step_name(layout, f);
                    for i in 0..n {
                        self.element(tag, a + i * child.size, child, &format!("{prefix}{step}[{i}]."), depth + 1);
                    }
                }
                _ => {}
            }
        }
    }
}

fn word(b: &[u8]) -> u32 {
    b.iter().rev().fold(0, |v, &x| (v << 8) | u32::from(x))
}

/// A field a name is picked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub tag: TagId,
    pub address: u32,
    pub label: String,
    /// Why it cannot be changed.
    pub off: Option<String>,
}

/// What a field asks of the window that lists the names
/// (`crate::ui::string_ids`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Show a name and what uses it, to pick one for the field.
    Show { name: String, field: Field },
    /// Show a name and its uses from a script reference.
    Inspect(String),
    /// **Rename it everywhere**.
    Rename(String),
    /// Browse and make names without a destination field.
    #[cfg(not(feature = "native"))]
    Browse,
}

/// Where a name comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The map's own string table.
    Game,
    /// Added since the map was opened, saved with it.
    Yours,
}

impl Origin {
    pub fn id(self) -> &'static str {
        match self {
            Self::Game => "game",
            Self::Yours => "yours",
        }
    }
}

/// A name as the list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    pub text: String,
    pub value: u32,
    pub from: Origin,
    pub uses: usize,
}

/// Which names a list asks for.
#[derive(Clone, Debug, Default)]
pub struct Asked<'a> {
    pub query: &'a str,
    pub from: Option<Origin>,
    /// Only names something uses, or only names nothing does.
    pub used: Option<bool>,
    /// The most used first, not the best match.
    pub by_uses: bool,
}

/// The map's names that match, best match first, with their uses in
/// `index`.
pub fn names(doc: &TagDoc, asked: &Asked, index: &Index) -> Vec<Name> {
    let mut out: Vec<Name> = doc
        .string_matches(asked.query, usize::MAX)
        .matches
        .into_iter()
        .filter(|m| !m.close && !m.text.is_empty())
        .map(|m| Name {
            uses: index.uses(m.value).len(),
            from: if m.added { Origin::Yours } else { Origin::Game },
            text: m.text,
            value: m.value,
        })
        .filter(|n| asked.from.is_none_or(|f| f == n.from) && asked.used.is_none_or(|u| u == (n.uses > 0)))
        .collect();
    if asked.by_uses {
        out.sort_by(|a, b| b.uses.cmp(&a.uses));
    }
    out
}

/// How many names the map has, those added included.
pub fn count(doc: &TagDoc) -> usize {
    doc.string_matches("", 0).total - usize::from(doc.string_id("").is_some())
}

/// The name `text`, or why there is none.
pub fn name(doc: &TagDoc, text: &str) -> Result<Name, String> {
    let value = doc.string_id(text).filter(|_| !text.is_empty()).ok_or_else(|| format!("the map has no name {text:?}"))?;
    Ok(Name {
        text: text.to_owned(),
        value,
        from: if doc.source_string(value) { Origin::Game } else { Origin::Yours },
        uses: doc.string_uses().uses(value).len(),
    })
}

/// The kinds of field a name joins, the most used first: the group and the
/// field's place without its entry numbers (`vehi`, `seats.label`), with
/// how many hold it.
pub fn joins(doc: &TagDoc, uses: &[Use]) -> Vec<(String, String, usize)> {
    let mut count: HashMap<(String, String), usize> = HashMap::new();
    for u in uses {
        let Some(t) = doc.tag(u.tag) else { continue };
        *count.entry((tags::defs::fourcc_text(t.group), place(&u.path))).or_default() += 1;
    }
    let mut out: Vec<_> = count.into_iter().map(|((g, p), n)| (g, p, n)).collect();
    out.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| (&a.0, &a.1).cmp(&(&b.0, &b.1))));
    out
}

/// Which of a name's uses a rename takes: all, or a tag's, or one field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Only {
    pub tag: Option<TagId>,
    /// The address of the one field to change, with its tag.
    pub address: Option<u32>,
}

impl Only {
    fn takes(&self, u: &Use) -> bool {
        self.tag.is_none_or(|t| t == u.tag) && self.address.is_none_or(|a| a == u.address)
    }
}

/// Something a rename or a merge would break, or change beside the fields
/// it writes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    /// `kept` (fields that keep the old name, so they no longer match),
    /// `clash` (two entries of a list with one name), `built` (names
    /// with this one as a word in them, which stay) or `code` (the game's code asks for it).
    pub kind: &'static str,
    pub text: String,
    /// The fields it is about, the first few.
    pub uses: Vec<Use>,
    /// How many there are.
    pub count: usize,
}

impl Warning {
    pub fn json(&self, doc: &TagDoc) -> Value {
        json!({
            "kind": self.kind,
            "text": self.text,
            "count": self.count,
            "uses": self.uses.iter().map(|u| u.json(doc)).collect::<Vec<_>>(),
        })
    }
}

/// A rename or a merge, worked out with nothing changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub from: Vec<String>,
    pub to: String,
    /// `to` is not a name of the map yet: it is added.
    pub adds: bool,
    /// The fields it writes.
    pub change: Vec<Use>,
    /// Fields that hold a name of `from` and keep it, with why.
    pub keep: Vec<(Use, String)>,
    pub warnings: Vec<Warning>,
}

/// Work out giving every field that holds a name of `from` the name `to`.
/// A rename takes one name to one the map lacks, a `merge` several to one
/// it has: the other way round is refused, so neither is done by a slip.
pub fn plan(doc: &TagDoc, from: &[String], to: &str, merge: bool, only: &Only) -> Result<Plan, String> {
    let mut from: Vec<String> = from.to_vec();
    from.sort();
    from.dedup();
    if from.is_empty() {
        return Err("no name was given".into());
    }
    if from.iter().any(|f| f == to) {
        return Err(format!("{to:?} is the name already"));
    }
    let known = doc.string_id(to).filter(|_| !to.is_empty());
    match (known, merge) {
        (Some(_), false) if only.tag.is_none() => {
            return Err(format!("the map already has {to:?}: merge into it instead"));
        }
        (None, true) => return Err(format!("the map has no name {to:?} to merge into: rename instead")),
        (None, false) => {
            doc.check_new_string(to)?;
        }
        _ => {}
    }
    let index = doc.string_uses();
    // Every use of a name changes together, so data two tags share is no
    // question; for one tag's or one field's it is.
    let both = only.tag.is_none();
    let mut change: Vec<Use> = Vec::new();
    let mut keep: Vec<(Use, String)> = Vec::new();
    for text in &from {
        for u in index.uses(name(doc, text)?.value) {
            if !only.takes(u) {
                keep.push((u.clone(), "it is not part of this rename".to_owned()));
            } else if let Some(why) = doc.write_refusal(u.tag, u.address, 4, both) {
                keep.push((u.clone(), why));
            } else {
                change.push(u.clone());
            }
        }
    }
    // A field another tag's rename writes for it.
    keep.retain(|(k, _)| !change.iter().any(|u| doc.same_place((k.tag, k.address), (u.tag, u.address))));
    if only.tag.is_some() && change.is_empty() {
        return Err(match keep.iter().find(|(u, _)| only.takes(u)) {
            Some((_, why)) => why.clone(),
            None => format!("no field there holds {}", quoted(&from)),
        });
    }
    let mut warnings = Vec::new();
    // A field that keeps the name matched the ones renamed: only a warning
    // while there are some.
    if !change.is_empty() && !keep.is_empty() {
        let n = keep.len();
        warnings.push(Warning {
            kind: "kept",
            text: format!(
                "{n} field{} keep{} {}, so {} no longer match{} the {} renamed",
                if n == 1 { "" } else { "s" },
                if n == 1 { "s" } else { "" },
                quoted(&from),
                if n == 1 { "it" } else { "they" },
                if n == 1 { "es" } else { "" },
                change.len()
            ),
            uses: keep.iter().take(NAMED).map(|(u, _)| u.clone()).collect(),
            count: n,
        });
    }
    warnings.extend(clashes(doc, &change, known.map_or(&[][..], |v| index.uses(v)), to));
    warnings.extend(built(doc, &index, &from));
    warnings.extend(asked_by_code(doc, &change, &from, to));
    Ok(Plan { from, to: to.to_owned(), adds: known.is_none(), change, keep, warnings })
}

fn quoted(names: &[String]) -> String {
    names.iter().map(|n| format!("{n:?}")).collect::<Vec<_>>().join(" and ")
}

/// The list an entry's own name is of, and its number: `seats[2].label` is
/// entry 2 of `seats`.
fn entry_of(path: &str) -> Option<(&str, &str, u32)> {
    let (entry, field) = path.rsplit_once('.')?;
    let (list, i) = entry.strip_suffix(']')?.rsplit_once('[')?;
    Some((list, field, i.parse().ok()?))
}

/// Whether `u` is the first field of entry `i` of `list`: the entry's own
/// name, not one of the names it refers to.
fn names_entry(doc: &TagDoc, u: &Use, list: &str, i: u32) -> bool {
    structure::list(doc, u.tag, list).is_ok_and(|l| l.address + i * l.child.size == u.address)
}

/// Entries of one list that would have one name between them.
fn clashes(doc: &TagDoc, change: &[Use], already: &[Use], to: &str) -> Vec<Warning> {
    let mut lists: HashMap<(TagId, &str, &str), Vec<&Use>> = HashMap::new();
    for u in change.iter().chain(already) {
        if let Some((list, field, i)) = entry_of(&u.path)
            && names_entry(doc, u, list, i)
        {
            lists.entry((u.tag, list, field)).or_default().push(u);
        }
    }
    let changed: BTreeSet<(u32, u32)> = change.iter().map(|u| (u.tag.0, u.address)).collect();
    let mut out: Vec<Warning> = lists
        .into_iter()
        .filter(|(_, v)| v.len() > 1)
        // Entries that had one name before have it after.
        .filter(|((tag, ..), v)| {
            let now: BTreeSet<Option<Vec<u8>>> = v.iter().map(|u| doc.read(*tag, u.address, 4)).collect();
            now.len() > 1 && v.iter().any(|u| changed.contains(&(tag.0, u.address)))
        })
        .map(|((tag, list, _), v)| {
            let which: Vec<String> = v.iter().filter_map(|u| entry_of(&u.path)).map(|(.., i)| i.to_string()).collect();
            Warning {
                kind: "clash",
                text: format!(
                    "{}: entries {} of {} would all be {to:?}",
                    tag_api::display_name(doc, tag),
                    which.join(", "),
                    row::words(place(list).rsplit('.').next().unwrap_or(list)),
                ),
                count: v.len(),
                uses: v.into_iter().take(NAMED).cloned().collect(),
            }
        })
        .collect();
    out.sort_by(|a, b| a.text.cmp(&b.text));
    out
}

/// Names in use made from one of `from` (`warthog_d_enter`,
/// `any:warthog_d`): the game reads the part, and a rename leaves them.
fn built(doc: &TagDoc, index: &Index, from: &[String]) -> Option<Warning> {
    let parts = |s: &str, of: &str| {
        s.match_indices(of).any(|(i, _)| {
            let edge = |c: Option<char>| c.is_none_or(|c| matches!(c, '_' | ':' | ' ' | '-'));
            edge(s[..i].chars().next_back()) && edge(s[i + of.len()..].chars().next())
        })
    };
    let mut names: Vec<(&str, &[Use])> = index
        .uses
        .iter()
        .filter_map(|(&v, uses)| Some((doc.string(v)?, uses.as_slice())))
        .filter(|(s, _)| from.iter().any(|f| s != f && f.len() > 2 && parts(s, f)) && !from.iter().any(|f| f == s))
        .collect();
    names.sort_unstable_by_key(|(s, _)| *s);
    let first = names.first()?.0;
    let more = names.len() - 1;
    Some(Warning {
        kind: "built",
        text: match more {
            0 => format!("{first:?} has it in its name and stays"),
            _ => format!("{first:?} and {more} more have it in their names and stay"),
        },
        count: names.len(),
        uses: names.iter().filter_map(|(_, u)| u.first()).take(NAMED).cloned().collect(),
    })
}

/// Markers the game's code asks for by a name written in it.
fn asked_by_code(doc: &TagDoc, change: &[Use], from: &[String], to: &str) -> Option<Warning> {
    from.iter().filter(|n| tags::engine_markers::ENGINE_MARKERS.contains(&n.as_str())).find_map(|name| {
        let markers: Vec<Use> = change
            .iter()
            .filter(|u| doc.tag(u.tag).is_some_and(|t| t.group.0 == *b"mode") && place(&u.path) == "marker_groups.name")
            .filter(|u| doc.read(u.tag, u.address, 4).is_some_and(|b| doc.string(word(&b)) == Some(name.as_str())))
            .cloned()
            .collect();
        (!markers.is_empty()).then(|| Warning {
            kind: "code",
            text: format!("the game's own code looks for the marker {name:?}, and will not find it as {to:?}"),
            count: markers.len(),
            uses: markers.into_iter().take(NAMED).collect(),
        })
    })
}

/// The order that puts `keys` ascending, equal ones as they are; none when
/// they are.
fn ascending(keys: &[i32]) -> Option<Vec<u32>> {
    if keys.is_sorted() {
        return None;
    }
    let mut order: Vec<u32> = (0..keys.len() as u32).collect();
    order.sort_by_key(|&i| keys[i as usize]);
    Some(order)
}

/// Put the lists the game searches ([`TagDoc::searched`]) whose entries
/// `change` renamed back in the order it searches them in. How many moved.
pub(crate) fn sort_lists(doc: &mut TagDoc, change: &[Use]) -> Result<usize, String> {
    let mut lists: Vec<(TagId, String)> = Vec::new();
    for u in change {
        let Some(group) = doc.tag(u.tag).map(|t| t.group.0) else { continue };
        let Some((list, ..)) = entry_of(&u.path) else { continue };
        if doc.searched.contains(&(group, place(list).as_str())) && !lists.iter().any(|(t, l)| *t == u.tag && l == list) {
            lists.push((u.tag, list.to_owned()));
        }
    }
    sort_all(doc, lists)
}

/// Sort each of `lists` by its entries' names, and note where its entries
/// went ([`TagDoc::sorted_path`]).
fn sort_all(doc: &mut TagDoc, mut lists: Vec<(TagId, String)>) -> Result<usize, String> {
    // The inner lists first: moving an outer one changes their paths.
    lists.sort_by_key(|(_, l)| std::cmp::Reverse(l.matches('.').count()));
    let mut moved = 0;
    for (tag, path) in lists {
        let list = structure::list(doc, tag, &path)?;
        if let Some(order) = ascending(&keys(doc, tag, &list)) {
            structure::apply(doc, &Command { tag, path: path.clone(), op: Op::Move(order.clone()) })?;
            doc.sorted.push((tag, path, order));
            moved += 1;
        }
    }
    Ok(moved)
}

/// The names `list`'s entries start with, as the game compares them.
fn keys(doc: &TagDoc, tag: TagId, list: &structure::List) -> Vec<i32> {
    (0..list.count)
        .filter_map(|i| doc.read(tag, list.address + i * list.child.size, 4))
        .map(|b| word(&b) as i32)
        .collect()
}

/// Whether the game finds the entries of `list` by their names.
pub(crate) fn is_searched(doc: &TagDoc, tag: TagId, list: &structure::List) -> bool {
    let Some(group) = doc.tag(tag).map(|t| t.group.0) else { return false };
    let path = place(&format!("{}{}", list.owner, list.field));
    doc.searched.contains(&(group, path.as_str()))
}

/// The order that puts `list` right for the game, when it is one the game
/// searches and is out of order.
pub(crate) fn search_order(doc: &TagDoc, tag: TagId, list: &structure::List) -> Option<Vec<u32>> {
    is_searched(doc, tag, list).then(|| ascending(&keys(doc, tag, list))).flatten()
}

/// Whether `order` leaves the entries of a list the game searches where it
/// finds them; true of any other list.
pub(crate) fn order_is_searchable(doc: &TagDoc, tag: TagId, list: &structure::List, order: &[u32]) -> bool {
    if !is_searched(doc, tag, list) {
        return true;
    }
    let keys = keys(doc, tag, list);
    let after: Vec<i32> = order.iter().filter_map(|&i| keys.get(i as usize).copied()).collect();
    after.is_sorted()
}

/// After a direct edit (a field set, pasted or taken back to the disc's
/// value): sort the searched lists with an entry whose name the steps past
/// `mark` wrote. How many moved; the caller makes it all one step.
pub(crate) fn keep_order(doc: &mut TagDoc, mark: usize) -> Result<usize, String> {
    let mut lists: Vec<(TagId, String)> = Vec::new();
    for (tag, spans) in doc.written_since(mark) {
        let Some((group, at, layout)) =
            doc.tag(tag).map(|t| (t.group.0, t.address)).and_then(|(g, a)| Some((g, a, doc.layout(tag)?.clone())))
        else {
            continue;
        };
        for (_, path) in doc.searched.iter().filter(|(g, _)| *g == group) {
            let steps: Vec<&str> = path.split('.').collect();
            named_lists(doc, tag, at, &layout, &steps, "", &spans, &mut lists);
        }
    }
    lists.sort_unstable();
    lists.dedup();
    sort_all(doc, lists)
}

/// The lists at `steps` below the element at `at` with an entry whose name
/// one of `spans` (address, length) covers.
#[allow(clippy::too_many_arguments)]
fn named_lists(
    doc: &TagDoc,
    tag: TagId,
    at: u32,
    layout: &Layout,
    steps: &[&str],
    prefix: &str,
    spans: &[(u32, u32)],
    out: &mut Vec<(TagId, String)>,
) {
    let Some((step, rest)) = steps.split_first() else { return };
    let Some(f) = layout.fields.iter().find(|f| f.name == *step) else { return };
    let Kind::Block(child) = &f.kind else { return };
    let Some((n, first)) = doc.block(tag, at + f.offset, child) else { return };
    let path = format!("{prefix}{}", tag_api::step_name(layout, f));
    for i in 0..n {
        let entry = first + i * child.size;
        if !rest.is_empty() {
            named_lists(doc, tag, entry, child, rest, &format!("{path}[{i}]."), spans, out);
        } else if spans.iter().any(|&(a, len)| a < entry + 4 && entry < a.saturating_add(len)) {
            out.push((tag, path));
            return;
        }
    }
}

/// What a rename or a merge did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Done {
    /// Fields written, and the tags they are in.
    pub fields: usize,
    pub tags: usize,
    /// Lists put back in the order the game searches them in.
    pub sorted: usize,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Add `text` to the map's names, for no field yet: one undo step.
    pub(crate) fn string_add(&mut self, text: &str) -> Result<u32, String> {
        let mut value = 0;
        self.tag_step(format!("new name {text:?}"), |app| {
            value = app.shown_tags_mut().add_string(text)?;
            Ok(())
        })?;
        Ok(value)
    }

    /// Run a rename or a merge as one undo step: all of it, or none.
    pub(crate) fn string_apply(&mut self, plan: &Plan) -> Result<Done, String> {
        if plan.change.is_empty() {
            return Err(match plan.keep.first() {
                Some((_, why)) => format!("no field that uses {} can be changed: {why}", quoted(&plan.from)),
                None => format!("nothing uses {}: add {:?} as a new name", quoted(&plan.from), plan.to),
            });
        }
        let label = match plan.adds {
            true => format!("rename {} to {:?}", quoted(&plan.from), plan.to),
            false => format!("merge {} into {:?}", quoted(&plan.from), plan.to),
        };
        let mut sorted = 0;
        self.tag_step(label, |app| {
            let doc = app.shown_tags_mut();
            let value = match doc.string_id(&plan.to) {
                Some(v) => v,
                None => doc.add_string(&plan.to)?,
            };
            for u in &plan.change {
                doc.write_all(TagWrite {
                    tag: u.tag,
                    address: u.address,
                    bytes: value.to_le_bytes().to_vec(),
                    label: format!("{} {:?}", u.path, plan.to),
                    merge: None,
                })?;
            }
            sorted = sort_lists(doc, &plan.change)?;
            Ok(())
        })?;
        Ok(Done { fields: plan.change.len(), tags: tags_of(&plan.change), sorted })
    }
}

impl TagDoc {
    /// Where the entry of `path` is after the last edit put a list the game
    /// searches back in order; `path` as it was when it stayed.
    pub(crate) fn sorted_path(&self, tag: TagId, path: &str) -> String {
        let mut out = path.to_owned();
        for (t, list, order) in &self.sorted {
            let Some(rest) = out.strip_prefix(list.as_str()).and_then(|r| r.strip_prefix('[')) else { continue };
            let Some((i, rest)) = rest.split_once(']') else { continue };
            if *t == tag
                && let Ok(i) = i.parse::<u32>()
                && let Some(to) = order.iter().position(|&from| from == i)
            {
                out = format!("{list}[{to}]{rest}");
            }
        }
        out
    }

    /// Every use of every name, kept until one of them is written. It reads
    /// the whole level when they are not counted, so what draws asks
    /// [`Self::string_uses_kept`].
    pub fn string_uses(&self) -> Arc<Index> {
        let mut count = self.string_uses_cache.borrow_mut();
        count.look(self.shape_rev());
        if !count.fresh {
            count.keep(Index::build(self), true);
        }
        count.done.clone().unwrap_or_default()
    }

    /// The uses as last counted, at once: where they are not of the
    /// document as it stands, a thread counts them again.
    pub fn string_uses_kept(&self) -> Kept {
        let mut count = self.string_uses_cache.borrow_mut();
        count.look(self.shape_rev());
        if self.is_open() && !count.fresh && count.job.is_none() && count.stuck != Some(count.shape) {
            count.start(self.search_snapshot());
        }
        Kept { index: count.done.clone(), counting: count.job.is_some() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tags::registry::Registry;

    /// Every row is a list of its group whose entries start with a string
    /// ID.
    #[test]
    fn a_sorted_list_starts_with_a_name() {
        for (group, path) in SORTED {
            let what = format!("{} {path}", String::from_utf8_lossy(group));
            let mut layout: Layout = Registry::builtin().group(map::FourCC(*group)).unwrap().as_ref().clone();
            for step in path.split('.') {
                let f = layout.fields.iter().find(|f| f.name == step).unwrap_or_else(|| panic!("{what}: no {step}"));
                let Kind::Block(child) = &f.kind else { panic!("{what}: {step} is not a list") };
                layout = child.as_ref().clone();
            }
            let first = layout.fields.iter().find(|f| f.offset == 0);
            assert!(first.is_some_and(|f| f.kind == Kind::StringId), "{what}");
        }
    }

    #[test]
    fn names_go_back_in_the_order_the_game_searches() {
        assert_eq!(ascending(&[1, 2, 2, 9]), None);
        assert_eq!(ascending(&[5, 1, 5, 3]), Some(vec![1, 3, 0, 2]));
        assert_eq!(ascending(&[]), None);
        // The game compares them signed: a name of 128 letters is first.
        assert_eq!(ascending(&[0x0100_0001, 0x8000_0002_u32 as i32]), Some(vec![1, 0]));
    }

    #[test]
    fn a_write_counts_again_only_where_it_was_read() {
        let index = Index { reads: vec![(0x100, 4), (0x108, 8), (0x200, 4)], ..Index::default() };
        assert!(index.read_at(0x100, 4) && index.read_at(0x0fe, 3) && index.read_at(0x10f, 1));
        assert!(!index.read_at(0x104, 4) && !index.read_at(0x110, 0xf0) && !index.read_at(0x204, 4));
        let mut count = Counting { done: Some(Arc::new(index)), fresh: true, ..Counting::default() };
        count.wrote(0x104, 4);
        assert!(count.fresh);
        count.wrote(0x202, 1);
        assert!(!count.fresh);
    }

    /// A count that comes in after one of its fields was written is shown,
    /// and counted again; one that did not read what was written stands.
    #[test]
    fn a_count_that_was_written_under_is_not_the_last_one() {
        for (at, fresh) in [(0x100, false), (0x104, true)] {
            let (tx, index) = mpsc::channel();
            let mut count = Counting { job: Some(Job { work: Work::Thread(index), shape: 0, since: BTreeSet::new() }), ..Counting::default() };
            count.look(0);
            assert!(count.done.is_none() && count.job.is_some(), "nothing came in yet");
            count.wrote(at, 4);
            tx.send(Index { reads: vec![(0x100, 4)], ..Index::default() }).unwrap();
            count.look(0);
            assert_eq!((count.done.is_some(), count.fresh, count.job.is_some()), (true, fresh, false));
            count.look(1);
            assert!(!count.fresh, "another shape is counted again");
        }
    }

    /// What draws never reads the level: the uses are counted on another
    /// thread and come in.
    #[test]
    fn asking_for_the_uses_scans_nothing_here() {
        use crate::app::tag_tests as t;
        let dir = std::env::temp_dir().join(format!("h2studio-string-uses-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, ..) = t::app_with_registry(&dir, t::map(), t::names_registry());
        let set = tag_api::set_field(&app.tags, t::weap_id(), "label", &json!("gunner")).unwrap();
        app.dispatch(super::super::Action::Tag(set));
        let before = SCANS.with(std::cell::Cell::get);
        let first = app.tags.string_uses_kept();
        assert!(first.counting);
        let kept = (0..500)
            .map(|_| {
                std::thread::sleep(std::time::Duration::from_millis(10));
                app.tags.string_uses_kept()
            })
            .find(|kept| !kept.counting)
            .expect("the count came in");
        assert_eq!(SCANS.with(std::cell::Cell::get), before, "nothing was read here");
        let gunner = app.tags.string_id("gunner").unwrap();
        assert_eq!(kept.used(gunner), Some(1));
        assert_eq!(app.tags.string_uses().uses(gunner).len(), 1);
        assert_eq!(SCANS.with(std::cell::Cell::get), before, "and what came in is the count");

        // The browser's way: a few tags each look, and the same count.
        let mut here = Work::Here(Box::new(Slices { doc: app.tags.search_snapshot(), at: 0, index: Index::default() }));
        let index = (0..10_000).find_map(|_| here.look().ok()).expect("it comes to an end");
        assert_eq!(index.uses, app.tags.string_uses().uses);
        assert_eq!(index.reads, app.tags.string_uses().reads);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_use_reads_as_words() {
        let u = Use { tag: TagId(1), path: "seats[2].label".into(), address: 0 };
        assert_eq!(u.place(), "Seats 2 \u{203a} Label");
        assert_eq!(entry_of(&u.path), Some(("seats", "label", 2)));
        assert_eq!(entry_of("label"), None);
        assert_eq!(entry_of("modes[1].classes[0].name"), Some(("modes[1].classes", "name", 0)));
    }
}
