//! `import.bitmap`: a PNG as a `bitmap` item of a local package, a new
//! `bitm` the package's build adds (docs/apps/studio/live-editors.md, LE3). The
//! PNG is copied into the package unchanged; the `bitmap` builder
//! (`workspace::bitmap`) decodes it and writes one linear `ARGB8888` image,
//! so what is checked here is what the build will write. The check and the
//! item are `workspace::importer::PngImporter`. A new tag is a Shape
//! change: it reaches a game by a build and a load, never a push.
use std::path::Path;

use ::workspace::importer::{Options, PngImporter};
use serde_json::Value;

use super::App;
use super::assets::CopyRefusal;
use super::sound_import::import_with;

/// Add the PNG at `file` to the local package `package` as a `bitmap` item
/// that writes the `bitm` `tag`.
pub fn import_bitmap(
    data_root: &Path,
    file: &Path,
    package: &str,
    tag: &str,
) -> Result<Value, CopyRefusal> {
    let options = Options {
        tag: tag.to_owned(),
        class: None,
    };
    import_with(&PngImporter, data_root, file, package, &options)
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// [`import_bitmap`] of a file that a person or an agent brings in: it
    /// leaves a save point before it.
    pub(crate) fn bring_bitmap(&mut self, file: &Path, package: &str, tag: &str) -> Result<Value, CopyRefusal> {
        self.past_brings(file, |app| import_bitmap(&app.data_root(), file, package, tag))
    }
}
