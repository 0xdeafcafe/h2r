//! What is picked, as large as the page has room for, at the moment the page
//! is at: a menu, a HUD or one of a package, in the windows that are picked
//! (docs/apps/studio/design/hud-ui.md, "Screens"). It is a picture alone. Its
//! pieces are taken hold of in Design, whose sheet is `App::flat_shapes`.

use std::sync::Arc;

use hud_edit::shapes::{Anchor, Held, Sheet, Window};
use hud_edit::{HudState, Mode};

use crate::app::App;
use crate::app::map_pack::Picture;
use crate::app::pieces::{Front, SIZE};
use crate::app::shapes::{frame_of, modes_of, name_of, whole_of};

/// A picture to look at, and what is to be marked on it.
#[derive(Clone, Debug)]
pub struct Seen {
    /// Another one for every drawing.
    pub id: u64,
    pub picture: Arc<Picture>,
    /// What every television shows of it, or where a HUD is held, by the name
    /// of its window.
    pub frames: Vec<(String, [f32; 4])>,
    /// Full pictures in the same order as the safe frames.
    pub cells: Vec<[f32; 4]>,
}

/// What a drawing is of.
#[derive(Clone, Debug, PartialEq)]
struct Of {
    front: Front,
    rev: u64,
    windows: Vec<Window>,
    modes: Vec<Mode>,
    centred: bool,
    /// Of a HUD.
    state: Option<HudState>,
}

#[derive(Default)]
pub struct Kept {
    last: Option<(Of, Result<Seen, String>)>,
    count: u64,
    /// The background of the menu at rest of this number, which the game
    /// draws across the whole window.
    wide: Option<(u64, Option<Vec<u8>>)>,
}

fn seen(sheet: Sheet, pinned: bool, safe: Option<[f32; 4]>) -> Seen {
    let frames = sheet.cells.iter().map(|c| (name_of(&c.of, c.mode), frame_of(c, pinned, safe))).collect();
    let cells = sheet.cells.iter().map(whole_of).collect();
    let c = sheet.canvas;
    Seen { id: 0, picture: Arc::new(Picture { width: c.width, height: c.height, rgba: c.rgba }), frames, cells }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Another drawing of what is picked is wanted.
    pub(crate) fn menus_seen_forget(&mut self) {
        self.menus.seen.last = None;
    }

    fn menus_of(&self, front: &Front, rev: u64, state: Option<HudState>) -> Of {
        let windows = self.menus_windows().unwrap_or_else(|| vec![self.menus.window()]);
        let modes = if self.shapes.on { modes_of(front).to_vec() } else { vec![self.flat_mode(front)] };
        Of { front: front.clone(), rev, windows, modes, centred: self.shapes.centred, state }
    }

    /// The last drawing, while it is of `of`.
    fn menus_kept(&self, of: &Of) -> Option<Result<Seen, String>> {
        self.menus.seen.last.as_ref().filter(|(at, _)| at == of).map(|(_, seen)| seen.clone())
    }

    fn menus_keep(&mut self, of: Of, drawn: Result<Seen, String>) -> Result<Seen, String> {
        self.menus.seen.count += 1;
        let drawn = drawn.map(|seen| Seen { id: self.menus.seen.count, ..seen });
        self.menus.seen.last = Some((of, drawn.clone()));
        drawn
    }

    /// `front`, which is picked, at the moment the page is at. Nothing while
    /// the disc's bytes for it are on their way.
    pub fn menus_seen(&mut self, front: &Front) -> Option<Result<Seen, String>> {
        if self.menus_needs_level(front) {
            return Some(Err("Open a level to see this HUD".to_owned()));
        }
        match front {
            Front::Menu(_) | Front::Ours(_) => self.menus_seen_menu(front),
            Front::Hud(name) => self.menus_seen_hud(front, name),
            Front::Package(name) => self.menus_seen_package(front, name),
            Front::Parts => Some(Err("It has no picture of its own".to_owned())),
        }
    }

    fn menus_seen_menu(&mut self, front: &Front) -> Option<Result<Seen, String>> {
        let stand = self.menus_stand(front);
        let rev = self.ui_screens.posed(&stand).map(|shot| shot.rev);
        let Some(rev) = rev else {
            if self.ui_screens.waiting() {
                return None;
            }
            let said = self.ui_screens.last.clone().unwrap_or_default();
            return Some(Err(said.strip_prefix("draw failed: ").unwrap_or("Nothing came back").to_owned()));
        };
        let of = self.menus_of(front, rev, None);
        if let Some(kept) = self.menus_kept(&of) {
            return Some(kept);
        }
        // The one before stays until this one is whole.
        let rgba = self.ui_screens.posed(&stand)?.canvas.rgba.clone();
        let safe = self.menu_safe();
        let rest = self.ui_screens.shot()?.rev;
        let drawn = if of.windows.iter().all(|w| w.size == SIZE.map(|v| v as u32)) {
            let picture = Picture { width: SIZE[0] as u32, height: SIZE[1] as u32, rgba };
            Seen {
                id: 0,
                picture: Arc::new(picture),
                frames: vec![("Safe area".to_owned(), safe)],
                cells: vec![[0.0, 0.0, SIZE[0], SIZE[1]]],
            }
        } else {
            if self.menus.seen.wide.as_ref().is_none_or(|(at, _)| *at != rest) {
                self.menus.seen.wide = Some((rest, self.ui_screens.background().map(|c| c.rgba)));
            }
            let wide = self.menus.seen.wide.as_ref().and_then(|(_, rgba)| rgba.as_deref());
            let mut sheet = Sheet::over(&of.windows, &[Mode::Full], true);
            sheet.put_menu(&rgba, wide);
            seen(sheet, true, Some(safe))
        };
        Some(self.menus_keep(of, Ok(drawn)))
    }

    fn menus_seen_hud(&mut self, front: &Front, name: &str) -> Option<Result<Seen, String>> {
        let state = self.menus_hud_state(front);
        let of = self.menus_of(front, self.menus_hud_rev(name), Some(state.clone()));
        if let Some(kept) = self.menus_kept(&of) {
            return Some(kept);
        }
        let (windows, modes, pinned) = (of.windows.clone(), of.modes.clone(), !of.centred);
        let drawn = self.menus_hud_with(name, |session| {
            let mut sheet = Sheet::over(&windows, &modes, pinned);
            for mode in modes {
                let picture = session.draw(&HudState { mode, ..state.clone() }).ok_or("It has nothing to draw")?;
                let held: Vec<Held<'_>> = picture.placed.iter().map(Held::from).collect();
                sheet.put(mode, &picture.canvas, &held, Anchor::Centre);
            }
            Ok(seen(sheet, pinned, None))
        })?;
        Some(self.menus_keep(of, drawn))
    }

    fn menus_seen_package(&mut self, front: &Front, name: &str) -> Option<Result<Seen, String>> {
        let Some(rev) = self.package_draw(name, false) else {
            return Some(Err(self.package_why().unwrap_or("It has nothing to draw").to_owned()));
        };
        let of = self.menus_of(front, rev, None);
        if let Some(kept) = self.menus_kept(&of) {
            return Some(kept);
        }
        let pinned = !of.centred;
        let sheet = self.package_sheet(name, &of.windows, &of.modes, pinned).map(|(sheet, _)| seen(sheet, pinned, None));
        Some(self.menus_keep(of, sheet.ok_or_else(|| "It has nothing to draw".to_owned())))
    }
}
