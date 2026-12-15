//! Named checkpoints of a tag's draft (docs/apps/studio/editor-tags.md,
//! "The document"): Guerilla's Hold and Fetch with names. A checkpoint is
//! the tag's draft bytes that differ from Saved and its lists' element
//! origins (`TagDoc::snapshot`); **Restore** puts them back as one undo
//! step (`TagDoc::restore`). Checkpoints last while the map is open and
//! are named in the draft's recovery file (`app/edit_target.rs`).
use map::TagId;

use super::edit_lines;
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
        let c = Checkpoint { name: name.to_owned(), tag, tag_ref, at, changed: snap.changed(), snap };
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
