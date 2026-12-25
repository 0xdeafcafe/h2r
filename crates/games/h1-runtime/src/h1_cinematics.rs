//! Halo 1 cinematic controls on Halo 2's render path.
use engine::hs_pool;
#[cfg(feature = "gpu")]
use game_render::cinematic_pass::{self, ReflectionTint};
use guest_layout::{datum::{DatumArray, layout}, memory::{GuestMemory, MemFault}, points};
use h1_contract::cinematics::{Field, MARKER};

#[cfg(test)]
mod tests;

/// The feature that registers the draw ([`hooks`]).
#[cfg(feature = "gpu")]
const FEATURE: &str = "h1-script-builtins";

const OBJECT_RENDER_STATES: u32 = 0x0050_9434;

/// Re-arm the illumination cache just like a fresh render record. Owners,
/// directional light links and live-light registrations survive the reset.
pub fn reset_light_caches(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let addr = m.u32(OBJECT_RENDER_STATES)?;
    if addr == 0 || m.u32(addr + layout::ELEMENT_SIZE)? != 0x100 {
        return Ok(());
    }
    let records = DatumArray::at(addr);
    let mut next = 0;
    while let Some(i) = records.next_index(m, next)? {
        let p = records.element_addr(m, i)?;
        m.set_u8(p + 2, 0)?;
        m.set_i32(p + 8, -1)?;
        next = i + 1;
    }
    Ok(())
}

struct Cells(u32);
impl Cells {
    fn find(m: &dyn GuestMemory) -> Option<Self> {
        let sc = m.u32(points::SCENARIO.base).ok()?;
        if sc == 0 {
            return None;
        }
        let count = m.u32(sc + 0x1c0).ok()?;
        if !(1..=hs::MAX_DEFINITIONS as u32).contains(&count) {
            return None;
        }
        let defs = m.u32(sc + 0x1c4).ok()?;
        let mut label = [0; 32];
        // Up to four AI markers follow ours: hooks, timers, teleport and perception.
        let index = (count.saturating_sub(5)..count).rev().find(|&i| {
            m.read(defs + i * 40, &mut label).is_ok()
                && label[..MARKER.len()] == *MARKER.as_bytes()
                && label[MARKER.len()] == 0
        })?;
        let pool = m.u32(hs_pool::GLOBALS).ok()?;
        if pool == 0 || m.u32(pool + layout::HIGH_WATER).ok()? < hs_pool::EXTERNALS + count {
            return None;
        }
        let data = m.u32(pool + layout::DATA).ok()? + hs_pool::EXTERNALS * 8 + 4;
        let base = m.u32(data + index * 8).ok()?;
        if base.checked_add(Field::ALL.len() as u32)? > index
            || m.read(defs + base * 40, &mut label).is_err()
            || label.split(|b| *b == 0).next()? != h1_contract::cinematics::ACTIVE_NAME.as_bytes()
        {
            return None;
        }
        Some(Self(data + base * 8))
    }

    fn word(&self, m: &dyn GuestMemory, f: Field) -> Result<u32, MemFault> {
        m.u32(self.0 + (f as u32) * 8)
    }

    fn reflection(&self, m: &dyn GuestMemory) -> Option<[f32; 4]> {
        use Field::*;
        let mut rgba = [0.; 4];
        for (v, f) in rgba
            .iter_mut()
            .zip([Reflect0, Reflect1, Reflect2, Reflect3])
        {
            *v = f32::from_bits(self.word(m, f).ok()?);
        }
        rgba.iter().any(|v| *v > 0.).then_some(rgba)
    }
}

pub fn reflection_active(m: &dyn GuestMemory) -> bool {
    reflection_tint(m).is_some()
}

/// The script's `rasterizer_model_ambient_reflection_tint` (red, green,
/// blue, strength) while it is set: H1 0x709d3 gives the model reflection
/// ramp this one value at both ends. `None` while the script leaves the
/// authored reflection alone.
pub fn reflection_tint(m: &dyn GuestMemory) -> Option<[f32; 4]> {
    Cells::find(m).and_then(|c| c.reflection(m))
}

/// Where the facing/grazing ramp starts in a converted model reflection
/// shader's colours: they end in the saved copy of the ramp and
/// `MODEL_REFLECTION_SIGNATURE` (`h1_convert::shad`). `None` for any
/// other shader.
fn reflection_start(sp: &tags::shader::ShaderPostprocess) -> Option<usize> {
    use h1_contract::shader::{MODEL_REFLECTION_SIGNATURE, model_reflection_start};
    (sp.colors.last() == Some(&MODEL_REFLECTION_SIGNATURE))
        .then(|| sp.colors.len().checked_sub(5))
        .flatten()
        .and_then(model_reflection_start)
}

/// Whether a converted shader is a Halo 1 model reflection.
pub fn is_model_reflection(sp: &tags::shader::ShaderPostprocess) -> bool {
    reflection_start(sp).is_some()
}

/// Gives a model reflection shader `tint` at both ends of its
/// facing-angle ramp: the facing and grazing colours, and for the
/// eight-colour layout the vectors that carry the same four values (rows
/// 6 to 9: tint at facing and grazing, strength at both). The saved copy
/// is left alone. Returns whether `sp` is a model reflection.
pub fn tint_model_reflection(sp: &mut tags::shader::ShaderPostprocess, tint: [f32; 4]) -> bool {
    let Some(first) = reflection_start(sp) else {
        return false;
    };
    let [r, g, b, a] = tint;
    let channel = |x: f32| (x.clamp(0., 1.) * 255.).round() as u32;
    let rgb = channel(r) << 16 | channel(g) << 8 | channel(b);
    let words = [rgb, rgb, channel(a) << 24, channel(a) << 24];
    for (i, word) in words.into_iter().enumerate() {
        sp.colors[first + i] = word;
        if first == 4 {
            if let Some(row) = sp.vectors.get_mut(6 + i) {
                *row = if i < 2 { [r, g, b, 0.] } else { [0., 0., 0., a] };
            }
        }
    }
    true
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(any(test, feature = "gpu")), allow(dead_code))]
struct Frame {
    passes: u16,
    kernel: i16,
    radius: f32,
    light: f32,
    desat: f32,
    tint: [f32; 3],
    filtered: bool,
    video: bool,
    gain: f32,
    noise: f32,
    tick: u32,
}

#[cfg_attr(not(any(test, feature = "gpu")), allow(dead_code))]
fn fraction(tick: u32, start: u32, seconds: f32) -> f32 {
    if seconds <= 0. {
        return 1.;
    }
    ((tick.wrapping_sub(start) as i32 as f32) / (30. * seconds)).clamp(0., 1.)
}

#[cfg_attr(not(any(test, feature = "gpu")), allow(dead_code))]
impl Frame {
    fn read(m: &dyn GuestMemory) -> Option<Self> {
        use Field::*;
        let cell = Cells::find(m)?;
        let word = |f| cell.word(m, f).ok();
        let real = |f| word(f).map(f32::from_bits);
        let boolean = |f| word(f).map(|w| w as u8 != 0);
        if !boolean(Active)? {
            return None;
        }
        let clock = m.u32(points::GAME_TIME.base).ok()?;
        let tick = m.u32(clock + 8).ok()?;
        let blur = fraction(tick, word(BlurTick)?, real(BlurSeconds)?);
        let filter = fraction(tick, word(FilterTick)?, real(FilterSeconds)?);
        let lerp = |from, to, t| Some(real(from)? * (1. - t) + real(to)? * t);
        let mut tint = [real(Red)?, real(Green)?, real(Blue)?];
        // H1 0x61ba7 compares the three words against the black constant.
        // Its replacement at *0x232f7c is green (0, 1, 0).
        if tint.map(f32::to_bits) == [0; 3] {
            tint = [0., 1., 0.];
        }
        let f = Self {
            passes: word(Passes)? as u16,
            kernel: word(Kernel)? as i16,
            radius: lerp(RadiusFrom, RadiusTo, blur)?,
            light: lerp(LightFrom, LightTo, filter)?,
            desat: lerp(DesatFrom, DesatTo, filter)?,
            tint,
            filtered: boolean(FilterFlag)?,
            video: boolean(Video)?,
            gain: (1 << (word(VideoMode)? as i16).clamp(0, 2)) as f32,
            noise: real(Noise)?,
            tick,
        };
        (f.video || (f.kernel != 0 && f.radius > 0.) || f.light > 0. || f.desat > 0.).then_some(f)
    }
}

/// H1 0x6bc52 samples the render random stream twice for the noise UVs.
/// Seek directly to this tick's pair so both target copies and restored
/// frames see the same phase without advancing the simulation's random seed.
#[cfg_attr(not(any(test, feature = "gpu")), allow(dead_code))]
pub(crate) fn video_offset(tick: u32) -> [f32; 2] {
    use render_bridge::game_random::{RANDOM_A, RANDOM_C};
    let (mut mult, mut add) = (RANDOM_A, RANDOM_C);
    let mut seed = 0u32;
    let mut steps = tick.wrapping_mul(2);
    while steps != 0 {
        if steps & 1 != 0 {
            seed = seed.wrapping_mul(mult).wrapping_add(add);
        }
        add = add.wrapping_mul(mult.wrapping_add(1));
        mult = mult.wrapping_mul(mult);
        steps >>= 1;
    }
    std::array::from_fn(|_| {
        seed = seed.wrapping_mul(RANDOM_A).wrapping_add(RANDOM_C);
        (seed >> 16) as f32 / 65535.
    })
}

#[cfg(feature = "gpu")]
impl Frame {
    fn request(self, mem: &dyn GuestMemory) -> Option<cinematic_pass::Request> {
        let map = self
            .video
            .then(|| crate::health::loaded_map_name(mem).ok())
            .flatten();
        if self.video && map.is_none() {
            return None;
        }
        Some(cinematic_pass::Request {
            params: cinematic_pass::Params {
                passes: self.passes,
                kernel: self.kernel,
                radius: self.radius,
                light: self.light,
                desat: self.desat,
                tint: self.tint,
                filtered: self.filtered,
                video: self.video,
                gain: self.gain,
                noise: self.noise,
                shift: if self.video { video_offset(self.tick) } else { [0.; 2] },
            },
            map,
            bitmaps: h1_contract::cinematics::VIDEO_BITMAPS,
        })
    }
}

/// The Halo 1 script's reflection tint and the converted shaders it applies to,
/// as `game-render`'s `cinematic_pass` reads them.
#[cfg(feature = "gpu")]
struct Reflection;

#[cfg(feature = "gpu")]
impl ReflectionTint for Reflection {
    fn tint(&self, m: &dyn GuestMemory) -> Option<[f32; 4]> {
        reflection_tint(m)
    }
    fn is_model_reflection(&self, sp: &tags::shader::ShaderPostprocess) -> bool {
        is_model_reflection(sp)
    }
    fn tint_model_reflection(&self, sp: &mut tags::shader::ShaderPostprocess, tint: [f32; 4]) -> bool {
        tint_model_reflection(sp, tint)
    }
}

/// The campaign reset at 0x13bf60 starts Halo 2 maps fully letterboxed.
/// A converted campaign can take its opening checkpoint before its first
/// cinematic_start and skip the entire scene, including cinematic_stop.
/// Give that checkpoint a gameplay frame. Subsequent framing belongs to
/// the map scripts, including a deliberate letterbox outside a cinematic.
fn prepare_letterbox(m: &mut runtime::Guest) -> Result<(), runtime::GuestFault> {
    use engine::game_seam::clock::{BLOCK, RISING};

    if !crate::h1_script_builtins::converted_campaign(m) {
        return Ok(());
    }
    let block = m.u32(BLOCK)?;
    // A console evaluation can also initialise the VM. Leave an active
    // scene, a skip in progress or a partially animated frame alone.
    if block != 0 && m.u8(block + 5)? == 0 && m.u8(block + engine::cinematic_skip::SKIP)? == 0
        && m.u8(block + RISING)? == 1 && m.u32(block)? == 1.0f32.to_bits()
    {
        m.set_u8(block + RISING, 0)?;
        m.set_u32(block, 0)?;
    }
    Ok(())
}

/// Registers the reflection tint with `game-render` and the screen
/// effect's draw with the frame step (`render_bridge::late_seam`, run where
/// the guest's `render_screen_effects` was called; the guest entry is left
/// out of the lift, so no hook sits on it).
pub fn hooks(b: &mut hooks::Builder) {
    b.raw()
        .before(&points::HS_NEW_MAP, "Set the Halo 1 opening frame", |call| {
            prepare_letterbox(&mut call.ctx.memory())?;
            Ok(hooks::Flow::Continue)
        })
        .after_feature("campaign-squad-pools")
        .context_only();
    #[cfg(feature = "gpu")]
    register_render_pass();
}

#[cfg(feature = "gpu")]
fn register_render_pass() {
    cinematic_pass::install_reflection(&Reflection);
    render_bridge::late_seam::before_screen_effects(
        FEATURE,
        std::sync::Arc::new(|m: &mut dyn GuestMemory| {
            if let Some(frame) = Frame::read(&*m) {
                if let Some(request) = frame.request(&*m) {
                    cinematic_pass::draw(m, request);
                }
            }
        }),
    );
}
