//! A particle system's tag-built parts (docs/engine/native-render/objects/native-particles.md,
//! "The frame graph's particle stage"): its `Definition` and sprites from
//! the `prt3` tag and its bitmap's sprite sequences in guest memory,
//! once a map ([`Definitions`]). `native_particle_systems` builds each
//! walk batch's system from them; every refusal is a named cause.

use std::collections::HashMap;
use std::sync::Arc;

use guest_layout::memory::GuestMemory;
use engine::function_eval::constant::BYTE;
use engine::particle_emission::constant::{ANGLE, SPIN, TINT};
use native_render::particle_definition::{self as pd, Image, Sheet};
use native_render::particle_mirror::Key;
use native_render::particle_system::{Definition, Sprite};
use tags::effects::function::Tables;
use tags::effects::particle::Particle;
use tags::effects::{Ctx, EffectTag};

/// A system's tag-built parts: its definition (the tag's; the callback's
/// tint and size are the [`Key`]'s, [`native_render::particle_mirror::owned`]) and its sprites.
#[derive(Debug, PartialEq)]
pub(crate) struct Built {
    pub definition: Definition,
    pub sprites: Vec<Sprite>,
    /// The bitmap's sprites as the guest holds them, for a draw that moves
    /// them (`native_render::sprite_stack`).
    pub sheet: Option<Sheet>,
}

/// The systems built this map, by tag: the definition `[draw]` and the
/// bitmap `[draw + 4]`. A refusal is kept as well, so a tag that cannot
/// be built is read once. A new map (`native_map_work::generation`) lets
/// them all go: the addresses are the map's.
pub(crate) struct Definitions<T = Built> {
    generation: Option<u64>,
    built: HashMap<(u32, u32), Result<Arc<T>, &'static str>>,
}

impl<T> Default for Definitions<T> {
    fn default() -> Self {
        Self { generation: None, built: HashMap::new() }
    }
}

impl<T> Definitions<T> {
    /// Looks up a system accepted by the walk without changing the map cache.
    pub(crate) fn cached(&self, generation: u64, key: &Key) -> Option<&T> {
        if self.generation != Some(generation) {
            return None;
        }
        self.built.get(&(key.definition, key.bitmap))?.as_ref().ok().map(Arc::as_ref)
    }

    /// `key`'s system, built by `build` the first time this map.
    pub(crate) fn get(
        &mut self,
        generation: u64,
        key: &Key,
        build: impl FnOnce() -> Result<T, &'static str>,
    ) -> Result<Arc<T>, &'static str> {
        if self.generation != Some(generation) {
            self.generation = Some(generation);
            self.built.clear();
        }
        self.built.entry((key.definition, key.bitmap)).or_insert_with(|| build().map(Arc::new)).clone()
    }
}

/// The guest's memory as the effects decoders read a tag.
struct Guest<'a>(&'a dyn GuestMemory);

impl tags::effects::Memory for Guest<'_> {
    fn read(&mut self, address: u32, len: usize) -> tags::Result<Vec<u8>> {
        self.0.bytes(address, len).map_err(|_| tags::Error::Bounds { address, size: len as u64 })
    }
}

/// Sequences a bitmap may hold, and sprites a sequence, before it is
/// taken for a bad read.
const SEQUENCES: u32 = 256;
const SPRITES: u32 = 1024;

/// The sprite sequences of the bitmap at `bitmap` as the callback reads
/// them (`engine::particle_emission`'s step 3): type 3 at `+0`, the
/// sequences at `+0x3c` (0x3c bytes each), each one's sprites at `+0x34`
/// (0x20 bytes each, the window at `+8`, the registration at `+0x18`).
/// `None`: no bitmap, or not a sprites bitmap.
pub(crate) fn sheet(m: &dyn GuestMemory, bitmap: u32) -> Result<Option<Sheet>, &'static str> {
    if bitmap == 0 {
        return Ok(None);
    }
    let unread = |_| "bitmap_unread";
    if m.u16(bitmap).map_err(unread)? != pd::SPRITES {
        return Ok(None);
    }
    let (count, at) = (m.u32(bitmap + 0x3c).map_err(unread)?, m.u32(bitmap + 0x40).map_err(unread)?);
    if count > SEQUENCES {
        return Err("bitmap_sequences");
    }
    let mut sequences = Vec::with_capacity(count as usize);
    for s in 0..count {
        let sequence = at.wrapping_add(s * 0x3c);
        let (n, sprites) = (m.u32(sequence + 0x34).map_err(unread)?, m.u32(sequence + 0x38).map_err(unread)?);
        if n > SPRITES {
            return Err("bitmap_sprites");
        }
        let mut row = Vec::with_capacity(n as usize);
        for k in 0..n {
            let sprite = sprites.wrapping_add(k * 0x20);
            let f = |o: u32| m.f32(sprite + o).map_err(unread);
            row.push(Sprite {
                window: [f(8)?, f(0xc)?, f(0x10)?, f(0x14)?],
                registration: [f(0x18)?, f(0x1c)?],
                _pad: [0.0; 2],
            });
        }
        sequences.push(row);
    }
    Ok(Some(Sheet { sequences }))
}

/// The image (`+0` of each sprite) every sprite of the bitmap at `bitmap`
/// sits on, in the shape of [`sheet`]'s sequences; empty unless it is a
/// sprites bitmap.
pub(crate) fn sprite_pages(m: &dyn GuestMemory, bitmap: u32) -> Result<Vec<Vec<u16>>, &'static str> {
    let unread = |_| "bitmap_unread";
    if bitmap == 0 || m.u16(bitmap).map_err(unread)? != pd::SPRITES {
        return Ok(Vec::new());
    }
    let (count, at) = (m.u32(bitmap + 0x3c).map_err(unread)?, m.u32(bitmap + 0x40).map_err(unread)?);
    if count > SEQUENCES {
        return Err("bitmap_sequences");
    }
    let mut out = Vec::with_capacity(count as usize);
    for s in 0..count {
        let sequence = at.wrapping_add(s * 0x3c);
        let (n, sprites) = (m.u32(sequence + 0x34).map_err(unread)?, m.u32(sequence + 0x38).map_err(unread)?);
        if n > SPRITES {
            return Err("bitmap_sprites");
        }
        out.push((0..n).map(|k| m.u16(sprites.wrapping_add(k * 0x20)).map_err(unread)).collect::<Result<Vec<_>, _>>()?);
    }
    Ok(out)
}

/// `key`'s system from its tag and bitmap in guest memory, with the
/// image's rotation scale and spin and the engine's function tables.
pub(crate) fn build(m: &dyn GuestMemory, key: &Key) -> Result<Built, &'static str> {
    let tag = Particle::decode_at(&mut Ctx::new(&mut Guest(m)), key.definition).map_err(|_| "tag_unread")?;
    let sheet = sheet(m, key.bitmap)?;
    let image = Image {
        angle_scale: m.f32(ANGLE).map_err(|_| "unreadable")?,
        spin: m.f32(SPIN).map_err(|_| "unreadable")?,
        tint_scale: m.f32(BYTE).map_err(|_| "unreadable")? * 255.0 * m.f32(TINT).map_err(|_| "unreadable")?,
        tables: Tables::engine(),
    };
    let definition = pd::definition(&tag, sheet.as_ref(), &image).map_err(|r| r.name())?;
    Ok(Built { definition, sprites: sheet.as_ref().map(|s| s.sprites()).unwrap_or_default(), sheet })
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    const TAG: u32 = 0x1100;
    const BITMAP: u32 = 0x1400;

    fn key(definition: u32, bitmap: u32) -> Key {
        Key { definition, bitmap, tint: [1f32.to_bits(); 4], size: 1f32.to_bits() }
    }

    #[test]
    fn a_system_is_built_once_a_map_by_tag_and_its_refusal_is_kept() {
        let mut d = Definitions::<u32>::default();
        let mut builds = 0;
        let a = key(TAG, BITMAP);
        for _ in 0..3 {
            assert!(d.get(1, &a, || { builds += 1; Ok(7) }).is_ok());
        }
        assert_eq!(builds, 1, "one build a tag");
        // The callback's tint and size are not the tag's: the same system.
        let tinted = Key { tint: [0.5f32.to_bits(); 4], ..a };
        assert!(d.get(1, &tinted, || { builds += 1; Ok(7) }).is_ok());
        assert_eq!(builds, 1);
        // Another bitmap is another system.
        let other = key(TAG, BITMAP + 0x100);
        assert_eq!(d.get(1, &other, || { builds += 1; Err("no_function") }), Err("no_function"));
        assert_eq!(d.get(1, &other, || { builds += 1; Ok(7) }), Err("no_function"), "a refusal is read once");
        assert_eq!(builds, 2);
        // A new map builds again.
        assert!(d.get(2, &other, || { builds += 1; Ok(7) }).is_ok());
        assert_eq!(builds, 3);
    }

    #[test]
    fn a_zeroed_tag_is_refused_for_its_missing_functions_and_a_bitmap_not_of_sprites_has_no_sheet() {
        let mut m = FlatMemory::new(0, 0x0050_0000);
        m.set_u32(ANGLE, 1f32.to_bits()).unwrap();
        m.set_u32(SPIN, 0).unwrap();
        m.set_u32(BYTE, (1.0f32 / 255.0).to_bits()).unwrap();
        m.set_u32(TINT, 2f32.to_bits()).unwrap();
        assert_eq!(build(&m, &key(TAG, 0)).err(), Some("no_function"));
        // Type 0: not a sprites bitmap.
        assert_eq!(sheet(&m, BITMAP), Ok(None));
        // A sprites bitmap with one sequence of one sprite.
        m.set_u16(BITMAP, pd::SPRITES).unwrap();
        m.set_u32(BITMAP + 0x3c, 1).unwrap();
        m.set_u32(BITMAP + 0x40, 0x2000).unwrap();
        m.set_u32(0x2000 + 0x34, 1).unwrap();
        m.set_u32(0x2000 + 0x38, 0x3000).unwrap();
        for (i, v) in [0.0f32, 0.5, 0.25, 0.75, 0.5, 0.5].into_iter().enumerate() {
            m.set_u32(0x3000 + 8 + 4 * i as u32, v.to_bits()).unwrap();
        }
        let s = sheet(&m, BITMAP).unwrap().unwrap();
        assert_eq!(s.sequences.len(), 1);
        assert_eq!(s.sequences[0][0].window, [0.0, 0.5, 0.25, 0.75]);
        assert_eq!(s.sequences[0][0].registration, [0.5, 0.5]);
        // The image the sprite sits on is its first word.
        m.set_u16(0x3000, 1).unwrap();
        assert_eq!(sprite_pages(&m, BITMAP), Ok(vec![vec![1]]));
        // A count past the bound is a bad read.
        m.set_u32(BITMAP + 0x3c, SEQUENCES + 1).unwrap();
        assert_eq!(sheet(&m, BITMAP).err(), Some("bitmap_sequences"));
    }
}
