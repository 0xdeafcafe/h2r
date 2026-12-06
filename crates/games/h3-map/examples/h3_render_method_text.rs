//! One render method of a Halo 3 map as text: its picks, its template's
//! parameters with the values the game binds, and the disassembly of its
//! pixel shaders (every entry point) and of its vertex shaders (every
//! entry point of the vertex types named).
//!
//! ```text
//! cargo run -p h3_map --example h3_render_method_text -- \
//!     disc/halo3.iso riverworld 'rmw ' levels\multi\riverworld\shaders\riverworld_water_rough [vertex type ...]
//! ```
//!
//! Vertex types are numbers of the `vertex_type` enum (0 world, 18 water);
//! none names every one. The spec of a ported family
//! (docs/games/h3/materials.md, docs/engine/native-render/water.md).

use std::fmt::Write as _;

use h3_map::material::ENTRY_POINTS;
use h3_map::{FourCc, H3Map, Result, TagId, disc};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [iso, stem, group, name, vertex_types @ ..] = args.as_slice() else {
        eprintln!("usage: h3_render_method_text <iso> <map stem> <group> <tag path> [vertex type ...]");
        std::process::exit(2);
    };
    let vertex_types: Vec<usize> = vertex_types.iter().filter_map(|v| v.parse().ok()).collect();
    let img = std::io::BufReader::new(std::fs::File::open(iso)?);
    let mut m = disc::open_map(img, &format!("maps/{stem}.map"))?;
    let code = FourCc::new(group).expect("a four-byte group");
    let id = m.find_tag(name, code).unwrap_or_else(|| panic!("no {group} {name}"));
    print!("{}", text(&mut m, id, &vertex_types)?);
    Ok(())
}

fn sid<R: std::io::Read + std::io::Seek>(m: &H3Map<R>, id: i64) -> String {
    m.string_id(id as u32).map(str::to_owned).unwrap_or_else(|| format!("{:#010x}", id as u32))
}

fn tag_name<R: std::io::Read + std::io::Seek>(m: &H3Map<R>, id: Option<TagId>) -> String {
    id.and_then(|id| m.tag_name(id)).unwrap_or("(none)").to_owned()
}

fn text<R: std::io::Read + std::io::Seek>(m: &mut H3Map<R>, id: TagId, vertex_types: &[usize]) -> Result<String> {
    let mut out = String::new();
    let tag = m.read_typed(id)?;
    let r = &tag.root;
    let _ = writeln!(out, "; ===== {} (extent {:#x})", tag_name(m, Some(id)), m.tag_extent(id)?);
    let definition = r.tag_ref("definition").map(|t| t.datum).filter(|d| !d.is_none());
    let _ = writeln!(out, "; definition {}", tag_name(m, definition));
    let picks: Vec<i64> = r.block("options").unwrap_or(&[]).iter().map(|o| o.int("short").unwrap_or(0)).collect();
    if let Some(d) = definition {
        let def = m.read_typed(d)?;
        for (c, cat) in def.root.block("categories").unwrap_or(&[]).iter().enumerate() {
            let options = cat.block("options").unwrap_or(&[]);
            let pick = picks.get(c).copied().unwrap_or(0);
            let all: Vec<String> = options.iter().map(|o| sid(m, o.int("option_name").unwrap_or(0))).collect();
            let _ = writeln!(
                out,
                "; category {} = {} (of {})",
                sid(m, cat.int("category_name").unwrap_or(0)),
                all.get(pick as usize).cloned().unwrap_or_else(|| format!("option {pick}")),
                all.join(", ")
            );
        }
    }
    for p in r.block("parameters").unwrap_or(&[]) {
        let bitmap = p.tag_ref("bitmap").map(|t| t.datum).filter(|d| !d.is_none());
        let _ = writeln!(
            out,
            "; parameter {} type {} real {} int {} bitmap {} animated {}",
            sid(m, p.int("parameter_name").unwrap_or(0)),
            p.int("parameter_type").unwrap_or(-1),
            p.float("real").unwrap_or(0.0),
            p.int("int_bool").unwrap_or(0),
            tag_name(m, bitmap),
            p.block("animated_parameters").map_or(0, <[_]>::len),
        );
    }
    let Some(post) = r.block("postprocess").and_then(|p| p.first()) else {
        return Ok(out);
    };
    let template = post.tag_ref("shader_template").map(|t| t.datum).filter(|d| !d.is_none());
    let _ = writeln!(out, "; template {} blend mode {}", tag_name(m, template), post.int("blend_mode").unwrap_or(-1));
    let Some(template) = template else { return Ok(out) };
    let t = h3_map::material::template(m, template)?;
    let _ = writeln!(out, "; entry points {:?}", t.entry_points);
    for (i, tex) in post.block("textures").unwrap_or(&[]).iter().enumerate() {
        let b = tex.tag_ref("bitmap_reference").map(|t| t.datum).filter(|d| !d.is_none());
        let _ = writeln!(
            out,
            "; texture {} = {} (address {} filter {} transform constant {})",
            t.textures.get(i).map_or("?", String::as_str),
            tag_name(m, b),
            tex.int("address_mode").unwrap_or(-1),
            tex.int("filter_mode").unwrap_or(-1),
            tex.int("texture_transform_constant_index").unwrap_or(-1),
        );
    }
    for (i, f) in post.block("float_constants").unwrap_or(&[]).iter().enumerate() {
        let v = f.floats("constant").unwrap_or(&[]);
        let _ = writeln!(
            out,
            "; float {} = {:?} w {}",
            t.floats.get(i).map_or("?", String::as_str),
            v,
            f.float("constant_w").unwrap_or(0.0)
        );
    }
    for (i, c) in post.block("integer_constants").unwrap_or(&[]).iter().enumerate() {
        let _ = writeln!(out, "; int {} = {}", t.ints.get(i).map_or("?", String::as_str), c.int("constant").unwrap_or(0));
    }
    let bools = post.int("boolean_constants").unwrap_or(0);
    for (i, b) in t.bools.iter().enumerate() {
        let _ = writeln!(out, "; bool {b} = {}", bools >> i & 1);
    }
    if let Some(pixl) = t.pixel_shader {
        let (ptag, compiled) = m.compiled_shaders(pixl)?;
        let _ = writeln!(out, "\n; ===== pixl {}", tag_name(m, Some(pixl)));
        for (e, ep) in ENTRY_POINTS.iter().enumerate() {
            for i in h3_map::shader::pixel_entry_point(&ptag, e) {
                let Some(s) = compiled[i].as_ref() else { continue };
                let _ = writeln!(out, "\n; ----- pixel entry point {ep}: compiled shader {i} -----");
                out += &s.text(|x| m.string_id(x).map(str::to_owned))?;
            }
        }
    }
    if let Some(vtsh) = t.vertex_shader {
        let (vtag, compiled) = m.compiled_shaders(vtsh)?;
        let _ = writeln!(out, "\n; ===== vtsh {}", tag_name(m, Some(vtsh)));
        for (e, ep) in vtag.root.block("entry_points").unwrap_or(&[]).iter().enumerate() {
            for (vt, range) in ep.block("vertex_types").unwrap_or(&[]).iter().enumerate() {
                if !vertex_types.is_empty() && !vertex_types.contains(&vt) {
                    continue;
                }
                let start = range.int("start_index").unwrap_or(0) as usize;
                for i in start..start + range.int("count").unwrap_or(0) as usize {
                    let Some(s) = compiled.get(i).and_then(Option::as_ref) else { continue };
                    let ep_name = ENTRY_POINTS.get(e).copied().unwrap_or("?");
                    let _ = writeln!(out, "\n; ----- vertex entry point {ep_name}, vertex type {vt}: compiled shader {i} -----");
                    out += &s.text(|x| m.string_id(x).map(str::to_owned))?;
                }
            }
        }
    }
    Ok(out)
}
