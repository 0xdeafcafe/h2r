//! Where a page's document and its panes go in the room between the
//! toolbar and the status bar, and the gaps between them.

use super::Place;
use crate::ui::kit::layout::{Area, Len, Stick};
use crate::app::panes::PANE_MIN;
use crate::ui::kit::tokens::size::{DOC_MIN, LIST_SIDE_MIN, PANE_GAP};

/// The least the document keeps, across and down. Across, the World's bar
/// has its right end whole there, and the arrow for the tools at its left.
pub(super) const DOCUMENT: [f32; 2] = [DOC_MIN, LIST_SIDE_MIN];
/// The least a pane is given.
pub(super) const PANE: f32 = PANE_MIN;

pub(super) fn upright(place: Place) -> bool {
    matches!(place, Place::Left | Place::Right)
}

pub(super) fn extent(area: Area, place: Place) -> f32 {
    area.size()[usize::from(!upright(place))]
}

/// A drawer can cover the room inside the window's bars.
pub(super) fn drawer_ends(room: f32) -> [f32; 2] {
    [PANE.min(room), room]
}

fn column(has: impl Fn(Place) -> bool) -> bool {
    has(Place::Right) || has(Place::Below)
}

/// A docked splitter leaves room for the bars and the other docked panes.
pub(super) fn docked_ends(all: Area, place: Place, has: impl Fn(Place) -> bool) -> [f32; 2] {
    let alongside = match place {
        Place::Left => if column(has) { PANE + PANE_GAP } else { 0.0 },
        Place::Right => if has(Place::Left) { PANE + PANE_GAP } else { 0.0 },
        Place::Below => PANE,
        Place::Foot => super::doc_tabs::HEIGHT,
    };
    drawer_ends((extent(all, place) - alongside - PANE_GAP).max(0.0))
}

/// The rectangles of one frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Placed {
    pub document: Area,
    pub panes: Vec<(Place, Area)>,
    /// The gaps, by the place each one sizes: `Right` is the whole column's
    /// width, whatever stands in it.
    pub gaps: Vec<(Place, Area)>,
}

impl Placed {
    pub(super) fn at(&self, place: Place) -> Option<Area> {
        self.panes.iter().find(|(p, _)| *p == place).map(|(_, r)| *r)
    }
}

/// Cut `all` up. `has` says whether something is docked at a place, `size`
/// how wide it is (how tall, for `Below` and `Foot`). The columns run the
/// full height and the foot is under the document alone.
pub(super) fn with_sizes(all: Area, has: impl Fn(Place) -> bool, size: impl Fn(Place) -> (f32, bool)) -> Placed {
    let mut out = Placed { document: all, ..Placed::default() };
    let right = has(Place::Right);
    let below = has(Place::Below);
    let left = has(Place::Left).then(|| size(Place::Left));
    let right_column = (right || below).then(|| size(Place::Right));
    if left.is_some() || right_column.is_some() {
        let [left_w, right_w] = widths(all.width(), left, right_column);
        let gap = |width: Option<(f32, bool)>| Len::Is(width.map_or(0.0, |_| PANE_GAP));
        let parts = [Len::Is(left_w), gap(left), Len::REST, gap(right_column), Len::Is(right_w)];
        let columns = all.columns(&parts, 0.0);
        let [left_area, left_gap, document, right_gap, column_area] = columns[..] else { unreachable!() };
        out.document = document;
        if left.is_some() {
            out.panes.push((Place::Left, left_area));
            out.gaps.push((Place::Left, left_gap));
        }
        if right_column.is_some() {
            out.gaps.push((Place::Right, right_gap));
            match (right, below) {
                (true, true) => {
                    let below = size(Place::Below).0.clamp(PANE, (all.height() - PANE_GAP - PANE).max(PANE)).floor();
                    let rows = column_area.rows(&[Len::REST, Len::Is(PANE_GAP), Len::Is(below)], 0.0);
                    let [right, gap, below] = rows[..] else { unreachable!() };
                    out.panes.extend([(Place::Right, right), (Place::Below, below)]);
                    out.gaps.push((Place::Below, gap));
                }
                (true, false) => out.panes.push((Place::Right, column_area)),
                _ => out.panes.push((Place::Below, column_area)),
            }
        }
    }
    if has(Place::Foot) {
        let (height, user_sized) = size(Place::Foot);
        let doc = if user_sized { super::doc_tabs::HEIGHT } else { DOCUMENT[1] };
        let foot = height.min(all.height() - doc - PANE_GAP).max(PANE).floor();
        let rows = out.document.rows(&[Len::REST, Len::Is(PANE_GAP), Len::Is(foot)], 0.0);
        let [document, gap, foot] = rows[..] else { unreachable!() };
        out.document = document;
        out.panes.push((Place::Foot, foot));
        out.gaps.push((Place::Foot, gap));
    }
    out
}

/// Keep the usual document width when the columns follow their defaults.
/// A size set on a grip may use that room, and takes precedence over an
/// opposite column on its usual size when the two would not fit.
fn widths(room: f32, left: Option<(f32, bool)>, right: Option<(f32, bool)>) -> [f32; 2] {
    let count = usize::from(left.is_some()) + usize::from(right.is_some());
    let wanted = [left, right].map(|size| size.map_or(0.0, |(v, _)| v.max(PANE)));
    let explicit = [left, right].map(|size| size.is_some_and(|(_, set)| set));
    if explicit == [false, false] {
        let wide = wanted.iter().sum::<f32>() + count as f32 * PANE_GAP;
        let fit = ((room - DOCUMENT[0]).max(0.0) / wide.max(1.0)).min(1.0);
        return [left, right].map(|size| size.map_or(0.0, |(v, _)| ((v + PANE_GAP) * fit - PANE_GAP).max(PANE).floor()));
    }

    let free = (room - count as f32 * PANE_GAP).max(0.0);
    if wanted.iter().sum::<f32>() <= free {
        return wanted.map(f32::floor);
    }
    let least = PANE.min(free / count as f32);
    match (left, right, explicit) {
        (Some(_), None, _) => [free.floor(), 0.0],
        (None, Some(_), _) => [0.0, free.floor()],
        (_, _, [true, false]) => {
            let left = wanted[0].min(free - least);
            [left.floor(), (free - left).floor()]
        }
        (_, _, [false, true]) => {
            let right = wanted[1].min(free - least);
            [(free - right).floor(), right.floor()]
        }
        _ => {
            let left = (free * wanted[0] / (wanted[0] + wanted[1])).clamp(least, free - least);
            [left.floor(), (free - left).floor()]
        }
    }
}

/// Where the panes of `place`, put away, slide out over `all`: along the
/// edge they went to, `size` big.
pub(super) fn slid_out(all: Area, place: Place, size: f32) -> Area {
    match place {
        Place::Left => all.stick(Stick::TopLeft, [size, all.height()]),
        Place::Right | Place::Below => all.stick(Stick::TopRight, [size, all.height()]),
        Place::Foot => all.stick(Stick::BottomLeft, [all.width(), size]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(all: Area, has: impl Fn(Place) -> bool, size: impl Fn(Place) -> f32) -> Placed {
        with_sizes(all, has, |place| (size(place), false))
    }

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
        let all = Area::new([0.0, 50.0], [1400.0, 800.0]);
        let placed = place(all, |_| true, size);
        assert_eq!(placed.document, Area::new([204.0, 50.0], [908.0, 616.0]));
        assert_eq!(
            placed.panes,
            [
                (Place::Left, Area::new([0.0, 50.0], [200.0, 800.0])),
                (Place::Right, Area::new([1116.0, 50.0], [284.0, 496.0])),
                (Place::Below, Area::new([1116.0, 550.0], [284.0, 300.0])),
                (Place::Foot, Area::new([204.0, 670.0], [908.0, 180.0])),
            ]
        );
    }

    #[test]
    fn a_gap_stands_between_every_two_parts_and_covers_neither() {
        let all = Area::new([0.0, 50.0], [1400.0, 800.0]);
        let placed = place(all, |_| true, size);
        let over = |a: Area, b: Area| {
            let (a0, a1) = a.corners();
            let (b0, b1) = b.corners();
            (0..2).all(|i| a0[i] < b1[i] && b0[i] < a1[i])
        };
        let parts: Vec<_> = placed.panes.iter().map(|(_, r)| *r).chain([placed.document]).collect();
        for (place, gap) in &placed.gaps {
            assert!(!parts.iter().any(|r| over(*r, *gap)), "{place:?} {gap:?}");
        }
        assert_eq!(placed.gaps.len(), 4);
        let filled: f32 = parts.iter().chain(placed.gaps.iter().map(|(_, r)| r)).map(|r| r.width() * r.height()).sum();
        assert_eq!(filled, 1400.0 * 800.0, "nothing is left bare");
    }

    #[test]
    fn a_narrow_window_keeps_its_document_and_a_bare_one_is_all_document() {
        let all = Area::new([0.0, 0.0], [700.0, 400.0]);
        assert_eq!(place(all, |_| false, size), Placed { document: all, ..Placed::default() });
        let placed = place(all, |p| matches!(p, Place::Left | Place::Right), |_| 400.0);
        assert_eq!(placed.document.width(), 352.0, "{placed:?}");
    }

    #[test]
    fn panes_and_gaps_are_clipped_when_the_window_is_smaller_than_their_minima() {
        let all = Area::new([10.0, 20.0], [100.0, 60.0]);
        let placed = place(all, |_| true, size);
        let (from, to) = all.corners();
        for r in placed.panes.iter().chain(&placed.gaps).map(|(_, r)| *r).chain([placed.document]) {
            let (start, end) = r.corners();
            assert!((0..2).all(|i| start[i] >= from[i] && end[i] <= to[i]), "{r:?} outside {all:?}");
        }
    }

    #[test]
    fn what_stands_below_alone_takes_the_column() {
        let all = Area::new([0.0, 0.0], [1000.0, 400.0]);
        let placed = place(all, |p| p == Place::Below, size);
        assert_eq!(placed.at(Place::Below), Some(Area::new([716.0, 0.0], [284.0, 400.0])));
    }

    #[test]
    fn a_pane_slides_out_along_its_own_edge() {
        let all = Area::new([10.0, 20.0], [1000.0, 400.0]);
        assert_eq!(slid_out(all, Place::Left, 200.0), Area::new([10.0, 20.0], [200.0, 400.0]));
        assert_eq!(slid_out(all, Place::Right, 200.0), Area::new([810.0, 20.0], [200.0, 400.0]));
        assert_eq!(slid_out(all, Place::Foot, 900.0), all, "no taller than the page");
    }
}
