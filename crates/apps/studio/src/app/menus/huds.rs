//! The HUDs there are to open, each with a small picture of it: those of the
//! level that is open, or, where it draws none, those of a level of the disc.

use std::collections::BTreeMap;
use std::sync::Arc;
#[cfg(feature = "native")]
use std::sync::mpsc::{self, TryRecvError};

use hud_edit::{HudSession, HudState};
#[cfg(feature = "native")]
use editor_core::map_groups::MapGroup;

use crate::app::App;
use crate::app::map_pack::Picture;

/// A HUD of the map they are read from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// Who it is drawn for: players, weapons, vehicles.
    pub of: &'static str,
    /// It has no piece, so there is nothing of it to see.
    pub empty: bool,
}

/// A small picture, by the number it is on the GPU as.
#[derive(Clone, Debug)]
pub struct Drawn {
    pub id: u64,
    pub picture: Result<Arc<Picture>, String>,
}

/// The pictures drawn so far, and the map they are of.
#[derive(Default)]
pub struct Small {
    #[cfg(feature = "native")]
    open: Option<(String, Result<HudSession, String>)>,
    /// The one a thread is opening.
    #[cfg(feature = "native")]
    opening: Option<(String, mpsc::Receiver<Result<HudSession, String>>)>,
    /// By their name, and by the edits they were drawn with.
    drawn: BTreeMap<String, (u64, Drawn)>,
    count: u64,
}

impl Small {
    /// Another map, or other words: none of them stands.
    pub(crate) fn forget(&mut self) {
        self.drawn.clear();
    }

    fn keep(&mut self, name: &str, rev: u64, picture: Result<Arc<Picture>, String>) {
        self.count += 1;
        self.drawn.insert(name.to_owned(), (rev, Drawn { id: self.count, picture }));
    }
}

/// `from` at half its size.
pub(crate) fn half(from: &hud_edit::render::Canvas) -> Picture {
    let (width, height) = (from.width / 2, from.height / 2);
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            for c in 0..4 {
                let at = |dx: u32, dy: u32| u32::from(from.rgba[(((y * 2 + dy) * from.width + x * 2 + dx) * 4 + c) as usize]);
                rgba.push(((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4) as u8);
            }
        }
    }
    Picture { width, height, rgba }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// HUD `name` of the open level draws something.
    pub(crate) fn hud_draws(&self, name: &str) -> bool {
        self.hud_pieces_of(name).is_none_or(|n| n > 0)
    }

    /// The drawing small HUD `name` was made of last.
    pub(super) fn menus_hud_rev(&self, name: &str) -> u64 {
        let tag = crate::app::tag_api::find_tag(&self.tags, &format!("nhdt:{name}"));
        tag.filter(|id| self.tags.is_changed(*id)).map_or(0, |_| self.tags.rev())
    }

    /// The picture of HUD `name`, once it is drawn.
    pub fn menus_hud_small(&self, name: &str) -> Option<Drawn> {
        let (rev, drawn) = self.menus.huds.drawn.get(name)?;
        (*rev == self.menus_hud_rev(name)).then(|| drawn.clone())
    }
}

#[cfg(feature = "native")]
#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The map the HUDs that are listed are of: the one the page has open for
    /// itself, the level that is open while it draws one, else a level of the
    /// disc.
    pub fn menus_hud_map(&self) -> Option<String> {
        if self.hud.own().is_some() {
            return self.hud.opened.clone();
        }
        let level = self.loaded_map().map(str::to_owned);
        let draws = self.tags.tags().iter().any(|t| &t.group.0 == b"nhdt" && self.hud_draws(&t.name));
        if level.is_some() && draws {
            return level;
        }
        let maps = self.halo2_map_entries();
        let of = |group: MapGroup| maps.iter().find(|m| m.group == group).map(|m| m.stem.to_owned());
        of(MapGroup::Multiplayer).or_else(|| of(MapGroup::Campaign)).or(level)
    }

    /// Opens the map they are read from, unless it is. In the window a thread
    /// does, and there is nothing until it has.
    fn menus_hud_open(&mut self) -> Option<&mut HudSession> {
        let map = self.menus_hud_map()?;
        self.menus_hud_opened(&map);
        if self.menus.huds.open.as_ref().is_none_or(|(open, _)| *open != map) {
            if self.menus.huds.opening.is_some() {
                crate::perf::keep_drawing("opening the map the HUDs are of");
                return None;
            }
            let own = self.hud.own().map(|s| s.source.clone());
            let level = self.session.source().cloned().filter(|_| self.loaded_map() == Some(map.as_str()));
            let source = own.or(level).map(Ok).or_else(|| self.map_location(&map).map(|s| s.map_err(|e| e.to_string())));
            let source = source.unwrap_or_else(|| Err("its map is not on the disc".to_owned())).map(|s| self.hud_source(s));
            let name = map.clone();
            let open = move || {
                crate::perf::reads_files("the map the HUDs are of");
                source.and_then(|s| HudSession::open(s, &name).map_err(|e| format!("{e:#}")))
            };
            if !self.aside() {
                self.menus.huds.forget();
                self.menus.huds.open = Some((map, open()));
            } else {
                let (tx, rx) = mpsc::channel();
                let run = move || {
                    // Nobody listens once Studio closes.
                    let _ = tx.send(open());
                    crate::app::new_map::wake();
                };
                // With no thread to be had it is asked again the next frame.
                if std::thread::Builder::new().name("studio-hud-map".into()).spawn(run).is_ok() {
                    self.menus.huds.opening = Some((map, rx));
                }
                return None;
            }
        }
        self.menus.huds.open.as_mut()?.1.as_mut().ok()
    }

    /// Takes the map a thread has opened, if it is still `map` that is asked
    /// for. An agent's call waits for it.
    fn menus_hud_opened(&mut self, map: &str) {
        let wait = !self.aside();
        let huds = &mut self.menus.huds;
        let Some((of, rx)) = huds.opening.take_if(|(of, _)| of.as_str() == map) else {
            huds.opening = None;
            return;
        };
        let got = if wait { rx.recv().map_err(|_| TryRecvError::Disconnected) } else { rx.try_recv() };
        let session = match got {
            Err(TryRecvError::Empty) => return huds.opening = Some((of, rx)),
            Err(TryRecvError::Disconnected) => Err("reading its map stopped; the Log says why".to_owned()),
            Ok(session) => session,
        };
        huds.forget();
        huds.open = Some((of, session));
    }

    /// Whether the map they are read from is still being opened.
    pub fn menus_huds_reading(&self) -> bool {
        self.menus.huds.opening.is_some()
    }

    /// Why there are none to list, when their map did not open.
    pub fn menus_huds_why(&self) -> Option<&str> {
        self.menus.huds.open.as_ref()?.1.as_ref().err().map(String::as_str)
    }

    /// The HUDs there are to open.
    pub fn menus_huds(&mut self) -> Vec<Entry> {
        let level = self.menus_hud_map().as_deref() == self.loaded_map();
        let Some(session) = self.menus_hud_open() else { return Vec::new() };
        let all: Vec<(String, &'static str)> = session.huds.iter().map(|h| (h.name.clone(), h.category())).collect();
        all.into_iter().map(|(name, of)| Entry { empty: level && !self.hud_draws(&name), name, of }).collect()
    }

    /// `draw` with HUD `name` picked in the map they are read from, with its
    /// edits and the words there are. Nothing while the map is on its way.
    pub(super) fn menus_hud_with<T>(&mut self, name: &str, draw: impl FnOnce(&mut HudSession) -> Result<T, String>) -> Option<Result<T, String>> {
        let (say, typed) = (self.menus.said(), self.menus_hud_words());
        let edited = (self.menus_hud_rev(name) > 0).then(|| self.hud_widgets_of(name)).flatten();
        if self.menus_hud_open().is_none() {
            if self.menus_huds_reading() {
                return None;
            }
            return Some(Err(self.menus_huds_why().unwrap_or("There is no map to read it from").to_owned()));
        }
        let session = self.menus_hud_open()?;
        let _ = (session.set_say(say), session.set_typed(typed));
        Some((|| {
            let id = session.huds.iter().find(|h| h.name == name).map(|h| h.id).ok_or("the map has no such HUD")?;
            session.select(id).map_err(|e| format!("{e:#}"))?;
            if let Some((widgets, strings)) = edited {
                session.adopt(id, widgets, strings).map_err(|e| format!("{e:#}"))?;
            }
            draw(session)
        })())
    }
}

/// The one map that is open has them, and the page reads it as it goes.
#[cfg(not(feature = "native"))]
#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub fn menus_hud_map(&self) -> Option<String> {
        self.loaded_map().map(str::to_owned)
    }

    pub fn menus_huds_reading(&self) -> bool {
        false
    }

    pub fn menus_huds_why(&self) -> Option<&str> {
        None
    }

    pub fn menus_huds(&mut self) -> Vec<Entry> {
        let of = |name: &str| self.hud.session.as_ref().and_then(|s| s.huds.iter().find(|h| h.name == name)).map_or("HUDs", |h| h.category());
        let all = self.tags.tags().iter().filter(|t| &t.group.0 == b"nhdt");
        all.map(|t| Entry { name: t.name.clone(), of: of(&t.name), empty: !self.hud_draws(&t.name) }).collect()
    }

    /// `draw` with HUD `name` picked in the map that is open. Nothing while
    /// its bytes are on their way: it is asked for again until they are here.
    pub(super) fn menus_hud_with<T>(&mut self, name: &str, draw: impl FnOnce(&mut HudSession) -> Result<T, String>) -> Option<Result<T, String>> {
        if self.hud.session.is_none() {
            self.hud_show_tag(name);
        }
        let drawn = self.hud.read("a HUD to look at", |s| {
            let was = s.current;
            let id = s.huds.iter().find(|h| h.name == name).map(|h| h.id).ok_or("the map has no such HUD")?;
            let drawn = s.select(id).map_err(|e| format!("{e:#}")).and_then(|()| draw(s));
            s.current = was;
            drawn
        });
        (!self.hud.reading()).then_some(drawn)
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Draws the small picture of HUD `name`.
    pub fn menus_hud_draw(&mut self, name: &str) {
        let rev = self.menus_hud_rev(name);
        let drawn = self.menus_hud_with(name, |session| {
            let picture = session.draw(&HudState::playing()).ok_or("It has nothing to draw")?;
            Ok(Arc::new(half(&picture.canvas)))
        });
        if let Some(drawn) = drawn {
            self.menus.huds.keep(name, rev, drawn);
        }
    }
}
