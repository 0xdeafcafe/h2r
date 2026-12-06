//! The renderer's size-bound targets by kind, for `render.stats`' `targets`
//! (docs/extensions/agent/agent-api-render.md, "render.stats"): the display's
//! set, each eye's and the scope's scratch set, summed. The renderer
//! publishes the table after each display draw.

use std::collections::BTreeMap;
use std::sync::Mutex;

/// One kind of target: how many textures are alive and their bytes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kind {
    pub count: u64,
    pub bytes: u64,
}

/// The kinds' table: `scene`, `game`, `unbound_depth`, `reflection`,
/// `stereo`, `clouds`, and `sets` (the live target sets: the display's,
/// each eye's, the scope's; no bytes).
pub type Table = BTreeMap<&'static str, Kind>;

static TABLE: Mutex<Option<Table>> = Mutex::new(None);

/// Replaces the published table.
pub fn publish(table: Table) {
    *TABLE.lock().unwrap_or_else(|e| e.into_inner()) = Some(table);
}

/// The last published table; `None` before the first display draw.
pub fn snapshot() -> Option<Table> {
    TABLE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The bytes of a texture of `size` texels per layer, `levels` mips and
/// `layers` layers.
pub fn texture_bytes(format: wgpu::TextureFormat, size: (u32, u32), levels: u32, layers: u32) -> u64 {
    let texel = u64::from(format.block_copy_size(None).unwrap_or(8));
    let mut total = 0u64;
    for level in 0..levels.max(1) {
        let (w, h) = ((size.0 >> level).max(1), (size.1 >> level).max(1));
        total += u64::from(w) * u64::from(h) * texel;
    }
    total * u64::from(layers.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_texture_counts_every_level_and_layer() {
        let f = wgpu::TextureFormat::Rgba8Unorm;
        assert_eq!(texture_bytes(f, (4, 4), 1, 1), 64);
        assert_eq!(texture_bytes(f, (4, 4), 3, 1), 64 + 16 + 4);
        assert_eq!(texture_bytes(f, (4, 4), 1, 2), 128);
    }
}
