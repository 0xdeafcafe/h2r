//! How far the pieces of what is in front are from each other
//! (docs/apps/studio/design/hud-ui.md, "Measure"): what each really draws
//! within its box, the gaps from one to what is next to it, and the lines
//! the screens are laid out by. All in pixels of the picture at 640 by 480,
//! a box as left, top, right, bottom.

use std::collections::BTreeMap;
use std::sync::Arc;

use hud_edit::Mode;
use hud_edit::place::Frame;

use super::App;
use crate::app::pieces::{Front, SIZE, Side, hud_piece};
use crate::app::screen_kit::ui_kit::data;

/// The box of what each piece really draws, by its id.
pub type Inks = BTreeMap<String, [f32; 4]>;

/// The whole of the picture.
pub const SCREEN: [f32; 4] = [0.0, 0.0, SIZE[0], SIZE[1]];

/// The part of it a player of `mode` has: the first of a split screen.
pub fn screen(front: &Front, mode: Mode) -> [f32; 4] {
    let [w, h] = SIZE;
    match mode {
        Mode::Half if front.is_hud() => [0.0, 0.0, w, h * 0.5],
        Mode::Quarter if front.is_hud() => [0.0, 0.0, w * 0.5, h * 0.5],
        _ => SCREEN,
    }
}

/// What a gap ends at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// One of the others, by its number among them.
    Piece(usize),
    Panel,
    Screen,
}

/// The room beside a box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gap {
    pub side: Side,
    /// The line it is drawn as, from the box.
    pub from: [f32; 2],
    pub to: [f32; 2],
    pub px: f32,
    pub end: End,
}

/// A line the screens are laid out by.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    pub name: &'static str,
    /// Down the picture at so many pixels from its left, or across it at so
    /// many from its top.
    pub down: bool,
    pub at: f32,
}

/// What is measured from: the axis, and whether it is the far side.
const SIDES: [(Side, usize, bool); 4] = [(Side::Left, 0, false), (Side::Top, 1, false), (Side::Right, 0, true), (Side::Bottom, 1, true)];

fn inside(at: &[f32; 4], of: &[f32; 4]) -> bool {
    at[0] >= of[0] && at[1] >= of[1] && at[2] <= of[2] && at[3] <= of[3]
}

fn gap(at: &[f32; 4], (side, i, far): (Side, usize, bool), to: f32, across: f32, end: End) -> Gap {
    let edge = if far { at[i + 2] } else { at[i] };
    let on = |v: f32| if i == 0 { [v, across] } else { [across, v] };
    Gap { side, from: on(edge), to: on(to), px: if far { to - edge } else { edge - to }, end }
}

/// The gap at each side of `at` to the nearest of `others` that stands
/// beside it there, or to the edge of the `panel` it is in, or of the `screen`.
/// One that lies under it or over it is beside it nowhere.
pub fn gaps(at: [f32; 4], others: &[[f32; 4]], panel: Option<[f32; 4]>, screen: [f32; 4]) -> Vec<Gap> {
    let mut out = Vec::new();
    for (side, i, far) in SIDES {
        let j = 1 - i;
        let edge = if far { at[i + 2] } else { at[i] };
        let near = others.iter().enumerate().filter_map(|(n, o)| {
            let shared = [at[j].max(o[j]), at[j + 2].min(o[j + 2])];
            let to = if far { o[i] } else { o[i + 2] };
            let px = if far { to - edge } else { edge - to };
            (shared[1] > shared[0] && px >= 0.0).then_some((px, n, to, (shared[0] + shared[1]) * 0.5))
        });
        let near = near.min_by(|a, b| a.0.total_cmp(&b.0));
        out.push(match near {
            Some((_, n, to, across)) => gap(&at, (side, i, far), to, across, End::Piece(n)),
            None => {
                let (of, end) = match panel.filter(|p| inside(&at, p)) {
                    Some(p) => (p, End::Panel),
                    None => (screen, End::Screen),
                };
                gap(&at, (side, i, far), if far { of[i + 2] } else { of[i] }, (at[j] + at[j + 2]) * 0.5, end)
            }
        });
    }
    out
}

/// The gaps between `at` and `other` alone, `n` of the others: across, and
/// down. Of one in the other, how far its sides are from it.
pub fn between(at: [f32; 4], n: usize, other: [f32; 4]) -> Vec<Gap> {
    let mut out = Vec::new();
    let within = inside(&at, &other) || inside(&other, &at);
    for (side, i, far) in SIDES {
        let j = 1 - i;
        let edge = if far { at[i + 2] } else { at[i] };
        let shared = [at[j].max(other[j]), at[j + 2].min(other[j + 2])];
        let across = if shared[1] > shared[0] { (shared[0] + shared[1]) * 0.5 } else { (at[j] + at[j + 2]) * 0.5 };
        let to = match (within, far) {
            (true, true) | (false, false) => other[i + 2],
            (true, false) | (false, true) => other[i],
        };
        let clear = if far { to - edge } else { edge - to };
        if within || clear >= 0.0 {
            out.push(gap(&at, (side, i, far), to, across, End::Piece(n)));
        }
    }
    out
}

/// `at` moved so that `gap`, one of its own, is `px`.
pub fn margin(at: [f32; 4], gap: &Gap, px: f32) -> [f32; 4] {
    let by = px - gap.px;
    let [x, y] = match gap.side {
        Side::Left => [by, 0.0],
        Side::Top => [0.0, by],
        Side::Right => [-by, 0.0],
        Side::Bottom => [0.0, -by],
    };
    [at[0] + x, at[1] + y, at[2] + x, at[3] + y]
}

/// How far what is drawn (`ink`) is from each side of its box.
pub fn padding(at: [f32; 4], ink: [f32; 4]) -> [f32; 4] {
    [ink[0] - at[0], ink[1] - at[1], at[2] - ink[2], at[3] - ink[3]]
}

/// The lines of the design file every screen of the menus is laid out by.
const DESIGN: [(&str, &str, bool); 6] = [
    ("page_left", "Page left", true),
    ("column_right", "Column", true),
    ("list_right", "List", true),
    ("page_right", "Page right", true),
    ("page_top", "Page top", false),
    ("page_foot", "Page foot", false),
];

/// The lines `front` is laid out by: those of the design file for a menu, the
/// middles of a HUD's frame for a HUD.
pub fn guides(front: &Front, mode: Mode) -> Vec<Guide> {
    if front.is_hud() {
        let r = Frame::for_mode(mode).rect();
        return vec![
            Guide { name: "Middle", down: true, at: (r.x0 + r.x1) * 0.5 },
            Guide { name: "Middle", down: false, at: (r.y0 + r.y1) * 0.5 },
        ];
    }
    let design = data::design();
    let half = SIZE.map(|v| v * 0.5);
    let line = |(key, name, down): &(&str, &'static str, bool)| {
        let v = design.spacing(key).ok()? as f32;
        Some(Guide { name, down: *down, at: if *down { half[0] + v } else { half[1] - v } })
    };
    DESIGN.iter().filter_map(line).collect()
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    /// What each piece of `front` really draws. Nothing while it is not
    /// drawn.
    pub fn menus_inks(&mut self, front: &Front) -> Option<Arc<Inks>> {
        let of = (front.clone(), self.flat_rev(front)?);
        if let Some((at, inks)) = &self.menus.inks
            && *at == of
        {
            return Some(inks.clone());
        }
        let four = |r: hud_edit::place::Rect| [r.x0, r.y0, r.x1, r.y1];
        let inks: Inks = match front {
            Front::Hud(_) => {
                let placed = &self.hud.shot()?.picture.placed;
                placed.iter().filter_map(|p| Some((hud_piece(p.hud, p.key)?, four(p.cover.as_ref()?.bounds()?)))).collect()
            }
            Front::Package(_) => {
                let shot = &self.package_huds.drawn(false)?.ok()?.shot;
                shot.elements.iter().filter_map(|d| Some((d.id.to_owned(), four(d.cover.as_ref()?.bounds()?)))).collect()
            }
            _ => self.ui_screens.inks()?,
        };
        let inks = Arc::new(inks);
        self.menus.inks = Some((of, inks.clone()));
        Some(inks)
    }

    /// The panel the pieces of `front` stand in, where it has one.
    pub fn menus_panel(&mut self, front: &Front) -> Option<[f32; 4]> {
        if !front.is_menu() {
            return None;
        }
        let r = self.ui_screens.shot()?.rules.panel?;
        Some(crate::app::pieces::from_middle([r.top, r.left, r.bottom, r.right]))
    }

    /// The gaps round piece `on` of `front`, and what each ends at.
    pub fn menus_gaps(&mut self, front: &Front, on: &str) -> Option<Vec<(Gap, Option<String>)>> {
        let pieces = self.pieces(front)?;
        let at = pieces.iter().find(|p| p.id == on)?.at;
        let (panel, screen) = (self.menus_panel(front), screen(front, self.flat_mode(front)));
        let others: Vec<_> = pieces.iter().filter(|p| p.id != on && p.drawn).collect();
        let boxes: Vec<[f32; 4]> = others.iter().map(|p| p.at).collect();
        let named = |end| if let End::Piece(n) = end { Some(others[n].id.clone()) } else { None };
        Some(gaps(at, &boxes, panel, screen).into_iter().map(|g| (g, named(g.end))).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT: [f32; 4] = [100.0, 100.0, 200.0, 140.0];

    fn of(gaps: &[Gap], side: Side) -> (f32, End) {
        let g = gaps.iter().find(|g| g.side == side).unwrap();
        (g.px, g.end)
    }

    #[test]
    fn a_gap_ends_at_the_nearest_beside_it_or_at_the_edge() {
        let others = [[20.0, 110.0, 60.0, 120.0], [10.0, 110.0, 80.0, 120.0], [220.0, 300.0, 240.0, 320.0]];
        let found = gaps(AT, &others, None, SCREEN);
        assert_eq!(of(&found, Side::Left), (20.0, End::Piece(1)));
        assert_eq!(of(&found, Side::Right), (440.0, End::Screen), "the third is lower down");
        assert_eq!(of(&found, Side::Top), (100.0, End::Screen));
        assert_eq!(of(&gaps(AT, &others, Some([90.0, 90.0, 300.0, 300.0]), SCREEN), Side::Bottom), (160.0, End::Panel));
        assert_eq!(of(&gaps(AT, &others, Some([120.0, 90.0, 300.0, 300.0]), SCREEN), Side::Bottom), (340.0, End::Screen), "it is not in that panel");
        let line = found.iter().find(|g| g.side == Side::Left).unwrap();
        assert_eq!((line.from, line.to), ([100.0, 115.0], [80.0, 115.0]), "where both are");
    }

    #[test]
    fn two_alone_are_measured_apart_or_one_in_the_other() {
        let apart = between(AT, 3, [230.0, 200.0, 260.0, 220.0]);
        assert_eq!(apart.iter().map(|g| (g.side, g.px)).collect::<Vec<_>>(), [(Side::Right, 30.0), (Side::Bottom, 60.0)]);
        let within = between(AT, 0, [90.0, 80.0, 230.0, 180.0]);
        assert_eq!(within.iter().map(|g| g.px).collect::<Vec<_>>(), [10.0, 20.0, 30.0, 40.0]);
    }

    #[test]
    fn the_padding_is_what_a_box_leaves_round_its_ink() {
        assert_eq!(padding(AT, [104.0, 106.0, 190.0, 140.0]), [4.0, 6.0, 10.0, 0.0]);
    }

    #[test]
    fn a_menu_is_laid_out_by_the_lines_of_the_design_file() {
        let all = guides(&Front::Ours("kit.choices".into()), hud_edit::Mode::Full);
        assert_eq!(all.len(), DESIGN.len(), "each is in the file");
        let left = all.iter().find(|g| g.name == "Page left").unwrap();
        assert!(left.down && left.at > 0.0 && left.at < 100.0);
        assert_eq!(guides(&Front::Hud("a".into()), hud_edit::Mode::Full).len(), 2);
    }
}
