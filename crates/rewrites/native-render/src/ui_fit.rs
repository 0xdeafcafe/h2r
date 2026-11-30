//! The menus' uniform fit and the art that keeps the full view
//! (docs/rewrites/native-render/post/high-resolution-widescreen.md, "Menus and the UI fit";
//! docs/rewrites/native-render/ui/native-menus-overlay.md, "Widescreen menus").
//!
//! The overlay draws the guest's 640x480 canvas stretched to the window.
//! A menu list is placed in the canvas's uniform fit (`canvas_fit::window_fit`):
//! widgets and text keep their shape, centred. The one exception is
//! background art, which keeps the full view along an axis the fit shrinks,
//! as on a widescreen Xbox:
//!
//! | Case | Rule |
//! |---|---|
//! | Edge to edge | a quad or fill that reaches both edges of the canvas on that axis (the title backdrop, the full-view fades and dialog dim) |
//! | Long bitmap | a quad that reaches one edge and whose whole bitmap, at its drawn scale, is at least as long as the canvas (the main menu's scrolling strips) |
//! | Panel, tab, bar | keeps the fit; a bar and a panel on an edge grow strips instead (`game::hud_overlay::widen`) |
//!
//! Pure geometry over [`frame_scene::Overlay`]; it reads no names and no
//! screen. The classification is per axis, so a piece full-width on a wide
//! window still fits vertically.

use canvas_fit::{CANVAS, map_point, map_rect};
use frame_scene::{ClipRect, Overlay, OverlayKind, OverlayVertex};

/// A placement in guest window units: `x' = x * sx + ox`, `y' = y * sy + oy`.
pub type Fit = [f32; 4];

/// How far a piece may stand from a canvas edge and still reach it.
pub const EDGE: f32 = 1.0;
/// How far a corner may stand from its rectangle's side and still be on it.
const ALIGN: f32 = 0.01;
/// A bar is at least this wide (guest units), no taller than [`BAR_HEIGHT`],
/// and starts or ends within [`BAR_NEAR`] of the canvas's side edge.
const BAR_WIDTH: f32 = 384.0;
const BAR_HEIGHT: f32 = 96.0;
const BAR_NEAR: f32 = 24.0;

/// Whether a wide, shallow piece at `x` by `y` is a bar (the title bar,
/// the button bar): one that starts or ends at a side of the canvas and
/// is meant to run the screen's width, whatever its art does at its far end.
pub fn is_bar(x: (f32, f32), y: (f32, f32)) -> bool {
    x.1 - x.0 >= BAR_WIDTH && y.1 - y.0 <= BAR_HEIGHT && (x.0 <= BAR_NEAR || x.1 >= CANVAS[0] - BAR_NEAR)
}

/// The axes (x, y) along which a quad or fill with these four corners is
/// background art under `fit`: it keeps the full view there. An axis the fit
/// does not shrink, a rotated or skewed piece, a bar and every other kind of
/// item are never background.
pub fn background(kind: OverlayKind, v: &[OverlayVertex], fit: Fit) -> [bool; 2] {
    const NONE: [bool; 2] = [false; 2];
    if !matches!(kind, OverlayKind::Quad | OverlayKind::Fill) || v.len() != 4 {
        return NONE;
    }
    let range = |a: usize| v.iter().fold((f32::MAX, f32::MIN), |(lo, hi), c| (lo.min(c.position[a]), hi.max(c.position[a])));
    let (x, y) = (range(0), range(1));
    let on_side = |c: &OverlayVertex, a: usize, r: (f32, f32)| {
        (c.position[a] - r.0).abs() < ALIGN || (c.position[a] - r.1).abs() < ALIGN
    };
    if !v.iter().all(|c| on_side(c, 0, x) && on_side(c, 1, y)) || is_bar(x, y) {
        return NONE;
    }
    let axis = |a: usize, (lo, hi): (f32, f32)| {
        if fit[a] >= 1.0 || hi - lo < ALIGN {
            return false;
        }
        let (first, last) = (lo <= EDGE, hi >= CANVAS[a] - EDGE);
        if first && last {
            return true;
        }
        if kind != OverlayKind::Quad || !(first || last) {
            return false;
        }
        // The whole bitmap at the piece's drawn scale: the piece's length
        // over the share of the bitmap it shows.
        let (ulo, uhi) = v.iter().fold((f32::MAX, f32::MIN), |(l, h), c| (l.min(c.uv[a]), h.max(c.uv[a])));
        let shown = uhi - ulo;
        shown > 1e-4 && (hi - lo) / shown >= CANVAS[a]
    };
    [axis(0, x), axis(1, y)]
}

/// `fit` with the axes in `keep` left at the full view.
pub fn item_fit(fit: Fit, keep: [bool; 2]) -> Fit {
    let mut f = fit;
    for a in 0..2 {
        if keep[a] {
            f[a] = 1.0;
            f[a + 2] = 0.0;
        }
    }
    f
}

/// Places a menu list's positions and clips in `fit`, each item in its own
/// ([`background`], [`item_fit`]): widgets and text uniformly, background art
/// at the full view.
pub fn fit_overlay(overlay: &mut Overlay, fit: Fit) {
    let mut per_vertex = vec![fit; overlay.vertices.len()];
    let mut per_item = Vec::with_capacity(overlay.items.len());
    for item in &overlay.items {
        let keep = background(item.kind, overlay.vertices_of(item), fit);
        let own = item_fit(fit, keep);
        if let Some(range) = per_vertex.get_mut(item.vertices.start as usize..item.vertices.end as usize) {
            range.fill(own);
        }
        per_item.push(own);
    }
    for (v, f) in overlay.vertices.iter_mut().zip(per_vertex) {
        v.position = map_point(f, v.position);
    }
    // A text run's glyph quads carry their own rectangles.
    for g in &mut overlay.glyphs {
        let [x0, y0] = map_point(fit, [g.rect[0], g.rect[1]]);
        let [x1, y1] = map_point(fit, [g.rect[2], g.rect[3]]);
        g.rect = [x0, y0, x1, y1];
    }
    for (item, f) in overlay.items.iter_mut().zip(per_item) {
        let c = &mut item.clip;
        let m = map_rect(f, (c.x, c.y, c.width, c.height));
        *c = ClipRect { x: m.0, y: m.1, width: m.2, height: m.3 };
    }
}
