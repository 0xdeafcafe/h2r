//! The game's own skies on a shelf (docs/apps/studio/design/skybox.md, "The
//! Library" and "Open one of the game's skies"): every piece the disc's skies
//! have, each with a picture of it, and a whole sky opened to be looked at
//! before any of it is taken.
//!
//! Reading a map of the disc takes a moment and there are many, so a thread
//! of its own does it, with its own cuts ([`Skies`]), and the window shows
//! each piece as it comes. It begins when the Library is first in view and
//! ends with the window or with the disc.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use sky_edit::{Cut, GameCut, Kind, Layer, Op, Piece, Sky};
use skybox::{Camera, Canvas, Entry, Sort};

use super::App;
use super::map_pack::Picture;
use super::sky_list::Item;
use super::sky_scene::{NO_DISC, Shown, Skies};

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

enum Ask {
    /// Every piece of these maps, in their order.
    Shelve(Vec<String>),
    /// The sky of a map: its first with no path.
    Look { map: String, path: Option<String> },
}

enum Told {
    Pieces(Vec<Entry>),
    Tile(GameCut, Picture),
    /// A map is read, or was not for this reason.
    Read(String, Result<(), String>),
    Looked(String, Result<Box<Looked>, String>),
}

/// The shelf, and what is still being read for it.
#[derive(Default)]
pub struct State {
    ask: Option<Sender<Ask>>,
    told: Option<Receiver<Told>>,
    pub pieces: Vec<Shelved>,
    /// How many maps are read, and of how many.
    pub read: [usize; 2],
    /// The maps that did not read, and why.
    pub trouble: Vec<String>,
    shelving: bool,
    looking: Option<String>,
    looked: Option<Result<Arc<Looked>, String>>,
}

impl State {
    /// Whether any of the maps is still to be read.
    pub fn is_reading(&self) -> bool {
        self.shelving && self.read[0] < self.read[1]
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

fn alone(piece: Piece) -> Sky {
    let layers = vec![Layer::new("piece", Kind::Piece(piece))];
    Sky { layers, turn: 0.0, ..Sky::default() }
}

/// The thread's side: does what is asked until nobody listens.
fn work(skies: &Skies, asked: &Receiver<Ask>, tell: &Sender<Told>) {
    let mut maps: std::collections::VecDeque<String> = Default::default();
    // The pieces that are still to be drawn, of the map read last.
    let mut tiles: std::collections::VecDeque<GameCut> = Default::default();
    loop {
        // What somebody waits for goes before the rest of the shelf.
        let ask = if maps.is_empty() && tiles.is_empty() {
            match asked.recv() {
                Ok(ask) => Some(ask),
                Err(_) => return,
            }
        } else {
            match asked.try_recv() {
                Ok(ask) => Some(ask),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return,
            }
        };
        let said = match ask {
            Some(Ask::Shelve(all)) => {
                maps.extend(all);
                continue;
            }
            Some(Ask::Look { map, path }) => {
                let looked = look(skies, &map, path).map(Box::new);
                Told::Looked(map, looked)
            }
            None => match (tiles.pop_front(), maps.front()) {
                (Some(cut), _) => {
                    let shown = skies.at_home(&cut).map(|piece| skies.shown(&alone(piece), &Arc::default(), 12.0));
                    match shown.ok().as_ref().and_then(tile_of) {
                        Some(tile) => Told::Tile(cut, tile),
                        None => continue,
                    }
                }
                (None, Some(map)) => {
                    let map = map.clone();
                    maps.pop_front();
                    // The pictures of the map before are not needed again.
                    skies.forget();
                    let read = skies.library(&map);
                    if let Ok(entries) = &read {
                        tiles.extend(entries.iter().map(|e| e.cut.clone()));
                        if tell.send(Told::Pieces(entries.to_vec())).is_err() {
                            return;
                        }
                    }
                    Told::Read(map, read.map(drop))
                }
                (None, None) => continue,
            },
        };
        if tell.send(said).is_err() {
            return;
        }
    }
}

/// The sky `path` of `map` with each part of it a piece, and a picture of
/// each.
fn look(skies: &Skies, map: &str, path: Option<String>) -> Result<Looked, String> {
    let path = match path {
        Some(path) => path,
        None => skies.skies(map)?.into_iter().next().ok_or_else(|| format!("{map} has no sky"))?,
    };
    let opened = skies.open(map, &path)?;
    let shown = skies.shown(&opened.sky, &Arc::default(), 12.0);
    let paint = super::sky_outside::paint_of(&opened.sky, 12.0, sky_edit::Pictures::default(), 256)?;
    let mut notes = opened.notes;
    notes.extend(shown.scene.missing.iter().map(|(id, why)| format!("{id}: {why}")));
    let each = shown.scene.pieces.iter().zip(&shown.paints).filter_map(|(piece, paint)| {
        let one = Shown { scene: skybox::Scene { pieces: vec![piece.clone()], missing: Vec::new() }, paints: vec![paint.clone()] };
        Some((piece.id.clone(), Arc::new(tile_of(&one)?)))
    });
    let tiles = each.collect();
    Ok(Looked { map: map.to_owned(), path, sky: opened.sky, notes, shown: Arc::new(shown), paint: Arc::new(paint), tiles })
}

/// Where a sky that is opened goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Goes {
    /// In place of the level's.
    InPlace,
    /// Its pieces before the level's own.
    OnTop,
    /// To the package, under this name. The level's stays as it is.
    MySkies(String),
}

/// What of an opened sky comes with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bring {
    /// The ids of the pieces.
    pub keep: Vec<String>,
    /// The sun and the light the game's level has under it.
    pub light: bool,
}

/// `theirs` with only what is brought. Without its light it keeps `mine`'s
/// day, sun and light.
pub fn brought(theirs: &Sky, mine: Option<&Sky>, bring: &Bring) -> Sky {
    let mut sky = theirs.clone();
    sky.layers.retain(|l| bring.keep.contains(&l.id));
    if let (false, Some(mine)) = (bring.light, mine) {
        (sky.day, sky.sun, sky.light) = (mine.day.clone(), mine.sun.clone(), mine.light.clone());
    }
    // The weather and the fog are the level's: the disc has neither in a sky.
    if let Some(mine) = mine {
        (sky.fog, sky.weather, sky.wind) = (mine.fog.clone(), mine.weather.clone(), mine.wind.clone());
    }
    sky
}

/// The changes that put `theirs`' pieces before `mine`, each the way it is
/// seen in its own sky. The names they have here come with them.
pub fn over(mine: &Sky, theirs: &Sky) -> Result<(Vec<Op>, Vec<String>), String> {
    let turned: Result<Vec<Layer>, String> = theirs
        .layers
        .iter()
        .map(|l| {
            // Both skies are turned whole after their pieces are put.
            match theirs.turned_layer(&l.id, [theirs.turn - mine.turn, 0.0], 0.0) {
                Ok(Op::PutLayer { layer, .. }) => Ok(layer),
                Ok(_) => Ok(l.clone()),
                Err(why) => Err(why.to_string()),
            }
        })
        .collect();
    mine.pasted(&turned?, mine.layers.len()).map_err(|e| e.to_string())
}

impl App {
    /// Another disc was opened, or this one was closed.
    pub(super) fn forget_sky_shelf(&mut self) {
        self.sky_shelf = State::default();
    }

    fn sky_reader(&mut self) -> Result<Sender<Ask>, String> {
        if let Some(ask) = &self.sky_shelf.ask {
            return Ok(ask.clone());
        }
        let source = self.source().ok_or(NO_DISC)?;
        let skies = Skies::new(super::new_map::reader(source));
        let ((ask, asked), (tell, told)) = (channel(), channel());
        let thread = std::thread::Builder::new().name("sky-shelf".into());
        thread.spawn(move || work(&skies, &asked, &tell)).map_err(|e| format!("The skies cannot be read: {e}"))?;
        (self.sky_shelf.ask, self.sky_shelf.told) = (Some(ask.clone()), Some(told));
        Ok(ask)
    }

    /// The levels a sky can be opened from, the open one first.
    pub fn sky_maps(&self) -> Vec<String> {
        let own = super::light_sets::map_of(self);
        let is_own = |m: &str| own.as_deref().is_some_and(|own| own.eq_ignore_ascii_case(m));
        let mut maps: Vec<String> = self.halo2_map_entries().iter().map(|e| e.stem.to_owned()).collect();
        // Shared and the menu have no level under a sky of its own.
        maps.retain(|m| !matches!(m.as_str(), "shared" | "single_player_shared" | "mainmenu"));
        maps.sort_by_key(|m| !is_own(m));
        maps
    }

    /// Reads the pieces of every level's sky, once a disc.
    pub fn sky_shelve(&mut self) -> Result<(), String> {
        if self.sky_shelf.shelving {
            return Ok(());
        }
        let maps = self.sky_maps();
        let ask = self.sky_reader()?;
        self.sky_shelf.shelving = true;
        self.sky_shelf.read = [0, maps.len()];
        ask.send(Ask::Shelve(maps)).map_err(|_| "The skies are not read any more. Open the disc again".to_owned())
    }

    /// Opens the sky of `map` to look at: [`App::sky_looked`] has it once it
    /// is read.
    pub fn sky_look_into(&mut self, map: &str) -> Result<(), String> {
        let shelf = &self.sky_shelf;
        let there = shelf.looked.as_ref().and_then(|l| l.as_ref().ok()).is_some_and(|l| l.map == map);
        if shelf.looking.as_deref() == Some(map) || shelf.looking.is_none() && there {
            return Ok(());
        }
        let ask = self.sky_reader()?;
        self.sky_shelf.looking = Some(map.to_owned());
        ask.send(Ask::Look { map: map.to_owned(), path: None }).map_err(|_| "The skies are not read any more. Open the disc again".to_owned())
    }

    /// The sky that was opened last to look at, and the map that is being
    /// read.
    pub fn sky_looked(&self) -> (Option<&Result<Arc<Looked>, String>>, Option<&str>) {
        (self.sky_shelf.looked.as_ref(), self.sky_shelf.looking.as_deref())
    }

    /// Takes in what the thread has read. Whether anything came.
    pub fn sky_shelf_tick(&mut self) -> bool {
        let shelf = &mut self.sky_shelf;
        let Some(told) = &shelf.told else { return false };
        let mut came = false;
        while let Ok(said) = told.try_recv() {
            came = true;
            match said {
                Told::Pieces(entries) => shelf.pieces.extend(entries.into_iter().map(|entry| Shelved { entry, tile: None })),
                Told::Tile(cut, tile) => {
                    if let Some(piece) = shelf.pieces.iter_mut().find(|p| p.entry.cut == cut) {
                        piece.tile = Some(Arc::new(tile));
                    }
                }
                Told::Read(map, done) => {
                    shelf.read[0] += 1;
                    if let Err(why) = done {
                        shelf.trouble.push(format!("{map}: {why}"));
                    }
                }
                Told::Looked(map, looked) => {
                    // One that was asked for before another is not wanted.
                    if shelf.looking.as_deref() == Some(&*map) {
                        shelf.looking = None;
                        shelf.looked = Some(looked.map(|l| Arc::new(*l)));
                    }
                }
            }
        }
        came
    }

    /// Takes the opened sky, or the ticked pieces of it. One step of Undo.
    /// Answers what of it did not come across.
    pub fn sky_bring(&mut self, looked: &Looked, bring: &Bring, goes: &Goes) -> Result<Vec<String>, String> {
        if !self.session.is_open() {
            return Err("Open the level first that this sky is for".to_owned());
        }
        let mine = self.level_sky().cloned();
        let sky = brought(&looked.sky, mine.as_ref(), bring);
        match goes {
            Goes::InPlace => self.level_sky_wear(sky)?,
            Goes::OnTop => {
                let Some(mine) = mine else {
                    return Err(super::environment::level_sky::NONE.to_owned());
                };
                let (ops, made) = over(&mine, &sky)?;
                self.level_sky_edit_all(&ops)?;
                self.sky_pick(made.into_iter().rev().map(Item::Layer).collect());
            }
            Goes::MySkies(name) => {
                self.sky_keep_mine(name, &sky)?;
            }
        }
        Ok(looked.notes.clone())
    }

    fn sky_mine_folder(&mut self) -> Result<PathBuf, String> {
        let sources = super::environment::level_sky::folder(self)?;
        // Beside the levels' own folders: every level of the package has it.
        Ok(sources.parent().map_or_else(|| sources.clone(), |all| all.join("skies")))
    }

    /// Puts `sky` in the package under `name`, in words that can be a file's.
    pub fn sky_keep_mine(&mut self, name: &str, sky: &Sky) -> Result<String, String> {
        let plain: String = name.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ')).take(56).collect();
        let plain = plain.trim().to_owned();
        if plain.is_empty() {
            return Err("Give it a name of letters and digits".to_owned());
        }
        let at = self.sky_mine_folder()?.join(format!("{plain}.json"));
        let text = serde_json::to_vec_pretty(sky).map_err(|e| e.to_string())?;
        if let Some(folder) = at.parent() {
            std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        }
        content::store::write_atomic(&at, &text).map_err(|e| format!("{}: {e}", at.display()))?;
        Ok(plain)
    }

    /// The skies the package keeps, by name.
    pub fn sky_mine(&mut self) -> Vec<String> {
        let Ok(folder) = self.sky_mine_folder() else { return Vec::new() };
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|f| f.path());
        let json = files.filter(|p| p.extension().is_some_and(|e| e == "json"));
        let mut names: Vec<String> = json.filter_map(|p| Some(p.file_stem()?.to_string_lossy().into_owned())).collect();
        names.sort();
        names
    }

    /// Gives the level one of them, in place of its own. One step of Undo.
    pub fn sky_wear_mine(&mut self, name: &str) -> Result<(), String> {
        let at = self.sky_mine_folder()?.join(format!("{name}.json"));
        let said = |e: &dyn std::fmt::Display| format!("{}: {e}", at.display());
        let sky: Sky = serde_json::from_slice(&std::fs::read(&at).map_err(|e| said(&e))?).map_err(|e| said(&e))?;
        sky.check().map_err(|e| said(&e))?;
        self.level_sky_wear(sky)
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

#[cfg(test)]
#[path = "sky_shelf_tests.rs"]
mod tests;
