//! Supply map-owned glyphs to the native measuring and atlas upload paths.

use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::{
    HUD_GLYPH_CREATE, HUD_GLYPH_FIND, HUD_GLYPH_LOAD, HUD_GLYPH_PIXELS, HUD_GLYPH_PIXELS_READY,
};
use hooks::{Builder, Flow};
use h1_contract::hud::{
    MARKER, MARKER_AT, SILHOUETTE_BASE, SILHOUETTE_LIMIT, SILHOUETTE_SIZE, SILHOUETTES,
};

use super::mission_hud;
#[cfg(feature = "gpu")]
use game_render::hud_overlay::map_glyphs::{self, Glyph, GlyphRecord, Glyphs};

const GLYPH_RECORDS: u32 = 0x0054_d574;

struct Sprite {
    key: u32,
    width: u16,
    height: u16,
    advance: i16,
    x_offset: i16,
    y_offset: i16,
    pixels: u32,
    len: usize,
}

fn sprite(mem: &dyn GuestMemory, tag: u32, index: u32) -> Result<Option<Sprite>, MemFault> {
    if index >= mem.u32(tag + SILHOUETTES)? {
        return Ok(None);
    }
    let rows = mem.u32(tag + SILHOUETTES + 4)?;
    if rows == 0 {
        return Ok(None);
    }
    let row = rows + index * SILHOUETTE_SIZE;
    let width = mem.u16(row + 4)?;
    let height = mem.u16(row + 6)?;
    let len = 2 * usize::from(width) * usize::from(height);
    let pixels = mem.u32(row + 0x14)?;
    let key = mem.u32(row)?;
    if width > 128
        || height > 128
        || !(2..=8192).contains(&len)
        || len as u32 != mem.u32(row + 0x10)?
        || pixels == 0
        || key >> 30 != 2
    {
        return Ok(None);
    }
    Ok(Some(Sprite {
        key,
        width,
        height,
        advance: mem.u16(row + 8)? as i16,
        x_offset: mem.u16(row + 0xa)? as i16,
        y_offset: mem.u16(row + 0xc)? as i16,
        pixels,
        len,
    }))
}

impl Sprite {
    /// The guest still measures the line before the native overlay draws it.
    fn metrics(&self) -> [u8; 16] {
        let mut metrics = [0; 16];
        let fields = [
            self.advance as u16, self.len as u16, self.width, self.height,
            self.x_offset as u16, self.y_offset as u16,
        ];
        for (dst, value) in metrics.chunks_exact_mut(2).zip(fields) {
            dst.copy_from_slice(&value.to_le_bytes());
        }
        metrics
    }

    #[cfg(feature = "gpu")]
    fn decoded(&self, mem: &dyn GuestMemory) -> Result<Glyph, MemFault> {
        let bytes = mem.bytes(self.pixels, self.len)?;
        Ok(Glyph {
            record: GlyphRecord {
                width: self.width,
                height: self.height,
                advance: self.advance,
                x_offset: self.x_offset,
                y_offset: self.y_offset,
                // Already decoded, no stream in the font file.
                data_len: 0,
                data_offset: 0,
            },
            pixels: bytes.as_chunks::<2>().0.iter().copied().map(u16::from_le_bytes).collect(),
        })
    }
}

#[cfg(feature = "gpu")]
struct Silhouettes;

#[cfg(feature = "gpu")]
impl map_glyphs::Source for Silhouettes {
    fn name(&self) -> &'static str {
        super::FEATURE
    }

    fn read(&self, mem: &dyn GuestMemory) -> Option<Glyphs> {
        let tag = mission_hud(mem).ok()??;
        if mem.u32(tag + MARKER_AT).ok()? != MARKER {
            return None;
        }
        let count = mem.u32(tag + SILHOUETTES).ok()?.min(u32::from(SILHOUETTE_LIMIT));
        let mut glyphs = Glyphs::new();
        for index in 0..count {
            if let Ok(Some(sprite)) = sprite(mem, tag, index)
                && let Ok(glyph) = sprite.decoded(mem)
            {
                glyphs.insert(SILHOUETTE_BASE + index as u16, glyph);
            } else {
                render_bridge::gap::once(format_args!("HUD silhouette {index} is unreadable"));
            }
        }
        Some(glyphs)
    }
}

fn glyph(mem: &dyn GuestMemory, unit: u32) -> Result<Option<Sprite>, MemFault> {
    let Some(index) = unit
        .checked_sub(u32::from(SILHOUETTE_BASE))
        .filter(|&index| index < u32::from(SILHOUETTE_LIMIT))
    else {
        return Ok(None);
    };
    let Some(tag) = mission_hud(mem)? else {
        return Ok(None);
    };
    if mem.u32(tag + MARKER_AT)? != MARKER {
        return Ok(None);
    }
    sprite(mem, tag, index)
}

const UNITS: std::ops::Range<u32> =
    SILHOUETTE_BASE as u32..(SILHOUETTE_BASE as u32 + SILHOUETTE_LIMIT as u32);

fn cached(mem: &dyn GuestMemory, datum: u32) -> Result<Option<(u32, Sprite)>, MemFault> {
    let index = datum & 0xffff;
    let array = mem.u32(GLYPH_RECORDS)?;
    if datum == u32::MAX || array == 0 || index >= mem.u32(array + 0x20)? {
        return Ok(None);
    }
    let row = mem.u32(array + 0x44)? + 0x38 * index;
    let key = mem.u32(row + 4)?;
    if key >> 30 != 2 || u32::from(mem.u16(row)?) != datum >> 16 {
        return Ok(None);
    }
    Ok(glyph(mem, mem.u32(row + 8)?)?
        .filter(|sprite| sprite.key == key)
        .map(|sprite| (row, sprite)))
}

pub fn register(b: &mut Builder) {
    #[cfg(feature = "gpu")]
    map_glyphs::register(&Silhouettes);
    b.raw()
        .before(&HUD_GLYPH_FIND, "look up the map glyph cache key", |c| {
            if UNITS.contains(&c.cpu.ecx)
                && let Some(sprite) = glyph(&*c.ctx.memory(), c.cpu.ecx).ok().flatten()
            {
                c.cpu.eax = sprite.key;
            }
            Ok(Flow::Continue)
        })
        .context_only();
    b.raw()
        .before(&HUD_GLYPH_CREATE, "allocate a map glyph cache entry", |c| {
            let sp = c.cpu.esp;
            let mut mem = c.ctx.memory();
            if let Some(sprite) = mem
                .u32(sp + 8)
                .ok()
                .and_then(|unit| glyph(&*mem, unit).ok().flatten())
            {
                let _ = mem.set_u32(sp + 4, sprite.key);
            }
            Ok(Flow::Continue)
        })
        .context_only();
    b.raw()
        .before(&HUD_GLYPH_LOAD, "load the map glyph metrics", |c| {
            let loaded = {
                let mut mem = c.ctx.memory();
                cached(&*mem, c.cpu.eax)
                    .ok()
                    .flatten()
                    .is_some_and(|(row, sprite)| {
                        mem.write(row + 0x1c, sprite.metrics()).is_ok()
                            && mem.set_u32(row + 0x10, 4).is_ok()
                    })
            };
            if loaded {
                c.cpu.eax = 1;
                return c.ret(0).map(Flow::Return);
            }
            Ok(Flow::Continue)
        })
        .context_only();
    b.raw()
        .before(
            &HUD_GLYPH_PIXELS_READY,
            "use the resident map glyph pixels",
            |c| {
                if cached(&*c.ctx.memory(), c.cpu.eax).ok().flatten().is_some() {
                    c.cpu.eax = 1;
                    return c.ret(4).map(Flow::Return);
                }
                Ok(Flow::Continue)
            },
        )
        .context_only();
    // The guest's atlas upload (`0x0001f5c0`, this entry's only caller
    // chain) is pruned. The overlay reads the pixels through Silhouettes.
    // Keep the hook optional so the measuring hooks stay on.
    b.raw()
        .before(
            &HUD_GLYPH_PIXELS,
            "upload the map glyph into the font atlas",
            |c| {
                let uploaded = {
                    let mut mem = c.ctx.memory();
                    let sp = c.cpu.esp;
                    cached(&*mem, c.cpu.eax)
                        .ok()
                        .flatten()
                        .is_some_and(|(_, sprite)| {
                            let result = mem.u32(sp + 4).and_then(|output| {
                                let mut bytes = vec![0; sprite.len];
                                mem.read_bytes(sprite.pixels, &mut bytes, 1)?;
                                mem.write_bytes(output, &bytes, 1)
                            });
                            result.is_ok()
                        })
                };
                if uploaded {
                    c.cpu.eax = 1;
                    return c.ret(4).map(Flow::Return);
                }
                Ok(Flow::Continue)
            },
        )
        .optional()
        .context_only();
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn map_sprite_supplies_native_glyph_metrics_and_pixels() {
        let mut mem = FakeGuest::new();
        mem.map(0x1000, 0x1000);
        let tag = 0x1000;
        let row = 0x1300;
        for (at, value) in [
            (tag + SILHOUETTES, 1),
            (tag + SILHOUETTES + 4, row),
            (row, 0x8123_4567),
            (row + 0x10, 12),
            (row + 0x14, 0x1400),
        ] {
            mem.set_u32(at, value).unwrap();
        }
        for (at, value) in [(4, 3), (6, 2), (8, 4), (0xa, u16::MAX), (0xc, 2)] {
            mem.set_u16(row + at, value).unwrap();
        }
        let glyph = sprite(&mem, tag, 0).unwrap().unwrap();
        assert_eq!(glyph.key, 0x8123_4567);
        assert_eq!(
            glyph.metrics(),
            [4, 0, 12, 0, 3, 0, 2, 0, 255, 255, 2, 0, 0, 0, 0, 0]
        );
        assert_eq!((glyph.pixels, glyph.len), (0x1400, 12));
        #[cfg(feature = "gpu")]
        {
            mem.write(0x1400, &[0x34, 0x12, 0x00, 0xff, 3, 0, 4, 0, 5, 0, 6, 0]).unwrap();
            use game_render::hud_overlay::map_glyphs::Source;
            use guest_layout::points::{SCENARIO, TAG_ENTRIES, TAG_INDEX};
            use guest_layout::tags::{entry_layout, index_layout};
            use h1_contract::hud::{GROUP, SCENARIO_HMT, SIZE};
            let (scenario, index, entry, datum) = (0x2000, 0x3000, 0x3100, 0x8000_0000);
            mem.put_u32(SCENARIO.base, scenario)
                .put_u32(scenario + SCENARIO_HMT, GROUP.as_u32())
                .put_u32(scenario + SCENARIO_HMT + 4, datum)
                .put_u32(TAG_INDEX.base, index)
                .put_u32(index + index_layout::TAG_COUNT, 1)
                .put_u32(TAG_ENTRIES.base, entry)
                .put_u32(entry + entry_layout::GROUP, GROUP.as_u32())
                .put_u32(entry + entry_layout::DATUM, datum)
                .put_u32(entry + entry_layout::ADDRESS, tag)
                .put_u32(entry + entry_layout::SIZE, SIZE);
            assert!(Silhouettes.read(&mem).is_none(), "ordinary HUD text");
            mem.put_u32(tag + MARKER_AT, MARKER);
            let sprites = Silhouettes.read(&mem).unwrap();
            assert_eq!(sprites.len(), 1);
            let decoded = &sprites[&SILHOUETTE_BASE];
            assert_eq!(decoded.pixels, [0x1234, 0xff00, 3, 4, 5, 6]);
            let r = decoded.record;
            assert_eq!((r.advance, r.width, r.height, r.x_offset, r.y_offset), (4, 3, 2, -1, 2));
        }
        assert!(sprite(&mem, tag, 1).unwrap().is_none());
        mem.set_u32(row + 0x10, 13).unwrap();
        assert!(sprite(&mem, tag, 0).unwrap().is_none());
    }
}
