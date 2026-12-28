//! A tag's bytes beside another copy of them (docs/apps/studio/bytes-lens.md,
//! "Compare with"): the disc's, the saved tag's, a kept point's or another
//! tag's of the class. An entry that a list's edit moved is set beside
//! itself, not beside what stands at its old place, and a field of another
//! tag beside the field of the same path.
use std::collections::HashMap;

use map::TagId;
use tags::registry::Kind;

use super::App;
use super::byte_map::{ByteMap, Node, NodeKind};
use super::tag_doc::{TagDoc, TagSnapshot};

/// What a tag's bytes are set beside.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Against {
    #[default]
    Disc,
    Saved,
    /// A kept point, by its name.
    Kept(String),
    Tag(TagId),
}

/// Where a byte of the tag is in the copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    At(u32),
    /// The copy has no such entry.
    Gone,
    /// Nothing says which of the copy's bytes it is.
    Unsaid,
}

impl Place {
    fn on(self, by: u32) -> Self {
        match self {
            Place::At(at) => Place::At(at + by),
            other => other,
        }
    }
}

/// Bytes of the tag from the offset `from`, together in the copy too.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Run {
    from: u32,
    len: u32,
    place: Place,
    /// The copy's bytes, as long as the run; none where it has none.
    then: Option<Vec<u8>>,
}

/// A tag's bytes as a copy has them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Beside {
    runs: Vec<Run>,
    /// What differs, `(offset, length)`, with the entries the copy lacks.
    pub differs: Vec<(u32, u32)>,
}

impl Beside {
    /// The copy's `len` bytes for those at `from`; none when it lacks one.
    pub fn read(&self, from: u32, len: u32) -> Option<Vec<u8>> {
        let end = from.checked_add(len)?;
        let first = self.runs.partition_point(|r| r.from + r.len <= from);
        let mut out = Vec::with_capacity(len as usize);
        for r in self.runs[first..].iter().take_while(|r| r.from < end) {
            let part = from.max(r.from) - r.from..end.min(r.from + r.len) - r.from;
            out.extend(r.then.as_ref()?.get(part.start as usize..part.end as usize)?);
        }
        (out.len() == len as usize).then_some(out)
    }
}

/// The list entry the field `n` is in, by its path; the tag itself is "".
fn entry(n: &Node) -> &str {
    n.path.rfind(']').map_or("", |i| &n.path[..=i])
}

/// Where the entries and the data of a tag are, by path.
#[derive(Default)]
struct Paths<'a> {
    entries: HashMap<&'a str, u32>,
    data: HashMap<&'a str, (u32, u32)>,
}

impl<'a> Paths<'a> {
    fn of(map: &'a ByteMap) -> Self {
        let mut out = Self { entries: HashMap::from([("", map.base)]), ..Self::default() };
        for n in &map.nodes {
            match n.kind {
                NodeKind::Element => drop(out.entries.insert(&n.path, n.address)),
                NodeKind::Payload => drop(out.data.insert(&n.path, (n.address, n.len))),
                NodeKind::Field => {}
            }
        }
        out
    }
}

/// The runs of the bytes of `map`: every leaf's where `leaf` puts it (with
/// how many of its bytes are there), what no field owns where `rest` does.
fn lay(map: &ByteMap, mut leaf: impl FnMut(&Node) -> Vec<(u32, Place)>, rest: impl Fn(u32) -> Place) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    let mut put = |from: u32, len: u32, place: Place| {
        if len == 0 {
            return;
        }
        match out.last_mut() {
            Some(last) if last.from + last.len == from && last.place.on(last.len) == place => last.len += len,
            _ => out.push(Run { from, len, place, then: None }),
        }
    };
    let end = map.base + map.size;
    let mut at = map.base;
    for i in map.leaves_in(map.base, map.size) {
        let n = &map.nodes[i];
        if n.address > at {
            put(at - map.base, n.address - at, rest(at));
            at = n.address;
        }
        let mut from = n.address;
        for (len, place) in leaf(n) {
            let to = (from + len).min(end);
            if to > at {
                put(at - map.base, to - at, place.on(at - from));
                at = to;
            }
            from += len;
        }
    }
    if at < end {
        put(at - map.base, end - at, rest(at));
    }
    out
}

/// What a tag's bytes are read beside, with what that takes.
enum Other<'a> {
    Disc,
    Saved,
    Kept(&'a TagSnapshot),
    Tag(TagId),
}

fn beside(doc: &TagDoc, map: &ByteMap, copy: &Other<'_>) -> Beside {
    let Some(tag) = map.tag else { return Beside::default() };
    let other = match copy {
        Other::Tag(other) => Some(ByteMap::build(doc, *other)),
        _ => None,
    };
    let mut runs = if let Some(other) = &other {
        let paths = Paths::of(other);
        // Bytes with no fields to go by are set beside those at the same place.
        let plain = other.nodes.is_empty() || map.nodes.is_empty();
        let size = other.size;
        lay(
            map,
            |n| match n.kind {
                NodeKind::Payload => {
                    let (at, len) = paths.data.get(n.path.as_str()).copied().unwrap_or_default();
                    let len = len.min(n.len);
                    vec![(len, Place::At(at)), (n.len - len, Place::Gone)]
                }
                _ => {
                    let at = paths.entries.get(entry(n)).map_or(Place::Gone, |at| Place::At(at + (n.address - n.element)));
                    match n.field().map(|f| &f.kind) {
                        // Where a list is differs in every tag: how long it is can be compared.
                        Some(Kind::Block(_) | Kind::Data) if n.len > 4 => vec![(4, at), (n.len - 4, Place::Unsaid)],
                        _ => vec![(n.len, at)],
                    }
                }
            },
            |at| match at - map.base {
                off if plain && off < size => Place::At(other.base + off),
                _ => Place::Unsaid,
            },
        )
    } else {
        // An entry's fields come one after another.
        let mut last = None;
        lay(
            map,
            |n| {
                if n.kind == NodeKind::Payload {
                    return vec![(n.len, Place::At(n.address))];
                }
                let was = match last {
                    Some((of, was)) if of == n.element => was,
                    _ => match copy {
                        Other::Kept(snap) => snap.place(doc, n.element),
                        _ => doc.element_origin(tag, n.element).ok(),
                    },
                };
                last = Some((n.element, was));
                vec![(n.len, was.map_or(Place::Gone, |was| Place::At(was + (n.address - n.element))))]
            },
            Place::At,
        )
    };
    let read = |at: u32, len: u32| match copy {
        Other::Disc => doc.read_disc(tag, at, len),
        Other::Saved => doc.read_source(tag, at, len).map(<[u8]>::to_vec),
        Other::Kept(snap) => doc.read_kept(snap, at, len),
        Other::Tag(other) => doc.read(*other, at, len),
    };
    let now = doc.read(tag, map.base, map.size).unwrap_or_default();
    let mut differs: Vec<(u32, u32)> = Vec::new();
    let mut differ = |from: u32, len: u32| match differs.last_mut() {
        Some((at, n)) if *at + *n == from => *n += len,
        _ => differs.push((from, len)),
    };
    for r in &mut runs {
        if let Place::At(at) = r.place {
            r.then = read(at, r.len);
        }
        if r.then.is_none() && r.place != Place::Unsaid {
            differ(r.from, r.len);
        }
        let now = now.get(r.from as usize..).unwrap_or_default();
        for (from, len) in super::byte_map::diff_runs(now, r.then.as_deref().unwrap_or_default()) {
            differ(r.from + from, len);
        }
    }
    Beside { runs, differs }
}

/// The tag of `map` beside the saved one.
pub fn saved(doc: &TagDoc, map: &ByteMap) -> Beside {
    beside(doc, map, &Other::Saved)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The tag of `map` beside `against`; nothing when that is gone.
    pub fn bytes_beside(&self, map: &ByteMap, against: &Against) -> Beside {
        let doc = self.shown_tags();
        let copy = match against {
            Against::Disc => Other::Disc,
            Against::Saved => Other::Saved,
            #[cfg(feature = "native")]
            Against::Kept(name) => match map.tag.and_then(|tag| self.checkpoint_kept(tag, name)) {
                Some(snap) => Other::Kept(snap),
                None => return Beside::default(),
            },
            // The browser keeps no point of a tag.
            #[cfg(not(feature = "native"))]
            Against::Kept(_) => return Beside::default(),
            Against::Tag(other) => Other::Tag(*other),
        };
        beside(doc, map, &copy)
    }
}

#[cfg(test)]
#[path = "byte_place_tests.rs"]
mod tests;
