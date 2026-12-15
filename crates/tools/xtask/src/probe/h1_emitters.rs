//! `probe h1-emitters [map...]`: every Halo 1 shader's radiosity
//! properties, per map, read off the Xbox disc
//! (docs/engine/native-render/h1-shaders.md, "Radiosity emitters").
//!
//! ```text
//! cargo xtask probe h1-emitters hangemhigh     # needs disc/halo1.iso (H1_ISO)
//! cargo xtask probe h1-emitters --all hangemhigh
//! ```
//!
//! A shader tag starts with its radiosity properties: flags `u16` `+0x00`,
//! detail level `u16` `+0x02`, power `f32` `+0x04`, emitted colour `+0x08`,
//! tint `+0x14` (`h1_contract::shaders::Radiosity`). Prints each shader
//! with power above zero (`--all`: every shader), its group, power, colour
//! and tint; a `sotr`'s maps too, since one with no bitmap draws nothing
//! and lights the bake alone, and a `senv`'s self-illumination map with
//! the words before it (its three ramps' on and off colours, from
//! `+0x19c`). Every map on the disc when none is named.

use anyhow::{Result, anyhow};

use super::h2map::{Iso, cstr_at, disc_path, f32_at, u32_at};
use super::night_reference::h1_inflate;

const USAGE: &str = "\
cargo xtask probe h1-emitters [--all] [map...]
  reads disc/halo1.iso (H1_ISO); every map when none is named
  --all  every shader, not only those with radiosity power above zero
";

/// The nine shader groups, as the tag array stores their codes (reversed).
const GROUPS: [(&[u8; 4], &str); 9] = [
    (b"vnes", "senv"),
    (b"osos", "soso"),
    (b"rtos", "sotr"),
    (b"ihcs", "schi"),
    (b"xecs", "scex"),
    (b"taws", "swat"),
    (b"algs", "sgla"),
    (b"tems", "smet"),
    (b"alps", "spla"),
];

/// A `sotr`'s maps block (`h1_contract::shaders::generic::MAPS`), its
/// element size and the bitmap reference's id word in an element.
const SOTR_MAPS: usize = 0x54;
const SOTR_MAP_STRIDE: usize = 0x64;
const SOTR_MAP_ID: usize = 0x1c + 12;
/// A `senv`'s self-illumination map (`h1_contract::shaders::environment::ILLUMINATION`)
/// and the start of the words before it the probe prints with it.
const SENV_ILLUMINATION: usize = 0x254;
const SENV_SELF_ILLUM: usize = 0x19c;

pub fn run(args: &[String]) -> Result<bool> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print!("{USAGE}");
        return Ok(true);
    }
    let all = args.iter().any(|a| a == "--all");
    let wanted: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "--all").collect();
    let iso = Iso::open(&disc_path("H1_ISO", "halo1.iso"))?;
    let mut maps: Vec<String> = iso
        .files()
        .iter()
        .filter_map(|f| f.0.strip_prefix("maps/").and_then(|n| n.strip_suffix(".map")).map(str::to_string))
        .filter(|n| !matches!(n.as_str(), "ui" | "bitmaps" | "sounds" | "loc"))
        .filter(|n| wanted.is_empty() || wanted.contains(&n.as_str()))
        .collect();
    maps.sort();
    if maps.is_empty() {
        println!("no such map on the disc");
        return Ok(false);
    }
    const BASE: i64 = 0x803A_6000;
    for name in maps {
        let (off, size) = iso.find(&format!("maps/{name}.map"))?;
        let data = h1_inflate(&iso.read(off, size as usize)?)?;
        let ioff = u32_at(&data, 0x10)? as i64;
        let at = |a: u32| -> Result<usize> {
            usize::try_from(ioff + (a as i64 - BASE)).map_err(|_| anyhow!("address {a:#x} is before the map's tag data"))
        };
        let arr = u32_at(&data, ioff as usize)?;
        let count = u32_at(&data, ioff as usize + 12)? as usize;
        let tag_name = |id: u32| -> Result<String> {
            let entry = at(arr)? + (id & 0xffff) as usize * 0x20;
            cstr_at(&data, at(u32_at(&data, entry + 0x10)?)?)
        };
        let (mut shaders, mut emitters) = (0, 0);
        println!("H1 {name}");
        for i in 0..count {
            let entry = at(arr)? + i * 0x20;
            let class = data.get(entry..entry + 4).ok_or_else(|| anyhow!("tag entry {i} runs past the map"))?;
            let Some(group) = GROUPS.iter().find(|g| g.0 == class).map(|g| g.1) else { continue };
            shaders += 1;
            let tag = cstr_at(&data, at(u32_at(&data, entry + 0x10)?)?)?;
            let d = at(u32_at(&data, entry + 0x14)?)?;
            let head = u32_at(&data, d)?;
            let (flags, detail) = (head & 0xffff, head >> 16);
            let power = f32_at(&data, d + 4)?;
            let rgb = |o: usize| -> Result<[f32; 3]> {
                Ok([f32_at(&data, d + o)?, f32_at(&data, d + o + 4)?, f32_at(&data, d + o + 8)?])
            };
            let (colour, tint) = (rgb(0x08)?, rgb(0x14)?);
            let emits = power.is_finite() && power > 0.0;
            emitters += usize::from(emits);
            if !(emits || all) {
                continue;
            }
            println!(
                "  {group} {tag}: power {power} colour {:.3} {:.3} {:.3} tint {:.3} {:.3} {:.3} flags {flags:#x} detail {detail}",
                colour[0], colour[1], colour[2], tint[0], tint[1], tint[2]
            );
            if group == "sotr" {
                let n = u32_at(&data, d + SOTR_MAPS)? as usize;
                let p = u32_at(&data, d + SOTR_MAPS + 4)?;
                let mut names = Vec::new();
                for k in 0..n {
                    let id = u32_at(&data, at(p)? + k * SOTR_MAP_STRIDE + SOTR_MAP_ID)?;
                    names.push(if id == u32::MAX { "null".to_string() } else { tag_name(id)? });
                }
                println!("    maps: {}", if names.is_empty() { "none".to_string() } else { names.join(", ") });
            }
            if group == "senv" {
                let id = u32_at(&data, d + SENV_ILLUMINATION + 12)?;
                if id != u32::MAX {
                    let words: Vec<String> = (SENV_SELF_ILLUM..SENV_ILLUMINATION)
                        .step_by(4)
                        .map(|o| f32_at(&data, d + o).map(|f| format!("{o:#x}={f:.3}")))
                        .collect::<Result<_>>()?;
                    println!("    self-illumination map {}; {}", tag_name(id)?, words.join(" "));
                }
            }
        }
        println!("  {emitters} of {shaders} shaders have radiosity power above zero");
    }
    Ok(true)
}
