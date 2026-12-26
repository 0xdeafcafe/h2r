//! A graph in memory: the tag's own bytes, edited where they lie. A list
//! that grows goes to the end of the bytes and its old place is left, so
//! nothing else moves; an undo puts back exactly what was there.

use std::sync::Arc;

use tags::StringId;

use super::edit::{Edit, Host, Value, apply};
use super::schema::{GRAPH, Row, Store};
use super::{Graph, MOST, Source};

/// One undo step: the bytes it changed and the ends it added.
#[derive(Clone, Debug)]
struct Step {
    words: String,
    /// Offset, before and after.
    runs: Vec<(usize, Vec<u8>, Vec<u8>)>,
    tail: Vec<u8>,
    names: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct GraphDoc {
    bytes: Vec<u8>,
    /// The address of the first byte.
    base: u32,
    root: u32,
    source: Arc<[u8]>,
    strings: Arc<[Option<String>]>,
    /// Names the map lacks, after its own.
    names: Vec<String>,
    undo: Vec<Step>,
    redo: Vec<Step>,
    /// The searched lists whose entries were named in this edit, by the
    /// address of their count, the outer ones first.
    named: Vec<(u32, &'static Row)>,
}

impl GraphDoc {
    /// `bytes` from address `base` on, with the graph at `root` and the
    /// map's strings. Refused when the graph does not read.
    pub fn new(
        bytes: Vec<u8>,
        base: u32,
        root: u32,
        strings: Arc<[Option<String>]>,
    ) -> Result<Self, String> {
        let source: Arc<[u8]> = bytes.as_slice().into();
        let doc = Self {
            bytes,
            base,
            root,
            source,
            strings,
            names: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            named: Vec::new(),
        };
        doc.graph()?;
        Ok(doc)
    }

    pub fn graph(&self) -> Result<Graph, String> {
        Graph::read(self)
    }

    /// The tag's bytes as they stand, from the first address on. Longer
    /// than they came when a list grew.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The strings to add to the map's, in order.
    pub fn new_strings(&self) -> &[String] {
        &self.names
    }

    pub fn is_changed(&self) -> bool {
        self.bytes[..] != self.source[..]
    }

    /// Run `edits` as one undo step, all or none: what each did.
    pub fn edit(&mut self, edits: &[Edit]) -> Result<Vec<String>, String> {
        let (before, names) = (self.bytes.clone(), self.names.len());
        let done = apply(self, edits);
        self.named.clear();
        let done = match done {
            Ok(done) => done,
            Err(e) => {
                self.bytes = before;
                self.names.truncate(names);
                return Err(e);
            }
        };
        if self.bytes == before {
            self.names.truncate(names);
            return Ok(done);
        }
        self.undo.push(Step {
            words: if done.len() == 1 {
                done[0].clone()
            } else {
                format!("{} graph edits", done.len())
            },
            runs: runs(&before, &self.bytes),
            tail: self.bytes[before.len()..].to_vec(),
            names: self.names[names..].to_vec(),
        });
        self.redo.clear();
        Ok(done)
    }

    /// Undo the last step: its words.
    pub fn undo(&mut self) -> Option<String> {
        let step = self.undo.pop()?;
        self.bytes.truncate(self.bytes.len() - step.tail.len());
        self.names.truncate(self.names.len() - step.names.len());
        for (at, before, _) in &step.runs {
            self.bytes[*at..at + before.len()].copy_from_slice(before);
        }
        let words = step.words.clone();
        self.redo.push(step);
        Some(words)
    }

    pub fn redo(&mut self) -> Option<String> {
        let step = self.redo.pop()?;
        for (at, _, after) in &step.runs {
            self.bytes[*at..at + after.len()].copy_from_slice(after);
        }
        self.bytes.extend_from_slice(&step.tail);
        self.names.extend_from_slice(&step.names);
        let words = step.words.clone();
        self.undo.push(step);
        Some(words)
    }

    fn offset(&self, at: u32, len: u32) -> Result<usize, String> {
        let from = at.checked_sub(self.base).map(|o| o as usize);
        from.filter(|o| {
            o.checked_add(len as usize)
                .is_some_and(|end| end <= self.bytes.len())
        })
        .ok_or_else(|| format!("{at:#x} is outside the tag"))
    }

    fn slice(&self, at: u32, len: u32) -> Result<&[u8], String> {
        let o = self.offset(at, len)?;
        Ok(&self.bytes[o..o + len as usize])
    }

    fn put(&mut self, at: u32, bytes: &[u8]) -> Result<(), String> {
        let o = self.offset(at, bytes.len() as u32)?;
        self.bytes[o..o + bytes.len()].copy_from_slice(bytes);
        Ok(())
    }

    fn word(&self, at: u32) -> Result<u32, String> {
        self.slice(at, 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// A list's count and its first entry's address.
    fn pair(&self, at: u32) -> Result<(u32, u32), String> {
        let (count, first) = (self.word(at)?, self.word(at + 4)?);
        if count > MOST {
            return Err(format!("the list at {at:#x} is not one"));
        }
        Ok((count, first))
    }

    /// The entry `path` goes into, and the step after its last number (a
    /// field or a list of that entry).
    fn walk<'p>(&self, path: &'p str) -> Result<(u32, &'static Row, &'p str), String> {
        let (mut at, mut row) = (self.root, &GRAPH);
        let mut steps = path.split('.').peekable();
        while let Some(step) = steps.next() {
            let numbered = step.strip_suffix(']').and_then(|s| s.split_once('['));
            let Some((name, i)) = numbered else {
                return if steps.peek().is_none() {
                    Ok((at, row, step))
                } else {
                    Err(format!("{path}: {step} needs a number"))
                };
            };
            let list = row.list(name)?;
            let (count, first) = self.pair(at + list.at)?;
            let i = i
                .parse::<u32>()
                .ok()
                .filter(|i| *i < count)
                .ok_or_else(|| format!("{path}: no entry {i} of {count}"))?;
            (at, row) = (first + i * list.size, list);
        }
        Err(format!("{path}: name a field or a list"))
    }

    /// The address of a list's count, and its row.
    fn list_at(&self, path: &str) -> Result<(u32, &'static Row), String> {
        let (at, row, name) = self.walk(path)?;
        let list = row.list(name)?;
        Ok((at + list.at, list))
    }

    /// `bytes` at a new place, past everything there is.
    fn place(&mut self, bytes: &[u8]) -> Result<u32, String> {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
        let at = u32::try_from(self.bytes.len())
            .ok()
            .and_then(|n| self.base.checked_add(n));
        self.bytes.extend_from_slice(bytes);
        at.ok_or_else(|| "the graph is too large".to_owned())
    }

    /// One more entry, `entry`, on the list whose count is at `pair`.
    fn push(&mut self, pair: u32, row: &Row, entry: &[u8]) -> Result<u32, String> {
        let (count, first) = self.pair(pair)?;
        if count == MOST {
            return Err(format!("{} is full", row.name));
        }
        let mut entries = if count == 0 {
            Vec::new()
        } else {
            self.slice(first, count * row.size)?.to_vec()
        };
        entries.extend_from_slice(entry);
        let at = self.place(&entries)?;
        self.put(pair, &(count + 1).to_le_bytes())?;
        self.put(pair + 4, &at.to_le_bytes())?;
        Ok(count)
    }

    /// `entry` with every list in it copied to a place of its own.
    fn deep(&mut self, row: &'static Row, mut entry: Vec<u8>) -> Result<Vec<u8>, String> {
        for list in row.lists {
            let at = list.at as usize;
            let word = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            let (count, first) = (word(&entry[at..]), word(&entry[at + 4..]));
            if count == 0 {
                continue;
            }
            if count > MOST {
                return Err(format!("the {} list is not one", list.name));
            }
            let entries = self.slice(first, count * list.size)?.to_vec();
            let mut copy = Vec::with_capacity(entries.len());
            for e in entries.chunks_exact(list.size as usize) {
                copy.extend(self.deep(list, e.to_vec())?);
            }
            let to = self.place(&copy)?;
            entry[at + 4..at + 8].copy_from_slice(&to.to_le_bytes());
        }
        Ok(entry)
    }

    /// The string ID of `text`, added when the map lacks it.
    fn id(&mut self, text: &str) -> Result<u32, String> {
        let known = self.strings.iter().position(|s| s.as_deref() == Some(text));
        let i = known.or_else(|| {
            self.names
                .iter()
                .position(|s| s == text)
                .map(|i| self.strings.len() + i)
        });
        let i = match i {
            Some(i) => i,
            None => {
                self.names.push(text.to_owned());
                self.strings.len() + self.names.len() - 1
            }
        };
        match (u8::try_from(text.len()), u32::try_from(i)) {
            (Ok(len), Ok(i)) if len < 0x80 && i < 1 << 24 => Ok(u32::from(len) << 24 | i),
            _ => Err(format!("{text:?} is too long for a name")),
        }
    }
}

impl Source for GraphDoc {
    fn root(&self) -> u32 {
        self.root
    }

    fn read(&self, at: u32, len: u32) -> Option<Vec<u8>> {
        self.slice(at, len).ok().map(<[u8]>::to_vec)
    }

    fn text(&self, id: u32) -> Option<String> {
        let i = (id & 0xff_ffff) as usize;
        if i >= self.strings.len() {
            return self.names.get(i - self.strings.len()).cloned();
        }
        StringId(id)
            .resolve(&self.strings)
            .ok()
            .flatten()
            .map(str::to_owned)
    }
}

impl Host for GraphDoc {
    fn set(&mut self, path: &str, value: Value<'_>) -> Result<(), String> {
        let (at, row, name) = self.walk(path)?;
        let (field, store) = row.field(name)?;
        let bad = || format!("{path} does not take {value:?}");
        let bytes = match (store, value) {
            (Store::Name, Value::Name(text)) => self.id(text)?.to_le_bytes().to_vec(),
            (Store::Half, Value::Int(n)) => {
                i16::try_from(n).map_err(|_| bad())?.to_le_bytes().to_vec()
            }
            // A byte holds -1 as well as 255.
            (Store::Byte, Value::Int(n)) if (-128..256).contains(&n) => vec![n as u8],
            _ => return Err(bad()),
        };
        self.put(at + field, &bytes)?;
        if store == Store::Name
            && field == 0
            && row.by_name
            && let Some((list, _)) = path.rsplit_once('[')
        {
            let (pair, row) = self.list_at(list)?;
            self.named.push((pair, row));
        }
        Ok(())
    }

    fn add(&mut self, path: &str) -> Result<u32, String> {
        let (pair, row) = self.list_at(path)?;
        self.push(pair, row, &vec![0; row.size as usize])
    }

    fn copy(&mut self, path: &str, index: u32) -> Result<u32, String> {
        let (pair, row) = self.list_at(path)?;
        let (count, first) = self.pair(pair)?;
        if index >= count {
            return Err(format!("{path}: no entry {index} of {count}"));
        }
        let entry = self.slice(first + index * row.size, row.size)?.to_vec();
        let entry = self.deep(row, entry)?;
        self.push(pair, row, &entry)
    }

    fn remove(&mut self, path: &str, index: u32) -> Result<(), String> {
        let (pair, row) = self.list_at(path)?;
        let (count, first) = self.pair(pair)?;
        if index >= count {
            return Err(format!("{path}: no entry {index} of {count}"));
        }
        let mut entries = self.slice(first, count * row.size)?.to_vec();
        let (from, size) = ((index * row.size) as usize, row.size as usize);
        entries.drain(from..from + size);
        entries.resize(entries.len() + size, 0);
        self.put(first, &entries)?;
        self.put(pair, &(count - 1).to_le_bytes())
    }

    /// The lists whose entries were named go back in the game's order, the
    /// inner ones first: an outer one's move takes them with it.
    fn settle(&mut self) -> Result<(), String> {
        while let Some((pair, row)) = self.named.pop() {
            let (count, first) = self.pair(pair)?;
            let entries = self.slice(first, count * row.size)?;
            let mut rows: Vec<&[u8]> = entries.chunks_exact(row.size as usize).collect();
            // By the signed string ID, as the game's search compares them.
            rows.sort_by_key(|r| i32::from_le_bytes([r[0], r[1], r[2], r[3]]));
            let sorted = rows.concat();
            self.put(first, &sorted)?;
        }
        Ok(())
    }
}

/// Where `after` differs from `before` over `before`'s length: offset, old
/// and new bytes, with a few equal ones kept inside a run.
fn runs(before: &[u8], after: &[u8]) -> Vec<(usize, Vec<u8>, Vec<u8>)> {
    const NEAR: usize = 16;
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for i in (0..before.len()).filter(|&i| before[i] != after[i]) {
        match spans.last_mut() {
            Some((_, end)) if i <= *end + NEAR => *end = i + 1,
            _ => spans.push((i, i + 1)),
        }
    }
    spans
        .into_iter()
        .map(|(a, b)| (a, before[a..b].to_vec(), after[a..b].to_vec()))
        .collect()
}
