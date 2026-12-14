//! `cargo xtask probe h3-render-method`: the render methods of a Halo 3
//! retail map: picks, option parameters, template, postprocess values and,
//! with `--ucode`, the template's pixel shaders (docs/games/h3/materials.md).
//!
//! Layouts: crates/games/h3-map/src/defs/{rmdf,rmop,rmsh,rmcs,rmt2,pixl}.txt.

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, bail};

use super::h3map::{self, H3Map, be16, be32, bef, bei16, bei32, compiled, g, hex, tag_ref};

const USAGE: &str = "\
cargo xtask probe h3-render-method <halo3.iso> <map> [name-substring] [--level] [--ucode] [--vtsh]

For each rmsh/rmhg/rmcs/rmtr/rmw/rmd/rmfl whose picks include a self_illumination
plasma, 3_channel_self_illum or multilayer_additive, or that is an rmcs (or whose
name contains the substring), prints the group, name, category=option picks, each
picked option's rmop parameters, the template's parameter names and the
postprocess values. --level keeps the map's own sbsp shaders. --ucode adds the
text of every pixel shader the template names (entry points
$H3_EP, default 1,3,5). --vtsh dumps a global vertex shader tag instead (a glvs
whose name contains $H3_VTSH, default foliage_shared_vertex_shaders; $H3_VTSH_INDEX
picks one shader). Read only.
";

const TYPES: [&str; 6] = ["bitmap", "color", "real", "int", "bool", "argb"];
const EPN: [&str; 18] = [
    "default",
    "albedo",
    "static_default",
    "static_per_pixel",
    "static_per_vertex",
    "static_sh",
    "static_prt_ambient",
    "static_prt_linear",
    "static_prt_quadratic",
    "dynamic_light",
    "shadow_generate",
    "shadow_apply",
    "active_camo",
    "lightmap_debug_mode",
    "vertex_color_lighting",
    "water_tessellation",
    "water_shading",
    "dynamic_light_cinematic",
];
const VT: [&str; 22] = [
    "world",
    "rigid",
    "skinned",
    "particle_model",
    "flat_world",
    "flat_rigid",
    "flat_skinned",
    "screen",
    "debug",
    "transparent",
    "particle",
    "contrail",
    "light_volume",
    "chud_simple",
    "chud_fancy",
    "decorator",
    "tiny_position",
    "patchy_fog",
    "water",
    "ripple",
    "implicit_geometry",
    "beam",
];

type Category = (String, Vec<(String, Option<usize>)>);

pub fn run(args: &[String]) -> Result<bool> {
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let flags: Vec<&String> = args.iter().filter(|a| a.starts_with("--")).collect();
    if flags.iter().any(|f| f.as_str() == "--help") {
        print!("{USAGE}");
        return Ok(true);
    }
    if pos.len() < 2 {
        print!("{USAGE}");
        return Ok(false);
    }
    let has = |f: &str| flags.iter().any(|x| x.as_str() == f);
    let needle = pos.get(2).map(|s| s.to_lowercase());
    let mut m = h3map::open_iso_map(pos[0], pos[1])?;
    m.load_strings()?;
    if has("--vtsh") {
        return vtsh(&m).map(|_| true);
    }
    methods(&m, needle.as_deref(), has("--level"), has("--ucode"))?;
    Ok(true)
}

fn vtsh(m: &H3Map) -> Result<()> {
    let want = std::env::var("H3_VTSH").unwrap_or_else(|_| "foliage_shared_vertex_shaders".to_string()).to_lowercase();
    let only: Option<usize> = match std::env::var("H3_VTSH_INDEX") {
        Ok(s) => Some(s.trim().parse().with_context(|| format!("H3_VTSH_INDEX={s}"))?),
        Err(_) => None,
    };
    // A global vertex shader tag: a block of 22 vertex types (12 bytes: an
    // entry point count, an address, 4 bytes), each a block of 16-byte entry
    // points whose last word is the shader index (-1 none), then a block of
    // 0x50-byte compiled shaders (as `vtsh`).
    for i in 0..m.tags.len() {
        if !m.is(i, "glvs") || !m.name(i).to_lowercase().contains(&want) {
            continue;
        }
        let gr = m.root(i, 0x18)?;
        println!("=== glvs {}", m.name(i));
        for (t, e) in m.block(&gr, 0x0, 12)?.iter().enumerate() {
            let n = be32(e, 0) as usize;
            let at = be32(e, 4);
            if n > 64 {
                continue;
            }
            let mut ix = Vec::new();
            for k in 0..n {
                ix.push(bei32(&m.tag(at.wrapping_add(16 * k as u32), 16)?, 12));
            }
            if ix.iter().any(|&v| v >= 0) {
                let parts: Vec<String> = ix
                    .iter()
                    .enumerate()
                    .filter(|&(_, &v)| v >= 0)
                    .map(|(k, v)| format!("{}={}", EPN.get(k).map(|s| s.to_string()).unwrap_or_else(|| k.to_string()), v))
                    .collect();
                println!("  vertex type {}: {}", VT.get(t).map(|s| s.to_string()).unwrap_or_else(|| t.to_string()), parts.join(" "));
            }
        }
        for (k, e) in m.block(&gr, 0x10, 0x50)?.iter().enumerate() {
            if only.is_some_and(|o| o != k) {
                continue;
            }
            println!("  --- vertex shader [{}] gprs={}", k, be32(e, 0x48));
            println!("{}", compiled(m, e, false, false)?);
        }
    }
    Ok(())
}

/// The option categories of a render method definition (`rmdf`), each with
/// its options' (name, rmop tag).
fn defn(m: &H3Map, cache: &mut HashMap<usize, Vec<Category>>, i: usize) -> Result<Vec<Category>> {
    if let Some(c) = cache.get(&i) {
        return Ok(c.clone());
    }
    let r = m.root(i, 0x5C)?;
    let mut cats = Vec::new();
    for c in m.block(&r, 0x10, 0x18)? {
        let opts = m.block(&c, 4, 0x1C)?.iter().map(|o| (m.sid(be32(o, 0)), tag_ref(o, 4))).collect();
        cats.push((m.sid(be32(&c, 0)), opts));
    }
    cache.insert(i, cats.clone());
    Ok(cats)
}

fn type_name(t: u32) -> String {
    TYPES.get(t as usize).map(|s| s.to_string()).unwrap_or_else(|| t.to_string())
}

fn methods(m: &H3Map, needle: Option<&str>, level_only: bool, want_ucode: bool) -> Result<()> {
    let sb = (0..m.tags.len()).find(|&i| m.is(i, "sbsp")).context("the map has no sbsp tag")?;
    let sr = m.root(sb, 0x388)?;
    let level: HashSet<usize> = m.block(&sr, 0xC0, 0x24)?.iter().filter_map(|e| tag_ref(e, 0)).collect();
    let mut defcache: HashMap<usize, Vec<Category>> = HashMap::new();
    const INTEREST: [&str; 3] = ["plasma", "3_channel_self_illum", "multilayer_additive"];

    for i in 0..m.tags.len() {
        let Some(grp) = m.group(i) else { continue };
        if !["rmsh", "rmhg", "rmcs", "rmtr", "rmw ", "rmd ", "rmfl"].contains(&grp) {
            continue;
        }
        if level_only && !level.contains(&i) {
            continue;
        }
        let r = m.root(i, 0x44)?;
        let Some(d) = tag_ref(&r, 0) else { continue };
        let opts: Vec<i16> = m.block(&r, 0x10, 2)?.iter().map(|o| bei16(o, 0)).collect();
        let mut picks: Vec<(String, (String, Option<usize>), i16)> = Vec::new();
        for (k, (cn, ol)) in defn(m, &mut defcache, d)?.into_iter().enumerate() {
            let v = opts.get(k).copied().unwrap_or(0);
            let o = match usize::try_from(v).ok().and_then(|x| ol.get(x)) {
                Some(o) => o.clone(),
                None => (format!("?{v}"), None),
            };
            picks.push((cn, o, v));
        }
        let text = picks.iter().map(|(c, o, _)| format!("{}={}", c, o.0)).collect::<Vec<_>>().join(" ");
        let mut hit = grp == "rmcs" || INTEREST.iter().any(|t| text.contains(t));
        if let Some(n) = needle {
            hit = m.name(i).to_lowercase().contains(n);
        }
        if !hit {
            continue;
        }
        println!("=== {} {}{}", grp, m.name(i), if level.contains(&i) { " [level]" } else { "" });
        println!("definition: {}", m.name(d));
        println!("picks: {text}");
        for (c, o, _) in &picks {
            let Some(oi) = o.1 else { continue };
            if (grp == "rmcs" || ["self_illumination", "overlay", "edge_fade", "warp"].contains(&c.as_str()))
                && o.0 != "off"
                && o.0 != "none"
            {
                println!("  option {}={} -> {}", c, o.0, m.name(oi));
                let ro = m.root(oi, 0xC)?;
                for p in m.block(&ro, 0x0, 0x48)? {
                    let ty = be32(&p, 4);
                    println!(
                        "    rmop param {:<28} {:<6} extern={} bitmap={} real={} int={} color={}",
                        m.sid(be32(&p, 0)),
                        type_name(ty),
                        be32(&p, 8),
                        m.ref_name(&p, 0xC),
                        g(bef(&p, 0x1C)),
                        bei32(&p, 0x20),
                        hex(&p[0x2C..0x30], "")
                    );
                }
            }
        }
        for p in m.block(&r, 0x1C, 0x3C)? {
            let anim = be32(&p, 0x30);
            println!(
                "  param {:<30} {:<6} bitmap={} real={} int={} anim={}",
                m.sid(be32(&p, 0)),
                type_name(be32(&p, 4)),
                m.ref_name(&p, 8),
                g(bef(&p, 0x18)),
                bei32(&p, 0x1C),
                anim
            );
            for a in m.block(&p, 0x30, 0x24)? {
                let func = if be32(&a, 0x10) != 0 { hex(&m.tag(be32(&a, 0x1C), be32(&a, 0x10) as usize)?, "") } else { String::new() };
                println!(
                    "      anim type={} input={} range={} period={} func={}",
                    be32(&a, 0),
                    m.sid(be32(&a, 4)),
                    m.sid(be32(&a, 8)),
                    g(bef(&a, 0xC)),
                    func
                );
            }
        }
        let pps = m.block(&r, 0x28, 0x84)?;
        let Some(pp) = pps.first() else { continue };
        let t = tag_ref(pp, 0);
        println!("  template: {}", m.ref_name(pp, 0));
        let Some(t) = t else { continue };
        let tr = m.root(t, 0x84)?;
        let fnames: Vec<String> = m.block(&tr, 0x48, 4)?.iter().map(|e| m.sid(be32(e, 0))).collect();
        let tnames: Vec<String> = m.block(&tr, 0x6C, 4)?.iter().map(|e| m.sid(be32(e, 0))).collect();
        let fv = m.block(pp, 0x1C, 0x10)?;
        let tv = m.block(pp, 0x10, 0x18)?;
        println!("  blend_mode: {}", bei32(pp, 0x68));
        for (n, v) in fnames.iter().zip(fv.iter()) {
            println!("    float {:<32} ({}, {}, {}, {})", n, g(bef(v, 0)), g(bef(v, 4)), g(bef(v, 8)), g(bef(v, 12)));
        }
        for (n, v) in tnames.iter().zip(tv.iter()) {
            println!("    tex   {:<32} {} xform={} data={:#x}", n, m.ref_name(v, 0), v[0x15] as i8, be16(v, 0x16));
        }
        for o in m.block(pp, 0x5C, 0x24)? {
            println!("    overlay type={} input={} range={} period={}", be32(&o, 0), m.sid(be32(&o, 4)), m.sid(be32(&o, 8)), g(bef(&o, 0xC)));
        }

        if want_ucode {
            let Some(pi) = tag_ref(&tr, 0x10) else { continue };
            let pr = m.root(pi, 0x20)?;
            let eps: Vec<(usize, usize)> = m.block(&pr, 0x4, 2)?.iter().map(|e| (e[0] as usize, e[1] as usize)).collect();
            let shaders = m.block(&pr, 0x14, 0x50)?;
            let list = std::env::var("H3_EP").unwrap_or_else(|_| "1,3,5".to_string());
            let mut wanted = Vec::new();
            for x in list.split(',') {
                wanted.push(x.trim().parse::<usize>().with_context(|| format!("H3_EP={list}"))?);
            }
            for epi in wanted {
                let Some(&(st, cnt)) = eps.get(epi) else { continue };
                for k in st..st + cnt {
                    let Some(e) = shaders.get(k) else {
                        bail!("entry point {epi} names shader {k}, past the {} shaders", shaders.len());
                    };
                    let epn = EPN.get(epi).map(|s| s.to_string()).unwrap_or_else(|| epi.to_string());
                    println!("  --- pixel shader {} [{}] gprs={}", epn, k, be32(e, 0x48));
                    for c in m.block(e, 0x28, 8)? {
                        let rs = c[7] as usize;
                        let start = be16(&c, 4) as i32;
                        let kind = if rs < 4 { "bifs".chars().nth(rs).unwrap_or('?') } else { '?' };
                        println!("      ; {} {}..{} {}", kind, start, start + c[6] as i32 - 1, m.sid(be32(&c, 0)));
                    }
                    println!("{}", compiled(m, e, true, false)?);
                }
            }
        }
    }
    Ok(())
}
