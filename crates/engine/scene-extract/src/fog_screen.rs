//! The planar fog's screen pass (`0x00025d50`) for a host with no game
//! (docs/apps/studio/editor-scenario.md, "The screen fog"): the haze a
//! game view blends over its finished world, so distant geometry fades
//! to the fog's colour.
//!
//! The game's own computation runs here: the ported setup
//! (`engine::planar_fog::setup`), the other setup's strip
//! (`engine::planar_fog::other_in`, which asks the weather plate
//! `engine::fog_fans::weather_plate_placement` first) and the quad
//! (`engine::planar_fog::quad_in`). What they read is in a
//! [`ScreenMemory`]: the view's fog block as the game builds it from one
//! sky ([`ViewBlock::of_sky`]), the view's globals a game view sets
//! ([`ScreenView::write`]), and the retail image's read-only sections
//! ([`Image`]) for the image constants. Any other word does not read: the
//! pass stops with the address named ([`screen_fog`]'s `unread`), never a
//! zero.
//!
//! The fans are the engine's words as `f32`s; the host makes them
//! `native_render::fog_quad`'s draws and records them after the world
//! and objects (`native_render::fog_screen`).

use std::collections::HashMap;

use engine::light_constants::Error;
use engine::planar_fog as pf;
use frame_scene::SkyFog;
use guest_layout::memory::{GuestMemory, MemFault};

/// The game frame's MXCSR and x87 control word (every exception masked,
/// round to nearest; `render_bridge::one_frame::game::projection`'s
/// `MXCSR` and `X87_CONTROL`), which the pass runs under.
pub const MXCSR: u32 = 0x1f80;
pub const X87_CONTROL: u16 = 0x027f;

/// The image constants the view block's checks read (`0x001301c0`,
/// `0x001305d0`, the builder's tail `0x0012e69c`).
pub mod constant {
    /// 1.0.
    pub const ONE: u32 = 0x0045_dbc0;
    /// `1e-4`: a density not above it is none.
    pub const TINY: u32 = 0x0045_dbdc;
    /// `0x3f7ff972`: a density above it is 1.
    pub const FULL: u32 = 0x0045_dc78;
    /// The pointer to the default fog colour, a `.data` word no code
    /// writes (all 19 references read it): the colour is the three
    /// `f32`s at `+4` of what it points at.
    pub const DEFAULT_COLOUR: u32 = 0x0046_86d4;
    /// The full depth scale, `2^24 - 1` (`screen_grid`'s `DEPTH`).
    pub const DEPTH: u32 = 0x0045_dd40;
}

/// The view's globals the pass reads besides its fog block.
pub mod view {
    /// The view record's near and far (`0x000132d0` copies the record to
    /// `0x00485600`; the camera's at `+0x18`): the weather plate's limit
    /// and the scale both planes and the plate take
    /// (`engine::fog_fans::plate_global::LIMIT`, `SCALE`).
    pub const NEAR: u32 = 0x0048_5658;
    pub const FAR: u32 = 0x0048_565c;
    /// The W-buffer's clip words the view begin `0x00012a50` sets
    /// (`engine::screen_grid::constant::NEAR`, `FAR`).
    pub const CLIP_NEAR: u32 = 0x0048_5ad4;
    pub const CLIP_FAR_WORD: u32 = 0x0048_5ad8;
    /// The view's target, a `u16` (`engine::fog_fans::composite_global::
    /// VIEW_TARGET`): 0 for a player's view.
    pub const TARGET: u32 = 0x0048_58b8;
}

/// The retail image's read-only sections (the `default.xbe` of the disc),
/// for the image constants the ported code reads, and the default fog
/// colour.
#[derive(Clone, Debug)]
pub struct Image {
    sections: Vec<(u32, Vec<u8>)>,
    default_colour: [f32; 3],
}

impl Image {
    /// The sections of the image `bytes` not marked writable, checked to be the
    /// disc's image: its `[0x0045dbc0]` 1.0, `[0x0045dbdc]` `1e-4`,
    /// `[0x0045dc78]` `0x3f7ff972` and `[0x0045dd40]` `2^24 - 1` (a title
    /// update's `.rdata` holds other words there).
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let x = xbe::Xbe::parse(bytes).map_err(|e| format!("the executable does not parse: {e}"))?;
        let mut sections = Vec::new();
        for s in x.sections.iter().filter(|s| !s.flags.writable()) {
            let bytes = x.section_bytes(s).map_err(|e| format!("section {}: {e}", s.name))?;
            sections.push((s.va, bytes.to_vec()));
        }
        let mut image = Self { sections, default_colour: [0.0; 3] };
        image.check()?;
        let pointer = x
            .read_u32(constant::DEFAULT_COLOUR)
            .map_err(|e| format!("the default fog colour's pointer does not read: {e}"))?;
        let mut colour = [0.0; 3];
        for (i, c) in colour.iter_mut().enumerate() {
            let at = pointer.wrapping_add(4 + 4 * i as u32);
            *c = f32::from_bits(image.word(at).ok_or_else(|| format!("the default fog colour at {at:#010x} is not read-only"))?);
        }
        image.default_colour = colour;
        Ok(image)
    }

    /// An image of `sections` (address and bytes each) with the default
    /// colour `default_colour`, checked as [`Self::read`] checks: a host
    /// with no disc in its tests ([`fixture::image`]).
    pub fn from_sections(sections: Vec<(u32, Vec<u8>)>, default_colour: [f32; 3]) -> Result<Self, String> {
        let image = Self { sections, default_colour };
        image.check()?;
        Ok(image)
    }

    fn check(&self) -> Result<(), String> {
        for (at, want) in [
            (constant::ONE, 0x3f80_0000),
            (constant::TINY, 0x38d1_b717),
            (constant::FULL, 0x3f7f_f972),
            (constant::DEPTH, 0x4b7f_ffff),
        ] {
            let got = self.word(at);
            if got != Some(want) {
                return Err(format!("not the disc's default.xbe: [{at:#010x}] is {got:x?}, want {want:#010x}"));
            }
        }
        Ok(())
    }

    fn byte(&self, at: u32) -> Option<u8> {
        self.sections.iter().find_map(|(va, b)| b.get(at.checked_sub(*va)? as usize).copied())
    }

    fn word(&self, at: u32) -> Option<u32> {
        let b = [0, 1, 2, 3].map(|i| self.byte(at.wrapping_add(i)));
        Some(u32::from_le_bytes([b[0]?, b[1]?, b[2]?, b[3]?]))
    }

    fn f32(&self, at: u32) -> f32 {
        // `read` checked the words this reads.
        f32::from_bits(self.word(at).unwrap_or(0))
    }

    /// `[[0x004686d4] + 4]`: the colour a fog with no density takes.
    pub fn default_colour(&self) -> [f32; 3] {
        self.default_colour
    }
}

/// The pass's guest memory: the words set ([`ViewBlock::write`],
/// [`ScreenView::write`]) over the image's read-only sections. Any other
/// read faults, as does a write into the image.
pub struct ScreenMemory<'a> {
    image: &'a Image,
    set: HashMap<u32, u8>,
}

impl<'a> ScreenMemory<'a> {
    pub fn new(image: &'a Image) -> Self {
        Self { image, set: HashMap::new() }
    }
}

impl GuestMemory for ScreenMemory<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        let fault = MemFault { addr, len: buf.len() as u32, write: false };
        for (i, b) in buf.iter_mut().enumerate() {
            let at = addr.wrapping_add(i as u32);
            *b = self.set.get(&at).copied().or_else(|| self.image.byte(at)).ok_or(fault)?;
        }
        Ok(())
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        let ats = (0..data.len() as u32).map(|i| addr.wrapping_add(i));
        if ats.clone().any(|at| self.image.byte(at).is_some()) {
            return Err(MemFault { addr, len: data.len() as u32, write: true });
        }
        for (at, &b) in ats.zip(data) {
            self.set.insert(at, b);
        }
        Ok(())
    }
}

/// Element 0 of a `sky `'s third fog block (`+0x58`, stride `0x10`,
/// `block_58` in `crates/formats/tag-defs-data/defs/sky_.txt`): a colour and a
/// scalar, as the tag stores them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SkyTint {
    pub colour: [f32; 3],
    pub scalar: f32,
}

/// What one sky gives the view's fog block: element 0 of its `fog_a`,
/// `fog_b` and `block_58`, `None` where the block is empty.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SkyScreen {
    pub fog_a: Option<SkyFog>,
    pub fog_b: Option<SkyFog>,
    pub tint: Option<SkyTint>,
}

/// The words of the view's fog block (`[0x0048574c]`, view `+0x14c`)
/// the screen pass reads, as `0x0012e5e0` builds them for one sky
/// covering the view, seen from the camera, with no planar fog.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ViewBlock {
    /// `+0`: `0x00130de0`'s mode.
    pub mode: u32,
    /// `+4..+0xc`: the colour the tail copies when the density is 1.
    pub plain: [f32; 3],
    /// `+0x10`: set when the density is below 1.
    pub thin: u8,
    /// `+0x11` (`engine::planar_fog::other::NO_DEPTH_TEST`).
    pub no_depth_test: u8,
    /// `+0x1c..+0x30` and `+0x34..+0x48`: the checked sky fogs.
    pub fog_a: SkyFog,
    pub fog_b: SkyFog,
    /// `+0x4c..+0x58`: the checked tint, its scalar last.
    pub tint: [f32; 4],
    /// `+0x5c..+0x64` and `+0x68`: the fog colour and density the quad
    /// and the strip's last stage blend with.
    pub colour: [f32; 3],
    pub density: f32,
}

impl ViewBlock {
    /// The block `0x0012e5e0` builds from `sky` (its arguments: the sky
    /// seen, the camera in no planar fog's cluster).
    ///
    /// **Code** (`h2 disasm 0x12e5e0 90`): the block zeroed (`0x0012e5f5`,
    /// `0x48` words), then `0x0012efb0` blends the seen skies
    /// (`0x0012fb1b`: one sky of weight 1 passes its elements through,
    /// each written only when its density or scalar is above 0), `0x001301c0`
    /// checks the fogs (`frame_scene::view_fog::checked_sky_fog`; a fog with no
    /// density takes the default colour, [`Image::default_colour`]) and
    /// the tint (a scalar not above `TINY` is 0 with the default colour;
    /// else each lane clamped to `[0, 1]` and a scalar above `FULL` 1).
    /// With no planar fog (`+0xac` 0, so `+0x10c` 0) `0x001305d0`
    /// (`0x00130aff`..`0x00130ba3`) scales the tint's colour by its
    /// scalar clamped to `[0, 1]` into `+0x5c` and takes the density
    /// `+0x68` from the scalar (below 0 or `TINY` 0, above 1 or `FULL` 1);
    /// `0x00130bb0` does nothing (`+0x6c` -1); `0x00130de0` sets the mode:
    /// 1 when either fog's density is above 0, else 2 when the tint's
    /// scalar is, else 0. The tail (`0x0012e694`): with the sky seen and
    /// the density below 1, `+0x10` 1 and `+0x11` whether the density is
    /// above 0; else the colour to `+4`, `+0x10` 0 and `+0x58` 1.
    pub fn of_sky(image: &Image, sky: &SkyScreen) -> Self {
        let one = image.f32(constant::ONE);
        let tiny = image.f32(constant::TINY);
        let full = image.f32(constant::FULL);
        let default = image.default_colour();
        let fog = |f: Option<SkyFog>| {
            let f = frame_scene::view_fog::checked_sky_fog(f);
            if f.density > 0.0 { f } else { SkyFog { colour: default, ..f } }
        };
        // `comiss 0, v; ja` takes 0, then `comiss v, 1; ja` takes 1.
        let lane = |v: f32| if 0.0 > v { 0.0 } else if v > one { one } else { v };
        // 0x0012fb1b, then 0x001301c0.
        let (mut rgb, mut s) = sky.tint.filter(|t| t.scalar > 0.0).map_or(([0.0; 3], 0.0), |t| (t.colour, t.scalar));
        if s > tiny {
            rgb = rgb.map(lane);
            if s > full {
                s = one;
            }
        } else {
            (rgb, s) = (default, 0.0);
        }
        // 0x00130aff.
        let x = lane(s);
        let colour = rgb.map(|c| lane(c * x));
        let density = if 0.0 > s {
            0.0
        } else if s > one {
            one
        } else if tiny > s {
            0.0
        } else if s > full {
            one
        } else {
            s
        };
        let (fog_a, fog_b) = (fog(sky.fog_a), fog(sky.fog_b));
        let mode = if fog_a.density > 0.0 || fog_b.density > 0.0 {
            1
        } else if s > 0.0 {
            2
        } else {
            0
        };
        let mut block = Self { mode, fog_a, fog_b, tint: [rgb[0], rgb[1], rgb[2], s], colour, density, ..Self::default() };
        if one > density {
            block.thin = 1;
            block.no_depth_test = u8::from(density > 0.0);
        } else {
            block.plain = colour;
            block.tint[3] = one;
        }
        block
    }

    /// The block's words at `[0x0048574c]`, and the two it leaves at the
    /// zero the builder cleared: `+0x114` (`[0x00485860]`, the setup's
    /// other byte, set only for mode 3) and `+0x11c` (`[0x00485868]`, the
    /// strip's mix; no function of the builder writes it).
    pub fn write(&self, mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
        let at = pf::global::MODE;
        mem.set_u32(at, self.mode)?;
        put(mem, at + 4, &self.plain)?;
        mem.set_u8(at + 0x10, self.thin)?;
        mem.set_u8(at + 0x11, self.no_depth_test)?;
        for (base, fog) in [(0x1c, self.fog_a), (0x34, self.fog_b)] {
            put(mem, at + base, &fog.colour)?;
            put(mem, at + base + 0xc, &[fog.density, fog.start, fog.opaque])?;
        }
        put(mem, at + 0x4c, &self.tint)?;
        put(mem, at + 0x5c, &self.colour)?;
        put(mem, at + 0x68, &[self.density])?;
        mem.set_u8(pf::global::OTHER, 0)?;
        mem.set_u32(pf::other::MIX, 0)
    }
}

/// `values` as consecutive `f32`s from `at`.
fn put(mem: &mut dyn GuestMemory, at: u32, values: &[f32]) -> Result<(), MemFault> {
    for (i, &v) in values.iter().enumerate() {
        mem.set_f32(at + 4 * i as u32, v)?;
    }
    Ok(())
}

/// The view the pass draws: its sky, the camera's near and far and the
/// target's size in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ScreenView {
    pub sky: SkyScreen,
    pub near: f32,
    pub far: f32,
    pub size: (u32, u32),
}

impl ScreenView {
    /// The view's globals a game view has set when it calls the pass.
    ///
    /// - The skip byte `[0x00485a75]` 0: only `0x00041d19` sets it, and
    ///   `0x00042089` in the same function clears it again.
    /// - The view record's near and far ([`view::NEAR`], [`view::FAR`]) and
    ///   the W-buffer's clip words ([`view::CLIP_NEAR`],
    ///   [`view::CLIP_FAR_WORD`]): the camera's.
    /// - The clip far `[0x00485ae0]` as the view begin makes it
    ///   (`0x00012a50`): `(1 / far) · far · (2^24 - 1)`, held to
    ///   `[0, 2^24 - 1]`.
    /// - The view's target 0, a player's view.
    pub fn write(&self, mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
        mem.set_u8(pf::global::SKIP, 0)?;
        mem.set_f32(view::NEAR, self.near)?;
        mem.set_f32(view::FAR, self.far)?;
        mem.set_f32(view::CLIP_NEAR, self.near)?;
        mem.set_f32(view::CLIP_FAR_WORD, self.far)?;
        let top = f32::from_bits(mem.u32(constant::DEPTH)?);
        let x = 1.0f32 / self.far * self.far * top;
        let clip_far = if 0.0 > x { 0.0 } else if x > top { top } else { x };
        mem.set_f32(pf::global::CLIP_FAR, clip_far)?;
        mem.set_u32(view::TARGET, 0)
    }

    /// The fan's rectangle: left, right, top, bottom (f32 bits). The
    /// view's target (0) is never the frame copy's (`0x12`, `0x14` or -1),
    /// so `0x00034420` takes the window's words
    /// (`engine::planar_fog::fan_rect`): the whole target here.
    pub fn rect(&self) -> [u32; 4] {
        [0.0, self.size.0 as f32, 0.0, self.size.1 as f32].map(f32::to_bits)
    }
}

/// What the pass draws this view: the fans `engine::planar_fog` places,
/// their words as `f32`s.
#[derive(Clone, Debug, PartialEq)]
pub enum ScreenFan {
    /// No fan: the setup `skipped` or `none`, or the quad's gate
    /// (`quad_gate`) closed.
    Nothing(&'static str),
    /// Modes 2 and 3 (`engine::planar_fog::quad_in`): the block and each
    /// corner's position in push order.
    Quad { combiner: [u32; pf::WORDS], positions: [[f32; 4]; 4] },
    /// Modes 1, 4 and 5 (`engine::planar_fog::other_in`): the weather
    /// plate's fan (`plate`) or the strip over the depth's words and the
    /// ramp, with each corner's four texture coordinates.
    Other {
        combiner: [u32; pf::WORDS],
        positions: [[f32; 4]; 4],
        coordinates: [[[f32; 4]; 4]; 4],
        depth_test: bool,
        plate: bool,
    },
}

/// Why the pass could not be made, by cause: `unread <address>` for a
/// word no source gives, `simd`, `x87 <code>`.
fn cause(e: Error) -> String {
    match e {
        Error::Memory(f) => format!("unread {:#010x}", f.addr),
        Error::Simd => "simd".into(),
        Error::X87(code) => format!("x87 {code:#x}"),
        other => format!("{other:?}"),
    }
}

/// `0x00025d50` for `view` with the block [`ViewBlock::of_sky`] makes,
/// over the image's constants. `Err` names why it cannot be drawn; the
/// host logs it once.
pub fn screen_fog(image: &Image, view: &ScreenView) -> Result<(ViewBlock, ScreenFan), String> {
    let block = ViewBlock::of_sky(image, &view.sky);
    let mut mem = ScreenMemory::new(image);
    block.write(&mut mem).map_err(|f| cause(f.into()))?;
    view.write(&mut mem).map_err(|f| cause(f.into()))?;
    let rect = view.rect();
    let draw = match pf::setup(&mem).map_err(|f| cause(f.into()))? {
        pf::Setup::Skipped => ScreenFan::Nothing("skipped"),
        pf::Setup::None => ScreenFan::Nothing("none"),
        pf::Setup::Quad => {
            if !pf::draws(&mem, MXCSR).map_err(cause)? {
                ScreenFan::Nothing("quad_gate")
            } else {
                let q = pf::quad_in(&mem, MXCSR, X87_CONTROL, rect).map_err(cause)?;
                ScreenFan::Quad { combiner: q.combiner, positions: q.positions.map(|p| p.map(f32::from_bits)) }
            }
        }
        pf::Setup::Other => {
            let (q, plate) = match pf::other_in(&mut mem, MXCSR, X87_CONTROL, rect).map_err(cause)? {
                pf::Other::Plate(q) => (q, true),
                pf::Other::Quad(q) => (q, false),
            };
            ScreenFan::Other {
                combiner: q.combiner,
                positions: q.positions.map(|p| p.map(f32::from_bits)),
                coordinates: q.coordinates.map(|v| v.map(|c| c.map(f32::from_bits))),
                depth_test: q.depth_test,
                plate,
            }
        }
    };
    Ok((block, draw))
}

/// Logs `cause` once as the named gap `fog screen: <cause>`
/// (`logging::gap!`: a panic under `H2_GAPS=panic`, so a test never
/// passes one).
pub fn gap(cause: &str) {
    logging::gap!((), "fog screen: {cause}");
}

/// The disc image's words the pass reads, for a host's tests with no
/// disc: each the `default.xbe`'s own (`fog_screen::tests`'s
/// `the_fixture_is_the_disc_images_words` compares them with `$H2_XBE`).
pub mod fixture {
    /// `(address, word)`: the `.rdata` constants `engine::planar_fog`,
    /// `engine::fog_fans` and `engine::screen_grid` read on this pass.
    pub const WORDS: [(u32, u32); 15] = [
        (0x0045_dbbc, 0x3f00_0000), // 0.5
        (0x0045_dbc0, 0x3f80_0000), // 1.0
        (0x0045_dbd8, 0),           // 0.0
        (0x0045_dbdc, 0x38d1_b717), // 1e-4
        (0x0045_dc0c, 0x4000_0000), // 2.0
        (0x0045_dc10, 0x4080_0000), // 4.0
        (0x0045_dc38, 0x437f_0000), // 255.0
        (0x0045_dc78, 0x3f7f_f972), // the full density
        (0x0045_dc90, 0x4280_0000), // 64.0
        (0x0045_dcac, 0x3780_0000), // 1 / 65536
        (0x0045_dcb0, 0x4780_0000), // 65536.0
        (0x0045_dd40, 0x4b7f_ffff), // 2^24 - 1
        (0x0045_dd5c, 0x4380_0000), // 256.0
        (0x0045_dd60, 0x4300_0000), // 128.0
        (0x0045_dfa0, 0x3b80_0000), // 1 / 256
    ];
    /// `[[0x004686d4] + 4]`: `[0x004686d4]` is `0x00440a00`, whose
    /// `+4..+0x10` are 0.
    pub const DEFAULT_COLOUR: [f32; 3] = [0.0; 3];

    /// An image of [`WORDS`] alone.
    pub fn image() -> super::Image {
        let sections = WORDS.iter().map(|&(at, w)| (at, w.to_le_bytes().to_vec())).collect();
        super::Image::from_sections(sections, DEFAULT_COLOUR).expect("the fixture holds the checked words")
    }
}

#[cfg(test)]
mod tests;
