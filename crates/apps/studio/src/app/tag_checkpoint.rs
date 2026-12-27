//! Named checkpoints of a tag's draft (docs/apps/studio/editor-tags.md,
//! "The document"): Guerilla's Hold and Fetch with names. A checkpoint is
//! the tag's draft bytes that differ from Saved and its lists' element
//! origins (`TagDoc::snapshot`); **Restore** puts them back as one undo
//! step (`TagDoc::restore`). Checkpoints last while the map is open and
//! are named in the draft's recovery file (`app/edit_target.rs`).
use map::TagId;
use serde_json::Value;

use super::edit_lines;
use super::field_addr::FieldPath;
use super::tag_doc::TagSnapshot;
use crate::App;

/// One checkpoint.
#[derive(Clone, Debug)]
pub struct Checkpoint {
    pub name: String,
    pub tag: TagId,
    /// `<group>:<path>`.
    pub tag_ref: String,
    /// When it was taken, in Unix seconds.
    pub at: u64,
    /// The draft's changed bytes of the tag then.
    pub changed: usize,
    snap: TagSnapshot,
    /// What the draft changed then: the field, its saved value and the
    /// draft's.
    fields: Vec<(FieldPath, Value, Value)>,
}

/// A field that a checkpoint has another value of than the draft.
#[derive(Clone, Debug, PartialEq)]
pub struct Differs {
    pub path: FieldPath,
    pub then: Value,
    pub now: Value,
}

/// What the draft changes of `tag`: the field, saved and draft.
fn changed(doc: &super::tag_doc::TagDoc, tag: TagId) -> Vec<(FieldPath, Value, Value)> {
    edit_lines::of_one(doc, tag).items.into_iter().map(|i| (i.addr.path, i.saved, i.draft)).collect()
}

/// The fields that differ between two drafts of one saved tag, each a
/// list of what it changes: `then`'s, then those only `now` changes.
fn differ(then: &[(FieldPath, Value, Value)], now: &[(FieldPath, Value, Value)]) -> Vec<Differs> {
    let of = |list: &[(FieldPath, Value, Value)], path: &FieldPath| list.iter().find(|(p, ..)| p == path).map(|(_, _, v)| v.clone());
    let kept = then.iter().map(|(path, saved, was)| Differs {
        path: path.clone(),
        then: was.clone(),
        now: of(now, path).unwrap_or_else(|| saved.clone()),
    });
    let since = now.iter().filter(|(path, ..)| of(then, path).is_none()).map(|(path, saved, is)| Differs {
        path: path.clone(),
        then: saved.clone(),
        now: is.clone(),
    });
    kept.chain(since).filter(|d| d.then != d.now).collect()
}

/// The open map's checkpoints, oldest first.
#[derive(Clone, Debug, Default)]
pub struct Checkpoints {
    /// The tag document they are for (`TagDoc::for_rev`).
    rev: Option<u64>,
    list: Vec<Checkpoint>,
}

impl Checkpoints {
    fn for_rev(&mut self, rev: Option<u64>) -> &mut Vec<Checkpoint> {
        if self.rev != rev {
            self.rev = rev;
            self.list.clear();
        }
        &mut self.list
    }
}

impl App {
    /// The open map's checkpoints, oldest first.
    pub fn checkpoints(&self) -> &[Checkpoint] {
        let c = &self.edits.checkpoints;
        if c.rev == self.tags.for_rev { &c.list } else { &[] }
    }

    /// The fields of `tag` that its checkpoint `name` has another value of
    /// than its draft.
    pub fn checkpoint_differs(&self, tag: TagId, name: &str) -> Vec<Differs> {
        let Some(c) = self.checkpoints().iter().find(|c| c.tag == tag && c.name == name) else { return Vec::new() };
        differ(&c.fields, &changed(&self.tags, tag))
    }

    /// The `len` bytes at `address` of `tag` as its checkpoint `name` has
    /// them.
    pub fn checkpoint_bytes(&self, tag: TagId, name: &str, address: u32, len: u32) -> Option<Vec<u8>> {
        let c = self.checkpoints().iter().find(|c| c.tag == tag && c.name == name)?;
        let mut out = self.tags.read_source(tag, address, len)?.to_vec();
        for (at, byte) in c.snap.bytes.range(address..address.checked_add(len)?) {
            out[(at - address) as usize] = *byte;
        }
        Some(out)
    }

    /// Take a checkpoint of `tag`'s draft named `name` (a name taken
    /// already is that checkpoint taken again).
    pub fn checkpoint_add(&mut self, tag: TagId, name: &str) -> Result<Checkpoint, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("a checkpoint needs a name".into());
        }
        let tag_ref = edit_lines::tag_ref(&self.tags, tag).ok_or("the tag has no path in this map")?;
        let snap = self.tags.snapshot(tag).ok_or("no such tag in the open map")?;
        let at = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let c = Checkpoint { name: name.to_owned(), tag, tag_ref, at, changed: snap.changed(), snap, fields: changed(&self.tags, tag) };
        let rev = self.tags.for_rev;
        let list = self.edits.checkpoints.for_rev(rev);
        list.retain(|x| !(x.tag == tag && x.name == c.name));
        list.push(c.clone());
        self.sync_edit_lines();
        Ok(c)
    }

    /// Put `tag`'s draft back to checkpoint `name`: one undo step. Answers
    /// whether anything changed.
    pub fn checkpoint_restore(&mut self, tag: TagId, name: &str) -> Result<bool, String> {
        let snap = self
            .checkpoints()
            .iter()
            .find(|c| c.tag == tag && c.name == name)
            .map(|c| c.snap.clone())
            .ok_or_else(|| format!("no checkpoint {name:?} of this tag"))?;
        let changed = self.tags.restore(&snap, &format!("restore checkpoint {name}"))?;
        if changed {
            self.push_tag_patches();
        }
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_field_differs_from_a_checkpoint_whichever_of_the_two_changed_it() {
        let line = |path: &str, saved: Value, draft: Value| (FieldPath::new(path), saved, draft);
        let then = [line("speed", json!(1), json!(2)), line("mode", json!("a"), json!("b")), line("same", json!(3), json!(4))];
        let now = [line("speed", json!(1), json!(5)), line("same", json!(3), json!(4)), line("late", json!(7), json!(8))];
        let differs = |path: &str, then: Value, now: Value| Differs { path: FieldPath::new(path), then, now };
        assert_eq!(
            differ(&then, &now),
            [differs("speed", json!(2), json!(5)), differs("mode", json!("b"), json!("a")), differs("late", json!(7), json!(8))]
        );
        assert!(differ(&then, &then).is_empty());
    }
}
