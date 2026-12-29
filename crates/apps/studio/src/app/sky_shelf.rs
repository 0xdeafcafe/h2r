//! The game's own skies on a shelf (docs/apps/studio/design/skybox.md, "The
//! Library" and "Open one of the game's skies"): every piece the disc's skies
//! have, each with a picture of it, and a whole sky opened to be looked at
//! before any of it is taken.
//!
//! Reading a map of the disc takes a moment and there are many, so it is done
//! aside ([`read`]), with cuts of its own (`sky_scene::Skies`), and the window
//! shows each piece as it comes. It begins when the Library is first in view
//! and ends with the window or with the disc.

use std::sync::Arc;

use editor_core::map_groups::MapGroup;
use sky_edit::{Cut, GameCut};
use skybox::{Camera, Canvas, Entry, Opened, Sort};

use super::map_pack::Picture;
use super::sky_scene::Shown;
use super::{App, light_sets};

mod read;

/// A piece's picture, twice as large as its card shows it.
const TILE: [usize; 2] = [176, 104];

/// How many places a side each pixel of a still card is looked at: a ring is
/// thinner than one from one end of its card to the other.
const FINE: usize = 4;

/// A piece on the shelf.
#[derive(Clone, Debug)]
pub struct Shelved {
    pub entry: Entry,
    pub tile: Option<Arc<Picture>>,
    /// The pictures used by the source, before making its small card.
    pub pictures: Vec<[u32; 2]>,
}

/// A level whose sky can be opened.
#[derive(Clone, Debug)]
pub struct Place {
    /// Its file's name with no ending.
    pub map: String,
    pub name: String,
    pub group: MapGroup,
    pub picture: Option<Arc<Picture>>,
}

/// A sky of the disc, opened to be looked at.
#[derive(Clone, Debug)]
pub struct Looked {
    pub map: String,
    pub path: String,
    /// The hour requested by the picker. None uses the sky's own clock.
    pub hour: Option<u8>,
    pub opened: Opened,
    /// What of it does not come across, a line each.
    pub notes: Vec<String>,
    pub shown: Arc<Shown>,
    /// All that is painted of it, once round.
    pub paint: Arc<skybox::Picture>,
    /// The picture of each piece, by its id.
    pub tiles: Vec<(String, Arc<Picture>)>,
}

impl Looked {
    /// Turn just the piece under the pointer. The camera orbits its centre
    /// at the same distance as the still card, even for an enclosing dome.
    pub(crate) fn turned(&self, cut: &GameCut, degrees: f32) -> Option<Picture> {
        let layer = self.opened.sky.layers.iter().find(|layer| {
            matches!(&layer.kind, sky_edit::Kind::Piece(piece) if matches!(&piece.from, Cut::Game(from) if from == cut))
        })?;
        let n = self.shown.scene.pieces.iter().position(|p| p.id == layer.id)?;
        let shape = &self.shown.scene.pieces[n].shape;
        let mut camera = Camera::on(shape, TILE);
        let [x, y, _] = shape.middle();
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (dx, dy) = (camera.eye[0] - x, camera.eye[1] - y);
        camera.eye[0] = x + cos * dx - sin * dy;
        camera.eye[1] = y + sin * dx + cos * dy;
        camera.azimuth += degrees;
        let mut canvas = Canvas::new(TILE[0], TILE[1], BACKGROUND);
        canvas.shape(&camera, shape, self.shown.paints.get(n)?);
        Some(picture_of(&canvas))
    }
}

/// Sizes of the actual source pictures, never of the fitted thumbnail.
pub(crate) fn dimensions(shown: &Shown, n: usize) -> Vec<[u32; 2]> {
    shown.paints.get(n).into_iter().flat_map(|paint| &paint.pictures)
        .map(|coat| [coat.picture.width, coat.picture.height]).collect()
}

pub(crate) fn picture_sizes(sizes: &[[u32; 2]]) -> String {
    sizes.iter().map(|[width, height]| format!("{width} by {height}")).collect::<Vec<_>>().join(", ")
}

/// The shelf, and what is still being read for it.
#[derive(Default)]
pub struct State {
    reader: read::Reader,
    pub pieces: Vec<Shelved>,
    /// How many maps are read, and of how many.
    pub read: [usize; 2],
    /// The maps that did not read, and why.
    pub trouble: Vec<String>,
    /// The map whose sky was asked for by name: the window opens on it.
    pub open: Option<String>,
    shelving: bool,
    looking: Option<(String, Option<u8>)>,
    /// The hour shown in the Open sky window. Hover and drag use it too.
    pub hour: Option<u8>,
    /// The skies that were opened to be looked at, by their map, the last one
    /// at the end.
    looked: Vec<((String, Option<u8>), Result<Arc<Looked>, String>)>,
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

const BACKGROUND: [f32; 3] = [0.13, 0.14, 0.17];

/// A picture of the one thing in `shown`, before a dark sky.
pub(super) fn tile_of(shown: &Shown) -> Option<Picture> {
    let (piece, paint) = (shown.scene.pieces.first()?, shown.paints.first()?);
    let camera = Camera::on(&piece.shape, TILE);
    let mut canvas = Canvas::new(TILE[0] * FINE, TILE[1] * FINE, BACKGROUND);
    canvas.shape(&camera, &piece.shape, paint);
    Some(picture_of(&canvas.shrunk(FINE)))
}

pub fn picture_of(canvas: &Canvas) -> Picture {
    Picture { width: canvas.width as u32, height: canvas.height as u32, rgba: canvas.rgba8() }
}

impl App {
    /// The levels a sky can be opened from, the open one first.
    pub fn sky_places(&self) -> Vec<Place> {
        let own = light_sets::map_of(self);
        let is_own = |m: &str| own.as_deref().is_some_and(|own| own.eq_ignore_ascii_case(m));
        let mut places = self.sky_levels();
        // Shared and the menu have no level under a sky of its own.
        places.retain(|p| MapGroup::classify(&p.map, p.group) != MapGroup::SharedAndMenu);
        places.sort_by_key(|p| !is_own(&p.map));
        places
    }

    /// The names of the same.
    pub fn sky_maps(&self) -> Vec<String> {
        self.sky_places().into_iter().map(|p| p.map).collect()
    }

    #[cfg(feature = "native")]
    fn sky_levels(&self) -> Vec<Place> {
        let entries = self.halo2_map_entries();
        let of = |e: &super::map_cards::MapEntry<'_>| Place {
            map: e.stem.to_owned(),
            name: e.label.to_string(),
            group: e.group,
            picture: e.card.and_then(|c| c.picture.clone()),
        };
        entries.iter().map(of).collect()
    }

    /// The page reads no level cards: a level is called by its name on the
    /// disc, and has no picture.
    #[cfg(not(feature = "native"))]
    fn sky_levels(&self) -> Vec<Place> {
        let maps = self.start.disc.iter().flat_map(|disc| &disc.maps);
        let of = |m: &crate::web::shell::DiscMap| {
            let file = m.file();
            let map = file.rsplit_once('.').map_or(file, |(stem, _)| stem).to_owned();
            let group = match &*m.kind {
                "multiplayer" => MapGroup::Multiplayer,
                "campaign" => MapGroup::Campaign,
                "main menu" | "shared" | "campaign shared" => MapGroup::SharedAndMenu,
                _ => MapGroup::Other,
            };
            Place { name: self.name_of_map(&map), map, group, picture: None }
        };
        maps.map(of).collect()
    }

    /// The sky of `map`, opened to be looked at, or why it did not open. `None`
    /// until it is read.
    pub fn sky_looked(&self, map: &str) -> Option<&Result<Arc<Looked>, String>> {
        let hour = self.sky_shelf.hour;
        self.sky_shelf.looked.iter().find(|((of, at), _)| of == map && *at == hour).map(|(_, looked)| looked)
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
