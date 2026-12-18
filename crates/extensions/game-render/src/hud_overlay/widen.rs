//! A menu's frame on a window wider (or taller) than its canvas
//! (docs/engine/native-render/ui/native-menus-overlay.md, "Widescreen menus").
//!
//! The menu's content is fitted uniformly (`render_bridge::ui_layout::menu_fit`):
//! the 4:3 canvas centred at the window's height, text and art undistorted.
//! A piece that touches a canvas edge (x at 0 or 640, y at 0 or 480) is the
//! screen's frame: the header and footer bars, the panel behind the rows. Its
//! outer edge would stop short of the window's, so [`extensions`] makes the
//! strip between the fitted edge and the window's edge: the same quad with
//! its edge column of the bitmap held constant, a nine-slice with the middle
//! cell the piece itself — unless the piece repeats (a wrapping sampler and
//! coordinates past 0 to 1) or is a bar, whose strips instead continue the
//! bitmap at the piece's own density with a wrapping sampler, so a bar's
//! pattern carries on to the window's edge instead of smearing its last
//! texel. A bar's strip starts at its own end only when that is within a
//! bar's reach of the canvas edge; otherwise it starts at the canvas edge, so
//! it never covers what the screen draws beyond the art (a button, a prompt).
//! A strip that would still lie over text or art drawn before it goes under
//! that piece ([`splice`]). A small piece near an edge but off it (a corner
//! bracket) is not stretched: it keeps its size and its distance from the
//! window's edge ([`anchors`]). Geometry only; it reads no names and no screen.

use frame_scene::{ClipRect, Overlay, OverlayItem, OverlayKind, OverlayVertex};
use render_bridge::ui_layout::{CANVAS, Fit, map_rect};

/// How far a small piece may stand from the canvas edge and still touch it.
const EDGE: f32 = 1.0;
/// The same for a piece longer than [`ANCHOR_SIZE`] on that axis (a panel,
/// a rule): its margin to the edge is a frame's inset, not a gap.
const BIG_EDGE: f32 = 8.0;
/// A piece no larger than this on both axes is a mark (a corner bracket, a
/// button's art), not a frame: it keeps its size and moves with its edge.
const ANCHOR_SIZE: f32 = 96.0;
/// A mark this near a canvas edge (and not touching it) is held at the same
/// distance from the window's edge.
const ANCHOR_NEAR: f32 = 16.0;
/// A clip edge this near a canvas edge is the canvas edge, for a strip: a
/// scissor a few units short of the edge would cut the strip off there.
const CLIP_NEAR: u32 = 24;
/// A strip narrower than this (guest units) is not made.
const MIN_STRIP: f32 = 0.01;

/// One strip to draw next to the item at `after`: the item with its
/// corners, already in fitted units, and its fitted clip.
#[derive(Clone, Debug)]
pub struct Extension {
    /// The index of the item it follows in the list it was made from.
    pub after: usize,
    pub item: OverlayItem,
    pub corners: [OverlayVertex; 4],
}

/// A UV leaving 0 to 1 by more than this is a repeat, not rounding.
const UV_SLACK: f32 = 1e-3;
/// A bar is at least this wide (guest units), no taller than [`BAR_HEIGHT`],
/// and starts or ends within [`BAR_NEAR`] of the canvas's side edge.
const BAR_WIDTH: f32 = 384.0;
const BAR_HEIGHT: f32 = 96.0;
const BAR_NEAR: f32 = 24.0;
/// Whether a quad's sampled coordinates leave 0 to 1 on one axis under a
/// wrapping sampler: the bitmap repeats across the piece, so a strip must
/// repeat it too and not hold its edge column.
pub fn repeats(wrap: bool, values: impl IntoIterator<Item = f32>) -> bool {
    wrap && values.into_iter().any(|v| v < -UV_SLACK || v > 1.0 + UV_SLACK)
}

pub use native_render::ui_fit::is_bar;

/// One axis's cells: output range and the source parameter range
/// (`0` to `1` across the piece) each samples. A strip of a `tile`d axis
/// continues the bitmap at the piece's own density (parameters beyond 0
/// and 1, which a wrapping sampler repeats); otherwise it holds the edge
/// column. A `bar` grows to both window edges and always continues the
/// repeat: a bar is meant to run the screen's width whatever its art
/// does at its far end, and its art is a repeated pattern drawn as one
/// stretched copy, so holding its edge column smears a faded last pixel
/// instead of carrying the pattern on.
fn cells(
    lo: f32,
    hi: f32,
    scale: f32,
    offset: f32,
    size: f32,
    tile: bool,
    bar: bool,
    edge: f32,
) -> (Vec<(f32, f32, f32, f32)>, bool) {
    let tile = tile || bar;
    let (flo, fhi) = (lo * scale + offset, hi * scale + offset);
    let mut out = vec![(flo, fhi, 0.0, 1.0)];
    if scale >= 1.0 {
        return (out, false);
    }
    let span = (fhi - flo).max(MIN_STRIP);
    // A bar's strip starts at its own end when that is within a bar's
    // reach of the canvas edge; a bar whose art stops well short leaves
    // that stretch to what the screen draws there (a button, a prompt) and
    // resumes at the canvas edge: a strip never covers a neighbour.
    let (canvas_lo, canvas_hi) = (offset, size * scale + offset);
    let near_lo = if bar && lo > BAR_NEAR { canvas_lo } else { flo };
    let near_hi = if bar && hi < size - BAR_NEAR { canvas_hi } else { fhi };
    let at = |p: f32| (p - flo) / span;
    if (bar || lo <= edge) && near_lo > MIN_STRIP {
        out.push((0.0, near_lo, if tile { at(0.0) } else { 0.0 }, if tile { at(near_lo) } else { 0.0 }));
    }
    if (bar || hi >= size - edge) && size - near_hi > MIN_STRIP {
        out.push((near_hi, size, if tile { at(near_hi) } else { 1.0 }, if tile { at(size) } else { 1.0 }));
    }
    let widened = out.len() > 1;
    (out, widened)
}

/// A rectangle's `x` and `y` ranges, when it is axis-aligned with one
/// corner at each of its four: the corner index at `[x high][y high]`.
fn aligned(src: &[OverlayVertex; 4]) -> Option<((f32, f32), (f32, f32), [[Option<usize>; 2]; 2])> {
    let range = |a: usize| {
        src.iter().fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v.position[a]), hi.max(v.position[a])))
    };
    let (x, y) = (range(0), range(1));
    if x.1 - x.0 < MIN_STRIP || y.1 - y.0 < MIN_STRIP {
        return None;
    }
    let flag = |v: &OverlayVertex, a: usize, r: (f32, f32)| {
        let d = (v.position[a] - r.0).abs().min((v.position[a] - r.1).abs());
        (d < MIN_STRIP).then_some(v.position[a] > (r.0 + r.1) * 0.5)
    };
    let mut at = [[None; 2]; 2];
    for (i, c) in src.iter().enumerate() {
        match (flag(c, 0, x), flag(c, 1, y)) {
            (Some(fx), Some(fy)) if at[fx as usize][fy as usize].is_none() => at[fx as usize][fy as usize] = Some(i),
            _ => return None,
        }
    }
    Some((x, y, at))
}

/// Whether a piece is a mark: no larger than [`ANCHOR_SIZE`] either way,
/// not a bar and not a repeat.
fn is_mark(x: (f32, f32), y: (f32, f32), tiled: bool) -> bool {
    !tiled && x.1 - x.0 <= ANCHOR_SIZE && y.1 - y.0 <= ANCHOR_SIZE
}

/// The shifts (fitted units) that hold each mark near a canvas edge at
/// its own distance from the window's edge: a corner bracket, a button's
/// art, a small piece a few units inside the canvas's edge. A mark touching
/// the edge is a frame piece and grows a strip instead ([`extensions`]).
/// Make them from the overlay as the guest built it, apply them to the
/// fitted one with [`shift`].
pub fn anchors(overlay: &Overlay, fit: Fit) -> Vec<(usize, [f32; 2])> {
    let mut made = Vec::new();
    for (index, item) in overlay.items.iter().enumerate() {
        if !matches!(item.kind, OverlayKind::Quad | OverlayKind::Fill) {
            continue;
        }
        let Ok(src): Result<[OverlayVertex; 4], _> = overlay.vertices_of(item).try_into() else { continue };
        let Some((x, y, _)) = aligned(&src) else { continue };
        let touches = |r: (f32, f32), a: usize| r.0 <= EDGE || r.1 >= CANVAS[a] - EDGE;
        if !is_mark(x, y, repeats_any(item, &src)) || touches(x, 0) || touches(y, 1) {
            continue;
        }
        let mut by = [0.0f32; 2];
        for (a, r) in [(0, x), (1, y)] {
            let (scale, offset, size) = (fit[a], fit[a + 2], CANVAS[a]);
            if scale >= 1.0 {
                continue;
            }
            if r.0 > EDGE && r.0 <= ANCHOR_NEAR {
                by[a] = -offset;
            } else if r.1 < size - EDGE && r.1 >= size - ANCHOR_NEAR {
                by[a] = size - size * scale - offset;
            }
        }
        if by != [0.0; 2] {
            made.push((index, by));
        }
    }
    made
}

/// Moves each item of the fitted `overlay` by its shift ([`anchors`]).
pub fn shift(overlay: &mut Overlay, moves: &[(usize, [f32; 2])]) {
    for (index, by) in moves {
        let Some(item) = overlay.items.get(*index) else { continue };
        let range = item.vertices.start as usize..item.vertices.end as usize;
        for v in overlay.vertices.get_mut(range).into_iter().flatten() {
            v.position[0] += by[0];
            v.position[1] += by[1];
        }
    }
}

/// Whether a piece's bitmap repeats on either axis (see [`repeats`]).
fn repeats_any(item: &OverlayItem, src: &[OverlayVertex; 4]) -> bool {
    let wrap = item.material.sampler.wrap;
    let planes = || {
        let stages = item.stage_uv.iter().flat_map(|s| s.iter()).flat_map(|p| p.iter().copied());
        src.iter().map(|v| v.uv).chain(stages)
    };
    repeats(wrap, planes().map(|uv| uv[0])) || repeats(wrap, planes().map(|uv| uv[1]))
}

/// The strips the unfitted `overlay`'s quads and fills need under `fit`
/// (`x' = x * fit[0] + fit[2]`, likewise y), in fitted units. Make them
/// from the overlay as the guest built it, before it is fitted; splice them
/// into the fitted one with [`splice`].
pub fn extensions(overlay: &Overlay, fit: Fit) -> Vec<Extension> {
    let mut made = Vec::new();
    for (index, item) in overlay.items.iter().enumerate() {
        if !matches!(item.kind, OverlayKind::Quad | OverlayKind::Fill) {
            continue;
        }
        let Ok(src): Result<[OverlayVertex; 4], _> = overlay.vertices_of(item).try_into() else { continue };
        let Some((x, y, at)) = aligned(&src) else { continue };
        // Whether the bitmap repeats along each axis: coordinates (the
        // item's or any of its stages') outside 0 to 1 under wrap.
        let wrap = item.material.sampler.wrap;
        let planes = || {
            let stages = item.stage_uv.iter().flat_map(|s| s.iter()).flat_map(|p| p.iter().copied());
            src.iter().map(|v| v.uv).chain(stages)
        };
        let tile_x = repeats(wrap, planes().map(|uv| uv[0]));
        let tile_y = repeats(wrap, planes().map(|uv| uv[1]));
        let bar = is_bar(x, y);
        // Background art and the fade keep the full view on their axes:
        // nothing to extend.
        let keep = native_render::ui_fit::kept(item, &src, fit);
        let item_fit = native_render::ui_fit::item_fit(fit, keep);
        let whole = |r: (f32, f32)| (vec![(r.0, r.1, 0.0, 1.0)], false);
        // A mark not touching an edge moves ([`anchors`]); it does not grow.
        let touches = |r: (f32, f32), a: usize| r.0 <= EDGE || r.1 >= CANVAS[a] - EDGE;
        if is_mark(x, y, tile_x || tile_y) && !touches(x, 0) && !touches(y, 1) {
            continue;
        }
        let reach = |r: (f32, f32)| if r.1 - r.0 > ANCHOR_SIZE { BIG_EDGE } else { EDGE };
        // A wide, shallow piece near the top or bottom edge is a bar of
        // that edge (a tall window's header and footer).
        let y_edge = if x.1 - x.0 >= BAR_WIDTH && y.1 - y.0 <= BAR_HEIGHT { BAR_NEAR } else { reach(y) };
        let (xs, wide_x) =
            if keep[0] { whole(x) } else { cells(x.0, x.1, fit[0], fit[2], CANVAS[0], tile_x, bar, reach(x)) };
        let (ys, wide_y) =
            if keep[1] { whole(y) } else { cells(y.0, y.1, fit[1], fit[3], CANVAS[1], tile_y, false, y_edge) };
        if !wide_x && !wide_y {
            continue;
        }
        let clip = {
            // A scissor a few units short of a canvas edge still ends at it.
            let c = &item.clip;
            let snap = |a: usize, lo: u32, len: u32| {
                let size = CANVAS[a] as u32;
                let start = if lo <= CLIP_NEAR { 0 } else { lo };
                let end = if lo + len + CLIP_NEAR >= size { size } else { lo + len };
                (start, end.saturating_sub(start))
            };
            let (cx, cw) = snap(0, c.x, c.width);
            let (cy, ch) = snap(1, c.y, c.height);
            let m = map_rect(item_fit, (cx, cy, cw, ch));
            ClipRect { x: m.0, y: m.1, width: m.2, height: m.3 }
        };
        if clip.is_empty() {
            continue;
        }
        let corner = |fx: usize, fy: usize| src[at[fx][fy].unwrap_or(0)];
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        for (ix, cx) in xs.iter().enumerate() {
            for (iy, cy) in ys.iter().enumerate() {
                if ix == 0 && iy == 0 {
                    continue;
                }
                let mut corners = src;
                let mut stage = item.stage_uv.clone();
                for (i, out) in corners.iter_mut().enumerate() {
                    let (fx, fy) = (0..2)
                        .flat_map(|fx| (0..2).map(move |fy| (fx, fy)))
                        .find(|&(fx, fy)| at[fx][fy] == Some(i))
                        .unwrap_or((0, 0));
                    let (tx, px) = if fx == 1 { (cx.3, cx.1) } else { (cx.2, cx.0) };
                    let (ty, py) = if fy == 1 { (cy.3, cy.1) } else { (cy.2, cy.0) };
                    let sample = |f: &dyn Fn(&OverlayVertex) -> f32| {
                        lerp(
                            lerp(f(&corner(0, 0)), f(&corner(1, 0)), tx),
                            lerp(f(&corner(0, 1)), f(&corner(1, 1)), tx),
                            ty,
                        )
                    };
                    out.position = [px, py];
                    out.uv = [sample(&|v| v.uv[0]), sample(&|v| v.uv[1])];
                    for k in 0..4 {
                        out.color[k] = sample(&|v| v.color[k]);
                    }
                    if let (Some(all), Some(from)) = (stage.as_mut(), &item.stage_uv) {
                        for (s, planes) in all.iter_mut().enumerate() {
                            for k in 0..2 {
                                let of = |f: usize, g: usize| from[s][at[f][g].unwrap_or(0)][k];
                                planes[i][k] = lerp(lerp(of(0, 0), of(1, 0), tx), lerp(of(0, 1), of(1, 1), tx), ty);
                            }
                        }
                    }
                }
                let mut item = item.clone();
                item.clip = clip;
                item.stage_uv = stage;
                // A strip whose parameters continue past the bitmap's own
                // 0 to 1 needs a sampler that repeats it: the piece's own
                // may clamp, and a clamped repeat reads as its last
                // texel held (a bar's pattern would smear, not carry on).
                let leaves = |a: f32, b: f32| a < -UV_SLACK || b > 1.0 + UV_SLACK;
                if leaves(cx.2, cx.3) || leaves(cy.2, cy.3) {
                    item.material.sampler.wrap = true;
                }
                made.push(Extension { after: index, item, corners });
            }
        }
    }
    made
}

/// A fitted item's rectangle `[x0, y0, x1, y1]`: its corners', or its
/// glyphs'; `None` for an item that draws no area of its own.
fn rect_of(overlay: &Overlay, item: &OverlayItem) -> Option<[f32; 4]> {
    let mut r = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    let mut grow = |x0: f32, y0: f32, x1: f32, y1: f32| {
        r = [r[0].min(x0), r[1].min(y0), r[2].max(x1), r[3].max(y1)];
    };
    match item.kind {
        OverlayKind::Quad | OverlayKind::Fill | OverlayKind::MovieFrame => {
            for v in overlay.vertices_of(item) {
                grow(v.position[0], v.position[1], v.position[0], v.position[1]);
            }
        }
        OverlayKind::TextRun => {
            for g in overlay.glyphs_of(item) {
                grow(g.rect[0].min(g.rect[2]), g.rect[1].min(g.rect[3]), g.rect[0].max(g.rect[2]), g.rect[1].max(g.rect[3]));
            }
        }
        _ => return None,
    }
    (r[0] <= r[2] && r[1] <= r[3]).then_some(r)
}

/// Whether two rectangles share area.
pub fn overlap(a: [f32; 4], b: [f32; 4]) -> bool {
    a[0] < b[2] - MIN_STRIP && b[0] < a[2] - MIN_STRIP && a[1] < b[3] - MIN_STRIP && b[1] < a[3] - MIN_STRIP
}

/// Puts each strip in the list. A strip follows its item, unless a piece
/// that is not itself a frame piece (text, a button's art) was drawn
/// earlier on the strip's ground: the strip goes under the earliest such
/// piece, so it never covers what the screen drew on that ground. The
/// strips' corners go on the end of the vertex list; `overlay` is the
/// fitted copy of the one they were made from.
pub fn splice(overlay: &mut Overlay, made: Vec<Extension>) {
    if made.is_empty() {
        return;
    }
    let count = overlay.items.len();
    let mut frame = vec![false; count];
    for e in &made {
        if let Some(f) = frame.get_mut(e.after) {
            *f = true;
        }
    }
    let rects: Vec<Option<[f32; 4]>> = overlay.items.iter().map(|i| rect_of(overlay, i)).collect();
    // Strips to put in before each original item (and at the end).
    let mut before: Vec<Vec<Extension>> = Vec::new();
    before.resize_with(count + 1, Vec::new);
    for e in made {
        if e.after >= count {
            continue;
        }
        let ground = e.corners.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |r, c| {
            [r[0].min(c.position[0]), r[1].min(c.position[1]), r[2].max(c.position[0]), r[3].max(c.position[1])]
        });
        let mut at = e.after + 1;
        for j in (0..e.after).rev() {
            if !matches!(
                overlay.items[j].kind,
                OverlayKind::Quad | OverlayKind::Fill | OverlayKind::TextRun | OverlayKind::MovieFrame
            ) {
                break;
            }
            if !frame[j] && rects[j].is_some_and(|r| overlap(r, ground)) {
                at = j;
            }
        }
        before[at].push(e);
    }
    let items = std::mem::take(&mut overlay.items);
    let put = |overlay: &mut Overlay, strips: Vec<Extension>| {
        for mut e in strips {
            let v = overlay.vertices.len() as u32;
            overlay.vertices.extend_from_slice(&e.corners);
            e.item.vertices = v..v + 4;
            overlay.items.push(e.item);
        }
    };
    for (i, item) in items.into_iter().enumerate() {
        put(overlay, std::mem::take(&mut before[i]));
        overlay.items.push(item);
    }
    put(overlay, std::mem::take(&mut before[count]));
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_scene::{OverlayBlend, OverlayMaterial};

    /// The canvas fitted on a 3024x1898 window (about 16:10), in guest
    /// window units: the 4:3 box is `sx` of the width, centred.
    fn fit() -> Fit {
        let sx = (1898.0 / 480.0) * 640.0 / 3024.0;
        [sx, 1.0, 320.0 * (1.0 - sx), 0.0]
    }

    fn quad(rect: [f32; 4], u: [f32; 2]) -> Overlay {
        let mut o = Overlay::new([640, 480]);
        let all = ClipRect::full([640, 480]);
        let [x0, y0, x1, y1] = rect;
        let c = |x, y, u| OverlayVertex { position: [x, y], uv: [u, y / 480.0], color: [1.0; 4] };
        o.push_quad(
            OverlayMaterial::fill(OverlayBlend::Off),
            all,
            [c(x0, y0, u[0]), c(x1, y0, u[1]), c(x1, y1, u[1]), c(x0, y1, u[0])],
        )
        .unwrap();
        o
    }

    /// A header bar across the whole canvas gets a strip each side, from
    /// the window's edge to the fitted bar's edge, continuing the bitmap's
    /// repeat at the bar's density (a bar has no held edge column); the
    /// bar itself is not made again.
    #[test]
    fn a_bar_across_the_canvas_grows_a_strip_each_side() {
        let f = fit();
        let o = quad([0.0, 0.0, 640.0, 60.0], [0.0, 1.0]);
        let made = extensions(&o, f);
        assert_eq!(made.len(), 2);
        let span = 640.0 * f[0];
        let left = &made[0].corners;
        assert_eq!(left[0].position, [0.0, 0.0]);
        assert!((left[1].position[0] - f[2]).abs() < 1e-3, "to the fitted bar's left edge");
        assert!((left[0].uv[0] + f[2] / span).abs() < 1e-3, "the repeat back from the first column");
        assert_eq!(left[1].uv[0], 0.0);
        assert_eq!(left[2].position[1], 60.0);
        let right = &made[1].corners;
        assert!((right[0].position[0] - (640.0 * f[0] + f[2])).abs() < 1e-3);
        assert_eq!(right[1].position[0], 640.0);
        assert_eq!(right[0].uv[0], 1.0);
        assert!((right[1].uv[0] - (1.0 + (640.0 - span - f[2]) / span)).abs() < 1e-3);
        // The strips keep the bar's rows.
        assert_eq!(right[2].uv[1], 60.0 / 480.0);
    }

    /// A piece in the middle of the canvas, or one that touches one edge,
    /// grows a strip only on the edge it touches; a 4:3 window (the fit's
    /// scale at 1) grows none.
    #[test]
    fn only_a_piece_touching_a_canvas_edge_grows() {
        let f = fit();
        assert!(extensions(&quad([100.0, 100.0, 500.0, 300.0], [0.0, 1.0]), f).is_empty());
        let left_only = extensions(&quad([0.0, 100.0, 200.0, 300.0], [0.0, 1.0]), f);
        assert_eq!(left_only.len(), 1);
        assert_eq!(left_only[0].corners[0].position[0], 0.0);
        assert!(extensions(&quad([0.0, 0.0, 640.0, 60.0], [0.0, 1.0]), [1.0, 1.0, 0.0, 0.0]).is_empty());
    }

    /// A strip is spliced after its item, with its own corners and the
    /// item's fitted clip; the list otherwise keeps its order.
    #[test]
    fn strips_follow_their_item() {
        let f = fit();
        let mut o = quad([0.0, 0.0, 640.0, 60.0], [0.0, 1.0]);
        o.push_fill(ClipRect::full([640, 480]), [10.0, 10.0, 20.0, 20.0], [1.0; 4], OverlayBlend::Off).unwrap();
        let made = extensions(&o, f);
        splice(&mut o, made);
        assert_eq!(o.items.len(), 4);
        assert_eq!(o.items[3].kind, OverlayKind::Fill, "the later item stays last");
        assert_eq!(o.vertices.len(), 4 + 4 + 8);
        let strip = &o.items[1];
        assert_eq!(strip.clip, ClipRect::full([640, 480]));
        assert_eq!(o.vertices_of(strip)[1].position[0], f[2]);
    }

    /// A full-canvas dim grows in both axes' cells only where the fit
    /// shrinks that axis: the corner cells exist when both shrink.
    #[test]
    fn a_shrunk_axis_each_way_makes_corner_cells() {
        let f = [0.75, 0.75, 80.0, 60.0];
        // A fill: a quad this tall would be a long bitmap (its v runs with y),
        // which is background art and keeps the full view.
        let mut panel = Overlay::new([640, 480]);
        panel.push_fill(ClipRect::full([640, 480]), [0.0, 0.0, 600.0, 440.0], [1.0; 4], OverlayBlend::Off).unwrap();
        let made = extensions(&panel, f);
        assert_eq!(made.len(), 3, "the corner cell and the two strips beside the fitted piece");
        // A piece across the whole canvas is background art: it keeps the
        // full view and grows nothing (`native_render::ui_fit`).
        assert!(extensions(&quad([0.0, 0.0, 640.0, 480.0], [0.0, 1.0]), f).is_empty());
    }

    /// A repeating piece (wrap sampler, u from 0 to 8 across the bar)
    /// continues the repeat at the same density: a strip of fitted width
    /// `w` over a bar of fitted width `b` spans `8 * w / b` of u, meeting
    /// the bar's u at its start (left) or end (right).
    #[test]
    fn a_repeating_piece_tiles_its_strips() {
        let f = fit();
        let mut o = quad([0.0, 0.0, 640.0, 60.0], [0.0, 8.0]);
        o.items[0].material.sampler.wrap = true;
        let made = extensions(&o, f);
        assert_eq!(made.len(), 2);
        let bar = 640.0 * f[0];
        let left = &made[0].corners;
        assert!(left[1].uv[0].abs() < 1e-4, "the repeat meets the bar's first column");
        assert!((left[0].uv[0] + 8.0 * f[2] / bar).abs() < 1e-3, "{}", left[0].uv[0]);
        let right = &made[1].corners;
        assert!((right[0].uv[0] - 8.0).abs() < 1e-4);
        assert!((right[1].uv[0] - (8.0 + 8.0 * f[2] / bar)).abs() < 1e-3);
    }

    /// Without a wrapping sampler, or with coordinates inside 0 to 1, a
    /// piece that is not a bar holds its edge column: only a repeat
    /// tiles. (A bar always tiles, below.)
    #[test]
    fn only_a_repeat_tiles() {
        assert!(repeats(true, [0.0, 2.0]));
        assert!(repeats(true, [-0.5, 0.5]));
        assert!(!repeats(true, [0.0, 1.0]), "wrap alone is not a repeat");
        assert!(!repeats(false, [0.0, 8.0]), "a clamped sampler cannot repeat");
        let f = fit();
        // A tall panel touching the left edge, its sampler wrapping but its
        // coordinates one copy: its strip holds the edge column.
        let mut o = quad([0.0, 100.0, 200.0, 400.0], [0.0, 1.0]);
        o.items[0].material.sampler.wrap = true;
        let made = extensions(&o, f);
        assert_eq!(made.len(), 1, "only the left edge");
        assert!(made[0].corners.iter().all(|c| c.uv[0] == 0.0 || c.uv[0] == 1.0));
    }

    /// A bar's strips continue the bitmap's repeat at the bar's own
    /// density even when the bar draws one clamped copy (the title and
    /// button bars' pattern, stretched once across the bar), and the
    /// strip's sampler wraps so the carried-on pattern renders as a
    /// repeat and not the last texel held.
    #[test]
    fn a_bar_tiles_its_strips_without_a_repeat_of_its_own() {
        let f = fit();
        let o = quad([0.0, 0.0, 469.0, 60.0], [0.0, 1.0]);
        let made = extensions(&o, f);
        assert_eq!(made.len(), 2);
        let right = &made[1].corners;
        let span = 469.0 * f[0];
        let canvas_edge = 640.0 * f[0] + f[2];
        assert!((right[0].uv[0] - 640.0 / 469.0).abs() < 1e-4, "the repeat as if the bar ran to the canvas edge");
        assert!((right[1].uv[0] - (1.0 + (640.0 - (469.0 * f[0] + f[2])) / span)).abs() < 1e-3,
            "then continues at the bar's density: {}", right[1].uv[0]);
        assert!((right[0].position[0] - canvas_edge).abs() < 1e-3, "from the canvas edge, not over what is beyond the art");
        assert!(right.iter().all(|c| c.uv[0] >= 1.0), "nothing before the bar's own end");
        assert!(made.iter().all(|e| e.item.material.sampler.wrap), "the strips repeat, so they wrap");
        let left = &made[0].corners;
        assert!((left[0].uv[0] + f[2] / span).abs() < 1e-3 && left[1].uv[0] == 0.0,
            "the left strip mirrors: back from the bar's first column");
    }

    /// A wide, shallow piece that starts or ends at a side runs to both
    /// window edges, though its art stops short of the far canvas edge; a
    /// tall panel or a narrow one does not.
    #[test]
    fn a_bar_runs_to_the_window_edge() {
        let f = fit();
        assert!(is_bar((0.0, 469.0), (0.0, 60.0)));
        assert!(is_bar((100.0, 640.0), (420.0, 480.0)));
        assert!(!is_bar((0.0, 300.0), (0.0, 480.0)), "a side panel");
        assert!(!is_bar((0.0, 200.0), (0.0, 60.0)), "a short piece");
        assert!(!is_bar((100.0, 560.0), (0.0, 60.0)), "clear of both sides");
        let made = extensions(&quad([0.0, 0.0, 469.0, 60.0], [0.0, 1.0]), f);
        assert_eq!(made.len(), 2);
        let right = &made[1].corners;
        assert!((right[0].position[0] - (640.0 * f[0] + f[2])).abs() < 1e-3, "from the canvas edge: the art's far end is left to the screen");
        assert_eq!(right[1].position[0], 640.0, "to the window's edge");
    }

    // ---- Menu lists laid out at the window shapes people use. ----

    use super::super::fitted;
    use frame_scene::OverlayGlyph;

    /// A window's raster, by name.
    const WINDOWS: [(&str, (u32, u32)); 12] = [
        ("4:3", (1600, 1200)),
        ("16:10", (1920, 1200)),
        ("16:9", (1920, 1080)),
        ("1.83:1", (3178, 1740)),
        ("21:9", (3440, 1440)),
        ("32:9", (5120, 1440)),
        ("portrait 9:16", (1080, 1920)),
        ("tall 2:3", (800, 1200)),
        ("small 16:9", (640, 360)),
        ("small tall", (360, 640)),
        ("6K 16:9", (6016, 3384)),
        ("6K 1.83:1", (6016, 3290)),
    ];

    /// What a piece is, for the checks.
    #[derive(Clone, Copy, PartialEq)]
    enum Role {
        /// A frame piece: must reach the window edges it names.
        Frame { left: bool, right: bool, top: bool, bottom: bool },
        /// Text or a button's art: nothing may be drawn over it by a strip.
        Content,
        /// A small mark that keeps its size and its distance from an edge.
        Mark { right: f32, bottom: f32 },
    }

    struct Menu {
        overlay: Overlay,
        roles: Vec<Role>,
    }

    impl Menu {
        fn new() -> Self {
            Menu { overlay: Overlay::new([640, 480]), roles: Vec::new() }
        }

        fn quad(&mut self, rect: [f32; 4], clip: ClipRect, role: Role, wrap: bool) {
            let [x0, y0, x1, y1] = rect;
            let color = [self.roles.len() as f32 / 100.0, 0.5, 0.5, 1.0];
            let c = |x: f32, y: f32, u: f32| OverlayVertex { position: [x, y], uv: [u, y / 480.0], color };
            let mut material = OverlayMaterial::fill(OverlayBlend::Off);
            material.sampler.wrap = wrap;
            self.overlay.push_quad(material, clip, [c(x0, y0, 0.0), c(x1, y0, 1.0), c(x1, y1, 1.0), c(x0, y1, 0.0)]).unwrap();
            self.roles.push(role);
        }

        fn frame(&mut self, rect: [f32; 4], left: bool, right: bool, top: bool, bottom: bool) {
            self.quad(rect, ClipRect::full([640, 480]), Role::Frame { left, right, top, bottom }, false);
        }

        fn text(&mut self, rect: [f32; 4]) {
            let n = ((rect[2] - rect[0]) / 8.0) as u32;
            let glyphs: Vec<_> = (0..n)
                .map(|i| OverlayGlyph { index: i, rect: [rect[0] + i as f32 * 8.0, rect[1], rect[0] + i as f32 * 8.0 + 8.0, rect[3]] })
                .collect();
            self.overlay.push_text_run(OverlayMaterial::text(0), ClipRect::full([640, 480]), [1.0; 4], &glyphs).unwrap();
            self.roles.push(Role::Content);
        }

        fn content(&mut self, rect: [f32; 4]) {
            self.quad(rect, ClipRect::full([640, 480]), Role::Content, false);
        }
    }

    /// The shape every screen shares: a dim, the header bar and its title
    /// line (whose scissor stops a few units short of the edge), a panel
    /// clear of the edges, rows, the prompts and the DONE button drawn
    /// before a footer bar whose art stops short of the right, and a
    /// bracket near the bottom right corner.
    fn screen(rows: usize, side_panel: bool) -> Menu {
        let mut m = Menu::new();
        m.frame([0.0, 0.0, 640.0, 480.0], true, true, true, true);
        m.frame([0.0, 0.0, 640.0, 64.0], true, true, true, false);
        let scissor = ClipRect { x: 0, y: 0, width: 636, height: 480 };
        m.quad([40.0, 66.0, 640.0, 68.0], scissor, Role::Frame { left: false, right: true, top: false, bottom: false }, false);
        m.content([60.0, 90.0, 580.0, 400.0]);
        for r in 0..rows {
            let y = 100.0 + r as f32 * 24.0;
            m.text([80.0, y, 240.0, y + 16.0]);
        }
        if side_panel {
            m.frame([400.0, 80.0, 640.0, 400.0], false, true, false, false);
        }
        m.text([420.0, 440.0, 500.0, 456.0]);
        m.content([520.0, 436.0, 630.0, 470.0]);
        m.text([540.0, 444.0, 600.0, 460.0]);
        m.frame([0.0, 420.0, 469.0, 480.0], true, false, false, true);
        m.quad([624.0, 466.0, 636.0, 476.0], ClipRect::full([640, 480]), Role::Mark { right: 4.0, bottom: 4.0 }, false);
        m
    }

    fn lists() -> Vec<(&'static str, Menu)> {
        vec![
            ("settings", screen(5, false)),
            ("settings video", screen(9, false)),
            ("main menu", screen(4, false)),
            ("lobby", screen(7, true)),
        ]
    }

    fn fit_for(output: (u32, u32)) -> Fit {
        render_bridge::ui_layout::menu_fit(output, [320.0, 240.0]).unwrap_or([1.0, 1.0, 0.0, 0.0])
    }

    fn id_of(overlay: &Overlay, item: &OverlayItem) -> Option<usize> {
        overlay.vertices_of(item).first().map(|v| (v.color[0] * 100.0).round() as usize)
    }

    /// Whether `item` of the widened list is a strip: no item of the plain
    /// fitted list has its corners.
    fn is_strip(widened: &Overlay, plain: &Overlay, item: &OverlayItem) -> bool {
        let v = widened.vertices_of(item);
        !plain.items.iter().any(|p| plain.vertices_of(p) == v)
    }

    /// Every piece touching a canvas edge reaches the window's edge it
    /// names, on every window shape.
    #[test]
    fn menu_frames_reach_the_window_edge_at_every_aspect() {
        for (name, menu) in lists() {
            for (shape, output) in WINDOWS {
                let widened = fitted(&menu.overlay, fit_for(output), true);
                for (id, role) in menu.roles.iter().enumerate() {
                    let Role::Frame { left, right, top, bottom } = *role else { continue };
                    let mut r = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
                    for item in widened.items.iter().filter(|i| id_of(&widened, i) == Some(id)) {
                        for v in widened.vertices_of(item) {
                            r = [r[0].min(v.position[0]), r[1].min(v.position[1]), r[2].max(v.position[0]), r[3].max(v.position[1])];
                        }
                    }
                    let at = format!("{name} at {shape}, piece {id}: {r:?}");
                    assert!(!left || r[0] <= 1e-3, "left edge: {at}");
                    assert!(!right || r[2] >= 640.0 - 1e-3, "right edge: {at}");
                    assert!(!top || r[1] <= 1e-3, "top edge: {at}");
                    assert!(!bottom || r[3] >= 480.0 - 1e-3, "bottom edge: {at}");
                }
            }
        }
    }

    /// No strip is drawn over text or a button's art that was drawn
    /// before it, and nothing is drawn outside the window.
    #[test]
    fn menu_strips_never_cover_content_and_stay_in_the_window() {
        for (name, menu) in lists() {
            for (shape, output) in WINDOWS {
                let fit = fit_for(output);
                let widened = fitted(&menu.overlay, fit, true);
                let plain = fitted(&menu.overlay, fit, false);
                let mut strips = 0;
                for (k, strip) in widened.items.iter().enumerate() {
                    let mark = matches!(menu.roles.get(id_of(&widened, strip).unwrap_or(usize::MAX)), Some(Role::Mark { .. }));
                    if !matches!(strip.kind, OverlayKind::Quad | OverlayKind::Fill) || mark || !is_strip(&widened, &plain, strip) {
                        continue;
                    }
                    strips += 1;
                    let ground = rect_of(&widened, strip).unwrap();
                    for earlier in &widened.items[..k] {
                        let is_content = match earlier.kind {
                            OverlayKind::TextRun => true,
                            _ => matches!(menu.roles.get(id_of(&widened, earlier).unwrap_or(usize::MAX)), Some(Role::Content)),
                        };
                        let Some(r) = rect_of(&widened, earlier) else { continue };
                        assert!(!is_content || !overlap(r, ground), "{name} at {shape}: a strip {ground:?} covers content {r:?}");
                    }
                }
                let shrunk = fit[0] < 1.0 || fit[1] < 1.0;
                assert!(strips > 0 || !shrunk, "{name} at {shape}: a fitted window made no strips");
                for item in &widened.items {
                    if let Some(r) = rect_of(&widened, item) {
                        assert!(
                            r[0] >= -1e-3 && r[1] >= -1e-3 && r[2] <= 640.0 + 1e-3 && r[3] <= 480.0 + 1e-3,
                            "{name} at {shape}: drawn outside the window: {r:?}"
                        );
                    }
                }
            }
        }
    }

    /// Text and marks are scaled the same in both axes of the raster, and a
    /// mark keeps its distance from the window's edge (in guest units times
    /// that scale).
    #[test]
    fn menu_text_and_marks_scale_uniformly_at_every_aspect() {
        for (name, menu) in lists() {
            for (shape, output) in WINDOWS {
                let fit = fit_for(output);
                let (w, h) = (output.0 as f32, output.1 as f32);
                let px = (fit[0] * w / 640.0, fit[1] * h / 480.0);
                assert!((px.0 - px.1).abs() < 1e-3 * px.0.max(px.1), "{name} at {shape}: the fit is not uniform {px:?}");
                let widened = fitted(&menu.overlay, fit, true);
                let original: Vec<_> = menu.overlay.items.iter().filter(|i| i.kind == OverlayKind::TextRun).collect();
                let placed: Vec<_> = widened.items.iter().filter(|i| i.kind == OverlayKind::TextRun).collect();
                assert_eq!(original.len(), placed.len());
                for (o, f) in original.iter().zip(&placed) {
                    for (a, b) in menu.overlay.glyphs_of(o).iter().zip(widened.glyphs_of(f)) {
                        let (ow, oh) = (a.rect[2] - a.rect[0], a.rect[3] - a.rect[1]);
                        let (fw, fh) = (b.rect[2] - b.rect[0], b.rect[3] - b.rect[1]);
                        let (sx, sy) = (fw * w / 640.0 / ow, fh * h / 480.0 / oh);
                        assert!((sx - sy).abs() < 1e-3 * sx, "{name} at {shape}: a glyph is stretched {sx} by {sy}");
                    }
                }
                for (id, role) in menu.roles.iter().enumerate() {
                    let Role::Mark { right, bottom } = *role else { continue };
                    let items: Vec<_> = widened.items.iter().filter(|i| id_of(&widened, i) == Some(id)).collect();
                    assert_eq!(items.len(), 1, "{name} at {shape}: a mark is moved, not grown");
                    let r = rect_of(&widened, items[0]).unwrap();
                    assert!((r[2] - r[0] - 12.0 * fit[0]).abs() < 1e-3, "{name} at {shape}: the mark's width changed");
                    assert!((r[3] - r[1] - 10.0 * fit[1]).abs() < 1e-3, "{name} at {shape}: the mark's height changed");
                    assert!((640.0 - r[2] - right * fit[0]).abs() < 1e-2, "{name} at {shape}: the mark floats off the right: {r:?}");
                    assert!((480.0 - r[3] - bottom * fit[1]).abs() < 1e-2, "{name} at {shape}: the mark floats off the bottom: {r:?}");
                }
            }
        }
    }

    /// A tall window (the canvas wider than its aspect) fits by width and
    /// widens vertically: the header runs up to the window's top, and x is
    /// left as it is.
    #[test]
    fn a_tall_window_widens_vertically() {
        let fit = fit_for((1080, 1920));
        assert_eq!(fit[0], 1.0);
        assert!(fit[1] < 1.0);
        let menu = screen(5, false);
        let widened = fitted(&menu.overlay, fit, true);
        let header: Vec<_> = widened.items.iter().filter(|i| id_of(&widened, i) == Some(1)).collect();
        assert!(header.len() > 1, "a strip above the header");
        assert!(header.iter().filter_map(|i| rect_of(&widened, i)).any(|r| r[1] <= 1e-3 && r[3] <= fit[3] + 1e-3));
        assert!(widened.items.iter().filter_map(|i| rect_of(&widened, i)).all(|r| r[0] >= -1e-3 && r[2] <= 640.0 + 1e-3));
    }
}
