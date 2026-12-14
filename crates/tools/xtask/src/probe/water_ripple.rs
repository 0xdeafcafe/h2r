//! `cargo xtask probe h3-water-ripple`: the pieces of Halo 3's water ripple
//! and underwater path, read off the retail disc
//! (docs/games/h3/notes/2026-12-09-h3-water-ripple-underwater.md).

use anyhow::{Context, Result, bail};

use super::h3map::{self, H3Map, be16, be32, bef, bei16, compiled, g, hex, pick, tag_ref};

const USAGE: &str = "\
cargo xtask probe h3-water-ripple <halo3.iso> <map> list <substring>...
cargo xtask probe h3-water-ripple <halo3.iso> <map> shader <pixl|vtsh> <tag path>
cargo xtask probe h3-water-ripple <halo3.iso> <map> bitmap <tag path>
cargo xtask probe h3-water-ripple <halo3.iso> <map> raw <group> <tag path> [bytes]
cargo xtask probe h3-water-ripple <halo3.iso> <map> shaderrefs <group> [substring]
cargo xtask probe h3-water-ripple <halo3.iso> <map> glvs <tag path> [shader index...]
cargo xtask probe h3-water-ripple <halo3.iso> <map> underwater
cargo xtask probe h3-water-ripple <halo3.iso> <map> ripples
cargo xtask probe h3-water-ripple <halo3.iso> <map> anim <rmw tag path>

Read only. `list` prints the tags whose names hold a substring. `shader`
prints a standalone `pixl` or `vtsh` tag (the ones no render method template
names, such as rasterizer\\shaders\\water_ripple): its entry point flags, every
compiled shader's constant table, literals and microcode. `bitmap` prints a
`bitm` tag's usage, flags and each image's size, format and mip count. `raw`
hexdumps a tag's root struct. `shaderrefs` lists every tag of that group the
map holds, for finding what names a shader. `glvs` prints a global vertex
shader tag's compiled shaders. `underwater` prints each sky's underwater
settings, `ripples` the globals' ripple bitmaps per material, `anim` an
`rmw ` tag's animated parameters and overlays.
";

const FMT: [&str; 40] = [
    "a8",
    "y8",
    "ay8",
    "a8y8",
    "r8",
    "unused2",
    "r5g6b5",
    "unused3",
    "a1r5g5b5",
    "a4r4g4b4",
    "x8r8g8b8",
    "a8r8g8b8",
    "unused4",
    "unused5",
    "dxt1",
    "dxt3",
    "dxt5",
    "a4r4g4b4_font",
    "unused7",
    "unused8",
    "software_rgbfp32",
    "unused9",
    "v8u8",
    "g8b8",
    "abgrfp32",
    "abgrfp16",
    "q8w8v8u8",
    "a2r10g10b10",
    "a16b16g16r16",
    "v16u16",
    "dxt3a",
    "dxt5a",
    "dxt3a_1111",
    "dxn",
    "ctx1",
    "dxt3a_alpha",
    "dxt3a_mono",
    "dxt5a_alpha",
    "dxt5a_mono",
    "dxn_mono_alpha",
];
const KIND: [&str; 4] = ["2d", "3d", "cube", "array"];
const USAGE_NAMES: [&str; 25] = [
    "diffuse_map",
    "specular_map",
    "bump_map_from_height_map",
    "detail_bump_map",
    "detail_map",
    "self_illum_map",
    "change_color_map",
    "cube_map_reflection_map",
    "sprite_additive",
    "sprite_blend",
    "sprite_double_multiply",
    "interface_bitmap",
    "warp_map_embm",
    "vector_map",
    "3d_texture",
    "float_map_warning",
    "height_map_for_parallax",
    "zbrush_bump_map",
    "blend_map_linear_for_terrains",
    "palettized_effects_only",
    "chud_related",
    "lightmap_array",
    "water_array",
    "interface_sprite",
    "interface_gradient",
];
const CURVE: [&str; 6] = ["unknown", "xrgb_gamma_about_2_0", "gamma_2_0", "linear", "offset_log", "srgb"];

/// An integer as `int(x, 0)` reads it: `0x` hex, `0o` octal, `0b` binary or decimal.
fn parse_int(s: &str) -> Result<usize> {
    let t = s.trim();
    let r = if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        usize::from_str_radix(h, 16)
    } else if let Some(o) = t.strip_prefix("0o") {
        usize::from_str_radix(o, 8)
    } else if let Some(b) = t.strip_prefix("0b") {
        usize::from_str_radix(b, 2)
    } else {
        t.parse()
    };
    r.with_context(|| format!("{s} is not a number"))
}

pub fn run(args: &[String]) -> Result<bool> {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        print!("{USAGE}");
        return Ok(true);
    }
    if args.len() < 3 {
        print!("{USAGE}");
        return Ok(false);
    }
    let mut m = h3map::open_iso_map(&args[0], &args[1])?;
    m.load_strings()?;
    let cmd = args[2].as_str();
    let rest = &args[3..];
    let need = |n: usize| -> Result<()> {
        if rest.len() < n {
            bail!("{cmd} needs {n} argument(s)\n\n{USAGE}");
        }
        Ok(())
    };
    match cmd {
        "list" => {
            let pats: Vec<String> = rest.iter().map(|p| p.to_lowercase()).collect();
            for (i, n) in m.names.iter().enumerate() {
                if pats.iter().any(|p| n.to_lowercase().contains(p.as_str())) {
                    println!("{} {} {}", i, m.group(i).unwrap_or("None"), n);
                }
            }
        }
        "shaderrefs" => {
            need(1)?;
            for i in 0..m.tags.len() {
                if m.is(i, &rest[0]) && rest.get(1).is_none_or(|s| m.name(i).to_lowercase().contains(&s.to_lowercase())) {
                    println!("{} {}", i, m.name(i));
                }
            }
        }
        "raw" => {
            need(2)?;
            let i = m.find(&rest[0], &rest[1])?;
            let n = match rest.get(2) {
                Some(s) => parse_int(s)?,
                None => 0x80,
            };
            let b = m.root(i, n)?;
            for (k, row) in b.chunks(16).enumerate() {
                println!("{:04x}  {}", k * 16, hex(row, " "));
            }
        }
        "shader" => {
            need(2)?;
            shader(&m, &rest[0], &rest[1])?;
        }
        "underwater" => underwater(&m)?,
        "glvs" => {
            need(1)?;
            let i = m.find("glvs", &rest[0])?;
            let r = m.root(i, 0x20)?;
            for (k, e) in m.block(&r, 0x10, 0x50)?.iter().enumerate() {
                if rest.len() > 1 && !rest[1..].iter().any(|s| *s == k.to_string()) {
                    continue;
                }
                println!("\n; ----- glvs compiled shader {} gprs={} -----", k, be32(e, 0x48));
                println!("{}", compiled(&m, e, false, true)?);
            }
        }
        "ripples" => ripples(&m)?,
        "anim" => {
            need(1)?;
            anim(&m, &rest[0])?;
        }
        "bitmap" => {
            need(1)?;
            bitmap(&m, &rest[0])?;
        }
        _ => {
            print!("{USAGE}");
            return Ok(false);
        }
    }
    Ok(true)
}

fn shader(m: &H3Map, g_: &str, name: &str) -> Result<()> {
    let pix = g_ == "pixl";
    let i = m.find(g_, name)?;
    let r = m.root(i, 0x20)?;
    println!("; ===== {} {} flags={:#x} version={}", g_, name, be32(&r, 0), be32(&r, 0x10));
    let eps = m.block(&r, 0x4, if pix { 2 } else { 0xC })?;
    for (k, e) in eps.iter().enumerate() {
        if pix {
            println!("; entry point {}: start {} count {}", k, e[0], e[1]);
        } else {
            let vts = m.block(e, 0x0, 2)?;
            let live: Vec<String> =
                vts.iter().enumerate().filter(|(_, v)| v[1] != 0).map(|(t, v)| format!("({}, {}, {})", t, v[0], v[1])).collect();
            println!("; entry point {}: vertex types (type, start, count) [{}]", k, live.join(", "));
        }
    }
    for (k, e) in m.block(&r, 0x14, 0x50)?.iter().enumerate() {
        println!("\n; ----- compiled shader {} gprs={} -----", k, be32(e, 0x48));
        println!("{}", compiled(m, e, pix, true)?);
    }
    Ok(())
}

fn underwater(m: &H3Map) -> Result<()> {
    for i in 0..m.tags.len() {
        if !m.is(i, "skya") {
            continue;
        }
        let r = m.root(i, 0x4C)?;
        let atm = m.block(&r, 0x34, 0xA4)?;
        let uw = m.block(&r, 0x40, 0x14)?;
        for (k, u) in uw.iter().enumerate() {
            println!(
                "{} underwater[{}] name {} murkiness {} fog_color ({}, {}, {})",
                m.name(i),
                k,
                m.sid(be32(u, 0)),
                g(bef(u, 4)),
                g(bef(u, 8)),
                g(bef(u, 12)),
                g(bef(u, 16))
            );
        }
        println!("{} atmosphere_settings {} underwater_settings {}", m.name(i), atm.len(), uw.len());
    }
    Ok(())
}

fn ripples(m: &H3Map) -> Result<()> {
    let gi = (0..m.tags.len()).find(|&i| m.is(i, "matg")).context("the map has no matg tag")?;
    let r = m.root(gi, 0x554)?;
    for e in m.block(&r, 0x17C, 0x170)? {
        let mut row = Vec::new();
        let mut any = false;
        for (lab, off) in [("small", 0x120usize), ("medium", 0x130), ("large", 0x140)] {
            match tag_ref(&e, off) {
                None => row.push(format!("{lab}=-")),
                Some(i) => {
                    any = true;
                    row.push(format!("{}={} {}", lab, m.group(i).unwrap_or("None"), m.name(i)));
                }
            }
        }
        if any {
            println!("{} inherit {:#x} {}", m.sid(be32(&e, 0)), be32(&e, 0x150), row.join(" "));
        }
    }
    Ok(())
}

/// One animated function's `size`, and its first 32 bytes as hex.
fn function_bytes(m: &H3Map, a: &[u8]) -> Result<(u32, String)> {
    let size = be32(a, 0x10);
    let addr = be32(a, 0x1C);
    let fnb = if size != 0 { m.tag(addr, size as usize)? } else { Vec::new() };
    Ok((size, hex(&fnb[..fnb.len().min(32)], " ")))
}

fn anim(m: &H3Map, name: &str) -> Result<()> {
    let i = m.find("rmw ", name)?;
    let r = m.root(i, 0x40)?;
    for p in m.block(&r, 0x1C, 0x3C)? {
        for a in m.block(&p, 0x30, 0x24)? {
            let (size, fnh) = function_bytes(m, &a)?;
            println!(
                "{:<28} type {} input {:#010x} ({}) range {:#010x} ({}) period {} fn {} bytes {}",
                m.sid(be32(&p, 0)),
                be32(&a, 0),
                be32(&a, 4),
                m.sid(be32(&a, 4)),
                be32(&a, 8),
                m.sid(be32(&a, 8)),
                g(bef(&a, 0xC)),
                size,
                fnh
            );
        }
    }
    let posts = m.block(&r, 0x28, 0x84)?;
    let post = posts.first().context("the rmw has no postprocess block")?;
    for a in m.block(post, 0x5C, 0x24)? {
        let (size, fnh) = function_bytes(m, &a)?;
        println!(
            "overlay type {} input {:#010x} ({}) range {:#010x} ({}) period {} fn {} bytes {}",
            be32(&a, 0),
            be32(&a, 4),
            m.sid(be32(&a, 4)),
            be32(&a, 8),
            m.sid(be32(&a, 8)),
            g(bef(&a, 0xC)),
            size,
            fnh
        );
    }
    Ok(())
}

fn bitmap(m: &H3Map, name: &str) -> Result<()> {
    let i = m.find("bitm", name)?;
    let r = m.root(i, 0xA4)?;
    let usage = be32(&r, 0);
    println!(
        "; usage {} ({}) flags {:#06x} curve_mode {} max_mip {}",
        pick(&USAGE_NAMES, usage as i64),
        usage,
        be16(&r, 4),
        r[0x10],
        r[0x11]
    );
    for u in m.block(&r, 0x14, 0x28)? {
        let ty = u[0xD];
        println!(
            "; usage_override gamma {} curve {} slicer {} packer {} type {} ({}) mip_limit {} fmt {}",
            g(bef(&u, 0)),
            be32(&u, 4),
            u[9],
            u[0xC],
            ty,
            KIND.get(ty as usize).copied().unwrap_or("?"),
            bei16(&u, 0xE),
            be32(&u, 0x24)
        );
    }
    for (k, b) in m.block(&r, 0x60, 0x30)?.iter().enumerate() {
        let (w, h, d, t, f) = (bei16(b, 4), bei16(b, 6), b[8] as i8, bei16(b, 0xA), bei16(b, 0xC));
        println!(
            "image {}: {}x{}x{} {} {} mips {} curve {} flags {:#06x} more {:#04x} pixels_off {} size {} hw {:#x}",
            k,
            w,
            h,
            d,
            pick(&KIND, t as i64),
            pick(&FMT, f as i64),
            b[0x14],
            pick(&CURVE, b[0x15] as i64),
            be16(b, 0xE),
            b[9],
            be32(b, 0x18),
            be32(b, 0x1C),
            be32(b, 0x28)
        );
    }
    Ok(())
}
