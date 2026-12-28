//! What covers what (docs/apps/studio/design/hud-ui.md, "Layers"): the
//! pieces of what is in front as sheets, each piece on the first one above
//! everything it lies over, and those sheets drawn apart from each other.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use hud_edit::render::{Canvas, Cover};

use super::App;
use super::measure::Inks;
use crate::app::map_pack::Picture;
use crate::app::pieces::{Front, Piece, SIZE, key_of};

/// How far right and up each sheet stands from the one under it.
const STEP: [u32; 2] = [40, 30];
/// The most sheets there are: the pieces above share the last.
const MOST: usize = 12;
/// A sheet is a tint of the ground, so where it ends can be seen.
const SHEET: [u8; 4] = [130, 150, 170, 20];
const GROUND: [u8; 4] = [24, 24, 27, 255];

/// Which sheet each piece is on, and what it lies over and under.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stack {
    /// By the number of the piece. One that is not drawn is on none.
    pub level: Vec<Option<usize>>,
    pub over: Vec<Vec<usize>>,
    pub under: Vec<Vec<usize>>,
    /// How many sheets there are.
    pub sheets: usize,
}

impl Stack {
    /// Of `pieces`, the last on top, by what each really draws.
    pub fn of(pieces: &[Piece], inks: &Inks) -> Self {
        let mut out = Self { level: vec![None; pieces.len()], over: vec![Vec::new(); pieces.len()], under: vec![Vec::new(); pieces.len()], sheets: 0 };
        let boxes: Vec<[f32; 4]> = pieces.iter().map(|p| inks.get(&p.id).copied().unwrap_or(p.at)).collect();
        let meet = |a: &[f32; 4], b: &[f32; 4]| a[0].max(b[0]) < a[2].min(b[2]) && a[1].max(b[1]) < a[3].min(b[3]);
        for n in (0..pieces.len()).filter(|n| pieces[*n].drawn) {
            let mut level = 0;
            for below in 0..n {
                let Some(at) = out.level[below].filter(|_| meet(&boxes[below], &boxes[n])) else { continue };
                level = level.max((at + 1).min(MOST - 1));
                out.over[n].push(below);
                out.under[below].push(n);
            }
            out.level[n] = Some(level);
            out.sheets = out.sheets.max(level + 1);
        }
        out
    }
}

/// The sheets drawn apart.
#[derive(Debug)]
pub struct Apart {
    pub picture: Arc<Picture>,
    /// The number and the box of each piece that is on one.
    pub parts: Vec<(usize, [f32; 4])>,
    /// Where each sheet is, the lowest first.
    pub sheets: Vec<[f32; 4]>,
}

/// Where sheet `n` of `all` has its top left.
fn corner(n: usize, all: usize) -> [u32; 2] {
    [n as u32 * STEP[0], (all - 1 - n) as u32 * STEP[1]]
}

impl Apart {
    /// `drawn` has the pixels of each sheet at 640 by 480, clear where it has
    /// nothing.
    fn new(pieces: &[Piece], stack: &Stack, drawn: &[Vec<u8>]) -> Self {
        let all = drawn.len().max(1);
        let [w, h] = SIZE.map(|v| v as u32);
        let [width, height] = [w + (all as u32 - 1) * STEP[0], h + (all as u32 - 1) * STEP[1]];
        let mut rgba = GROUND.repeat((width * height) as usize);
        let mut put = |x: u32, y: u32, c: [u8; 4]| {
            let i = ((y * width + x) * 4) as usize;
            let a = u32::from(c[3]);
            for (d, s) in rgba[i..i + 3].iter_mut().zip(c) {
                *d = ((u32::from(s) * a + u32::from(*d) * (255 - a)) / 255) as u8;
            }
        };
        let mut sheets = Vec::new();
        for (n, pixels) in drawn.iter().enumerate() {
            let [left, top] = corner(n, all);
            for (i, c) in pixels.chunks_exact(4).enumerate() {
                let (x, y) = (left + i as u32 % w, top + i as u32 / w);
                put(x, y, SHEET);
                put(x, y, [c[0], c[1], c[2], c[3]]);
            }
            sheets.push([left as f32, top as f32, (left + w) as f32, (top + h) as f32]);
        }
        let parts = pieces.iter().enumerate().filter_map(|(n, p)| {
            let [x, y] = corner(stack.level[n]?, all).map(|v| v as f32);
            Some((n, [p.at[0] + x, p.at[1] + y, p.at[2] + x, p.at[3] + y]))
        });
        Self { picture: Arc::new(Picture { width, height, rgba }), parts: parts.collect(), sheets }
    }
}

/// The pixels of `canvas` that `covers` cover, and nothing elsewhere.
fn cut<'a>(canvas: &Canvas, covers: impl Iterator<Item = &'a Cover>) -> Vec<u8> {
    let mut all = Cover::new();
    covers.for_each(|c| all.add(c));
    let mut out = vec![0; canvas.rgba.len()];
    for n in all.pixels() {
        let Some(from) = canvas.rgba.get(n * 4..n * 4 + 4) else { continue };
        out[n * 4..n * 4 + 4].copy_from_slice(&[from[0], from[1], from[2], 255]);
    }
    out
}

type Of = (Front, u64);

/// The last ones made.
#[derive(Debug, Default)]
pub struct Kept {
    stack: Option<(Of, Arc<Stack>)>,
    apart: Option<(Of, Arc<Apart>)>,
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// Which piece of `front` covers which. Nothing while it is not drawn.
    pub fn menus_stack(&mut self, front: &Front) -> Option<Arc<Stack>> {
        let of = (front.clone(), self.flat_rev(front)?);
        if let Some((at, stack)) = &self.menus.layers.stack
            && *at == of
        {
            return Some(stack.clone());
        }
        let (pieces, inks) = (self.pieces(front)?, self.menus_inks(front)?);
        let stack = Arc::new(Stack::of(&pieces, &inks));
        self.menus.layers.stack = Some((of, stack.clone()));
        Some(stack)
    }

    /// The layers of `front` apart from each other. The ones before stay while
    /// it is read.
    pub fn menus_apart(&mut self, front: &Front) -> Option<Arc<Apart>> {
        let of = (front.clone(), self.flat_rev(front)?);
        if let Some((at, apart)) = &self.menus.layers.apart
            && *at == of
        {
            return Some(apart.clone());
        }
        let (pieces, stack) = (self.pieces(front)?, self.menus_stack(front)?);
        let drawn: Option<Vec<Vec<u8>>> = (0..stack.sheets)
            .map(|sheet| {
                let on: BTreeSet<&str> = pieces.iter().enumerate().filter(|(n, _)| stack.level[*n] == Some(sheet)).map(|(_, p)| p.id.as_str()).collect();
                self.menus_sheet(front, &on)
            })
            .collect();
        let Some(drawn) = drawn else {
            return self.menus.layers.apart.as_ref().filter(|((at, _), _)| at == front).map(|(_, apart)| apart.clone());
        };
        let apart = Arc::new(Apart::new(&pieces, &stack, &drawn));
        self.menus.layers.apart = Some((of, apart.clone()));
        Some(apart)
    }

    /// The pixels of the pieces `on` of `front`.
    pub(crate) fn menus_sheet(&mut self, front: &Front, on: &BTreeSet<&str>) -> Option<Vec<u8>> {
        match front {
            Front::Hud(_) => {
                let state = self.hud.state.clone();
                let keep: HashSet<_> = on.iter().filter_map(|id| key_of(id)).collect();
                let picture = self.hud.read("a layer of a HUD", |s| s.draw_only(&state, &|key| keep.contains(&key)).ok_or_else(|| "It has nothing to draw".to_owned()));
                let picture = picture.ok()?;
                Some(cut(&picture.canvas, picture.placed.iter().filter_map(|p| p.cover.as_ref())))
            }
            // A package's is drawn at once: where another piece lies over one,
            // it has that one's pixels.
            Front::Package(_) => {
                let shot = &self.package_huds.drawn(false)?.ok()?.shot;
                Some(cut(&shot.canvas, shot.elements.iter().filter(|d| on.contains(d.id)).filter_map(|d| d.cover.as_ref())))
            }
            _ => Some(self.ui_screens.layer(on)?.rgba),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::menus::MenusAction;

    fn piece(id: &str, at: [f32; 4]) -> Piece {
        Piece {
            id: id.into(),
            name: id.into(),
            sort: crate::app::pieces::Sort::Picture,
            at,
            drawn: true,
            changed: false,
            stays: None,
            keeps: None,
            held: None,
            anchor: hud_edit::shapes::Anchor::Centre,
            text: None,
            notes: Vec::new(),
            part: None,
        }
    }

    #[test]
    fn a_piece_is_on_the_first_sheet_above_what_it_lies_over() {
        let mut pieces = vec![
            piece("panel", [0.0, 0.0, 200.0, 200.0]),
            piece("bar", [10.0, 10.0, 100.0, 30.0]),
            piece("word", [12.0, 12.0, 60.0, 28.0]),
            piece("away", [300.0, 0.0, 400.0, 20.0]),
        ];
        let stack = Stack::of(&pieces, &Inks::new());
        assert_eq!(stack.level, [Some(0), Some(1), Some(2), Some(0)]);
        assert_eq!((stack.sheets, &stack.over[2], &stack.under[0]), (3, &vec![0, 1], &vec![1, 2]));
        // What it draws counts, not its box.
        let inks = Inks::from([("word".to_owned(), [120.0, 12.0, 150.0, 28.0])]);
        assert_eq!(Stack::of(&pieces, &inks).over[2], [0]);
        pieces[1].drawn = false;
        assert_eq!(Stack::of(&pieces, &Inks::new()).level, [Some(0), None, Some(1), Some(0)]);
    }

    #[test]
    fn the_sheets_stand_apart_with_their_pieces() {
        let pieces = [piece("panel", [0.0, 0.0, 10.0, 10.0]), piece("bar", [0.0, 0.0, 5.0, 5.0])];
        let stack = Stack::of(&pieces, &Inks::new());
        let blank = vec![0; 640 * 480 * 4];
        let mut one = blank.clone();
        one[..4].copy_from_slice(&[200, 0, 0, 255]);
        let apart = Apart::new(&pieces, &stack, &[blank, one]);
        assert_eq!([apart.picture.width, apart.picture.height], [680, 510]);
        assert_eq!(apart.sheets, [[0.0, 30.0, 640.0, 510.0], [40.0, 0.0, 680.0, 480.0]], "the top one is right and up");
        assert_eq!(apart.parts, [(0, [0.0, 30.0, 10.0, 40.0]), (1, [40.0, 0.0, 45.0, 5.0])]);
        assert_eq!(apart.picture.rgba[40 * 4..40 * 4 + 3], [200, 0, 0]);
        assert_eq!(apart.picture.rgba[..3], GROUND[..3], "no sheet is there");
    }

    #[test]
    fn a_screen_of_ours_comes_apart() {
        let mut app = App::new();
        app.ui_screens.edit.ours.set_checkout(None);
        let front = Front::Ours("kit.choices".into());
        app.run_menus(MenusAction::Pick(front.clone()));
        let (pieces, stack, apart) = (app.pieces(&front).unwrap(), app.menus_stack(&front).unwrap(), app.menus_apart(&front).unwrap());
        assert!(stack.sheets > 1);
        assert_eq!(apart.sheets.len(), stack.sheets);
        assert_eq!(apart.parts.len(), pieces.iter().filter(|p| p.drawn).count());
        assert!(Arc::ptr_eq(&apart, &app.menus_apart(&front).unwrap()), "kept");
    }
}
