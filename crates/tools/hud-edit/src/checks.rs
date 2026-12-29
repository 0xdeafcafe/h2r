//! Layout checks over a drawn HUD: what runs off the screen or out of the
//! HUD frame, art that partly covers other art, and text that spills out
//! of the art it sits on.

use crate::model::{WidgetKey, WidgetKind};
use crate::place::{Rect, SCREEN};
use crate::render::{Cover, Picture, Placed};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    /// Worth a look, often by design.
    Note,
    /// Likely a layout bug.
    Warning,
}

/// An edge of a rectangle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Side {
    Top,
    Left,
    Bottom,
    Right,
}

/// How far a piece is past an edge, or into what it meets, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Past {
    pub side: Side,
    pub by: f32,
}

/// A change that mends a finding, tried here first.
#[derive(Clone, Debug, PartialEq)]
pub enum Mend {
    /// Put the widget's rectangle there.
    Move { hud: usize, widget: WidgetKey, rect: Rect },
}

impl Mend {
    /// What a button for it says.
    pub fn text(&self) -> String {
        match self {
            Mend::Move { rect, .. } => {
                let [x, y, ..] = rect.pixels();
                format!("Move it to {x}, {y}")
            }
        }
    }
}

/// One finding, with the widgets it names (`(hud, key)`).
#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub severity: Severity,
    /// Which check found it: `off_screen`, `outside_frame`,
    /// `art_overlap`, `text_overlap` or `text_spills`.
    pub code: &'static str,
    pub text: String,
    pub widgets: Vec<(usize, WidgetKey)>,
    /// The part that is wrong, in pixels from the top left.
    pub at: Option<Rect>,
    pub past: Option<Past>,
    /// What would mend it, the shortest move first.
    pub mends: Vec<Mend>,
}

/// How far `r` is past `outer`, at the side it is furthest past.
fn past(r: &Rect, outer: &Rect) -> Option<Past> {
    [
        (Side::Top, outer.y0 - r.y0),
        (Side::Left, outer.x0 - r.x0),
        (Side::Bottom, r.y1 - outer.y1),
        (Side::Right, r.x1 - outer.x1),
    ]
    .into_iter()
    .map(|(side, by)| Past { side, by })
    .filter(|p| p.by > 0.0)
    .max_by(|a, b| a.by.total_cmp(&b.by))
}

/// The four moves of `r` that take it off `other`, the shortest first.
fn off(r: &Rect, other: &Rect) -> [(Side, [f32; 2]); 4] {
    let mut by = [
        (Side::Bottom, [0.0, other.y0 - r.y1]),
        (Side::Top, [0.0, other.y1 - r.y0]),
        (Side::Right, [other.x0 - r.x1, 0.0]),
        (Side::Left, [other.x1 - r.x0, 0.0]),
    ];
    by.sort_by(|(_, a), (_, b)| (a[0].abs() + a[1].abs()).total_cmp(&(b[0].abs() + b[1].abs())));
    by
}

/// How far `r` reaches into `other`.
fn into(r: &Rect, other: &Rect) -> Option<Past> {
    r.intersect(other)?;
    let (side, [x, y]) = off(r, other)[0];
    Some(Past { side, by: x.abs() + y.abs() })
}

/// `w` moved by `by`, when that keeps it on `screen` and off every other
/// widget it is not already within or around.
fn moved(drawn: &[&Placed], w: &Placed, by: [f32; 2], screen: &Rect) -> Option<Mend> {
    let r = w.rect?;
    let to = Rect { x0: r.x0 + by[0], y0: r.y0 + by[1], x1: r.x1 + by[0], y1: r.y1 + by[1] };
    let clear = screen.contains(&to)
        && drawn.iter().filter(|o| (o.hud, o.key) != (w.hud, w.key)).all(|o| {
            o.rect.is_none_or(|o| to.intersect(&o).is_none() || o.contains(&to) || to.contains(&o))
        });
    clear.then_some(Mend::Move { hud: w.hud, widget: w.key, rect: to })
}

/// Moves that take either of two widgets off the other.
fn apart(drawn: &[&Placed], a: &Placed, b: &Placed, screen: &Rect) -> Vec<Mend> {
    let (Some(ra), Some(rb)) = (a.rect, b.rect) else { return Vec::new() };
    let first = |w: &Placed, moves: [(Side, [f32; 2]); 4]| moves.into_iter().find_map(|(_, by)| moved(drawn, w, by, screen));
    first(a, off(&ra, &rb)).into_iter().chain(first(b, off(&rb, &ra))).collect()
}

/// Opaque pixels two pieces of art must share to count as overlapping.
pub const OVERLAP_MIN: u32 = 4;

/// The checks, worst first:
///
/// - **off screen**: a drawn widget's rectangle leaves the 640 by 480
///   screen (warning);
/// - **outside the frame**: it leaves the HUD frame the anchors are the
///   corners of (note: retail art sits a pixel outside it);
/// - **art overlaps**: two drawn bitmap widgets share at least
///   [`OVERLAP_MIN`] opaque pixels and neither's rectangle holds the
///   other's (warning). Nested rectangles are layers by design (a panel
///   over its meter, a flash over its bar) and are not flagged;
/// - **text spills**: a text's ink crosses a bitmap's art and no
///   crossed bitmap contains the text rectangle (warning);
/// - **text over text**: two drawn texts share opaque pixels (warning).
pub fn check(p: &Picture) -> Vec<Finding> {
    let mut out = Vec::new();
    let screen = Rect {
        x0: 0.0,
        y0: 0.0,
        x1: SCREEN[0],
        y1: SCREEN[1],
    };
    let frame = p.frame.rect();
    let mut frame_cover = None;
    let drawn: Vec<_> = p.placed.iter().filter(|w| w.drawn && w.rect.is_some()).collect();
    for w in &drawn {
        let r = w.rect.unwrap();
        let id = vec![(w.hud, w.key)];
        // Straight back over the edges it is past.
        let back = |outer: &Rect| {
            let x = (outer.x0 - r.x0).max(0.0) - (r.x1 - outer.x1).max(0.0);
            let y = (outer.y0 - r.y0).max(0.0) - (r.y1 - outer.y1).max(0.0);
            moved(&drawn, w, [x, y], &screen).into_iter().collect::<Vec<_>>()
        };
        if !screen.contains(&r) {
            out.push(Finding {
                severity: Severity::Warning,
                code: "off_screen",
                text: format!("{} runs off the screen ({})", w.called(), show(&r)),
                widgets: id,
                at: Some(r),
                past: past(&r, &screen),
                mends: back(&screen),
            });
        } else if !frame.contains(&r) {
            // The screen check above keeps the full rectangle, since pixels
            // beyond the canvas have already been clipped from the cover.
            if let Some(ink) = &w.cover
                && ink.overlap(frame_cover.get_or_insert_with(|| Cover::rect(&frame))) == ink.count()
            {
                continue;
            }
            out.push(Finding {
                severity: Severity::Note,
                code: "outside_frame",
                text: format!("{} leaves the HUD frame ({})", w.called(), show(&r)),
                widgets: id,
                at: Some(r),
                past: past(&r, &frame),
                mends: back(&frame),
            });
        }
    }
    for (i, a) in drawn.iter().enumerate() {
        for b in &drawn[i + 1..] {
            let (ra, rb) = (a.rect.unwrap(), b.rect.unwrap());
            let Some(both) = ra.intersect(&rb) else { continue };
            let ids = vec![(a.hud, a.key), (b.hud, b.key)];
            match (a.key.kind, b.key.kind) {
                (WidgetKind::Bitmap, WidgetKind::Bitmap) => {
                    if ra.contains(&rb) || rb.contains(&ra) {
                        continue;
                    }
                    let n = match (&a.cover, &b.cover) {
                        (Some(x), Some(y)) => x.overlap(y),
                        _ => 0,
                    };
                    if n >= OVERLAP_MIN {
                        out.push(Finding {
                            severity: Severity::Warning,
                            code: "art_overlap",
                            text: format!("{} and {} overlap ({n} pixels)", a.called(), b.called()),
                            widgets: ids,
                            at: Some(both),
                            past: into(&ra, &rb),
                            mends: apart(&drawn, a, b, &screen),
                        });
                    }
                }
                (WidgetKind::Text, WidgetKind::Text) => {
                    let n = match (&a.cover, &b.cover) {
                        (Some(x), Some(y)) => x.overlap(y),
                        _ => 0,
                    };
                    if n > 0 {
                        out.push(Finding {
                            severity: Severity::Warning,
                            code: "text_overlap",
                            text: format!("The texts {} and {} overlap", a.called(), b.called()),
                            widgets: ids,
                            at: Some(both),
                            past: into(&ra, &rb),
                            mends: apart(&drawn, a, b, &screen),
                        });
                    }
                }
                _ => {}
            }
        }
    }
    // Text against the art it sits on: inside one piece of art it crosses,
    // or it spills.
    for t in drawn.iter().filter(|w| w.key.kind == WidgetKind::Text) {
        let rt = t.rect.unwrap();
        let crossed: Vec<_> = drawn
            .iter()
            .filter(|b| b.key.kind == WidgetKind::Bitmap)
            .filter(|b| b.rect.unwrap().intersect(&rt).is_some())
            .collect();
        if crossed.is_empty() || crossed.iter().any(|b| b.rect.unwrap().contains(&rt)) {
            continue;
        }
        // The line box includes the font's ascent and descent. Its blank
        // rows can cross an adjacent icon even with a clear gap in the art.
        let crossed: Vec<_> = crossed
            .into_iter()
            .filter(|b| match (&t.cover, &b.cover) {
                (Some(text), Some(art)) => text.overlap(art) > 0,
                _ => true,
            })
            .collect();
        if crossed.is_empty() {
            continue;
        }
        let mut ids = vec![(t.hud, t.key)];
        ids.extend(crossed.iter().map(|b| (b.hud, b.key)));
        let (first, on) = (crossed[0], crossed[0].rect.unwrap());
        let names: Vec<_> = crossed.iter().map(|b| b.called()).collect();
        out.push(Finding {
            severity: Severity::Warning,
            code: "text_spills",
            text: format!(
                "{} ({}) spills out of {} ({})",
                t.called(),
                show(&rt),
                names.join(", "),
                crossed.iter().map(|b| show(&b.rect.unwrap())).collect::<Vec<_>>().join(", ")
            ),
            widgets: ids,
            at: Some(rt),
            past: past(&rt, &on),
            mends: apart(&drawn, t, first, &screen).into_iter().take(1).collect(),
        });
    }
    out.sort_by_key(|check| std::cmp::Reverse(check.severity));
    out
}

/// What meets on a window that is not 4:3 and does not at 640 by 480, where
/// `by` says how far each widget is moved there. The places are those of the
/// first widget each names.
pub fn meets(p: &Picture, by: &dyn Fn(&Placed) -> [i32; 2]) -> Vec<Finding> {
    let mut out = Vec::new();
    let drawn: Vec<_> = p.placed.iter().filter(|w| w.drawn && w.rect.is_some()).collect();
    for (i, a) in drawn.iter().enumerate() {
        for b in &drawn[i + 1..] {
            let (to_a, to_b) = (by(a), by(b));
            let off = [to_b[0] - to_a[0], to_b[1] - to_a[1]];
            let (Some(over), Some(under)) = (&a.cover, &b.cover) else { continue };
            if off == [0, 0] || over.overlap(under) > 0 {
                continue;
            }
            let ra = a.rect.unwrap();
            let r = b.rect.unwrap();
            let [x, y] = off.map(|v| v as f32);
            let rb = Rect { x0: r.x0 + x, y0: r.y0 + y, x1: r.x1 + x, y1: r.y1 + y };
            // Of two that lie one in the other, one is a layer of the other.
            if ra.intersect(&rb).is_none() || ra.contains(&rb) || rb.contains(&ra) {
                continue;
            }
            let (n, both) = over.meets(under, off);
            if n >= OVERLAP_MIN {
                out.push(Finding {
                    severity: Severity::Warning,
                    code: "wide_overlap",
                    text: format!("{} and {} meet on this window ({n} pixels)", a.called(), b.called()),
                    widgets: vec![(a.hud, a.key), (b.hud, b.key)],
                    at: both,
                    past: into(&ra, &rb),
                    mends: Vec::new(),
                });
            }
        }
    }
    out
}

fn show(r: &Rect) -> String {
    let [x0, y0, x1, y1] = r.pixels();
    format!("x {x0}..{x1}, y {y0}..{y1}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: Rect = Rect { x0: 100.0, y0: 100.0, x1: 200.0, y1: 150.0 };

    #[test]
    fn how_far_past_is_told_at_the_worst_side() {
        assert_eq!(past(&HOME, &HOME), None);
        let r = Rect { x0: 90.0, y0: 110.0, x1: 195.0, y1: 163.0 };
        assert_eq!(past(&r, &HOME), Some(Past { side: Side::Bottom, by: 13.0 }));
    }

    #[test]
    fn what_the_window_moves_together_is_found_there() {
        use crate::place::Frame;
        use crate::render::Canvas;
        let placed = |index: usize, r: Rect| Placed {
            hud: 0,
            key: WidgetKey { kind: WidgetKind::Bitmap, index },
            name: format!("part {index}"),
            held: crate::shapes::Anchor::Centre,
            point: None,
            rect: Some(r),
            shown: true,
            drawn: true,
            text: None,
            cover: Some(Cover::rect(&r)),
            notes: Vec::new(),
        };
        let right = Rect { x0: 210.0, x1: 260.0, ..HOME };
        let p = Picture { canvas: Canvas::backdrop(), placed: vec![placed(0, HOME), placed(1, right)], frame: Frame::for_mode(crate::layout::Mode::Full), fonts_found: true };
        assert!(check(&p).is_empty() && meets(&p, &|_| [30, 0]).is_empty(), "they move alike");
        let found = meets(&p, &|w| [if w.key.index == 0 { 30 } else { 0 }, 0]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].at, Some(Rect { x0: 180.0, x1: 200.0, ..HOME }), "as the first one has it");
        assert_eq!(found[0].past, Some(Past { side: Side::Right, by: 20.0 }));
    }

    #[test]
    fn how_far_into_another_is_the_shortest_way_off_it() {
        let r = Rect { x0: 192.0, y0: 90.0, x1: 260.0, y1: 140.0 };
        assert_eq!(into(&r, &HOME), Some(Past { side: Side::Left, by: 8.0 }));
        assert_eq!(off(&r, &HOME)[0].1, [8.0, 0.0]);
        let clear = Rect { x0: 200.0, x1: 268.0, ..r };
        assert_eq!(into(&clear, &HOME), None);
    }
}
