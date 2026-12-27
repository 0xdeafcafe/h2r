//! The `creatures` item (docs/tools/scenario-edit/creatures-document.md):
//! the flocks of a creatures document ([`content::creatures_doc`]) in place
//! of its map's scenario's own.
//!
//! It runs after the level document of its map, whose trigger volumes the
//! flocks' areas are. A map takes one creatures document.
use content::creatures_doc::{CreaturesDoc, FLOCK, FLOCKS, Flock, SINK, SOURCE, SUFFIX, at};
use map::build::{Block, Fixup, FixupKind};
use map::TagId;

use crate::build::{Cx, Failure};
use crate::builders::Job;
use crate::edits::parse_key;
use crate::level_item::{elements, put_array};

/// `scnr`: the trigger volumes.
const VOLUMES: (u32, u32) = (0x108, 0x44);

fn read(job: &Job<'_>) -> Result<CreaturesDoc, Failure> {
    if job.item.tag.is_some() {
        return Err("a creatures item adds no tag: drop `tag`".into());
    }
    if let Some(source) = job.item.source.as_deref()
        && !source.ends_with(SUFFIX)
    {
        return Err(Failure::from(format!(
            "a creatures item's source is a `*{SUFFIX}` document, not {source:?}"
        )));
    }
    let text = std::str::from_utf8(job.source).map_err(|e| format!("not text: {e}"))?;
    let doc = CreaturesDoc::parse(text)?;
    parse_key(&doc.scenario)?;
    for f in doc.flocks.iter().filter(|f| !f.creature.is_empty()) {
        parse_key(&f.creature)?;
    }
    if !job.item.maps.takes(&doc.map) {
        return Err(Failure::from(format!(
            "the creatures are for {}, which the item's maps do not take",
            doc.map
        )));
    }
    Ok(doc)
}

/// Whether the document reads, with no map to build it on.
pub fn check(job: &Job<'_>) -> Result<(), Failure> {
    read(job).map(drop)
}

/// Write the document's flocks into the map's scenario.
pub fn apply(cx: &mut Cx<'_>, job: &Job<'_>) -> Result<(), Failure> {
    let doc = read(job)?;
    let key = parse_key(&doc.scenario)?;
    let Some(id) = cx.find(&key) else {
        return Err(cx
            .refuse(format!(
                "the creatures are for {key}, which the map does not have"
            ))
            .into());
    };
    if let Some(by) = cx.state.creatures.get(&key).cloned() {
        return Err(cx
            .refuse(format!(
                "package {by:?} already has creatures for {key}: a map takes one creatures document"
            ))
            .into());
    }
    cx.touch(id)?;
    let mut scenario = cx.read_owned_block(id)?;
    cx.keep_base(id, &scenario);
    let find = |tag: &str| parse_key(tag).ok().and_then(|k| cx.find(&k));
    if let Err(why) = write(&mut scenario, &doc.flocks, &find) {
        return Err(cx.refuse(why).into());
    }
    cx.write_block(id, &key, scenario)?;
    let package = cx.package.to_owned();
    cx.state.creatures.insert(key, package);
    Ok(())
}

/// Make `flocks` the scenario's.
fn write(scenario: &mut Block, flocks: &[Flock], find: &dyn Fn(&str) -> Option<TagId>) -> Result<(), String> {
    let volumes = elements(scenario, VOLUMES.0, VOLUMES.1)?.len();
    let mut bytes = Vec::with_capacity(flocks.len() * FLOCK);
    let mut fixups = Vec::new();
    for f in flocks {
        if usize::try_from(f.area).is_ok_and(|a| a >= volumes) {
            return Err(format!(
                "the flock {} stays in trigger volume {}, and the map has {volumes}",
                f.name, f.area
            ));
        }
        let from = bytes.len() as u32;
        let mut fixup = |at: usize, kind: FixupKind| {
            fixups.push(Fixup {
                offset: from + at as u32,
                kind,
            });
        };
        let lists = [
            (at::SOURCES, SOURCE, f.sources.iter().flat_map(|s| s.numbers()).collect::<Vec<_>>()),
            (at::SINKS, SINK, f.sinks.iter().flat_map(|s| s.numbers()).collect()),
        ];
        for (at, stride, numbers) in lists {
            let list: Vec<u8> = numbers.iter().flat_map(|v| v.to_le_bytes()).collect();
            if !list.is_empty() {
                let count = (list.len() / stride) as u32;
                fixup(at, FixupKind::Block { count, child: Block::new(list) });
            }
        }
        let creature = match f.creature.as_str() {
            "" => TagId::NULL,
            tag => find(tag).ok_or_else(|| {
                format!("the flock {} is of {tag}, which the map does not have", f.name)
            })?,
        };
        fixup(at::CREATURE, FixupKind::TagRef(creature));
        if !f.name.is_empty() {
            fixup(at::NAME, FixupKind::StringId(f.name.clone()));
        }
        bytes.extend_from_slice(&f.element());
    }
    put_array(scenario, FLOCKS, flocks.len(), bytes, fixups);
    Ok(())
}

#[cfg(test)]
#[path = "creatures_item_tests.rs"]
mod tests;
