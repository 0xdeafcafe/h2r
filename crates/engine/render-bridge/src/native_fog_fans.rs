//! `native-fog-fans`: the second fog's screen fans (`0x00025dc0`) drawn
//! by the native renderer (docs/graphics/retire-d3d-fog-fans.md). Always
//! on with the native renderer.
//!
//! The retail view pass calls `0x00025dc0(cl, dl)` at `0x0002c1cb`, after
//! the sorted transparents, when the view mode `[0x00485602]` is not 2 and
//! `[0x004b9f88]` is 0 (`dl` 1; `cl` 1 when the signed `[0x004c19ac]` is
//! not above 0). [`draw_view`] makes that call from `one_frame::late`
//! with no guest body behind it: the gate (`engine::fog_fans::fans`), the
//! two flag bytes `0x005093fd` and `0x005093fe`, the fans, and the tail's
//! words (`0x004b8344`, `0x004075e0` zeroed) are Rust's. The lifter prunes
//! `0x00025dc0` and the three setups, which nothing calls.
//!
//! Each fan `0x00034420` makes is placed as the fan's setup and corners
//! callback would have drawn it, over the fan's own rectangle
//! (`engine::planar_fog::fan_rect`, `0x00034438`..`0x00034510`; the
//! caller passes none):
//!
//! | Setup (corners) | Here |
//! |---|---|
//! | layers `0x00026880` (`0x00026ca0`) | `engine::fog_fans::layers` into target `0x13`, the fog patch's bitmap at stages 0..3 |
//! | layers' composite `0x00026e50` (`0x00027520`) | the branch byte clear: the weather plate `0x0003a5c0` (`engine::fog_fans::weather_plate_placement`), true its block with target 3 at stage 0 and `0x13` at stage 1 (`engine::fog_fans::plate_fan`); false or the byte set: the set branch, `engine::fog_fans::layers_composite` |
//! | composite `0x000276d0` (`0x00027960`) | `engine::fog_fans::composite` |
//!
//! [`Host::fan`] (`native_render::fog_fans`) draws the fan at this point in
//! the frame on the frame graph's surfaces by role (the targets' surface
//! headers); the setup's writes a later read sees (the depth word
//! `0x00509400`) are made.
//!
//! What this cannot draw is a gap, `fog fans: <cause>` (logged once, the
//! fans of that call not drawn); an unreadable input (`unread`) is a guest
//! memory fault and still stops (`unimplemented!`). The gaps: no
//! host (`host`), a pass the device does not place (`placed_<why>`), the
//! host's (a bitmap it cannot decode from the map, a stage or copy it
//! cannot make), a bitmap that binds nothing (`texture_unbound`), a view
//! target other than 0 (`composite into target <n>`), a target the guest
//! has not made (no fan that frame, not a gap), and an operand the SSE or
//! x87 model refuses (`simd`, `x87`).

use std::sync::{Arc, Mutex};

use engine::fog_fans::{self as ff, LayersDest};
use guest_layout::memory::GuestMemory;
use frame_types::TargetRole;
use hooks::{BuildError, Builder, Feature, Manifest};
pub use native_render::fog_fans::{Coords, FanDraw, FanRaster, FanStage};

pub const ID: &str = "native-fog-fans";

/// The rasterizer data element `[0x00485a80]`, and the bitmap datum the
/// layers' composite binds at stage 2 (`[[0x00485a80] + 0x14]`, image 0).
pub const RASTERIZER: u32 = 0x0048_5a80;
pub const RASTERIZER_BITMAP: u32 = 0x14;

/// What a stage samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// The surface at a header: a game target's (by role) or the view's.
    Surface(u32),
    /// A bitmap's image as `0x000143c0` binds it ([`stage_bitmap`]),
    /// decoded from the map by the host.
    Bitmap { bitmap: u32, image: u32 },
}

/// One fan to place: the draw, the surface header it draws into, and what
/// each of its stages samples.
#[derive(Clone, Debug, PartialEq)]
pub struct Fan {
    pub draw: FanDraw,
    pub dest: u32,
    pub sources: [Option<Source>; 4],
}

/// What draws the fans: boot's glue over the shared device.
pub trait Host: Send + Sync {
    /// Places `fan` at this point in the frame. `Err` names why it was not
    /// placed (nothing recorded).
    fn fan(&self, mem: &mut dyn GuestMemory, fan: &Fan) -> Result<(), &'static str>;
}

static HOST: Mutex<Option<Arc<dyn Host>>> = Mutex::new(None);

/// Installs the host (boot).
pub fn set_host(host: Arc<dyn Host>) {
    *HOST.lock().unwrap_or_else(|e| e.into_inner()) = Some(host);
}

fn host() -> Option<Arc<dyn Host>> {
    HOST.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// A fan the native renderer cannot draw, by cause: a gap, logged once and
/// the fan skipped at the call's entry ([`crate::gap::raise`]). An
/// unreadable input is a guest memory fault and stays a stop.
pub fn unported(cause: &str) -> ! {
    if cause.starts_with("unread") {
        unimplemented!("fog fans: {cause}")
    }
    crate::gap::raise(format_args!("fog fans: {cause}"))
}

fn cause(e: engine::light_constants::Error) -> &'static str {
    match e {
        engine::light_constants::Error::Simd => "simd",
        engine::light_constants::Error::X87(_) => "x87",
        _ => "unread",
    }
}

/// The select's target 3 (`0x00014bc0`, case `0x00014c21`): the colour
/// surface over the depth buffer's memory, `[0x00509370]` (`0x00014600`),
/// role `Slot(0x00509370)`. Table entry 3 is never made (`0x0001dd60`
/// sizes it 640 by 480 from nothing). Its stage bind `0x00014f60` binds
/// the texture over the same memory, `[0x00509368]`; the host samples the
/// surface.
pub const TARGET3: u32 = crate::native_targets::TARGET_SLOTS[0];

/// Target 3's surface header ([`TARGET3`]); `None` while the global is 0:
/// the guest has not made the target (the menu has none before a fog
/// frame), so the frame draws no fan until it does ([`Made::Unmade`]).
fn target3(mem: &dyn GuestMemory) -> Option<u32> {
    match mem.u32(TARGET3) {
        Ok(0) => None,
        Ok(h) => Some(h),
        Err(_) => unported("unread"),
    }
}

/// Table target `n`'s first surface header, role `Game(n)`, as
/// `0x0001dcf0` returns it: live (`+0x88` set, the hiding byte `+0x95`
/// clear, a level at `+0x78`), else `None`: the target is unmade and the
/// frame draws no fan ([`Made::Unmade`]).
fn game(mem: &dyn GuestMemory, n: u8) -> Option<u32> {
    use crate::native_targets::{TARGET_STRIDE, TARGETS};
    let entry = TARGETS + TARGET_STRIDE * u32::from(n);
    let live = (|| Ok::<_, guest_layout::MemFault>(mem.u32(entry + 0x88)? != 0 && mem.u8(entry + 0x95)? == 0 && (mem.u32(entry + 0x78)? as i32) > 0))()
        .unwrap_or_else(|_| unported("unread"));
    if !live {
        return None;
    }
    Some(crate::native_targets::surface(TargetRole::Game(n)).unwrap_or_else(|| unported("target")))
}

/// The surface header of the view's target `n`: target 0's colour is the
/// view's own (`0x00014bc0`'s first case).
fn view_surface(mem: &dyn GuestMemory, n: i16) -> u32 {
    if n != 0 {
        unported(&format!("composite into target {n}"));
    }
    mem.u32(crate::frame_tail::TARGET0_COLOUR).unwrap_or_else(|_| unported("unread"))
}

/// What [`fan`] makes of a setup call.
#[derive(Debug, PartialEq)]
pub enum Made {
    /// The fan to place; the setup's writes are made.
    Draw(Fan),
    /// A target the fan reads or draws into is not made yet: the writes
    /// are made and nothing is drawn that frame; the fan draws once the
    /// guest has made the target.
    Unmade,
}

/// The bitmap and image `0x000143c0` binds for `bitmap`'s `image`
/// (`native_render::effect_material::bound_image`). A bitmap that binds
/// nothing panics (`texture_unbound`: the stage would keep the last
/// texture).
pub fn stage_bitmap(mem: &dyn GuestMemory, bitmap: u32, image: i32) -> Source {
    let (bitmap, image) =
        native_render::effect_material::bound_image(&|a| mem.u32(a).ok(), bitmap, image).unwrap_or_else(|why| unported(why));
    Source::Bitmap { bitmap, image }
}

/// Which of the three setups a cut is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setup {
    Layers,
    LayersComposite,
    Composite,
}

fn floats<const N: usize>(v: [[u32; 4]; N]) -> [[f32; 4]; N] {
    v.map(|p| p.map(f32::from_bits))
}

fn refused(r: native_render::fog_fans::Refusal) -> ! {
    unported(r.cause())
}

const PIXELS: Option<FanStage> = Some(FanStage { coords: Coords::Pixels, wrap: false });

/// The fog layers' state the fans read: the process's
/// (`engine::fog_layers`), updated at each view setup.
#[cfg(not(test))]
fn fog() -> engine::fog_layers::FogLayers {
    engine::fog_layers::current()
}

#[cfg(test)]
thread_local! {
    static TEST_FOG: std::cell::RefCell<engine::fog_layers::FogLayers> = Default::default();
}

#[cfg(test)]
fn fog() -> engine::fog_layers::FogLayers {
    TEST_FOG.with(|f| f.borrow().clone())
}

/// The fan of `setup` whose rectangle is at `rect_at`; `mem` takes the
/// setup's and its callback's writes.
pub fn fan(mem: &mut dyn GuestMemory, setup: Setup, rect_at: u32, mxcsr: u32, x87_control: u16) -> Made {
    Made::Draw(match setup {
        Setup::Composite => {
            let c = ff::composite(&*mem, mxcsr, x87_control, rect_at).unwrap_or_else(|e| unported(cause(e)));
            let draw = FanDraw::composite(c.combiner, floats(c.positions), floats(c.coordinates)).unwrap_or_else(|r| refused(r));
            if ff::composite_writes(mem).is_err() {
                unported("depth_write");
            }
            let Some(t3) = target3(&*mem) else { return Made::Unmade };
            Fan { draw, dest: view_surface(&*mem, c.target), sources: [Some(Source::Surface(t3)), None, None, None] }
        }
        Setup::Layers => {
            // `0x000268cf`, per stage, before any write.
            let fog = fog();
            let (bitmap, images) = ff::layers_bitmap(&*mem, &fog).unwrap_or_else(|_| unported("unread"));
            let sources = images.map(|image| Some(stage_bitmap(&*mem, bitmap, i32::from(image as i16))));
            let l = ff::layers(mem, &fog, mxcsr, x87_control, rect_at).unwrap_or_else(|e| unported(cause(e)));
            let stage = Some(FanStage { coords: Coords::Unit, wrap: true });
            let draw = FanDraw::from_fan(l.combiner, floats(l.positions), l.coordinates.map(floats), [stage; 4], FanRaster::Opaque)
                .unwrap_or_else(|r| refused(r));
            let Some(dest) = game(&*mem, ff::LAYERS_TARGET) else { return Made::Unmade };
            Fan { draw, dest, sources }
        }
        Setup::LayersComposite => {
            let fog = fog();
            if ff::weather_plate(&fog) {
                let args = ff::PlateArgs::fog(&*mem).unwrap_or_else(|_| unported("unread"));
                if let Some(why) = args.unported() {
                    unported(&format!("weather plate {why}"));
                }
                if let Some(plate) = ff::weather_plate_placement(mem, mxcsr, x87_control, &args).unwrap_or_else(|e| unported(cause(e))) {
                    return plate_fan(mem, &fog, plate, rect_at, mxcsr).map_or(Made::Unmade, Made::Draw);
                }
            }
            // Stage 2 before any write (a false plate writes nothing).
            let bitmap = mem
                .u32(RASTERIZER)
                .and_then(|e| mem.u32(e.wrapping_add(RASTERIZER_BITMAP)))
                .unwrap_or_else(|_| unported("unread"));
            let ramp = stage_bitmap(&*mem, bitmap, 0);
            let c = ff::layers_composite(mem, &fog, mxcsr, x87_control, rect_at).unwrap_or_else(|e| unported(cause(e)));
            let unit = Some(FanStage { coords: Coords::Unit, wrap: false });
            let raster = if c.blue_only() { FanRaster::BlueOnly } else { FanRaster::Constant };
            let draw = FanDraw::from_fan(c.combiner, floats(c.positions), c.coordinates.map(floats), [PIXELS, None, unit, PIXELS], raster)
                .unwrap_or_else(|r| refused(r));
            let (Some(t3), Some(layers)) = (target3(&*mem), game(&*mem, ff::LAYERS_TARGET)) else { return Made::Unmade };
            let dest = match c.dest {
                LayersDest::View(n) => view_surface(&*mem, n),
                LayersDest::Target3 => t3,
            };
            let sources = [Some(Source::Surface(t3)), None, Some(ramp), Some(Source::Surface(layers))];
            Fan { draw, dest, sources }
        }
    })
}

/// The layers' composite's fan when the weather plate returned true:
/// the plate's block and destination, target 3 at stage 0 (clamp, point)
/// and target `0x13` at stage 1 (`0x00026efd`: clamp, linear), both in
/// their pixels.
fn plate_fan(mem: &mut dyn GuestMemory, fog: &engine::fog_layers::FogLayers, plate: ff::WeatherPlate, rect_at: u32, mxcsr: u32) -> Option<Fan> {
    let c = ff::plate_fan(mem, fog, mxcsr, rect_at, plate).unwrap_or_else(|e| unported(cause(e)));
    let raster = if c.blue_only() { FanRaster::BlueOnly } else { FanRaster::Constant };
    let draw = FanDraw::from_fan(c.combiner, floats(c.positions), c.coordinates.map(floats), [PIXELS, PIXELS, None, None], raster)
        .unwrap_or_else(|r| refused(r));
    let (t3, layers) = (target3(&*mem)?, game(&*mem, ff::LAYERS_TARGET)?);
    let dest = match c.dest {
        LayersDest::View(n) => view_surface(&*mem, n),
        LayersDest::Target3 => t3,
    };
    let sources = [Some(Source::Surface(t3)), Some(Source::Surface(layers)), None, None];
    Some(Fan { draw, dest, sources })
}

/// The fan of `setup` over the rectangle at `rect_at`, placed on `host`.
fn place(mem: &mut dyn GuestMemory, setup: Setup, rect_at: u32, mxcsr: u32, x87_control: u16, host: Option<&dyn Host>) {
    let fan = match fan(mem, setup, rect_at, mxcsr, x87_control) {
        Made::Draw(fan) => fan,
        Made::Unmade => return,
    };
    let host = host.unwrap_or_else(|| unported("host"));
    if let Err(why) = host.fan(mem, &fan) {
        unported(why);
    }
}

/// The view mode (`0x00485602`, a short): the pass is not called at 2.
pub const VIEW_MODE: u32 = 0x0048_5602;
/// The byte `0x0002c1b1` tests: the pass is not called when set.
pub const NO_FANS: u32 = 0x004b_9f88;
/// The count `0x0002c1ba` tests (signed): `cl` is 1 when it is not above 0.
pub const LAYERS_COUNT: u32 = 0x004c_19ac;

/// The flags `0x0002c1cb` passes: `(cl, dl)`, or `None` when the view
/// pass does not call `0x00025dc0` (`0x0002c1a8`..`0x0002c1cb`).
pub fn call_flags(mem: &dyn GuestMemory) -> Option<(u8, u8)> {
    let read = || Ok::<_, guest_layout::MemFault>((mem.u16(VIEW_MODE)?, mem.u8(NO_FANS)?, mem.u32(LAYERS_COUNT)? as i32));
    let (mode, skip, count) = read().unwrap_or_else(|_| unported("unread"));
    (mode != 2 && skip == 0).then_some((u8::from(count <= 0), 1))
}

/// What `0x00025dc0` leaves behind on every path (`0x00025e2d`): the
/// words `0x004b8344` and `0x004075e0` zeroed. (The depth clip control
/// push `0x00041d78` 0 is the device's, which the native passes state
/// themselves.)
fn tail(mem: &mut dyn GuestMemory) {
    for at in [0x004b_8344, 0x0040_75e0] {
        mem.set_u32(at, 0).unwrap_or_else(|_| unported("unread"));
    }
}

/// `0x00025dc0` for the view being drawn, under the frame's MXCSR and x87
/// control word, `scratch` sixteen bytes of guest memory for the fans'
/// rectangle: places the fans the call would draw and makes its writes.
/// Does nothing where the view pass makes no call ([`call_flags`]).
/// Returns whether a fan was placed.
pub fn draw_view(mem: &mut dyn GuestMemory, mxcsr: u32, x87_control: u16, scratch: u32) -> bool {
    draw_with(mem, mxcsr, x87_control, scratch, host().as_deref())
}

fn draw_with(mem: &mut dyn GuestMemory, mxcsr: u32, x87_control: u16, scratch: u32, host: Option<&dyn Host>) -> bool {
    let Some((cl, dl)) = crate::gap::contain(|| call_flags(&*mem), || None) else { return false };
    let placed = crate::gap::contain(
        || {
            let fans = ff::fans(&*mem, mxcsr, cl, dl).unwrap_or_else(|e| unported(cause(e)));
            let setups: &[Setup] = match fans {
                ff::Fans::None => &[],
                ff::Fans::Layers => &[Setup::Layers, Setup::LayersComposite],
                ff::Fans::Composite => &[Setup::Composite],
            };
            if setups.is_empty() {
                return false;
            }
            mem.set_u8(ff::global::FLAG_CL, cl).unwrap_or_else(|_| unported("unread"));
            mem.set_u8(ff::global::FLAG_DL, dl).unwrap_or_else(|_| unported("unread"));
            let rect = engine::planar_fog::fan_rect(&*mem).unwrap_or_else(|_| unported("unread"));
            for (i, word) in rect.into_iter().enumerate() {
                mem.set_u32(scratch + 4 * i as u32, word).unwrap_or_else(|_| unported("unread"));
            }
            for &setup in setups {
                place(mem, setup, scratch, mxcsr, x87_control, host);
            }
            true
        },
        || false,
    );
    tail(mem);
    placed
}

/// The feature: its host and nothing to hook (the pass is called from the
/// frame step).
pub struct NativeFogFans;

impl Feature for NativeFogFans {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "The second fog's screen fans drawn by the native renderer")
            .always_on()
            .doc("docs/graphics/retire-d3d-fog-fans.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        // Each call is drawn from the guest's memory of that call.
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine::fog_fans::{composite_global as cg, global, layers_global as lg};
    use guest_layout::memory::FlatMemory;

    const MXCSR: u32 = 0x1f80;
    const CONTROL: u16 = 0x027f;
    const RECT: u32 = 0x0050_1000;
    const VIEW: u32 = 0x0050_2000;

    fn mem(amount: f32) -> FlatMemory {
        let mut m = FlatMemory::new(0x0040_0000, 0x0012_0000);
        m.set_u32(global::DATUM, 0xe1a3_0012).unwrap();
        m.set_f32(global::AMOUNT, amount).unwrap();
        m.set_f32(global::ZERO, 0.0).unwrap();
        m
    }

    fn edit_fog(edit: impl FnOnce(&mut engine::fog_layers::FogLayers)) {
        TEST_FOG.with(|f| edit(&mut f.borrow_mut()));
    }

    /// A setup call of `setup` from the fan of `0x00025dc0` over 640x480
    /// into target 0, with a fog patch whose bitmap is `0xabcd0001`.
    fn setup_mem() -> FlatMemory {
        let mut m = mem(0.5);
        let f = |m: &mut FlatMemory, a: u32, v: f32| m.set_f32(a, v).unwrap();
        f(&mut m, engine::screen_grid::constant::ONE, 1.0);
        f(&mut m, engine::screen_grid::constant::DEPTH, 16_777_215.0);
        f(&mut m, engine::screen_grid::constant::NEAR, 0.0625);
        f(&mut m, engine::screen_grid::constant::FAR, 1024.0);
        f(&mut m, cg::SCALE, 255.0);
        f(&mut m, cg::CLIP_FAR, 1024.0);
        f(&mut m, cg::COLOUR, 1.0);
        f(&mut m, lg::TWO, 2.0);
        f(&mut m, lg::SPAN_FAR, 1024.0);
        f(&mut m, lg::SPAN_MIN, 1.0);
        for (i, v) in [0.0f32, 640.0, 0.0, 480.0].into_iter().enumerate() {
            f(&mut m, RECT + 4 * i as u32, v);
        }
        use guest_layout::tags::{TAG_ENTRIES_GLOBAL, entry_layout};
        use sim_tags::generated::layout::{Bitm, Fpch};
        const ENTRIES: u32 = 0x0050_3000;
        let patch = Fpch::at(0x0050_4000);
        m.set_u32(TAG_ENTRIES_GLOBAL, ENTRIES).unwrap();
        m.set_u32(entry_layout::data_field(ENTRIES, 0xe1a3_0012), patch.addr).unwrap();
        m.set_u32(patch.addr_of(Fpch::BITMAP), 0xabcd_0001).unwrap();
        m.set_u32(RASTERIZER, 0x0050_5000).unwrap();
        m.set_u32(0x0050_5000 + RASTERIZER_BITMAP, 0xdcba_0002).unwrap();
        m.set_u32(0x0050_5000 + 0x64, u32::MAX).unwrap();
        // The bitmaps' images: the patch's (datum 1) sixteen, the
        // rasterizer's (datum 2) one.
        for (datum, data, records, count) in [(1u32, 0x0050_6000u32, PATCH_IMAGES, 16u32), (2, 0x0050_8000, RASTER_IMAGE, 1)] {
            m.set_u32(entry_layout::data_field(ENTRIES, datum), data).unwrap();
            m.set_u32(Bitm::IMAGES_COUNT.at(data), count).unwrap();
            m.set_u32(Bitm::IMAGES.at(data), records).unwrap();
        }
        edit_fog(|f| *f = Default::default());
        edit_fog(|f| f.branch = true);
        m.set_u8(global::FLAG_DL, 1).unwrap();
        m.set_u32(crate::frame_tail::TARGET0_COLOUR, VIEW).unwrap();
        // Target 3's surface and a live table entry 0x13.
        m.set_u32(TARGET3, T3).unwrap();
        let entry = crate::native_targets::TARGETS + crate::native_targets::TARGET_STRIDE * 0x13;
        m.set_u32(entry + 0x88, 0x0051_c100).unwrap();
        m.set_u32(entry + 0x78, 1).unwrap();
        m
    }

    const T3: u32 = 0x0051_c000;

    /// Table target `n`'s first surface header.
    fn table(n: u8) -> u32 {
        crate::native_targets::surface(TargetRole::Game(n)).unwrap()
    }

    const PATCH_IMAGES: u32 = 0x0050_a000;
    /// The patch's and the rasterizer's bitmap datums.
    const PATCH: u32 = 0xabcd_0001;
    const RASTER: u32 = 0xdcba_0002;
    const RASTER_IMAGE: u32 = 0x0050_c000;

    #[derive(Default)]
    struct Drawn(Mutex<Vec<Fan>>, Option<&'static str>);

    impl Host for Drawn {
        fn fan(&self, _: &mut dyn GuestMemory, fan: &Fan) -> Result<(), &'static str> {
            self.0.lock().unwrap().push(fan.clone());
            self.1.map_or(Ok(()), Err)
        }
    }

    fn drawn(setup: Setup, m: &mut FlatMemory) -> Fan {
        let host = Drawn::default();
        place(m, setup, RECT, MXCSR, CONTROL, Some(&host));
        let mut fans = host.0.lock().unwrap().clone();
        assert_eq!(fans.len(), 1);
        fans.remove(0)
    }

    #[test]
    fn the_composite_is_cut_into_the_view_sampling_target_3() {
        let mut m = setup_mem();
        let fan = drawn(Setup::Composite, &mut m);
        assert_eq!(fan.dest, VIEW);
        assert_eq!(fan.sources[0], Some(Source::Surface(T3)));
        assert_eq!(crate::native_targets::role(T3, &|g| (g == TARGET3).then_some(T3)), Some(TargetRole::Slot(TARGET3)));
        assert_eq!(fan.draw.strip[3].0, [640.0, 480.0]);
        assert_eq!(fan.draw.strip[3].1[0], [640.0, 480.0, 0.0, 1.0]);
        assert_eq!(fan.draw.combiner[43], 0x00ff_0000);
        assert_eq!(fan.draw.raster, FanRaster::Constant);
        assert_eq!(m.u32(cg::DEPTH).unwrap(), 1024.0f32.to_bits());
    }

    #[test]
    fn the_layers_are_cut_into_target_0x13_from_the_patchs_bitmap() {
        let mut m = setup_mem();
        for n in 0..4usize {
            edit_fog(|f| f.layers[n].image = 7 + n as i32);
        }
        let fan = drawn(Setup::Layers, &mut m);
        assert_eq!(fan.dest, table(0x13));
        assert_eq!(crate::native_targets::role(fan.dest, &|_| None), Some(TargetRole::Game(0x13)));
        assert_eq!(fan.sources[2], Some(Source::Bitmap { bitmap: PATCH, image: 9 }));
        assert_eq!(fan.draw.raster, FanRaster::Opaque);
        assert!(fan.draw.stages.iter().all(|s| *s == Some(FanStage { coords: Coords::Unit, wrap: true })));
        assert_eq!(fan.draw.combiner[54], 0x8421);
    }

    /// A setup whose target the guest has not made returns with its writes
    /// made and draws no fan.
    fn skipped(setup: Setup, m: &mut FlatMemory) {
        let host = Drawn::default();
        place(m, setup, RECT, MXCSR, CONTROL, Some(&host));
        assert!(host.0.lock().unwrap().is_empty(), "no fan before the target is made");
    }

    #[test]
    fn an_unmade_table_target_skips_the_layers_with_their_writes_made() {
        let mut m = setup_mem();
        let entry = crate::native_targets::TARGETS + crate::native_targets::TARGET_STRIDE * 0x13;
        m.set_u8(entry + 0x95, 1).unwrap();
        skipped(Setup::Layers, &mut m);
        let mut live = setup_mem();
        drawn(Setup::Layers, &mut live);
        assert_eq!(m.u32(cg::DEPTH).unwrap(), live.u32(cg::DEPTH).unwrap(), "the setup's writes are the same");
    }

    #[test]
    fn an_unmade_target_3_skips_the_composite_with_its_writes_made() {
        let mut m = setup_mem();
        m.set_u32(TARGET3, 0).unwrap();
        skipped(Setup::Composite, &mut m);
        assert_eq!(m.u32(cg::DEPTH).unwrap(), 1024.0f32.to_bits());
    }

    #[test]
    fn an_unmade_target_3_skips_the_layers_composite() {
        let mut m = setup_mem();
        m.set_u32(TARGET3, 0).unwrap();
        skipped(Setup::LayersComposite, &mut m);
    }

    #[test]
    fn an_unmade_layers_target_skips_the_layers_composite() {
        let mut m = setup_mem();
        let entry = crate::native_targets::TARGETS + crate::native_targets::TARGET_STRIDE * 0x13;
        m.set_u32(entry + 0x88, 0).unwrap();
        skipped(Setup::LayersComposite, &mut m);
    }

    #[test]
    fn the_layers_composite_samples_target_3_the_rasterizer_bitmap_and_0x13() {
        let mut m = setup_mem();
        let fan = drawn(Setup::LayersComposite, &mut m);
        assert_eq!(fan.dest, VIEW);
        assert_eq!(
            fan.sources,
            [
                Some(Source::Surface(T3)),
                None,
                Some(Source::Bitmap { bitmap: RASTER, image: 0 }),
                Some(Source::Surface(table(0x13))),
            ]
        );
        assert_eq!(fan.draw.raster, FanRaster::Constant);
        assert_eq!(fan.draw.stages[1], None);
        // `dl` clear: into target 3, blue alone.
        m.set_u8(global::FLAG_DL, 0).unwrap();
        let fan = drawn(Setup::LayersComposite, &mut m);
        assert_eq!(fan.dest, T3);
        assert_eq!(fan.draw.raster, FanRaster::BlueOnly);
    }

    /// [`setup_mem`] with the branch byte clear and the plate's constants:
    /// the fog from depth `near` to `far` over a scale of 1024.
    fn plate_mem(near: f32, far: f32) -> FlatMemory {
        use engine::fog_fans::plate_global as p;
        let mut m = setup_mem();
        edit_fog(|f| (f.branch, f.target_scale) = (false, 0.5));
        for (a, v) in [
            (p::ONE, 1.0f32),
            (p::SCALE, 1024.0),
            (p::CAP, 128.0),
            (p::RESCALE, 256.0),
            (p::UNRESCALE, 1.0 / 256.0),
            (p::FIXED, 65536.0),
            (p::UNFIXED, 1.0 / 65536.0),
            (p::HALF, 0.5),
            (p::LIMIT, 10.0),
            (lg::SPAN_NEAR, near),
            (lg::SPAN_FAR, far),
        ] {
            m.set_f32(a, v).unwrap();
        }
        m
    }

    #[test]
    fn the_weather_plate_draws_target_3_and_0x13_at_its_depth() {
        let mut m = plate_mem(24.0, 1048.0);
        let fan = drawn(Setup::LayersComposite, &mut m);
        assert_eq!(fan.dest, VIEW);
        assert_eq!(fan.sources, [Some(Source::Surface(T3)), Some(Source::Surface(table(0x13))), None, None]);
        assert_eq!(fan.draw.stages, [PIXELS, PIXELS, None, None]);
        assert_eq!(fan.draw.raster, FanRaster::Constant);
        assert_eq!(fan.draw.combiner[54], 0x21);
        // Stage 1 at the lerp times the target scale (corner (1, 1)).
        assert_eq!(fan.draw.strip[3].1[1], [320.0, 240.0, 0.0, 1.0]);
        // The plate's result, not the clip far.
        assert_eq!(m.u32(cg::DEPTH).unwrap(), 24.0f32.to_bits());
        // `dl` clear: into target 3, blue alone.
        m.set_u8(global::FLAG_DL, 0).unwrap();
        let fan = drawn(Setup::LayersComposite, &mut m);
        assert_eq!(fan.dest, T3);
        assert_eq!(fan.draw.raster, FanRaster::BlueOnly);
        assert_eq!(fan.draw.combiner[43], 0);
    }

    #[test]
    fn a_refused_plate_takes_the_set_branch_with_the_scaled_lerp_at_stage_1() {
        let mut m = plate_mem(24.0, 24.0);
        let fan = drawn(Setup::LayersComposite, &mut m);
        assert_eq!(fan.sources[2], Some(Source::Bitmap { bitmap: RASTER, image: 0 }));
        assert_eq!(fan.draw.combiner[54], 0xa621);
        // The branch byte clear: attribute 2 is the scaled lerp, not the
        // dot vector.
        assert_eq!(fan.draw.strip[3].1[1], [320.0, 240.0, 0.0, 1.0]);
        assert_eq!(m.u32(cg::DEPTH).unwrap(), 1024.0f32.to_bits());
    }

    #[test]
    fn a_layer_out_of_range_binds_the_rasterizer_default() {
        let mut m = setup_mem();
        m.set_u32(0x0050_5000 + 0x64, 0xdcba_0002).unwrap();
        edit_fog(|f| f.layers[1].image = 40);
        let fan = drawn(Setup::Layers, &mut m);
        assert_eq!(fan.sources[1], Some(Source::Bitmap { bitmap: RASTER, image: 0 }));
        assert_eq!(fan.sources[0], Some(Source::Bitmap { bitmap: PATCH, image: 0 }));
    }

    #[test]
    fn a_fan_the_host_refuses_is_a_gap_with_its_cause() {
        let mut m = setup_mem();
        let host = Drawn(Mutex::new(Vec::new()), Some("bitmap"));
        let gap = crate::gap::catch(|| place(&mut m, Setup::Layers, RECT, MXCSR, CONTROL, Some(&host)));
        assert_eq!(gap.unwrap_err(), "fog fans: bitmap");
    }

    #[test]
    fn no_host_is_a_gap() {
        let mut m = setup_mem();
        let gap = crate::gap::catch(|| place(&mut m, Setup::Composite, RECT, MXCSR, CONTROL, None));
        assert_eq!(gap.unwrap_err(), "fog fans: host");
    }

    #[test]
    fn another_view_target_is_a_gap() {
        let mut m = setup_mem();
        m.set_u16(cg::VIEW_TARGET, 2).unwrap();
        let gap = crate::gap::catch(|| place(&mut m, Setup::Composite, RECT, MXCSR, CONTROL, Some(&Drawn::default())));
        assert_eq!(gap.unwrap_err(), "fog fans: composite into target 2");
    }

    const SCRATCH: u32 = 0x0050_1100;

    /// [`setup_mem`] as the view pass leaves it at `0x0002c1cb`: the view
    /// mode 0, the skip byte clear, no layers count (`cl` 1), and the
    /// window `[left, right, top, bottom]` the fan's rectangle falls back
    /// to (`0x0048564a`, `0x0048564e`, `0x00485648`, `0x0048564c`).
    fn view_mem(window: [i16; 4]) -> FlatMemory {
        let mut m = setup_mem();
        for (at, v) in [(0x0048_564a, window[0]), (0x0048_564e, window[1]), (0x0048_5648, window[2]), (0x0048_564c, window[3])] {
            m.set_u16(at, v as u16).unwrap();
        }
        m.set_u32(0x004b_8344, 0xffff).unwrap();
        m.set_u32(0x0040_75e0, 0xffff).unwrap();
        m
    }

    fn view(m: &mut FlatMemory) -> Vec<Fan> {
        let host = Drawn::default();
        draw_with(m, MXCSR, CONTROL, SCRATCH, Some(&host));
        host.0.lock().unwrap().clone()
    }

    #[test]
    fn the_layers_count_picks_both_fans_or_the_composite_alone() {
        // `0x0002c1b1`..`0x0002c1cb`: `dl` 1, `cl` 1 when the signed count is not above 0.
        for (count, fans) in [(0i32, 2), (-3, 2), (4, 1)] {
            let mut m = view_mem([0, 640, 0, 480]);
            m.set_u32(LAYERS_COUNT, count as u32).unwrap();
            let drawn = view(&mut m);
            assert_eq!(drawn.len(), fans, "count {count}");
            assert_eq!(m.u8(ff::global::FLAG_CL).unwrap(), u8::from(fans == 2));
            assert_eq!(m.u8(ff::global::FLAG_DL).unwrap(), 1);
            if fans == 2 {
                assert_eq!(drawn[0].dest, table(0x13), "the layers first, into 0x13");
                assert_eq!(drawn[1].dest, VIEW, "then their composite, into the view");
            } else {
                assert_eq!((drawn[0].dest, drawn[0].sources[0]), (VIEW, Some(Source::Surface(T3))));
            }
        }
    }

    #[test]
    fn the_fans_cover_the_windows_rectangle() {
        // The fan's own rectangle (`0x000344c1`..`0x00034510`): the window's
        // shorts as floats, left, right, top, bottom.
        let mut m = view_mem([16, 656, 8, 488]);
        m.set_u32(LAYERS_COUNT, 1).unwrap();
        let fans = view(&mut m);
        assert_eq!(fans.len(), 1);
        let strip: Vec<[f32; 2]> = fans[0].draw.strip.iter().map(|v| v.0).collect();
        for xy in &strip {
            assert!([16.0, 656.0].contains(&xy[0]) && [8.0, 488.0].contains(&xy[1]), "{xy:?}");
        }
        assert_eq!(strip.iter().map(|v| v[0] as i32).sum::<i32>(), 16 + 16 + 656 + 656);
        assert_eq!(strip.iter().map(|v| v[1] as i32).sum::<i32>(), 8 + 8 + 488 + 488);
        assert_eq!(strip[3], [656.0, 488.0]);
        assert_eq!(m.u32(SCRATCH + 4).unwrap(), 656.0f32.to_bits(), "the rectangle the setups read");
    }

    #[test]
    fn the_pass_is_not_called_in_view_mode_2_or_with_the_skip_byte() {
        let mut m = view_mem([0, 640, 0, 480]);
        m.set_u16(VIEW_MODE, 2).unwrap();
        assert_eq!(call_flags(&m), None);
        assert!(view(&mut m).is_empty());
        assert_eq!(m.u32(0x004b_8344).unwrap(), 0xffff, "no call, no tail");
        let mut m = view_mem([0, 640, 0, 480]);
        m.set_u8(NO_FANS, 1).unwrap();
        assert_eq!(call_flags(&m), None);
        assert!(view(&mut m).is_empty());
    }

    #[test]
    fn a_shut_gate_draws_nothing_but_the_tail_runs() {
        for amount in [0.0f32, -1.0] {
            let mut m = view_mem([0, 640, 0, 480]);
            m.set_f32(global::AMOUNT, amount).unwrap();
            assert!(view(&mut m).is_empty());
            assert_eq!((m.u32(0x004b_8344).unwrap(), m.u32(0x0040_75e0).unwrap()), (0, 0), "{amount}");
        }
        let mut m = view_mem([0, 640, 0, 480]);
        m.set_u32(global::DATUM, u32::MAX).unwrap();
        assert!(view(&mut m).is_empty());
    }

    #[test]
    fn a_gap_skips_the_fans_and_still_runs_the_tail() {
        let mut m = view_mem([0, 640, 0, 480]);
        let placed = draw_with(&mut m, MXCSR, CONTROL, SCRATCH, None);
        assert!(!placed, "no host is a gap");
        assert_eq!(m.u32(0x004b_8344).unwrap(), 0);
    }
}
