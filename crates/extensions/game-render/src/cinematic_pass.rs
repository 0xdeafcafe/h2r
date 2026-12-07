//! The seam for a game's cinematic screen pass and model reflection tint
//! (docs/dev/multi-game.md). A game's runtime reads its script's cells and
//! hands this crate what to draw: [`install_reflection`] registers the
//! reflection tint the object and first-person draws read, [`Request`] is
//! one frame's screen pass for the native post glue
//! (`native_cinematic_glue`), pushed through the draw [`install_draw`]
//! installed.
use guest_layout::memory::GuestMemory;
use std::sync::OnceLock;
#[cfg(feature = "gpu")]
use std::sync::{Arc, Mutex};

/// The model reflection tint a game's script sets, and the shaders it
/// applies to.
pub trait ReflectionTint: Send + Sync {
    /// The script's (red, green, blue, strength) while it is set.
    fn tint(&self, m: &dyn GuestMemory) -> Option<[f32; 4]>;
    /// Whether a converted shader is a model reflection.
    fn is_model_reflection(&self, sp: &tags::shader::ShaderPostprocess) -> bool;
    /// Gives a model reflection shader `tint`; returns whether `sp` is one.
    fn tint_model_reflection(&self, sp: &mut tags::shader::ShaderPostprocess, tint: [f32; 4]) -> bool;
}

static REFLECTION: OnceLock<&'static dyn ReflectionTint> = OnceLock::new();

/// Registers the game's reflection tint; the first registration stays.
pub fn install_reflection(r: &'static dyn ReflectionTint) {
    let _ = REFLECTION.set(r);
}

/// The script's reflection tint while one is registered and set.
pub fn reflection_tint(m: &dyn GuestMemory) -> Option<[f32; 4]> {
    REFLECTION.get()?.tint(m)
}

pub fn reflection_active(m: &dyn GuestMemory) -> bool {
    reflection_tint(m).is_some()
}

/// Whether a converted shader is a model reflection of the registered game.
pub fn is_model_reflection(sp: &tags::shader::ShaderPostprocess) -> bool {
    REFLECTION.get().is_some_and(|r| r.is_model_reflection(sp))
}

/// See [`ReflectionTint::tint_model_reflection`]; false while none is registered.
pub fn tint_model_reflection(sp: &mut tags::shader::ShaderPostprocess, tint: [f32; 4]) -> bool {
    REFLECTION.get().is_some_and(|r| r.tint_model_reflection(sp, tint))
}

/// The pass's parameters, named here so a game crate need not depend on
/// native-render.
#[cfg(feature = "gpu")]
pub use native_render::cinematic_gpu::Params;

/// One frame's pass for the native post glue to draw.
#[cfg(feature = "gpu")]
pub struct Request {
    pub params: Params,
    /// The loaded map, for the video effect's bitmaps.
    pub map: Option<String>,
    /// The tag names of the video effect's mask and noise bitmaps in `map`.
    pub bitmaps: [&'static str; 2],
}

#[cfg(feature = "gpu")]
type Draw = dyn Fn(&mut dyn GuestMemory, Request) + Send + Sync;
#[cfg(feature = "gpu")]
static DRAW: Mutex<Option<Arc<Draw>>> = Mutex::new(None);

/// Installs what draws the pass (`native_cinematic_glue`).
#[cfg(feature = "gpu")]
pub fn install_draw(draw: Arc<Draw>) {
    *DRAW.lock().unwrap_or_else(|e| e.into_inner()) = Some(draw);
}

/// Hands `request` to the installed draw, when there is one.
#[cfg(feature = "gpu")]
pub fn draw(mem: &mut dyn GuestMemory, request: Request) {
    let draw = DRAW.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if let Some(draw) = draw {
        draw(mem, request);
    }
}

/// The video effect's mask and noise bitmaps (`tags`) from map `name`.
#[cfg(feature = "gpu")]
pub fn video_images(name: &str, tags: [&str; 2]) -> Option<[native_render::gpu::Image; 2]> {
    use crate::world_read::decode_image;
    let (mut map, mut files) = crate::native_map::open(name).ok()?;
    let [mask, noise] = tags.map(|tag| {
        let id = map
            .tags()
            .iter()
            .find(|t| t.group == map::FourCC(*b"bitm") && t.name.as_deref() == Some(tag))?
            .id;
        decode_image(&mut map, &mut files, id, 0)
    });
    Some([mask?, noise?])
}
