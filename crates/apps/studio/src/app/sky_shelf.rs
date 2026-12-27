//! The game's own skies on a shelf (docs/apps/studio/design/skybox.md, "The
//! Library" and "Open one of the game's skies"): every piece the disc's skies
//! have, each with a picture of it, and a whole sky opened to be looked at
//! before any of it is taken.
//!
//! Reading a map of the disc takes a moment and there are many, so a thread
//! of its own does it, with its own cuts (`sky_scene::Skies`), and the window
//! shows each piece as it comes. It begins when the Library is first in view
//! and ends with the window or with the disc. The page cuts no level: there
//! the shelf stays bare and says so.

use std::sync::Arc;

use sky_edit::{Cut, GameCut, Sky};
use skybox::{Camera, Canvas, Entry, Sort};

use super::App;
use super::map_pack::Picture;
use super::sky_scene::Shown;

#[cfg(feature = "native")]
mod read;

/// A piece's picture, twice as large as its card shows it.
const TILE: [usize; 2] = [176, 104];

/// A piece on the shelf.
#[derive(Clone, Debug)]
pub struct Shelved {
    pub entry: Entry,
    pub tile: Option<Arc<Picture>>,
}

/// A sky of the disc, opened to be looked at.
#[derive(Clone, Debug)]
pub struct Looked {
    pub map: String,
    pub path: String,
    pub sky: Sky,
    /// What of it does not come across, a line each.
    pub notes: Vec<String>,
    pub shown: Arc<Shown>,
    /// All that is painted of it, once round.
    pub paint: Arc<skybox::Picture>,
    /// The picture of each piece, by its id.
    pub tiles: Vec<(String, Arc<Picture>)>,
}

/// The shelf, and what is still being read for it.
#[derive(Default)]
pub struct State {
    #[cfg(feature = "native")]
    reader: read::Reader,
    pub pieces: Vec<Shelved>,
    /// How many maps are read, and of how many.
    pub read: [usize; 2],
    /// The maps that did not read, and why.
    pub trouble: Vec<String>,
    /// The map whose sky was asked for by name: the window opens on it.
    pub open: Option<String>,
    shelving: bool,
    looking: Option<String>,
    /// The skies that were opened to be looked at, by their map, the last one
    /// at the end.
    looked: Vec<(String, Result<Arc<Looked>, String>)>,
}

impl State {
    /// Whether any of the maps is still to be read.
    pub fn is_reading(&self) -> bool {
        self.shelving && self.read[0] < self.read[1]
    }

    /// Whether a sky is being opened to be looked at.
    pub fn is_opening(&self) -> bool {
        self.looking.is_some()
    }

    pub fn piece(&self, cut: &GameCut) -> Option<&Shelved> {
        self.pieces.iter().find(|p| p.entry.cut == *cut)
    }
}

/// What a sky's part is called: its file's name in words.
pub fn piece_name(entry: &Entry) -> String {
    super::pools::words(&entry.name)
}

/// What the shelf calls each sort of piece.
pub fn sort_name(sort: Sort) -> &'static str {
    match sort {
        Sort::Hills => "Hills",
        Sort::Clouds => "Clouds",
        Sort::Bodies => "Moons",
        Sort::Ring => "Ring",
        Sort::Built => "Built",
        Sort::Glows => "Glows",
        Sort::Domes => "Backdrops",
    }
}

/// A picture of the one thing in `shown`, before a dark sky.
pub(super) fn tile_of(shown: &Shown) -> Option<Picture> {
    let (piece, paint) = (shown.scene.pieces.first()?, shown.paints.first()?);
    let camera = Camera::on(&piece.shape, TILE);
    let mut canvas = Canvas::new(TILE[0], TILE[1], [0.13, 0.14, 0.17]);
    canvas.shape(&camera, &piece.shape, paint);
    Some(picture_of(&canvas))
}

pub fn picture_of(canvas: &Canvas) -> Picture {
    Picture { width: canvas.width as u32, height: canvas.height as u32, rgba: canvas.rgba8() }
}

impl App {
    /// Reads the pieces of every level's sky, once a disc. The page cannot.
    #[cfg(not(feature = "native"))]
    pub fn sky_shelve(&mut self) -> Result<(), String> {
        Err(super::sky_scene::NO_DISC.to_owned())
    }

    /// Opens the sky of `map` to look at. The page cannot.
    #[cfg(not(feature = "native"))]
    pub fn sky_look_into(&mut self, _map: &str) -> Result<(), String> {
        Err(super::sky_scene::NO_DISC.to_owned())
    }

    /// Takes in what was read, which in the page is nothing.
    #[cfg(not(feature = "native"))]
    pub fn sky_shelf_tick(&mut self) -> bool {
        false
    }

    /// The sky of `map`, opened to be looked at, or why it did not open. `None`
    /// until it is read.
    pub fn sky_looked(&self, map: &str) -> Option<&Result<Arc<Looked>, String>> {
        self.sky_shelf.looked.iter().find(|(of, _)| of == map).map(|(_, looked)| looked)
    }

    /// Tries the skies that did not open again when they are next asked for.
    pub fn sky_look_again(&mut self) {
        self.sky_shelf.looked.retain(|(_, looked)| looked.is_ok());
    }

    /// The meshes of the package that a piece can be, by name.
    pub fn sky_own_meshes(&self) -> Vec<String> {
        let Some(sky) = self.level_sky() else { return Vec::new() };
        let mut names: Vec<String> = self.pairing.environment.own.loaded().files.meshes.keys().cloned().collect();
        names.extend(sky.pieces().filter_map(|(_, p)| if let Cut::Own { mesh } = &p.from { Some(mesh.clone()) } else { None }));
        names.sort();
        names.dedup();
        names
    }
}

#[cfg(all(test, feature = "native"))]
#[path = "sky_shelf_tests.rs"]
mod tests;
