//! The map's world as tag data: the `wrld` group's root
//! (docs/engine/native-render/post/clouds.md, "The cloud tag").
//!
//! `wrld` is our own group: the kind, a flags word, then the six values of
//! [`SkyWorld`]. A value counts only with its `own_` bit set (the field's
//! `Option` is `Some`); with the bit clear the kind's default or the sky
//! tag's sun gives it. The definition file (`tag-defs-data/defs/wrld.txt`)
//! states the same layout; `the_definition_is_the_layout` holds the two
//! together. The game reads a loaded tag's root with [`read_root`].

use super::{FORMAT, SkyWorld, WorldKind};

/// The group's tag word, `wrld`.
pub const GROUP: [u8; 4] = *b"wrld";

/// The root's size in bytes.
pub const SIZE: usize = 0x20;

/// The kind (`enum32`: planet, ring, fixed) and the flags word.
pub const KIND: usize = 0x0;
pub const FLAGS: usize = 0x4;

/// The flags' bits, bit 0 first: `ring_shadow`, then each value's `own_`
/// bit in [`VALUES`]' order.
pub const BITS: [&str; 7] = [
    "ring_shadow",
    "own_latitude",
    "own_tilt",
    "own_day",
    "own_day_length",
    "own_axis",
    "own_ring_width",
];

/// Each value by its field name, at its offset; its `own_` bit is bit
/// `1 + index`.
pub const VALUES: [(&str, usize); 6] = [
    ("latitude", 0x8),
    ("tilt", 0xc),
    ("day", 0x10),
    ("day_length_hours", 0x14),
    ("axis", 0x18),
    ("ring_width", 0x1c),
];

/// The kinds in the enum's order.
pub const KINDS: [WorldKind; 3] = [WorldKind::Planet, WorldKind::Ring, WorldKind::Fixed];

fn slot(w: &mut SkyWorld, i: usize) -> &mut Option<f32> {
    match i {
        0 => &mut w.latitude,
        1 => &mut w.tilt,
        2 => &mut w.day,
        3 => &mut w.day_length_hours,
        4 => &mut w.axis,
        _ => &mut w.ring_width,
    }
}

fn word(root: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(root[at..at + 4].try_into().expect("four bytes"))
}

/// The world a `wrld` root holds (`root`: at least [`SIZE`] bytes,
/// little-endian), checked ([`SkyWorld::check`]).
pub fn read_root(root: &[u8]) -> Result<SkyWorld, String> {
    if root.len() < SIZE {
        return Err(format!("a wrld root is {SIZE:#x} bytes, not {:#x}", root.len()));
    }
    let kind = *KINDS.get(word(root, KIND) as usize).ok_or_else(|| format!("wrld: kind {} is not planet, ring or fixed", word(root, KIND)))?;
    let flags = word(root, FLAGS);
    let mut w = SkyWorld::of(kind);
    w.ring_shadow = flags & 1 != 0;
    for (i, &(_, at)) in VALUES.iter().enumerate() {
        if flags & (1 << (i + 1)) != 0 {
            *slot(&mut w, i) = Some(f32::from_le_bytes(root[at..at + 4].try_into().expect("four bytes")));
        }
    }
    w.check().map_err(|e| format!("wrld: {e}"))?;
    Ok(w)
}

/// `world` as a `wrld` root: a value left out is written as 0 with its
/// bit clear.
pub fn write_root(world: &SkyWorld) -> Vec<u8> {
    let mut root = vec![0u8; SIZE];
    let kind = KINDS.iter().position(|k| *k == world.kind).expect("every kind is listed") as u32;
    root[KIND..KIND + 4].copy_from_slice(&kind.to_le_bytes());
    let mut flags = u32::from(world.ring_shadow);
    let mut w = *world;
    for (i, &(_, at)) in VALUES.iter().enumerate() {
        if let Some(v) = *slot(&mut w, i) {
            flags |= 1 << (i + 1);
            root[at..at + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    root[FLAGS..FLAGS + 4].copy_from_slice(&flags.to_le_bytes());
    root
}

/// A `wrld` tag source's text (a package `tag` item's `<name>.wrld.yaml`):
/// its `fields` (`kind`, `flags`, the values by name), a value whose
/// `own_` bit is not in `flags` refused (it would count for nothing), and
/// the world checked.
pub fn read_source(text: &str) -> Result<SkyWorld, String> {
    use serde_yaml_ng::Value;
    let doc: Value = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
    let mut kind = WorldKind::Planet;
    let mut bits: Vec<String> = Vec::new();
    let mut values: Vec<(usize, f32)> = Vec::new();
    for (k, v) in doc.get("fields").and_then(Value::as_mapping).into_iter().flatten() {
        let key = k.as_str().ok_or_else(|| format!("a field name is not text: {k:?}"))?;
        match key {
            "kind" => {
                kind = serde_yaml_ng::from_value(v.clone()).map_err(|e| format!("kind: {e}"))?;
            }
            "flags" => {
                bits = serde_yaml_ng::from_value(v.clone()).map_err(|e| format!("flags: {e}"))?;
                if let Some(bad) = bits.iter().find(|b| !BITS.contains(&b.as_str())) {
                    return Err(format!("flags: no bit {bad:?} ({})", BITS.join(", ")));
                }
            }
            _ => {
                let i = VALUES.iter().position(|(n, _)| *n == key).ok_or_else(|| format!("no wrld field {key:?}"))?;
                let n = v.as_f64().ok_or_else(|| format!("{key}: a number"))? as f32;
                values.push((i, n));
            }
        }
    }
    let mut w = SkyWorld { format: FORMAT, ..SkyWorld::of(kind) };
    w.ring_shadow = bits.iter().any(|b| b == "ring_shadow");
    for (i, v) in values {
        let bit = BITS[i + 1];
        if !bits.iter().any(|b| b == bit) {
            return Err(format!("{}: set {bit} in flags, or the value counts for nothing", VALUES[i].0));
        }
        *slot(&mut w, i) = Some(v);
    }
    for (i, bit) in BITS.iter().enumerate().skip(1) {
        if bits.iter().any(|b| b == bit) && slot(&mut w.clone(), i - 1).is_none() {
            return Err(format!("{bit} is set and {} is not", VALUES[i - 1].0));
        }
    }
    w.check()?;
    Ok(w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_root_round_trips_each_kind_and_value() {
        let worlds = [
            SkyWorld::of(WorldKind::Fixed),
            SkyWorld { latitude: Some(-4.0), day: Some(200.0), ..SkyWorld::of(WorldKind::Planet) },
            SkyWorld { ring_shadow: true, tilt: Some(-10.0), day_length_hours: Some(1.25), axis: Some(30.0), ring_width: Some(0.1), ..SkyWorld::of(WorldKind::Ring) },
        ];
        for w in worlds {
            let root = write_root(&w);
            assert_eq!(root.len(), SIZE);
            assert_eq!(read_root(&root), Ok(w));
        }
        assert!(read_root(&[0; 4]).is_err());
        let mut bad = write_root(&SkyWorld::of(WorldKind::Planet));
        bad[0] = 3;
        assert!(read_root(&bad).unwrap_err().contains("kind"));
    }

    #[test]
    fn a_source_reads_its_kind_flags_and_values() {
        let w = read_source("fields:\n  kind: planet\n  flags: [own_latitude]\n  latitude: -4.0\n").unwrap();
        assert_eq!(w, SkyWorld { latitude: Some(-4.0), ..SkyWorld::of(WorldKind::Planet) });
        assert_eq!(read_source("fields:\n  kind: fixed\n"), Ok(SkyWorld::of(WorldKind::Fixed)));
        assert!(read_source("fields:\n  kind: planet\n  latitude: 3\n").unwrap_err().contains("own_latitude"));
        assert!(read_source("fields:\n  kind: planet\n  flags: [own_latitude]\n").unwrap_err().contains("latitude"));
        assert!(read_source("fields:\n  kind: moon\n").is_err());
        assert!(read_source("fields:\n  kind: ring\n  flags: [own_latitude]\n  latitude: 3\n").is_err(), "a planet's field on a ring");
    }

    /// The definition file states this layout.
    #[test]
    fn the_definition_is_the_layout() {
        use tags::defs::{Defs, Kind, parse_fourcc};
        let def = Defs::builtin().group(parse_fourcc("wrld").unwrap()).expect("a wrld definition");
        assert_eq!(def.size as usize, SIZE);
        let f = &def.fields;
        assert!(matches!(&f[0].kind, Kind::Enum { bytes: 4, values } if values == &["planet", "ring", "fixed"]));
        assert_eq!((f[0].name.as_str(), f[0].offset as usize), ("kind", KIND));
        assert!(matches!(&f[1].kind, Kind::Flags { bytes: 4, bits } if bits.iter().map(String::as_str).eq(BITS)));
        assert_eq!((f[1].name.as_str(), f[1].offset as usize), ("flags", FLAGS));
        let values: Vec<(&str, usize)> = f[2..].iter().map(|x| {
            assert!(matches!(x.kind, Kind::Float { count: 1 }), "{}", x.name);
            (x.name.as_str(), x.offset as usize)
        }).collect();
        assert_eq!(values, VALUES);
    }
}
