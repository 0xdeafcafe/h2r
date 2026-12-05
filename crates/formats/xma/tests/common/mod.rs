//! Finds the XMA2 sounds stored in a Halo 3 multiplayer map on the user's
//! own disc image (read-only, nothing copied into the repository). Just
//! enough of the third-generation cache file to reach the sound bytes; the
//! field offsets are the ones Assembly's Halo 3 layouts name.
#![allow(dead_code)]

use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;

/// `disc/halo3.iso` in this checkout or the checkout that holds it (agent
/// worktrees sit inside the main checkout).
pub fn disc_path() -> Option<PathBuf> {
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    here.ancestors().map(|d| d.join("disc/halo3.iso")).find(|p| p.is_file())
}

pub fn read_map(name: &str) -> Option<Vec<u8>> {
    let path = disc_path()?;
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(path).ok()?)).ok()?;
    let e = iso.find(&format!("/maps/{name}.map")).ok()?;
    iso.read(&e).ok()
}

fn be32(d: &[u8], o: usize) -> u32 {
    u32::from_be_bytes(d[o..o + 4].try_into().unwrap())
}
fn be16(d: &[u8], o: usize) -> u16 {
    u16::from_be_bytes(d[o..o + 2].try_into().unwrap())
}

/// One sound permutation: its XMA2 bytes and what the gestalt says of it.
pub struct Permutation {
    pub resource: usize,
    pub index: usize,
    pub channels: u16,
    /// The codec entry's first byte, read as a sample-rate index.
    pub rate_index: u8,
    pub data: Vec<u8>,
    /// Sum of the chunks' "XMA buffer end" fields (samples).
    pub buffer_end: u64,
    /// The first chunk's "XMA buffer start" field (samples).
    pub buffer_start: u64,
    /// The permutation's sample size field.
    pub sample_size: u64,
}

struct Map<'a> {
    d: &'a [u8],
    tag_file: u32,
    meta_base: u32,
    resource_mask: u32,
    tags: Vec<(u32, u32)>, // (group magic, address)
}

impl<'a> Map<'a> {
    fn new(d: &'a [u8]) -> Self {
        let masks: Vec<u32> = (0..4).map(|i| be32(d, 0x46C + 4 * i)).collect();
        let tag_section = be32(d, 0x47C + 8 * 2);
        let mut m = Self {
            d,
            tag_file: tag_section.wrapping_add(masks[2]),
            meta_base: be32(d, 0x2E8),
            resource_mask: masks[1],
            tags: Vec::new(),
        };
        let idx = m.v(be32(d, 0x10));
        let (groups, group_addr, count, tag_addr) =
            (be32(d, idx), be32(d, idx + 4), be32(d, idx + 8), be32(d, idx + 12));
        let ga = m.v(group_addr);
        let magics: Vec<u32> = (0..groups as usize).map(|i| be32(d, ga + 16 * i)).collect();
        let ta = m.v(tag_addr);
        m.tags = (0..count as usize)
            .map(|i| {
                let gi = be16(d, ta + 8 * i) as i16;
                let magic = if gi >= 0 { magics[gi as usize] } else { 0 };
                (magic, be32(d, ta + 8 * i + 4))
            })
            .collect();
        m
    }
    fn v(&self, addr: u32) -> usize {
        self.tag_file.wrapping_add(addr.wrapping_sub(self.meta_base)) as usize
    }
    fn tag(&self, magic: &[u8; 4]) -> usize {
        let want = u32::from_be_bytes(*magic);
        self.v(self.tags.iter().find(|t| t.0 == want).unwrap().1)
    }
    /// A tag block: (count, file offset of its first element).
    fn block(&self, at: usize) -> (usize, usize) {
        (be32(self.d, at) as usize, self.v(be32(self.d, at + 4)))
    }
}

/// Every sound permutation whose bytes live in `map` itself (not in
/// shared.map or mainmenu.map).
pub fn local_permutations(d: &[u8]) -> Vec<Permutation> {
    let m = Map::new(d);
    let zone = m.tag(b"zone");
    let play = m.tag(b"play");
    let ugh = m.tag(b"ugh!");
    let snd = u32::from_be_bytes(*b"snd!");

    let (np, pa) = m.block(play + 0x18);
    // (codec, shared file, offset, compressed size, uncompressed size)
    let pages: Vec<(i8, i16, u32, u32, u32)> = (0..np)
        .map(|i| {
            let e = pa + 0x58 * i;
            let codec = d[e + 3] as i8;
            (codec, be16(d, e + 4) as i16, be32(d, e + 8), be32(d, e + 0xC), be32(d, e + 0x10))
        })
        .collect();
    let (ns, sa) = m.block(play + 0x24);
    let sizes: Vec<usize> = (0..ns).map(|i| be32(d, sa + 0x10 * i) as usize).collect();
    let (ng, sga) = m.block(play + 0x30);
    let segs: Vec<(i16, i16, u32, u32, i16, i16)> = (0..ng)
        .map(|i| {
            let e = sga + 16 * i;
            (
                be16(d, e) as i16,
                be16(d, e + 2) as i16,
                be32(d, e + 4),
                be32(d, e + 8),
                be16(d, e + 12) as i16,
                be16(d, e + 14) as i16,
            )
        })
        .collect();
    let mut cache: std::collections::HashMap<usize, Vec<u8>> = Default::default();
    let mut page = |i: usize| -> Option<Vec<u8>> {
        let (codec, shared, off, size, unpacked) = pages[i];
        // Pages in shared.map or mainmenu.map, and empty pages, are skipped.
        if shared != -1 || size == 0 || unpacked == 0 {
            return None;
        }
        Some(
            cache
                .entry(i)
                .or_insert_with(|| {
                    let at = m.resource_mask.wrapping_add(off) as usize;
                    let raw = &d[at..at + size as usize];
                    if codec == 0 {
                        let mut out = Vec::with_capacity(unpacked as usize);
                        std::io::Read::read_to_end(&mut flate2::read::DeflateDecoder::new(raw), &mut out)
                            .expect("raw deflate page");
                        out
                    } else {
                        raw.to_vec()
                    }
                })
                .clone(),
        )
    };

    // Gestalt blocks: codecs @0, pitch ranges @0x3C, permutations @0x48,
    // chunks @0x94.
    let (_, codec_at) = m.block(ugh);
    let (_, pitch_range_at) = m.block(ugh + 0x3C);
    let (_, perm_at) = m.block(ugh + 0x48);
    let (_, chunk_at) = m.block(ugh + 0x94);

    let (nr, ra) = m.block(zone + 0x58);
    let mut out = Vec::new();
    for r in 0..nr {
        let e = ra + 0x40 * r;
        let parent = be32(d, e + 0xC) as usize & 0xFFFF;
        let seg = be16(d, e + 0x22) as i16;
        if seg < 0 || m.tags.get(parent).map(|t| t.0) != Some(snd) {
            continue;
        }
        let (pp, sp, po, so, psz, ssz) = segs[seg as usize];
        if pp < 0 || psz < 0 {
            continue;
        }
        let Some(primary) = page(pp as usize) else { continue };
        let mut blob = primary[po as usize..po as usize + sizes[psz as usize]].to_vec();
        if sp >= 0 && ssz >= 0 {
            let Some(secondary) = page(sp as usize) else { continue };
            blob.extend_from_slice(&secondary[so as usize..so as usize + sizes[ssz as usize]]);
        }
        let s = m.v(m.tags[parent].1);
        let codec = codec_at + 3 * d[s + 5] as usize;
        // Pitch range: u32 @8 packs the first permutation (bits 0-19) and
        // the permutation count (bits 20-25).
        let pr = be32(d, pitch_range_at + 0xC * be16(d, s + 6) as usize + 8) as usize;
        let (first, count) = (pr & 0xF_FFFF, (pr >> 20) & 0x3F);
        for k in 0..count {
            let pe = perm_at + 0x10 * (first + k);
            let (chunk0, chunks) = (be32(d, pe + 8) as usize, be16(d, pe + 0xC) as usize);
            let mut data = Vec::new();
            let mut buffer_end = 0u64;
            for c in 0..chunks {
                // Chunk: offset @0, size in the low 24 bits @4 (flags above),
                // XMA buffer start @0xC and end @0x10.
                let ce = chunk_at + 0x14 * (chunk0 + c);
                let off = be32(d, ce) as usize;
                let size = be32(d, ce + 4) as usize & 0xFF_FFFF;
                data.extend_from_slice(&blob[off..off + size]);
                buffer_end += u64::from(be32(d, ce + 0x10));
            }
            let buffer_start = u64::from(be32(d, chunk_at + 0x14 * chunk0 + 0xC));
            out.push(Permutation {
                resource: r,
                index: k,
                // Layout: 0 mono, 1 stereo, 2 four channels, 3 5.1; each
                // stereo pair is its own XMA stream.
                channels: match d[codec + 1] {
                    0 => 1,
                    1 => 2,
                    2 => 4,
                    _ => 6,
                },
                rate_index: d[codec],
                data,
                buffer_end,
                buffer_start,
                sample_size: u64::from(be32(d, pe + 4)),
            });
        }
    }
    out
}

pub fn sample_rate(index: u8) -> u32 {
    match index {
        0 => 22_050,
        2 => 32_000,
        _ => 44_100,
    }
}
