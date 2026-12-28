//! The uses of every name of a map: each string ID field of every tag that
//! has a name, by the name (docs/apps/studio/string-ids.md). Studio lists
//! the names, and renames and merges them (`app/string_ids.rs`).
//!
//! [`Index`] is kept in the document until an edit writes one of the fields
//! it read ([`TagDoc::string_uses`]). A level has thousands of tags to read,
//! so a window never waits for it: it counts on a thread of its own, or a
//! few tags at a time in the browser, which has none, and what is shown
//! fills in ([`TagDoc::string_uses_kept`]).
use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, TryRecvError};

use map::TagId;
use serde_json::{Value, json};
use tags::registry::{Kind, Layout};

use super::tag_api;
use super::tag_doc::{Access, TagDoc};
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
#[cfg(any(test, feature = "counts"))]
thread_local! {
    pub static SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Index {
    fn build(doc: &TagDoc) -> Self {
        #[cfg(any(test, feature = "counts"))]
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

/// For the tests of Studio, whose window counts them.
#[cfg(any(test, feature = "counts"))]
impl Index {
    /// Counted the browser's way: a few tags each look.
    pub fn in_slices(doc: TagDoc) -> Self {
        let mut here = Work::Here(Box::new(Slices { doc, at: 0, index: Self::default() }));
        loop {
            if let Ok(index) = here.look() {
                return index;
            }
        }
    }

    /// Every name that is used, by its string ID, with its uses.
    pub fn all(&self) -> impl Iterator<Item = (u32, &[Use])> {
        self.uses.iter().map(|(&value, uses)| (value, uses.as_slice()))
    }

    /// Whether both read the same fields and found the same uses.
    pub fn same(&self, other: &Self) -> bool {
        self.uses == other.uses && self.reads == other.reads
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
    pub(crate) fn wrote(&mut self, address: u32, len: u32) {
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

/// The string ID in the bytes `b` of a field.
pub fn word(b: &[u8]) -> u32 {
    b.iter().rev().fold(0, |v, &x| (v << 8) | u32::from(x))
}

impl TagDoc {
    /// Where the entry of `path` is after the last edit put a list the game
    /// searches back in order; `path` as it was when it stayed.
    pub fn sorted_path(&self, tag: TagId, path: &str) -> String {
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
}
