//! The search of a level's values for Studio in the browser
//! (docs/apps/studio-web/web-editor.md, "Every level's values"): what
//! `h2studio` does on a thread, a level at a time, the page does in a worker.
//! The level's tag document is made, looked through and dropped again.

use std::io::{Read, Seek};
use std::sync::atomic::AtomicBool;

use serde::Deserialize;
use tag_document::TagDoc;
use tag_document::values::{self, Results};
use tags::registry::Registry;

/// What to look for in a level.
#[derive(Clone, Debug, Deserialize)]
pub struct Ask {
    /// What the level goes by, which `in:` of the words asks for.
    pub map: String,
    pub query: String,
    /// Any of the words, not each.
    #[serde(default)]
    pub any: bool,
    /// How many more are taken.
    pub room: usize,
    /// Only the tags that lie in a structure's own bytes, which Studio is not
    /// sent: it looks through the rest of the level it has open itself, as
    /// they are changed.
    #[serde(default)]
    pub structures: bool,
}

/// The values of `map` that match.
pub fn find<R: Read + Seek>(map: &mut map::Map<R>, ask: &Ask, registry: &'static Registry) -> Result<Results, String> {
    let query = values::parse(&ask.query, ask.any, ask.room)?;
    let mut doc = TagDoc::new(registry);
    doc.load(map).map_err(|e| e.to_string())?;
    let mut found = Results::default();
    let stop = AtomicBool::new(false);
    let mut look = |tags| values::scan_tags(&mut found, &ask.map, &doc, &query, ask.any, ask.room, &stop, tags);
    if ask.structures {
        for i in doc.tags().iter().enumerate().filter(|(_, t)| t.bsp.is_some()).map(|(i, _)| i) {
            look(i..i + 1);
        }
    } else {
        look(0..doc.tags().len());
    }
    Ok(found)
}

/// [`find`] in the map as `h2w_doc_open` names it, `ask` being an [`Ask`] in
/// JSON. Answers [`Results::json`].
///
/// # Safety
/// Each pointer and length is from `h2w_alloc`, or the length is 0.
#[cfg(all(target_arch = "wasm32", feature = "module"))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn h2w_values_find(handle: u32, path_ptr: *const u8, path_len: u32, ask_ptr: *const u8, ask_len: u32) -> u32 {
    // SAFETY: the caller's contract.
    let (path, ask) = unsafe { (super::editor::path_arg(path_ptr, path_len), super::editor::path_arg(ask_ptr, ask_len)) };
    super::answer((|| {
        let ask: Ask = serde_json::from_str(&ask).map_err(|e| e.to_string())?;
        let mut map = super::editor::page_map(handle, &path)?;
        find(&mut map, &ask, super::registry()).map(|found| found.json())
    })())
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::build::{Block, TagPayload, TagSet};
    use std::io::Cursor;

    /// Looks in a level whose one tag is called Overlay.
    fn found(query: &str, room: usize, structures: bool) -> Result<Results, String> {
        let group = map::FourCC(*b"demo");
        let schema = tags::schema::Schema::parse("group demo 0xc align 4\n").unwrap();
        let mut defs = tags::defs::Defs::default();
        defs.parse_into("test", "group demo 0xc title=\"Display\"\n  0x0 string key\n  0x4 char[8] name\n").unwrap();
        let mut set = TagSet::new(map::CacheType::Multiplayer, "test", "test");
        set.add_group(group, None, None);
        let mut block = Block::zeroed(12);
        block.bytes[4..11].copy_from_slice(b"Overlay");
        set.add_tag(group, "ui\\pause", TagPayload::Built(block)).unwrap();
        let mut map = map::Map::from_reader(Cursor::new(set.build().unwrap().0)).unwrap();
        let ask = Ask { map: "test".into(), query: query.into(), any: false, room, structures };
        find(&mut map, &ask, Box::leak(Box::new(Registry::build(&schema, &defs))))
    }

    #[test]
    fn a_level_is_read_and_looked_through() {
        let hits = found("overlay in:test", 10, false).unwrap().hits;
        assert_eq!(hits.iter().map(|h| (&h.map[..], &h.field[..], &h.display[..])).collect::<Vec<_>>(), [("test", "name", "Overlay")]);
        assert!(found("overlay", 10, true).unwrap().hits.is_empty(), "no tag of it lies in a structure");
        assert!(found("nothing", 10, false).unwrap().hits.is_empty());
        assert!(found("in:test", 10, false).is_err(), "a level alone is no value");
        assert!(found("overlay", 0, false).is_err());
    }
}
