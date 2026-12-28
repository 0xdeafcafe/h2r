//! Shaders as documents (docs/tools/shader-edit/shader-documents.md): a
//! retail `shad` of the shown map, edited through `app::tag_record` so a
//! batch is one undo step of the tag, and the graphs of our own that are
//! open, which are files with an undo of their own.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use map::TagId;
use shader_edit::graph::{Applied, Document, Graph, NodeId, Op, Template as GraphTemplate};
use shader_edit::instance::{Edit, Names, SHAD, SPAS, STEM, ShaderTag, Template};
use tags::repo::{LooseTag, TagKey};

use super::tag_record::{State, batch_label, loose_in};
use super::{App, tag_api};

/// The ending of a saved graph.
pub(crate) const GRAPH_FILE: &str = "h2shader";

/// A retail shader, and why its template is not with it when it is not.
pub(crate) struct OpenShader {
    pub shader: ShaderTag,
    pub no_template: Option<String>,
}

/// A graph of our own that is open.
pub(crate) struct OpenGraph {
    pub id: u64,
    pub path: Option<PathBuf>,
    pub doc: Document,
    /// As it was started, opened or last saved: what Discard goes back to.
    pub(crate) kept: Graph,
    /// The open level and tag this editable copy came from. Tag numbers are local to a level.
    pub(crate) source: Option<(super::art_reads::MapKey, TagId)>,
    /// What of the disc shader it was made from has no node, a line each.
    pub left: Vec<String>,
    /// A node to select and whether to show Problems when the graph is drawn.
    pick: Option<(NodeId, bool)>,
    /// Where the preview is to stand when the graph is drawn: above it or beside it.
    above: Option<bool>,
}

impl OpenGraph {
    pub(crate) fn is_changed(&self) -> bool {
        self.kept != *self.doc.graph()
    }

    /// What its tab says: its name, or its file's when it has none.
    pub(crate) fn title(&self) -> String {
        let name = self.doc.graph().name.trim();
        let file = || {
            Some(
                self.path
                    .as_ref()?
                    .file_stem()?
                    .to_string_lossy()
                    .into_owned(),
            )
        };
        if name.is_empty() {
            file().unwrap_or_else(|| "material".to_owned())
        } else {
            name.to_owned()
        }
    }

    /// The graph as its file holds it.
    pub(crate) fn text(&self) -> Result<String, String> {
        let mut text = serde_json::to_string_pretty(self.doc.graph()).map_err(|e| e.to_string())?;
        text.push('\n');
        Ok(text)
    }
}

/// The graphs that are open, by number. A number is not used again.
#[derive(Default)]
pub(crate) struct ShaderGraphs {
    open: Vec<OpenGraph>,
    /// Optional initial comparison requested by shader.graph.new.
    pub(crate) compare: Option<(u64, super::art_reads::MapKey, TagId)>,
    next: u64,
}

impl ShaderGraphs {
    pub(crate) fn all(&self) -> &[OpenGraph] {
        &self.open
    }

    pub(crate) fn get(&self, id: u64) -> Result<&OpenGraph, String> {
        let found = self.open.iter().find(|g| g.id == id);
        found.ok_or_else(|| self.missing(id))
    }

    fn get_mut(&mut self, id: u64) -> Result<&mut OpenGraph, String> {
        match self.open.iter().position(|g| g.id == id) {
            Some(i) => Ok(&mut self.open[i]),
            None => Err(self.missing(id)),
        }
    }

    fn missing(&self, id: u64) -> String {
        format!("no shader graph {id} is open (shader.graph.list has those that are)")
    }

    pub(crate) fn pick(&mut self, id: u64, node: NodeId, problems: bool) -> Result<(), String> {
        let open = self.get_mut(id)?;
        if open.doc.graph().node(node).is_none() {
            return Err(format!("no node {} in shader graph {id}", node.0));
        }
        open.pick = Some((node, problems));
        Ok(())
    }

    pub(crate) fn take_pick(&mut self, id: u64) -> Option<(NodeId, bool)> {
        let open = self.get_mut(id).ok()?;
        let (node, problems) = open.pick.take()?;
        open.doc.graph().node(node).map(|_| (node, problems))
    }

    pub(crate) fn stand_above(&mut self, id: u64, above: bool) -> Result<(), String> {
        self.get_mut(id)?.above = Some(above);
        Ok(())
    }

    pub(crate) fn take_above(&mut self, id: u64) -> Option<bool> {
        self.get_mut(id).ok()?.above.take()
    }

    fn take(&mut self, doc: Document, path: Option<PathBuf>) -> u64 {
        self.next += 1;
        let kept = doc.graph().clone();
        self.open.push(OpenGraph {
            id: self.next,
            path,
            doc,
            kept,
            left: Vec::new(),
            source: None,
            pick: None,
            above: None,
        });
        self.next
    }

    /// A new graph: a template, or a surface alone.
    pub(crate) fn start(
        &mut self,
        template: Option<GraphTemplate>,
        name: Option<&str>,
    ) -> Result<u64, String> {
        let mut graph = template.map_or_else(|| Graph::new("New shader"), GraphTemplate::graph);
        if let Some(name) = name {
            name.trim().clone_into(&mut graph.name);
        }
        let doc = Document::open(graph).map_err(|e| e.to_string())?;
        Ok(self.take(doc, None))
    }

    /// One made from a shader of the disc, with what it leaves out.
    fn made(&mut self, graph: Graph, left: Vec<String>) -> Result<u64, String> {
        let doc = Document::open(graph).map_err(|e| e.to_string())?;
        let id = self.take(doc, None);
        self.get_mut(id)?.left = left;
        Ok(id)
    }

    /// Opens the graph whose file is `name` and holds `text`: the page hands
    /// in a file's text, not a place it lies at.
    #[cfg(not(feature = "native"))]
    pub(crate) fn open_text(&mut self, name: &str, text: &str) -> Result<u64, String> {
        let doc = Document::open(parse(name, text)?).map_err(|e| format!("{name}: {e}"))?;
        Ok(self.take(doc, Some(PathBuf::from(name))))
    }

    /// Opens a saved graph; one that is open already is the same number.
    #[cfg(feature = "native")]
    pub(crate) fn load(&mut self, path: &Path) -> Result<u64, String> {
        if let Some(g) = self.open.iter().find(|g| g.path.as_deref() == Some(path)) {
            return Ok(g.id);
        }
        let graph = read(path)?;
        let doc = Document::open(graph).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(self.take(doc, Some(path.to_owned())))
    }

    /// Reopen a named, clean, untitled graph from the session record.
    pub(super) fn restore_graph(&mut self, text: &str) -> Result<u64, String> {
        let graph = parse("restored material", text)?;
        let doc = Document::open(graph).map_err(|why| why.to_string())?;
        Ok(self.take(doc, None))
    }

    /// Makes changes, one undo step, all or none; `run` names a drag.
    pub(crate) fn edit(
        &mut self,
        id: u64,
        ops: &[Op],
        run: Option<u64>,
    ) -> Result<Applied, String> {
        if ops.is_empty() {
            return Err("no edit was given".into());
        }
        let g = self.get_mut(id)?;
        g.doc
            .apply_all(ops, run)
            .map_err(|(i, e)| format!("edit {i}: {e}"))
    }

    /// Undoes a step, or does it again. False when there is none.
    pub(crate) fn step(&mut self, id: u64, redo: bool) -> Result<bool, String> {
        let doc = &mut self.get_mut(id)?.doc;
        Ok(if redo { doc.redo() } else { doc.undo() })
    }

    /// Writes a graph to its file, or to `to`, which becomes its file.
    #[cfg(feature = "native")]
    pub(crate) fn save(&mut self, id: u64, to: Option<&Path>) -> Result<PathBuf, String> {
        let g = self.get_mut(id)?;
        let path = match (to, &g.path) {
            (Some(to), _) => to.to_owned(),
            (None, Some(path)) => path.clone(),
            (None, None) => return Err("this shader has no file yet: say where to save it".into()),
        };
        if path.extension().is_none_or(|e| e != GRAPH_FILE) {
            return Err(format!(
                "a shader graph is saved as a .{GRAPH_FILE} file, not {}",
                path.display()
            ));
        }
        std::fs::write(&path, g.text()?).map_err(|e| format!("{}: {e}", path.display()))?;
        self.saved(id, &path)?;
        Ok(path)
    }

    /// Notes that a graph is written at `path`, which is its file.
    pub(crate) fn saved(&mut self, id: u64, path: &Path) -> Result<(), String> {
        let g = self.get_mut(id)?;
        g.kept = g.doc.graph().clone();
        g.path = Some(path.to_owned());
        Ok(())
    }

    /// Drops the changes since a graph was started, opened or saved, and
    /// their undo steps.
    pub(crate) fn discard(&mut self, id: u64) -> Result<(), String> {
        let g = self.get_mut(id)?;
        g.doc = Document::open(g.kept.clone()).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Closes a graph. One with changes nobody saved needs `discard`.
    pub(crate) fn close(&mut self, id: u64, discard: bool) -> Result<(), String> {
        if self.get(id)?.is_changed() && !discard {
            return Err(
                "this shader has changes that are not saved: save it, or close it with discard"
                    .into(),
            );
        }
        self.open.retain(|g| g.id != id);
        Ok(())
    }
}

#[cfg(feature = "native")]
fn read(path: &Path) -> Result<Graph, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&path.display().to_string(), &text)
}

/// The graph of the file `name`, which holds `text`.
fn parse(name: &str, text: &str) -> Result<Graph, String> {
    serde_json::from_str(text).map_err(|e| format!("{name}: this is not a shader graph: {e}"))
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The tag a loose tag's reference names, whole, when this map has its
    /// data.
    fn loose_named(&self, key: &TagKey) -> Result<LooseTag, String> {
        let name = format!("{}:{}", tags::defs::fourcc_text(key.group), key.path);
        let id = tag_api::find_tag(self.shown_tags(), &name)
            .ok_or_else(|| format!("this map has no {name}"))?;
        self.loose_tag(id)
    }

    /// The template a shader names, with its passes.
    fn shader_template(&self, shader: &ShaderTag) -> Result<Template, String> {
        let path = shader
            .template_path()
            .ok_or("this shader names no template")?;
        let stem = self.loose_named(&TagKey::new(STEM, path))?;
        let pass = &mut |key: &TagKey| self.loose_named(&TagKey::new(SPAS, key.path.clone())).ok();
        Template::read(&stem, pass).map_err(|e| e.to_string())
    }

    /// The shader `tag` with its unsaved edits, and its template when this
    /// map has one that fits.
    pub(crate) fn shader_doc(&self, tag: TagId) -> Result<OpenShader, String> {
        let t = self.shown_tags().tag(tag).ok_or("no such tag")?;
        if t.group != SHAD {
            return Err(format!(
                "{} is not a shader (shad)",
                self.shown_tags().tag_label(tag.0)
            ));
        }
        let loose = self.loose_tag(tag)?;
        let alone = ShaderTag::open(loose.clone(), None).map_err(|e| e.to_string())?;
        let with = self
            .shader_template(&alone)
            .and_then(|t| ShaderTag::open(loose, Some(t)).map_err(|e| e.to_string()));
        Ok(match with {
            Ok(shader) => OpenShader {
                shader,
                no_template: None,
            },
            Err(why) => OpenShader {
                shader: alone,
                no_template: Some(why),
            },
        })
    }

    /// What the form of a shader calls the value at a path of it, for lists
    /// that name fields of many tags. A shader is opened once.
    pub(crate) fn shader_words(&self) -> impl FnMut(TagId, &str) -> Option<String> + '_ {
        let mut read: HashMap<TagId, Option<Names>> = HashMap::new();
        move |tag, path| {
            let names = read.entry(tag).or_insert_with(|| {
                let shader = self.shown_tags().tag(tag).is_some_and(|t| t.group == SHAD);
                shader.then(|| self.shader_doc(tag).ok()).flatten().map(|open| open.shader.names())
            });
            ShaderTag::field_name(names.as_ref()?, path)
        }
    }

    /// The shader `tag` before what it is now, the last state first: as it is
    /// saved when it has unsaved edits, and as the disc has it when a package
    /// changes it.
    pub(crate) fn shader_before(&self, tag: TagId) -> Vec<(State, ShaderTag)> {
        let doc = self.shown_tags();
        let states = [
            (State::Saved, doc.is_changed(tag)),
            (State::Disc, doc.is_edited(tag)),
        ];
        let there = states.into_iter().filter(|(_, differs)| *differs);
        let read = |(state, _)| {
            let loose = loose_in(doc, tag, state).ok()?;
            let alone = ShaderTag::open(loose.clone(), None).ok()?;
            let template = self.shader_template(&alone).ok();
            let with = template.and_then(|t| ShaderTag::open(loose, Some(t)).ok());
            Some((state, with.unwrap_or(alone)))
        };
        there.filter_map(read).collect()
    }

    /// Starts a graph as near to the shader `tag` as its nodes can come
    /// ([`ShaderTag::as_graph`]).
    pub(crate) fn graph_of(&mut self, tag: TagId) -> Result<u64, String> {
        let (graph, left) = self
            .shader_doc(tag)?
            .shader
            .as_graph()
            .map_err(|e| e.to_string())?;
        let id = self.shader_graphs.made(graph, left)?;
        let source = (self.art_map(), tag);
        self.shader_graphs.get_mut(id)?.source = Some(source);
        Ok(id)
    }

    /// Runs `edits` on the shader `tag` as one undo step, all or none.
    /// `run` names a drag.
    pub(crate) fn edit_shader(
        &mut self,
        tag: TagId,
        edits: &[Edit],
        run: Option<u64>,
    ) -> Result<(), String> {
        let labels: Vec<String> = edits.iter().map(Edit::label).collect();
        let label = batch_label(&labels, "shader edits")?;
        let template = self.shader_doc(tag)?.shader.template().cloned();
        self.edit_loose(tag, label, run, |loose| {
            let mut shader = ShaderTag::open(loose, template).map_err(|e| e.to_string())?;
            for (i, edit) in edits.iter().enumerate() {
                shader.apply(edit).map_err(|e| format!("edit {i}: {e}"))?;
            }
            Ok((shader.write().map_err(|e| e.to_string())?, ()))
        })
    }
}
