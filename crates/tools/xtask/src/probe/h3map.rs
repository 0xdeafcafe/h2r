//! A Halo 3 (Xbox 360) map read straight off the retail disc, for the
//! `h3-*` probes: the XGD2 image through the `xiso` crate, the map header,
//! the tag index, the debug names, the string id table, tag structs and
//! blocks, and a compiled shader's text through `xenos-ucode`.
//!
//! Layouts: `crates/games/h3-map` (`header.rs`, `map.rs`, `defs/*.txt`). The
//! reads are by address and size, as the probes need them, so a map is never
//! held whole in memory. A short read is an error.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, Result, bail};
use xenos_ucode::{Program, ShaderKind};
use xiso::Xiso;

/// The `[start]` string id of each string id set: a string id's set is
/// bits 16..24, its index the low 16 bits.
const SET: [usize; 9] = [0xC11, 0x4B7, 0xA7D, 0xB0F, 0xBAF, 0xB63, 0xBBF, 0xBF0, 0xC04];

/// The largest single read, a guard against a garbage size.
const MAX_READ: usize = 1 << 30;

pub fn be32(b: &[u8], o: usize) -> u32 {
    u32::from_be_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

pub fn bei32(b: &[u8], o: usize) -> i32 {
    be32(b, o) as i32
}

pub fn be16(b: &[u8], o: usize) -> u16 {
    u16::from_be_bytes([b[o], b[o + 1]])
}

pub fn bei16(b: &[u8], o: usize) -> i16 {
    be16(b, o) as i16
}

/// A big-endian f32 widened to f64, to print with [`g`].
pub fn bef(b: &[u8], o: usize) -> f64 {
    f32::from_bits(be32(b, o)) as f64
}

/// Lowercase hex of `b`, joined by `sep`.
pub fn hex(b: &[u8], sep: &str) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(sep)
}

/// `printf("%g")`: six significant digits, trailing zeros dropped, an
/// exponent below -4 or from the precision up.
pub fn g(v: f64) -> String {
    if v.is_nan() {
        return "nan".to_string();
    }
    if v.is_infinite() {
        return if v < 0.0 { "-inf" } else { "inf" }.to_string();
    }
    if v == 0.0 {
        return if v.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    let e = format!("{v:.5e}");
    let (mant, exp) = e.split_once('e').unwrap_or((e.as_str(), "0"));
    let x: i32 = exp.parse().unwrap_or(0);
    if !(-4..6).contains(&x) {
        format!("{}e{}{:02}", trim_zeros(mant), if x < 0 { '-' } else { '+' }, x.abs())
    } else {
        trim_zeros(&format!("{:.*}", (5 - x) as usize, v))
    }
}

fn trim_zeros(s: &str) -> String {
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() }
}

/// `list[v]`, or the number when `v` is out of range.
pub fn pick(list: &[&str], v: i64) -> String {
    match usize::try_from(v).ok().and_then(|i| list.get(i)) {
        Some(s) => (*s).to_string(),
        None => v.to_string(),
    }
}

/// A C string in `blob` at `o` as Latin-1.
fn cstr(blob: &[u8], o: usize) -> String {
    let tail = blob.get(o..).unwrap_or(&[]);
    let end = tail.iter().position(|&b| b == 0).unwrap_or(tail.len());
    tail[..end].iter().map(|&b| b as char).collect()
}

fn read_at(file: &File, off: u64, n: usize) -> Result<Vec<u8>> {
    if n > MAX_READ {
        bail!("refusing a {n} byte read at {off:#x}");
    }
    let mut f = file;
    f.seek(SeekFrom::Start(off))?;
    let mut buf = vec![0u8; n];
    f.read_exact(&mut buf).with_context(|| format!("reading {n} bytes at {off:#x}"))?;
    Ok(buf)
}

/// A Halo 3 disc: every file's byte range, by lowercase path from the root
/// (`maps/mainmenu.map`).
pub struct H3Disc {
    file: File,
    files: BTreeMap<String, (u64, u64)>,
}

impl H3Disc {
    pub fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let mut iso = Xiso::open(BufReader::new(file.try_clone()?))
            .with_context(|| format!("reading {} as an XDVDFS image", path.display()))?;
        let mut files = BTreeMap::new();
        for e in iso.entries()? {
            if e.is_dir {
                continue;
            }
            files.insert(e.path.trim_start_matches('/').to_ascii_lowercase(), iso.file_range(&e));
        }
        Ok(Self { file, files })
    }

    /// Every `maps/*.map` path, sorted.
    pub fn map_paths(&self) -> Vec<String> {
        self.files.keys().filter(|k| k.starts_with("maps/") && k.ends_with(".map")).cloned().collect()
    }

    pub fn open_map(&self, path: &str) -> Result<H3Map> {
        let key = path.to_ascii_lowercase();
        let Some(&(base, _)) = self.files.get(&key) else {
            bail!("no {key} on the disc");
        };
        H3Map::open(self.file.try_clone()?, base)
    }
}

/// Opens `iso` and `maps/<map>.map` on it.
pub fn open_iso_map(iso: &str, map: &str) -> Result<H3Map> {
    let disc = H3Disc::open(Path::new(iso))?;
    disc.open_map(&format!("maps/{}.map", map.to_ascii_lowercase()))
}

/// One map: its tag index (`tags`: group index, tag id, address), group
/// names, debug names by tag index and, once loaded, the string ids.
pub struct H3Map {
    file: File,
    base: u64,
    meta_base: u32,
    sections: [(u32, u32, u32); 4],
    pub map_type: i16,
    pub tags: Vec<(i16, u16, u32)>,
    pub groups: Vec<String>,
    pub names: Vec<String>,
    strs: Vec<String>,
}

impl H3Map {
    fn open(file: File, base: u64) -> Result<Self> {
        let h = read_at(&file, base, 0x3000)?;
        let be = |o: usize| be32(&h, o);
        let mut m = Self {
            file,
            base,
            meta_base: be(0x2E8),
            sections: std::array::from_fn(|i| (be(0x47C + 8 * i), be(0x480 + 8 * i), be(0x46C + 4 * i))),
            map_type: bei16(&h, 0x13C),
            tags: Vec::new(),
            groups: Vec::new(),
            names: Vec::new(),
            strs: Vec::new(),
        };
        let index = be(0x10);
        if index == 0 {
            return Ok(m);
        }
        let ix = m.tag(index, 24)?;
        let (ng, gp, nt, tp) = (be32(&ix, 0) as usize, be32(&ix, 4), be32(&ix, 8) as usize, be32(&ix, 12));
        let gb = m.tag(gp, ng * 16)?;
        m.groups = (0..ng).map(|i| gb[i * 16..i * 16 + 4].iter().map(|&b| b as char).collect()).collect();
        let tb = m.tag(tp, nt * 8)?;
        m.tags = (0..nt).map(|i| (bei16(&tb, i * 8), be16(&tb, i * 8 + 2), be32(&tb, i * 8 + 4))).collect();
        let (count, data, size, idx) = (be(0x2B4) as usize, be(0x2B8), be(0x2BC) as usize, be(0x2C0));
        let ix = read_at(&m.file, m.debug(idx), count * 4)?;
        let blob = read_at(&m.file, m.debug(data), size)?;
        m.names = (0..count)
            .map(|i| {
                let o = bei32(&ix, i * 4);
                if o >= 0 { cstr(&blob, o as usize) } else { String::new() }
            })
            .collect();
        Ok(m)
    }

    /// Loads the string id table (header `+0x158`), for [`Self::sid`].
    pub fn load_strings(&mut self) -> Result<()> {
        let h = read_at(&self.file, self.base, 0x3000)?;
        let (sc, ssz, sidx, sdat) = (be32(&h, 0x158) as usize, be32(&h, 0x15C) as usize, be32(&h, 0x160), be32(&h, 0x164));
        let ix = read_at(&self.file, self.debug(sidx), sc * 4)?;
        let blob = read_at(&self.file, self.debug(sdat), ssz)?;
        self.strs = (0..sc)
            .map(|k| {
                let o = bei32(&ix, k * 4);
                if o >= 0 { cstr(&blob, o as usize) } else { String::new() }
            })
            .collect();
        Ok(())
    }

    fn debug(&self, v: u32) -> u64 {
        let (va, _, mask) = self.sections[0];
        (self.base as i64 + va.wrapping_add(mask) as i64 + (v as i64 - va as i64)) as u64
    }

    /// `n` bytes of tag data at the address `addr`.
    pub fn tag(&self, addr: u32, n: usize) -> Result<Vec<u8>> {
        let (va, _, mask) = self.sections[2];
        let off = self.base as i64 + va.wrapping_add(mask) as i64 + (addr as i64 - self.meta_base as i64);
        if off < 0 {
            bail!("tag address {addr:#x} is before the tag section");
        }
        read_at(&self.file, off as u64, n)
    }

    /// The root struct of tag `i`, `n` bytes.
    pub fn root(&self, i: usize, n: usize) -> Result<Vec<u8>> {
        self.tag(self.tags[i].2, n)
    }

    /// The group name of tag `i`.
    pub fn group(&self, i: usize) -> Option<&str> {
        let g = self.tags.get(i)?.0;
        if g < 0 { None } else { self.groups.get(g as usize).map(String::as_str) }
    }

    pub fn is(&self, i: usize, group: &str) -> bool {
        self.group(i) == Some(group)
    }

    /// The debug name of tag `i`.
    pub fn name(&self, i: usize) -> &str {
        self.names.get(i).map(String::as_str).unwrap_or("?")
    }

    /// The name of the tag a reference at `b[o..]` names, or `None`.
    pub fn ref_name(&self, b: &[u8], o: usize) -> String {
        match tag_ref(b, o) {
            Some(i) => self.name(i).to_string(),
            None => "None".to_string(),
        }
    }

    /// The elements of the block (count, address) at `s[off..]`.
    pub fn block(&self, s: &[u8], off: usize, size: usize) -> Result<Vec<Vec<u8>>> {
        let n = be32(s, off) as usize;
        let a = be32(s, off + 4);
        let mut out = Vec::new();
        for i in 0..n {
            out.push(self.tag(a.wrapping_add((i * size) as u32), size)?);
        }
        Ok(out)
    }

    /// The first tag of `group` named `name` (case blind).
    pub fn find(&self, group: &str, name: &str) -> Result<usize> {
        for i in 0..self.tags.len() {
            if self.is(i, group) && self.name(i).eq_ignore_ascii_case(name) {
                return Ok(i);
            }
        }
        bail!("no {group} {name}")
    }

    /// A string id's text, or `?<id>` out of range.
    pub fn sid(&self, v: u32) -> String {
        let s = ((v >> 16) & 0xFF) as usize;
        let i = (v & 0xFFFF) as usize;
        let Some(&set) = SET.get(s) else {
            return format!("?{v:x}");
        };
        let k = if s == 0 { if i < 0x4B7 { i } else { i - 0x4B7 + SET[0] } } else { set + i };
        match self.strs.get(k) {
            Some(t) => t.clone(),
            None => format!("?{v:x}"),
        }
    }

    /// [`Self::sid`], blank for none (0 or all ones) or a set past the table.
    pub fn sid_blank(&self, v: u32) -> String {
        if v == 0 || v == 0xFFFF_FFFF || ((v >> 16) & 0xFF) as usize >= SET.len() { String::new() } else { self.sid(v) }
    }
}

/// The tag index a tag reference at `b[o..]` holds (the id is at `+12`), or
/// `None` for none.
pub fn tag_ref(b: &[u8], o: usize) -> Option<usize> {
    let d = be32(b, o + 12);
    if d == 0xFFFF_FFFF { None } else { Some((d & 0xFFFF) as usize) }
}

/// A compiled shader entry (`pixl`/`vtsh`/`glvs`, 0x50 bytes): its constant
/// table, literal constants and microcode as text. `wide` labels each
/// constant range with its register kind's name (`float`, `sampler`, ...),
/// otherwise with one letter (`bifs`).
pub fn compiled(m: &H3Map, e: &[u8], pix: bool, wide: bool) -> Result<String> {
    const KINDS: [&str; 8] = ["bool", "int", "float", "sampler", "vbool", "vint", "vfloat", "vsampler"];
    let mut out = Vec::new();
    for c in m.block(e, 0x28, 8)? {
        let rs = c[7] as usize;
        let start = be16(&c, 4) as i32;
        let end = start + c[6] as i32 - 1;
        let sid = m.sid(be32(&c, 0));
        if wide {
            let kind = KINDS.get(rs).map(|s| (*s).to_string()).unwrap_or_else(|| rs.to_string());
            out.push(format!("      ; {kind}  {start}..{end} {sid}"));
        } else {
            out.push(format!("      ; {} {start}..{end} {sid}", ['b', 'i', 'f', 's'][rs & 3]));
        }
    }
    let ptr = be32(e, 0x4C);
    let osz: usize = if pix { 0x28 } else { 0x368 };
    let obj = m.tag(ptr, osz)?;
    let data_addr = be32(&obj, 0x10);
    let hsz = be32(&m.tag(ptr + osz as u32, 8)?, 4) as usize;
    let h = m.tag(ptr + osz as u32, hsz)?;
    let dsz = be32(&h, 8) as usize;
    let ci = be32(&h, 0x18) as usize;
    let (lit_b, code_b) = if ci != 0 { (be32(&h, ci) as usize, be32(&h, ci + 4) as usize) } else { (0, dsz) };
    let data = m.tag(data_addr, dsz)?;
    let lo = be32(&h, 0x14) as usize;
    if lo != 0 && lit_b != 0 {
        let first = be32(&h, lo + 0x14);
        let reg0 = (first >> 16) as i64 - if pix { 256 } else { 0 };
        for r in 0..lit_b / 16 {
            let v: Vec<String> = (0..4).map(|k| g(bef(&data, r * 16 + k * 4))).collect();
            out.push(format!("      ; c{} = ({})", reg0 + r as i64, v.join(", ")));
        }
    }
    let Some(code) = data.get(lit_b..lit_b + code_b) else {
        bail!("microcode {lit_b}+{code_b} is past the {dsz} byte shader data");
    };
    let words: Vec<u32> = code.chunks_exact(4).map(|w| u32::from_be_bytes([w[0], w[1], w[2], w[3]])).collect();
    let kind = if pix { ShaderKind::Pixel } else { ShaderKind::Vertex };
    match Program::decode(&words, kind) {
        Ok(p) => out.push(p.to_string().trim_end().to_string()),
        Err(err) => out.push(format!("; cannot disassemble: {err}")),
    }
    Ok(out.join("\n"))
}
