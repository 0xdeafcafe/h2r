//! Which structure BSP a shot plays in (docs/apps/studio/cinematics.md,
//! "The shot's BSP"). A Halo 2 scene script seldom switches the BSP
//! itself: the script that calls its scenes does, first
//! (`c08_intra3` runs `(switch_bsp_by_name deltacontrolroom_bsp3)` and then
//! `c08_intra3_scene_01` to `_06`). A scene shown or played alone would
//! stay in the BSP the level started in, so Studio reads the switch the
//! way the map plays it:
//!
//! | Order | Where | Gives |
//! |---|---|---|
//! | 1 | the scene's own `switch_bsp` / `switch_bsp_by_name` before the shot | that BSP |
//! | 2 | the last switch before the call to the scene in a script that calls it, else in that one's callers (three levels) | that BSP |
//! | 3 | the BSP containing the shot's camera point, or the cutscene flag its camera animation is put at | that BSP |
//!
//! The game is sent the scene's BSP (2, else 3 of its first shot) with the
//! seek that starts a scrub, after the start is saved, and before Play in
//! game ([`super::seek::Session::bsp`], `api::cinematics::play_on`). The
//! scene's own switches (1) the game runs itself.

use super::super::App;
use super::super::rendered_bsp::ScenarioBsp;
use super::set_piece::{SetPiece, Shot};
use hs::cinematic::level::{CameraPoint, Flag};

/// A BSP as a script names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BspRef {
    /// `(switch_bsp 2)`: the scenario's structure BSP block index.
    Index(u16),
    /// `(switch_bsp_by_name deltacontrolroom_bsp3)`: the BSP's name.
    Name(String),
}

/// Every literal BSP switch in `source`, by the byte offset of its call.
/// A switch to an expression (`(switch_bsp (structure_bsp_index))`) is
/// not one Studio can follow and is left out.
pub fn switches(source: &str) -> Vec<(usize, BspRef)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = source[from..].find("(switch_bsp") {
        let at = from + i;
        from = at + 1;
        let rest = &source[at + "(switch_bsp".len()..];
        let (by_name, rest) = match rest.strip_prefix("_by_name") {
            Some(r) => (true, r),
            None => (false, rest),
        };
        if !rest.starts_with(char::is_whitespace) {
            continue;
        }
        let word: String = rest.trim_start().chars().take_while(|c| !c.is_whitespace() && *c != ')' && *c != '(').collect();
        if word.is_empty() {
            continue;
        }
        let r = if by_name {
            BspRef::Name(word.trim_matches('"').to_owned())
        } else {
            match word.parse::<u16>() {
                Ok(n) => BspRef::Index(n),
                Err(_) => continue,
            }
        };
        out.push((at, r));
    }
    out
}

/// The last literal switch in `source` before byte `at`.
pub fn last_before(source: &str, at: usize) -> Option<BspRef> {
    switches(source).into_iter().rev().find(|(i, _)| *i < at).map(|(_, r)| r)
}

/// Where `source` calls script `name` first: `(name)` or `(name args...)`.
pub fn call_at(source: &str, name: &str) -> Option<usize> {
    let needle = format!("({name}");
    let mut from = 0;
    while let Some(i) = source[from..].find(&needle) {
        let at = from + i;
        from = at + 1;
        let next = source[at + needle.len()..].chars().next();
        if next.is_none_or(|c| c == ')' || c.is_whitespace()) {
            return Some(at);
        }
    }
    None
}

/// The BSP the scripts that call `name` switch to before they call it:
/// the nearest caller's, else its callers' (up to `depth` levels).
/// `scripts` are each script's name and its own source.
pub fn inherited(scripts: &[(&str, &str)], name: &str, depth: usize) -> Option<BspRef> {
    if depth == 0 {
        return None;
    }
    let callers: Vec<(&str, usize)> = scripts
        .iter()
        .filter(|(n, _)| !n.eq_ignore_ascii_case(name))
        .filter_map(|(n, s)| call_at(s, name).map(|at| (*n, at)))
        .collect();
    for (caller, at) in &callers {
        let source = scripts.iter().find(|(n, _)| n == caller).map_or("", |(_, s)| s);
        if let Some(r) = last_before(source, *at) {
            return Some(r);
        }
    }
    callers.iter().find_map(|(caller, _)| inherited(scripts, caller, depth - 1))
}

/// The index of the BSP `r` names, in the scenario's list.
pub fn resolve(r: &BspRef, list: &[ScenarioBsp]) -> Option<u16> {
    match r {
        BspRef::Index(i) => list.iter().any(|b| b.index == *i).then_some(*i),
        BspRef::Name(n) => list.iter().find(|b| b.name.eq_ignore_ascii_case(n)).map(|b| b.index),
    }
}

/// Where a shot's camera is put: its camera point, else the cutscene flag
/// its camera animation is relative to (an argument of the camera call
/// that names one of the level's flags), with that flag.
pub fn anchor<'a>(piece: &SetPiece, shot: &Shot, points: &[CameraPoint], flags: &'a [Flag]) -> Option<([f32; 3], Option<&'a Flag>)> {
    if let Some(p) = shot.points.first().and_then(|n| points.iter().find(|p| p.name.eq_ignore_ascii_case(n))) {
        return Some((p.position, None));
    }
    let call = piece.calls.iter().find(|c| c.span == shot.span)?;
    let flag = call.args.iter().find_map(|a| flags.iter().find(|f| !f.name.is_empty() && f.name.eq_ignore_ascii_case(a.trim())))?;
    Some((flag.position, Some(flag)))
}

/// The scene's own last literal switch at or before `tick`, from its calls.
pub fn own_switch(piece: &SetPiece, tick: u32) -> Option<BspRef> {
    piece
        .calls
        .iter()
        .filter(|c| c.tick <= tick && (c.call == "switch_bsp" || c.call == "switch_bsp_by_name"))
        .filter_map(|c| {
            let a = c.args.first()?.trim().trim_matches('"');
            if c.call == "switch_bsp" { a.parse().ok().map(BspRef::Index) } else { Some(BspRef::Name(a.to_owned())) }
        })
        .last()
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The BSP the shown scene plays in by the scripts that call it, else
    /// by where its first shot's camera is ([`inherited`], [`anchor`]).
    pub fn cinematic_scene_bsp(&mut self) -> Option<u16> {
        let first = self.cinematics.piece()?.shots.first()?.start;
        self.cinematic_default_bsp(first)
    }

    fn cinematic_default_bsp(&mut self, tick: u32) -> Option<u16> {
        let name = self.cinematics.selected.clone()?;
        let list = self.scenario_bsps();
        if list.len() < 2 {
            return None;
        }
        let by_callers = self.scripts_loaded().ok().and_then(|l| {
            let scripts: Vec<(&str, &str)> = l
                .entries
                .iter()
                .filter(|e| e.kind != "global")
                .map(|e| (e.source.name.as_str(), e.source.source.as_str()))
                .collect();
            inherited(&scripts, &name, 3)
        });
        if let Some(i) = by_callers.as_ref().and_then(|r| resolve(r, &list)) {
            return Some(i);
        }
        self.cinematic_anchor_bsp(tick)
    }

    /// The BSP of the shot at `tick`: the scene's own switch before it,
    /// else the scene's ([`Self::cinematic_scene_bsp`]).
    pub fn cinematic_shot_bsp(&mut self, tick: u32) -> Option<u16> {
        let list = self.scenario_bsps();
        if list.len() < 2 {
            return None;
        }
        if let Some(i) = self.cinematics.piece().and_then(|p| own_switch(p, tick)).and_then(|r| resolve(&r, &list)) {
            return Some(i);
        }
        self.cinematic_default_bsp(tick)
    }

    fn cinematic_anchor_bsp(&self, tick: u32) -> Option<u16> {
        let tool = &self.cinematics;
        let piece = tool.piece()?;
        let shot = piece.shot_at(tick)?;
        let level = tool.level()?;
        let (at, _) = anchor(piece, shot, &tool.shown_points(), &level.flags)?;
        self.bsp_at(at)
    }

    /// The game's BSP for a seek or a play of the shown scene: the scene's,
    /// when the game renders another (`None` when it is already there, or
    /// when no BSP is known).
    #[cfg(feature = "native")]
    pub fn cinematic_game_bsp(&mut self) -> Option<u16> {
        let want = self.cinematic_scene_bsp()?;
        (self.areas.rendered.shown() != Some(want)).then_some(want)
    }

    /// The playhead went into a shot: Studio's view goes to its BSP. A shot
    /// whose camera Studio follows (Follow camera, a camera point) is
    /// already there; one whose camera is an animation is framed at the
    /// cutscene flag it is put at. Once a shot: a camera the author moves
    /// stays where they put it. A literal switch can also change the BSP
    /// within a shot.
    pub(crate) fn cinematic_view_bsp(&mut self) {
        let tick = self.cinematics.shown_tick();
        let shot = self.cinematics.piece().and_then(|p| p.shot_at(tick)).map(|s| s.index);
        let (Some(index), Some(scene)) = (shot, self.cinematics.selected.clone()) else {
            if self.cinematics.shot_seen.take().is_some() {
                self.cinematics.shot_bsp = None;
                self.update_bsp();
            }
            return;
        };
        let bsp = self.cinematic_shot_bsp(tick);
        let seen = Some((scene, index, bsp));
        if self.cinematics.shot_seen == seen {
            return;
        }
        self.cinematics.shot_seen = seen;
        self.update_bsp();
        let list = self.scenario_bsps();
        self.cinematics.shot_bsp = bsp.map(|i| (i, list.iter().find(|b| b.index == i).map_or_else(|| format!("BSP {i}"), |b| b.name.clone())));
        if !self.cinematics.follow || self.cinematics.camera_at_tick(tick).is_some() {
            return;
        }
        let tool = &self.cinematics;
        let flag = tool.piece().zip(tool.level()).and_then(|(piece, level)| {
            let shot = piece.shot_at(tick)?;
            let (at, flag) = anchor(piece, shot, &tool.shown_points(), &level.flags)?;
            Some((at, flag.map(|f| f.facing)))
        });
        if let Some((at, facing)) = flag {
            let camera = self.session.camera_mut();
            camera.exact = None;
            camera.target = at;
            camera.distance = 6.0;
            if let Some([yaw, _]) = facing {
                camera.yaw = yaw + std::f32::consts::PI;
            }
        }
    }
}

#[cfg(test)]
#[path = "bsp_tests.rs"]
mod tests;
