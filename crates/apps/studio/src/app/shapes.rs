//! What is in front at the size of the window that is picked, or at every
//! size and in every split screen at once
//! (docs/apps/studio/design/hud-ui.md, "Sizes"): one picture with a cell for
//! each, and the pieces in each cell. How a piece moves on
//! a wide window is the game's own rule (`hud_edit::shapes`); the edits
//! are those of the one shape, `super::pieces`.

use std::sync::Arc;

use hud_edit::shapes::{self as shape, Anchor, Held, Window};
use hud_edit::{HudState, Mode};
use hud_kit::views::superbounce_all;

use super::App;
use super::map_pack::Picture;
use super::pieces::{Front, Piece, SIZE, Show};

/// A piece in one of the cells.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    pub piece: Piece,
    /// How far it is on the sheet from its place at 640 by 480.
    by: [f32; 2],
}

impl Spot {
    /// Its box on the sheet.
    pub fn at(&self) -> [f32; 4] {
        let [left, top, right, bottom] = self.piece.at;
        let [x, y] = self.by;
        [left + x, top + y, right + x, bottom + y]
    }

    /// A box on the sheet, at 640 by 480.
    pub fn back(&self, at: [f32; 4]) -> [f32; 4] {
        let [x, y] = self.by;
        [at[0] - x, at[1] - y, at[2] - x, at[3] - y]
    }

    /// How far it is on the sheet from its place at 640 by 480.
    pub fn moved(&self) -> [f32; 2] {
        self.by
    }

    /// Where it is counted from and where it is, on the sheet.
    pub fn held(&self) -> Option<[[f32; 2]; 2]> {
        self.piece.held.map(|ends| ends.map(|p| [p[0] + self.by[0], p[1] + self.by[1]]))
    }
}

/// One shape of the window, as one player of so many sees it.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    /// Its number among the windows of the sheet.
    pub window: usize,
    pub mode: Mode,
    pub name: String,
    /// Where the HUD's corners are kept, on the sheet.
    pub frame: [f32; 4],
    /// The whole of what the player sees, on the sheet.
    pub whole: [f32; 4],
    pub spots: Vec<Spot>,
}

/// Every shape in one picture.
#[derive(Clone, Debug)]
pub struct Sheet {
    pub picture: Arc<Picture>,
    pub cells: Vec<Cell>,
}

impl Sheet {
    /// `safe` is the frame of a menu at 640 by 480. A HUD has its own.
    fn new(sheet: shape::Sheet, pieces: &[(Mode, Vec<Piece>)], safe: Option<[f32; 4]>) -> Self {
        let cells = sheet.cells.iter().map(|c| {
            let of = pieces.iter().find(|(mode, _)| *mode == c.mode).map(|(_, pieces)| pieces.as_slice()).unwrap_or_default();
            // What can't be moved and is not drawn has no place to show.
            let spots = of.iter().filter(|p| p.drawn || p.stays.is_none()).map(|p| Spot { by: c.offset(p.anchor, sheet.pinned).map(|v| v as f32), piece: p.clone() });
            let whole = whole_of(c);
            Cell { window: c.window, mode: c.mode, name: name_of(&c.of, c.mode), frame: frame_of(c, sheet.pinned, safe), whole, spots: spots.collect() }
        });
        let cells = cells.collect();
        let c = sheet.canvas;
        Self { picture: Arc::new(Picture { width: c.width, height: c.height, rgba: c.rgba }), cells }
    }

    pub fn size(&self) -> [f32; 2] {
        [self.picture.width as f32, self.picture.height as f32]
    }

    /// The cell of `window` at `mode`.
    pub fn cell(&self, window: usize, mode: Mode) -> Option<usize> {
        self.cells.iter().position(|c| c.window == window && c.mode == mode)
    }
}

/// The picture's edges on the sheet, independent of the safe area.
pub(super) fn whole_of(cell: &shape::Cell) -> [f32; 4] {
    let [x, y] = cell.at.map(|v| v as f32);
    [x, y, x + cell.size[0] as f32, y + cell.size[1] as f32]
}

/// The safe area of a cell, on the sheet: where a HUD's corners are kept,
/// or `safe`, a menu's, which stays in the middle with it.
pub fn frame_of(cell: &shape::Cell, pinned: bool, safe: Option<[f32; 4]>) -> [f32; 4] {
    let Some([left, top, right, bottom]) = safe else {
        let r = cell.frame(pinned);
        return [r.x0, r.y0, r.x1, r.y1];
    };
    let [x, y] = cell.offset(Anchor::Centre, pinned).map(|v| v as f32);
    [left + x, top + y, right + x, bottom + y]
}

/// What a cell is called.
pub(super) fn name_of(window: &Window, mode: Mode) -> String {
    let window = window.name;
    match mode {
        Mode::Full => window.to_owned(),
        Mode::Half => format!("{window}, two players"),
        Mode::Quarter => format!("{window}, four players"),
    }
}

/// The shapes `front` has a place for its pieces in.
pub fn modes_of(front: &Front) -> &'static [Mode] {
    match front {
        Front::Hud(_) => &Mode::ALL,
        Front::Package(name) if *name != superbounce_all::NAME => &Mode::ALL,
        _ => &[Mode::Full],
    }
}

/// What a sheet is of: what is in front at which drawing of it, the HUD at the
/// edges or not, and the windows and split screens of its cells.
type Drawn = (Front, u64, bool, Vec<Window>, Vec<Mode>);

/// Whether every shape is shown, and the last sheet drawn.
#[derive(Debug, Default)]
pub struct Shapes {
    pub on: bool,
    /// The game's setting HUD Position: in the 4:3 box in the middle of the
    /// window, not out at its edges.
    pub centred: bool,
    kept: Option<(Drawn, Arc<Sheet>)>,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// The picture in front is every shape at once, not one.
    pub fn shapes_shown(&self) -> bool {
        self.shapes.on && self.board.show == Show::Now
    }

    /// Show every shape at once, or one again.
    pub fn shapes_flip(&mut self) {
        self.shapes.on = !self.shapes_shown();
        if self.shapes.on {
            self.board.show = Show::Now;
        }
    }

    /// The shape of the split screen `front` is shown and edited in.
    pub fn flat_mode(&self, front: &Front) -> Mode {
        match front {
            Front::Hud(_) => self.hud.state.mode,
            Front::Package(name) => self.package_mode(name),
            _ => Mode::Full,
        }
    }

    /// `front` in the window that is picked, or in every shape. Drawn again
    /// when anything of it is another. Nothing at 4:3, where the picture is
    /// the window.
    pub fn flat_shapes(&mut self, front: &Front) -> Option<Arc<Sheet>> {
        let windows = self.menus_windows().filter(|_| self.board.show == Show::Now)?;
        let modes = if self.shapes.on { modes_of(front).to_vec() } else { vec![self.flat_mode(front)] };
        let of: Drawn = (front.clone(), self.flat_rev(front)?, self.shapes.centred, windows.clone(), modes.clone());
        if let Some((kept, sheet)) = &self.shapes.kept
            && *kept == of
        {
            return Some(sheet.clone());
        }
        let pinned = !self.shapes.centred;
        let (sheet, pieces, safe) = match front {
            Front::Hud(_) => match self.hud_sheet(&windows, &modes, pinned) {
                Some((sheet, pieces)) => (sheet, pieces, None),
                // The last one stays while this one is read.
                None if self.hud.reading() => return self.shapes.kept.as_ref().filter(|((of, ..), _)| of == front).map(|(_, sheet)| sheet.clone()),
                None => return None,
            },
            Front::Package(name) => self.package_sheet(name, &windows, &modes, pinned).map(|(sheet, pieces)| (sheet, pieces, None))?,
            Front::Menu(_) | Front::Ours(_) => {
                let pieces = self.pieces(front)?.to_vec();
                (self.menu_sheet(&windows)?, vec![(Mode::Full, pieces)], Some(self.menu_safe()))
            }
            Front::Parts => return None,
        };
        let sheet = Arc::new(Sheet::new(sheet, &pieces, safe));
        self.shapes.kept = Some((of, sheet.clone()));
        Some(sheet)
    }

    /// The menu shown in each of `windows`.
    pub(crate) fn menu_sheet(&mut self, windows: &[Window]) -> Option<shape::Sheet> {
        let wide = self.ui_screens.background();
        let mut sheet = shape::Sheet::over(windows, &[Mode::Full], true);
        sheet.put_menu(&self.ui_screens.shot()?.canvas.rgba, wide.as_ref().map(|c| c.rgba.as_slice()));
        Some(sheet)
    }

    /// How much of the menu shown every television shows, at 640 by 480.
    pub fn menu_safe(&mut self) -> [f32; 4] {
        let half = SIZE.map(|v| v * 0.5);
        let safe = self.ui_screens.shot().map(|s| s.rules.safe).unwrap_or_default();
        let [left, right] = [safe.left, safe.right].map(|v| half[0] + f32::from(v));
        let [top, bottom] = [safe.top, safe.bottom].map(|v| half[1] - f32::from(v));
        [left, top, right, bottom]
    }

    /// The HUD shown in each of `windows` and `modes` at the state shown, and
    /// its pieces in each.
    pub(crate) fn hud_sheet(&mut self, windows: &[Window], modes: &[Mode], pinned: bool) -> Option<(shape::Sheet, Vec<(Mode, Vec<Piece>)>)> {
        let was = self.hud.was().cloned();
        if self.hud.reading() {
            return None;
        }
        let state = self.hud.state.clone();
        let drawn = self.hud.read("a HUD in every shape", |session| {
            let mut sheet = shape::Sheet::over(windows, modes, pinned);
            let mut pieces = Vec::new();
            for mode in modes.iter().copied() {
                let nothing = || "It has nothing to draw".to_owned();
                let picture = session.draw(&HudState { mode, ..state.clone() }).ok_or_else(nothing)?;
                let held: Vec<Held<'_>> = picture.placed.iter().map(Held::from).collect();
                sheet.put(mode, &picture.canvas, &held, Anchor::Centre);
                pieces.push((mode, super::pieces::of_hud(&picture, session.hud().ok_or_else(nothing)?, was.as_ref())));
            }
            Ok((sheet, pieces))
        });
        drawn.ok()
    }
}

/// Each of `windows` with `shots`, a HUD of a package at one state. The score
/// plate that some are drawn over is held to the bottom right corner.
pub fn of_shots<'a>(windows: &[Window], shots: impl Iterator<Item = &'a hud_kit::preview::Shot> + Clone, pinned: bool) -> shape::Sheet {
    let modes: Vec<Mode> = shots.clone().map(|s| s.mode).collect();
    let mut sheet = shape::Sheet::over(windows, &modes, pinned);
    for shot in shots {
        sheet.put(shot.mode, &shot.canvas, &shot.held(), Anchor::BottomRight);
    }
    sheet
}

#[cfg(test)]
#[path = "shapes_tests.rs"]
mod tests;
