//! `cargo xtask gen h3-def <plugin.xml> <group> <label> > <group>.txt`: turns
//! one Assembly retail Halo 3 plugin (XML) into a h3-map definition file
//! (`crates/games/h3-map/src/defs/<group>.txt`, format in
//! docs/games/h3/tags.md).
//!
//! Names and layouts only; descriptions are not carried over. Fields the
//! plugin calls Unknown are left to the parser's raw spans. A name used twice
//! in a struct takes the plugin's section comment (`<comment title="Active"
//! />`) in front of it, then a number.

use anyhow::{Context, Result, anyhow, bail};

use crate::xml::{self, Element};

const TYPES: &[(&str, &str)] = &[
    ("int8", "i8"), ("uint8", "u8"), ("int16", "i16"), ("uint16", "u16"), ("int32", "i32"),
    ("uint32", "u32"), ("float32", "f32"), ("degree", "degree"), ("stringid", "stringid"),
    ("color32", "color32"), ("point2", "point2"), ("rangef", "rangef"), ("tagref", "tagref"),
    ("vector3", "vector3"), ("point3", "point3"), ("degree2", "degree2"), ("degree3", "degree3"),
    ("vector2", "vector2"), ("vector4", "vector4"), ("colorf", "colorf"), ("ranged", "ranged"),
    ("plane2", "plane2"), ("plane3", "plane3"), ("quaternion", "vector4"), ("rect16", "rect16"),
    ("range16", "range16"), ("point16", "point16"), ("datum", "datum"),
];

/// A name as a snake-case identifier: runs of non-alphanumerics become `_`.
fn snake(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let out = out.trim_matches('_');
    if out.is_empty() {
        "unnamed".to_owned()
    } else if out.as_bytes()[0].is_ascii_digit() {
        format!("f_{out}")
    } else {
        out.to_owned()
    }
}

fn num(s: &str) -> Result<u64> {
    let s = s.trim();
    let n = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        Some(h) => u64::from_str_radix(h, 16),
        None => s.parse(),
    };
    n.map_err(|_| anyhow!("bad number {s:?}"))
}

fn req<'a>(el: &'a Element, attr: &str) -> Result<&'a str> {
    el.attr(attr).ok_or_else(|| anyhow!("<{}> has no {attr}", el.name))
}

fn emit(parent: &Element, depth: usize, out: &mut Vec<String>) -> Result<()> {
    let mut seen: Vec<String> = Vec::new();
    let mut ctx = String::new();
    let mut rows: Vec<(u64, &Element, String, String)> = Vec::new();
    for el in &parent.children {
        let tag = el.name.to_lowercase();
        if tag == "comment" {
            // A self-closing comment is a section marker.
            if el.attr("title").is_some_and(|t| !t.is_empty()) && el.text.trim().is_empty() {
                ctx = snake(el.attr("title").unwrap_or(""));
            }
            continue;
        }
        let Some(offset) = el.attr("offset") else { continue };
        let name = snake(el.attr("name").unwrap_or(""));
        if name == "unknown" || name.starts_with("unknown_") {
            continue;
        }
        let mut base = name;
        if seen.contains(&base) && !ctx.is_empty() {
            base = format!("{ctx}_{base}");
        }
        let (mut n, mut k) = (base.clone(), 2);
        while seen.contains(&n) {
            n = format!("{base}_{k}");
            k += 1;
        }
        seen.push(n.clone());
        rows.push((num(offset)?, el, tag, n));
    }
    rows.sort_by_key(|r| r.0); // stable, like the plugin's order for ties
    let pad = "  ".repeat(depth);
    for (off, el, tag, name) in rows {
        if tag == "tagblock" {
            out.push(format!("{pad}{off:#x} block {name} {:#x}", num(req(el, "elementSize")?)?));
            emit(el, depth + 1, out)?;
        } else if tag.starts_with("enum") || tag.starts_with("flags") {
            let mut names: Vec<String> = Vec::new();
            let mut kept: Vec<String> = Vec::new();
            for o in &el.children {
                let (v, nm) = match o.name.to_lowercase().as_str() {
                    "option" => (num(req(o, "value")?)?, snake(req(o, "name")?)),
                    "bit" => (num(req(o, "index")?)?, snake(req(o, "name")?)),
                    _ => continue,
                };
                let (mut n, mut k) = (nm.clone(), 2);
                while names.contains(&n) {
                    n = format!("{nm}_{k}");
                    k += 1;
                }
                names.push(n.clone());
                kept.push(format!("{v}={n}"));
            }
            out.push(format!("{pad}{off:#x} {tag} {name} {}", kept.join(" ")));
        } else if tag == "dataref" {
            out.push(format!("{pad}{off:#x} dataref {name}"));
        } else if tag == "undefined" || tag == "tagdata" {
            continue;
        } else if let Some((_, ty)) = TYPES.iter().find(|(t, _)| *t == tag) {
            out.push(format!("{pad}{off:#x} {ty} {name}"));
        } else {
            bail!("unhandled element <{tag}> {}", el.attr("name").unwrap_or("None"));
        }
    }
    Ok(())
}

pub fn run(args: &[String]) -> Result<bool> {
    let [path, group, label] = args else {
        bail!("usage: cargo xtask gen h3-def <Plugins/Halo3/chdt.xml> <group> <label> > chdt.txt");
    };
    let text = std::fs::read_to_string(path).with_context(|| format!("read {path}"))?;
    let root = xml::parse(&text)?;
    let code = group.replace(' ', "_");
    let mut out = vec![
        format!("# {label}: Halo 3 (Xbox 360) tag layout, big-endian. Offsets are bytes into the element."),
        "# Names and layout from Assembly's retail Halo 3 plugin, proven on retail maps (docs/games/h3/tags.md);".to_owned(),
        "# made by `cargo xtask gen h3-def`. Bytes no field names are raw spans.".to_owned(),
        format!("group {code} {:#x} {label}", num(req(&root, "baseSize")?)?),
    ];
    emit(&root, 1, &mut out)?;
    println!("{}", out.join("\n"));
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snake_names() {
        assert_eq!(snake("Active Color"), "active_color");
        assert_eq!(snake("  --"), "unnamed");
        assert_eq!(snake("3d point"), "f_3d_point");
    }

    #[test]
    fn repeated_names_take_the_section_comment() {
        let root = xml::parse(
            r#"<plugin baseSize="0x10"><comment title="Active" /><int32 name="x" offset="0x0"/>
<int32 name="x" offset="0x4"/><comment title="Idle" /><int32 name="x" offset="0x8"/>
<tagBlock name="b" offset="0xc" elementSize="0x4"><flags8 name="f" offset="0"><bit name="a" index="0"/></flags8></tagBlock></plugin>"#,
        )
        .unwrap();
        let mut out = Vec::new();
        emit(&root, 1, &mut out).unwrap();
        assert_eq!(
            out,
            ["  0x0 i32 x", "  0x4 i32 active_x", "  0x8 i32 idle_x", "  0xc block b 0x4", "    0x0 flags8 f 0=a"]
        );
    }
}
