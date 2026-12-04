//! A menu's frame on a window wider (or taller) than its canvas
//! (docs/rewrites/native-render/ui/native-menus-overlay.md, "Widescreen menus").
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
//! texel. Geometry only; it reads no names and no screen.

use frame_scene::{ClipRect, Overlay, OverlayItem, OverlayKind, OverlayVertex};
use render_bridge::ui_layout::{CANVAS, Fit, map_rect};

/// How far a piece may stand from the canvas edge and still touch it.
const EDGE: f32 = 1.0;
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
fn cells(lo: f32, hi: f32, scale: f32, offset: f32, size: f32, tile: bool, bar: bool) -> (Vec<(f32, f32, f32, f32)>, bool) {
    let tile = tile || bar;
    let (flo, fhi) = (lo * scale + offset, hi * scale + offset);
    let mut out = vec![(flo, fhi, 0.0, 1.0)];
    if scale >= 1.0 {
        return (out, false);
    }
    let span = (fhi - flo).max(MIN_STRIP);
    if (bar || lo <= EDGE) && flo > MIN_STRIP {
        out.push((0.0, flo, if tile { -flo / span } else { 0.0 }, 0.0));
    }
    if (bar || hi >= size - EDGE) && size - fhi > MIN_STRIP {
        out.push((fhi, size, 1.0, if tile { 1.0 + (size - fhi) / span } else { 1.0 }));
    }
    let widened = out.len() > 1;
    (out, widened)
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
        let v = overlay.vertices_of(item);
        let Ok(src): Result<[OverlayVertex; 4], _> = v.try_into() else { continue };
        let range = |a: usize| {
            src.iter().fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v.position[a]), hi.max(v.position[a])))
        };
        let (x, y) = (range(0), range(1));
        if x.1 - x.0 < MIN_STRIP || y.1 - y.0 < MIN_STRIP {
            continue;
        }
        // Which side of each axis a corner is on; an axis-aligned
        // rectangle has one corner of each of the four.
        let flag = |v: &OverlayVertex, a: usize, r: (f32, f32)| {
            let d = (v.position[a] - r.0).abs().min((v.position[a] - r.1).abs());
            (d < MIN_STRIP).then_some(v.position[a] > (r.0 + r.1) * 0.5)
        };
        let mut at = [[None; 2]; 2];
        let mut aligned = true;
        for (i, c) in src.iter().enumerate() {
            match (flag(c, 0, x), flag(c, 1, y)) {
                (Some(fx), Some(fy)) if at[fx as usize][fy as usize].is_none() => {
                    at[fx as usize][fy as usize] = Some(i);
                }
                _ => aligned = false,
            }
        }
        if !aligned {
            continue;
        }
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
        // Background art keeps the full view on its axis: nothing to extend.
        let keep = native_render::ui_fit::background(item.kind, &src, fit);
        let item_fit = native_render::ui_fit::item_fit(fit, keep);
        let whole = |r: (f32, f32)| (vec![(r.0, r.1, 0.0, 1.0)], false);
        let (xs, wide_x) =
            if keep[0] { whole(x) } else { cells(x.0, x.1, fit[0], fit[2], CANVAS[0], tile_x, bar) };
        let (ys, wide_y) =
            if keep[1] { whole(y) } else { cells(y.0, y.1, fit[1], fit[3], CANVAS[1], tile_y, false) };
        if !wide_x && !wide_y {
            continue;
        }
        let clip = {
            let c = &item.clip;
            let m = map_rect(item_fit, (c.x, c.y, c.width, c.height));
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

/// Puts each strip in after its item. The strips' corners go on the end of
/// the vertex list; `overlay` is the fitted copy of the one they were made
/// from.
pub fn splice(overlay: &mut Overlay, made: Vec<Extension>) {
    if made.is_empty() {
        return;
    }
    let mut by_item: Vec<Vec<Extension>> = Vec::new();
    by_item.resize_with(overlay.items.len(), Vec::new);
    for e in made {
        if let Some(slot) = by_item.get_mut(e.after) {
            slot.push(e);
        }
    }
    let items = std::mem::take(&mut overlay.items);
    for (item, strips) in items.into_iter().zip(by_item) {
        overlay.items.push(item);
        for mut e in strips {
            let v = overlay.vertices.len() as u32;
            overlay.vertices.extend_from_slice(&e.corners);
            e.item.vertices = v..v + 4;
            overlay.items.push(e.item);
        }
    }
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
        assert!((right[0].uv[0] - 1.0).abs() < 1e-4, "the repeat meets the bar's last column");
        let span = 469.0 * f[0];
        assert!((right[1].uv[0] - (1.0 + (640.0 - (469.0 * f[0] + f[2])) / span)).abs() < 1e-3,
            "then continues at the bar's density: {}", right[1].uv[0]);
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
        assert!((right[0].position[0] - (469.0 * f[0] + f[2])).abs() < 1e-3, "from the bar's own end");
        assert_eq!(right[1].position[0], 640.0, "to the window's edge");
    }
}
