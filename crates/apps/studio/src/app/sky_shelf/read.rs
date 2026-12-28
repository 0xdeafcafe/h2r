//! The shelf's reading side: what is read of the disc one thing at a time
//! ([`Worker`]), and what the window asks of it and takes in. Natively a
//! thread does the work. The page has none: it does one thing a frame while
//! the Skybox is in front, and one whose level is still on its way again in
//! the next.

use std::collections::VecDeque;
use std::sync::Arc;
#[cfg(feature = "native")]
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

use sky_edit::GameCut;
use skybox::Entry;

use super::{Looked, Shelved, State, tile_of};
use crate::app::art_reads::is_reading;
use crate::app::map_pack::Picture;
#[cfg(feature = "native")]
use crate::app::new_map;
use crate::app::sky_scene::{NO_DISC, Shown, Skies};
use crate::app::{App, sky_outside};

/// How many skies stay open at once: the one that is looked at and the last
/// the pointer went over.
const OPEN: usize = 4;
/// The hour a sky of the game's is looked at.
const NOON: f32 = 12.0;

pub(super) enum Ask {
    /// Every piece of these maps, in their order.
    Shelve(Vec<String>),
    /// The sky of a map: its first with no path.
    Look { map: String, path: Option<String>, hour: Option<u8> },
}

pub(super) enum Told {
    Pieces(Vec<Entry>),
    Tile(GameCut, Picture, Vec<[u32; 2]>),
    /// A map is read, or was not for this reason.
    Read(String, Result<(), String>),
    Looked(String, Option<u8>, Result<Box<Looked>, String>),
}

/// The two ends of what is said to the thread and by it.
#[cfg(feature = "native")]
#[derive(Default)]
pub(super) struct Reader {
    pub ask: Option<Sender<Ask>>,
    pub told: Option<Receiver<Told>>,
}

/// What does the work in the page, and which disc it reads
/// (`web::start::Start::discs`).
#[cfg(not(feature = "native"))]
#[derive(Default)]
pub(super) struct Reader {
    worker: Option<Worker>,
    disc: u32,
}

/// Does what is asked, one thing at a time.
pub(super) struct Worker {
    skies: Skies,
    looks: VecDeque<(String, Option<String>, Option<u8>)>,
    maps: VecDeque<String>,
    /// The pieces that are still to be drawn, of the map read last.
    tiles: Vec<GameCut>,
}

impl Worker {
    pub fn new(skies: Skies) -> Worker {
        Worker { skies, looks: VecDeque::new(), maps: VecDeque::new(), tiles: Vec::new() }
    }

    pub fn ask(&mut self, ask: Ask) {
        match ask {
            Ask::Shelve(maps) => self.maps.extend(maps),
            Ask::Look { map, path, hour } => self.looks.push_back((map, path, hour)),
        }
    }

    pub fn is_idle(&self) -> bool {
        self.looks.is_empty() && self.maps.is_empty() && self.tiles.is_empty()
    }

    /// Does the next thing and says what came of it: nothing while its level
    /// is on its way, and then it is still the next. What somebody waits for
    /// goes before the rest of the shelf.
    pub fn step(&mut self) -> Vec<Told> {
        if let Some((map, path, hour)) = self.looks.front() {
            let looked = look(&self.skies, map, path.as_deref(), *hour);
            if waits(&looked) {
                return Vec::new();
            }
            let Some((map, _, hour)) = self.looks.pop_front() else { return Vec::new() };
            self.skies.forget();
            return vec![Told::Looked(map, hour, looked.map(Box::new))];
        }
        if !self.tiles.is_empty() {
            let drawn = self.skies.each_alone(&self.tiles, NOON);
            if drawn.iter().any(|one| waits(one) || one.as_ref().is_ok_and(|s| !s.reading.is_empty())) {
                return Vec::new();
            }
            // The pictures of this map are not needed again.
            self.skies.forget();
            let cuts = std::mem::take(&mut self.tiles).into_iter().zip(drawn);
            return cuts.filter_map(|(cut, shown)| {
                let shown = shown.ok()?;
                Some(Told::Tile(cut, tile_of(&shown)?, super::dimensions(&shown, 0)))
            }).collect();
        }
        let Some(map) = self.maps.front() else { return Vec::new() };
        let read = self.skies.library(map);
        if waits(&read) {
            return Vec::new();
        }
        let Some(map) = self.maps.pop_front() else { return Vec::new() };
        let mut said = Vec::new();
        if let Ok(entries) = &read {
            self.tiles = entries.iter().map(|e| e.cut.clone()).collect();
            said.push(Told::Pieces(entries.to_vec()));
        }
        said.push(Told::Read(map, read.map(drop)));
        said
    }
}

fn waits<T>(read: &Result<T, String>) -> bool {
    read.as_ref().is_err_and(|why| is_reading(why))
}

/// The thread: does what is asked until nobody listens.
#[cfg(feature = "native")]
pub(super) fn work(skies: Skies, asked: &Receiver<Ask>, tell: &Sender<Told>) {
    let mut worker = Worker::new(skies);
    loop {
        if worker.is_idle() {
            match asked.recv() {
                Ok(ask) => worker.ask(ask),
                Err(_) => return,
            }
        }
        loop {
            match asked.try_recv() {
                Ok(ask) => worker.ask(ask),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        for said in worker.step() {
            if tell.send(said).is_err() {
                return;
            }
        }
    }
}

/// The sky `path` of `map` with each part of it a piece, and a picture of
/// each.
fn look(skies: &Skies, map: &str, path: Option<&str>, hour: Option<u8>) -> Result<Looked, String> {
    let (opened, path, shown) = skies.look(map, path, hour)?;
    let at = hour.map_or_else(|| opened.sky.day.hour(0.0), f32::from);
    let paint = sky_outside::paint_of(&opened.sky, at, sky_edit::Pictures::default(), 256)?;
    let mut notes = opened.notes.clone();
    notes.extend(shown.scene.missing.iter().map(|(id, why)| format!("{id}: {why}")));
    let each = shown.scene.pieces.iter().zip(&shown.paints).filter_map(|(piece, paint)| {
        let scene = skybox::Scene { pieces: vec![piece.clone()], ..skybox::Scene::default() };
        let one = Shown { scene, paints: vec![paint.clone()], ..Shown::default() };
        Some((piece.id.clone(), Arc::new(tile_of(&one)?)))
    });
    let tiles = each.collect();
    Ok(Looked { map: map.to_owned(), path, hour, opened, notes, shown: Arc::new(shown), paint: Arc::new(paint), tiles })
}

impl State {
    /// Puts away something that was read.
    fn take_in(&mut self, said: Told) {
        match said {
            Told::Pieces(entries) => self.pieces.extend(entries.into_iter().map(|entry| Shelved { entry, tile: None, pictures: Vec::new() })),
            Told::Tile(cut, tile, sizes) => {
                if let Some(piece) = self.pieces.iter_mut().find(|p| p.entry.cut == cut) {
                    piece.tile = Some(Arc::new(tile));
                    piece.pictures = sizes;
                }
            }
            Told::Read(map, done) => {
                self.read[0] += 1;
                if let Err(why) = done {
                    self.trouble.push(format!("{map}: {why}"));
                }
            }
            Told::Looked(map, hour, looked) => {
                // One that was asked for before another is not wanted.
                if self.looking.as_ref().is_some_and(|(of, at)| *of == map && *at == hour) {
                    self.looking = None;
                    if self.looked.len() >= OPEN {
                        self.looked.remove(0);
                    }
                    self.looked.push(((map, hour), looked.map(|l| Arc::new(*l))));
                }
            }
        }
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Another disc was opened, or this one was closed.
    #[cfg(feature = "native")]
    pub(in crate::app) fn forget_sky_shelf(&mut self) {
        self.sky_shelf = State::default();
    }

    /// Asks the thread, which begins with the first.
    #[cfg(feature = "native")]
    fn sky_ask(&mut self, what: Ask) -> Result<(), String> {
        const GONE: &str = "The skies are not read any more. Open the disc again";
        if let Some(ask) = &self.sky_shelf.reader.ask {
            return ask.send(what).map_err(|_| GONE.to_owned());
        }
        let source = self.source().ok_or(NO_DISC)?;
        let skies = Skies::new(new_map::reader(source));
        let ((ask, asked), (tell, told)) = (channel(), channel());
        let thread = std::thread::Builder::new().name("sky-shelf".into());
        thread.spawn(move || work(skies, &asked, &tell)).map_err(|e| format!("The skies cannot be read: {e}"))?;
        let sent = ask.send(what).map_err(|_| GONE.to_owned());
        (self.sky_shelf.reader.ask, self.sky_shelf.reader.told) = (Some(ask), Some(told));
        sent
    }

    /// Asks for what [`App::sky_shelf_tick`] does.
    #[cfg(not(feature = "native"))]
    fn sky_ask(&mut self, what: Ask) -> Result<(), String> {
        self.sky_shelf_follow();
        let bytes = self.start.bytes.as_ref().ok_or(NO_DISC)?;
        let reader = &mut self.sky_shelf.reader;
        reader.worker.get_or_insert_with(|| Worker::new(Skies::in_parts(bytes.clone()))).ask(what);
        Ok(())
    }

    /// Keeps to the disc that is open: what was read of another goes, and of
    /// this one stays as its levels are opened.
    #[cfg(not(feature = "native"))]
    fn sky_shelf_follow(&mut self) {
        let disc = self.start.discs;
        if self.sky_shelf.reader.disc != disc {
            let open = self.sky_shelf.open.take();
            self.sky_shelf = State { open, reader: Reader { worker: None, disc }, ..State::default() };
        }
        if let (Some(worker), Some(bytes)) = (&self.sky_shelf.reader.worker, &self.start.bytes) {
            worker.skies.follow(bytes);
        }
    }

    /// Reads the pieces of every level's sky, once a disc.
    pub fn sky_shelve(&mut self) -> Result<(), String> {
        #[cfg(not(feature = "native"))]
        self.sky_shelf_follow();
        if self.sky_shelf.shelving {
            return Ok(());
        }
        let maps = self.sky_maps();
        let of = maps.len();
        self.sky_ask(Ask::Shelve(maps))?;
        self.sky_shelf.shelving = true;
        self.sky_shelf.read = [0, of];
        Ok(())
    }

    /// Opens the sky of `map` to look at: [`App::sky_looked`] has it once it
    /// is read.
    pub fn sky_look_into(&mut self, map: &str) -> Result<(), String> {
        let hour = self.sky_shelf.hour;
        if self.sky_looked(map).is_some() || self.sky_shelf.looking.as_ref().is_some_and(|(of, at)| of == map && *at == hour) {
            return Ok(());
        }
        self.sky_ask(Ask::Look { map: map.to_owned(), path: None, hour })?;
        self.sky_shelf.looking = Some((map.to_owned(), hour));
        Ok(())
    }

    /// Takes in what was read. Whether anything came.
    pub fn sky_shelf_tick(&mut self) -> bool {
        #[cfg(feature = "native")]
        let said: Vec<Told> = self.sky_shelf.reader.told.iter().flat_map(|told| told.try_iter()).collect();
        #[cfg(not(feature = "native"))]
        let said = {
            self.sky_shelf_follow();
            self.sky_shelf.reader.worker.as_mut().map(Worker::step).unwrap_or_default()
        };
        let came = !said.is_empty();
        said.into_iter().for_each(|said| self.sky_shelf.take_in(said));
        came
    }

    /// Tries the skies that did not open again when they are next asked for.
    pub fn sky_look_again(&mut self) {
        self.sky_shelf.looked.retain(|(_, looked)| looked.is_ok());
        #[cfg(not(feature = "native"))]
        if let Some(worker) = &self.sky_shelf.reader.worker {
            worker.skies.again();
        }
    }
}
