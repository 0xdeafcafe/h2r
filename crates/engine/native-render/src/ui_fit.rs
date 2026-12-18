//! The menus' uniform fit and the art that keeps the full view
//! (docs/engine/native-render/post/high-resolution-widescreen.md, "Menus and the UI fit";
//! docs/engine/native-render/ui/native-menus-overlay.md, "Widescreen menus").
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

/// The axes along which `item` (its four corners `v`) keeps the full view
/// under `fit`: both for an item that covers its whole view
/// (`OverlayItem::whole_view`: the fades, a screen rectangle over the
/// view), otherwise [`background`]. A split-screen view spans only its
/// part of the canvas, so the edge-to-edge rule alone would fit such an
/// item about the view's centre and leave the view's inner edge
/// uncovered.
pub fn kept(item: &frame_scene::OverlayItem, v: &[OverlayVertex], fit: Fit) -> [bool; 2] {
    if item.whole_view {
        return [true; 2];
    }
    background(item.kind, v, fit)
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
/// ([`kept`], [`item_fit`]): widgets and text uniformly, background art
/// and the fade at the full view.
pub fn fit_overlay(overlay: &mut Overlay, fit: Fit) {
    let mut per_vertex = vec![fit; overlay.vertices.len()];
    let mut per_item = Vec::with_capacity(overlay.items.len());
    for item in &overlay.items {
        let keep = kept(item, overlay.vertices_of(item), fit);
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

/// `alpha` times the tuned `gain`, held at 1: retail's own alpha at a gain of 1.
pub fn lift_alpha(alpha: f32, gain: f32) -> f32 {
    (alpha * gain).min(1.0)
}

/// The HUD on the headset's plane (docs/extensions/game/vr-head-look.md,
/// "HUD in the headset"): every item in the HUD slot moves by `fit`
/// (`x' = x * sx + ox`, [`crate::immersive::HudPlacement::fit`]) so the
/// canvas lands on the plane; a crosshair item also moves by `shift`
/// canvas pixels, to stand where the eye sees the firing ray's world
/// point, and a tracked marker (`OverlayItem::marker`) by what `marker`
/// returns for its retail screen centre in canvas pixels
/// ([`crate::immersive::HudPlacement::marker_shift`]; `None` leaves it on
/// the plane). Items in the fade and UI slots are not moved. A clip is
/// moved with its item and kept inside the canvas.
pub fn place_hud(overlay: &mut Overlay, fit: Fit, shift: [f32; 2], marker: &dyn Fn([f32; 2]) -> Option<[f32; 2]>) {
    let size = overlay.size.map(|v| v as f32);
    let lift = prompt_lift(overlay);
    let gain = vr_tuning::get().hud.alpha_gain;
    for item in overlay.items.iter_mut().filter(|i| i.slot == frame_scene::ViewSlot::Hud) {
        // Retail's colours at full strength: the art's alpha, lifted by the
        // tuned gain and held at 1 (a gain of 1 leaves it as retail draws it).
        item.color[3] = lift_alpha(item.color[3], gain);
        if let Some(vertices) = overlay.vertices.get_mut(item.vertices.start as usize..item.vertices.end as usize) {
            for v in vertices {
                v.color[3] = lift_alpha(v.color[3], gain);
            }
        }
        // A fill over the whole canvas is a backdrop of the flat screen, not
        // HUD art: on the plane it would be a dark box over a third of the
        // eye. It is made fully transparent, so only the art shows.
        if item.kind == frame_scene::OverlayKind::Fill
            && overlay.vertices.get(item.vertices.start as usize..item.vertices.end as usize).is_some_and(|v| backdrop(v, size))
        {
            item.color[3] = 0.0;
            if let Some(vertices) = overlay.vertices.get_mut(item.vertices.start as usize..item.vertices.end as usize) {
                for v in vertices {
                    v.color[3] = 0.0;
                }
            }
        }
        let by = if item.reticle {
            shift
        } else if item.marker {
            let corners = overlay.vertices.get(item.vertices.start as usize..item.vertices.end as usize).unwrap_or(&[]);
            let n = corners.len().max(1) as f32;
            let centre = corners.iter().fold([0.0; 2], |a, v| [a[0] + v.position[0] / n, a[1] + v.position[1] / n]);
            marker(centre).unwrap_or([0.0; 2])
        } else {
            [0.0; 2]
        };
        // The prompt line is lifted to where it is read first, then placed
        // like the rest.
        let pre = if item.prompt { lift.unwrap_or([1.0, 1.0, 0.0, 0.0]) } else { [1.0, 1.0, 0.0, 0.0] };
        let at = |p: [f32; 2]| {
            let q = [p[0] * pre[0] + pre[2], p[1] * pre[1] + pre[3]];
            [q[0] * fit[0] + fit[2] + by[0], q[1] * fit[1] + fit[3] + by[1]]
        };
        if let Some(vertices) = overlay.vertices.get_mut(item.vertices.start as usize..item.vertices.end as usize) {
            for v in vertices {
                v.position = at(v.position);
            }
        }
        if let Some(glyphs) = overlay.glyphs.get_mut(item.glyphs.start as usize..item.glyphs.end as usize) {
            for g in glyphs {
                let [x0, y0] = at([g.rect[0], g.rect[1]]);
                let [x1, y1] = at([g.rect[2], g.rect[3]]);
                g.rect = [x0, y0, x1, y1];
            }
        }
        // A lifted line is no longer inside its retail clip: it keeps the
        // canvas's.
        let c = if item.prompt && lift.is_some() { ClipRect::full(overlay.size) } else { item.clip };
        let edge = |v: f32, axis: usize| v.clamp(0.0, size[axis]).round() as u32;
        let (x0, y0) = (edge(c.x as f32 * fit[0] + fit[2] + by[0], 0), edge(c.y as f32 * fit[1] + fit[3] + by[1], 1));
        let x1 = edge((c.x + c.width) as f32 * fit[0] + fit[2] + by[0], 0);
        let y1 = edge((c.y + c.height) as f32 * fit[1] + fit[3] + by[1], 1);
        item.clip = ClipRect { x: x0, y: y0, width: x1.saturating_sub(x0), height: y1.saturating_sub(y0) };
    }
}

/// Draws no prompt line (the HUD slot's items marked `prompt`): a labelled
/// pickup names itself under its bracket, so the retail line would say it
/// twice. The items stay, with an empty clip.
pub fn hide_prompt(overlay: &mut Overlay) {
    for item in overlay.items.iter_mut().filter(|i| i.prompt && i.slot == frame_scene::ViewSlot::Hud) {
        item.clip = ClipRect { x: item.clip.x, y: item.clip.y, width: 0, height: 0 };
    }
}

/// The prompt line's size in the headset, over the retail line's.
pub const PROMPT_SCALE: f32 = 1.6;
/// Where the prompt line stands in the canvas, from its top, as a share of
/// the canvas's height: under the reticle, which stands at the middle.
pub const PROMPT_TOP: f32 = 0.6;
/// The widest the prompt line stands, as a share of the canvas's width.
const PROMPT_WIDEST: f32 = 0.9;

/// The retail prompt line is the messages' first, at the canvas's top left
/// (48, 96 of 640 by 480): on the headset's plane or layer that is 19
/// degrees left of and 10 above where the head faces, in glyphs 1.3
/// degrees tall. This is the placement that stands the HUD slot's prompt
/// items (`OverlayItem::prompt`: the line and its shadow) as one block,
/// [`PROMPT_SCALE`] larger, centred across the canvas with its top at
/// [`PROMPT_TOP`]; `x' = x * sx + ox` as [`Fit`]. `None` with no prompt
/// item or a degenerate block.
pub fn prompt_lift(overlay: &Overlay) -> Option<Fit> {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    let mut note = |x: f32, y: f32| {
        lo = [lo[0].min(x), lo[1].min(y)];
        hi = [hi[0].max(x), hi[1].max(y)];
    };
    for item in overlay.items.iter().filter(|i| i.prompt && i.slot == frame_scene::ViewSlot::Hud) {
        for g in overlay.glyphs.get(item.glyphs.start as usize..item.glyphs.end as usize).unwrap_or(&[]) {
            note(g.rect[0], g.rect[1]);
            note(g.rect[2], g.rect[3]);
        }
        for v in overlay.vertices.get(item.vertices.start as usize..item.vertices.end as usize).unwrap_or(&[]) {
            note(v.position[0], v.position[1]);
        }
    }
    let (w, h) = (hi[0] - lo[0], hi[1] - lo[1]);
    let size = overlay.size.map(|v| v as f32);
    if !(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite() && size[0] > 0.0 && size[1] > 0.0) {
        return None;
    }
    let s = PROMPT_SCALE.min(size[0] * PROMPT_WIDEST / w);
    Some([s, s, size[0] * 0.5 - (lo[0] + w * 0.5) * s, size[1] * PROMPT_TOP - lo[1] * s])
}

/// Confines the HUD slot's reticle items to a scope's lens: the retail
/// scope art is drawn over the whole view, which in a headset is a screen in
/// front of the face. An item (after [`place_hud`], so about the reticle's
/// place) wider or taller than `half` (the lens and its rim, canvas pixels
/// from the item's centre) is scaled about its own centre to fit it, its
/// clip with it; a smaller one (the crosshair) is left. Call after
/// `place_hud` and before `add_second_reticle`.
pub fn confine_scope_art(overlay: &mut Overlay, half: [f32; 2]) {
    let size = overlay.size.map(|v| v as f32);
    for item in overlay.items.iter_mut().filter(|i| i.reticle && i.slot == frame_scene::ViewSlot::Hud) {
        let Some(vertices) = overlay.vertices.get_mut(item.vertices.start as usize..item.vertices.end as usize) else { continue };
        if vertices.is_empty() {
            continue;
        }
        let lo = vertices.iter().fold([f32::MAX; 2], |a, v| [a[0].min(v.position[0]), a[1].min(v.position[1])]);
        let hi = vertices.iter().fold([f32::MIN; 2], |a, v| [a[0].max(v.position[0]), a[1].max(v.position[1])]);
        let (centre, ext) = ([(lo[0] + hi[0]) * 0.5, (lo[1] + hi[1]) * 0.5], [(hi[0] - lo[0]) * 0.5, (hi[1] - lo[1]) * 0.5]);
        let k = (half[0] / ext[0].max(1e-3)).min(half[1] / ext[1].max(1e-3));
        if !k.is_finite() || k >= 1.0 {
            continue;
        }
        let at = |p: [f32; 2]| [centre[0] + (p[0] - centre[0]) * k, centre[1] + (p[1] - centre[1]) * k];
        for v in vertices {
            v.position = at(v.position);
        }
        if let Some(glyphs) = overlay.glyphs.get_mut(item.glyphs.start as usize..item.glyphs.end as usize) {
            for g in glyphs {
                let [x0, y0] = at([g.rect[0], g.rect[1]]);
                let [x1, y1] = at([g.rect[2], g.rect[3]]);
                g.rect = [x0, y0, x1, y1];
            }
        }
        let c = item.clip;
        let edge = |v: f32, axis: usize| v.clamp(0.0, size[axis]).round() as u32;
        let [x0, y0] = at([c.x as f32, c.y as f32]);
        let [x1, y1] = at([(c.x + c.width) as f32, (c.y + c.height) as f32]);
        let (x0, y0, x1, y1) = (edge(x0, 0), edge(y0, 1), edge(x1, 0), edge(y1, 1));
        item.clip = ClipRect { x: x0, y: y0, width: x1.saturating_sub(x0), height: y1.saturating_sub(y0) };
    }
}

/// Draws the HUD slot's reticle again, `by` canvas pixels from where
/// [`place_hud`] stood it: the second weapon's reticle when dual wielding
/// (docs/extensions/game/vr-head-look.md, "Dual wield"). Call after
/// `place_hud`; the copies are reticle items too, so a layered eye pass
/// keeps them. `by` is the left shot's reticle shift minus the right's.
pub fn add_second_reticle(overlay: &mut Overlay, by: [f32; 2]) {
    let size = overlay.size.map(|v| v as f32);
    let originals: Vec<usize> = overlay
        .items
        .iter()
        .enumerate()
        .filter(|(_, i)| i.reticle && i.slot == frame_scene::ViewSlot::Hud)
        .map(|(n, _)| n)
        .collect();
    for n in originals {
        let mut item = overlay.items[n].clone();
        let (v, g) = (item.vertices.clone(), item.glyphs.clone());
        let vertices: Vec<_> = overlay.vertices.get(v.start as usize..v.end as usize).unwrap_or(&[]).to_vec();
        let glyphs: Vec<_> = overlay.glyphs.get(g.start as usize..g.end as usize).unwrap_or(&[]).to_vec();
        let start = overlay.vertices.len() as u32;
        overlay.vertices.extend(vertices.into_iter().map(|mut v| {
            v.position = [v.position[0] + by[0], v.position[1] + by[1]];
            v
        }));
        item.vertices = start..overlay.vertices.len() as u32;
        let start = overlay.glyphs.len() as u32;
        overlay.glyphs.extend(glyphs.into_iter().map(|mut g| {
            g.rect = [g.rect[0] + by[0], g.rect[1] + by[1], g.rect[2] + by[0], g.rect[3] + by[1]];
            g
        }));
        item.glyphs = start..overlay.glyphs.len() as u32;
        let c = item.clip;
        let edge = |v: f32, axis: usize| v.clamp(0.0, size[axis]).round() as u32;
        let (x0, y0) = (edge(c.x as f32 + by[0], 0), edge(c.y as f32 + by[1], 1));
        let x1 = edge((c.x + c.width) as f32 + by[0], 0);
        let y1 = edge((c.y + c.height) as f32 + by[1], 1);
        item.clip = ClipRect { x: x0, y: y0, width: x1.saturating_sub(x0), height: y1.saturating_sub(y0) };
        overlay.items.push(item);
    }
}

/// Which pass of a layered immersive frame a HUD overlay is drawn for
/// (docs/extensions/game/vr-head-look.md, "HUD in the headset").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HudPass {
    /// An eye's: the reticle and the tracked markers only, on the plane
    /// ([`place_hud`]); the panels are on the HUD layer.
    Eye,
    /// The HUD layer's: the panels (every HUD item but those), at the
    /// canvas, with no plane.
    Layer,
}

/// Leaves `overlay` drawing only what `pass` draws, the rest given an empty
/// clip so the plan skips it (the item lists keep their ranges). An eye
/// keeps the HUD slot's reticle and markers and everything outside the
/// HUD slot; the layer keeps the HUD slot's other items.
pub fn only_for(overlay: &mut Overlay, pass: HudPass) {
    for item in &mut overlay.items {
        let hud = item.slot == frame_scene::ViewSlot::Hud;
        let tracked = item.reticle || item.marker;
        let drawn = match pass {
            HudPass::Eye => !hud || tracked,
            HudPass::Layer => hud && !tracked,
        };
        if !drawn {
            item.clip = ClipRect { x: item.clip.x, y: item.clip.y, width: 0, height: 0 };
        }
    }
}

/// Whether fill `corners` cover at least [`BACKDROP_COVER`] of the canvas on
/// both axes.
fn backdrop(corners: &[frame_scene::OverlayVertex], canvas: [f32; 2]) -> bool {
    let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
    for v in corners {
        for a in 0..2 {
            lo[a] = lo[a].min(v.position[a]);
            hi[a] = hi[a].max(v.position[a]);
        }
    }
    !corners.is_empty() && (0..2).all(|a| canvas[a] > 0.0 && (hi[a] - lo[a]) >= canvas[a] * BACKDROP_COVER)
}

/// The share of the canvas, on each axis, a fill covers to be a backdrop.
const BACKDROP_COVER: f32 = 0.9;

#[cfg(test)]
mod hud_place_tests {
    #[test]
    fn the_hud_alpha_gain_lifts_translucent_art_and_holds_at_one() {
        assert_eq!(lift_alpha(0.5, 1.0), 0.5, "a gain of 1 is retail's alpha");
        assert_eq!(lift_alpha(0.5, 1.5), 0.75);
        assert_eq!(lift_alpha(0.8, 1.5), 1.0);
        assert_eq!(lift_alpha(0.0, 1.5), 0.0, "clear stays clear");
    }

    use super::*;
    use frame_scene::{OverlayBlend, ViewSlot};

    fn quad(overlay: &mut Overlay, slot: ViewSlot) {
        overlay.push_fill(ClipRect::full(overlay.size), [0.0, 0.0, 640.0, 480.0], [1.0; 4], OverlayBlend::ALPHA).unwrap();
        overlay.set_slot(slot);
    }

    /// A split-screen view's whole-view fill covers its view under the
    /// view's uniform fit (16:9 about the top-left view's centre, x
    /// narrowed to 0.75); the same fill not marked is fitted.
    #[test]
    fn a_split_views_whole_view_fill_keeps_its_whole_view_under_a_fit() {
        let fit = [0.75, 1.0, 40.0, 0.0];
        let left_half = |whole_view| {
            let mut o = Overlay::new([640, 480]);
            o.push_fill(ClipRect { x: 0, y: 0, width: 320, height: 240 }, [0.0, 0.0, 320.0, 240.0], [0.0, 0.0, 0.0, 1.0], OverlayBlend::ALPHA).unwrap();
            o.items[0].whole_view = whole_view;
            fit_overlay(&mut o, fit);
            o
        };
        let whole = left_half(true);
        let v = whole.vertices_of(&whole.items[0]);
        assert_eq!((v[0].position, v[2].position), ([0.0, 0.0], [320.0, 240.0]), "the fill reaches the view's inner edge");
        assert_eq!(whole.items[0].clip, ClipRect { x: 0, y: 0, width: 320, height: 240 });
        let art = left_half(false);
        let v = art.vertices_of(&art.items[0]);
        assert_eq!((v[0].position, v[2].position), ([40.0, 0.0], [280.0, 240.0]), "unmarked art keeps the fit");
    }

    /// The HUD slot's items go to the plane and the fade's stay.
    #[test]
    fn only_the_hud_slot_moves_to_the_plane() {
        let mut hud = Overlay::new([640, 480]);
        quad(&mut hud, ViewSlot::Hud);
        let mut fade = Overlay::new([640, 480]);
        quad(&mut fade, ViewSlot::Fade);
        let mut all = Overlay::new([640, 480]);
        all.append(&hud).unwrap();
        all.append(&fade).unwrap();
        let before = all.clone();
        place_hud(&mut all, [0.5, 0.5, 80.0, 60.0], [0.0; 2], &|_| None);
        let first = all.vertices_of(&all.items[0]);
        assert_eq!(first[0].position, [80.0, 60.0]);
        assert_eq!(first[2].position, [400.0, 300.0]);
        assert_eq!(all.items[0].clip, ClipRect { x: 80, y: 60, width: 320, height: 240 });
        assert_eq!(all.vertices_of(&all.items[1]), before.vertices_of(&before.items[1]));
        assert_eq!(all.items[1].clip, before.items[1].clip);
    }

    /// A scope's art is confined to the lens; a crosshair inside it stays.
    #[test]
    fn scope_art_is_confined_to_the_lens_and_a_small_crosshair_is_left() {
        let mut o = Overlay::new([640, 480]);
        quad(&mut o, ViewSlot::Hud);
        o.items[0].reticle = true;
        o.push_fill(ClipRect::full(o.size), [310.0, 230.0, 330.0, 250.0], [1.0; 4], OverlayBlend::ALPHA).unwrap();
        o.set_slot(ViewSlot::Hud);
        let n = o.items.len() - 1;
        o.items[n].reticle = true;
        let small = o.vertices_of(&o.items[n]).to_vec();
        confine_scope_art(&mut o, [60.0, 60.0]);
        let v = o.vertices_of(&o.items[0]);
        assert_eq!(v[0].position, [260.0, 195.0], "the full-canvas art shrinks about its own centre to the lens");
        assert_eq!(v[2].position, [380.0, 285.0]);
        assert_eq!(o.vertices_of(&o.items[n]), &small[..], "a crosshair inside the lens is untouched");
    }

    /// An eye draws the reticle and markers of the HUD slot and the other
    /// slots' items; the layer draws the rest of the HUD slot.
    #[test]
    fn an_eye_and_the_layer_split_the_hud_slots_items() {
        let all = ClipRect::full([640, 480]);
        let mut o = Overlay::new([640, 480]);
        o.push_fill(all, [10.0, 10.0, 100.0, 30.0], [1.0; 4], OverlayBlend::ALPHA).unwrap();
        o.push_fill(all, [300.0, 220.0, 340.0, 260.0], [1.0; 4], OverlayBlend::ALPHA).unwrap();
        o.push_fill(all, [50.0, 50.0, 60.0, 60.0], [1.0; 4], OverlayBlend::ALPHA).unwrap();
        o.set_slot(ViewSlot::Hud);
        o.items[1].reticle = true;
        o.items[2].marker = true;
        let mut fade = Overlay::new([640, 480]);
        fade.push_fill(all, [0.0, 0.0, 640.0, 480.0], [0.0; 4], OverlayBlend::ALPHA).unwrap();
        fade.set_slot(ViewSlot::Fade);
        o.append(&fade).unwrap();
        let live = |o: &Overlay| o.items.iter().map(|i| i.clip.width != 0).collect::<Vec<_>>();
        let (mut eye, mut layer) = (o.clone(), o.clone());
        only_for(&mut eye, HudPass::Eye);
        only_for(&mut layer, HudPass::Layer);
        assert_eq!(live(&eye), [false, true, true, true], "reticle, marker and the fade");
        assert_eq!(live(&layer), [true, false, false, false], "the panel");
    }

    /// Dual wield draws the reticle a second time, offset, and an eye pass
    /// keeps both.
    #[test]
    fn a_second_reticle_is_a_shifted_copy_of_the_first() {
        let all = ClipRect::full([640, 480]);
        let mut o = Overlay::new([640, 480]);
        o.push_fill(all, [10.0, 10.0, 100.0, 30.0], [1.0; 4], OverlayBlend::ALPHA).unwrap();
        o.push_fill(all, [300.0, 220.0, 340.0, 260.0], [1.0; 4], OverlayBlend::ALPHA).unwrap();
        o.set_slot(ViewSlot::Hud);
        o.items[1].reticle = true;
        let before = o.items.len();
        add_second_reticle(&mut o, [-30.0, 5.0]);
        assert_eq!(o.items.len(), before + 1, "one copy of the one reticle");
        let (first, second) = (o.vertices_of(&o.items[1]).to_vec(), o.vertices_of(&o.items[2]).to_vec());
        assert_eq!(first.len(), second.len());
        for (a, b) in first.iter().zip(&second) {
            assert_eq!(b.position, [a.position[0] - 30.0, a.position[1] + 5.0]);
        }
        assert!(o.items[2].reticle && o.items[2].slot == ViewSlot::Hud);
        assert!(o.items[2].clip.width > 0 && o.items[2].clip.x == 0, "the clip moves with it, kept inside the canvas");
        only_for(&mut o, HudPass::Eye);
        assert!(o.items[2].clip.width != 0, "the eye pass keeps the second reticle");
        let none = {
            let mut p = Overlay::new([640, 480]);
            p.push_fill(all, [1.0, 1.0, 2.0, 2.0], [1.0; 4], OverlayBlend::ALPHA).unwrap();
            p.set_slot(ViewSlot::Hud);
            add_second_reticle(&mut p, [1.0, 1.0]);
            p.items.len()
        };
        assert_eq!(none, 1, "no reticle, no copy");
    }

    /// The prompt line as the messages routine draws it: a shadow run and
    /// a glyph run at the canvas's top left (48, 96), 300 by 18.
    fn prompt_overlay(flagged: bool) -> Overlay {
        let all = ClipRect::full([640, 480]);
        let mut o = Overlay::new([640, 480]);
        let run = |dx: f32| {
            vec![
                frame_scene::OverlayGlyph { index: 1, rect: [48.0 + dx, 96.0 + dx, 60.0 + dx, 114.0 + dx] },
                frame_scene::OverlayGlyph { index: 2, rect: [330.0 + dx, 96.0 + dx, 348.0 + dx, 114.0 + dx] },
            ]
        };
        for (dx, colour) in [(1.0, [0.0, 0.0, 0.0, 1.0]), (0.0, [1.0; 4])] {
            o.push_text_run(frame_scene::OverlayMaterial::text(6), all, colour, &run(dx)).unwrap();
        }
        o.set_slot(ViewSlot::Hud);
        for item in &mut o.items {
            item.prompt = flagged;
        }
        o
    }

    fn glyph_bounds(o: &Overlay) -> [f32; 4] {
        o.glyphs.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |b, g| {
            [b[0].min(g.rect[0]), b[1].min(g.rect[1]), b[2].max(g.rect[2]), b[3].max(g.rect[3])]
        })
    }

    /// The retail prompt stands in the canvas's top left corner, 19 degrees
    /// off the head's heading: the headset reads it, as one block (shadow
    /// with line), larger, centred under the reticle, on the layer
    /// (identity fit) and on a plane.
    #[test]
    fn the_prompt_line_is_lifted_to_where_it_is_read_on_the_layer_and_the_plane() {
        let mut layer = prompt_overlay(true);
        let before = glyph_bounds(&layer);
        place_hud(&mut layer, [1.0, 1.0, 0.0, 0.0], [0.0; 2], &|_| None);
        let at = glyph_bounds(&layer);
        let (w, h) = (at[2] - at[0], at[3] - at[1]);
        assert!(w > (before[2] - before[0]) * 1.5, "larger: {w}");
        assert!(((at[0] + at[2]) * 0.5 - 320.0).abs() < 0.01, "centred across the canvas: {at:?}");
        assert!((at[1] - 480.0 * PROMPT_TOP).abs() < 0.01, "top under the reticle: {at:?}");
        assert!(h > 0.0 && at[3] < 480.0, "inside the canvas");
        for item in &layer.items {
            assert_eq!(item.clip, ClipRect::full([640, 480]), "kept whole: the retail clip no longer holds the line");
        }
        // On a plane the lift is the canvas's, then the plane's fit.
        let mut plane = prompt_overlay(true);
        place_hud(&mut plane, [0.5, 0.5, 80.0, 60.0], [0.0; 2], &|_| None);
        let on = glyph_bounds(&plane);
        assert!((on[0] - (at[0] * 0.5 + 80.0)).abs() < 0.01 && (on[1] - (at[1] * 0.5 + 60.0)).abs() < 0.01, "{on:?}");
        // The layered eye draws none of it; the layer draws all.
        let mut eye = prompt_overlay(true);
        let mut lay = eye.clone();
        only_for(&mut eye, HudPass::Eye);
        only_for(&mut lay, HudPass::Layer);
        assert!(eye.items.iter().all(|i| i.clip.width == 0), "not on the eyes' planes");
        assert!(lay.items.iter().all(|i| i.clip.width != 0), "on the layer");
    }

    /// A labelled pickup draws no retail prompt line, after the lift too;
    /// any other line stays.
    #[test]
    fn a_labelled_pickup_hides_only_the_prompt_line() {
        let mut o = prompt_overlay(true);
        place_hud(&mut o, [1.0, 1.0, 0.0, 0.0], [0.0; 2], &|_| None);
        assert!(o.items.iter().all(|i| i.clip.width != 0), "lifted and drawn");
        hide_prompt(&mut o);
        assert!(o.items.iter().all(|i| i.clip.width == 0 && i.clip.height == 0), "the shadow and the line");
        let mut other = prompt_overlay(false);
        hide_prompt(&mut other);
        assert!(other.items.iter().all(|i| i.clip.width != 0), "not the prompt: kept");
    }

    /// Another HUD line (the objective, the help text) stays at its place.
    #[test]
    fn a_line_that_is_not_the_prompt_stays_where_the_retail_draw_put_it() {
        let mut o = prompt_overlay(false);
        let before = glyph_bounds(&o);
        place_hud(&mut o, [1.0, 1.0, 0.0, 0.0], [0.0; 2], &|_| None);
        assert_eq!(glyph_bounds(&o), before);
        assert_eq!(prompt_lift(&o), None, "nothing is flagged");
    }

    /// A line as wide as the canvas is not scaled past it.
    #[test]
    fn the_prompt_is_never_wider_than_the_canvas_allows() {
        let mut o = Overlay::new([640, 480]);
        let g = [frame_scene::OverlayGlyph { index: 1, rect: [10.0, 96.0, 630.0, 114.0] }];
        o.push_text_run(frame_scene::OverlayMaterial::text(6), ClipRect::full([640, 480]), [1.0; 4], &g).unwrap();
        o.set_slot(ViewSlot::Hud);
        o.items[0].prompt = true;
        let [s, ..] = prompt_lift(&o).unwrap();
        assert!(s * 620.0 <= 640.0 * 0.9 + 0.01 && s < PROMPT_SCALE, "{s}");
    }

    /// A fill over the whole canvas in the HUD slot has alpha 0 on the
    /// plane; a small fill (a meter's bar) and the fade slot's keep theirs.
    #[test]
    fn a_full_canvas_fill_is_transparent_on_the_plane() {
        let mut o = Overlay::new([640, 480]);
        let all = ClipRect::full([640, 480]);
        o.push_fill(all, [0.0, 0.0, 640.0, 480.0], [0.0, 0.0, 0.0, 0.5], OverlayBlend::ALPHA).unwrap();
        o.push_fill(all, [10.0, 10.0, 100.0, 30.0], [0.0, 1.0, 0.0, 0.5], OverlayBlend::ALPHA).unwrap();
        o.set_slot(ViewSlot::Hud);
        let mut fade = Overlay::new([640, 480]);
        fade.push_fill(all, [0.0, 0.0, 640.0, 480.0], [0.0, 0.0, 0.0, 0.5], OverlayBlend::ALPHA).unwrap();
        fade.set_slot(ViewSlot::Fade);
        o.append(&fade).unwrap();
        place_hud(&mut o, [0.5, 0.5, 80.0, 60.0], [0.0; 2], &|_| None);
        let alpha = |i: usize| (o.items[i].color[3], o.vertices_of(&o.items[i]).iter().map(|v| v.color[3]).collect::<Vec<_>>());
        assert_eq!(alpha(0), (0.0, vec![0.0; 4]), "the backdrop");
        assert_eq!(alpha(1).1, vec![0.75; 4], "a meter's alpha is lifted by the HUD alpha gain (0.5 * 1.5)");
        assert_eq!(alpha(2).1, vec![0.5; 4], "the fade slot is not touched");
    }
}
