//! The palettes a level is filled from (docs/apps/studio/level-palettes.md,
//! "In the editor"): the catalogue `h2 palettes list --json` writes, read
//! from `<data>/studio/palettes.json` again whenever it changes, and one
//! person's favourites and last placed, for every level
//! ([`level_palettes::Shelf`], `<data>/studio/palette-shelf.json`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use level_palettes::{Catalogue, Shelf};

use super::App;
use super::kept::Kept;

const CATALOGUE: &str = "palettes.json";
const SHELF: &str = "palette-shelf.json";

/// When a file was written, and its size.
type Stamp = (SystemTime, u64);

pub(crate) struct Palettes {
    /// None in tests that give no data root.
    file: Option<PathBuf>,
    read: Option<(Stamp, Arc<Catalogue>)>,
    shelf: Kept<Shelf>,
}

impl Default for Palettes {
    fn default() -> Self {
        if cfg!(test) {
            return Self { file: None, read: None, shelf: Kept::named(SHELF) };
        }
        Self::at(&content::store::default_data_root())
    }
}

impl Palettes {
    pub(super) fn at(root: &Path) -> Self {
        Self {
            file: Some(root.join("studio").join(CATALOGUE)),
            read: None,
            shelf: Kept::at(root, SHELF),
        }
    }

    /// The catalogue as its file stands, or why there is none.
    pub(crate) fn catalogue(&mut self) -> Result<Arc<Catalogue>, String> {
        let file = self.file.as_ref().ok_or("no data folder to read the palettes from")?;
        let stamp = match std::fs::metadata(file) {
            Ok(m) => (m.modified().unwrap_or(SystemTime::UNIX_EPOCH), m.len()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                self.read = None;
                return Err(format!(
                    "the disc's things are not catalogued yet: run h2 palettes list --json {:?}",
                    file.display().to_string()
                ));
            }
            Err(e) => return Err(format!("{}: {e}", file.display())),
        };
        if let Some((was, catalogue)) = &self.read
            && *was == stamp
        {
            return Ok(catalogue.clone());
        }
        let text = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let catalogue: Catalogue = serde_json::from_slice(&text).map_err(|e| {
            format!("{} does not read ({e}): make it again with h2 palettes list --json", file.display())
        })?;
        let catalogue = Arc::new(catalogue);
        self.read = Some((stamp, catalogue.clone()));
        Ok(catalogue)
    }

    /// The catalogue as last read, without looking at the file.
    pub(crate) fn known(&self) -> Option<&Catalogue> {
        self.read.as_ref().map(|(_, catalogue)| &**catalogue)
    }

    pub(crate) fn shelf(&self) -> &Shelf {
        self.shelf.now()
    }
}

impl App {
    /// Keep `id` as a favourite, or take it away. `id` is the catalogue's for
    /// one to keep; any can be taken away.
    pub fn palette_favour(&mut self, id: &str, on: bool) -> Result<String, String> {
        let id = if on {
            let catalogue = self.palettes.catalogue()?;
            catalogue.get(id).ok_or_else(|| format!("no {id} in the palettes"))?.id()
        } else {
            id.to_owned()
        };
        self.palettes
            .shelf
            .change(|shelf| shelf.favour(&id, on))
            .map_err(|e| format!("the favourites were not written: {e}"))?;
        Ok(id)
    }

    /// `tags` (`<group>:<path>`) were placed. A list that cannot be written is
    /// an error in the log: what was placed stands.
    pub(super) fn palette_placed(&mut self, tags: &[String]) {
        if tags.is_empty() {
            return;
        }
        let ids: Vec<String> = tags.iter().map(|tag| format!("tag:{tag}")).collect();
        if let Err(e) = self.palettes.shelf.change(|shelf| shelf.placed(ids.iter().map(String::as_str))) {
            self.error(format!("the last placed things were not written: {e}"));
        }
    }
}
