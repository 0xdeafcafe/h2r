//! Where a screen's document and its panes go in the room between the
//! toolbar and the status bar.

use super::{Place, Rect};
use crate::ui::kit::tokens::size::PANE_GAP;

/// The least the document keeps, across and down.
const DOCUMENT: [f32; 2] = [320.0, 160.0];
/// The least a pane is given.
const PANE: f32 = 80.0;

/// The rectangles of one frame.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Placed {
    pub document: Rect,
    pub panes: Vec<(Place, Rect)>,
}

/// Cut `all` up: `size` is what a place takes (its width, or its height
/// for `Below` and `Foot`), or `None` when nothing sits there. The columns
/// run the full height and the foot is under the document alone.
pub(super) fn place(all: Rect, size: impl Fn(Place) -> Option<f32>) -> Placed {
    let mut panes = Vec::new();
    let [mut x, y] = all.pos;
    let [mut w, h] = all.size;
    let column = size(Place::Right).or(size(Place::Below).map(|_| 284.0));
    let wide = [size(Place::Left), column].into_iter().flatten().map(|v| v + PANE_GAP).sum::<f32>();
    // Columns too wide for the window give way alike.
    let fit = ((w - DOCUMENT[0]).max(0.0) / wide.max(1.0)).min(1.0);
    let across = |v: f32| ((v + PANE_GAP) * fit - PANE_GAP).max(PANE).floor();
    if let Some(left) = size(Place::Left).map(across) {
        panes.push((Place::Left, Rect::new(x, y, left, h)));
        x += left + PANE_GAP;
        w -= left + PANE_GAP;
    }
    if let Some(right) = column.map(across) {
        w -= right + PANE_GAP;
        let at = x + w + PANE_GAP;
        match (size(Place::Right), size(Place::Below)) {
            (Some(_), Some(below)) => {
                let below = below.clamp(PANE, (h - PANE_GAP - PANE).max(PANE)).floor();
                let over = h - below - PANE_GAP;
                panes.push((Place::Right, Rect::new(at, y, right, over)));
                panes.push((Place::Below, Rect::new(at, y + over + PANE_GAP, right, below)));
            }
            (Some(_), None) => panes.push((Place::Right, Rect::new(at, y, right, h))),
            _ => panes.push((Place::Below, Rect::new(at, y, right, h))),
        }
    }
    let mut tall = h;
    if let Some(foot) = size(Place::Foot) {
        let foot = foot.min(h - DOCUMENT[1] - PANE_GAP).max(PANE).floor();
        tall -= foot + PANE_GAP;
        panes.push((Place::Foot, Rect::new(x, y + tall + PANE_GAP, w, foot)));
    }
    Placed { document: Rect::new(x, y, w, tall), panes }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_columns_run_the_full_height_and_the_foot_is_under_the_document() {
        let all = Rect::new(0.0, 50.0, 1400.0, 800.0);
        let placed = place(all, |p| {
            Some(match p {
                Place::Left => 200.0,
                Place::Right => 284.0,
                Place::Below => 300.0,
                Place::Foot => 180.0,
            })
        });
        assert_eq!(placed.document, Rect::new(206.0, 50.0, 904.0, 614.0));
        assert_eq!(
            placed.panes,
            [
                (Place::Left, Rect::new(0.0, 50.0, 200.0, 800.0)),
                (Place::Right, Rect::new(1116.0, 50.0, 284.0, 494.0)),
                (Place::Below, Rect::new(1116.0, 550.0, 284.0, 300.0)),
                (Place::Foot, Rect::new(206.0, 670.0, 904.0, 180.0)),
            ]
        );
    }

    #[test]
    fn a_narrow_window_keeps_its_document_and_a_bare_one_is_all_document() {
        let all = Rect::new(0.0, 0.0, 700.0, 400.0);
        assert_eq!(place(all, |_| None), Placed { document: all, panes: Vec::new() });
        let placed = place(all, |p| matches!(p, Place::Left | Place::Right).then_some(400.0));
        assert!(placed.document.size[0] >= DOCUMENT[0], "{placed:?}");
    }
}
