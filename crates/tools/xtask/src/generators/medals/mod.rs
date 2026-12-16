//! `cargo xtask gen medals live|superbounce`: the medal art, ported from
//! `scripts/live-medals.py` and `scripts/superbounce-medals.py`.
//!
//! `superbounce` writes the superbounce glyphs into
//! `crates/formats/font/src/medals/art.rs` (and with `--art DIR` the medals'
//! game, big and hires PNGs). `live` draws Incel and writes it after the
//! marker line [`LIVE_MARK`] of that file (`--font-art`), keeping what is
//! above it; each generator keeps the other's part. The drawing is plain
//! float math in the scripts' operation order. The files that needed Pillow
//! (webp, contact sheets, previews, `h2 font` lines) are not written.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context, Result, bail};

mod live;
mod superbounce;

pub const USAGE: &str = "\
cargo xtask gen medals live --out DIR [--font-art FILE] [--hires] [--only id,id] [--jobs N]
cargo xtask gen medals superbounce [--rs FILE] [--art DIR] [--only id,id] [--monster NAME] [--jobs N]

  live          draw Incel: DIR/game/<id>.png, DIR/big/<id>.png, DIR/art.rs;
                --font-art writes the glyph medals into the font's art.rs
                (after the marker line, keeping the superbounce part);
                --hires also writes DIR/hires/<id>-512.png and -256.png
  superbounce   write the superbounce glyphs into the font's art.rs (default
                crates/formats/font/src/medals/art.rs), keeping Incel's part;
                --art DIR also writes game/big/hires PNGs for the medals

Not ported (they need Pillow or a built h2): the site .webp files, the
contact sheets (all.png, hires.png, sheet.png, sheet-v2.png), --preview,
--variants, --repo, --h2, --disc.
";

pub fn run(args: &[String]) -> Result<bool> {
    match args.split_first() {
        Some((n, rest)) if n == "live" => live::run(rest),
        Some((n, rest)) if n == "superbounce" => superbounce::run(rest),
        None => {
            print!("{USAGE}");
            Ok(true)
        }
        Some((n, _)) => bail!("unknown medals generator {n}\n\n{USAGE}"),
    }
}

// ---------------------------------------------------------------------------
// Shared drawing.
// ---------------------------------------------------------------------------

pub const SIZE: usize = 24;
const SS: usize = 8;
const HIRES: usize = 512;
const HIRES_SS: usize = 3;

pub type Rgb = [f64; 3];
pub type Rgba = [f64; 4];
pub type Sampler<'a> = dyn Fn(f64, f64) -> Rgba + Sync + 'a;

/// The marker line in the font's art.rs after which `live` writes.
pub const LIVE_MARK: &str =
    "// ---- Live's medals with a glyph: written by cargo xtask gen medals live --font-art ----\n";

pub fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// Python's `max(0.0, min(1.0, v))`.
pub fn clamp(v: f64) -> f64 {
    let m = if v < 1.0 { v } else { 1.0 };
    if m > 0.0 { m } else { 0.0 }
}

/// Python's float `%`: the result takes the divisor's sign.
pub fn pymod(a: f64, b: f64) -> f64 {
    let r = a % b;
    if r != 0.0 && ((r < 0.0) != (b < 0.0)) { r + b } else { r }
}

/// Python's `int(round(v))`: ties to even.
pub fn round_int(v: f64) -> i64 {
    v.round_ties_even() as i64
}

/// Signed distance (<0 inside) to a chevron: two strokes from the corners at
/// `tip + height` to the tip at (cx, tip).
pub fn chevron_dist(x: f64, y: f64, cx: f64, tip: f64, half_w: f64, height: f64, thick: f64) -> f64 {
    let seg = |ax: f64, ay: f64, bx: f64, by: f64| {
        let (px, py) = (x - ax, y - ay);
        let (dx, dy) = (bx - ax, by - ay);
        let t = clamp((px * dx + py * dy) / (dx * dx + dy * dy));
        let (ex, ey) = (px - dx * t, py - dy * t);
        ex.hypot(ey)
    };
    let base = tip + height;
    let d = seg(cx - half_w, base, cx, tip).min(seg(cx + half_w, base, cx, tip));
    d - thick / 2.0
}

/// (top y, height, half width) of the strip across the lower disc.
pub fn strip(disc_r: f64) -> (f64, f64, f64) {
    (SIZE as f64 / 2.0 + disc_r * 0.46, (disc_r * 0.15).max(1.5), disc_r * 0.6)
}

/// (centre x, tip y, half width, height, thickness) of each chevron.
pub fn chevrons(rows: &[usize], disc_r: f64) -> Vec<(f64, f64, f64, f64, f64)> {
    if rows.is_empty() {
        return Vec::new();
    }
    let c = SIZE as f64 / 2.0;
    let k = disc_r / 11.95;
    let top = c - disc_r * 0.74;
    let bottom = strip(disc_r).0 - 1.3;
    let n = rows.len();
    let cols = *rows.iter().max().unwrap();
    let (h, th, hw) = if cols == 1 {
        match n {
            1 => (5.6, 3.4, 6.4),
            2 => (4.0, 2.5, 6.0),
            _ => (2.9, 1.8, 5.6),
        }
    } else if n == 2 {
        (3.2, 2.0, 3.3)
    } else {
        (2.6, 1.7, 3.0)
    };
    let (h, th, hw) = (h * k, th * k, hw * k);
    let span = bottom - top - th / 2.0 - h - th * 0.8;
    let gap = if n > 1 { span / (n - 1) as f64 } else { 0.0 };
    let first = top + th / 2.0 + if n == 1 { span / 2.0 } else { 0.0 };
    let pitch = 2.0 * hw + th + 2.0 * k;
    let mut out = Vec::new();
    for (i, &m) in rows.iter().enumerate() {
        let y = first + i as f64 * gap;
        for j in 0..m {
            out.push((c + (j as f64 - (m as f64 - 1.0) / 2.0) * pitch, y, hw, h, th));
        }
    }
    out
}

/// A pixel as ARGB 4444.
pub fn argb4444(px: Rgba) -> u16 {
    let q = |v: f64| round_int(clamp(v) * 15.0) as u16;
    let a4 = q(px[3]);
    if a4 == 0 {
        return 0;
    }
    (a4 << 12) | (q(px[0]) << 8) | (q(px[1]) << 4) | q(px[2])
}

/// The picture as 24*24 ARGB 4444 words, supersampled 8 by 8, top row first.
pub fn draw_words(f: &Sampler) -> Vec<u16> {
    let mut out = Vec::with_capacity(SIZE * SIZE);
    let n2 = (SS * SS) as f64;
    for py in 0..SIZE {
        for px in 0..SIZE {
            let mut acc = [0.0f64; 4];
            for sy in 0..SS {
                for sx in 0..SS {
                    let [r, g, b, a] = f(
                        px as f64 + (sx as f64 + 0.5) / SS as f64,
                        py as f64 + (sy as f64 + 0.5) / SS as f64,
                    );
                    acc[0] += r * a;
                    acc[1] += g * a;
                    acc[2] += b * a;
                    acc[3] += a;
                }
            }
            let a = acc[3] / n2;
            out.push(if a <= 0.0 {
                0
            } else {
                argb4444([acc[0] / acc[3], acc[1] / acc[3], acc[2] / acc[3], a])
            });
        }
    }
    out
}

/// The same drawing sampled at `size` by `size` (512), 3 by 3 samples a
/// pixel, 8 bits a channel: straight RGBA bytes.
pub fn draw_hires(size: usize, f: &Sampler) -> Vec<u8> {
    let k = SIZE as f64 / size as f64;
    let n2 = (HIRES_SS * HIRES_SS) as f64;
    let mut out = Vec::with_capacity(size * size * 4);
    for py in 0..size {
        for px in 0..size {
            let (mut ar, mut ag, mut ab, mut aa) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
            for sy in 0..HIRES_SS {
                let yy = (py as f64 + (sy as f64 + 0.5) / HIRES_SS as f64) * k;
                for sx in 0..HIRES_SS {
                    let [r, g, b, a] = f((px as f64 + (sx as f64 + 0.5) / HIRES_SS as f64) * k, yy);
                    if a != 0.0 {
                        ar += r;
                        ag += g;
                        ab += b;
                        aa += 1.0;
                    }
                }
            }
            if aa != 0.0 {
                out.push(round_int(clamp(ar / aa) * 255.0) as u8);
                out.push(round_int(clamp(ag / aa) * 255.0) as u8);
                out.push(round_int(clamp(ab / aa) * 255.0) as u8);
                out.push(round_int(aa / n2 * 255.0) as u8);
            } else {
                out.extend_from_slice(&[0, 0, 0, 0]);
            }
        }
    }
    out
}

/// A 512 picture halved to 256: a box filter over premultiplied colour.
/// (Pillow's own rounding is not reproduced; see the module's report.)
pub fn halve(raw: &[u8], size: usize) -> Vec<u8> {
    let h = size / 2;
    let mut out = Vec::with_capacity(h * h * 4);
    for y in 0..h {
        for x in 0..h {
            let (mut c, mut a) = ([0.0f64; 3], 0.0f64);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let i = ((2 * y + dy) * size + 2 * x + dx) * 4;
                let al = raw[i + 3] as f64;
                for k in 0..3 {
                    c[k] += raw[i + k] as f64 * al;
                }
                a += al;
            }
            if a == 0.0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                for v in c {
                    out.push(round_int(v / a).clamp(0, 255) as u8);
                }
                out.push(round_int(a / 4.0).clamp(0, 255) as u8);
            }
        }
    }
    out
}

/// ARGB 4444 words to straight RGBA bytes (each nibble times 17).
pub fn words_rgba(words: &[u16]) -> Vec<u8> {
    let mut out = Vec::with_capacity(words.len() * 4);
    for &v in words {
        out.push((((v >> 8) & 15) * 17) as u8);
        out.push((((v >> 4) & 15) * 17) as u8);
        out.push(((v & 15) * 17) as u8);
        out.push((((v >> 12) & 15) * 17) as u8);
    }
    out
}

/// RGBA enlarged `z` times, nearest neighbour.
pub fn enlarge(rgba: &[u8], w: usize, z: usize) -> Vec<u8> {
    let h = rgba.len() / 4 / w;
    let mut out = Vec::with_capacity(rgba.len() * z * z);
    for y in 0..h * z {
        for x in 0..w * z {
            let i = ((y / z) * w + x / z) * 4;
            out.extend_from_slice(&rgba[i..i + 4]);
        }
    }
    out
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

/// A PNG of straight RGBA bytes (stored, not compressed: no dependency).
pub fn png(w: usize, h: usize, rgba: &[u8]) -> Vec<u8> {
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    }
    let mut raw = Vec::with_capacity((w * 4 + 1) * h);
    for y in 0..h {
        raw.push(0);
        raw.extend_from_slice(&rgba[y * w * 4..(y + 1) * w * 4]);
    }
    let mut z = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65535).peekable();
    while let Some(b) = blocks.next() {
        z.push(u8::from(blocks.peek().is_none()));
        z.extend_from_slice(&(b.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(b.len() as u16)).to_le_bytes());
        z.extend_from_slice(b);
    }
    let (mut s1, mut s2) = (1u32, 0u32);
    for &b in &raw {
        s1 = (s1 + b as u32) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    z.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// `f(0..n)` on `jobs` threads, results in order.
pub fn par_map<T: Send>(n: usize, jobs: usize, f: &(dyn Fn(usize) -> T + Sync)) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let mut all: Vec<(usize, T)> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..jobs.clamp(1, n.max(1)))
            .map(|_| {
                s.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let i = next.fetch_add(1, Ordering::Relaxed);
                        if i >= n {
                            break mine;
                        }
                        mine.push((i, f(i)));
                    }
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().expect("medal worker panicked")).collect()
    });
    all.sort_by_key(|(i, _)| *i);
    all.into_iter().map(|(_, t)| t).collect()
}

pub fn default_jobs() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// The `[u16; 576]` constant of a picture, rows of 24 words.
pub fn rs_const(name: &str, words: &[u16]) -> String {
    let mut s = format!("#[rustfmt::skip]\npub const {name}: [u16; 576] = [\n");
    for y in 0..SIZE {
        let row: Vec<String> = words[y * SIZE..(y + 1) * SIZE].iter().map(|v| format!("0x{v:04x}")).collect();
        s.push_str("    ");
        s.push_str(&row.join(", "));
        s.push_str(",\n");
    }
    s.push_str("];\n");
    s
}

pub fn write_file(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    std::fs::write(path, data).with_context(|| format!("writing {}", path.display()))
}

/// The files of one medal under `dir`: game/, big/ and (with `hires`) hires/.
/// `sampler` draws it again at 512 for the hires files.
pub fn write_medal_files(dir: &Path, id: &str, words: &[u16], hires: Option<&Sampler>) -> Result<()> {
    let rgba = words_rgba(words);
    write_file(&dir.join("game").join(format!("{id}.png")), &png(SIZE, SIZE, &rgba))?;
    write_file(&dir.join("big").join(format!("{id}.png")), &png(SIZE * 8, SIZE * 8, &enlarge(&rgba, SIZE, 8)))?;
    if let Some(f) = hires {
        let big = draw_hires(HIRES, f);
        write_file(&dir.join("hires").join(format!("{id}-512.png")), &png(HIRES, HIRES, &big))?;
        write_file(&dir.join("hires").join(format!("{id}-256.png")), &png(HIRES / 2, HIRES / 2, &halve(&big, HIRES)))?;
    }
    Ok(())
}

/// The workspace root, from this crate's manifest.
pub fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

pub fn art_rs_path() -> PathBuf {
    repo_root().join("crates/formats/font/src/medals/art.rs")
}

/// A tiny argument reader: `--flag value` and bare `--flag`.
pub struct Args<'a> {
    rest: &'a [String],
    i: usize,
}

impl<'a> Args<'a> {
    pub fn new(rest: &'a [String]) -> Self {
        Self { rest, i: 0 }
    }
    pub fn next_flag(&mut self) -> Option<&'a str> {
        let f = self.rest.get(self.i)?;
        self.i += 1;
        Some(f.as_str())
    }
    pub fn value(&mut self, flag: &str) -> Result<String> {
        let v = self.rest.get(self.i).with_context(|| format!("{flag} needs a value"))?;
        self.i += 1;
        Ok(v.clone())
    }
}
