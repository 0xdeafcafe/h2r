//! Shared data at the row (docs/apps/studio/editor-tags.md, "The
//! document"): a write into a block or data the map stores once for
//! several tags is refused (`tag_doc::SHARED_PREFIX`) until the tab
//! answers **Edit both**, once. The refused edit is held here with the
//! other tags' names, so the page can ask (`ui/tags/receipt.rs`), or the
//! side panel's inspector beside the World (`ui/inspector.rs`), and run
//! it on the answer; the refusal is still logged, so an API call that
//! meets it is refused as before. Any other refusal of an edit is kept by
//! the tag it named ([`App::tag_refusal`]) for the inspector to say inline.
use map::TagId;

use super::tag_doc::{SHARED_PREFIX, TagAction};
use crate::App;

/// The question a refused write into shared data asks the tab.
#[derive(Clone, Debug, PartialEq)]
pub struct SharedAsk {
    /// The tag whose tab made the edit.
    pub tag: TagId,
    /// The other tags that hold the bytes, by name.
    pub others: Vec<String>,
    /// The edit, run again on **Edit both**.
    pub action: TagAction,
    /// The document it is of: the open map's or a browsed map's.
    pub of: super::edit_target::TagsOf,
}

/// The tag a tag edit writes, when it names one.
pub(crate) fn action_tag(a: &TagAction) -> Option<TagId> {
    match a {
        TagAction::Write(w) => Some(w.tag),
        TagAction::WriteMany(many) => many.writes.first().map(|(tag, _, _)| *tag),
        TagAction::SetPhysicsShape { tag, .. }
        | TagAction::Block { tag, .. }
        | TagAction::SetString { tag, .. }
        | TagAction::ResizeData { tag, .. } => Some(*tag),
        TagAction::Select(_) | TagAction::Seal => None,
    }
}

/// The other tags a shared refusal names: `shared: 0x… is in data this
/// tag shares with a, b: an edit here …`.
pub fn others_named(why: &str) -> Vec<String> {
    let Some(rest) = why.strip_prefix(SHARED_PREFIX) else {
        return Vec::new();
    };
    let Some((_, names)) = rest.split_once("shares with ") else {
        return Vec::new();
    };
    let names = names.split_once(": ").map_or(names, |(n, _)| n);
    names.split(", ").map(str::trim).filter(|n| !n.is_empty()).map(str::to_owned).collect()
}

impl App {
    /// Hold `action`, which `why` refused as a write into shared data, for
    /// the tab to answer. Whether it was such a refusal.
    pub(crate) fn hold_shared(&mut self, of: super::edit_target::TagsOf, action: &TagAction, why: &str) -> bool {
        if !why.starts_with(SHARED_PREFIX) {
            return false;
        }
        let Some(tag) = action_tag(action) else {
            return false;
        };
        self.edits.shared_ask = Some(SharedAsk { tag, others: others_named(why), action: action.clone(), of });
        true
    }

    /// The question waiting for the tab of `tag`, if any.
    pub fn shared_ask(&self, tag: TagId) -> Option<&SharedAsk> {
        self.edits.shared_ask.as_ref().filter(|a| a.tag == tag)
    }

    /// Why the last edit to `tag` was not made, when it was refused for
    /// anything but shared data (that one asks, [`Self::shared_ask`]).
    pub fn tag_refusal(&self, tag: TagId) -> Option<&str> {
        self.edits.refused.as_ref().filter(|(t, _)| *t == tag).map(|(_, why)| why.as_str())
    }

    /// Keep how an edit to `tag` ended: a refusal (not a shared ask) is
    /// kept for its tag, a made edit clears its tag's.
    pub(crate) fn note_tag_edit(&mut self, tag: Option<TagId>, refused: Option<&str>) {
        let Some(tag) = tag else { return };
        match refused {
            Some(why) if !why.starts_with(SHARED_PREFIX) => self.edits.refused = Some((tag, why.to_owned())),
            _ => {
                if self.edits.refused.as_ref().is_some_and(|(t, _)| *t == tag) {
                    self.edits.refused = None;
                }
            }
        }
    }

    /// Answer the question: **Edit both** remembers the answer for the tab
    /// (`TagDoc::allow_shared`) and makes the held edit; else it is
    /// dropped, and the next edit there asks again.
    pub fn answer_shared(&mut self, both: bool) {
        let Some(ask) = self.edits.shared_ask.take() else {
            return;
        };
        if both {
            self.tags_of_mut(ask.of).allow_shared(ask.tag);
            self.run_tag_on(ask.of, ask.action);
        }
    }

    /// Open Export map... for what Save left that no package can hold
    /// (the receipt's **Export map…**).
    pub fn ask_export(&mut self) {
        self.offer_export();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_refusal_names_the_other_tags() {
        let why = format!(
            "{SHARED_PREFIX} 0x1234 is in data this tag shares with objects\\a\\banshee_oil_cab, objects\\b\\x: an edit here changes them too. Answer Edit both"
        );
        assert_eq!(others_named(&why), ["objects\\a\\banshee_oil_cab", "objects\\b\\x"]);
        assert!(others_named("the block is full").is_empty());
    }
}
