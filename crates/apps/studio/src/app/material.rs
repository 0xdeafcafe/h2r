//! Materials as open documents: each shader graph of our own
//! (`app::shader_edit`) is a tab, with its own Save and Undo, and a close
//! or a quit asks about its unsaved changes (docs/apps/studio/design/material.md).
//! A material saves into the package Studio saves to, as a `material` item,
//! `materials/<name>.h2shader`; one opened from a file outside the packages
//! saves back to that file.

use std::path::PathBuf;

#[cfg(feature = "native")]
use content::package::Kind;
use map::TagId;
use shader_edit::graph::{Op, Template};
use shader_edit::instance::Edit;

#[cfg(feature = "native")]
use super::shader_edit::GRAPH_FILE;
use super::shell::Doc;
use super::App;
#[cfg(feature = "native")]
use super::package_doc;

/// What the Material screen does to a material.
#[derive(Clone, Debug, PartialEq)]
pub enum MaterialAction {
    /// A new one, from a template or a surface alone, in front.
    New(Option<Template>),
    /// A saved one, in front. The browser's is handed in as text.
    #[cfg(feature = "native")]
    Open(PathBuf),
    Save(u64),
    /// A graph made from a material of the disc, in front.
    MakeGraph(TagId),
    /// Changes to a graph, one undo step; `run` names a drag.
    Graph {
        graph: u64,
        ops: Vec<Op>,
        run: Option<u64>,
    },
    /// Changes to a material from the disc, one undo step of its tag.
    Tag {
        tag: TagId,
        edits: Vec<Edit>,
        run: Option<u64>,
    },
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Runs one of the Material screen's commands. A refusal is an error in
    /// the log, in a sentence.
    pub(super) fn run_material(&mut self, action: MaterialAction) {
        let done = match action {
            MaterialAction::New(template) => self
                .shader_graphs
                .start(template, None)
                .map(|id| self.show_material(id)),
            #[cfg(feature = "native")]
            MaterialAction::Open(path) => self
                .shader_graphs
                .load(&path)
                .map(|id| self.show_material(id)),
            MaterialAction::MakeGraph(tag) => self.graph_of(tag).map(|id| self.show_material(id)),
            MaterialAction::Save(id) => self.save_material(id).map(|path| {
                self.info(format!("saved {}", path.display()));
            }),
            MaterialAction::Graph { graph, ops, run } => {
                self.shader_graphs.edit(graph, &ops, run).map(drop)
            }
            MaterialAction::Tag { tag, edits, run } => self.edit_shader(tag, &edits, run),
        };
        if let Err(why) = done {
            self.error(why);
        }
    }

    /// Bring graph `id`'s tab to the front.
    pub(super) fn show_material(&mut self, id: u64) {
        self.sync_tabs();
        self.open_tab(Doc::Material(id));
    }

    /// Writes graph `id` where it was saved before, or into the package
    /// Studio saves to.
    #[cfg(feature = "native")]
    pub(super) fn save_material(&mut self, id: u64) -> Result<PathBuf, String> {
        let open = self.shader_graphs.get(id)?;
        let packages = self.data_root().join(::workspace::PACKAGES_DIR);
        if let Some(path) = &open.path
            && !path.starts_with(&packages)
        {
            return self.shader_graphs.save(id, None);
        }
        let name = open.doc.graph().name.trim();
        let name = if name.is_empty() { "Material" } else { name };
        let suggested = format!(
            "materials/{}.{GRAPH_FILE}",
            super::edit_target::slug_of(name)
        );
        let text = open.text()?;
        let from = open.path.clone();
        let target = self.save_package(None)?;
        let path = package_doc::put_document(
            &self.data_root(),
            &target,
            Kind::Material,
            from.as_deref(),
            &suggested,
            text.as_bytes(),
        )
        .map_err(|e| e.to_string())?;
        self.packages_changed();
        self.shader_graphs.saved(id, &path)?;
        Ok(path)
    }
}

#[cfg(test)]
#[path = "material_tests.rs"]
mod tests;
