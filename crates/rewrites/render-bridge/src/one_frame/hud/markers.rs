//! The teammates' markers over their heads in Rust: `0x00192129`, the
//! marker of one teammate `0x00191fd8`, and its rotated bitmap draw
//! `0x0013e703`, whose screen quad (`0x00052040`) is the scene overlay's
//! quad here. None of the three guest bodies runs.
//!
//! | Guest | Rust |
//! |---|---|
//! | `0x00192129`: not a campaign (`[[0x004e6948] + 8]` not 1) or a cinematic (`0x0013cb40`): nothing | the same |
//! | the players walk (`0x0006b380`): a teammate other than the user's own player, with a unit | the same calls, the same tests ([`teammates`]) |
//! | `0x00191fd8`: the unit's head marker (`0x000caf60`) raised by `[0x0044ae90]`, into the view (`0x00142570`) and the window (`0x00030710`) | the calls ([`marker`]) |
//! | the HUD globals' bitmap 9 (`0x0013e615`), its first image (`0x00137610`), resident (`0x00012360`) | the calls |
//! | the point less the window's corner, the cut by depth | [`cut`] |
//! | `0x0013e703`: four corners about the registration point, scaled and turned, the record (blend mode 7) to `0x00052040` | [`marker_part`]: one quad on the overlay |

use engine::light_constants::Fpu;
use frame_scene::{ClipRect, Combiner, Overlay, OverlayMaterial, OverlayVertex, Program};
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

use crate::native_hud::{self, ui_overlay::bitmaps};

/// The players array (`+0x44` its data); a player is `0x21c` bytes, its
/// unit at `+0x2c`, its team (a byte) at `+0xc0`.
const PLAYERS: u32 = 0x004e_8c24;
const PLAYER_SIZE: u32 = 0x21c;
const PLAYER_UNIT: u32 = 0x2c;
const PLAYER_TEAM: u32 = 0xc0;
/// The game globals: `+8` the mode, 1 a campaign (a co-op partner's
/// marker), 2 multiplayer.
const GAME_GLOBALS: u32 = 0x004e_6948;
/// The view matrix `0x00142570` takes, which `0x00030710` reads in EDI.
const VIEW_MATRIX: u32 = 0x004b_9e14;
/// The projection `0x00030710` takes (its window is `+0x30`).
const PROJECTION: u32 = 0x004b_9da0;
/// The window's top and left (`i16`), as `0x00191fd8` subtracts them.
const WINDOW_TOP: u32 = 0x004b_9dd0;
const WINDOW_LEFT: u32 = 0x004b_9dd2;
/// The depths the cut runs between.
const CUT_NEAR: u32 = 0x004b_9de0;
const CUT_FAR: u32 = 0x004b_9de4;
/// The constants `0x00191fd8` reads.
const HEAD_RAISE: u32 = 0x0044_ae90;
const CUT_SCALE: u32 = 0x0044_5420;
const CUT_FLOOR: u32 = 0x0044_08a4;
const HALF: u32 = 0x0045_dbbc;
const ONE: u32 = 0x0045_dbc0;
const CHANNEL: u32 = 0x0045_dc38;
/// The HUD globals' bitmap the marker is.
const MARKER_BITMAP: u32 = 9;
/// `0x0013e703`'s record's blend mode.
const BLEND_MODE: u32 = 7;

const USER_PLAYER: u32 = 0x0014_de70;
const CINEMATIC: u32 = 0x0013_cb40;
const NEXT_PLAYER: u32 = 0x0006_b380;
const ENEMIES: u32 = 0x0015_e020;
const HEAD: u32 = 0x000c_af60;
const TO_VIEW: u32 = 0x0014_2570;
const TO_WINDOW: u32 = 0x0003_0710;
const HUD_BITMAP: u32 = 0x0013_e615;
const BITMAP_IMAGE: u32 = 0x0013_7610;
const RESIDENT: u32 = 0x0001_2360;

pub(crate) const GUEST_CALLS: &[u32] =
    &[CINEMATIC, NEXT_PLAYER, ENEMIES, HEAD, TO_VIEW, TO_WINDOW, HUD_BITMAP, BITMAP_IMAGE, RESIDENT];

/// Bytes under the entry's stack the markers keep, inside the HUD's
/// reserve ([`super::FRAME`]) and above the record: the players walk's
/// iterator (16 bytes), the head, the view point and the window point.
const ITERATOR_AT: u32 = 0x2f0;
const HEAD_AT: u32 = 0x2e0;
const VIEW_AT: u32 = 0x2d0;
const WINDOW_AT: u32 = 0x2c0;

fn call(target: u32) -> GuestCall {
    GuestCall::new(target).reserve(super::FRAME)
}

/// `fistp` to nearest: out of range or NaN, the integer indefinite.
fn fistp(v: f32) -> i32 {
    if v.is_nan() || !(-2_147_483_648.0..2_147_483_648.0).contains(&v) {
        i32::MIN
    } else {
        v.round_ties_even() as i32
    }
}

/// `_ftol2` (`0x00322b0c`): toward zero, out of range the indefinite.
fn ftol(v: f64) -> i64 {
    if v.is_nan() || !(-9.223_372_036_854_776e18..9.223_372_036_854_776e18).contains(&v) {
        i64::MIN
    } else {
        v as i64
    }
}

/// `0x00192129` for `user`: each teammate's marker.
pub(super) async fn teammates(cx: &Cx, user: u32, fpu: Fpu) -> Result<(), EntryError> {
    let own = cx.call(call(USER_PLAYER).ecx(user)).await?.eax;
    let (table, own_record) = cx.read(|m| {
        let table = m.u32(PLAYERS)?;
        let record = record_of(m, table, own)?;
        Ok::<_, MemFault>((table, record))
    })?;
    if cx.read(|m| m.u32(m.u32(GAME_GLOBALS)?.wrapping_add(8)))? != 1 {
        return Ok(());
    }
    if cx.call(call(CINEMATIC)).await?.eax as u8 != 0 {
        return Ok(());
    }
    let iterator = cx.entry().esp.wrapping_sub(ITERATOR_AT);
    cx.write(|m| {
        m.set_u32(iterator + 4, table)?;
        m.set_u32(iterator + 8, u32::MAX)?;
        m.set_u32(iterator + 12, u32::MAX)
    })?;
    while cx.call(call(NEXT_PLAYER).esi(iterator)).await?.eax as u8 != 0 {
        let (engine, other) = cx.read(|m| Ok::<_, MemFault>((m.u32(GAME_GLOBALS)?, m.u32(iterator)?)))?;
        let team = |m: &dyn GuestMemory, record: u32| m.u8(record.wrapping_add(PLAYER_TEAM));
        let enemy = if cx.read(|m| m.u32(engine.wrapping_add(8)))? == 1 {
            cx.read(|m| Ok::<_, MemFault>(team(m, other)? != team(m, own_record)?))?
        } else {
            // `movsx ax` over the engine globals' pointer: its top half stays.
            let word = |b: u8| (engine & 0xffff_0000) | u32::from(b as i8 as i16 as u16);
            let (theirs, ours) = cx.read(|m| Ok::<_, MemFault>((team(m, other)?, team(m, own_record)?)))?;
            cx.call(call(ENEMIES).args([word(theirs), word(ours)])).await?.eax as u8 != 0
        };
        let (datum, unit) = cx.read(|m| Ok::<_, MemFault>((m.u32(iterator + 8)?, m.u32(other.wrapping_add(PLAYER_UNIT))?)))?;
        if datum == own || enemy || unit == u32::MAX {
            continue;
        }
        marker(cx, datum, fpu).await?;
    }
    Ok(())
}

/// A player's record: the array's data plus `0x21c` times its index.
fn record_of(m: &dyn GuestMemory, table: u32, datum: u32) -> Result<u32, MemFault> {
    Ok(m.u32(table.wrapping_add(0x44))?.wrapping_add((datum & 0xffff).wrapping_mul(PLAYER_SIZE)))
}

/// `0x00191fd8`: the marker over player `datum`'s unit.
async fn marker(cx: &Cx, datum: u32, fpu: Fpu) -> Result<(), EntryError> {
    let esp = cx.entry().esp;
    let (head, view, window) = (esp.wrapping_sub(HEAD_AT), esp.wrapping_sub(VIEW_AT), esp.wrapping_sub(WINDOW_AT));
    let unit = cx.read(|m| {
        let record = record_of(m, m.u32(PLAYERS)?, datum)?;
        m.u32(record.wrapping_add(PLAYER_UNIT))
    })?;
    cx.call(call(HEAD).eax(unit).esi(head)).await?;
    cx.write(|m| {
        let z = m.f32(head + 8)? + m.f32(HEAD_RAISE)?;
        m.set_u32(head + 8, z.to_bits())
    })?;
    cx.call(call(TO_VIEW).eax(head).edx(view).args([VIEW_MATRIX])).await?;
    let seen = cx.call(call(TO_WINDOW).eax(view).ecx(0).edx(window).edi(VIEW_MATRIX).args([PROJECTION])).await?.eax as u8;
    if seen == 0 {
        return Ok(());
    }
    let tag = cx.call(call(HUD_BITMAP).ecx(MARKER_BITMAP)).await?.eax;
    // `xor ax, ax` and `xor di, di`: the top halves stay.
    let image = cx
        .call(call(BITMAP_IMAGE).ecx(tag).eax(tag & 0xffff_0000).edi(VIEW_MATRIX & 0xffff_0000))
        .await?
        .eax;
    if cx.call(call(RESIDENT).eax(image).esi(image).xmm2(0)).await?.eax == 0 {
        return Ok(());
    }
    if fpu.x87_control & 0x0c00 != 0 {
        crate::gap::once("hud teammate marker: x87 rounding not to nearest");
        return Ok(());
    }
    cx.write(|m| {
        let point = window_point(m, window)?;
        let uv = cut(m, view)?;
        // `fld1`, `fldz`, `fld1`: unscaled, unturned, opaque.
        let draw = Marker { point, uv, scale: 1.0, angle: 0.0, alpha: 1.0 };
        match marker_part(m, tag, image, &draw) {
            Ok(Some(part)) => native_hud::place_part(m, part, "hud teammate marker"),
            Ok(None) => {}
            Err(why) => {
                crate::gap::once(format_args!("hud teammate marker: {why:?}"));
            }
        }
        Ok::<_, MemFault>(())
    })?;
    Ok(())
}

/// `0x00192064`..`0x00192077`: the window point, `fistp`, less the
/// window's left and top (a word subtracted, the low half kept).
fn window_point(m: &dyn GuestMemory, window: u32) -> Result<[i16; 2], MemFault> {
    let x = fistp(m.f32(window)?).wrapping_sub(m.u32(WINDOW_LEFT)? as i32);
    let y = fistp(m.f32(window + 4)?).wrapping_sub(m.u32(WINDOW_TOP)? as i32);
    Ok([x as i16, y as i16])
}

/// `0x0019207d`..`0x00192117`: the image's coordinates `[u0, u1, v0,
/// v1]`, its top cut by the view depth between the near and far depths.
fn cut(m: &dyn GuestMemory, view: u32) -> Result<[f32; 4], MemFault> {
    let near = m.f32(CUT_NEAR)?;
    let far = m.f32(CUT_FAR)?;
    let one = m.f32(ONE)?;
    let t = (0.0 - m.f32(view + 8)? - near) * m.f32(CUT_SCALE)? / (far - near);
    let left = one - t;
    let floor = m.f32(CUT_FLOOR)?;
    // `comiss floor, left; jbe`, then `comiss left, one; jbe`.
    let left = if floor > left {
        floor
    } else if left > one {
        one
    } else {
        left
    };
    Ok([0.0, one, (one - left) * m.f32(HALF)?, one])
}

/// `0x0013e703`'s arguments: the point (window pixels), the coordinates
/// `[u0, u1, v0, v1]`, the scale, the turn (radians) and the alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Marker {
    pub point: [i16; 2],
    pub uv: [f32; 4],
    pub scale: f32,
    pub angle: f32,
    pub alpha: f32,
}

/// `0x0013e703` drawing `image` of bitmap tag `tag`: the four corners it
/// hands `0x00052040` as the overlay's quad, in the window; `None` when
/// the quads are off.
pub(super) fn marker_part(
    m: &dyn GuestMemory,
    tag: u32,
    image: u32,
    d: &Marker,
) -> Result<Option<Overlay>, bitmaps::Refusal> {
    let Some(screen) = bitmaps::screen_image(m, tag, image, BLEND_MODE)? else {
        return Ok(None);
    };
    let unread = |_| bitmaps::Refusal::Unreadable;
    let channel = m.f32(CHANNEL).map_err(unread)?;
    let half = |at: u32| m.u16(at).map(|v| f32::from(v as i16)).map_err(unread);
    let origin = [half(WINDOW_LEFT)?, half(WINDOW_TOP)?];
    let corners = corners(&screen, d, channel).map(|(position, uv, argb)| {
        let [r, g, b, a] = bitmaps::rgba(argb);
        let [sr, sg, sb] = screen.shade;
        OverlayVertex {
            position: [position[0] + origin[0], position[1] + origin[1]],
            uv,
            color: [r * sr, g * sg, b * sb, a],
        }
    });
    let size = scene_extract::ui::CANVAS;
    let mut part = Overlay::new(size);
    let material = OverlayMaterial {
        program: Program::Fixed(Combiner::Texture),
        texture: screen.texture,
        sampler: screen.sampler,
        blend: screen.blend,
    };
    part.push_quad(material, ClipRect::full(size), corners).map_err(|_| bitmaps::Refusal::State)?;
    Ok(Some(part))
}

/// `0x0013e74d`..`0x0013e84a`: each corner's window position, its
/// coordinates (normalised: a linear image's are texels) and its colour,
/// in the order `0x0013e703` stores them.
fn corners(screen: &bitmaps::ScreenImage, d: &Marker, channel: f32) -> [([f32; 2], [f32; 2], u32); 4] {
    let [w, h] = screen.size.map(f32::from);
    let [rx, ry] = screen.registration.map(f32::from);
    let [px, py] = d.point.map(f32::from);
    // `fsin` and `fcos` of the turn, kept as `f32`.
    let (sin, cos) = (f64::from(d.angle).sin() as f32, f64::from(d.angle).cos() as f32);
    // `fmul` then `_ftol2`: the alpha byte over white.
    let argb = ((ftol(f64::from(d.alpha) * f64::from(channel)) as u32) << 24) | 0x00ff_ffff;
    let [u0, u1, v0, v1] = d.uv;
    [(u0, v0), (u1, v0), (u1, v1), (u0, v1)].map(|(u, v)| {
        let lx = (w * u - rx) * d.scale;
        let ly = (h * v - ry) * d.scale;
        let x = lx * cos + px - ly * sin;
        let y = ly * cos + lx * sin + py;
        let uv = if screen.linear { [u / w, v / h] } else { [u, v] };
        ([x, y], uv, argb)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_scene::{OverlayBlend, OverlayTexture, Sampler};
    use guest_layout::entry::{self, Regs};
    use guest_layout::testing::FakeGuest;

    fn image(size: [i16; 2], registration: [i16; 2], linear: bool) -> bitmaps::ScreenImage {
        bitmaps::ScreenImage {
            texture: OverlayTexture::Bitmap { tag: 0xe001_0002, image: 0 },
            sampler: Sampler { wrap: false, point: false },
            blend: OverlayBlend::ALPHA,
            shade: [1.0; 3],
            size,
            registration,
            linear,
        }
    }

    /// Unturned and unscaled, the image sits with its registration point
    /// on the point, its top cut by the coordinates, the alpha a byte.
    #[test]
    fn the_corners_sit_about_the_registration_point() {
        let d = Marker { point: [100, 50], uv: [0.0, 1.0, 0.25, 1.0], scale: 1.0, angle: 0.0, alpha: 1.0 };
        let c = corners(&image([16, 8], [8, 8], false), &d, 255.0);
        assert_eq!(c.map(|v| v.0), [[92.0, 44.0], [108.0, 44.0], [108.0, 50.0], [92.0, 50.0]]);
        assert_eq!(c.map(|v| v.1), [[0.0, 0.25], [1.0, 0.25], [1.0, 1.0], [0.0, 1.0]]);
        assert!(c.iter().all(|v| v.2 == 0xffff_ffff));
    }

    /// A quarter turn and a scale of 2 turn the offsets about the point;
    /// a linear image's coordinates are over its size; a half alpha
    /// truncates to 127.
    #[test]
    fn the_corners_turn_scale_and_fade() {
        let d = Marker { point: [0, 0], uv: [0.0, 1.0, 0.0, 1.0], scale: 2.0, angle: std::f32::consts::FRAC_PI_2, alpha: 0.5 };
        let c = corners(&image([4, 2], [0, 0], true), &d, 255.0);
        let [x, y] = c[1].0;
        assert!(x.abs() < 1e-5 && (y - 8.0).abs() < 1e-5, "{x} {y}");
        assert_eq!(c[2].1, [0.25, 0.5]);
        assert_eq!(c[0].2 >> 24, 127);
    }

    /// The cut: the depth's place between near and far, clamped to the
    /// floor and one, flipped and halved.
    #[test]
    fn the_cut_follows_the_depth() {
        let mut g = FakeGuest::new();
        g.put_f32(CUT_NEAR, 1.0).put_f32(CUT_FAR, 11.0).put_f32(ONE, 1.0);
        g.put_f32(CUT_SCALE, 1.0).put_f32(CUT_FLOOR, 0.0).put_f32(HALF, 0.5);
        let view = 0x0070_0000;
        g.put_f32(view + 8, -6.0);
        assert_eq!(cut(&g, view).unwrap(), [0.0, 1.0, 0.25, 1.0]);
        g.put_f32(view + 8, -100.0);
        assert_eq!(cut(&g, view).unwrap(), [0.0, 1.0, 0.5, 1.0]);
        g.put_f32(view + 8, 5.0);
        assert_eq!(cut(&g, view).unwrap(), [0.0, 1.0, 0.0, 1.0]);
    }

    #[test]
    fn the_window_point_rounds_and_drops_the_corner() {
        let mut g = FakeGuest::new();
        let at = 0x0070_0000;
        g.put_f32(at, 120.5).put_f32(at + 4, 61.5);
        g.put_u16(WINDOW_TOP, 40).put_u16(WINDOW_LEFT, 20);
        assert_eq!(window_point(&g, at).unwrap(), [100, 22]);
        assert_eq!(fistp(f32::NAN), i32::MIN);
    }

    const STACK: u32 = 0x0080_0000;
    const TABLE: u32 = 0x0060_0000;
    const DATA: u32 = 0x0061_0000;
    const GAME: u32 = 0x0062_0000;

    /// Players 0 (the user's, team 1), 1 (team 1, a unit), 2 (team 2) and
    /// 3 (team 1, no unit): only player 1 has a marker.
    fn players() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(STACK - 0x1000, 0x1000);
        g.put_u32(PLAYERS, TABLE).put_u32(TABLE + 0x44, DATA);
        g.put_u32(GAME_GLOBALS, GAME).put_u32(GAME + 8, 1);
        g.put_f32(HEAD_RAISE, 0.5);
        for (i, (team, unit)) in [(1u8, 0x10u32), (1, 0x11), (2, 0x12), (1, u32::MAX)].into_iter().enumerate() {
            let record = DATA + i as u32 * PLAYER_SIZE;
            g.put_u8(record + PLAYER_TEAM, team).put_u32(record + PLAYER_UNIT, unit);
        }
        g
    }

    fn run(g: FakeGuest, seen: bool) -> Vec<GuestCall> {
        let f = |cx: Cx| -> entry::EntryFuture {
            Box::pin(async move {
                teammates(&cx, 2, Fpu { mxcsr: 0x1f80, x87_control: 0x27f }).await?;
                Ok(entry::Ret::new(0, 0))
            })
        };
        let mut next = 0u32;
        let al = |v: u32| Regs { eax: v, ..Default::default() };
        let run = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, |c, m| match c.target {
            USER_PLAYER => al(0x0007_0000),
            NEXT_PLAYER => {
                let it = c.esi.unwrap();
                if next == 4 {
                    return al(0);
                }
                m.set_u32(it, DATA + next * PLAYER_SIZE).unwrap();
                m.set_u32(it + 8, 0x0007_0000 + next).unwrap();
                next += 1;
                al(1)
            }
            TO_WINDOW => al(u32::from(seen)),
            _ => al(0),
        });
        assert!(run.result.is_ok());
        run.calls
    }

    #[test]
    fn only_a_teammate_with_a_unit_has_a_marker() {
        let calls = run(players(), false);
        let heads: Vec<_> = calls.iter().filter(|c| c.target == HEAD).map(|c| c.eax).collect();
        assert_eq!(heads, [Some(0x11)]);
        assert_eq!(calls.iter().filter(|c| c.target == NEXT_PLAYER).count(), 5);
        assert!(!calls.iter().any(|c| c.target == ENEMIES));
        assert!(calls.iter().all(|c| c.reserve == super::super::FRAME));
        let window = calls.iter().find(|c| c.target == TO_WINDOW).unwrap();
        assert_eq!((window.edi, window.ecx, window.args.clone()), (Some(VIEW_MATRIX), Some(0), vec![PROJECTION]));
        // Off screen: no bitmap is looked up.
        assert!(!calls.iter().any(|c| c.target == HUD_BITMAP));
    }

    /// Multiplayer, nothing at all; a non-resident image draws nothing.
    #[test]
    fn multiplayer_has_no_markers_and_a_cold_image_draws_none() {
        let mut g = players();
        g.put_u32(GAME + 8, 2);
        let calls = run(g, true);
        assert_eq!(calls.iter().map(|c| c.target).collect::<Vec<_>>(), [USER_PLAYER]);
        let calls = run(players(), true);
        let t: Vec<_> = calls.iter().map(|c| c.target).skip_while(|&t| t != HEAD).take(6).collect();
        assert_eq!(t, [HEAD, TO_VIEW, TO_WINDOW, HUD_BITMAP, BITMAP_IMAGE, RESIDENT]);
    }
}
