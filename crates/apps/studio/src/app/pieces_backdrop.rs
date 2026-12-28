//! A clean level or paired-game still under the editable HUD.

use std::sync::{Arc, OnceLock};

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
    pub frame: Option<Arc<Picture>>,
    pub detail: Option<String>,
}

pub(crate) enum BackdropPicture {
    Ready(Arc<Picture>),
    Reading(&'static str),
    Unavailable(String),
}

#[derive(Debug, Default)]
pub(super) struct Ground {
    /// Keep the crop while HUD edits redraw the composition.
    source: Option<Arc<Picture>>,
    fitted: Option<Picture>,
    drawn: Option<(Drawing, Arc<Picture>)>,
    sheet: Option<(Arc<crate::app::shapes::Sheet>, Arc<Picture>)>,
}

#[derive(Debug, PartialEq)]
struct Drawing {
    front: Front,
    rev: u64,
    window: Window,
    mode: Mode,
    pinned: bool,
    before: bool,
    size: [u32; 2],
}

impl Ground {
    fn use_source(&mut self, source: &Arc<Picture>) {
        if self.source.as_ref().is_none_or(|was| !Arc::ptr_eq(was, source)) {
            *self = Self { source: Some(source.clone()), ..Self::default() };
        }
    }
}

impl Board {
    pub(crate) fn chequer(&self) -> bool {
        self.chequer
    }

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

#[cfg_attr(test, heard_macro::heard)]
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

    /// The toolbar and menus.set use this. Switching off while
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
            self.board.chequer = false;
        }
        Ok(())
    }

    pub(crate) fn hud_chequer(&mut self, on: bool) {
        if on {
            let _ = self.hud_backdrop(false);
        }
        self.board.chequer = on;
    }

    /// The backdrop and a note while the level render is unavailable.
    /// The HUD stays editable over a solid background in either case.
    pub(crate) fn hud_design_ground(&mut self, gpu: &crate::viewport::Gpu<'_>) -> (Option<Arc<Picture>>, Option<String>) {
        if self.board.chequer {
            return (None, None);
        }
        let (source, note) = match self.level_backdrop_picture(gpu) {
            BackdropPicture::Ready(picture) => (picture, None),
            BackdropPicture::Reading(why) => (plain(), Some(why.to_owned())),
            BackdropPicture::Unavailable(why) => (plain(), Some(why)),
        };
        (Some(source), note)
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
        let source = self.board.backdrop.frame.clone()?;
        self.hud_on_still(front, size, source, false)
    }

    /// Draw the editable HUD at one size over a clean, immutable picture.
    pub(crate) fn hud_on_still(
        &mut self, front: &Front, size: [u32; 2], source: Arc<Picture>, before: bool,
    ) -> Option<Arc<Picture>> {
        let rev = if before { self.hud.before()?.rev } else { self.flat_rev(front)? };
        let window = if before { shapes::WINDOWS[0] } else { self.menus.window() };
        let state = &self.hud.state;
        let key = Drawing { front: front.clone(), rev, window, mode: state.mode, pinned: !self.shapes.centred, before, size };
        let ground = &mut self.board.ground;
        ground.use_source(&source);
        if let Some((at, ready)) = &ground.drawn && *at == key {
            return Some(Arc::clone(ready));
        }
        let (_, cell) = shapes::cells(&[window], &[state.mode]);
        // At 4:3 the editor keeps the whole screen for a split player's
        // controls. A wide sheet instead shows just that player's cell.
        let full = window.size == [640, 480] && size == window.size;
        if !full && size != cell {
            return None;
        }
        if ground.fitted.as_ref().is_none_or(|p| [p.width, p.height] != cell) {
            ground.fitted = Some(fit(&source, cell));
        }
        let pic = ground.fitted.as_ref()?;
        let base = Canvas { width: pic.width, height: pic.height, rgba: pic.rgba.clone() };
        let state = state.clone();
        let cell = self.hud.read("the HUD over a level picture", |session| {
            let picture = if before {
                session.draw_before_on(&state, base, window, key.pinned)
            } else {
                session.draw_on(&state, base, window, key.pinned)
            };
            picture.ok_or_else(|| "The HUD could not be drawn".to_owned())
        }).ok()?;
        let canvas = if full && size != [cell.width, cell.height] {
            let Picture { width, height, rgba } = fit(&source, size);
            let mut whole = Canvas { width, height, rgba };
            for (to, from) in whole.rgba.chunks_exact_mut(width as usize * 4).zip(cell.rgba.chunks_exact(cell.width as usize * 4)) {
                to[..from.len()].copy_from_slice(from);
            }
            whole
        } else {
            cell
        };
        let picture = Arc::new(Picture { width: canvas.width, height: canvas.height, rgba: canvas.rgba });
        self.board.ground.drawn = Some((key, Arc::clone(&picture)));
        Some(picture)
    }

    /// Apply the same still to every player cell of a HUD shape sheet.
    pub(crate) fn hud_sheet_on_still(
        &mut self, sheet: &Arc<crate::app::shapes::Sheet>, source: Arc<Picture>,
    ) -> Option<Arc<Picture>> {
        self.board.ground.use_source(&source);
        if let Some((was, ready)) = &self.board.ground.sheet && Arc::ptr_eq(was, sheet) {
            return Some(ready.clone());
        }
        let windows = self.menus_windows()?;
        let plans = sheet.cells.iter().map(|cell| {
            let window = *windows.get(cell.window)?;
            let [left, top, right, bottom] = cell.whole.map(|value| value as u32);
            let size = [right.checked_sub(left)?, bottom.checked_sub(top)?];
            let (_, expected) = shapes::cells(&[window], &[cell.mode]);
            (size == expected && right <= sheet.picture.width && bottom <= sheet.picture.height)
                .then_some((cell, window, [left, top], size))
        }).collect::<Option<Vec<_>>>()?;
        let pinned = !self.shapes.centred;
        let state = self.hud.state.clone();
        let mut picture = (*sheet.picture).clone();
        self.hud.read("the HUD shape sheet over a level picture", |session| {
            let mut crops = std::collections::BTreeMap::new();
            for (cell, window, [left, top], size) in plans {
                let base = crops.entry(size).or_insert_with(|| fit(&source, size));
                let canvas = Canvas { width: base.width, height: base.height, rgba: base.rgba.clone() };
                let state = hud_edit::HudState { mode: cell.mode, ..state.clone() };
                let canvas = session.draw_on(&state, canvas, window, pinned)
                    .ok_or("The HUD could not be drawn")?;
                let stride = picture.width as usize * 4;
                let start = top as usize * stride + left as usize * 4;
                let row = size[0] as usize * 4;
                for (line, from) in canvas.rgba.chunks_exact(row).enumerate() {
                    let at = start + line * stride;
                    picture.rgba[at..at + row].copy_from_slice(from);
                }
            }
            Ok(())
        }).ok()?;
        let picture = Arc::new(picture);
        self.board.ground.sheet = Some((sheet.clone(), picture.clone()));
        Some(picture)
    }
}

fn plain() -> Arc<Picture> {
    static PLAIN: OnceLock<Arc<Picture>> = OnceLock::new();
    PLAIN.get_or_init(|| Arc::new(Picture {
        width: 1, height: 1,
        rgba: crate::theme::STAGE.map(|c| (c * 255.0).round() as u8).to_vec(),
    })).clone()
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
