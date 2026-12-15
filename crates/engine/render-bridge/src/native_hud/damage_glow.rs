//! The directional damage glow in the HUD pass
//! (docs/engine/native-render/ui/native-hud-overlay.md, "The damage glow"):
//! for a HUD whose walked definitions hold the glow's marker
//! (`hud_kit_core::damage_glow::SPECIAL`), the user's recent hits
//! (`sim_objects::recent_hits`), each with its damage effect's directional
//! flash (the `jpt!` extension), placed by the side each came from in the
//! view's camera and faded by the game's transition tables, are summed
//! into one overlay of flat cells over the view (`damage_glow::mesh`),
//! which the host places on the HUD pass ([`super::Host::hud_piece`]). The
//! engine names no game: a HUD without the marker draws none.

use frame_scene::{ClipRect, Overlay, OverlayBlend, OverlayMaterial, OverlayVertex};
use guest_layout::Datum;
use guest_layout::memory::GuestMemory;
use scene_extract::hud::{self, damage_glow, walk};
use scene_extract::hud::damage_glow::{Flash, Glow};
use sim_tags::generated::Jpt;

/// The UI's guest frame, as the HUD's quads are drawn on.
const FRAME: [u32; 2] = [640, 480];
/// The render camera record: forward `+0xc`, up `+0x18`.
const CAMERA: u32 = 0x004b_9da0;
/// The transition tables, 1024 bytes per function
/// (`engine::function_eval`, `0x0017ca10`).
const SHAPES: u32 = 0x0046_bd48;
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
/// as `0x0017ca10` reads it, linear between bytes; linear for function 0,
/// one past the eight, or a table that does not read.
pub fn shape(mem: &dyn GuestMemory, fade: u16, t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    if fade == 0 || fade > 7 {
        return t;
    }
    let table = SHAPES + (u32::from(fade) << 10);
    let scaled = t * 1023.0;
    let i = (scaled.floor() as u32).min(1023);
    let frac = scaled - i as f32;
    let byte = |k: u32| mem.u8(table + k.min(1023)).ok().map(|b| f32::from(b) / 255.0);
    match (byte(i), byte(i + 1)) {
        (Some(a), Some(b)) => (a * (1.0 - frac) + b * frac).clamp(0.0, 1.0),
        _ => t,
    }
}

/// A damage effect's flash for a shielded or an unshielded hit; `None`
/// when the effect does not read or has none.
fn flash(mem: &dyn GuestMemory, effect: Datum, shielded: bool) -> Option<Flash> {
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

/// The glows of local user `user`'s live hits, newest first, at most
/// [`damage_glow::SLOTS`], in a view `aspect` wide and 1 high.
pub fn glows(mem: &dyn GuestMemory, user: u32, aspect: f32) -> Vec<Glow> {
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
    let mut out = Vec::new();
    for hit in sim_objects::recent_hits::recent(index, now, within).iter().rev() {
        let Some(f) = flash(mem, hit.effect, hit.shielded) else { continue };
        let age = (now - hit.tick) as f32 * tick_seconds;
        let s = damage_glow::strength(&f, age, |fade, t| shape(mem, fade, t));
        if let Some(g) = Glow::of(&f, s, in_view(hit.from, forward, up), aspect) {
            out.push(g);
        }
        if out.len() == damage_glow::SLOTS {
            break;
        }
    }
    out
}

/// The glow for local user `user` over its view as one overlay on the
/// HUD's frame: `None` when no walked definition holds the marker, or no
/// hit glows.
pub fn overlay(mem: &dyn GuestMemory, user: u32, walks: &[walk::DefinitionWalk]) -> Option<Overlay> {
    if !marked(mem, walks) {
        return None;
    }
    let screen = hud::screen(mem)?;
    let [top, left, bottom, right] = screen.window.map(f32::from);
    let (w, h) = (right - left, bottom - top);
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let glows = glows(mem, user, w / h);
    let cells = damage_glow::mesh([left, top, right, bottom], &glows);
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
}
