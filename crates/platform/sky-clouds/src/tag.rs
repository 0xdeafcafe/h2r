//! The cloud layer as tag data: the `clds` group's root
//! (docs/engine/native-render/post/clouds.md, "The cloud tag").
//!
//! `clds` is our own group: every field of [`SkyClouds`] by the same name,
//! as little-endian floats at [`LAYOUT`]'s offsets, the flags ([`FLAG_NAMES`]) in
//! a word of their own, then a block of the sky model's painted cloud layers
//! (`shad` references). The definition file
//! (`tag-defs-data/defs/clds.txt`) states the same layout for the tools
//! and Studio's field panel; `the_definition_is_the_layout` holds the two
//! together. The game reads a loaded tag's root bytes with [`read_root`];
//! a converter or a test writes one with [`write_root`].

use crate::SkyClouds;

/// The group's tag word, `clds`.
pub const GROUP: [u8; 4] = *b"clds";

/// The root's size in bytes.
pub const SIZE: usize = 0x128;

/// The offset of `offset` (x, y), after the painted block.
pub const OFFSET: usize = 0x11c;

/// Where the bytes no field has begin; they run up to [`PAINTED_BLOCK`].
pub const SPARE: usize = 0xe4;

/// The offset of the flags word.
pub const FLAGS: usize = 0x30;

/// The flags by [`SkyClouds::field`]'s name, from bit 0 up.
pub const FLAG_NAMES: [&str; 2] = ["full_res", "own_place"];

/// The flags word of `clouds`.
pub fn flags_of(clouds: &SkyClouds) -> u32 {
    let on = |name: &str| clouds.field(name).is_some_and(|v| v > 0.5);
    FLAG_NAMES.iter().enumerate().filter(|(_, name)| on(name)).fold(0, |bits, (n, _)| bits | 1 << n)
}

/// Sets the flags of `clouds` from its word.
pub fn set_flags(clouds: &mut SkyClouds, bits: u32) {
    for (n, name) in FLAG_NAMES.iter().enumerate() {
        clouds.set_field(name, if bits >> n & 1 != 0 { 1.0 } else { 0.0 });
    }
}

/// The offset of the `painted_clouds` block (count, address), each element
/// [`PAINTED_ELEMENT`] bytes, a `shad` reference (group word, datum).
pub const PAINTED_BLOCK: usize = 0x114;
pub const PAINTED_ELEMENT: usize = 0x8;

/// Every float of the root by the field name [`SkyClouds::field`] reads,
/// at its offset; a vector's parts are consecutive (`wind.x`, `wind.y`).
pub const LAYOUT: &[(&str, usize)] = &[
    ("coverage", 0x0),
    ("altitude", 0x4),
    ("thickness", 0x8),
    ("density", 0xc),
    ("wind.x", 0x10),
    ("wind.y", 0x14),
    ("detail", 0x18),
    ("cloud_type", 0x1c),
    ("style", 0x20),
    ("deck", 0x24),
    ("stretch", 0x28),
    ("curl", 0x2c),
    ("shape_size", 0x34),
    ("detail_size", 0x38),
    ("weather_size", 0x3c),
    ("sun_tint.r", 0x40),
    ("sun_tint.g", 0x44),
    ("sun_tint.b", 0x48),
    ("sun_strength", 0x4c),
    ("ambient.r", 0x50),
    ("ambient.g", 0x54),
    ("ambient.b", 0x58),
    ("ambient_bottom", 0x5c),
    ("sun_azimuth_deg", 0x60),
    ("sun_elevation_deg", 0x64),
    ("max_distance", 0x68),
    ("horizon_fade_deg", 0x6c),
    ("sky_depth", 0x70),
    ("shafts", 0x74),
    ("edge", 0x78),
    ("edge_size", 0x7c),
    ("streak", 0x80),
    ("thin", 0x84),
    ("powder", 0x88),
    ("multi", 0x8c),
    ("bounce", 0x90),
    ("silver", 0x94),
    ("sky_strength", 0x98),
    ("cirrus", 0x9c),
    ("cirrus_altitude", 0xa0),
    ("cirrus_size", 0xa4),
    ("cirrus_stretch", 0xa8),
    ("softness", 0xac),
    ("contrast", 0xb0),
    ("opacity", 0xb4),
    ("paint", 0xb8),
    ("side", 0xbc),
    ("shadow_tone.r", 0xc0),
    ("shadow_tone.g", 0xc4),
    ("shadow_tone.b", 0xc8),
    ("mid_tone.r", 0xcc),
    ("mid_tone.g", 0xd0),
    ("mid_tone.b", 0xd4),
    ("lit_tone.r", 0xd8),
    ("lit_tone.g", 0xdc),
    ("lit_tone.b", 0xe0),
    ("offset.x", 0x11c),
    ("offset.y", 0x120),
    ("ground_shadow", 0x124),
];

/// The layer a `clds` root holds (`root`: at least [`SIZE`] bytes,
/// little-endian; a shorter root, built before the root's last field, is
/// refused and the map is built again), checked
/// ([`SkyClouds::check`]). The painted block is not read here: its
/// references name tags of the map, which [`painted_block`] gives the
/// caller to resolve.
pub fn read_root(root: &[u8]) -> Result<SkyClouds, String> {
    if root.len() < SIZE {
        return Err(format!("a clds root is {SIZE:#x} bytes, not {:#x}: build the map again", root.len()));
    }
    let mut c = SkyClouds::default();
    for &(name, at) in LAYOUT {
        let v = f32::from_le_bytes(root[at..at + 4].try_into().expect("four bytes"));
        c.set_field(name, v);
    }
    set_flags(&mut c, u32::from_le_bytes(root[FLAGS..FLAGS + 4].try_into().expect("four bytes")));
    c.check().map_err(|e| format!("clds: {e}"))?;
    Ok(c)
}

/// `clouds` as a `clds` root, the painted block empty (count and address
/// 0).
pub fn write_root(clouds: &SkyClouds) -> Vec<u8> {
    let mut root = vec![0u8; SIZE];
    for &(name, at) in LAYOUT {
        let v = clouds.field(name).expect("every LAYOUT name is a field");
        root[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }
    root[FLAGS..FLAGS + 4].copy_from_slice(&flags_of(clouds).to_le_bytes());
    root
}

/// The painted block's (count, address) in a `clds` root.
pub fn painted_block(root: &[u8]) -> Option<(u32, u32)> {
    let b = root.get(PAINTED_BLOCK..PAINTED_BLOCK + 8)?;
    Some((u32::from_le_bytes(b[0..4].try_into().ok()?), u32::from_le_bytes(b[4..8].try_into().ok()?)))
}

/// A `clds` tag source's text (a package `tag` item's `<name>.clds.yaml`,
/// docs/tools/workspace/tag-workspace.md): its `fields` as the layer, each
/// field by its definition name (`flags: [full_res]`, by [`FLAG_NAMES`]), a
/// field left out at its default, and the painted layers its
/// `painted_clouds[<i>].shader` fields name (`shad:<path>`), in index
/// order. Its `block` lines (`{path: painted_clouds, op: add}`) are the
/// builder's; the count of them is checked against the painted fields.
/// The layer is checked ([`SkyClouds::check`]).
pub fn read_source(text: &str) -> Result<(SkyClouds, Vec<String>), String> {
    use serde_yaml_ng::Value;
    let doc: Value = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
    let added = doc
        .get("block")
        .and_then(Value::as_sequence)
        .map_or(0, |lines| {
            lines.iter().filter(|l| l.get("path").and_then(Value::as_str) == Some("painted_clouds")).count()
        });
    let mut layer = serde_yaml_ng::Mapping::new();
    let mut painted: Vec<(usize, String)> = Vec::new();
    for (k, v) in doc.get("fields").and_then(Value::as_mapping).into_iter().flatten() {
        let Some(key) = k.as_str() else { return Err(format!("a field name is not text: {k:?}")) };
        if let Some(rest) = key.strip_prefix("painted_clouds[") {
            let (index, field) = rest.split_once("].").ok_or_else(|| format!("{key}: painted_clouds[<i>].shader"))?;
            let index: usize = index.parse().map_err(|_| format!("{key}: the index is a number"))?;
            if field != "shader" {
                return Err(format!("{key}: a painted layer has only its shader"));
            }
            let shader = v.as_str().ok_or_else(|| format!("{key}: shad:<path>"))?;
            let path = shader.strip_prefix("shad:").ok_or_else(|| format!("{key}: {shader:?} is not shad:<path>"))?;
            painted.push((index, path.to_owned()));
            continue;
        }
        match key {
            "flags" => {
                let bits: Vec<String> = serde_yaml_ng::from_value(v.clone()).map_err(|e| format!("flags: {e}"))?;
                if let Some(bad) = bits.iter().find(|b| !FLAG_NAMES.contains(&b.as_str())) {
                    return Err(format!("flags: no bit {bad:?} ({})", FLAG_NAMES.join(", ")));
                }
                for name in FLAG_NAMES {
                    layer.insert(Value::from(name), Value::from(bits.iter().any(|b| b == name)));
                }
            }
            _ if key == "format" || FLAG_NAMES.contains(&key) => return Err(format!("{key} is not a clds field")),
            _ => {
                layer.insert(k.clone(), v.clone());
            }
        }
    }
    painted.sort_by_key(|p| p.0);
    if painted.iter().enumerate().any(|(i, p)| p.0 != i) || painted.len() != added {
        return Err(format!(
            "painted_clouds: {added} elements added and {} shaders set; set painted_clouds[0..{added}].shader, one each",
            painted.len()
        ));
    }
    let c: SkyClouds = serde_yaml_ng::from_value(Value::Mapping(layer)).map_err(|e| e.to_string())?;
    c.check()?;
    Ok((c, painted.into_iter().map(|p| p.1).collect()))
}

/// A number as a source writes it: the shortest form that reads back as
/// the same `f32`, a whole number with its `.0`.
pub fn yaml_num(v: f32) -> String {
    let s = format!("{v}");
    if s.contains(['.', 'e', 'E']) || s.contains("inf") || s.contains("NaN") { s } else { format!("{s}.0") }
}

/// The source's key of a field: a vector's (`wind` for `wind.x`), `flags`
/// for a flag.
pub fn yaml_key(field: &str) -> &str {
    if FLAG_NAMES.contains(&field) { "flags" } else { field.split('.').next().unwrap_or(field) }
}

/// The source's value of `key` in `layer`: a number, a vector, or `flags`
/// as `[full_res]` (`None`: the line goes, every flag clear).
pub fn yaml_value(layer: &SkyClouds, key: &str) -> Option<String> {
    if key == "flags" {
        let on: Vec<&str> = FLAG_NAMES.into_iter().filter(|name| layer.field(name) == Some(1.0)).collect();
        return (!on.is_empty()).then(|| format!("[{}]", on.join(", ")));
    }
    let parts: Vec<String> = LAYOUT
        .iter()
        .filter(|(n, _)| *n == key || n.strip_prefix(key).is_some_and(|r| r.starts_with('.')))
        .filter_map(|(n, _)| layer.field(n).map(yaml_num))
        .collect();
    match parts.len() {
        0 => None,
        1 => parts.into_iter().next(),
        _ => Some(format!("[{}]", parts.join(", "))),
    }
}

/// A source [`read_source`] reads as `layer` and `painted`, the paths of the
/// shaders it lists: every field off its default, and the coverage always.
pub fn write_source(layer: &SkyClouds, painted: &[String]) -> String {
    let mut text = String::new();
    if !painted.is_empty() {
        text.push_str("block:\n");
        text.push_str(&"  - {path: painted_clouds, op: add}\n".repeat(painted.len()));
    }
    text.push_str("fields:\n");
    let usual = SkyClouds::default();
    let mut keys: Vec<&str> = vec!["coverage"];
    for (field, _) in crate::FIELDS.iter().filter(|f| usual.field(f.0) != layer.field(f.0)) {
        let key = yaml_key(field);
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    for key in keys {
        if let Some(value) = yaml_value(layer, key) {
            text.push_str(&format!("  {key}: {value}\n"));
        }
    }
    for (i, shader) in painted.iter().enumerate() {
        text.push_str(&format!("  \"painted_clouds[{i}].shader\": 'shad:{shader}'\n"));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_reads_back_as_what_it_was_written_from() {
        let mut layer = SkyClouds::sheet(240.0);
        layer.wind = [1.25, -3.0];
        layer.own_place = true;
        let painted = [r"maps\yard\sky\shaders\painted\clouds".to_owned(), r"another\one".to_owned()];
        assert_eq!(read_source(&write_source(&layer, &painted)), Ok((layer, painted.to_vec())));
        let plain = write_source(&SkyClouds::default(), &[]);
        assert_eq!(plain.lines().count(), 2, "its fields and the coverage: {plain}");
        assert_eq!(read_source(&plain), Ok((SkyClouds::default(), Vec::new())));
        assert_eq!([600.0, 0.1, -2.4].map(yaml_num), ["600.0", "0.1", "-2.4"].map(str::to_owned));
    }

    /// Every float field is in the layout once, the offsets tile the root
    /// up to the painted block with the flags word in its place, and a
    /// root round-trips every value.
    #[test]
    fn the_layout_covers_every_field_once_and_round_trips() {
        let floats: Vec<&str> = crate::FIELDS.iter().map(|f| f.0).filter(|n| !FLAG_NAMES.contains(n)).collect();
        let laid: Vec<&str> = LAYOUT.iter().map(|f| f.0).collect();
        assert_eq!(laid, floats, "LAYOUT is FIELDS' floats in order");
        // The floats and the flags tile the root up to the spare span before
        // the painted block; `offset` follows the block to the root's end.
        let mut offsets: Vec<usize> = LAYOUT.iter().map(|f| f.1).filter(|at| *at < PAINTED_BLOCK).chain([FLAGS]).collect();
        offsets.sort_unstable();
        for (i, at) in offsets.iter().enumerate() {
            assert_eq!(*at, i * 4, "no gap or overlap at {at:#x}");
        }
        assert_eq!(offsets.len() * 4, SPARE);
        assert_eq!(PAINTED_BLOCK + PAINTED_ELEMENT, OFFSET);
        let after: Vec<usize> = LAYOUT.iter().map(|f| f.1).filter(|at| *at > PAINTED_BLOCK).collect();
        assert_eq!(after, [OFFSET, OFFSET + 4, OFFSET + 8], "the scroll and the ground shadow");
        assert_eq!(OFFSET + 12, SIZE);

        let mut c = SkyClouds::default();
        for &(name, _) in LAYOUT {
            // Every field off its default, still in range: up a little,
            // or down where up leaves the range.
            let v = c.field(name).unwrap();
            let mut up = c;
            up.set_field(name, v + 0.01);
            c = if up.check().is_ok() { up } else { let mut down = c; down.set_field(name, v - 0.01); down };
            assert_ne!(c.field(name), SkyClouds::default().field(name), "{name} moved");
        }
        c.full_res = true;
        c.own_place = true;
        assert_eq!(c.check(), Ok(()));
        let root = write_root(&c);
        assert_eq!(root.len(), SIZE);
        assert_eq!(read_root(&root), Ok(c));
        assert_eq!(painted_block(&root), Some((0, 0)));
        assert_eq!(read_root(&write_root(&SkyClouds::default())), Ok(SkyClouds::default()));
        // A root built before `offset` is refused.
        assert!(read_root(&root[..OFFSET]).is_err_and(|e| e.contains("build the map again")));
        assert!(read_root(&root[..SIZE - 4]).is_err(), "one built before `ground_shadow`");
    }

    /// The definition file (`tag-defs-data/defs/clds.txt`), which the tools
    /// and Studio's field panel read, states this layout: each float field
    /// at its offset (a vector's parts after it), the flags word with its
    /// bits, the painted block of `shad` references, the root's size.
    #[test]
    fn the_definition_is_the_layout() {
        use tags::defs::{Defs, Kind, parse_fourcc};
        let def = Defs::builtin().group(parse_fourcc("clds").unwrap()).expect("a clds definition");
        assert_eq!(def.size as usize, SIZE);
        let mut floats = Vec::new();
        let mut flag_words = 0;
        for f in &def.fields {
            match &f.kind {
                Kind::Float { count: 1 } => floats.push((f.name.clone(), f.offset as usize)),
                Kind::Float { count } => {
                    let parts: &[&str] = if *count == 2 { &["x", "y"] } else { &["r", "g", "b"] };
                    assert_eq!(parts.len(), *count as usize, "{}", f.name);
                    for (i, part) in parts.iter().enumerate() {
                        floats.push((format!("{}.{part}", f.name), f.offset as usize + 4 * i));
                    }
                }
                Kind::Flags { bits, .. } => {
                    assert_eq!((f.name.as_str(), f.offset as usize, bits.as_slice()), ("flags", FLAGS, &FLAG_NAMES.map(str::to_owned)[..]));
                    flag_words += 1;
                }
                Kind::Block(element) => {
                    assert_eq!((f.name.as_str(), f.offset as usize, element.size as usize), ("painted_clouds", PAINTED_BLOCK, PAINTED_ELEMENT));
                    assert!(matches!(&element.fields[0].kind, Kind::TagRef { groups } if groups.len() == 1 && groups[0] == parse_fourcc("shad").unwrap()));
                }
                Kind::Pad { len } => assert_eq!((f.offset as usize, (f.offset + len) as usize), (SPARE, PAINTED_BLOCK)),
                other => panic!("{}: a clds field is a float, the flags or the painted block, not {other:?}", f.name),
            }
        }
        let layout: Vec<(String, usize)> = LAYOUT.iter().map(|(n, at)| ((*n).to_owned(), *at)).collect();
        assert_eq!(floats, layout);
        assert_eq!(flag_words, 1, "the flags word is in the definition");
        // Each field's default is the layer's.
        let d = SkyClouds::default();
        for f in &def.fields {
            if let (Kind::Float { count: 1 }, Some(text)) = (&f.kind, &f.default) {
                assert_eq!(text.parse::<f32>().ok(), d.field(&f.name), "{} default", f.name);
            }
        }
    }

    #[test]
    fn each_flag_has_a_bit_of_its_own() {
        for (n, name) in FLAG_NAMES.iter().enumerate() {
            let mut c = SkyClouds::default();
            assert!(c.set_field(name, 1.0), "{name}");
            assert_eq!((flags_of(&c), read_root(&write_root(&c))), (1 << n, Ok(c)), "{name}");
        }
        let (c, _) = read_source("fields:\n  flags: [full_res]\n").unwrap();
        assert!(c.full_res);
        assert!(read_source("fields:\n  flags: [keep_painted]\n").unwrap_err().contains("keep_painted"));
    }

    #[test]
    fn a_short_or_bad_root_is_refused() {
        assert!(read_root(&[0; 8]).unwrap_err().contains("0x128"));
        let mut root = write_root(&SkyClouds::default());
        root[0..4].copy_from_slice(&2.0f32.to_le_bytes());
        assert!(read_root(&root).unwrap_err().contains("coverage"));
    }

    #[test]
    fn a_source_reads_its_fields_flags_and_painted_layers() {
        let text = "block:\n  - {path: painted_clouds, op: add}\nfields:\n  coverage: 0.4\n  wind: [4.0, -2.4]\n  flags: [full_res]\n  \"painted_clouds[0].shader\": 'shad:scenarios\\skies\\a\\shaders\\a_cloudcover'\n";
        let (c, painted) = read_source(text).unwrap();
        assert_eq!((c.coverage, c.wind, c.full_res), (0.4, [4.0, -2.4], true));
        assert_eq!(c.altitude, SkyClouds::default().altitude);
        assert_eq!(painted, [r"scenarios\skies\a\shaders\a_cloudcover"]);
        assert_eq!(read_source("fields: {}\n"), Ok((SkyClouds::default(), Vec::new())));
        assert!(read_source("fields:\n  coverag: 0.4\n").is_err());
        assert!(read_source("fields:\n  coverage: 1.4\n").unwrap_err().contains("coverage"));
        assert!(read_source("fields:\n  flags: [fast]\n").unwrap_err().contains("fast"));
        assert!(read_source("fields:\n  format: 1\n").is_err());
        let unadded = "fields:\n  \"painted_clouds[0].shader\": 'shad:a'\n";
        assert!(read_source(unadded).unwrap_err().contains("painted_clouds"), "a shader with no element added");
    }
}
