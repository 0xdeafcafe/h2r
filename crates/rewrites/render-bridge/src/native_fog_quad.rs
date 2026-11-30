//! The planar fog's screen quad (`0x00025d50`, docs/rewrites/native-render/world/native-water-fog.md,
//! "The screen quad") for a game view of `one_frame`. It is the
//! atmosphere's haze: the fog block's colour and density
//! (`[0x004857a8]`, `[0x004857b4]`) blended over the finished world, so
//! distant geometry fades to the fog colour.
//!
//! The retail view pass calls `0x00025d50` between the sky and layer 16
//! (`0x0002c0d1`); `one_frame::late::draw` does the same here, before the
//! layer-16 stage. The call's branches are `engine::planar_fog::setup`
//! (the skip byte `[0x00485a75]`, the view mode `[0x0048574c]`), its
//! quad `engine::planar_fog::quad_in` and the other setup's strip
//! `engine::planar_fog::other_in`; the rectangle is the one the fan
//! `0x00034420` makes (`engine::planar_fog::fan_rect`). [`Host::draw`]
//! places them as stages (`native_render::fog_quad`).
//!
//! What this cannot draw is a gap, `fog quad: <cause>` (logged once, the
//! quad not drawn); an unreadable input (`unread`) is a guest memory fault
//! and still stops (`unimplemented!`). The gaps: no host
//! (`host`), a fan that is not one quad (`fan_shape`, `fan_unfinite`), an
//! operand the SSE or x87 model refuses (`simd`, `x87`), an unreadable
//! input (`unread`), a ramp that binds nothing (`ramp_unbound`,
//! `ramp_image`), and a quad placed but not recorded ([`unported`]).

use std::sync::{Arc, Mutex};

use engine::planar_fog::{self as pf, FogQuad};
use guest_layout::memory::GuestMemory;
pub use native_render::fog_quad::{FogOtherDraw, FogQuadDraw};

/// What draws the quad: boot's glue over the shared device.
pub trait Host: Send + Sync {
    /// Places `draw` at this point in the frame.
    fn draw(&self, mem: &dyn GuestMemory, draw: &FogQuadDraw);
    /// Places the other setup's `draw` likewise.
    fn draw_other(&self, mem: &dyn GuestMemory, draw: &FogOtherDraw);
}

static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);

/// Installs the host (boot).
pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

fn host() -> Option<Arc<dyn Host>> {
    HOST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// A quad that cannot be drawn, by cause: the host's too, for a quad
/// placed but not recorded on the GPU.
pub fn unported(cause: &'static str) -> ! {
    // An unreadable input is a guest memory fault and stays a stop.
    if cause.starts_with("unread") {
        unimplemented!("fog quad: {cause}")
    }
    crate::gap::raise(format_args!("fog quad: {cause}"))
}

fn cause(e: engine::light_constants::Error) -> &'static str {
    match e {
        engine::light_constants::Error::Simd => "simd",
        engine::light_constants::Error::X87(_) => "x87",
        _ => "unread",
    }
}

fn fan(q: &FogQuad) -> [[f32; 4]; 4] {
    q.positions.map(|p| p.map(f32::from_bits))
}

/// `0x00025d50` for the view being drawn, under the frame's MXCSR and x87
/// control word: places the quad the call would draw and writes the depth
/// word the setup writes ([`pf::gate_writes`]). Does nothing for a call
/// that draws no fan. Returns whether a stage was placed.
pub fn draw_view(mem: &mut dyn GuestMemory, mxcsr: u32, x87_control: u16) -> bool {
    crate::gap::contain(|| draw_with(mem, mxcsr, x87_control, host().as_deref()), || false)
}

fn draw_with(mem: &mut dyn GuestMemory, mxcsr: u32, x87_control: u16, host: Option<&dyn Host>) -> bool {
    let setup = pf::setup(&*mem).unwrap_or_else(|_| unported("unread_setup"));
    match setup {
        pf::Setup::Skipped | pf::Setup::None => false,
        pf::Setup::Quad => {
            // `0x00026520`: the gate, then its state and the fan.
            let draws = pf::draws(&*mem, mxcsr).unwrap_or_else(|e| unported(cause(e)));
            if draws {
                let rect = pf::fan_rect(&*mem).unwrap_or_else(|_| unported("unread"));
                let quad = pf::quad_in(&*mem, mxcsr, x87_control, rect).unwrap_or_else(|e| unported(cause(e)));
                let draw = FogQuadDraw::from_fan(quad.combiner, fan(&quad)).unwrap_or_else(|s| unported(s.cause()));
                host.unwrap_or_else(|| unported("host")).draw(&*mem, &draw);
            }
            pf::gate_writes(mem).unwrap_or_else(|_| unported("depth_write"));
            draws
        }
        pf::Setup::Other => {
            let rect = pf::fan_rect(&*mem).unwrap_or_else(|_| unported("unread"));
            // The plate writes its own depth word when it returns true.
            let (quad, plate) = match pf::other_in(mem, mxcsr, x87_control, rect).unwrap_or_else(|e| unported(cause(e))) {
                pf::Other::Plate(q) => (q, true),
                pf::Other::Quad(q) => (q, false),
            };
            let positions = quad.positions.map(|p| p.map(f32::from_bits));
            let coordinates = quad.coordinates.map(|v| v.map(|c| c.map(f32::from_bits)));
            let draw = FogOtherDraw::from_fan(quad.combiner, positions, coordinates, quad.depth_test)
                .map(|d| FogOtherDraw { plate, ..d })
                .unwrap_or_else(|s| unported(s.cause()));
            // Stage 2 (`0x00025f45`): the plate samples stage 0 alone.
            let ramp = (!plate).then(|| {
                native_render::fog_quad::ramp_bitmap(&|a| mem.u32(a).ok()).unwrap_or_else(|why| unported(why))
            });
            host.unwrap_or_else(|| unported("host")).draw_other(&*mem, &FogOtherDraw { ramp, ..draw });
            if !plate {
                pf::gate_writes(mem).unwrap_or_else(|_| unported("depth_write"));
            }
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    const MXCSR: u32 = 0x1f80;
    const CONTROL: u16 = 0x027f;

    #[derive(Default)]
    struct Record(Mutex<Vec<FogQuadDraw>>);

    impl Host for Record {
        fn draw(&self, _: &dyn GuestMemory, draw: &FogQuadDraw) {
            self.0.lock().unwrap().push(draw.clone());
        }
        fn draw_other(&self, _: &dyn GuestMemory, _: &FogOtherDraw) {
            unreachable!("mode 2 draws the main quad")
        }
    }

    /// A view in fog mode 2 with a density, a colour and the window
    /// 640 x 480: what `one_frame::game::environment` and the view setup
    /// leave for a view in a fogged cluster.
    fn fogged_view() -> FlatMemory {
        let mut m = FlatMemory::new(0x0040_0000, 0x0012_0000);
        let f = |m: &mut FlatMemory, a: u32, v: f32| m.set_f32(a, v).unwrap();
        f(&mut m, engine::screen_grid::constant::ONE, 1.0);
        f(&mut m, engine::screen_grid::constant::DEPTH, 16_777_215.0);
        f(&mut m, engine::screen_grid::constant::NEAR, 0.0625);
        f(&mut m, engine::screen_grid::constant::FAR, 1024.0);
        f(&mut m, pf::global::SCALE, 255.0);
        f(&mut m, pf::global::CLIP_FAR, 1024.0);
        f(&mut m, pf::global::DENSITY, 0.5);
        f(&mut m, pf::global::COLOUR, 0.4);
        f(&mut m, pf::global::COLOUR + 4, 0.5);
        f(&mut m, pf::global::COLOUR + 8, 0.7);
        m.set_u32(pf::global::MODE, 2).unwrap();
        for (at, v) in [(0x0048_564a, 0u16), (0x0048_564e, 640), (0x0048_5648, 0), (0x0048_564c, 480)] {
            m.set_u16(at, v).unwrap();
        }
        m
    }

    /// The cause of the missing haze on Lockout: `one_frame` never called
    /// `0x00025d50`, so a view whose fog block has a density above 0
    /// still drew no fog over the world. The call places one quad over the
    /// window in the block's colour.
    #[test]
    fn a_view_with_fog_density_places_the_planar_quad() {
        let mut m = fogged_view();
        let host = Record::default();
        assert!(draw_with(&mut m, MXCSR, CONTROL, Some(&host)));
        let draws = host.0.lock().unwrap();
        assert_eq!(draws.len(), 1);
        assert_eq!(draws[0].rect, [0.0, 0.0, 640.0, 480.0]);
        // The final combiner's constant: density, then red, green, blue,
        // each times 255 (127.5 rounds to even).
        assert_eq!(draws[0].combiner[engine::planar_fog::word::CONSTANT0], 0x8066_80b2);
        // The setup's gate write.
        assert_eq!(m.u32(pf::global::DEPTH).unwrap(), 1024.0f32.to_bits());
    }

    #[test]
    fn no_density_the_skip_byte_or_a_clear_mode_place_nothing() {
        let host = Record::default();
        let mut m = fogged_view();
        m.set_f32(pf::global::DENSITY, 0.0).unwrap();
        assert!(!draw_with(&mut m, MXCSR, CONTROL, Some(&host)));
        let mut m = fogged_view();
        m.set_u8(pf::global::SKIP, 1).unwrap();
        assert!(!draw_with(&mut m, MXCSR, CONTROL, Some(&host)));
        let mut m = fogged_view();
        m.set_u32(pf::global::MODE, 0).unwrap();
        assert!(!draw_with(&mut m, MXCSR, CONTROL, Some(&host)));
        assert!(host.0.lock().unwrap().is_empty());
    }
}
