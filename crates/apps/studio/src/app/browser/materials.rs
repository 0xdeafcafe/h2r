//! Materials of our own in the browser: a graph is opened from the file the
//! page's picker hands in and saved as a download, by the names of
//! `app::material`. What is open stays while maps come and go.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::App;
use super::map_pack::Picture;
use super::shader_edit::GRAPH_FILE;
use super::shell::Doc;
use super::slug::slug_of;
use crate::web::start::Ask;

impl App {
    /// The material of our own in front.
    pub(crate) fn front_material(&self) -> Option<u64> {
        match self.front_page() {
            super::shell::Page::Doc(Doc::Material(id)) => Some(id),
            _ => None,
        }
    }

    /// The picture of a material of the disc's levels, `name` as a layer of
    /// the ground names it. The page is not sent the textures one is drawn
    /// from, so there is none and a list shows its words.
    pub(crate) fn material_picture(&mut self, _name: &str) -> Option<Arc<Picture>> {
        None
    }

    /// Opens the material whose file is `name` and holds `bytes`, in front.
    pub(crate) fn open_material(&mut self, name: &str, bytes: &[u8]) {
        let text = std::str::from_utf8(bytes).map_err(|_| format!("{name}: this is not a shader graph"));
        match text.and_then(|text| self.shader_graphs.open_text(name, text)) {
            Ok(id) => {
                self.show_material(id);
                self.info(format!("Opened {name}"));
            }
            Err(why) => self.error(why),
        }
    }

    /// Hands graph `id` to the page as a download, under the name it was
    /// opened or saved by.
    pub(super) fn save_material(&mut self, id: u64) -> Result<PathBuf, String> {
        let open = self.shader_graphs.get(id)?;
        let name = match open.path.as_deref().and_then(Path::to_str) {
            Some(name) => name.to_owned(),
            None => format!("{}.{GRAPH_FILE}", slug_of(&open.title())),
        };
        let bytes = open.text()?.into_bytes();
        let path = PathBuf::from(&name);
        self.shader_graphs.saved(id, &path)?;
        self.start.ask(Ask::Download { name, bytes });
        Ok(path)
    }

    /// A step of graph `id`'s own edits.
    pub(super) fn step_material(&mut self, id: u64, undo: bool) {
        match self.shader_graphs.step(id, !undo) {
            Ok(true) => {}
            Ok(false) => self.edit_nothing(undo),
            Err(why) => self.error(why),
        }
    }
}
