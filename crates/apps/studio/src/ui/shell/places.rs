//! Where a page's document and its panes go in the room between the
//! toolbar and the status bar, and the gaps between them.

use super::{Place, Rect};
use crate::ui::kit::tokens::size::PANE_GAP;

/// The least the document keeps, across and down. Across, the World's bar
/// has its right end whole there, and the arrow for the tools at its left.
pub(super) const DOCUMENT: [f32; 2] = [352.0, 160.0];
/// The least a pane is given.
pub(super) const PANE: f32 = 80.0;

/// The rectangles of one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Placed {
    pub document: Rect,
    pub panes: Vec<(Place, Rect)>,
    /// The gaps, by the place each one sizes: `Right` is the whole column's
    /// width, whatever stands in it.
    pub gaps: Vec<(Place, Rect)>,
}

impl Placed {
    pub(super) fn at(&self, place: Place) -> Option<Rect> {
        self.panes.iter().find(|(p, _)| *p == place).map(|(_, r)| *r)
    }
}

/// Cut `all` up. `has` says whether something is docked at a place, `size`
/// how wide it is (how tall, for `Below` and `Foot`). The columns run the
/// full height and the foot is under the document alone.
pub(super) fn place(all: Rect, has: impl Fn(Place) -> bool, size: impl Fn(Place) -> f32) -> Placed {
    let mut out = Placed::default();
    let [mut x, y] = all.pos;
    let [mut w, h] = all.size;
    let left = has(Place::Left).then(|| size(Place::Left));
    let column = (has(Place::Right) || has(Place::Below)).then(|| size(Place::Right));
    let wide = [left, column].into_iter().flatten().map(|v| v + PANE_GAP).sum::<f32>();
    // Columns too wide for the window give way alike.
    let fit = ((w - DOCUMENT[0]).max(0.0) / wide.max(1.0)).min(1.0);
    let across = |v: f32| ((v + PANE_GAP) * fit - PANE_GAP).max(PANE).floor();
    if let Some(left) = left.map(across) {
        out.panes.push((Place::Left, Rect::new(x, y, left, h)));
        out.gaps.push((Place::Left, Rect::new(x + left, y, PANE_GAP, h)));
        x += left + PANE_GAP;
        w -= left + PANE_GAP;
    }
    if let Some(right) = column.map(across) {
        w -= right + PANE_GAP;
        let at = x + w + PANE_GAP;
        out.gaps.push((Place::Right, Rect::new(at - PANE_GAP, y, PANE_GAP, h)));
        match (has(Place::Right), has(Place::Below)) {
            (true, true) => {
                let below = size(Place::Below).clamp(PANE, (h - PANE_GAP - PANE).max(PANE)).floor();
                let over = h - below - PANE_GAP;
                out.panes.push((Place::Right, Rect::new(at, y, right, over)));
                out.panes.push((Place::Below, Rect::new(at, y + over + PANE_GAP, right, below)));
                out.gaps.push((Place::Below, Rect::new(at, y + over, right, PANE_GAP)));
            }
            (true, false) => out.panes.push((Place::Right, Rect::new(at, y, right, h))),
            _ => out.panes.push((Place::Below, Rect::new(at, y, right, h))),
        }
    }
    let mut tall = h;
    if has(Place::Foot) {
        let foot = size(Place::Foot).min(h - DOCUMENT[1] - PANE_GAP).max(PANE).floor();
        tall -= foot + PANE_GAP;
        out.panes.push((Place::Foot, Rect::new(x, y + tall + PANE_GAP, w, foot)));
        out.gaps.push((Place::Foot, Rect::new(x, y + tall, w, PANE_GAP)));
    }
    out.document = Rect::new(x, y, w, tall);
    out
}

/// Where the panes of `place`, put away, slide out over `all`: along the
/// edge they went to, `size` big.
pub(super) fn slid_out(all: Rect, place: Place, size: f32) -> Rect {
    let [w, h] = all.size;
    match place {
        Place::Left => Rect::new(all.pos[0], all.pos[1], size.min(w), h),
        Place::Right | Place::Below => {
            let size = size.min(w);
            Rect::new(all.pos[0] + w - size, all.pos[1], size, h)
        }
        Place::Foot => {
            let size = size.min(h);
            Rect::new(all.pos[0], all.pos[1] + h - size, w, size)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size(place: Place) -> f32 {
        match place {
            Place::Left => 200.0,
            Place::Right => 284.0,
            Place::Below => 300.0,
            Place::Foot => 180.0,
        }
    }

    #[test]
    fn the_columns_run_the_full_height_and_the_foot_is_under_the_document() {
        let all = Rect::new(0.0, 50.0, 1400.0, 800.0);
        let placed = place(all, |_| true, size);
        assert_eq!(placed.document, Rect::new(204.0, 50.0, 908.0, 616.0));
        assert_eq!(
            placed.panes,
            [
                (Place::Left, Rect::new(0.0, 50.0, 200.0, 800.0)),
                (Place::Right, Rect::new(1116.0, 50.0, 284.0, 496.0)),
                (Place::Below, Rect::new(1116.0, 550.0, 284.0, 300.0)),
                (Place::Foot, Rect::new(204.0, 670.0, 908.0, 180.0)),
            ]
        );
    }

    #[test]
    fn a_gap_stands_between_every_two_parts_and_covers_neither() {
        let all = Rect::new(0.0, 50.0, 1400.0, 800.0);
        let placed = place(all, |_| true, size);
        let over = |a: &Rect, b: &Rect| (0..2).all(|i| a.pos[i] < b.pos[i] + b.size[i] && b.pos[i] < a.pos[i] + a.size[i]);
        let parts: Vec<Rect> = placed.panes.iter().map(|(_, r)| *r).chain([placed.document]).collect();
        for (place, gap) in &placed.gaps {
            assert!(!parts.iter().any(|r| over(r, gap)), "{place:?} {gap:?}");
        }
        assert_eq!(placed.gaps.len(), 4);
        let area = |r: &Rect| r.size[0] * r.size[1];
        let filled: f32 = parts.iter().chain(placed.gaps.iter().map(|(_, r)| r)).map(area).sum();
        assert_eq!(filled, 1400.0 * 800.0, "nothing is left bare");
    }

    #[test]
    fn a_narrow_window_keeps_its_document_and_a_bare_one_is_all_document() {
        let all = Rect::new(0.0, 0.0, 700.0, 400.0);
        assert_eq!(place(all, |_| false, size), Placed { document: all, ..Placed::default() });
        let placed = place(all, |p| matches!(p, Place::Left | Place::Right), |_| 400.0);
        assert!(placed.document.size[0] >= DOCUMENT[0], "{placed:?}");
    }

    #[test]
    fn what_stands_below_alone_takes_the_column() {
        let all = Rect::new(0.0, 0.0, 1000.0, 400.0);
        let placed = place(all, |p| p == Place::Below, size);
        assert_eq!(placed.at(Place::Below), Some(Rect::new(716.0, 0.0, 284.0, 400.0)));
    }

    #[test]
    fn a_pane_slides_out_along_its_own_edge() {
        let all = Rect::new(10.0, 20.0, 1000.0, 400.0);
        assert_eq!(slid_out(all, Place::Left, 200.0), Rect::new(10.0, 20.0, 200.0, 400.0));
        assert_eq!(slid_out(all, Place::Right, 200.0), Rect::new(810.0, 20.0, 200.0, 400.0));
        assert_eq!(slid_out(all, Place::Foot, 900.0), all, "no taller than the page");
    }
}
