//! Which tag document a call is of: the open map's, or the one of the map
//! browsed in the Tags tool. The browser has one map open and answers these
//! itself (`app/browser/documents.rs`).

use super::{DraftNotes, TagsOf};
use crate::App;
use crate::app::tag_doc::TagDoc;

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The document the Tags tool shows and edits: the browsed map's while
    /// one is browsed, else the open map's.
    pub(crate) fn shown_of(&self) -> TagsOf {
        if self.tag_browse.is_some() { TagsOf::Browsed } else { TagsOf::Open }
    }

    /// `of`, the open map's when no map is browsed.
    pub(in crate::app) fn resolve_of(&self, of: TagsOf) -> TagsOf {
        if self.tag_browse.is_some() { of } else { TagsOf::Open }
    }

    /// Tag document `of`.
    pub(crate) fn tags_of(&self, of: TagsOf) -> &TagDoc {
        match (of, &self.tag_browse) {
            (TagsOf::Browsed, Some(b)) => &b.doc,
            _ => &self.tags,
        }
    }

    /// Tag document `of`, to change.
    pub(crate) fn tags_of_mut(&mut self, of: TagsOf) -> &mut TagDoc {
        match (of, &mut self.tag_browse) {
            (TagsOf::Browsed, Some(b)) => &mut b.doc,
            _ => &mut self.tags,
        }
    }

    pub(in crate::app) fn notes_of(&mut self, of: TagsOf) -> &mut DraftNotes {
        match (of, &mut self.tag_browse) {
            (TagsOf::Browsed, Some(b)) => &mut b.notes,
            _ => &mut self.edits.open,
        }
    }

    pub(in crate::app) fn notes_ref(&self, of: TagsOf) -> &DraftNotes {
        match (of, &self.tag_browse) {
            (TagsOf::Browsed, Some(b)) => &b.notes,
            _ => &self.edits.open,
        }
    }

    /// The map document `of` is of: the browsed map, else the session's.
    pub(crate) fn map_of(&self, of: TagsOf) -> Option<String> {
        match (of, &self.tag_browse) {
            (TagsOf::Browsed, Some(b)) => Some(b.map.clone()),
            _ => self.session.map_name().map(str::to_owned),
        }
    }
}
