//! Which map a tag's raw data lives in, as the Tags tool says it. The count
//! of a tag's pointers by map is `crates/tools/tag-document`'s.
use map::TagId;

pub use ::tag_document::shared_refs::*;

use super::App;

impl App {
    /// The Tags tool's line on where tag `id`'s raw data lives, when any
    /// of it is in a shared map, for the document shown
    /// ([`App::shown_tags`]). Kept for the tag, the document and its
    /// revision, so drawing it every frame costs one walk.
    pub fn tag_shared_note(&self, id: TagId) -> Option<String> {
        let doc = self.shown_tags();
        // The browsed map's document and the open map's are told apart by
        // the map browsed.
        let key = (id, doc.rev(), self.browsing().map(str::to_owned));
        let mut cache = self.tag_homes.borrow_mut();
        if let Some((cid, crev, cmap, note)) = cache.as_ref()
            && (*cid, *crev, cmap.clone()) == key
        {
            return note.clone();
        }
        let note = raw_homes(doc, id).and_then(|h| h.note());
        *cache = Some((key.0, key.1, key.2, note.clone()));
        note
    }
}
