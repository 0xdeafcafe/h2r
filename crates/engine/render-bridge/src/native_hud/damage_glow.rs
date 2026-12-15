//! The directional damage glow in the HUD pass
//! (docs/engine/native-render/ui/native-hud-overlay.md, "The damage glow"):
//! for a HUD whose walked definitions hold the glow's marker
//! (`hud_kit_core::damage_glow::SPECIAL`), the user's recent hits
//! (`sim_objects::recent_hits`), each with its damage effect's directional
//! flash (the `jpt!` extension) or, for an effect with none, the default
//! the HUD's game registered (`damage_glow::default_for`), placed by the
//! side each came from in the view's camera and faded by the game's
//! transition tables, are summed into one overlay of flat cells over the
//! view (`damage_glow::mesh`), which the host places on the HUD pass
//! ([`super::Host::hud_piece`]). The engine names no game: a HUD without
//! the marker draws none.
//!
//! What each frame drew is kept per user ([`drawn`]) for the agent read
//! `hud.damage`, beside the live hits ([`lit`]).

use std::sync::Mutex;

use frame_scene::{ClipRect, Overlay, OverlayBlend, OverlayMaterial, OverlayVertex};
use guest_layout::Datum;
use guest_layout::memory::GuestMemory;
use scene_extract::hud::{self, damage_glow, walk};
use scene_extract::hud::damage_glow::{Flash, Glow};
use sim_objects::recent_hits::Hit;
use sim_tags::generated::Jpt;

/// The UI's guest frame, as the HUD's quads are drawn on.
const FRAME: [u32; 2] = [640, 480];
/// The render camera record: forward `+0xc`, up `+0x18`.
const CAMERA: u32 = 0x004b_9da0;
/// The transition tables (`engine::sim_objects::damage_flash::SHAPES`).
#[cfg(test)]
const SHAPES: u32 = engine::sim_objects::damage_flash::SHAPES;
/// The longest a hit is looked for, seconds: past every flash's duration.
const LONGEST: f32 = 4.0;
/// A bitmap widget's special type.
const SPECIAL_AT: usize = 0x60;

/// Whether any definition the record walks holds the glow's marker.
pub fn marked(mem: &dyn GuestMemory, walks: &[walk::DefinitionWalk]) -> bool {
    walks.iter().any(|w| {
        hud::blocks(mem, w.datum).is_some_and(|b| {
            b.bitmaps.1.chunks_exact(walk::BITMAP_SIZE).any(|x| u16::from_le_bytes([x[SPECIAL_AT], x[SPECIAL_AT + 1]]) == damage_glow::SPECIAL)
        })
    })
}

/// The game's transition function `fade` at `t` (0 to 1), from its table
/// as `0x0017ca10` reads it (`engine::sim_objects::damage_flash::shape`).
pub fn shape(mem: &dyn GuestMemory, fade: u16, t: f32) -> f32 {
    engine::sim_objects::damage_flash::shape(mem, fade, t)
}

/// Where a hit's flash came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The damage effect's own directional flash (its `jpt!` extension).
    Effect,
    /// The default the HUD's game registered, by its name.
    Default(&'static str),
}

/// A damage effect's own flash for a shielded or an unshielded hit;
/// `None` when the effect does not read or has none.
fn effect_flash(mem: &dyn GuestMemory, effect: Datum, shielded: bool) -> Option<Flash> {
    let j = sim_bridge::tag_store::record_in::<Jpt>(mem, effect)?;
    let k = usize::from(!shielded);
    let f = Flash {
        duration: j.h3_directional_flash_duration[k],
        fade: if shielded { j.h3_directional_flash_fade_shielded } else { j.h3_directional_flash_fade_unshielded },
        size: j.h3_directional_flash_size,
        inner: j.h3_directional_flash_inner_scale,
        outer: j.h3_directional_flash_outer_scale,
        colour: if shielded { j.h3_directional_flash_shielded_color } else { j.h3_directional_flash_unshielded_color },
    };
    (f.duration > 0.0).then_some(f)
}

/// The flash a hit by `effect` draws: the effect's own, else the HUD's
/// game's default (`damage_glow::default_for` the marker); `None` when
/// neither answers.
pub fn flash_of(mem: &dyn GuestMemory, effect: Datum, shielded: bool) -> Option<(Source, Flash)> {
    if let Some(f) = effect_flash(mem, effect, shielded) {
        return Some((Source::Effect, f));
    }
    damage_glow::default_for(damage_glow::SPECIAL, shielded).map(|(name, f)| (Source::Default(name), f))
}

fn v3(mem: &dyn GuestMemory, at: u32) -> Option<[f32; 3]> {
    Some([mem.f32(at).ok()?, mem.f32(at + 4).ok()?, mem.f32(at + 8).ok()?])
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `from` in the camera's axes: right (forward cross up), up, forward.
fn in_view(from: [f32; 3], forward: [f32; 3], up: [f32; 3]) -> [f32; 3] {
    let right = [forward[1] * up[2] - forward[2] * up[1], forward[2] * up[0] - forward[0] * up[2], forward[0] * up[1] - forward[1] * up[0]];
    [dot(from, right), dot(from, up), dot(from, forward)]
}

/// One live hit as the glow takes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lit {
    pub hit: Hit,
    /// Seconds since it landed.
    pub age: f32,
    /// Where it came from in the camera's axes (right, up, forward).
    pub view: [f32; 3],
    /// Its flash and where that came from; `None`: no flash and no
    /// default.
    pub flash: Option<(Source, Flash)>,
    /// [`damage_glow::strength`] now.
    pub strength: f32,
    /// Its slot; `None` once spent or with no flash.
    pub glow: Option<Glow>,
}

/// Local user `user`'s hits of the last few seconds, newest first, each
/// as the glow takes it in a view `aspect` wide and 1 high. Empty with no
/// player, no game time or no camera.
pub fn lit(mem: &dyn GuestMemory, user: u32, aspect: f32) -> Vec<Lit> {
    let read = crate::sim_view::with_sim_owned(mem, |m| {
        let players = m.u32(guest_layout::points::PLAYER_GLOBALS.base).ok().filter(|&p| p != 0)?;
        let index = m.u32(players.checked_add(0xc + 4 * user)?).ok().filter(|&i| i != u32::MAX)?;
        let clock = m.u32(guest_layout::points::GAME_TIME.base).ok().filter(|&c| c != 0)?;
        let tick_seconds = m.f32(clock + 4).ok().filter(|s| *s > 0.0)?;
        let now = m.u32(clock + 8).ok()?;
        Some((index as u16, tick_seconds, now))
    });
    let Some((index, tick_seconds, now)) = read else {
        return Vec::new();
    };
    let (Some(forward), Some(up)) = (v3(mem, CAMERA + 0xc), v3(mem, CAMERA + 0x18)) else {
        return Vec::new();
    };
    let within = (LONGEST / tick_seconds).ceil() as u32;
    sim_objects::recent_hits::recent(index, now, within)
        .iter()
        .rev()
        .map(|hit| {
            let age = (now - hit.tick) as f32 * tick_seconds;
            let view = in_view(hit.from, forward, up);
            let flash = flash_of(mem, hit.effect, hit.shielded);
            let strength = flash.map_or(0.0, |(_, f)| damage_glow::strength(&f, age, |fade, t| shape(mem, fade, t)));
            let glow = flash.and_then(|(_, f)| Glow::of(&f, strength, view, aspect));
            Lit { hit: *hit, age, view, flash, strength, glow }
        })
        .collect()
}

/// The glows of local user `user`'s live hits, newest first, at most
/// [`damage_glow::SLOTS`], in a view `aspect` wide and 1 high.
pub fn glows(mem: &dyn GuestMemory, user: u32, aspect: f32) -> Vec<Glow> {
    lit(mem, user, aspect).into_iter().filter_map(|l| l.glow).take(damage_glow::SLOTS).collect()
}

/// What the HUD draw did for a user's glow on its last frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    /// The game tick of the frame.
    pub tick: u32,
    /// A walked definition held the marker.
    pub marked: bool,
    /// The view, guest pixels: left, top, right, bottom.
    pub window: [f32; 4],
    /// The hits as the draw took them (its camera, its age), newest first.
    pub lit: Vec<Lit>,
    /// The slots drawn, newest first.
    pub glows: Vec<Glow>,
    /// The overlay's cells.
    pub cells: usize,
    /// The host placed the overlay on the HUD pass.
    pub placed: bool,
}

static DRAWN: Mutex<[Option<Drawn>; 4]> = Mutex::new([None, None, None, None]);

fn keep(user: u32, f: impl FnOnce(&mut Drawn)) {
    let mut all = DRAWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(slot) = all.get_mut(user as usize) {
        f(slot.get_or_insert_with(Drawn::default));
    }
}

/// What the HUD draw did for local user `user`'s glow on its last frame;
/// `None` before the first HUD frame.
pub fn drawn(user: u32) -> Option<Drawn> {
    DRAWN.lock().unwrap_or_else(|e| e.into_inner()).get(user as usize).cloned().flatten()
}

/// The host's answer for the overlay [`overlay`] made this frame.
pub fn placed(user: u32, placed: bool) {
    keep(user, |d| d.placed = placed);
}

/// The glow for local user `user` over its view as one overlay on the
/// HUD's frame: `None` when no walked definition holds the marker, or no
/// hit glows. What it made is kept ([`drawn`]).
pub fn overlay(mem: &dyn GuestMemory, user: u32, walks: &[walk::DefinitionWalk]) -> Option<Overlay> {
    let tick = mem.u32(guest_layout::points::GAME_TIME.base).ok().and_then(|c| mem.u32(c.checked_add(8)?).ok()).unwrap_or(0);
    let marked = marked(mem, walks);
    keep(user, |d| *d = Drawn { tick, marked, ..Drawn::default() });
    if !marked {
        return None;
    }
    let screen = hud::screen(mem)?;
    let [top, left, bottom, right] = screen.window.map(f32::from);
    let (w, h) = (right - left, bottom - top);
    keep(user, |d| d.window = [left, top, right, bottom]);
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let lit = lit(mem, user, w / h);
    let glows: Vec<Glow> = lit.iter().filter_map(|l| l.glow).take(damage_glow::SLOTS).collect();
    let cells = damage_glow::mesh([left, top, right, bottom], &glows);
    keep(user, |d| {
        d.lit = lit;
        d.glows = glows.clone();
        d.cells = cells.len();
    });
    if cells.is_empty() {
        return None;
    }
    let mut overlay = Overlay::new(FRAME);
    let material = OverlayMaterial::fill(OverlayBlend::ALPHA);
    for cell in cells {
        let corners = cell.map(|(position, color)| OverlayVertex { position, uv: [0.0; 2], color });
        overlay.push_quad(material, ClipRect::full(FRAME), corners).ok()?;
    }
    Some(overlay)
}

/// A slot's square around its centre in a view `rect` (left, top, right,
/// bottom, pixels), cut to the view: left, top, right, bottom. The glow's
/// peak is at the centre and it reaches the wash at the radius.
pub fn rect(glow: &Glow, rect: [f32; 4]) -> [f32; 4] {
    let [left, top, right, bottom] = rect;
    let h = bottom - top;
    let (cx, cy) = (left + (right - left) * 0.5 + glow.centre[0] * h, top + h * 0.5 + glow.centre[1] * h);
    let r = glow.radius * h;
    [(cx - r).max(left), (cy - r).max(top), (cx + r).min(right), (cy + r).min(bottom)]
}


/// [`rect`] in a view `window` (guest pixels) as the same part of an
/// output `out` the HUD's frame is stretched over: each axis scaled.
pub fn rect_on(glow: &Glow, window: [f32; 4], out: [f32; 4]) -> [f32; 4] {
    let r = rect(glow, window);
    let (sx, sy) = ((out[2] - out[0]) / (window[2] - window[0]), (out[3] - out[1]) / (window[3] - window[1]));
    [out[0] + (r[0] - window[0]) * sx, out[1] + (r[1] - window[1]) * sy, out[0] + (r[2] - window[0]) * sx, out[1] + (r[3] - window[1]) * sy]
}
#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn a_hit_from_the_right_is_on_the_right_and_one_from_below_at_the_bottom() {
        // Facing +x with z up, as Halo's world: +y is to the left.
        let (forward, up) = ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        assert_eq!(in_view([0.0, -1.0, 0.0], forward, up), [1.0, 0.0, 0.0], "-y is the right");
        assert_eq!(in_view([0.0, 0.0, -1.0], forward, up), [0.0, -1.0, 0.0], "down");
        assert_eq!(in_view([-1.0, 0.0, 0.0], forward, up), [0.0, 0.0, -1.0], "behind");
    }

    #[test]
    fn the_transition_reads_the_games_table_and_function_zero_is_linear() {
        let mut m = FakeGuest::new();
        let early = SHAPES + (3 << 10);
        m.put(early, &[0u8; 1024]);
        m.put(early + 511, &[102, 204]);
        assert_eq!(shape(&m, 0, 0.25), 0.25);
        let v = shape(&m, 3, 511.5 / 1023.0);
        assert!((v - 0.6).abs() < 1e-3, "{v}: halfway between 0.4 and 0.8");
        assert_eq!(shape(&m, 9, 0.5), 0.5, "past the eight: linear");
    }

    /// The HUD's 640 by 480 frame stretched over 1280 by 720: a glow at the
    /// right edge, 0.35 of the height, lands at x 944 to 1280, y 108 to 612.
    #[test]
    fn a_drawn_glow_maps_onto_the_output_the_frame_is_stretched_over() {
        let g = Glow { centre: [4.0 / 3.0 / 2.0, 0.0], radius: 0.35, peak: 0.2, wash: 0.025, rgb: [0.9, 0.0, 0.0] };
        let r = rect_on(&g, [0.0, 0.0, 640.0, 480.0], [0.0, 0.0, 1280.0, 720.0]);
        for (got, want) in r.iter().zip([944.0, 108.0, 1280.0, 612.0]) {
            assert!((got - want).abs() < 1e-2, "{r:?}");
        }
    }

    #[test]
    fn a_glow_from_the_right_at_1280_by_720_is_a_square_on_the_right_edge() {
        let g = Glow { centre: [16.0 / 9.0 / 2.0, 0.0], radius: 0.35, peak: 0.2, wash: 0.025, rgb: [0.9, 0.0, 0.0] };
        let r = rect(&g, [0.0, 0.0, 1280.0, 720.0]);
        assert!((r[0] - 1028.0).abs() < 1e-3 && (r[1] - 108.0).abs() < 1e-3, "{r:?}");
        assert!((r[2] - 1280.0).abs() < 1e-3 && (r[3] - 612.0).abs() < 1e-3, "{r:?}");
    }
}
