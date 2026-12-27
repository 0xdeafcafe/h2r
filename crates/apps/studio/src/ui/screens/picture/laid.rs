//! What is put on the picture whole: a mark, a file, or what was copied. It
//! is a layer of its own from the start, and its corners are dragged until
//! it is put down.

use std::sync::Arc;

use bitmap_edit::{Canvas, Change, Document, Error, NodeId, Place, Rect, Warp, resample};

use super::hand::Hand;
use super::inter::Inter;
use super::sheet::{covered, doc, pick_layer, picked};
use crate::app::App;
use crate::app::texture_editor::Clip;
use crate::ui::screens::parts::Run;

/// A mark's own picture, its longer side.
const SIDE: u32 = 256;
/// Tries across and down a pixel, for a mark's edge.
const FINE: u32 = 4;
/// How much of the picture's width a mark has when it is put on.
const SHARE: f32 = 0.25;

/// A mark the Decal tool puts on.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) enum Decal {
    #[default]
    Number,
    Stripe,
    Stripes,
    Chevrons,
    Star,
    Ring,
    /// A picture that was brought in, by its name.
    Own(String, Arc<Clip>),
}

impl Decal {
    pub(super) const MADE: [Decal; 6] = [Decal::Number, Decal::Stripe, Decal::Stripes, Decal::Chevrons, Decal::Star, Decal::Ring];

    pub(super) fn words(&self) -> &str {
        match self {
            Decal::Number => "Number",
            Decal::Stripe => "Stripe",
            Decal::Stripes => "Two stripes",
            Decal::Chevrons => "Chevrons",
            Decal::Star => "Star",
            Decal::Ring => "Ring",
            Decal::Own(name, _) => name,
        }
    }

    /// The mark in `colour`, `number` for the one that says something.
    fn picture(&self, number: &str, colour: [u8; 4]) -> Result<Clip, String> {
        // Across and down its own box, from the middle, -1 to 1.
        let (size, inside): ([u32; 2], fn(f32, f32) -> bool) = match self {
            Decal::Own(_, clip) => return Ok(Clip::clone(clip)),
            Decal::Number => return letters(number, colour),
            Decal::Stripe => ([SIDE, SIDE / 4], |_, _| true),
            Decal::Stripes => ([SIDE, SIDE / 2], |_, y| y.abs() > 0.3),
            Decal::Chevrons => ([SIDE, SIDE / 2], |x, y| (x * 1.5 + 1.5 + y.abs() * 0.5 - 0.5).rem_euclid(1.0) < 0.5),
            Decal::Star => ([SIDE, SIDE], star),
            Decal::Ring => ([SIDE, SIDE], |x, y| (0.7..=1.0).contains(&x.hypot(y))),
        };
        let [w, h] = size;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for (x, y) in (0..w * h).map(|n| (n % w, n / w)) {
            let at = |n: u32, k: u32, side: u32| ((n as f32 + (k as f32 + 0.5) / FINE as f32) / side as f32) * 2.0 - 1.0;
            let hits = (0..FINE * FINE).filter(|k| inside(at(x, k % FINE, w), at(y, k / FINE, h))).count() as u32;
            rgba.extend([colour[0], colour[1], colour[2], (hits * u32::from(colour[3]) / (FINE * FINE)) as u8]);
        }
        Ok(Clip { width: w, height: h, rgba })
    }
}

/// A star of five points, one of them up.
fn star(x: f32, y: f32) -> bool {
    const FIFTH: f32 = std::f32::consts::TAU / 5.0;
    // How far in its dents are, for points that run straight across.
    const DENT: f32 = 0.382;
    let turn = x.atan2(-y).rem_euclid(FIFTH);
    let turn = turn.min(FIFTH - turn);
    let (sin, cos) = (FIFTH * 0.5).sin_cos();
    // The edge from the point at (0, 1) to the dent beside it.
    let (dx, dy) = (DENT * sin, DENT * cos - 1.0);
    let far = x.hypot(y);
    let (px, py) = (far * turn.sin(), far * turn.cos());
    dx * (py - 1.0) - dy * px <= 0.0
}

/// `words` as large as a mark, cut to what they cover.
fn letters(words: &str, colour: [u8; 4]) -> Result<Clip, String> {
    let words = if words.trim().is_empty() { "0" } else { words.trim() };
    let high = SIDE as f32 * 0.5;
    let wide = SIDE * (words.chars().count().min(8) as u32).max(1);
    let mut d = Document::new(wide, SIDE).map_err(|e| e.to_string())?;
    let hand = Hand { words: words.to_owned(), letters: high, ..Hand::default() };
    let text = bitmap_edit::Text { colour, ..hand.text([high * 0.25, SIDE as f32 * 0.75]) };
    let id = Document::add_text(&mut d, &text, &Inter::new()?, Place::Top).map_err(|e| e.to_string())?;
    let r = covered(&d, id);
    let cut = d.node(id).and_then(|n| n.canvas()).filter(|_| !r.is_empty()).map(|c| c.read_rect(r).1);
    Ok(Clip { width: r.w, height: r.h, rgba: cut.ok_or("Type a number for the mark")? })
}

/// What a press took hold of.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    /// The corner, or all of it.
    corner: Option<usize>,
    from: [f32; 2],
    was: [[f32; 2]; 4],
}

/// What is put on, and its corners: the top left, then on round.
pub(super) struct Laid {
    name: String,
    /// Its pixels, no larger than the picture it goes on.
    pixels: Canvas,
    pub corners: [[f32; 2]; 4],
    id: Option<NodeId>,
    over: Option<NodeId>,
    held: Option<Held>,
    /// The mark it is, as it was made last.
    mark: Option<(Decal, String, [u8; 4])>,
}

/// `clip` no larger than `w` by `h`.
fn fitted(clip: &Clip, [w, h]: [u32; 2]) -> Result<Canvas, String> {
    let share = (w as f32 / clip.width as f32).min(h as f32 / clip.height as f32).min(1.0);
    let [tw, th] = [clip.width, clip.height].map(|s| ((s as f32 * share).round() as u32).max(1));
    let rgba = resample(&clip.rgba, clip.width, clip.height, tw, th).map_err(|e| e.to_string())?;
    Canvas::from_rgba(tw, th, &rgba).map_err(|e| e.to_string())
}

fn boxed([x, y]: [f32; 2], [w, h]: [f32; 2]) -> [[f32; 2]; 4] {
    let (a, b) = ([x - w * 0.5, y - h * 0.5], [x + w * 0.5, y + h * 0.5]);
    [a, [b[0], a[1]], b, [a[0], b[1]]].map(|p| p.map(f32::round))
}

/// Whether `p` is inside the four corners.
fn inside(corners: &[[f32; 2]; 4], p: [f32; 2]) -> bool {
    let side = |n: usize| {
        let (a, b) = (corners[n], corners[(n + 1) % 4]);
        (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])
    };
    let all: [f32; 4] = std::array::from_fn(side);
    all.iter().all(|s| *s >= 0.0) || all.iter().all(|s| *s <= 0.0)
}

fn size_of(app: &App) -> Result<[u32; 2], String> {
    doc(app).map(|d| [d.width(), d.height()]).ok_or_else(|| "No picture is open".to_owned())
}

impl Laid {
    /// Puts `clip` on as a new layer over the picked one, in the picture's
    /// middle or as `corners` have it.
    pub(super) fn new(app: &mut App, name: &str, clip: &Clip, corners: Option<[[f32; 2]; 4]>, run: &mut Run) -> Result<Laid, String> {
        let size = size_of(app)?;
        let pixels = fitted(clip, size)?;
        let own = [pixels.width() as f32, pixels.height() as f32];
        let corners = corners.unwrap_or_else(|| boxed(size.map(|s| s as f32 * 0.5), own));
        let mut laid = Laid { name: name.to_owned(), pixels, corners, id: None, over: picked(app), held: None, mark: None };
        laid.put(app, run)?;
        Ok(laid)
    }

    /// Puts the hand's mark on at `at`, and holds it.
    pub(super) fn mark(app: &mut App, hand: &Hand, at: [f32; 2], run: &mut Run) -> Result<Laid, String> {
        let made = (hand.decal.clone(), hand.number.clone(), hand.colour());
        let clip = made.0.picture(&made.1, made.2)?;
        let [w, _] = size_of(app)?;
        let wide = (w as f32 * SHARE).max(4.0);
        let corners = boxed(at, [wide, wide * clip.height as f32 / clip.width as f32]);
        let mut laid = Laid::new(app, made.0.words(), &clip, Some(corners), run)?;
        laid.mark = Some(made);
        laid.held = Some(Held { corner: None, from: at, was: corners });
        Ok(laid)
    }

    /// Makes the mark again when the tool's options are others.
    pub(super) fn follow(&mut self, app: &mut App, hand: &Hand, run: &mut Run) -> Result<(), String> {
        let Some(made) = &self.mark else { return Ok(()) };
        let now = (hand.decal.clone(), hand.number.clone(), hand.colour());
        if *made == now {
            return Ok(());
        }
        let clip = now.0.picture(&now.1, now.2)?;
        self.pixels = fitted(&clip, size_of(app)?)?;
        now.0.words().clone_into(&mut self.name);
        self.mark = Some(now);
        self.put(app, run)
    }

    /// Whether its layer is still there: an undo may have taken it.
    pub(super) fn there(&self, app: &App) -> bool {
        self.id.is_some_and(|id| doc(app).is_some_and(|d| d.node(id).is_some()))
    }

    /// Draws it into its layer between its corners. A drag is one step.
    fn put(&mut self, app: &mut App, run: &mut Run) -> Result<(), String> {
        let r = self.pixels.bounds();
        let (_, rgba) = self.pixels.read_rect(r);
        let warp = Warp::Quad { from: r, to: self.corners };
        let (id, over, name) = (self.id, self.over, &self.name);
        let id = app.picture_edit(run.dragged(false), |d| {
            d.as_one(|d| {
                // What is selected says nothing of where it goes.
                let chosen = d.selection().cloned();
                d.set_selection(None)?;
                let id = match id.filter(|id| d.node(*id).is_some()) {
                    Some(id) => {
                        d.write_pixels(id, d.bounds(), &vec![0; d.width() as usize * d.height() as usize * 4])?;
                        d.set(id, Change::Name(name.clone()))?;
                        id
                    }
                    None => {
                        let id = d.add_layer(name, over.filter(|id| d.node(*id).is_some()).map_or(Place::Top, Place::Above))?;
                        // A piece of bumps is directions. A mark is pressed in.
                        if !bitmap_edit::is_grey(&rgba) {
                            d.set(id, Change::Relief(false))?;
                        }
                        id
                    }
                };
                d.write_pixels(id, Rect::new(0, 0, r.w, r.h), &rgba)?;
                d.transform(id, &warp)?;
                d.set_selection(chosen)?;
                Ok::<_, Error>(id)
            })
        })?;
        self.id = Some(id);
        pick_layer(app, id);
        Ok(())
    }

    /// Whether a press at `at` took hold of a corner, as `on` finds one, or
    /// of all of it.
    pub(super) fn press(&mut self, at: [f32; 2], on: impl Fn([f32; 2], [f32; 2]) -> bool) -> bool {
        let corner = self.corners.iter().position(|c| on(*c, at));
        if corner.is_none() && !inside(&self.corners, at) {
            return false;
        }
        self.held = Some(Held { corner, from: at, was: self.corners });
        true
    }

    /// The pointer is at `at`. With `keep` a corner keeps its shape.
    pub(super) fn go(&mut self, app: &mut App, at: [f32; 2], keep: bool, run: &mut Run) {
        let Some(Held { corner, from, was }) = self.held else { return };
        let by = [0, 1].map(|i| at[i] - from[i]);
        let to = match corner {
            None => was.map(|c| [0, 1].map(|i| (c[i] + by[i]).round())),
            Some(n) if keep => {
                // About the corner across from it.
                let fixed = was[(n + 2) % 4];
                let old = [0, 1].map(|i| was[n][i] - fixed[i]);
                let new = [0, 1].map(|i| old[i] + by[i]);
                let long = old[0].hypot(old[1]).max(1e-3);
                let share = ((new[0] * old[0] + new[1] * old[1]) / (long * long)).max(0.01);
                was.map(|c| [0, 1].map(|i| fixed[i] + (c[i] - fixed[i]) * share))
            }
            Some(n) => {
                let mut to = was;
                to[n] = [0, 1].map(|i| was[n][i] + by[i]);
                to
            }
        };
        if to == self.corners {
            return;
        }
        let before = std::mem::replace(&mut self.corners, to);
        // Corners with a dent between them make no shape: it stays as it was.
        if self.put(app, run).is_err() {
            self.corners = before;
        }
    }

    pub(super) fn let_go(&mut self) {
        self.held = None;
    }

    pub(super) fn is_held(&self) -> bool {
        self.held.is_some()
    }

    pub(super) fn held_corner(&self) -> Option<usize> {
        self.held?.corner
    }

    /// Takes it off again.
    pub(super) fn off(self, app: &mut App, run: &mut Run) -> Result<(), String> {
        let id = self.id;
        app.picture_edit(run.dragged(true), |d| match id.filter(|id| d.node(*id).is_some()) {
            Some(id) => d.remove(id),
            None => Ok(()),
        })
    }

    pub(super) fn sides(&self) -> [[[f32; 2]; 2]; 4] {
        std::array::from_fn(|n| [self.corners[n], self.corners[(n + 1) % 4]])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mark_has_a_shape_in_its_colour() {
        for mark in Decal::MADE {
            let clip = mark.picture("7", [200, 30, 20, 255]).unwrap();
            let on = clip.rgba.chunks_exact(4).filter(|p| p[3] > 127).count();
            let all = (clip.width * clip.height) as usize;
            assert!(on > all / 8 && (on < all || mark == Decal::Stripe), "{mark:?} covers {on} of {all}");
            assert!(clip.rgba.chunks_exact(4).filter(|p| p[3] == 255).all(|p| p[..3] == [200, 30, 20]), "{mark:?}");
        }
    }

    #[test]
    fn a_star_has_a_point_up_and_a_dent_below() {
        assert!(star(0.0, -0.95) && star(0.0, 0.0));
        assert!(!star(0.0, 0.6) && !star(0.6, -0.8));
    }

    #[test]
    fn a_press_is_on_a_corner_inside_or_beside() {
        let pixels = Canvas::new(4, 4, [9; 4]).unwrap();
        let mut laid = Laid { name: String::new(), pixels, corners: boxed([20.0, 20.0], [20.0, 10.0]), id: None, over: None, held: None, mark: None };
        assert_eq!(laid.corners, [[10.0, 15.0], [30.0, 15.0], [30.0, 25.0], [10.0, 25.0]]);
        let near = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 3.0;
        assert!(laid.press([31.0, 26.0], near) && laid.held_corner() == Some(2));
        assert!(laid.press([20.0, 20.0], near) && laid.held_corner().is_none() && laid.is_held());
        laid.let_go();
        assert!(!laid.press([50.0, 20.0], near) && !laid.is_held());
    }
}
