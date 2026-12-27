//! The shelf's reading side: a thread that opens the disc's levels, and what
//! the window asks of it and takes in. The page cuts no level, so it has none
//! of this.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use sky_edit::{GameCut, Kind, Layer, Piece, Sky};
use skybox::Entry;

use super::{Looked, Shelved, State, tile_of};
use crate::app::map_pack::Picture;
use crate::app::sky_scene::{NO_DISC, Shown, Skies};
use crate::app::{App, light_sets, new_map, sky_outside};

/// How many skies stay open at once: the one that is looked at and the last
/// the pointer went over.
const OPEN: usize = 4;

pub(super) enum Ask {
    /// Every piece of these maps, in their order.
    Shelve(Vec<String>),
    /// The sky of a map: its first with no path.
    Look { map: String, path: Option<String> },
}

pub(super) enum Told {
    Pieces(Vec<Entry>),
    Tile(GameCut, Picture),
    /// A map is read, or was not for this reason.
    Read(String, Result<(), String>),
    Looked(String, Result<Box<Looked>, String>),
}

/// The two ends of what is said to the thread and by it.
#[derive(Default)]
pub(super) struct Reader {
    pub ask: Option<Sender<Ask>>,
    pub told: Option<Receiver<Told>>,
}

fn alone(piece: Piece) -> Sky {
    let layers = vec![Layer::new("piece", Kind::Piece(piece))];
    Sky { layers, turn: 0.0, ..Sky::default() }
}

/// The thread's side: does what is asked until nobody listens.
pub(super) fn work(skies: &Skies, asked: &Receiver<Ask>, tell: &Sender<Told>) {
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
    let paint = sky_outside::paint_of(&opened.sky, 12.0, sky_edit::Pictures::default(), 256)?;
    let mut notes = opened.notes;
    notes.extend(shown.scene.missing.iter().map(|(id, why)| format!("{id}: {why}")));
    let each = shown.scene.pieces.iter().zip(&shown.paints).filter_map(|(piece, paint)| {
        let one = Shown { scene: skybox::Scene { pieces: vec![piece.clone()], ..skybox::Scene::default() }, paints: vec![paint.clone()] };
        Some((piece.id.clone(), Arc::new(tile_of(&one)?)))
    });
    let tiles = each.collect();
    Ok(Looked { map: map.to_owned(), path, sky: opened.sky, notes, shown: Arc::new(shown), paint: Arc::new(paint), tiles })
}

impl App {
    /// Another disc was opened, or this one was closed.
    pub(in crate::app) fn forget_sky_shelf(&mut self) {
        self.sky_shelf = State::default();
    }

    fn sky_reader(&mut self) -> Result<Sender<Ask>, String> {
        if let Some(ask) = &self.sky_shelf.reader.ask {
            return Ok(ask.clone());
        }
        let source = self.source().ok_or(NO_DISC)?;
        let skies = Skies::new(new_map::reader(source));
        let ((ask, asked), (tell, told)) = (channel(), channel());
        let thread = std::thread::Builder::new().name("sky-shelf".into());
        thread.spawn(move || work(&skies, &asked, &tell)).map_err(|e| format!("The skies cannot be read: {e}"))?;
        (self.sky_shelf.reader.ask, self.sky_shelf.reader.told) = (Some(ask.clone()), Some(told));
        Ok(ask)
    }

    /// The levels a sky can be opened from, the open one first.
    pub fn sky_maps(&self) -> Vec<String> {
        let own = light_sets::map_of(self);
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
        if self.sky_looked(map).is_some() || self.sky_shelf.looking.as_deref() == Some(map) {
            return Ok(());
        }
        let ask = self.sky_reader()?;
        self.sky_shelf.looking = Some(map.to_owned());
        ask.send(Ask::Look { map: map.to_owned(), path: None }).map_err(|_| "The skies are not read any more. Open the disc again".to_owned())
    }

    /// Takes in what the thread has read. Whether anything came.
    pub fn sky_shelf_tick(&mut self) -> bool {
        let shelf = &mut self.sky_shelf;
        let Some(told) = &shelf.reader.told else { return false };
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
                        if shelf.looked.len() >= OPEN {
                            shelf.looked.remove(0);
                        }
                        shelf.looked.push((map, looked.map(|l| Arc::new(*l))));
                    }
                }
            }
        }
        came
    }
}
