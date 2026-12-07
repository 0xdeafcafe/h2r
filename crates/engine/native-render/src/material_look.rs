//! The renderer's side of the material looks
//! (docs/engine/native-render/material-look.md): the per-shader gains a
//! package's `material-look` item sets (`game_render::material_look_package`),
//! and the weight that makes them draw only under Lighting Evolved and
//! Dynamic.
//!
//! | Piece | What it is |
//! |---|---|
//! | [`add_look`], [`clear`], [`shine_of`] | the map's shaders' gains, by shader tag index |
//! | [`shine_scope`], [`scoped`] | the gains the passes this thread compiles are built with (`PixelOptions::shine`) |
//! | [`note_lighting`], [`weight`] | the Lighting the last walk drew, and the frame's weight (0 under Retail) |
//!
//! The gains are part of the compiled program; the weight is a uniform
//! (`PixelUniforms::tex_scale[0][2]`, `program::frame_pixel`), so Retail
//! draws the same program as retail's colour exactly and a Lighting change
//! recompiles nothing.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use map::TagId;
use shaders::psh::Shine;

use crate::lighting::Lighting;

/// The map's looks: shader tag index (the datum's low half, as
/// `tags_material::Material::uses` matches) to its gains.
static LOOKS: Mutex<Option<HashMap<u16, Shine>>> = Mutex::new(None);
/// Whether the Lighting the last walk drew applies looks ([`note_lighting`]).
static ACTIVE: AtomicBool = AtomicBool::new(false);

/// Whether frames drawn under `lighting` draw material looks: Evolved
/// (`Lighting::Vibey`) and Dynamic, as the glow lights
/// ([`crate::glow_lights::emits`]). Retail, and the relight review values,
/// stay retail.
pub fn applies(lighting: Lighting) -> bool {
    crate::glow_lights::emits(lighting)
}

/// The frame graph's walk notes the Lighting it draws under.
pub fn note_lighting(lighting: Lighting) {
    ACTIVE.store(applies(lighting), Ordering::Relaxed);
}

/// The weight of a look in the frame being drawn: 1 where the last walk's
/// Lighting applies looks, 0 under Retail.
pub fn weight() -> f32 {
    if ACTIVE.load(Ordering::Relaxed) { 1.0 } else { 0.0 }
}

/// `PixelUniforms::tex_scale[0][2]` for the frame: `1 - weight`, so the
/// uniform's default 1 is weight 0 (`PixelOptions::shine`).
pub fn weight_lane() -> f32 {
    1.0 - weight()
}

/// Gives the shader tag `shader` the gains `shine` (a map load's models
/// register each material a look takes); neutral gains are left out.
pub fn add_look(shader: TagId, shine: Shine) {
    if shine.is_neutral() {
        return;
    }
    LOOKS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(shader.0 as u16, shine);
}

/// Drops the last map's looks (a map load starts again).
pub fn clear() {
    *LOOKS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// The gains of the shader tag `shader`, when the map's looks name it.
pub fn shine_of(shader: TagId) -> Option<Shine> {
    LOOKS.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&(shader.0 as u16)).copied()
}

thread_local! {
    /// The gains the passes this thread now compiles carry ([`shine_scope`]).
    static SHINE: std::cell::Cell<Option<Shine>> = const { std::cell::Cell::new(None) };
}

/// Holds [`shine_scope`]'s value until it is dropped.
pub struct ShineScope(Option<Shine>);

impl Drop for ShineScope {
    fn drop(&mut self) {
        SHINE.set(self.0);
    }
}

/// Until the result is dropped, the passes this thread compiles carry
/// `shine` (`PixelOptions::shine`).
pub fn shine_scope(shine: Option<Shine>) -> ShineScope {
    ShineScope(SHINE.replace(shine))
}

/// The gains the passes this thread now compiles carry.
pub fn scoped() -> Option<Shine> {
    SHINE.get()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GAINS: Shine = Shine { specular: 1500, gloss: 1000, reflection: 1300 };

    #[test]
    fn evolved_and_dynamic_apply_looks_and_retail_does_not() {
        assert!(applies(Lighting::Vibey));
        assert!(applies(Lighting::Dynamic));
        assert!(!applies(Lighting::Retail));
        note_lighting(Lighting::Dynamic);
        assert_eq!((weight(), weight_lane()), (1.0, 0.0));
        note_lighting(Lighting::Retail);
        assert_eq!((weight(), weight_lane()), (0.0, 1.0), "the lane's default is retail's");
    }

    #[test]
    fn a_looks_shader_is_found_by_tag_index_and_a_neutral_one_is_left_out() {
        add_look(TagId(0xe123_0042), GAINS);
        add_look(TagId(7), Shine { specular: 1000, gloss: 1000, reflection: 1000 });
        assert_eq!(shine_of(TagId(0x0001_0042)), Some(GAINS), "the datum's salt is not part of the tag");
        assert_eq!(shine_of(TagId(7)), None);
        assert_eq!(shine_of(TagId(8)), None);
        clear();
        assert_eq!(shine_of(TagId(0x42)), None);
    }

    #[test]
    fn the_scope_gives_its_gains_to_this_thread_until_dropped() {
        assert_eq!(scoped(), None);
        {
            let _s = shine_scope(Some(GAINS));
            assert_eq!(scoped(), Some(GAINS));
        }
        assert_eq!(scoped(), None);
    }
}
