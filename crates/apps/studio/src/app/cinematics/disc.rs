//! A cutscene of the disc as the picture has it
//! (docs/apps/studio/cinematics.md, "Halo 2's own cutscenes"): its script,
//! with what its helpers do, as a document nobody changes, so the same
//! player shows it that shows a package cinematic. The page's own rows stay
//! the script's.
//!
//! It is made when it is first asked for, and again while a camera's clip
//! is still read from the disc.
//!
//! A package cinematic that calls scripts has the picture of those calls in
//! the same way ([`App::cinematic_calls`]): a level's own that was copied
//! leaves its helpers and its scenery to them.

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
    /// The package cinematic shown, and what its calls do.
    called: Option<Called>,
}

/// A package cinematic and what its calls do.
struct Called {
    /// The document it was made of.
    of: Cinematic,
    /// Its calls and who the build makes ([`line::calls_of`]).
    asked: Option<(Cinematic, Vec<String>)>,
    /// What those do as clips, and the picture: its document is `of` with
    /// them.
    done: Option<Result<(Cinematic, Disc), String>>,
}

/// What the picture has of a cutscene of the disc, or of a package
/// cinematic that calls scripts.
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

    /// The shown package cinematic with what its calls do. None for one
    /// that makes none.
    pub fn called(&self) -> Option<&Disc> {
        let done = self.called.as_ref()?.done.as_ref()?;
        done.as_ref().ok().map(|(_, disc)| disc)
    }

    /// Why the picture has nothing of it, or of its calls.
    pub fn why(&self) -> Option<&str> {
        if let Some((_, disc)) = &self.of {
            return disc.as_ref().err().map(String::as_str);
        }
        let done = self.called.as_ref()?.done.as_ref()?;
        done.as_ref().err().map(String::as_str)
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

impl App {
    /// Makes the shown cutscene of the disc, or what the calls of the shown
    /// package cinematic do, ready for the picture, if it is not.
    pub fn cinematic_tell(&mut self) {
        if let Some(i) = self.cinematics.shown_authored() {
            self.cinematics.disc.forget();
            self.cinematic_calls(i);
            return;
        }
        self.cinematics.disc.called = None;
        let Some(name) = self.cinematics.selected.clone() else {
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

    /// Makes what the calls of document `i` do ready for the picture: read
    /// again only when a call changed, for a drag asks in each frame.
    fn cinematic_calls(&mut self, i: usize) {
        let had = self.cinematics.disc.called.take();
        let doc = &self.cinematics.authored.docs[i];
        if had.as_ref().is_some_and(|h| h.of == *doc) {
            self.cinematics.disc.called = had;
            return;
        }
        let doc = doc.clone();
        let asked = line::calls_of(&doc);
        let done = match had.filter(|h| h.asked == asked) {
            Some(had) => had.done,
            None => asked.as_ref().map(|(calls, made)| self.cinematic_called(calls, made)),
        };
        let done = done.map(|done| {
            done.map(|(theirs, mut disc)| {
                disc.doc = line::doing(&doc, &theirs);
                (theirs, disc)
            })
        });
        self.cinematics.disc.called = Some(Called { of: doc, asked, done });
    }

    /// What the calls of a package cinematic do, their helpers' part
    /// included, read from the script a build makes of `calls`. The build
    /// makes the objects `made` before the first of them.
    fn cinematic_called(&self, calls: &Cinematic, made: &[String]) -> Result<(Cinematic, Disc), String> {
        let read = self.cinematic_piece_of(&calls.script, &calls.compiled().source);
        let mut piece = read.map_err(|e| format!("What its script calls do is not shown: {}", e.message()))?;
        piece.ticks = calls.ticks();
        let (before, theirs) = self.cinematic_whole(&piece);
        let makes = made.iter().map(|object| Call {
            tick: 0,
            track: "actor",
            call: "object_create".into(),
            args: vec![object.clone()],
            ticks: None,
            span: (0, 0),
            after_open: false,
            top: false,
        });
        let piece = self.cinematic_placed(piece.doing(makes.chain(theirs).collect()));
        let level = self.cinematics.level().cloned().unwrap_or_default();
        let mut doc = Cinematic { timeline: None, ..calls.clone() };
        // The shots, with their lenses, are the document's own.
        let cameras = Cameras::new();
        let found = Found { level: &level, lenses: &[], cameras: &cameras, picture: true };
        line::copied(&mut doc, &piece, "", &found).map_err(|e| e.message().to_owned())?;
        let disc = Disc { doc: doc.clone(), piece, before, reading: false, notes: Vec::new() };
        Ok((doc, disc))
    }

    /// `piece` with where the level has each of its actors.
    fn cinematic_placed(&self, mut piece: SetPiece) -> SetPiece {
        for a in piece.actors.iter_mut().filter(|a| a.named) {
            a.placed = self.object_named(&a.name);
        }
        piece
    }

    fn cinematic_disc(&mut self, name: &str, parts: Option<(SetPiece, Vec<Call>)>) -> Result<Disc, String> {
        let (piece, before) = match parts {
            Some(parts) => parts,
            None => {
                let piece = self.cinematic_piece(name).map_err(|e| e.message().to_owned())?;
                let (before, calls) = self.cinematic_whole(&piece);
                (self.cinematic_placed(piece.doing(calls)), before)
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
