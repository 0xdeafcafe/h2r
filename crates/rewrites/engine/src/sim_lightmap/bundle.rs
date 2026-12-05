//! Our lightmap bundle under the object lighting query
//! (docs/rewrites/native-render/objects/native-objects.md, "Object
//! lighting"; docs/rewrites/native-render/lighting/gpu-lightmaps.md, "What
//! layer 3 draws"). The frame's refresh of a root's record (`0x0003dfe0`,
//! [`crate::render::object_lighting::refresh`]) samples the lightmap page
//! once under the object, as retail does; where the active BSP has a bundle
//! and the Lightmaps row is Rebaked, that sample's light colour is the
//! bundle's at the same page and coordinates instead of the page's texel.
//! Everything else the sample gives (its result, the normal, the base
//! colour) stays retail's.
//!
//! The game side installs a [`PageLight`] when a bundle is ready for the
//! BSP and removes it at the next BSP load. Only calls inside a
//! [`render_scope`] read it: the tick's own samples (the effects' records,
//! `super::tick_sample`) stay retail's, so the simulation is the same under
//! every value of the row.

use std::cell::Cell;
use std::sync::{Arc, RwLock};

/// A bundle's light at a lightmap page's coordinates.
pub trait PageLight: Send + Sync {
    /// The light colour at (`u`, `v`) of retail lightmap page `page` on the
    /// flat normal, or `None` where the bundle does not answer (no such
    /// page, or the Lightmaps row is Retail).
    fn light(&self, page: i32, u: f32, v: f32) -> Option<[f32; 3]>;
}

static INSTALLED: RwLock<Option<Arc<dyn PageLight>>> = RwLock::new(None);

thread_local! {
    static RENDER: Cell<bool> = const { Cell::new(false) };
}

/// Installs the active BSP's bundle light, or removes it (`None`).
pub fn install(light: Option<Arc<dyn PageLight>>) {
    *INSTALLED.write().unwrap_or_else(|e| e.into_inner()) = light;
}

/// Whether a bundle light is installed.
pub fn installed() -> bool {
    INSTALLED.read().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// Holds [`render_scope`]'s value until it is dropped.
pub struct RenderScope(bool);

impl Drop for RenderScope {
    fn drop(&mut self) {
        RENDER.set(self.0);
    }
}

/// Until the result is dropped, this thread's lightmap samples are the
/// render's: they read the installed bundle light.
pub fn render_scope() -> RenderScope {
    RenderScope(RENDER.replace(true))
}

/// The installed bundle's light for a sample in a [`render_scope`].
pub(crate) fn light(page: i32, u: f32, v: f32) -> Option<[f32; 3]> {
    if !RENDER.get() {
        return None;
    }
    let installed = INSTALLED.read().unwrap_or_else(|e| e.into_inner()).clone()?;
    installed.light(page, u, v).filter(|c| c.iter().all(|x| x.is_finite()))
}
