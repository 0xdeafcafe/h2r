//! A cutscene of the disc as the picture has it
//! (docs/apps/studio/cinematics.md, "Halo 2's own cutscenes"): its script,
//! with what its helpers do, as a document nobody changes, so the same
//! player shows it that shows a package cinematic. The page's own rows stay
//! the script's.
//!
//! It is made when it is first asked for, and again while a camera's clip
//! is still read from the disc.

use ::workspace::cinematic::play::View;
use ::workspace::cinematic::{Cinematic, Player};
use hs::cinematic::level::Flag;

use super::line::{self, Cameras, Found};
use super::set_piece::{Call, SetPiece};
use super::told::{self, Light};
use crate::app::App;

/// The cutscene shown, once it was asked for.
#[derive(Default)]
pub(crate) struct Shown {
    of: Option<(String, Result<Disc, String>)>,
}

/// What the picture has of a cutscene of the disc.
pub(crate) struct Disc {
    pub doc: Cinematic,
    /// With its helpers' calls.
    piece: SetPiece,
    /// What ran before it.
    before: Vec<Call>,
    /// A camera's clip is still read.
    pub reading: bool,
    /// What the picture has not got, and why.
    pub notes: Vec<String>,
}

/// The cameras of a cutscene's animated shots.
#[derive(Default)]
pub(super) struct Sampled {
    pub keys: Cameras,
    pub reading: bool,
    pub notes: Vec<String>,
}

impl Shown {
    /// It is made again: its source or the level changed.
    pub fn forget(&mut self) {
        self.of = None;
    }

    pub fn disc(&self) -> Option<&Disc> {
        self.of.as_ref()?.1.as_ref().ok()
    }

    /// Why the picture has nothing of it.
    pub fn why(&self) -> Option<&str> {
        self.of.as_ref()?.1.as_ref().err().map(String::as_str)
    }

    /// The camera of cutscene `name` at `tick`.
    pub fn view(&self, name: &str, tick: u32) -> Option<View> {
        let (of, disc) = self.of.as_ref()?;
        let disc = disc.as_ref().ok().filter(|_| of.eq_ignore_ascii_case(name))?;
        Player::new(&disc.doc).ok()?.at(f64::from(tick)).camera
    }
}

impl Disc {
    /// Whether the game's black bars are up.
    pub fn bars(&self, tick: u32) -> bool {
        told::bars(&self.before, &self.piece.calls, tick)
    }

    /// Whether the object `name` is there to be seen.
    pub fn there(&self, name: &str, tick: u32) -> bool {
        told::there(name, &self.before, &self.piece.calls, tick)
    }

    /// The light it has on.
    pub fn light(&self, tick: u32) -> Option<Light> {
        told::light(&self.before, &self.piece.calls, tick)
    }

    /// Where a teleport by `tick` has put `actor`, and which way it faces.
    pub fn teleported(&self, actor: &str, tick: u32, flags: &[Flag]) -> Option<([f64; 3], f64)> {
        let him = self.piece.actors.iter().find(|a| a.name.eq_ignore_ascii_case(actor))?;
        let put = him.cues.iter().rev().find(|c| c.call == "object_teleport" && c.tick <= tick)?;
        let flag = flags.iter().find(|f| put.source.as_deref().is_some_and(|s| f.name.eq_ignore_ascii_case(s)))?;
        Some((flag.position.map(f64::from), f64::from(flag.facing[0])))
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Makes the shown cutscene of the disc ready for the picture, if it is
    /// not.
    pub fn cinematic_tell(&mut self) {
        let shown = self.cinematics.selected.clone().filter(|_| self.cinematics.shown_authored().is_none());
        let Some(name) = shown else {
            self.cinematics.disc.forget();
            return;
        };
        let had = self.cinematics.disc.of.take().filter(|(of, _)| *of == name).map(|(_, disc)| disc);
        let mut disc = match had {
            Some(Ok(disc)) if disc.reading => self.cinematic_disc(&name, Some((disc.piece, disc.before))),
            Some(disc) => disc,
            None => self.cinematic_disc(&name, None),
        };
        // A camera point of the level that is dragged takes its shot along.
        if let (Ok(disc), Some(level)) = (&mut disc, self.cinematics.level()) {
            for p in &mut disc.doc.points {
                if let Some(now) = level.point(&p.name).map(|i| &level.points[i]) {
                    (p.position, p.orientation) = (now.position, now.orientation);
                }
            }
        }
        self.cinematics.disc.of = Some((name, disc));
    }

    fn cinematic_disc(&mut self, name: &str, parts: Option<(SetPiece, Vec<Call>)>) -> Result<Disc, String> {
        let (piece, before) = match parts {
            Some(parts) => parts,
            None => {
                let piece = self.cinematic_piece(name).map_err(|e| e.message().to_owned())?;
                let (before, calls) = self.cinematic_whole(&piece);
                let mut piece = piece.doing(calls);
                for a in piece.actors.iter_mut().filter(|a| a.named) {
                    a.placed = self.object_named(&a.name);
                }
                (piece, before)
            }
        };
        let Sampled { keys, reading, mut notes } = self.cinematic_cameras(&piece);
        let level = self.cinematics.level().cloned().unwrap_or_default();
        notes.extend(level.unread.iter().map(|why| format!("The level does not give {why}")));
        let mut doc = Cinematic::new(name, &self.cinematic_map().ok_or("No level is open")?);
        let lenses = told::lenses(&before, &piece.calls);
        let found = Found { level: &level, lenses: &lenses, cameras: &keys, picture: true };
        line::copied(&mut doc, &piece, "", &found).map_err(|e| e.message().to_owned())?;
        Ok(Disc { doc, piece, before, reading, notes })
    }

    /// What ran before a cutscene, and its calls with its helpers'.
    pub(super) fn cinematic_whole(&self, piece: &SetPiece) -> (Vec<Call>, Vec<Call>) {
        let scripts = |n: &str| self.cinematic_piece(n).ok();
        let callers = |n: &str| self.cinematic_callers(n);
        (told::before(&piece.name, &callers, &scripts), told::whole(piece, &scripts))
    }

    /// The scripts that call or wake script `name`, but for itself.
    fn cinematic_callers(&self, name: &str) -> Vec<String> {
        let Ok(listed) = self.scripts_loaded() else { return Vec::new() };
        let calls = [format!("({name})"), format!("(wake {name})")];
        let scripts = listed.entries.iter().filter(|e| e.kind != "global" && !e.source.name.eq_ignore_ascii_case(name));
        let calling = scripts.filter(|e| calls.iter().any(|c| e.source.source.contains(c)));
        calling.map(|e| e.source.name.clone()).collect()
    }
}
