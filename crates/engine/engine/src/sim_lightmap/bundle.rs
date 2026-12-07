//! Our lightmap bundle under the object lighting query
//! (docs/engine/native-render/objects/native-objects.md, "Object
//! lighting"; docs/engine/native-render/lighting/gpu-lightmaps.md, "What
//! layer 3 draws"). The frame's refresh of a root's record (`0x0003dfe0`,
//! [`crate::render::object_lighting::refresh`]) samples the lightmap page
//! once under the object, as retail does; where the active BSP has a bundle
//! and the Lightmaps row is Rebaked, that sample's light colour is the
//! bundle's at the same page and coordinates instead of the page's texel.
//! Everything else the sample gives (its result, the normal, the base
//! colour) stays retail's.
//!
//! The game side installs a [`PageLight`] when a bundle is ready for the
//! BSP (or, under Lighting Dynamic, the live sky term where the BSP has
//! none) and removes it at the next BSP load. The light is told the
//! sample's world point (the object's centre the rays start from,
//! [`note_point`]), so a light that is not read from the page (Dynamic's
//! sky visibility) can be taken there. Only calls inside a
//! [`render_scope`] read it: the tick's own samples (the effects' records,
//! `super::tick_sample`) stay retail's, so the simulation is the same under
//! every value of the row.
//!
//! A record keeps its sample while its object stands still (the refresh
//! takes a new one only after a move), so a sample taken before the
//! bundle answered, or under the other value of the row, would stay. The
//! render's pass therefore watches what answers ([`state`]) and, when that
//! changes, has every record sampled before the change sampled again
//! ([`Epoch`]; `render_bridge`'s light pass,
//! `engine::render::object_lighting::refresh::forget_before`). Under the
//! Retail row nothing answers, the state never changes, and the pass is
//! retail's.

use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};

/// A bundle's light at a lightmap page's coordinates.
pub trait PageLight: Send + Sync {
    /// The light colour at (`u`, `v`) of retail lightmap page `page` on the
    /// flat normal, or `None` where the bundle does not answer (no such
    /// page, or the Lightmaps row is Retail). `point` is the world point
    /// the sample is taken for (the object's centre), where known.
    fn light(&self, page: i32, u: f32, v: f32, point: Option<[f32; 3]>) -> Option<[f32; 3]>;

    /// Whether it answers now (the Lightmaps row's Rebaked): what
    /// [`state`] reads.
    fn answers(&self) -> bool {
        true
    }

    /// Which of its lights it gives now (0 to 3; Lighting Dynamic's live
    /// light and the baked one are two): a change is a change of [`state`],
    /// so every record is sampled again.
    fn variant(&self) -> u8 {
        0
    }
}

static INSTALLED: RwLock<Option<Arc<dyn PageLight>>> = RwLock::new(None);
/// Counts [`install`] calls: each installed light is its own source.
static GENERATION: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static RENDER: Cell<bool> = const { Cell::new(false) };
    /// The world point this thread's sample is taken for ([`note_point`]).
    static POINT: Cell<Option<[f32; 3]>> = const { Cell::new(None) };
}

/// Notes the world point the samples this thread takes next are for (the
/// object's centre, `object::Run::directions`), `None` once they are taken.
pub(crate) fn note_point(point: Option<[f32; 3]>) {
    POINT.set(point.filter(|p| p.iter().all(|c| c.is_finite())));
}

/// Installs the active BSP's bundle light, or removes it (`None`).
pub fn install(light: Option<Arc<dyn PageLight>>) {
    let mut installed = INSTALLED.write().unwrap_or_else(|e| e.into_inner());
    GENERATION.fetch_add(1, Ordering::Relaxed);
    *installed = light;
}

/// What a render sample's light comes from now: the installed light's
/// generation while it answers, `None` while the retail page's stands (no
/// light installed, or the Lightmaps row is Retail).
pub fn state() -> Option<u64> {
    let installed = INSTALLED.read().unwrap_or_else(|e| e.into_inner());
    let light = installed.as_ref()?;
    light.answers().then(|| GENERATION.load(Ordering::Relaxed) * 4 + u64::from(light.variant() & 3))
}

/// The frame from which samples are taken under the current [`state`]:
/// a record sampled before it took its light from another source and is
/// sampled again. Fed the state once a pass.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Epoch {
    state: Option<u64>,
    since: Option<u32>,
}

impl Epoch {
    pub const fn new() -> Self {
        Self { state: None, since: None }
    }

    /// Takes the pass's `state` on `frame`; the frame the current state
    /// began on, `None` while it has not changed since the first pass.
    pub fn observe(&mut self, state: Option<u64>, frame: u32) -> Option<u32> {
        if state != self.state {
            self.state = state;
            self.since = Some(frame);
        }
        self.since
    }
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
    installed.light(page, u, v, POINT.get()).filter(|c| c.iter().all(|x| x.is_finite()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The first pass under no bundle sets no epoch; a bundle that starts
    /// answering, stops (the row to Retail) or is replaced each starts one
    /// on the frame the pass sees it.
    #[test]
    fn the_epoch_starts_where_the_answering_light_changes() {
        let mut e = Epoch::default();
        assert_eq!(e.observe(None, 10), None);
        assert_eq!(e.observe(None, 11), None);
        assert_eq!(e.observe(Some(1), 12), Some(12));
        assert_eq!(e.observe(Some(1), 40), Some(12));
        assert_eq!(e.observe(None, 41), Some(41));
        assert_eq!(e.observe(Some(2), 50), Some(50));
    }
}
