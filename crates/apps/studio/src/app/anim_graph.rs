//! An animation graph's edits on the tags the Tags tool shows
//! (docs/tools/anim-edit/animation-documents.md, "The graph"): the open
//! map's `jmad` tag as an [`anim_edit::graph::Host`], through the tag
//! document, so a batch is one undo step and saves as any field edit does.

use anim_edit::graph::{self, Edit, Graph, Host, Source, Value};
use map::{FourCC, TagId};
use serde_json::json;

use super::tag_structure::{self, Command, Op};
use super::{App, BlockOp, tag_api};

struct TagHost<'a> {
    app: &'a mut App,
    tag: TagId,
    root: u32,
}

/// The graph as the draft has it, for a read: no edit gate.
struct TagSource<'a> {
    app: &'a App,
    tag: TagId,
    root: u32,
}

impl Source for TagSource<'_> {
    fn root(&self) -> u32 {
        self.root
    }

    fn read(&self, at: u32, len: u32) -> Option<Vec<u8>> {
        self.app.shown_tags().read(self.tag, at, len)
    }

    fn text(&self, id: u32) -> Option<String> {
        self.app.shown_tags().string(id).map(str::to_owned)
    }
}

impl TagHost<'_> {
    fn source(&self) -> TagSource<'_> {
        TagSource {
            app: self.app,
            tag: self.tag,
            root: self.root,
        }
    }

    fn run(&mut self, path: &str, op: BlockOp) -> Result<Option<u32>, String> {
        let cmd = Command {
            tag: self.tag,
            path: path.to_owned(),
            op: Op::Block(op),
        };
        tag_structure::run(self.app.shown_tags_mut(), &cmd)
            .map(|o| o.index)
            .map_err(|e| format!("{path}: {e}"))
    }
}

impl Source for TagHost<'_> {
    fn root(&self) -> u32 {
        self.root
    }

    fn read(&self, at: u32, len: u32) -> Option<Vec<u8>> {
        self.source().read(at, len)
    }

    fn text(&self, id: u32) -> Option<String> {
        self.source().text(id)
    }
}

/// A list the game searches is put in order by `tag_structure::run` as an
/// entry is made, and by `App::tag_step` once every name is written, so
/// `settle` has nothing to do.
impl Host for TagHost<'_> {
    fn set(&mut self, path: &str, value: Value<'_>) -> Result<(), String> {
        let value = match value {
            Value::Int(n) => json!(n),
            Value::Name(s) => json!(s),
        };
        let action = tag_api::set_field(self.app.shown_tags(), self.tag, path, &value)?;
        self.app.tag_edit(action)
    }

    fn add(&mut self, path: &str) -> Result<u32, String> {
        self.run(path, BlockOp::Add)?
            .ok_or_else(|| format!("{path}: nothing was added"))
    }

    fn copy(&mut self, path: &str, index: u32) -> Result<u32, String> {
        self.run(path, BlockOp::Duplicate(index))?
            .ok_or_else(|| format!("{path}: nothing was copied"))
    }

    fn remove(&mut self, path: &str, index: u32) -> Result<(), String> {
        self.run(path, BlockOp::Remove(index)).map(|_| ())
    }
}

impl App {
    /// The address of `tag`'s graph, when it is one and is here.
    fn graph_root(&self, tag: TagId) -> Result<u32, String> {
        let t = self.shown_tags().tag(tag).ok_or("no such tag")?;
        if t.group != FourCC(*b"jmad") {
            return Err(format!("{} is not an animation graph (jmad)", t.name));
        }
        Ok(t.address)
    }

    /// The animation graph `tag` with its unsaved edits.
    pub(crate) fn anim_graph(&self, tag: TagId) -> Result<Graph, String> {
        let root = self.graph_root(tag)?;
        Graph::read(&TagSource {
            app: self,
            tag,
            root,
        })
    }

    /// Run `edits` on the graph `tag` as one undo step, all or none: what
    /// each did, in words.
    pub(crate) fn edit_anim_graph(
        &mut self,
        tag: TagId,
        edits: &[Edit],
    ) -> Result<Vec<String>, String> {
        self.graph_root(tag)?;
        let label = match edits {
            [] => return Err("no edit was given".into()),
            [one] => one.label().to_owned(),
            many => format!("{} graph edits", many.len()),
        };
        let mut done = Vec::new();
        self.tag_step(label, |app| {
            let root = app.graph_root(tag)?;
            done = graph::apply(&mut TagHost { app, tag, root }, edits)?;
            Ok(())
        })?;
        Ok(done)
    }
}
