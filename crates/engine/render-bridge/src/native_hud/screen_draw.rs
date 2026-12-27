//! The UI's two guest screen draws made in Rust: the rectangle fill
//! `0x0013c050` (the dim under a dialog, `0x00147cdb`; the meters) and a
//! widget's debug outline `0x00235d69`. Each is an implementation of the
//! guest function, so its begin, state commit, vertex push and submit
//! (`0x0001eb00`, `0x0001ed70`, `0x0001ee60`, `0x00052040`) never run: the
//! draw is listed in the scene's overlay in the order the game makes it.
//!
//! The rectangle (`ECX` the bounds, `i16` top, left, bottom, right; `EAX`
//! the ARGB colour) is one quad of the rasterizer bitmap's second image
//! ([`bitmaps::rect_bitmap`]). The outline (`EAX` the widget's rectangle,
//! `ESI` its view's, `XMM0` the depth, one stack word pointing at four
//! floats, alpha first) projects the four corners about the view's centre
//! (`0x002360c3`, [`bitmaps::project`]), packs the colour as `0x00131e50`
//! does ([`bitmaps::tint`]) and strokes the closed strip of five points,
//! one pixel wide, over the corners' pixels.
//!
//! The HUD's screen rectangles (`0x00036580` their state, `0x00036880`
//! one rectangle; the black overlay `0x00159880` and its respawn text
//! `0x00161420` draw with them) are Rust's too: the state is a `ret`, a
//! rectangle one fill in the view's window ([`screen_rect`]).

use std::sync::Arc;

use guest_layout::memory::GuestMemory;
use frame_scene::{ClipRect, Overlay, OverlayBlend};
use hooks::Builder;
use runtime::{CpuAbi, ExecCtx, GuestFault, TransferAbi};

use super::ui_overlay::Ro;
use super::ui_overlay::bitmaps::{self, Lens, at};

/// The five points of the outline, in the order `0x00235d69` stores
/// them: the top left, bottom left, bottom right, top right, the top left
/// again. `rect` is `[top, left, bottom, right]`.
fn strip(project: impl Fn(f32, f32) -> [i16; 2], [top, left, bottom, right]: [i16; 4]) -> [[i16; 2]; 5] {
    let [top, left, bottom, right] = [top, left, bottom, right].map(f32::from);
    let a = project(left, top);
    [a, project(left, bottom), project(right, bottom), project(right, top), a]
}

/// The strip's four segments as pixel rectangles `[x0, y0, x1, y1]`, one
/// pixel across, or the first segment that is not axis-aligned.
fn strokes(points: &[[i16; 2]; 5]) -> Result<Vec<[f32; 4]>, [[i16; 2]; 2]> {
    points
        .windows(2)
        .map(|w| {
            let ([x0, y0], [x1, y1]) = (w[0], w[1]);
            let (x0, y0, x1, y1) = (i32::from(x0), i32::from(y0), i32::from(x1), i32::from(y1));
            if x0 != x1 && y0 != y1 {
                return Err([w[0], w[1]]);
            }
            let [lx, hx, ly, hy] = [x0.min(x1), x0.max(x1), y0.min(y1), y0.max(y1)];
            Ok([lx as f32, ly as f32, (hx + 1) as f32, (hy + 1) as f32])
        })
        .collect()
}

/// `points` as the overlay's fills in `color` (RGBA); `None`, a gap logged
/// once, for a slanted segment or a fill the overlay refuses.
fn outline(points: &[[i16; 2]; 5], color: [f32; 4]) -> Option<Overlay> {
    let size = scene_extract::ui::CANVAS;
    let mut overlay = Overlay::new(size);
    let rects = match strokes(points) {
        Ok(rects) => rects,
        Err(s) => {
            crate::gap::once(format_args!("ui outline: a slanted segment {s:?}"));
            return None;
        }
    };
    for rect in rects {
        if let Err(e) = overlay.push_fill(ClipRect::full(size), rect, color, OverlayBlend::ALPHA) {
            crate::gap::once(format_args!("ui outline: the overlay refused it: {e:?}"));
            return None;
        }
    }
    Some(overlay)
}

/// Place the pass at this point in the graph and keep its items in the
/// scene: the one way every native UI and HUD draw reaches the sealed frame.
/// A pass that cannot be placed is a gap ([`try_place_part`]): logged once,
/// drawn as nothing.
pub fn place_part(mem: &mut dyn GuestMemory, part: Overlay, what: &str) {
    try_place_part(mem, part, what);
}

/// Places `part`: false, with the cause named once ([`crate::gap`]), when
/// there is no host, the graph refused the stage, or no scene overlay is
/// open to list it in.
pub fn try_place_part(mem: &mut dyn GuestMemory, part: Overlay, what: &str) -> bool {
    let part = Arc::new(part);
    let Some(host) = super::host() else {
        crate::gap::once(format_args!("{what}: no overlay host"));
        return false;
    };
    // The dialog's full-canvas tint is an independent rectangle, outside
    // the menu list. Do not let it darken a replacement panel's world.
    if host.replaces_menu() {
        return true;
    }
    if !host.ui_pass(mem, &part) {
        crate::gap::once(format_args!("{what}: the graph did not take the overlay stage"));
        return false;
    }
    if crate::scene_step::with_overlay(|o| o.append(&part).is_ok()) != Some(true) {
        crate::gap::once(format_args!("{what}: no scene overlay to list it in"));
        return false;
    }
    true
}

/// Draw a UI rectangle from its canvas bounds and packed ARGB colour.
pub(crate) fn draw_rectangle(mem: &mut dyn GuestMemory, bounds: [i16; 4], argb: u32) {
    let [top, left, bottom, right] = bounds.map(f32::from);
    match bitmaps::rect_bitmap(&Ro(mem), [left, top, right, bottom], argb) {
        Ok(Some(quad)) => {
            let mut part = Overlay::new(scene_extract::ui::CANVAS);
            match scene_extract::ui::push_bitmap(&mut part, &quad) {
                Ok(_) => place_part(mem, part, "ui rectangle"),
                Err(e) => {
                    crate::gap::once(format_args!("ui rectangle: the overlay refused it: {e:?}"));
                }
            }
        }
        Ok(None) => {}
        Err(why) => {
                crate::gap::once(format_args!("ui rectangle: {why:?}"));
            }
    }
}

/// `0x0013c050`: the rectangle fill.
fn rect_call(cpu: &mut CpuAbi, ctx: &mut ExecCtx, _addr: u32) -> Result<TransferAbi, GuestFault> {
    let rt = Arc::clone(ctx.runtime());
    let mut mem = rt.memory();
    let esp = cpu.esp;
    let ret = mem.u32(esp)?;
    let bounds = bitmaps::view(&Ro(&*mem), cpu.ecx)
        .unwrap_or_else(|| unimplemented!("ui rectangle: the bounds did not read"));
    draw_rectangle(&mut *mem, bounds, cpu.eax);
    cpu.esp = esp.wrapping_add(4);
    Ok(TransferAbi::ret(ret))
}

/// `0x00235d69`: a widget's outline.
fn outline_call(cpu: &mut CpuAbi, ctx: &mut ExecCtx, _addr: u32) -> Result<TransferAbi, GuestFault> {
    let rt = Arc::clone(ctx.runtime());
    let mut mem = rt.memory();
    let esp = cpu.esp;
    let ret = mem.u32(esp)?;
    let colour = mem.u32(esp.wrapping_add(4))?;
    let read = Ro(&*mem);
    let rect = bitmaps::view(&read, cpu.eax).unwrap_or_else(|| unimplemented!("ui outline: the rectangle did not read"));
    let view = bitmaps::view(&read, cpu.esi).unwrap_or_else(|| unimplemented!("ui outline: the view did not read"));
    let lens = Lens::read(&read).unwrap_or_else(|| unimplemented!("ui outline: the lens did not read"));
    let depth = f32::from_le_bytes([cpu.xmm[0][0], cpu.xmm[0][1], cpu.xmm[0][2], cpu.xmm[0][3]]);
    let word = |at: u32| mem.u32(at).map(f32::from_bits).unwrap_or_else(|_| unimplemented!("ui outline: the colour did not read"));
    let channel = word(at::CHANNEL);
    let argb = bitmaps::tint(word(colour), [word(colour + 4), word(colour + 8), word(colour + 12)], channel);
    let points = strip(
        |x, y| {
            let [px, py, _] = bitmaps::project(&lens, [x, y, depth], view);
            [bitmaps::truncated(px), bitmaps::truncated(py)]
        },
        rect,
    );
    if let Some(part) = outline(&points, bitmaps::rgba(argb)) {
        place_part(&mut *mem, part, "ui outline");
    }
    cpu.esp = esp.wrapping_add(8);
    Ok(TransferAbi::ret(ret))
}

/// One HUD screen rectangle (`0x00036880`) as the overlay's fill: `colour`
/// four `f32` (alpha, red, green, blue), `rect` four `i16` (top, left,
/// bottom, right) in the view's window ([`scene_extract::hud::WINDOW`],
/// whose top left is its origin), blended by alpha as `0x00036580` sets
/// it. An empty rectangle covers no pixel: `None`.
pub fn screen_rect(mem: &dyn GuestMemory, colour: u32, rect: u32) -> Result<Option<Overlay>, &'static str> {
    let half = |at: u32, k: u32| mem.u32(at + 4 * (k / 2)).map(|w| (w >> (16 * (k % 2))) as u16 as i16);
    let [top, left, bottom, right] = [0, 1, 2, 3].map(|k| half(rect, k));
    let [top, left, bottom, right] = [top, left, bottom, right].map(|v| v.map(f32::from).map_err(|_| "the rectangle"));
    let [top, left, bottom, right] = [top?, left?, bottom?, right?];
    let window = scene_extract::hud::WINDOW;
    let corners = [half(window, 1), half(window, 0), half(window, 3), half(window, 2)].map(|v| v.map(f32::from).map_err(|_| "the window"));
    let [x, y, x1, y1] = [corners[0]?, corners[1]?, corners[2]?, corners[3]?];
    let f = |k: u32| mem.u32(colour + 4 * k).map(f32::from_bits).map_err(|_| "the colour");
    let [a, r, g, b] = [f(0)?, f(1)?, f(2)?, f(3)?];
    if right <= left || bottom <= top {
        return Ok(None);
    }
    let size = scene_extract::ui::CANVAS;
    let mut part = Overlay::new(size);
    part.push_fill(ClipRect::full(size), [x + left, y + top, x + right, y + bottom], [r, g, b, a], OverlayBlend::ALPHA)
        .map_err(|_| "the overlay")?;
    // A rectangle over the whole window (the round's fade from black)
    // covers its view at any fit (`OverlayItem::whole_view`).
    part.items[0].whole_view = left <= 0.0 && top <= 0.0 && right >= x1 - x && bottom >= y1 - y;
    Ok(Some(part))
}

/// `0x00036580`: the rectangles' state, left to the fill.
fn rects_begin_call(cpu: &mut CpuAbi, ctx: &mut ExecCtx, _addr: u32) -> Result<TransferAbi, GuestFault> {
    let ret = ctx.memory().u32(cpu.esp)?;
    cpu.esp = cpu.esp.wrapping_add(4);
    Ok(TransferAbi::ret(ret))
}

/// `0x00036880`: one rectangle, listed in the scene's overlay.
fn rect_draw_call(cpu: &mut CpuAbi, ctx: &mut ExecCtx, _addr: u32) -> Result<TransferAbi, GuestFault> {
    let rt = Arc::clone(ctx.runtime());
    let mut mem = rt.memory();
    let esp = cpu.esp;
    let ret = mem.u32(esp)?;
    let rect = mem.u32(esp.wrapping_add(4))?;
    match screen_rect(&*mem, cpu.eax, rect) {
        Ok(Some(part)) => place_part(&mut *mem, part, "hud screen rectangle"),
        Ok(None) => {}
        // The overlay refusing the fill is a gap; an input that does not read
        // is a guest memory fault and stops.
        Err("the overlay") => {
            crate::gap::once("hud screen rectangle: the overlay refused it");
        }
        Err(what) => unimplemented!("hud screen rectangle: {what} did not read"),
    }
    cpu.esp = esp.wrapping_add(8);
    Ok(TransferAbi::ret(ret))
}

pub(super) fn place(b: &mut Builder<'_>) {
    use guest_layout::points::{SCREEN_RECT, SCREEN_RECTS_BEGIN, UI_OVERLAY_RECT_DRAW, UI_WIDGET_OUTLINE};
    b.raw().implement(&UI_OVERLAY_RECT_DRAW, "native_ui_rect_fill", rect_call).context_only().optional().replaces_guest();
    b.raw().implement(&UI_WIDGET_OUTLINE, "native_ui_outline", outline_call).context_only().optional().replaces_guest();
    b.raw().implement(&SCREEN_RECTS_BEGIN, "native_hud_screen_rects", rects_begin_call).context_only().replaces_guest();
    b.raw().implement(&SCREEN_RECT, "native_hud_screen_rect", rect_draw_call).context_only().replaces_guest();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The strip runs top left, bottom left, bottom right, top right and
    /// back, projected corner by corner.
    #[test]
    fn the_strip_goes_round_the_rectangle_and_closes() {
        let points = strip(|x, y| [x as i16, y as i16], [10, 20, 50, 80]);
        assert_eq!(points, [[20, 10], [20, 50], [80, 50], [80, 10], [20, 10]]);
    }

    /// A HUD rectangle is a fill in its view's window: the black overlay
    /// over the bottom right view of four, its colour alpha first.
    #[test]
    fn a_screen_rectangle_is_one_fill_in_its_window() {
        use guest_layout::testing::FakeGuest;
        let mut m = FakeGuest::new();
        let window = scene_extract::hud::WINDOW;
        for (i, v) in [240u16, 320, 480, 640].into_iter().enumerate() {
            m.put_u16(window + 2 * i as u32, v);
        }
        let (colour, rect) = (0x1000, 0x1100);
        for (i, v) in [0.5f32, 0.0, 0.0, 0.0].into_iter().enumerate() {
            m.put_f32(colour + 4 * i as u32, v);
        }
        for (i, v) in [0u16, 0, 240, 320].into_iter().enumerate() {
            m.put_u16(rect + 2 * i as u32, v);
        }
        let part = screen_rect(&m, colour, rect).unwrap().expect("one fill");
        assert_eq!(part.items.len(), 1);
        let item = &part.items[0];
        assert_eq!(item.kind, frame_scene::OverlayKind::Fill);
        assert_eq!(item.material.blend, OverlayBlend::ALPHA);
        let v = part.vertices_of(item);
        assert_eq!((v[0].position, v[2].position), ([320.0, 240.0], [640.0, 480.0]));
        assert!(item.whole_view, "the rectangle covers the whole window: it draws at the full view under any fit");
        // A rectangle inside the window is laid out like other art.
        m.put_u16(rect + 6, 300);
        assert!(!screen_rect(&m, colour, rect).unwrap().expect("one fill").items[0].whole_view);
        // An empty rectangle draws nothing.
        m.put_u16(rect + 6, 0);
        assert!(screen_rect(&m, colour, rect).unwrap().is_none());
    }

    /// Each segment is a pixel-wide rectangle covering both end pixels.
    #[test]
    fn each_segment_is_one_pixel_across() {
        let points = [[20, 10], [20, 50], [80, 50], [80, 10], [20, 10]];
        assert_eq!(
            strokes(&points).unwrap(),
            [[20.0, 10.0, 21.0, 51.0], [20.0, 50.0, 81.0, 51.0], [80.0, 10.0, 81.0, 51.0], [20.0, 10.0, 81.0, 11.0]],
        );
        assert_eq!(strokes(&[[0, 0], [5, 5], [5, 5], [5, 5], [5, 5]]), Err([[0, 0], [5, 5]]));
    }
}
