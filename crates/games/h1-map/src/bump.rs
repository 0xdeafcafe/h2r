//! Halo 1's P8 bump palette: the 256 normals a P8 bump map's indices
//! stand for.
//!
//! A P8 bump image (format 17) stores one index per texel and no palette;
//! the Xbox engine binds its own. Halo 1's is a table of 256 `A8R8G8B8`
//! entries in `default.xbe` at [`PALETTE_ADDRESS`], copied into the D3D
//! palette its bump stages use (E `0x7fbc9`: `mov ecx, 100h; mov esi,
//! 233E80h; rep movsd`, then the palette set on stages 0 to 3) and read
//! by the CPU texel fetch (E `0x124b08`). Halo 2's table (its XBE's
//! `0x468848`) holds other normals in another order, so a Halo 1 index
//! read through Halo 2's palette is the wrong normal
//! (docs/games/h1/assets/bitmaps.md, "P8 bump").
//!
//! Only the address is in this crate: the table is read from the owner's
//! disc.

use std::sync::Arc;

use crate::{Error, Result};

/// Where Halo 1's `default.xbe` holds the palette (a virtual address).
pub const PALETTE_ADDRESS: u32 = 0x0023_3e80;
/// Where the code that copies it into the D3D palette starts.
pub const LOAD_ADDRESS: u32 = 0x0007_fbc9;

/// The instructions at [`LOAD_ADDRESS`]: `mov ecx, 100h` (256 dwords),
/// `mov esi, PALETTE_ADDRESS`, `rep movsd`. A disc whose XBE differs here
/// is another build, whose palette this crate has not read.
fn load_code() -> [u8; 12] {
    let a = PALETTE_ADDRESS.to_le_bytes();
    [0xb9, 0x00, 0x01, 0x00, 0x00, 0xbe, a[0], a[1], a[2], a[3], 0xf3, 0xa5]
}

/// Halo 1's P8 bump palette: entry `i` is the `A8R8G8B8` texel index `i`
/// samples as (`0xAARRGGBB`; the normal is `(r, g, b) / 127.5 - 1`).
#[derive(Clone, PartialEq, Eq)]
pub struct BumpPalette(pub Arc<[u32; 256]>);

impl std::fmt::Debug for BumpPalette {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "BumpPalette({:08x} .. {:08x})", self.0[0], self.0[255])
    }
}

impl BumpPalette {
    /// The palette from a parsed palette table: every entry with alpha
    /// 255 a unit normal (within 10%). Fails for anything else.
    pub fn new(entries: [u32; 256]) -> Result<Self> {
        for (i, &e) in entries.iter().enumerate() {
            if e >> 24 != 0xff {
                continue;
            }
            let n = [16u32, 8, 0].map(|s| ((e >> s) & 0xff) as f32 / 127.5 - 1.0);
            let len = n.iter().map(|v| v * v).sum::<f32>().sqrt();
            if !(0.9..=1.1).contains(&len) {
                return Err(Error::Disc(format!(
                    "bump palette entry {i} ({e:08x}) is not a unit normal"
                )));
            }
        }
        Ok(Self(Arc::new(entries)))
    }

    /// Reads the palette from Halo 1's `default.xbe` (its bytes).
    pub fn read(xbe: &[u8]) -> Result<Self> {
        let x = xbe::Xbe::parse(xbe).map_err(|e| Error::Disc(format!("default.xbe: {e}")))?;
        let at = |va: u32, len: usize| {
            x.bytes_at(va, len)
                .map_err(|e| Error::Disc(format!("default.xbe {va:#x}: {e}")))
        };
        if at(LOAD_ADDRESS, 12)? != load_code() {
            return Err(Error::Disc(format!(
                "default.xbe does not load its bump palette from {PALETTE_ADDRESS:#x} at \
                 {LOAD_ADDRESS:#x}: not the build this reader knows"
            )));
        }
        let bytes = at(PALETTE_ADDRESS, 1024)?;
        let mut entries = [0u32; 256];
        for (e, b) in entries.iter_mut().zip(bytes.chunks_exact(4)) {
            *e = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
        }
        Self::new(entries)
    }

    /// Expands P8 indices to `A8R8G8B8` texels (`B, G, R, A` bytes, as
    /// the format stores them).
    pub fn expand(&self, indices: &[u8]) -> Vec<u8> {
        indices.iter().flat_map(|&i| self.0[i as usize].to_le_bytes()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disc::HALO1_TITLE_ID;
    use crate::testing::{put, xbe};

    /// An invented palette: entry `i` a unit normal tilted by `i`, the
    /// last one flat with alpha 0 (as both games' tables end).
    fn invented() -> [u32; 256] {
        std::array::from_fn(|i| {
            if i == 255 {
                return 0x0080_80ff;
            }
            let a = i as f32 / 255.0 * 0.6;
            let (x, z) = (a.sin(), a.cos());
            let byte = |v: f32| ((v + 1.0) * 127.5).round() as u32;
            0xff00_0000 | (byte(x) << 16) | (byte(0.0) << 8) | byte(z)
        })
    }

    /// A synthetic XBE with the palette at [`PALETTE_ADDRESS`] and `code`
    /// at [`LOAD_ADDRESS`].
    fn xbe_with(entries: &[u32; 256], code: [u8; 12]) -> Vec<u8> {
        let mut d = xbe(HALO1_TITLE_ID);
        let base = 0x10000u32;
        // Three sections: the headers (executable, holding the entry),
        // one around the loading code, one holding the table.
        put(&mut d, 0x11c, 3);
        put(&mut d, 0x120, base + 0x500);
        let code_raw = d.len();
        d.resize(code_raw + 0x100, 0x90);
        d[code_raw + 0xc9..code_raw + 0xc9 + 12].copy_from_slice(&code);
        let table_raw = d.len();
        d.extend(entries.iter().flat_map(|e| e.to_le_bytes()));
        for (k, (flags, va, size, raw)) in [
            (4, base, 0x1000, 0),
            (4, LOAD_ADDRESS - 0xc9, 0x100, code_raw),
            (0, PALETTE_ADDRESS, 0x400, table_raw),
        ]
        .into_iter()
        .enumerate()
        {
            let h = 0x500 + k * 0x38;
            put(&mut d, h, flags);
            put(&mut d, h + 4, va);
            put(&mut d, h + 8, size);
            put(&mut d, h + 12, raw as u32);
            put(&mut d, h + 16, if k == 0 { 0 } else { size });
            put(&mut d, h + 20, base + 0x380);
        }
        d
    }

    /// The palette is read where the XBE's loading code says, entry for
    /// entry, and a P8 index expands to its entry's bytes.
    #[test]
    fn the_palette_is_read_from_the_xbe_and_expands_an_index_to_its_entry() {
        let entries = invented();
        let p = BumpPalette::read(&xbe_with(&entries, load_code())).unwrap();
        assert_eq!(*p.0, entries);
        assert_eq!(p.expand(&[0, 255]), [entries[0].to_le_bytes(), entries[255].to_le_bytes()].concat());
    }

    /// Another build (other loading code), or a table of anything but
    /// unit normals, is refused by name.
    #[test]
    fn another_build_or_a_table_of_non_normals_is_refused() {
        let entries = invented();
        let mut other = load_code();
        other[6] ^= 1;
        let e = BumpPalette::read(&xbe_with(&entries, other)).unwrap_err().to_string();
        assert!(e.contains("not the build"), "{e}");
        let mut bad = entries;
        bad[7] = 0xff80_8080;
        let e = BumpPalette::read(&xbe_with(&bad, load_code())).unwrap_err().to_string();
        assert!(e.contains("entry 7"), "{e}");
    }
}
