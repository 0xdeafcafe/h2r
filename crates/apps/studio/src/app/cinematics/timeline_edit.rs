//! The timeline's edits and its play (docs/apps/studio/cinematics.md, "The
//! timeline"): a shot's cut style and travel and a call moved in time,
//! each a source edit compiled as a shot's retime is; an item picked and
//! focused; Studio's own play of the shown cutscene with the viewport
//! following its camera; the main menu's flythrough opened; placements
//! pinned as prop tracks.

use ::timeline::host_clock::Instant;

use scenario_edit::BlockKind;

use super::set_piece::edit::{self, CutStyle};
use super::timeline::{self, Target};
use super::{Landed, Refusal};
#[cfg(feature = "native")]
use super::{MENU_MAP, MENU_SCRIPT};
#[cfg(feature = "native")]
use crate::app::Action;

#[cfg_attr(test, heard_macro::heard)]
impl crate::app::App {
    /// Give shot `shot` of cutscene `name` `travel` ticks of travel.
    pub fn cinematic_set_travel(&mut self, name: &str, shot: usize, travel: u32) -> Result<Landed, Refusal> {
        self.sync_cinematics();
        if self.cinematics.authored.doc(name).is_some() {
            return self.cinematic_authored_travel(name, shot, travel);
        }
        let source = self.cinematic_source(name)?;
        let piece = self.cinematic_piece(name)?;
        if piece.shots.get(shot).is_some_and(|s| s.travel == Some(travel)) {
            return Err(Refusal::Params(format!("shot {shot} already travels {travel} ticks")));
        }
        let new = edit::set_travel(&source, &piece, shot, travel).map_err(Refusal::Params)?;
        self.cinematic_source_edit(&piece.name, new)
    }

    /// Give shot `shot` of cutscene `name` cut style `style`.
    pub fn cinematic_set_style(&mut self, name: &str, shot: usize, style: CutStyle) -> Result<Landed, Refusal> {
        self.sync_cinematics();
        let source = self.cinematic_source(name)?;
        let piece = self.cinematic_piece(name)?;
        if self.cinematics.authored.doc(name).is_some() {
            // A package cinematic's style is its shot's travel in the document.
            let s = piece.shots.get(shot).ok_or_else(|| Refusal::Params(format!("no shot {shot} in {name}")))?;
            let travel = style.travel(s.ticks, s.travel).ok_or_else(|| Refusal::Params("a shot's style is cut, ease or travel".into()))?;
            return self.cinematic_authored_travel(name, shot, travel);
        }
        let new = edit::set_style(&source, &piece, shot, style).map_err(Refusal::Params)?;
        if new == source {
            return Err(Refusal::Params(format!("shot {shot} is already {}", style.name())));
        }
        self.cinematic_source_edit(&piece.name, new)
    }

    /// Move the call at `span` of cutscene `name` to `tick`.
    pub fn cinematic_move_call(&mut self, name: &str, span: (usize, usize), tick: u32) -> Result<Landed, Refusal> {
        self.sync_cinematics();
        if self.cinematics.authored.doc(name).is_some() {
            return Err(Refusal::Refused(format!(
                "{name} is a package cinematic: its calls follow its shots (cine.set {{shot, ticks}}) and titles (cinematic.title.set {{tick}})"
            )));
        }
        let source = self.cinematic_source(name)?;
        let piece = self.cinematic_piece(name)?;
        let scripts = self.script_names();
        let is_script = |n: &str| scripts.iter().any(|s| s.eq_ignore_ascii_case(n));
        let script = piece.name.clone();
        let facts = &self.cinematics.facts;
        let reread = |s: &str| facts.with(&is_script, |l| super::set_piece::read_in(s, &script, l));
        let new = edit::move_call(&source, &piece, span, tick, &reread).map_err(Refusal::Params)?;
        if new == source {
            return Err(Refusal::Params(format!("the call is already at {tick}")));
        }
        self.cinematic_source_edit(&piece.name, new)
    }

    /// The shown cutscene's tracks (`timeline::tracks`), when it reads.
    pub fn cinematic_tracks(&self) -> Option<Vec<timeline::Track>> {
        let piece = self.cinematics.piece()?;
        let flags = self.cinematics.level().map(|l| l.flags.as_slice()).unwrap_or(&[]);
        let source = self.cinematic_source(&piece.name).ok();
        Some(timeline::tracks(piece, flags, source.as_deref()))
    }

    /// Pick `target` for the side panel and focus it: a shot puts the
    /// playhead at its start and picks its camera point; a point picks
    /// it; a flag or an actor frames where it stands; a call puts the
    /// playhead at its tick.
    pub fn cinematic_pick(&mut self, target: Option<Target>) {
        self.sync_cinematics();
        self.cinematics.picked = target.clone();
        let Some(target) = target else {
            return;
        };
        let point = |app: &Self, name: &str| app.cinematics.level().and_then(|l| l.point(name));
        match &target {
            Target::Shot(index, name) => {
                if let Some(start) = self.cinematics.piece().and_then(|p| p.shots.get(*index)).map(|s| s.start) {
                    let _ = self.cinematic_scrub(start);
                }
                if let Some(i) = name.as_deref().and_then(|n| point(self, n)) {
                    self.cinematics.point = Some(i);
                }
            }
            Target::Point(name) => {
                if let Some(i) = point(self, name) {
                    self.cinematics.point = Some(i);
                }
            }
            Target::Flag(name) => {
                let at = self
                    .cinematics
                    .level()
                    .and_then(|l| l.flags.iter().find(|f| f.name.eq_ignore_ascii_case(name)))
                    .map(|f| f.position);
                if let Some(p) = at {
                    self.cinematic_frame(p);
                }
            }
            Target::Actor(name) => self.cinematic_focus_actor(name),
            Target::Call(span) => {
                let hit = self
                    .cinematics
                    .piece()
                    .and_then(|p| p.calls.iter().find(|c| c.span == *span))
                    .map(|c| (c.tick, c.args.first().cloned()));
                if let Some((tick, first)) = hit {
                    let _ = self.cinematic_scrub(tick);
                    // An actor's call focuses the actor.
                    if let Some(a) = first
                        && self.cinematics.piece().is_some_and(|p| p.actors.iter().any(|x| x.name == a))
                    {
                        self.cinematic_focus_actor(&a);
                    }
                }
            }
        }
        self.cinematic_show();
    }

    /// Select actor `name`'s placement (when its object name places one)
    /// and frame where it stands at the playhead.
    fn cinematic_focus_actor(&mut self, name: &str) {
        if let Some((block, index)) = self.cinematic_placement_named(name) {
            self.cinematic_go_to(block, index);
            return;
        }
        let flags = self.cinematics.level().map(|l| l.flags.clone()).unwrap_or_default();
        let at = self
            .cinematics
            .piece()
            .and_then(|p| p.actors.iter().find(|a| a.name.eq_ignore_ascii_case(name)))
            .and_then(|a| a.stand_at(self.cinematics.playhead, &flags))
            .map(|s| s.position);
        if let Some(p) = at {
            self.cinematic_frame(p);
        }
    }

    /// The placement object name `name` places.
    pub fn cinematic_placement_named(&self, name: &str) -> Option<(BlockKind, usize)> {
        let s = self.session.scenario()?;
        let n = (0..s.names.len()).find(|&n| s.names.name(n).is_some_and(|t| t.eq_ignore_ascii_case(name)))?;
        let (ty, index) = s.names.target(n)?;
        let index = usize::try_from(index).ok()?;
        let kind = s.blocks.iter().find(|b| b.def.object_type == Some(ty))?.def.kind;
        Some((kind, index))
    }

    /// Turn the Scene viewport to look at `p` from where it is.
    fn cinematic_frame(&mut self, p: scenario_edit::geometry::Vec3) {
        let camera = self.session.camera_mut();
        camera.exact = None;
        camera.target = p;
    }

    /// Start (from the playhead, or from 0 at the end) or stop Studio's
    /// own play of the shown cutscene. Play moves the playhead in real
    /// time ([`Self::cinematic_preview_tick`]); with follow or
    /// look-through on, the viewport looks through its camera. The lines
    /// and the sounds of a package cinematic are heard
    /// ([`super::voices`]).
    pub fn cinematic_preview(&mut self, on: bool) -> Result<(), Refusal> {
        self.sync_cinematics();
        if !on {
            // A pause lands the own game on the playhead, held.
            self.cinematic_hush();
            if self.cinematics.preview.take().is_some() {
                self.cinematic_seek_follow(false);
            }
            return Ok(());
        }
        if self.cinematics.row().is_none() {
            return Err(Refusal::Refused("no cutscene is shown".into()));
        }
        let ticks = self.cinematics.length();
        // Inside the in and out range when the ruler has one.
        let from = super::timeline::play_from(self.cinematics.playhead, self.cinematics.view.range, ticks);
        self.cinematics.preview = Some((Instant::now(), from));
        if from != self.cinematics.playhead {
            let _ = self.cinematic_scrub(from);
        }
        // The own game lands on the play's start and runs on with it.
        self.cinematic_seek_play(from);
        self.cinematic_hush();
        self.cinematic_heard_at(Instant::now());
        Ok(())
    }

    /// How fast Studio's own play goes. One that is playing goes on from
    /// where it is.
    pub fn cinematic_speed(&mut self, speed: f32) {
        let [slow, fast] = super::timeline::SPEEDS;
        self.cinematics.view.speed = if speed.is_finite() { speed.clamp(slow, fast) } else { 1.0 };
        if self.cinematics.preview.is_some() {
            self.cinematics.preview = Some((Instant::now(), self.cinematics.playhead));
        }
    }

    /// Move a playing preview's playhead to now. A continuous script
    /// (the main menu's flythrough), or any with Loop on, loops; any other
    /// stops at its end. With an in and out range on the ruler, play keeps
    /// to it (`timeline::play_at`).
    /// The panel calls it each frame.
    pub fn cinematic_preview_tick(&mut self, now: Instant) {
        if self.cinematics.preview.is_none() {
            return;
        }
        let heard = self.cinematic_heard_at(now);
        let (Some((started, from)), Some(row)) = (self.cinematics.preview, self.cinematics.row()) else {
            self.cinematics.preview = None;
            return self.cinematic_hush();
        };
        let (ticks, looping) = (
            self.cinematics.length().max(1),
            row.kind == "continuous" || self.cinematics.loop_play,
        );
        let elapsed = now.saturating_duration_since(started).as_secs_f64()
            * f64::from(hs::cinematic::TICKS_PER_SECOND)
            * f64::from(self.cinematics.view.speed);
        let (tick, on) = match heard {
            // It ends, or goes round, by itself.
            Some(at) => (at as u32, true),
            None => super::timeline::play_at(from, elapsed, self.cinematics.view.range, ticks, looping),
        };
        if !on {
            self.cinematics.preview = None;
            self.cinematic_hush();
        }
        // Round again (Loop, a continuous script): the game starts over too.
        let wrapped = on && tick < self.cinematics.playhead;
        if tick != self.cinematics.playhead {
            let _ = self.cinematic_scrub(tick);
        }
        if !on {
            // The end: the game lands there, held.
            self.cinematic_seek_follow(false);
        } else if wrapped {
            self.cinematic_seek_play(tick);
        }
    }

    /// Open the main menu's map and show its flythrough.
    #[cfg(feature = "native")]
    pub fn cinematic_open_menu(&mut self) -> Result<(), Refusal> {
        self.sync_cinematics();
        if self.cinematics.row().is_some_and(|r| r.name.eq_ignore_ascii_case(MENU_SCRIPT)) {
            return Ok(());
        }
        let has = self.cinematics.rows.as_ref().and_then(|r| r.as_ref().ok()).is_some_and(|r| {
            r.iter().any(|r| r.name.eq_ignore_ascii_case(MENU_SCRIPT))
        });
        if has {
            return self.cinematic_select(MENU_SCRIPT);
        }
        self.cinematics.want = Some(MENU_SCRIPT.to_owned());
        self.dispatch(Action::SelectMap(MENU_MAP.to_owned()));
        self.sync_cinematics();
        if self.cinematics.row().is_some_and(|r| r.name.eq_ignore_ascii_case(MENU_SCRIPT)) {
            Ok(())
        } else {
            Err(Refusal::Refused(format!(
                "{MENU_MAP}.map did not open with its {MENU_SCRIPT} script: open the disc image (the map and its executable) first"
            )))
        }
    }

    /// Pin or unpin a placement as a prop track.
    pub fn cinematic_prop(&mut self, block: BlockKind, index: usize, on: bool) -> Result<(), Refusal> {
        let exists = self.session.markers().iter().any(|m| m.block == block && m.index == index);
        if on && !exists {
            return Err(Refusal::Params(format!("no {} {index}", block.noun())));
        }
        self.cinematics.props.retain(|p| *p != (block, index));
        if on {
            self.cinematics.props.push((block, index));
        }
        Ok(())
    }

    /// The main menu scene's props: its placed scenery, by tag name, with
    /// the small blue progress symbol first (`ui_polygons\progress_symbol`,
    /// drawn with `polygon_blue`).
    pub fn cinematic_menu_props(&self) -> Vec<(BlockKind, usize, String)> {
        let Some(s) = self.session.scenario() else {
            return Vec::new();
        };
        let mut out: Vec<(BlockKind, usize, String)> = self
            .session
            .markers()
            .iter()
            .filter(|m| m.block == BlockKind::Scenery)
            .filter_map(|m| {
                let name = s.tag_name(m.object?)?.to_owned();
                name.contains("ui\\mainmenu").then_some((m.block, m.index, name))
            })
            .collect();
        out.sort_by_key(|(_, i, n)| (!n.contains("progress_symbol"), *i));
        out
    }
}
