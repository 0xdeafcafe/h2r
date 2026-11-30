//! The motion sensor in Rust (docs/rewrites/native-render/ui/native-hud-overlay.md, "The
//! motion sensor in Rust"): the HUD render's call of `HUD_SENSOR_DRAW`
//! (`0x001a2823`) is Rust's. [`plan`] works out the point the render gives
//! it and every draw the call asks for (`engine::hud_sensor`): the blips
//! of the ring's ten frames, each as the quad its draw `0x00254490` makes
//! (`engine::hud_sensor::blip_draw`), and the composite's centre and value.
//! The host draws them ([`super::Host::motion_sensor`]) from [`overlay`]:
//! the setup's target `0x1d` (`0x00254200`) as an offscreen of the HUD's
//! list, the blips and the composite's filter and mask passes drawn into
//! it, and its final pass sampling it onto the HUD. The guest's body, its
//! blip draws and its composite never run.

use engine::hud_sensor::{self, Blip, BlipDraw, BlipRefusal};
use engine::ui_backdrop;
use frame_scene::{Overlay, OverlayTexture, OverlayVertex};
use native_render::hud_sensor::{Pass, Sensor};
use guest_layout::memory::{GuestMemory, MemFault};

/// The return address of `0x001a2197`'s call of `HUD_SENSOR_BLIP`: the
/// caller `blip_draw`'s frame names.
pub const BLIP_RETURN: u32 = 0x001a_2219;

/// Bytes under the hook's stack pointer where [`plan`] builds a blip's
/// call frame (free stack).
pub const SCRATCH: u32 = 0x100;
/// A blip's frame: the return address and the five arguments, then the
/// position the first argument points at.
const POSITION: u32 = 0x20;

/// One call of `HUD_SENSOR_DRAW` that draws.
#[derive(Clone, Debug, PartialEq)]
pub struct Draw {
    /// The local user.
    pub user: u32,
    /// The point the call was given.
    pub point: [i16; 2],
    /// The point plus the window's corner, as the composite's first
    /// argument holds it (floats as bits).
    pub centre: [u32; 2],
    /// The composite's second argument (a float as bits).
    pub value: u32,
    /// The blip draws, in order, each as its body makes it.
    pub blips: Vec<BlipDraw>,
    /// MXCSR after the last blip's body: the composite's start.
    pub mxcsr: u32,
}

/// Why the call is not worked out.
#[derive(Debug, PartialEq, Eq)]
pub enum Why {
    /// The point, the ring or the camera did not read, or an SSE
    /// exception is unmasked.
    Read(String),
    /// A blip's bitmap is missing or not resident: its body asks the
    /// texture cache.
    Bitmap,
    /// Guest memory refused the blip's frame.
    Frame,
}

impl std::fmt::Display for Why {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Why::Read(what) => write!(f, "{what}"),
            Why::Bitmap => write!(f, "a blip's bitmap is not resident"),
            Why::Frame => write!(f, "a blip's frame does not write"),
        }
    }
}

/// A blip's call frame as `0x001a2197` leaves it for `HUD_SENSOR_BLIP`
/// (`fn(position, shade, size, colour, pulse) ret 20`), written at `at`:
/// the return, the five arguments, and the position they point at. `at`
/// is the stack pointer to read the call with ([`hud_sensor::blip_draw`]).
fn put_blip(mem: &mut dyn GuestMemory, at: u32, blip: &Blip) -> Result<(), MemFault> {
    let position = at.wrapping_add(POSITION);
    for (i, word) in [BLIP_RETURN, position, blip.shade, blip.size, blip.colour, u32::from(blip.pulse)].into_iter().enumerate() {
        mem.set_u32(at.wrapping_add(4 * i as u32), word)?;
    }
    mem.set_u32(position, blip.position[0])?;
    mem.set_u32(position.wrapping_add(4), blip.position[1])
}

/// What `HUD_SENSOR_DRAW` draws for local user `user` given the point at
/// `at` (EAX), under the caller's MXCSR and x87 control word, with
/// `scratch` free stack for the blips' frames. `None`: the camera draws no
/// sensor.
pub fn plan(mem: &mut dyn GuestMemory, scratch: u32, mxcsr: u32, control: u16, user: u32, at: u32) -> Result<Option<Draw>, Why> {
    let unread = |_: MemFault| Why::Read("its point does not read".into());
    let point = [mem.u16(at).map_err(unread)? as i16, mem.u16(at.wrapping_add(2)).map_err(unread)? as i16];
    let Some(sensor) = hud_sensor::draw(&*mem, mxcsr, control, user, point).map_err(|e| Why::Read(format!("{e:?}")))? else {
        return Ok(None);
    };
    // Each blip's body starts with the MXCSR the one before it left.
    let mut mxcsr = mxcsr;
    let mut blips = Vec::with_capacity(sensor.blips.len());
    for blip in &sensor.blips {
        put_blip(mem, scratch, blip).map_err(|_| Why::Frame)?;
        let draw = hud_sensor::blip_draw(&*mem, scratch, mxcsr).map_err(|why| match why {
            BlipRefusal::Bitmap => Why::Bitmap,
            BlipRefusal::Unread => Why::Read("a blip's bitmap does not read".into()),
        })?;
        mxcsr = draw.mxcsr;
        blips.push(draw);
    }
    Ok(Some(Draw { user, point, centre: sensor.centre, value: sensor.value, blips, mxcsr }))
}

/// The user the HUD draws for: what `0x0013927e` and `0x001392a9` take.
pub const HUD_USER: u32 = 0x004b_9ed8;
/// The HUD colour triples `0x0013927e` returns: human, Elite (`0x0022acb4`).
pub const HUD_COLOUR: [u32; 2] = [0x0046_8c84, 0x0046_8c94];
/// `0x001392a9`: the four local users' HUD values, else 1.
pub const PLAYER_VALUES: u32 = 0x004e_69c0;
pub const ONE: u32 = 0x0045_dbc0;
/// The value's scale to a byte (`0x00254fd1`).
pub const PACK: u32 = 0x0045_dc38;
/// The local player count (`0x0025505d`): past 1 the composite takes the
/// split screen's half extent, the first.
pub const LOCAL_PLAYERS: u32 = 0x004b_a04c;
pub const HALF_EXTENT: [u32; 2] = [0x0045_e42c, 0x0045_e3b0];
/// The interface's filter and mask bitmaps (`0x00254912`, `0x00254947`).
pub const FILTER_BITMAP: u32 = 0x3c;
pub const MASK_BITMAP: u32 = 0x44;

/// A fan's corners as the overlay takes them: register 0 the position,
/// 1 the texture coordinate, 5 the colour (`colour` when the fan pushes
/// none: the register keeps the last draw's).
fn corners<const N: usize>(fan: &ui_backdrop::Fan<N>, colour: [f32; 4]) -> Result<[OverlayVertex; 4], Why> {
    let mut out = [OverlayVertex::default(); 4];
    for (vertex, registers) in out.iter_mut().zip(fan) {
        let get = |r: u8| registers.iter().find(|(reg, _)| *reg == r).map(|(_, v)| *v);
        let position = get(0).ok_or_else(|| Why::Read("a fan has no position".into()))?;
        let uv = get(1).ok_or_else(|| Why::Read("a fan has no texture coordinate".into()))?;
        *vertex = OverlayVertex { position: [position[0], position[1]], uv: [uv[0], uv[1]], color: get(5).unwrap_or(colour) };
    }
    Ok(out)
}

fn bitmap(mem: &dyn GuestMemory, field: u32) -> Result<OverlayTexture, Why> {
    match hud_sensor::interface_bitmap(mem, field) {
        Ok((tag, _)) => Ok(OverlayTexture::Bitmap { tag, image: 0 }),
        Err(BlipRefusal::Bitmap) => Err(Why::Bitmap),
        Err(BlipRefusal::Unread) => Err(Why::Read("the composite's bitmap does not read".into())),
    }
}

/// `0x001392a9` for `user` scaled to a byte as `0x00254fbd`..`0x00254fdc`
/// make it: the x87 product, which `_ftol` (`0x00322b0c`) truncates, its
/// low byte.
pub fn hud_alpha(mem: &dyn GuestMemory, user: u32) -> Result<u8, Why> {
    let unread = |_| Why::Read("the HUD value does not read".into());
    let value = if user < 4 { mem.f32(PLAYER_VALUES + 4 * user).map_err(unread)? } else { mem.f32(ONE).map_err(unread)? };
    let product = f64::from(value) * f64::from(mem.f32(PACK).map_err(unread)?);
    let whole = if product.is_finite() && product.abs() < 9.0e18 { product.trunc() as i64 } else { i64::MIN };
    Ok(whole as u8)
}

/// The passes of sensor `draw` as the guest's setup, blips and composite
/// make them (`native_render::hud_sensor::Sensor`): the blips' quads, the
/// filter pass in the HUD user's colour (`0x0013927e`) with the draw's
/// value, the mask pass, and the final pass about the centre.
pub fn passes(mem: &dyn GuestMemory, draw: &Draw) -> Result<Sensor, Why> {
    // The HUD user's state is the player's, the sim's.
    crate::sim_view::with_sim_owned(mem, |mem| passes_over(mem, draw))
}

fn passes_over(mem: &dyn GuestMemory, draw: &Draw) -> Result<Sensor, Why> {
    let unread = |what: &str| Why::Read(format!("the composite's {what} does not read"));
    let blips = draw
        .blips
        .iter()
        .map(|blip| {
            Ok(Pass { texture: OverlayTexture::Bitmap { tag: blip.bitmap, image: 0 }, corners: corners(&blip.vertices, [1.0; 4])? })
        })
        .collect::<Result<Vec<_>, Why>>()?;
    let user = mem.u32(HUD_USER).map_err(|_| unread("user"))?;
    let elite = scene_extract::hud::user_state(mem, user).ok_or_else(|| unread("user's state"))?;
    let mut mxcsr = draw.mxcsr;
    let wash = ui_backdrop::wash(mem, draw.value, HUD_COLOUR[usize::from(elite)], &mut mxcsr).ok_or_else(|| unread("filter pass"))?;
    let filter = Pass { texture: bitmap(mem, FILTER_BITMAP)?, corners: corners(&wash, [1.0; 4])? };
    let tint = ui_backdrop::tint(mem).ok_or_else(|| unread("mask pass"))?;
    let tint_colour = tint[0][0].1;
    let mask = Pass { texture: bitmap(mem, MASK_BITMAP)?, corners: corners(&tint, tint_colour)? };
    let players = mem.i32(LOCAL_PLAYERS).map_err(|_| unread("player count"))?;
    let half = mem.u32(HALF_EXTENT[usize::from(players <= 1)]).map_err(|_| unread("half extent"))?;
    let fan = ui_backdrop::composite(draw.centre, half, &mut mxcsr).ok_or_else(|| unread("final pass"))?;
    Ok(Sensor { blips, filter, mask, composite: corners(&fan, tint_colour)?, alpha: hud_alpha(mem, user)? })
}

/// The sensor `draw` as the HUD's list (`native_render::hud_sensor::list`).
pub fn overlay(mem: &dyn GuestMemory, draw: &Draw) -> Result<Overlay, Why> {
    let sensor = passes(mem, draw)?;
    native_render::hud_sensor::list(&sensor).map_err(|e| Why::Read(format!("the overlay refused the sensor ({e:?})")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const FRAME: u32 = 0x0070_0000;

    fn blip() -> Blip {
        Blip { position: [10.0f32.to_bits(), 20.0f32.to_bits()], shade: 0.5f32.to_bits(), size: 4.0f32.to_bits(), colour: 0x0044_5320 + 12, pulse: true }
    }

    #[test]
    fn a_blips_frame_is_the_call_0x001a2197_makes() {
        let mut m = FakeGuest::new();
        m.put(FRAME, &[0u8; 0x40]);
        put_blip(&mut m, FRAME, &blip()).unwrap();
        let b = blip();
        // The return, then the five arguments in the order the point declares.
        assert_eq!(m.u32(FRAME).unwrap(), BLIP_RETURN);
        let position = m.u32(FRAME + 4).unwrap();
        assert_eq!([m.u32(FRAME + 8).unwrap(), m.u32(FRAME + 12).unwrap(), m.u32(FRAME + 16).unwrap()], [b.shade, b.size, b.colour]);
        assert_eq!(m.u32(FRAME + 20).unwrap() as u8, 1);
        // The first argument points at the position's two floats, clear of the frame.
        assert!(position >= FRAME + 24);
        assert_eq!([m.u32(position).unwrap(), m.u32(position + 4).unwrap()], b.position);
        // A blip that does not pulse passes 0.
        put_blip(&mut m, FRAME, &Blip { pulse: false, ..b }).unwrap();
        assert_eq!(m.u32(FRAME + 20).unwrap(), 0);
    }

    #[test]
    fn the_frames_arguments_read_back_as_the_blips() {
        let mut m = FakeGuest::new();
        m.put(FRAME, &[0u8; 0x40]);
        put_blip(&mut m, FRAME, &blip()).unwrap();
        let arg = |n: u32| m.u32(FRAME + 4 + 4 * n).unwrap();
        let at = arg(0);
        let read = Blip {
            position: [m.u32(at).unwrap(), m.u32(at + 4).unwrap()],
            shade: arg(1),
            size: arg(2),
            colour: arg(3),
            pulse: arg(4) as u8 != 0,
        };
        assert_eq!(read, blip());
    }

    #[test]
    fn a_call_that_does_not_read_is_named_and_not_drawn() {
        // No point at EAX.
        let mut m = FakeGuest::new();
        let why = plan(&mut m, FRAME, 0x1f80, 0x027f, 0, 0x0060_0000).unwrap_err();
        assert!(matches!(&why, Why::Read(what) if what.contains("point")), "{why}");
        // A point, but no camera or ring behind it.
        let mut m = FakeGuest::new();
        m.put_u16(0x0060_0000, 73).put_u16(0x0060_0002, 414);
        assert!(matches!(plan(&mut m, FRAME, 0x1f80, 0x027f, 0, 0x0060_0000), Err(Why::Read(_))));
    }

    #[test]
    fn the_causes_read_as_what_they_are() {
        assert_eq!(Why::Bitmap.to_string(), "a blip's bitmap is not resident");
        assert_eq!(Why::Frame.to_string(), "a blip's frame does not write");
    }
}
