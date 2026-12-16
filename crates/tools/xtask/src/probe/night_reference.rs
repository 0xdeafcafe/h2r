//! `probe night-reference h1|h2|h3`: the night reference's numbers, read off
//! the owner's discs without a build
//! (docs/engine/native-render/notes/2026-12-12-halo-night-reference.md).
//!
//! ```text
//! cargo xtask probe night-reference h2 > h2.txt     # needs disc/halo2.iso (H2_ISO)
//! cargo xtask probe night-reference h1 > h1.txt     # needs disc/halo1.iso (H1_ISO)
//! cargo xtask probe night-reference h3 > h3.txt     # needs disc/halo3.iso (H3_ISO)
//! ```
//!
//! Prints, per map, every sky tag's lights, fog and ambient (Halo 1: the
//! sky's two ambient colours, two fog runs, lights; Halo 2: the fallback
//! object-light colour, the fog and tint blocks, the lights, and every
//! scenario atmosphere's first fog; Halo 3: every `skya` atmosphere
//! setting). The ignored Rust tests `night_reference_h1`,
//! `night_reference_h2` (crates/games/h1-assets/src/sky/night_reference.rs)
//! and `night_reference_h3` (crates/games/h3-convert/src/night_reference.rs)
//! print the same through the repo's own readers.

use anyhow::{Result, anyhow, bail};

use super::h2map::{Iso, MP, Map, SP, cstr_at, disc_path, f32_at, h2_iso_path, u32_at};

const USAGE: &str = "\
cargo xtask probe night-reference h1|h2|h3 > out.txt
  h2  reads disc/halo2.iso (H2_ISO)
  h1  reads disc/halo1.iso (H1_ISO)
  h3  reads disc/halo3.iso (H3_ISO)
";

fn lum(c: &[f32]) -> f64 {
    0.2126 * c[0] as f64 + 0.7152 * c[1] as f64 + 0.0722 * c[2] as f64
}

fn rgb(c: &[f32]) -> String {
    format!("{:.3} {:.3} {:.3} (L {:.3})", c[0], c[1], c[2], lum(c))
}

/// Python's `%g`: six significant digits, trailing zeros dropped.
fn g(x: f64) -> String {
    fn trim(s: &str) -> String {
        if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s.to_string() }
    }
    if x == 0.0 {
        return "0".into();
    }
    if !x.is_finite() {
        return if x.is_nan() { "nan".into() } else if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let e = format!("{x:.5e}");
    let (mant, exp) = e.split_once('e').unwrap_or((e.as_str(), "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    if !(-4..6).contains(&exp) {
        format!("{}e{}{:02}", trim(mant), if exp < 0 { '-' } else { '+' }, exp.abs())
    } else {
        trim(&format!("{:.*}", (5 - exp) as usize, x))
    }
}

fn light_line(col: &[f32], power: f32, yaw: f32, pitch: f32) -> String {
    format!(
        "  light {} power {:.3} yaw {:.1} pitch {:.1}",
        rgb(col),
        power,
        (yaw as f64).to_degrees(),
        (pitch as f64).to_degrees()
    )
}

fn h2() -> Result<()> {
    let iso = Iso::open(&h2_iso_path())?;
    let names: Vec<&str> = SP.iter().chain(MP.iter()).copied().collect();
    for name in names {
        let m = match Map::open(&iso, name) {
            Ok(m) => m,
            Err(e) => {
                // A map the disc does not have.
                println!("H2 {name}: {e}");
                continue;
            }
        };
        for (tag_name, t) in m.find("sky ", None) {
            let addr = t.addr;
            println!("H2 {name} sky {}", tag_name.unwrap_or("None"));
            println!("  fallback {}", rgb(&m.f32s(addr + 0x34, 3)?));
            for (label, off) in [("fogA", 0x48), ("fogB", 0x50)] {
                for (k, e) in m.block(addr, off, 0x18)?.into_iter().enumerate() {
                    let c = m.f32s(e, 6)?;
                    println!("  {label}[{k}] {} fraction {:.3} tail {:.3} {:.3}", rgb(&c[..3]), c[3], c[4], c[5]);
                }
            }
            for e in m.block(addr, 0x58, 0x10)? {
                let c = m.f32s(e, 4)?;
                println!("  tint {} scalar {:.3}", rgb(&c[..3]), c[3]);
            }
            for e in m.block(addr, 0x78, 0x34)? {
                let yp = m.f32s(e + 0x0C, 2)?;
                for p in m.block(e, 0x2C, 0x28)? {
                    let col = m.f32s(p + 0x08, 3)?;
                    let power = m.f32s(p + 0x14, 1)?[0];
                    println!("{}", light_line(&col, power, yp[0], yp[1]));
                }
            }
        }
        for (_, t) in m.find("scnr", None) {
            for (k, e) in m.block(t.addr, 0x340, 0xF4)?.into_iter().enumerate() {
                let c = m.f32s(e + 0x04, 3)?;
                let d = m.f32s(e + 0x18, 3)?;
                println!(
                    "H2 {name} atmosphere[{k}] {} density {:.3} start {} opaque {}",
                    rgb(&c),
                    d[0],
                    g(d[1] as f64),
                    g(d[2] as f64)
                );
            }
        }
    }
    Ok(())
}

/// The body of a Halo 1 Xbox map: one zlib stream after the 0x800 header.
pub(super) fn h1_inflate(raw: &[u8]) -> Result<Vec<u8>> {
    const HEADER: usize = 0x800;
    if raw.len() < HEADER {
        bail!("map shorter than its header");
    }
    let file_len = u32_at(raw, 8)? as usize;
    let want = file_len.saturating_sub(HEADER);
    let mut body = vec![0u8; want];
    let (out, code) = zlib_rs::decompress_slice(&mut body, &raw[HEADER..], zlib_rs::InflateConfig::default());
    let got = out.len();
    match code {
        zlib_rs::ReturnCode::Ok | zlib_rs::ReturnCode::BufError => {}
        e => bail!("corrupt or short zlib stream: {e:?}"),
    }
    body.truncate(got);
    let mut data = raw[..HEADER].to_vec();
    data.extend_from_slice(&body);
    Ok(data)
}

fn h1() -> Result<()> {
    let iso = Iso::open(&disc_path("H1_ISO", "halo1.iso"))?;
    const BASE: i64 = 0x803A_6000;
    for name in ["a10", "a30", "a50", "b30", "b40", "c10", "c20", "c40", "d20", "d40"] {
        let Ok((off, size)) = iso.find(&format!("maps/{name}.map")) else {
            println!("H1 {name}: not on the disc");
            continue;
        };
        let raw = iso.read(off, size as usize)?;
        let data = h1_inflate(&raw)?;
        let ioff = u32_at(&data, 0x10)? as i64;
        let at = |a: u32| -> Result<usize> {
            let o = ioff + (a as i64 - BASE);
            usize::try_from(o).map_err(|_| anyhow!("address {a:#x} is before the map's tag data"))
        };
        let arr = u32_at(&data, ioff as usize)?;
        let cnt = u32_at(&data, ioff as usize + 12)? as usize;
        for i in 0..cnt {
            let eo = at(arr)? + i * 0x20;
            let class = data.get(eo..eo + 4).ok_or_else(|| anyhow!("tag entry {i} runs past the map"))?;
            if class != b" yks" {
                continue;
            }
            let na = u32_at(&data, eo + 0x10)?;
            let da = u32_at(&data, eo + 0x14)?;
            let tag = cstr_at(&data, at(na)?)?;
            let d = at(da)?;
            let mut s = [0f32; 20];
            for (k, slot) in s.iter_mut().enumerate() {
                *slot = f32_at(&data, d + 0x48 + k * 4)?;
            }
            println!("H1 {name} sky {tag}");
            println!("  ambient1 {} fraction {:.3}; ambient2 {}", rgb(&s[0..3]), s[3], rgb(&s[4..7]));
            for (label, k) in [("fogA", 4usize), ("fogB", 12usize)] {
                if s[k + 5] > 0.0 {
                    println!(
                        "  {label} {} density {:.3} start {} opaque {}",
                        rgb(&s[k..k + 3]),
                        s[k + 5],
                        g(s[k + 6] as f64),
                        g(s[k + 7] as f64)
                    );
                }
            }
            let lc = u32_at(&data, d + 0xC4)? as usize;
            let lp = u32_at(&data, d + 0xC8)?;
            for j in 0..lc {
                let le = at(lp)? + j * 0x74;
                let col = [f32_at(&data, le + 0x50)?, f32_at(&data, le + 0x54)?, f32_at(&data, le + 0x58)?];
                let power = f32_at(&data, le + 0x5C)?;
                let yaw = f32_at(&data, le + 0x68)?;
                let pitch = f32_at(&data, le + 0x6C)?;
                println!("{}", light_line(&col, power, yaw, pitch));
            }
        }
    }
    Ok(())
}

fn be_u32(b: &[u8], at: usize) -> Result<u32> {
    let s = b.get(at..at + 4).ok_or_else(|| anyhow!("read of 4 bytes at {at:#x} runs past the end ({:#x})", b.len()))?;
    Ok(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn be_f32(b: &[u8], at: usize) -> Result<f32> {
    Ok(f32::from_bits(be_u32(b, at)?))
}

fn be_u16(b: &[u8], at: usize) -> Result<u16> {
    let s = b.get(at..at + 2).ok_or_else(|| anyhow!("read of 2 bytes at {at:#x} runs past the end ({:#x})", b.len()))?;
    Ok(u16::from_be_bytes([s[0], s[1]]))
}

/// Halo 3: every map's `skya` atmosphere settings (the sun a setting
/// overrides: colour, intensity; the fog's thickness). The disc is XGD2
/// and the maps are big-endian.
fn h3() -> Result<()> {
    let iso = Iso::open(&disc_path("H3_ISO", "halo3.iso"))?;
    let mut maps: Vec<(String, u64)> = iso
        .files()
        .iter()
        .filter(|f| f.0.starts_with("maps/") && f.0.ends_with(".map"))
        .map(|f| (f.0.clone(), f.1))
        .collect();
    maps.sort();
    for (path, base) in maps {
        let name = &path[5..path.len() - 4];
        let h = iso.read(base, 0x3000)?;
        let be = |o: usize| be_u32(&h, o);
        let meta_base = be(0x2E8)? as i64;
        let mut sections = [(0u32, 0u32); 4];
        for (i, s) in sections.iter_mut().enumerate() {
            *s = (be(0x47C + 8 * i)?, be(0x46C + 4 * i)?);
        }
        let index = be(0x10)?;
        if index == 0 {
            continue;
        }
        // The debug section's bytes (names) and the tag section's (metadata).
        let debug = |v: u32, n: usize| -> Result<Vec<u8>> {
            let (va, mask) = sections[0];
            let o = base as i64 + va.wrapping_add(mask) as i64 + (v as i64 - va as i64);
            iso.read(u64::try_from(o).map_err(|_| anyhow!("{path}: debug address {v:#x} is before the file"))?, n)
        };
        let tag = |addr: u32, n: usize| -> Result<Vec<u8>> {
            let (va, mask) = sections[2];
            let o = base as i64 + va.wrapping_add(mask) as i64 + (addr as i64 - meta_base);
            iso.read(u64::try_from(o).map_err(|_| anyhow!("{path}: tag address {addr:#x} is before the file"))?, n)
        };

        let head = tag(index, 24)?;
        let ng = be_u32(&head, 0)? as usize;
        let gp = be_u32(&head, 4)?;
        let nt = be_u32(&head, 8)? as usize;
        let tp = be_u32(&head, 12)?;
        let gb = tag(gp, ng * 16)?;
        let groups: Vec<String> = (0..ng)
            .map(|i| gb.get(i * 16..i * 16 + 4).unwrap_or(&[]).iter().map(|&c| c as char).collect())
            .collect();
        let tb = tag(tp, nt * 8)?;
        let count = be(0x2B4)? as usize;
        let data = be(0x2B8)?;
        let size = be(0x2BC)? as usize;
        let idx = be(0x2C0)?;
        let ix = debug(idx, count * 4)?;
        let blob = debug(data, size)?;
        for i in 0..nt {
            let g = be_u16(&tb, i * 8)? as i16;
            let addr = be_u32(&tb, i * 8 + 4)?;
            if g < 0 || addr == 0 || groups.get(g as usize).map(String::as_str) != Some("skya") {
                continue;
            }
            let o = if i < count { be_u32(&ix, i * 4)? as i32 } else { -1 };
            let tname = if o >= 0 {
                let tail = blob.get(o as usize..).unwrap_or(&[]);
                let end = tail.iter().position(|&c| c == 0).unwrap_or(tail.len());
                tail[..end].iter().map(|&c| c as char).collect::<String>()
            } else {
                "?".to_string()
            };
            let root = tag(addr, 0x4C)?;
            let n = be_u32(&root, 0x34)?;
            let a = be_u32(&root, 0x38)?;
            for k in 0..n {
                let e = tag(a.wrapping_add(k.wrapping_mul(0xA4)), 0xA4)?;
                let flags = be_u16(&e, 0)?;
                let pitch = be_f32(&e, 8)?;
                let heading = be_f32(&e, 12)?;
                let col = [be_f32(&e, 0x10)?, be_f32(&e, 0x14)?, be_f32(&e, 0x18)?];
                let intensity = be_f32(&e, 0x1C)?;
                let sea = be_f32(&e, 0x20)?;
                let maxfog = be_f32(&e, 0x40)?;
                println!(
                    "H3 {name} {tname} [{k}] flags {flags} pitch {:.1} heading {:.1} colour {} intensity {:.3} max_fog {:.3} sea {:.2}",
                    pitch,
                    heading,
                    rgb(&col),
                    intensity,
                    maxfog,
                    sea
                );
            }
        }
    }
    Ok(())
}

pub fn run(args: &[String]) -> Result<bool> {
    match args.first().map(String::as_str) {
        Some("h1") => h1()?,
        Some("h2") => h2()?,
        Some("h3") => h3()?,
        Some("-h" | "--help") => {
            print!("{USAGE}");
            return Ok(true);
        }
        _ => {
            eprint!("{USAGE}");
            return Ok(false);
        }
    }
    Ok(true)
}
