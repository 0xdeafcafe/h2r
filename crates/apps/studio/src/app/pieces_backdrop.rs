//! A still from the paired game for the editable HUD. Never use the
//! comparison capture here. It contains the game's own HUD.

use std::sync::Arc;

use agent_proto::discover::MapMatch;
use hud_edit::render::Canvas;
use hud_edit::shapes::{self, Window};
use hud_edit::Mode;

use super::{App, Board, Front, Picture, Show};

/// Only an explicit press asks this particular session for a photograph.
/// Changing the level or camera never asks a different game for one.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Source {
    pub map: String,
    instance: u64,
}

#[derive(Debug, Default)]
pub(super) struct Backdrop {
    pub requested: Option<Source>,
    pub job: Option<u64>,
    pub camera: Option<(&'static str, Option<serde_json::Value>)>,
    pub frame: Option<Picture>,
    pub detail: Option<String>,
    /// Independent of widget edits. Only the current crop and its drawing
    /// are kept, including when dragging the window's edge.
    fitted: Option<Picture>,
    drawn: Option<((u64, Window, Mode, bool), Arc<Picture>)>,
}

impl Board {
    pub fn backdrop_on(&self) -> bool {
        self.backdrop.requested.is_some()
    }

    pub(crate) fn backdrop_pending(&self) -> bool {
        self.backdrop_on() && self.backdrop.frame.is_none()
    }

    pub(crate) fn backdrop_detail(&self) -> Option<&str> {
        self.backdrop.detail.as_deref()
    }
}

impl App {
    pub(super) fn backdrop_source(&self) -> Result<Source, &'static str> {
        let missing = "Play this level to take a game picture";
        let game = self.pairing.published.as_ref().filter(|s| s["state"] == "connected").ok_or(missing)?;
        let map = game["map"].as_str().ok_or(missing)?;
        let instance = game["session"]["instance"].as_u64().ok_or(missing)?;
        let here = self.hud.opened.as_deref();
        let same_cache = here.is_some() && here == self.loaded_map() && game["matches"] == "same";
        if !same_cache && MapMatch::of(here, Some(map)) != MapMatch::Same {
            return Err("Play the level this HUD belongs to");
        }
        Ok(Source { map: map.to_owned(), instance })
    }

    pub(crate) fn backdrop_off(&self) -> Option<&'static str> {
        if self.board.backdrop_on() {
            return None;
        }
        if self.board.backdrop.job.is_some() {
            return Some("The previous picture is still being taken");
        }
        if !matches!(self.flat_front(), Some(Front::Hud(_))) {
            return Some("Open a level HUD in Design");
        }
        if self.board.show != Show::Now || self.menus.apart || self.shapes.on {
            return Some("Show Now at one size with the layers together");
        }
        if let Err(why) = self.backdrop_source() {
            return Some(why);
        }
        let game = self.pairing.published.as_ref()?;
        if game["session_paused"].as_bool().unwrap_or(game["paused"] == true) {
            return Some("Resume the game to take a picture");
        }
        None
    }

    /// The toolbar, H and menus.set all use this. Switching off while
    /// the game is busy still lets the worker restore the HUD and finish.
    pub fn hud_backdrop(&mut self, on: bool) -> Result<(), &'static str> {
        if !on {
            let job = self.board.backdrop.job;
            self.board.backdrop = Backdrop { job, ..Default::default() };
        } else if !self.board.backdrop_on() {
            if let Some(why) = self.backdrop_off() {
                return Err(why);
            }
            self.board.backdrop = Backdrop { requested: Some(self.backdrop_source()?), ..Default::default() };
        }
        Ok(())
    }

    /// A single shape, at 4:3 or wide. Keep the ordinary draft, its
    /// measurements, and the pixels compared in Difference untouched.
    pub(crate) fn hud_on_game(&mut self, front: &Front, size: [u32; 2]) -> Option<Arc<Picture>> {
        if !self.board.backdrop_on() || !matches!(front, Front::Hud(_))
            || self.board.show != Show::Now || self.shapes.on || self.menus.apart {
            return None;
        }
        // A disconnected game no longer services the board.
        if self.backdrop_source().ok() != self.board.backdrop.requested {
            self.hud_backdrop(false).ok()?;
            return None;
        }
        let rev = self.flat_rev(front)?;
        let window = self.menus.window();
        let state = &self.hud.state;
        let key = (rev, window, state.mode, !self.shapes.centred);
        let back = &mut self.board.backdrop;
        let source = back.frame.as_ref()?;
        if let Some((at, ready)) = &back.drawn && *at == key {
            return ([ready.width, ready.height] == size).then(|| Arc::clone(ready));
        }
        let (_, cell) = shapes::cells(&[window], &[state.mode]);
        // At 4:3 the editor keeps the whole screen for a split player's
        // controls. A wide sheet instead shows just that player's cell.
        let full = window.size == [640, 480] && size == window.size;
        if !full && size != cell {
            return None;
        }
        if back.fitted.as_ref().is_none_or(|p| [p.width, p.height] != cell) {
            back.fitted = Some(fit(source, cell));
        }
        let pic = back.fitted.as_ref()?;
        let base = Canvas { width: pic.width, height: pic.height, rgba: pic.rgba.clone() };
        let state = state.clone();
        let cell = self.hud.read("the HUD over a game picture", |session| {
            session.draw_on(&state, base, window, key.3).ok_or_else(|| "The HUD could not be drawn".to_owned())
        }).ok()?;
        let canvas = if full && size != [cell.width, cell.height] {
            let mut plain = Canvas::backdrop();
            for (to, from) in plain.rgba.chunks_exact_mut(640 * 4).zip(cell.rgba.chunks_exact(cell.width as usize * 4)) {
                to[..from.len()].copy_from_slice(from);
            }
            plain
        } else {
            cell
        };
        let picture = Arc::new(Picture { width: canvas.width, height: canvas.height, rgba: canvas.rgba });
        back.drawn = Some((key, Arc::clone(&picture)));
        Some(picture)
    }
}

/// A centred crop. The camera and the game's own window stay untouched.
fn fit(source: &Picture, [width, height]: [u32; 2]) -> Picture {
    let scale = (source.width as f64 / width as f64).min(source.height as f64 / height as f64);
    let sample = |n: u32, into: u32, from: u32| {
        let edge = (from as f64 - into as f64 * scale) * 0.5;
        ((edge + (n as f64 + 0.5) * scale) as u32).min(from - 1)
    };
    let xs: Vec<_> = (0..width).map(|x| sample(x, width, source.width)).collect();
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for y in 0..height {
        let row = sample(y, height, source.height) as usize * source.width as usize;
        for &x in &xs {
            let i = (row + x as usize) * 4;
            rgba.extend_from_slice(&source.rgba[i..i + 3]);
            rgba.push(255);
        }
    }
    Picture { width, height, rgba }
}
