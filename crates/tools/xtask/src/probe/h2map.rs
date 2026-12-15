//! A minimal reader of Halo 2 Xbox map files straight off the disc image,
//! for the probes that read one tag's fields (`fp-sprint-pose`,
//! `night-reference`, `coop-roster`). Ranged reads through the `xiso`
//! crate's file table; no map is loaded whole. The map layouts are
//! docs/formats/map and `crates/formats/map`'s; this reader keeps only what
//! the probes walk.

use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow, bail};
use xiso::Xiso;

/// The repository root: `cargo xtask` lives at `crates/tools/xtask`.
fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// A disc image path: the environment variable `env`, else `disc/<file>` of
/// the repository.
pub fn disc_path(env: &str, file: &str) -> PathBuf {
    match std::env::var_os(env) {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => repo_root().join("disc").join(file),
    }
}

/// The Halo 2 disc: `H2_ISO`, else `disc/halo2.iso`.
pub fn h2_iso_path() -> PathBuf {
    disc_path("H2_ISO", "halo2.iso")
}

pub const MP: [&str; 20] = [
    "ascension",
    "beavercreek",
    "burial_mounds",
    "coagulation",
    "colossus",
    "cyclotron",
    "foundation",
    "headlong",
    "lockout",
    "midship",
    "waterworks",
    "zanzibar",
    "containment",
    "deltatap",
    "dune",
    "elongation",
    "gemini",
    "triplicate",
    "turf",
    "warlock",
];

pub const SP: [&str; 15] = [
    "00a_introduction",
    "01a_tutorial",
    "01b_spacestation",
    "03a_oldmombasa",
    "03b_newmombasa",
    "04a_gasgiant",
    "04b_floodlab",
    "05a_deltaapproach",
    "05b_deltatowers",
    "06a_sentinelwalls",
    "06b_floodzone",
    "07a_highcharity",
    "07b_forerunnership",
    "08a_deltacliffs",
    "08b_deltacontrol",
];

/// Little-endian reads that name the offset when a table runs short.
pub fn u32_at(b: &[u8], at: usize) -> Result<u32> {
    let s = b.get(at..at + 4).ok_or_else(|| anyhow!("read of 4 bytes at {at:#x} runs past the end ({:#x})", b.len()))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

pub fn u16_at(b: &[u8], at: usize) -> Result<u16> {
    let s = b.get(at..at + 2).ok_or_else(|| anyhow!("read of 2 bytes at {at:#x} runs past the end ({:#x})", b.len()))?;
    Ok(u16::from_le_bytes([s[0], s[1]]))
}

pub fn f32_at(b: &[u8], at: usize) -> Result<f32> {
    Ok(f32::from_bits(u32_at(b, at)?))
}

/// The NUL-terminated Latin-1 string at `at`.
pub fn cstr_at(b: &[u8], at: usize) -> Result<String> {
    let tail = b.get(at..).ok_or_else(|| anyhow!("string at {at:#x} runs past the end ({:#x})", b.len()))?;
    let end = tail.iter().position(|&c| c == 0).ok_or_else(|| anyhow!("string at {at:#x} is not terminated"))?;
    Ok(tail[..end].iter().map(|&c| c as char).collect())
}

/// An opened disc image: its files with absolute byte ranges, read in ranges.
pub struct Iso {
    file: File,
    /// Lower-case path without the leading `/`, byte offset, size.
    files: Vec<(String, u64, u64)>,
}

impl Iso {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let mut x = Xiso::open(BufReader::new(file.try_clone()?))
            .with_context(|| format!("reading {} as an XDVDFS image", path.display()))?;
        let entries = x.entries()?;
        let files = entries
            .iter()
            .filter(|e| !e.is_dir)
            .map(|e| {
                let (off, len) = x.file_range(e);
                (e.path.trim_start_matches('/').to_ascii_lowercase(), off, len)
            })
            .collect();
        Ok(Self { file, files })
    }

    /// Every file: lower-case path without the leading `/`, offset, size.
    pub fn files(&self) -> &[(String, u64, u64)] {
        &self.files
    }

    /// A file's offset and size by path (any case).
    pub fn find(&self, path: &str) -> Result<(u64, u64)> {
        let want = path.trim_start_matches('/').to_ascii_lowercase();
        self.files
            .iter()
            .find(|f| f.0 == want)
            .map(|f| (f.1, f.2))
            .ok_or_else(|| anyhow!("{path} is not on the disc"))
    }

    /// Up to `n` bytes at an absolute offset (fewer at the end of the image).
    pub fn read(&self, off: u64, n: usize) -> Result<Vec<u8>> {
        let mut f = &self.file;
        f.seek(SeekFrom::Start(off))?;
        let mut buf = Vec::new();
        f.take(n as u64).read_to_end(&mut buf)?;
        Ok(buf)
    }
}

/// One tag index entry.
pub struct Tag {
    pub group: String,
    pub addr: u32,
}

/// One map file: its tag index, tag names and string-id table.
pub struct Map<'a> {
    iso: &'a Iso,
    off: u64,
    secmagic: i64,
    tags: Vec<Tag>,
    names: Vec<Option<String>>,
    sid_arr: Vec<u8>,
    sid_blob: Vec<u8>,
}

impl<'a> Map<'a> {
    pub fn open(iso: &'a Iso, name: &str) -> Result<Self> {
        let (off, _) = iso.find(&format!("maps/{name}.map"))?;
        let mut m = Map { iso, off, secmagic: 0, tags: Vec::new(), names: Vec::new(), sid_arr: Vec::new(), sid_blob: Vec::new() };
        let h = m.r(0, 0x800)?;
        if h.get(..4) != Some(b"daeh".as_slice()) {
            bail!("maps/{name}.map is not a Halo 2 map");
        }
        let index = u32_at(&h, 0x10)?;
        let data = u32_at(&h, 0x14)?;
        let ih = m.r(index as u64, 0x20)?;
        let groups = u32_at(&ih, 0)?;
        let tags_at = u32_at(&ih, 8)?;
        let slots = u32_at(&ih, 24)? as usize;
        if slots > 1 << 20 {
            bail!("maps/{name}.map has {slots} tag slots");
        }
        let mut pm = groups as i64 - 0x20 - index as i64;
        if tags_at < groups {
            pm = tags_at as i64 - 0x20 - index as i64;
        }
        let et = tags_at as i64 - pm;
        if et < 0 {
            bail!("maps/{name}.map: tag table before the file");
        }
        let ents = m.r(et as u64, slots * 16)?;
        for i in 0..slots {
            let cls = u32_at(&ents, i * 16)?;
            let addr = u32_at(&ents, i * 16 + 8)?;
            let group: String = cls.to_be_bytes().iter().map(|&c| c as char).collect();
            m.tags.push(Tag { group, addr });
        }
        let first = m
            .tags
            .iter()
            .find(|t| t.addr != 0)
            .ok_or_else(|| anyhow!("maps/{name}.map has no tag with data"))?;
        m.secmagic = first.addr as i64 - (index as i64 + data as i64);
        let cnt = u32_at(&h, 0x2c0)? as usize;
        let boff = u32_at(&h, 0x2c4)?;
        let blen = u32_at(&h, 0x2c8)? as usize;
        let aoff = u32_at(&h, 0x2cc)?;
        let arr = m.r(aoff as u64, cnt * 4)?;
        let blob = m.r(boff as u64, blen)?;
        for i in 0..cnt {
            let o = u32_at(&arr, i * 4)?;
            m.names.push(if o == 0xffff_ffff { None } else { Some(cstr_at(&blob, o as usize)?) });
        }
        let scnt = u32_at(&h, 0x164)? as usize;
        let sblen = u32_at(&h, 0x168)? as usize;
        let saoff = u32_at(&h, 0x16c)?;
        let sboff = u32_at(&h, 0x170)?;
        m.sid_arr = m.r(saoff as u64, scnt * 4)?;
        m.sid_blob = m.r(sboff as u64, sblen)?;
        Ok(m)
    }

    /// Bytes at a file offset of this map.
    pub fn r(&self, off: u64, n: usize) -> Result<Vec<u8>> {
        self.iso.read(self.off + off, n)
    }

    /// Bytes at a virtual address of the tag data; errors when short.
    pub fn v(&self, addr: u32, n: usize) -> Result<Vec<u8>> {
        let off = addr as i64 - self.secmagic;
        if off < 0 {
            bail!("address {addr:#x} is before the map's tag data");
        }
        let b = self.r(off as u64, n)?;
        if b.len() < n {
            bail!("address {addr:#x}: {n} bytes run past the end of the map");
        }
        Ok(b)
    }

    /// The string id's text; `None` for 0.
    pub fn sid(&self, s: u32) -> Result<Option<String>> {
        if s == 0 {
            return Ok(None);
        }
        let i = (s & 0xff_ffff) as usize;
        if i * 4 + 4 > self.sid_arr.len() {
            return Ok(Some(format!("<sid {s:x}>")));
        }
        let o = u32_at(&self.sid_arr, i * 4)?;
        Ok(Some(cstr_at(&self.sid_blob, o as usize)?))
    }

    /// The tag index entry of a datum (the low 16 bits are the slot).
    pub fn tag(&self, datum: u32) -> Option<&Tag> {
        if datum == 0xffff_ffff || datum == 0 {
            return None;
        }
        self.tags.get((datum & 0xffff) as usize)
    }

    /// Every tag of a group with its name (any name when `name` is `None`).
    pub fn find(&self, group: &str, name: Option<&str>) -> Vec<(Option<&str>, &Tag)> {
        let mut out = Vec::new();
        for (i, t) in self.tags.iter().enumerate() {
            let n = self.names.get(i).and_then(|n| n.as_deref());
            if t.group == group && (name.is_none() || n == name) {
                out.push((n, t));
            }
        }
        out
    }

    pub fn u32(&self, addr: u32, o: u32) -> Result<u32> {
        u32_at(&self.v(addr.wrapping_add(o), 4)?, 0)
    }

    /// The element addresses of the block at `addr + o`.
    pub fn block(&self, addr: u32, o: u32, stride: u32) -> Result<Vec<u32>> {
        let b = self.v(addr.wrapping_add(o), 8)?;
        let cnt = u32_at(&b, 0)?;
        let ptr = u32_at(&b, 4)?;
        if cnt == 0 || ptr == 0 {
            return Ok(Vec::new());
        }
        if cnt > 1 << 20 {
            bail!("block at {addr:#x}+{o:#x} counts {cnt}");
        }
        Ok((0..cnt).map(|i| ptr.wrapping_add(i * stride)).collect())
    }

    pub fn f32s(&self, addr: u32, n: usize) -> Result<Vec<f32>> {
        let b = self.v(addr, 4 * n)?;
        (0..n).map(|i| f32_at(&b, i * 4)).collect()
    }

    pub fn i16(&self, addr: u32) -> Result<i16> {
        Ok(u16_at(&self.v(addr, 2)?, 0)? as i16)
    }

    /// Bytes of a raw-resource pointer (the file selector is its top two bits).
    pub fn raw(&self, ptr: u32, size: usize) -> Result<Vec<u8>> {
        let sel = ptr >> 30;
        let off = (ptr & 0x3fff_ffff) as u64;
        if sel == 0 {
            return self.r(off, size);
        }
        let name = match sel {
            1 => "mainmenu",
            2 => "shared",
            _ => "single_player_shared",
        };
        let (base, _) = self.iso.find(&format!("maps/{name}.map"))?;
        self.iso.read(base + off, size)
    }
}
