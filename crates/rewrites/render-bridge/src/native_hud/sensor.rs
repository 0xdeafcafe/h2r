//! The motion sensor in Rust (docs/graphics/native-hud-overlay.md, "The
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
use frame_scene::{ClipRect, Overlay, OverlayBlend, OverlayItem, OverlayMaterial, OverlayTexture, OverlayVertex, Program, Sampler};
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

/// The setup's target (`0x00254200`, `0x00014bc0(0x1d)`), as the offscreen
/// the HUD's list names it by.
pub const TARGET: u32 = 0x1d;
/// The target's texels: the extent of the composite's fans over it (the
/// `64.0` immediates at `0x00254d8a`..`0x00254ece`).
pub const TARGET_SIZE: [u32; 2] = [64, 64];
/// The UI's guest frame the composite lands in, as the HUD's quads.
const FRAME: [u32; 2] = [640, 480];

/// The user the HUD draws for: what `0x0013927e` and `0x001392a9` take.
pub const HUD_USER: u32 = 0x004b_9ed8;
/// The HUD colour triples `0x0013927e` returns: human, Elite (`0x0022acb4`).
pub const HUD_COLOUR: [u32; 2] = [0x0046_8c84, 0x0046_8c94];
/// `0x001392a9`: the four local users' HUD values, else 1.
const PLAYER_VALUES: u32 = 0x004e_69c0;
const ONE: u32 = 0x0045_dbc0;
/// The value's scale to a byte (`0x00254fd1`).
const PACK: u32 = 0x0045_dc38;
/// The local player count (`0x0025505d`): past 1 the composite takes the
/// split screen's half extent.
const LOCAL_PLAYERS: u32 = 0x004b_a04c;
const HALF_EXTENT: [u32; 2] = [0x0045_e42c, 0x0045_e3b0];

/// The PSDEF words `0x00015180` is given (`0x00484f68`, 60 words): the
/// block zeroed, `set`'s words written, one combiner stage over one
/// texture (`[0x0048503c]`, `[0x00485040]`).
fn psdef(set: &[(usize, u32)]) -> Box<[u32]> {
    let mut w = [0u32; super::fade::PSDEF_WORDS];
    for &(i, v) in set {
        w[i] = v;
    }
    w[53] = 1;
    w[54] = 1;
    Box::new(w)
}

/// The blips' words (`0x00254455`..`0x00254485`): the final combiner
/// `t0 * v0`, no alpha.
fn blip_words() -> Box<[u32]> {
    psdef(&[(8, 0x0804_0000)])
}

/// The filter pass's words (`0x00254b1b`..`0x00254b71`): stage 0 `t0 * v0`
/// in colour and alpha into `r0`, the final combiner `r0`.
fn filter_words() -> Box<[u32]> {
    psdef(&[(34, 0x0804_0000), (45, 0xc0), (0, 0x1814_0000), (26, 0xc0), (8, 0xc), (9, 0x1c00)])
}

/// The mask pass's words (`0x00254de9`..`0x00254e1c`): the final combiner
/// `t0`.
fn mask_words() -> Box<[u32]> {
    psdef(&[(8, 0x8), (9, 0x1800)])
}

/// The final pass's words (`0x00254fde`..`0x00255058`): stage 0 `t0 * c0`
/// in colour and alpha into `t0`, `c0` the HUD value's byte in all four
/// channels, the final combiner `t0`.
fn composite_words(alpha: u8) -> Box<[u32]> {
    let splat = u32::from_le_bytes([alpha; 4]);
    psdef(&[
        (10, splat),
        (34, 0x0801_0000),
        (45, 0x80),
        (0, 0x1811_0000),
        (26, 0x80),
        (43, 0xff00_ff00),
        (8, 0x8),
        (9, 0x1800),
    ])
}

/// D3D's ZERO, ONE, SRCALPHA and INVSRCALPHA, and ADD.
const ZERO: u32 = 0;
const ONE_FACTOR: u32 = 1;
const SRC_ALPHA: u32 = 0x302;
const INV_SRC_ALPHA: u32 = 0x303;
const ADD: u32 = 0x8006;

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

/// One stage over `texture`, by `words`, blended `blend`, colour channels
/// written (`0x10101`), as `0x00015180` and the state words set it.
fn pass(
    list: &mut Overlay,
    texture: OverlayTexture,
    words: Box<[u32]>,
    blend: (u32, u32),
    corners: [OverlayVertex; 4],
) -> Result<(), Why> {
    let material = OverlayMaterial {
        program: Program::Shader { tag: 0 },
        texture,
        // Linear, clamped: the stage's address mode is the border
        // (`[0x00404dd0]` 4) only for the filter pass, whose corners stay
        // inside the bitmap for a value up to 1 and whose edge the mask
        // pass clears.
        sampler: Sampler { wrap: false, point: false },
        blend: OverlayBlend::On { source: blend.0, dest: blend.1, equation: ADD },
    };
    let clip = ClipRect::full(list.size);
    let n = list.push_quad(material, clip, corners).map_err(|e| Why::Read(format!("an overlay quad is refused ({e:?})")))?;
    let item = &mut list.items[n as usize];
    item.shader_words = Some(words);
    item.shader_stages = [Some(texture), None, None, None];
    item.color_write = OverlayItem::RGB_WRITE;
    Ok(())
}

fn bitmap(mem: &dyn GuestMemory, field: u32) -> Result<OverlayTexture, Why> {
    match hud_sensor::interface_bitmap(mem, field) {
        Ok((tag, _)) => Ok(OverlayTexture::Bitmap { tag, image: 0 }),
        Err(BlipRefusal::Bitmap) => Err(Why::Bitmap),
        Err(BlipRefusal::Unread) => Err(Why::Read("the composite's bitmap does not read".into())),
    }
}

/// `0x001392a9` for `user` scaled to a byte as `0x00254fbd`..`0x00254fdc`
/// make it: the x87 product `_ftol` (`0x00322b0c`) truncates, its low byte.
fn hud_alpha(mem: &dyn GuestMemory, user: u32) -> Result<u8, Why> {
    let unread = |_| Why::Read("the HUD value does not read".into());
    let value = if user < 4 { mem.f32(PLAYER_VALUES + 4 * user).map_err(unread)? } else { mem.f32(ONE).map_err(unread)? };
    let product = f64::from(value) * f64::from(mem.f32(PACK).map_err(unread)?);
    let whole = if product.is_finite() && product.abs() < 9.0e18 { product.trunc() as i64 } else { i64::MIN };
    Ok(whole as u8)
}

/// The sensor `draw` as the HUD's list: target [`TARGET`] cleared to zero
/// (`0x00015720`, `0x003f9fc0`), the blips added into it (ONE, ONE), the
/// filter pass of the interface's `+0x3c` bitmap in the HUD colour over
/// them (ONE, SRCALPHA) and the mask pass of its `+0x44` bitmap (ZERO,
/// SRCALPHA), every pass writing colour only; then the target composited
/// over the HUD about the sensor's centre (ONE, INVSRCALPHA), scaled by
/// the HUD value (docs/graphics/native-hud-overlay.md, "The motion sensor
/// in Rust").
pub fn overlay(mem: &dyn GuestMemory, draw: &Draw) -> Result<Overlay, Why> {
    let unread = |what: &str| Why::Read(format!("the composite's {what} does not read"));
    let mut target = Overlay::new(TARGET_SIZE);
    for blip in &draw.blips {
        let texture = OverlayTexture::Bitmap { tag: blip.bitmap, image: 0 };
        pass(&mut target, texture, blip_words(), (ONE_FACTOR, ONE_FACTOR), corners(&blip.vertices, [1.0; 4])?)?;
    }
    // `0x00254b76`: the HUD colour of the HUD's user.
    let user = mem.u32(HUD_USER).map_err(|_| unread("user"))?;
    let elite = scene_extract::hud::user_state(mem, user).ok_or_else(|| unread("user's state"))?;
    let rgb = HUD_COLOUR[usize::from(elite)];
    let mut mxcsr = draw.mxcsr;
    let wash = ui_backdrop::wash(mem, draw.value, rgb, &mut mxcsr).ok_or_else(|| unread("filter pass"))?;
    pass(&mut target, bitmap(mem, 0x3c)?, filter_words(), (ONE_FACTOR, SRC_ALPHA), corners(&wash, [1.0; 4])?)?;
    let tint = ui_backdrop::tint(mem).ok_or_else(|| unread("mask pass"))?;
    let tint_colour = tint[0][0].1;
    pass(&mut target, bitmap(mem, 0x44)?, mask_words(), (ZERO, SRC_ALPHA), corners(&tint, tint_colour)?)?;

    let mut list = Overlay::new(FRAME);
    list.push_offscreen(TARGET, [0.0; 4], target).map_err(|e| Why::Read(format!("the target is refused ({e:?})")))?;
    let players = mem.i32(LOCAL_PLAYERS).map_err(|_| unread("player count"))?;
    let half = mem.u32(HALF_EXTENT[usize::from(players <= 1)]).map_err(|_| unread("half extent"))?;
    let fan = ui_backdrop::composite(draw.centre, half, &mut mxcsr).ok_or_else(|| unread("final pass"))?;
    let alpha = hud_alpha(mem, user)?;
    pass(&mut list, OverlayTexture::Offscreen { target: TARGET }, composite_words(alpha), (ONE_FACTOR, INV_SRC_ALPHA), corners(&fan, tint_colour)?)?;
    Ok(list)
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
