//! The recordings of a level document
//! (docs/tools/scenario-edit/level-document.md, "The recordings"): what the
//! author changed of the map's own.
//!
//! [`said`] says it of the editor's entries and [`laid`] makes them again,
//! for the editor that opens the level. The build of a package writes the
//! same ones into the map ([`write`]).
use std::io::{Read, Seek};

use content::level_doc::recordings::{BLOCK, Recording, RecordingsDoc};
use content::script_names::text32;
use hs::recording::{Block, ELEMENT, MAX_STREAM, Recorded};
pub use hs::recording_edit::BlockChanges;
use hs::recording_edit::{Entry, PAIR, TICKS, changes, entries};
use map::build::{self, Fixup, FixupKind};

use crate::level_item::{elements, put_array};

/// Where an element has its stream's version and its unit control's.
const VERSION: usize = 0x20;
const CONTROL: usize = 0x22;
/// The bytes of an element's name.
const NAME: usize = 32;
/// Where the scenario's root has the block.
const ROOT: u32 = BLOCK.0;

fn recording(r: &Recorded) -> Recording {
    Recording {
        name: r.name.clone(),
        version: r.version,
        control_version: r.control_version,
        ticks: r.ticks,
        stream: r.stream.clone(),
    }
}

fn own(source: &Block) -> Vec<Recording> {
    source.rows.iter().map(recording).collect()
}

/// `element` with what it says of `r`: all but where its stream is.
fn put(element: &mut [u8], r: &Recording) {
    element[..NAME].fill(0);
    element[..r.name.len()].copy_from_slice(r.name.as_bytes());
    (element[VERSION], element[CONTROL]) = (r.version, r.control_version);
    element[TICKS..TICKS + 2].copy_from_slice(&r.ticks.to_le_bytes());
}

fn fits(r: &Recording) -> Result<(), String> {
    match r.stream.len() {
        n if n > MAX_STREAM => Err(format!("recording {}: {n} bytes is past the {MAX_STREAM} one holds", r.name)),
        _ => Ok(()),
    }
}

/// What took the map's recordings `source` to `now`; none when nothing did.
pub fn said(source: &Block, now: &[Entry]) -> Result<Option<RecordingsDoc>, String> {
    let now: Vec<_> = now.iter().map(|e| (e.at as u32, recording(&e.recorded()))).collect();
    RecordingsDoc::of(&own(source), &now)
}

/// The map's recordings `source` as `doc` has them.
pub fn laid(source: &Block, doc: &RecordingsDoc) -> Result<Vec<Entry>, String> {
    let was = own(source);
    doc.check_source(&was)?;
    let from = entries(source);
    let mut out = Vec::new();
    for (at, r) in doc.apply(&was)? {
        fits(&r)?;
        let mut e = from[at as usize].clone();
        if r != was[at as usize] {
            let ticks = e.element[TICKS..TICKS + 2].to_vec();
            put(&mut e.element, &r);
            // The entry has them beside its element, which stays the map's.
            e.element[TICKS..TICKS + 2].copy_from_slice(&ticks);
        }
        (e.ticks, e.stream) = (r.ticks, r.stream);
        out.push(e);
    }
    Ok(out)
}

/// What a save of `map` writes for `doc`: how an editor that opens the map
/// lays the package's recordings over it.
pub fn lay<R: Read + Seek>(map: &mut map::Map<R>, doc: &RecordingsDoc) -> Result<BlockChanges, String> {
    let read = |e: hs::Error| format!("the map's recordings do not read: {e}");
    let source = hs::recording::read_block(map).map_err(read)?;
    changes(&source, &laid(&source, doc)?)
}

/// The recordings of the scenario `root`, each with its element.
fn of(root: &build::Block) -> Result<Vec<(Vec<u8>, Recording)>, String> {
    let row = |(bytes, fixups): (Vec<u8>, Vec<Fixup>)| {
        let stream = match fixups.into_iter().find(|f| f.offset == PAIR as u32).map(|f| f.kind) {
            Some(FixupKind::Block { child, .. } | FixupKind::Data(child)) => child.bytes,
            Some(_) => return Err("a recording's stream is no array of its own".to_owned()),
            None => Vec::new(),
        };
        let end = bytes[..NAME].iter().position(|&b| b == 0).unwrap_or(NAME);
        let name = std::str::from_utf8(&bytes[..end]).map_err(|_| "a recording's name is not text")?;
        let r = Recording {
            name: name.to_owned(),
            version: bytes[VERSION],
            control_version: bytes[CONTROL],
            ticks: i16::from_le_bytes([bytes[TICKS], bytes[TICKS + 1]]),
            stream,
        };
        Ok((bytes, r))
    };
    elements(root, ROOT, ELEMENT as u32)?.into_iter().map(row).collect()
}

/// What the scenario `root` calls its recordings, by their place.
pub(crate) fn names(root: &build::Block) -> Result<Vec<String>, String> {
    let rows = elements(root, ROOT, ELEMENT as u32)?;
    Ok(rows.iter().map(|(bytes, _)| text32(bytes).to_owned()).collect())
}

/// Make the recordings of `root` those `doc` says; `base` is the map as
/// shipped.
pub(crate) fn write(base: &build::Block, root: &mut build::Block, doc: &RecordingsDoc) -> Result<(), String> {
    let shipped: Vec<_> = of(base)?.into_iter().map(|(_, r)| r).collect();
    doc.check_source(&shipped)?;
    let (elements, was): (Vec<_>, Vec<_>) = of(root)?.into_iter().unzip();
    let now = doc.apply(&was)?;
    let (mut bytes, mut fixups) = (Vec::with_capacity(now.len() * ELEMENT), Vec::new());
    for (i, (at, r)) in now.iter().enumerate() {
        fits(r)?;
        let mut element = elements[*at as usize].clone();
        put(&mut element, r);
        element[PAIR..].fill(0);
        bytes.extend_from_slice(&element);
        if !r.stream.is_empty() {
            fixups.push(Fixup {
                offset: (i * ELEMENT + PAIR) as u32,
                kind: FixupKind::Block { count: r.stream.len() as u32, child: build::Block::new(r.stream.clone()) },
            });
        }
    }
    put_array(root, ROOT, now.len(), bytes, fixups);
    Ok(())
}

#[cfg(test)]
#[path = "level_recordings_tests.rs"]
mod tests;
