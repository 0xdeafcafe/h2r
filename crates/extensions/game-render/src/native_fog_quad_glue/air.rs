//! The screen's fog with the plane of the level's own mist taken out
//! (docs/engine/native-render/post/mist.md, "From the fog document").
//!
//! A build writes the whole level's mist as a plane of fog too, which is what
//! Retail draws. While the volume stands in for that plane
//! ([`crate::level_mist::stands_in`]) the screen still has the sky tag's own
//! air to lay, so the pass (`0x00025d50`) is made again over the view's fog
//! block as the builder leaves it for a camera with no plane
//! (`scene_extract::fog_screen::ViewBlock::of_sky`).
//!
//! | The view (`0x00130de0`) | Retail lays | Here |
//! |---|---|---|
//! | 1, 2: no plane | the sky's air, or its tint | the same |
//! | 3: over the mist, or near its top | the plane's share over the whole screen; layer 16 fogs the level by the plane and the air | the air |
//! | 4, 5: down in the mist | the strip with the plane as its first fog or its second, over the sky too | the strip with the air alone, which leaves the sky |
//!
//! In modes 4 and 5 the plane has taken the place of a sky fog with no density,
//! so nothing is lost. A plane that covers all of what is behind it (density 1)
//! can take the place of one that has some: the build writes none so thick.
//!
//! The air leaves the sky as it is. The original draws the sky with the stencil
//! at `0xff` (`0x0002c0b7`), and the pass gives a pixel so marked the tint and not
//! the air. The port's depth words hold no stencil
//! (`native_render::fog_quad`), so the weather plate, which has no depth test
//! that the sky fails, would lay the whole air over it. The strip is asked for
//! instead, with its test on.
use std::collections::HashMap;

use engine::light_constants::Error;
use engine::planar_fog as pf;
use guest_layout::memory::{GuestMemory, MemFault};
use native_render::fog_quad::{FogOtherDraw, FogQuadDraw, Shape};

/// Offsets in the view's fog block (`[0x0048574c]`).
mod at {
    /// Set while the density is below 1.
    pub const THIN: u32 = 0x10;
    /// Set while the density is above 0 and below 1: the strip then lies over
    /// the sky.
    pub const OVER_SKY: u32 = 0x11;
    /// Too little of a fog to show in a byte, and enough that the pass does not
    /// ask the weather plate.
    pub const TRACE: f32 = 1e-6;
    /// The sky's two fogs' densities, each before its start and its full.
    pub const FOG_A: u32 = 0x28;
    pub const FOG_B: u32 = 0x40;
    /// The sky's tint: a colour, then its scalar.
    pub const TINT: u32 = 0x4c;
    pub const COLOUR: u32 = 0x5c;
    pub const DENSITY: u32 = 0x68;
    /// The plane's density, 0 with no plane, and the camera's share in it.
    pub const PLANE: u32 = 0xac;
    pub const PLANE_SHARE: u32 = 0x10c;
}

const fn word(offset: u32) -> u32 {
    pf::global::MODE + offset
}

/// What is laid over the screen.
#[derive(Clone, Debug, PartialEq)]
pub enum Laid {
    Quad(FogQuadDraw),
    /// Its ramp is the caller's to find.
    Other(FogOtherDraw),
}

/// Whether the view has a plane of fog.
pub fn plane(mem: &dyn GuestMemory) -> bool {
    mem.f32(word(at::PLANE)).is_ok_and(|d| d > 0.0)
}

/// The view's fog mode.
pub fn mode(mem: &dyn GuestMemory) -> u32 {
    mem.u32(pf::global::MODE).unwrap_or(0)
}

/// The guest's memory with some of it written over, the guest's own left as
/// it is.
struct Over<'a> {
    under: &'a dyn GuestMemory,
    set: HashMap<u32, u8>,
}

impl GuestMemory for Over<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        self.under.read(addr, buf)?;
        for (i, b) in buf.iter_mut().enumerate() {
            if let Some(&set) = self.set.get(&addr.wrapping_add(i as u32)) {
                *b = set;
            }
        }
        Ok(())
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        for (i, &b) in data.iter().enumerate() {
            self.set.insert(addr.wrapping_add(i as u32), b);
        }
        Ok(())
    }
}

/// `mem` with the plane out of the view's fog block.
fn without_plane(mem: &dyn GuestMemory) -> Result<Over<'_>, MemFault> {
    let mode = mem.u32(pf::global::MODE)?;
    let sky_fog = |taken_in: u32, offset: u32| if mode == taken_in { Ok(0.0) } else { mem.f32(word(offset)) };
    let (fog_a, fog_b) = (sky_fog(4, at::FOG_A)?, sky_fog(5, at::FOG_B)?);
    // The builder writes 1 over the tint's scalar where the whole is thick, so
    // it is not known there: none.
    let scalar = if mem.u8(word(at::THIN))? == 0 { 0.0 } else { mem.f32(word(at::TINT + 12))?.clamp(0.0, 1.0) };
    let mut over = Over { under: mem, set: HashMap::new() };
    for lane in 0..3 {
        let c = mem.f32(word(at::TINT + 4 * lane))?;
        over.set_f32(word(at::COLOUR + 4 * lane), (c * scalar).clamp(0.0, 1.0))?;
    }
    over.set_f32(word(at::DENSITY), scalar)?;
    over.set_u8(word(at::THIN), u8::from(scalar < 1.0))?;
    over.set_u8(word(at::OVER_SKY), 0)?;
    over.set_f32(word(at::FOG_A), fog_a)?;
    over.set_f32(word(at::FOG_B), if fog_a > 0.0 { fog_b.max(at::TRACE) } else { fog_b })?;
    if let Some(taken) = [(4, at::FOG_A), (5, at::FOG_B)].into_iter().find_map(|(m, f)| (m == mode).then_some(f)) {
        over.set_f32(word(taken + 4), 0.0)?;
        over.set_f32(word(taken + 8), 0.0)?;
    }
    over.set_f32(word(at::PLANE), 0.0)?;
    over.set_f32(word(at::PLANE_SHARE), 0.0)?;
    over.set_u8(pf::global::OTHER, 0)?;
    let mode = if fog_a > 0.0 || fog_b > 0.0 { 1 } else { 2 * u32::from(scalar > 0.0) };
    over.set_u32(pf::global::MODE, mode)?;
    Ok(over)
}

fn faulted(_: MemFault) -> &'static str {
    "unread"
}

fn cause(e: Error) -> &'static str {
    match e {
        Error::Simd => "simd",
        Error::X87(_) => "x87",
        _ => "unread",
    }
}

fn floats<const N: usize>(corners: [[u32; N]; 4]) -> [[f32; N]; 4] {
    corners.map(|c| c.map(f32::from_bits))
}

/// What the pass lays over `rect` of the screen for the view with no plane of
/// fog in it: `None` for nothing.
pub fn alone(mem: &dyn GuestMemory, rect: [u32; 4], (mxcsr, x87_control): (u32, u16)) -> Result<Option<Laid>, &'static str> {
    let mut over = without_plane(mem).map_err(faulted)?;
    Ok(match pf::setup(&over).map_err(faulted)? {
        pf::Setup::Skipped | pf::Setup::None => None,
        pf::Setup::Quad => {
            if !pf::draws(&over, mxcsr).map_err(cause)? {
                return Ok(None);
            }
            let q = pf::quad_in(&over, mxcsr, x87_control, rect).map_err(cause)?;
            Some(Laid::Quad(FogQuadDraw::from_fan(q.combiner, floats(q.positions)).map_err(Shape::cause)?))
        }
        pf::Setup::Other => {
            let (q, plate) = match pf::other_in(&mut over, mxcsr, x87_control, rect).map_err(cause)? {
                pf::Other::Plate(q) => (q, true),
                pf::Other::Quad(q) => (q, false),
            };
            let draw = FogOtherDraw::from_fan(q.combiner, floats(q.positions), q.coordinates.map(floats), q.depth_test);
            Some(Laid::Other(FogOtherDraw { plate, ..draw.map_err(Shape::cause)? }))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use scene_extract::fog_screen::{
        self, MXCSR, ScreenFan, ScreenMemory, ScreenView, SkyScreen, SkyTint, ViewBlock, X87_CONTROL, fixture,
    };

    const FP: (u32, u16) = (MXCSR, X87_CONTROL);
    const MIST: [f32; 3] = [0.2, 0.6, 0.4];
    const MIST_DENSITY: f32 = 0.8;

    fn view(tint: Option<SkyTint>) -> ScreenView {
        let air = frame_scene::SkyFog { colour: [0.2, 0.4, 0.6], density: 0.75, start: 10.0, opaque: 200.0 };
        ScreenView { sky: SkyScreen { fog_a: Some(air), fog_b: None, tint }, near: 0.0625, far: 1024.0, size: (640, 480) }
    }

    /// `view` as the builder leaves it with the mist's plane: what
    /// `0x001305d0` and `0x00130de0` write over the sky's words.
    fn with_plane<'a>(image: &'a fog_screen::Image, view: &ScreenView, mode: u32, share: f32) -> ScreenMemory<'a> {
        let mut mem = ScreenMemory::new(image);
        ViewBlock::of_sky(image, &view.sky).write(&mut mem).unwrap();
        view.write(&mut mem).unwrap();
        let density = MIST_DENSITY * share;
        for (lane, c) in MIST.into_iter().enumerate() {
            mem.set_f32(word(at::COLOUR + 4 * lane as u32), c * density).unwrap();
            if mode == 5 {
                mem.set_f32(word(0x34 + 4 * lane as u32), c).unwrap();
            }
        }
        mem.set_f32(word(at::DENSITY), density).unwrap();
        mem.set_u8(word(at::OVER_SKY), u8::from(density > 0.0)).unwrap();
        mem.set_f32(word(at::PLANE), MIST_DENSITY).unwrap();
        mem.set_f32(word(at::PLANE_SHARE), share).unwrap();
        if mode == 5 {
            mem.set_f32(word(at::FOG_B), MIST_DENSITY).unwrap();
            mem.set_f32(word(0x44), 0.0).unwrap();
            mem.set_f32(word(0x48), 25.0).unwrap();
        }
        mem.set_u32(pf::global::MODE, mode).unwrap();
        mem
    }

    /// Over the mist, at its top and down in it, the screen takes what it takes
    /// with no plane at all: the sky's air as a strip that leaves the sky.
    #[test]
    fn the_air_alone_is_the_screens_fog_with_no_plane() {
        let image = fixture::image();
        for tint in [None, Some(SkyTint { colour: [0.2, 0.3, 0.6], scalar: 0.25 })] {
            let view = view(tint);
            let mut clear = ScreenMemory::new(&image);
            ViewBlock::of_sky(&image, &view.sky).write(&mut clear).unwrap();
            view.write(&mut clear).unwrap();
            assert!(!plane(&clear));
            let want = alone(&clear, view.rect(), FP).unwrap();
            let Some(Laid::Other(strip)) = &want else { panic!("the sky's air is a strip: {want:?}") };
            assert!(!strip.plate && strip.depth_test, "it leaves the sky");
            assert_eq!(strip.combiner[11] >> 24, 191, "0.75 of the air on a 255 scale");
            assert_eq!(strip.combiner[19] >> 24, 0, "and none of a second fog");
            for (mode, share) in [(3, 0.0), (3, 0.33), (5, 1.0)] {
                let mem = with_plane(&image, &view, mode, share);
                assert!(plane(&mem));
                assert_eq!(alone(&mem, view.rect(), FP).unwrap(), want, "mode {mode} share {share}");
            }
        }
    }

    /// A sky with no air of its own leaves the screen as it is, and one with a
    /// tint alone lays that.
    #[test]
    fn a_sky_with_no_air_lays_its_tint_or_nothing() {
        let image = fixture::image();
        let bare = |tint| ScreenView { sky: SkyScreen { fog_a: None, fog_b: None, tint }, ..view(None) };
        let nothing = bare(None);
        assert_eq!(alone(&with_plane(&image, &nothing, 3, 0.33), nothing.rect(), FP), Ok(None));
        let tinted = bare(Some(SkyTint { colour: [0.2, 0.3, 0.6], scalar: 0.25 }));
        let (_, fan) = fog_screen::screen_fog(&image, &tinted).unwrap();
        let ScreenFan::Quad { combiner, .. } = fan else { panic!("a tint alone is a quad: {fan:?}") };
        let Ok(Some(Laid::Quad(got))) = alone(&with_plane(&image, &tinted, 3, 0.33), tinted.rect(), FP) else {
            panic!("no quad")
        };
        assert_eq!(got.combiner, combiner);
    }

    /// The guest's own words are read, never written.
    #[test]
    fn the_guests_block_is_left_as_it_is() {
        let image = fixture::image();
        let view = view(None);
        let mem = with_plane(&image, &view, 5, 1.0);
        let words = |m: &ScreenMemory| (0..0x6c / 4).map(|n| m.u32(word(4 * n)).ok()).collect::<Vec<_>>();
        let before = words(&mem);
        alone(&mem, view.rect(), FP).unwrap();
        assert_eq!(words(&mem), before);
    }
}
