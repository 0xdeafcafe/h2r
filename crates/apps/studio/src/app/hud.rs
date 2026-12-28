//! The HUD editor tool's state, no UI toolkit: the map open in it (a map
//! of the source, or a converted Halo 1 package), its HUDs, the HUD shown
//! with the state it is drawn at, the selected widget, the picture and the
//! checks' findings. Edits, undo and the save live in
//! [`hud_edit::HudSession`]; docs/tools/hud-edit/hud-editor.md.

use anyhow::{Context as _, Result, anyhow};
use hud_edit::checks::{self, Finding};
use hud_edit::render::Picture;
use hud_edit::{HudSession, HudState, WidgetKey};
use map::TagId;
use tags::say::Say;

use super::TagDoc;
use super::art_reads::{Disc, Got, is_reading};
use super::hud_doc::Follow;

#[cfg(feature = "native")]
#[path = "hud_own.rs"]
mod own;
#[cfg(feature = "native")]
pub(crate) use own::hud_lines;

/// The picture of the HUD shown and its findings.
pub struct Shot {
    pub picture: Picture,
    pub findings: Vec<Finding>,
    /// Bumped on every redraw, for the texture.
    pub rev: u64,
}

/// The tool's state.
pub struct HudTool {
    pub session: Option<HudSession>,
    /// What is open: a map of the source by name, or a package's label.
    pub opened: Option<String>,
    pub state: HudState,
    pub selected: Option<WidgetKey>,
    /// Only until the first drawing. An explicit deselection stays cleared.
    pub(super) pick_on_open: bool,
    /// The open map's tags for the generic field panel: loaded with the
    /// session, its bytes mirrored from the session's widgets on every
    /// change (the session keeps the edits and their history).
    pub fields: TagDoc,
    /// The HUD of the open level or the map looked in that is drawn, whose
    /// edits are the tag document's (`super::hud_doc`).
    pub follows: Option<Follow>,
    /// Why the HUD in front did not open.
    pub why: Option<String>,
    /// The level whose HUD was last shown, and which of its HUDs.
    pub(super) last: Option<(String, String)>,
    /// The files of the map that is open, when it is read as it is needed.
    disc: Option<Disc>,
    /// Why the last read of them gave nothing.
    pub(super) unread: Option<String>,
    shot: Option<Shot>,
    /// The picture before the last change, shown while its own is read.
    stale: Option<Shot>,
    /// HUDs to draw with the one shown that are not read yet.
    waits: Vec<TagId>,
    pub(super) was: Option<hud_edit::model::Hud>,
    pub(super) before: Option<(HudState, Shot)>,
    pub(super) rev: u64,
    pub(super) steps: u64,
    /// The words its texts are drawn with, and those over the map's own.
    say: Say,
    typed: hud_edit::session::Typed,
}

impl Default for HudTool {
    fn default() -> Self {
        HudTool {
            session: None,
            opened: None,
            state: HudState::playing(),
            selected: None,
            pick_on_open: false,
            fields: TagDoc::default(),
            follows: None,
            why: None,
            last: None,
            disc: None,
            unread: None,
            shot: None,
            stale: None,
            waits: Vec::new(),
            was: None,
            before: None,
            rev: 0,
            steps: 0,
            say: Say::default(),
            typed: Default::default(),
        }
    }
}

impl HudTool {
    pub fn is_dirty(&self) -> bool {
        self.session.as_ref().is_some_and(HudSession::is_dirty)
    }
    /// The map the tool has open for itself, whose edits are its own: one
    /// that is not the level open nor one looked in. The HUD page shows it.
    pub fn own(&self) -> Option<&HudSession> {
        self.session.as_ref().filter(|_| self.follows.is_none())
    }
    /// Let go of the map that is open. The state it is drawn at stays, and
    /// which HUD of a level was last shown.
    pub(super) fn let_go(&mut self) {
        let (state, last, rev, steps) = (std::mem::take(&mut self.state), self.last.take(), self.rev, self.steps);
        let (say, typed) = (self.say, std::mem::take(&mut self.typed));
        *self = HudTool { state, last, rev, steps, say, typed, ..HudTool::default() };
    }
    /// Draw its texts with other words from now on. Whether they are others.
    pub(super) fn set_say(&mut self, say: Say) -> bool {
        self.say = say;
        self.session.as_mut().is_some_and(|s| s.set_say(say))
    }
    /// Draw `typed` in place of the map's words. Whether that is anything
    /// new.
    pub(super) fn set_typed(&mut self, typed: hud_edit::session::Typed) -> bool {
        let changed = self.typed != typed;
        if changed {
            self.typed = typed.clone();
        }
        changed && self.session.as_mut().is_some_and(|s| s.set_typed(typed))
    }
    /// Forget the picture (drawn again when next shown) and show the
    /// session's widget bytes in the field panel's document.
    pub fn redraw(&mut self) {
        self.stale = self.shot.take().or(self.stale.take());
        // Only a map of the tool's own has a document here.
        if cfg!(feature = "native") && let Some(s) = &self.session {
            for (address, bytes) in s.widget_bytes() {
                self.fields.mirror(address, bytes);
            }
        }
    }
    /// What `job` makes of the session. Where the map's bytes come as they
    /// are needed it can say [`super::art_reads::READING`] instead, and what
    /// it filled is let go of. Ask again a frame later.
    pub(super) fn read<T>(&mut self, what: &'static str, job: impl FnOnce(&mut HudSession) -> Got<T>) -> Got<T> {
        let session = self.session.as_mut().ok_or("no HUD is open")?;
        let got = match &self.disc {
            Some(disc) => disc.read((what, 0), || job(&mut *session)),
            None => job(&mut *session),
        };
        if got.is_err() {
            session.forget_read(None);
        }
        self.unread = got.as_ref().err().cloned();
        got
    }

    /// The last read's bytes are on their way.
    pub(super) fn reading(&self) -> bool {
        self.unread.as_deref().is_some_and(is_reading)
    }

    /// The HUD shown's picture, drawn when anything changed. The one before
    /// it while its bytes are on their way.
    pub fn shot(&mut self) -> Option<&Shot> {
        if self.shot.is_none() {
            let state = self.state.clone();
            let drawn = self.read("a HUD", |s| s.draw(&state).ok_or_else(|| "It has nothing to draw".to_owned()));
            let Ok(picture) = drawn else { return self.stale.as_ref().filter(|_| self.reading()) };
            self.stale = None;
            self.rev += 1;
            if self.pick_on_open && self.selected.is_none() {
                self.selected = picture.placed.iter().find(|p| p.hud == 0 && p.drawn).map(|p| p.key);
            }
            self.pick_on_open = false;
            let findings = checks::check(&picture);
            self.shot = Some(Shot {
                picture,
                findings,
                rev: self.rev,
            });
        }
        self.shot.as_ref()
    }
    /// The topmost drawn widget of the edited HUD at HUD pixel `px`.
    pub fn widget_at(&mut self, px: [f32; 2]) -> Option<WidgetKey> {
        let shot = self.shot()?;
        shot.picture
            .placed
            .iter()
            .rev()
            .filter(|w| w.hud == 0 && w.drawn)
            .find(|w| w.rect.is_some_and(|r| r.contains_point(px)))
            .map(|w| w.key)
    }
    /// The selected widget's offset in the mode shown.
    pub fn offset(&self, key: WidgetKey) -> Option<(i16, i16)> {
        let s = self.session.as_ref()?;
        Some(s.hud()?.widget(key)?.offset(self.state.mode))
    }
    /// Opens the map `make` reads, and shows its HUD `on`, else its first.
    pub(super) fn open(&mut self, name: &str, on: Option<&str>, disc: Option<Disc>, make: impl FnOnce() -> Result<HudSession>) -> Result<usize> {
        let (say, typed) = (self.say, self.typed.clone());
        let job = || -> Got<HudSession> {
            let mut s = make().map_err(|e| format!("{e:#}"))?;
            let _ = (s.set_say(say), s.set_typed(typed.clone()));
            let first = match on {
                Some(on) => s.huds.iter().find(|h| h.name == on),
                None => s.huds.first(),
            };
            if let Some(id) = first.map(|h| h.id) {
                s.select(id).map_err(|e| format!("{e:#}"))?;
            }
            Ok(s)
        };
        let opened = match &disc {
            Some(disc) => disc.read(("a map's HUDs", 0), job),
            None => job(),
        };
        self.unread = opened.as_ref().err().cloned();
        let mut s = opened.map_err(anyhow::Error::msg)?;
        let n = s.huds.len();
        self.fields = TagDoc::default();
        if cfg!(feature = "native") && let Err(e) = self.fields.load(s.map_mut()) {
            self.fields.error = Some(format!("{e}"));
        }
        self.session = Some(s);
        self.disc = disc;
        self.opened = Some(name.to_owned());
        self.waits.clear();
        self.picked();
        Ok(n)
    }

    pub fn pick(&mut self, id: TagId) -> Result<()> {
        let s = self.session.as_ref().context("open a scenario first")?;
        let (was, new) = (s.current, s.hud_by(id).is_none());
        let picked = if new {
            self.read("a HUD's pieces", |s| s.select(id).map_err(|e| format!("{e:#}"))).map_err(anyhow::Error::msg)
        } else {
            self.session.as_mut().map_or(Ok(()), |s| s.select(id))
        };
        if picked.is_err() && let Some(s) = self.session.as_mut() {
            if new {
                s.forget_read(Some(id));
            }
            s.current = was;
        }
        picked?;
        self.picked();
        Ok(())
    }

    /// Another HUD is shown: nothing is left of the last one.
    fn picked(&mut self) {
        self.pick_on_open = true;
        (self.selected, self.follows, self.was, self.before) = (None, None, None, None);
        self.redraw();
        self.stale = None;
    }

    /// Draws HUD `id` with the one shown, or no more.
    pub(super) fn with(&mut self, id: TagId, on: bool) -> Result<()> {
        self.waits.retain(|w| *w != id);
        let s = self.session.as_mut().ok_or_else(|| anyhow!("no HUD open"))?;
        if !on || s.hud_by(id).is_some() {
            return s.set_with(id, on);
        }
        let read = self.read("a HUD drawn with another", |s| s.set_with(id, true).map_err(|e| format!("{e:#}")));
        if read.is_err() && let Some(s) = self.session.as_mut() {
            s.forget_read(Some(id));
        }
        if self.reading() {
            self.waits.push(id);
            return Ok(());
        }
        read.map_err(anyhow::Error::msg)
    }

    /// Asks again for the HUDs drawn with the one shown that were not read:
    /// whether there is another now.
    pub(super) fn with_late(&mut self) -> bool {
        let Some(&id) = self.waits.first() else { return false };
        let waits = self.waits.len();
        // Why it does not read is said when it is asked for.
        let _ = self.with(id, true);
        self.waits.len() < waits
    }
}

#[cfg(test)]
#[path = "hud_tests.rs"]
mod tests;
