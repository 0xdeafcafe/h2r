//! Private characters supplied by the loaded map. The layout and glyph
//! pages share one snapshot, including when a resize clears the atlas.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

pub use font::{Glyph, GlyphRecord};
use guest_layout::memory::GuestMemory;

pub type Glyphs = BTreeMap<u16, Glyph>;

/// A game supplies its HUD's inline pictures as decoded ARGB4444 glyphs.
/// Return None if the loaded map does not carry this game's pictures.
pub trait Source: Send + Sync {
    fn name(&self) -> &'static str;
    fn read(&self, mem: &dyn GuestMemory) -> Option<Glyphs>;
}

// Font indices address 16-byte records in a file with 32-bit offsets.
// The high bit leaves map characters distinct from every such record.
const MAP: u32 = 1 << 31;

pub(super) fn index(unit: u16) -> u32 {
    MAP | u32::from(unit)
}

pub(super) fn lookup(map: &Glyphs, index: u32) -> Option<&Glyph> {
    map.get(&u16::try_from(index.checked_sub(MAP)?).ok()?)
}

#[derive(Default)]
struct Registry {
    sources: Vec<&'static dyn Source>,
    cached: Option<(u64, Arc<Glyphs>)>,
}

impl Registry {
    fn read(&mut self, mem: &dyn GuestMemory, generation: u64) -> Option<Arc<Glyphs>> {
        if let Some((loaded, glyphs)) = &self.cached
            && generation == *loaded
        {
            return Some(Arc::clone(glyphs));
        }
        self.cached = None;
        // Loading screens can ask before the scenario is resident.
        // Only cache an answer from a map a source actually recognised.
        let glyphs = Arc::new(self.sources.iter().find_map(|s| s.read(mem))?);
        self.cached = Some((generation, Arc::clone(&glyphs)));
        Some(glyphs)
    }
}

static REGISTRY: Mutex<Registry> = Mutex::new(Registry {
    sources: Vec::new(),
    cached: None,
});

pub fn register(source: &'static dyn Source) {
    let mut registry = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    if !registry.sources.iter().any(|s| s.name() == source.name()) {
        registry.sources.push(source);
        registry.cached = None;
    }
}

pub(crate) fn current(mem: &dyn GuestMemory) -> Option<Arc<Glyphs>> {
    REGISTRY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .read(mem, render_bridge::native_map_work::generation())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    #[test]
    fn a_map_reload_discards_its_glyphs_and_an_early_read_can_retry() {
        struct Loaded;
        impl Source for Loaded {
            fn name(&self) -> &'static str {
                "test"
            }
            fn read(&self, mem: &dyn GuestMemory) -> Option<Glyphs> {
                (mem.u32(0).ok()? != 0).then(Glyphs::new)
            }
        }
        let mut registry = Registry {
            sources: vec![&Loaded],
            cached: None,
        };
        let mut mem = FlatMemory::new(0, 4);
        assert!(registry.read(&mem, 1).is_none());
        mem.set_u32(0, 1).unwrap();
        let first = registry.read(&mem, 1).unwrap();
        assert!(Arc::ptr_eq(&first, &registry.read(&mem, 1).unwrap()));
        mem.set_u32(0, 0).unwrap();
        assert!(registry.read(&mem, 2).is_none());
    }
}
