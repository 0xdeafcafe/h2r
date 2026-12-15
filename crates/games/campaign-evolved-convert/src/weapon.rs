//! Evolved weapon tuning in the host's canonical records.
//!
//! [`weapon`] fills numeric fields on a role donor. It does not import the donor's
//! appearance as Evolved art or supply an Evolved simulation step. Callers keep
//! the donor's facet homes for its animations, HUD, effects and projectile links.
//! [`source_identity`] replaces animation lookup names only after the caller
//! installs the matching source rig and graphs.
//! Canonical offsets are documented in tag-defs-data's `item.txt` and `proj.txt`.

use std::collections::BTreeSet;

use campaign_evolved_tags::{Struct, Tag, Value};
use map::build::{Block, FixupKind};

/// Canonical tuning plus an account of the source fields and borrowed parts.
#[derive(Clone, Debug)]
pub struct Converted {
    pub block: Block,
    pub copied: Vec<String>,
    pub gaps: Vec<String>,
}

#[derive(Default)]
struct Report {
    copied: BTreeSet<String>,
    gaps: Vec<String>,
}

/// Bind a canonical weapon to the base source animation class and type.
///
/// Call this after installing source models and graphs. A tuning-only port
/// must retain its donor's lookup names. The source `weapon name` is the
/// graph's weapon-type name; the separate numeric `weapon type` enum is not.
/// Unit-specific class overrides require [`source_identity_for_unit`].
/// Equivalent barrel-marker and model-variant labels are also written; source
/// attachment/effect dependencies and function-driven scales remain explicit gaps.
pub fn source_identity(source: &Tag, canonical: &Block) -> Result<Converted, String> {
    source_identity_for_unit(source, canonical, None)
}

/// As [`source_identity`], selecting the override whose serialized unit label
/// matches `unit_label` exactly. Names, including empty default names, come
/// from the string-ID payload, never its source-local numeric ID.
pub fn source_identity_for_unit(
    source: &Tag,
    canonical: &Block,
    unit_label: Option<&str>,
) -> Result<Converted, String> {
    check(source, "weap", canonical, 0x31c)?;
    let text = |row: &Struct, field: &str| -> Result<String, String> {
        let value = row
            .string_id_text(field)
            .ok_or_else(|| format!("{field}: source string-ID text is absent or invalid UTF-8"))?;
        if value.len() > 255 || value.chars().any(char::is_control) {
            return Err(format!(
                "{field}: source lookup name exceeds canonical limits or contains control characters"
            ));
        }
        Ok(value.to_owned())
    };
    let mut class = text(&source.root, "weapon class")?;
    let name = text(&source.root, "weapon name")?;
    let mut copied = vec!["weapon class".into(), "weapon name".into()];
    let mut gaps = Vec::new();
    if let Some(value) = source.root.get("weapon class unit overrides") {
        let Value::Block(rows) = value else {
            return Err("weapon class unit overrides: source value is not a block".into());
        };
        let mut labels = BTreeSet::new();
        for (i, row) in rows.iter().enumerate() {
            let label = text(row, "unit label")?;
            let override_class = text(row, "weapon class")?;
            if !labels.insert(label.clone()) {
                return Err(format!(
                    "weapon class unit overrides: duplicate unit label {label:?}"
                ));
            }
            if unit_label == Some(label.as_str()) {
                class = override_class;
                copied.push(format!("weapon class unit overrides[{i}].unit label"));
                copied.push(format!("weapon class unit overrides[{i}].weapon class"));
            }
        }
        if unit_label.is_none() && !rows.is_empty() {
            gaps.push("weapon class unit overrides: source unit label is required to select an override; base source class written".into());
        }
    }
    let mut block = canonical.clone();
    block.share = None;
    for (offset, value) in [(0x288, class), (0x28c, name)] {
        block.fixups.retain(|fixup| fixup.offset != offset);
        block.put_u32(offset as usize, 0);
        block.string_id(offset, &value);
    }
    if source.root.get("handle node").is_some() {
        let handle = text(&source.root, "handle node")?;
        block.fixups.retain(|fixup| fixup.offset != 0x284);
        block.put_u32(0x284, 0);
        // The Xbox canonical field is a reserved numeric ID without a
        // relocation. Source FP attachment uses its separately decoded anchor.
        if !handle.is_empty() {
            gaps.push(format!("handle node {handle:?}: source anchor retained by visual assembly; canonical reserved numeric handle ID cleared"));
        }
    } else {
        gaps.push("handle node: absent from source; existing binding retained".into());
    }
    if let Some(object) = source
        .root
        .structure("item")
        .and_then(|item| item.structure("object"))
    {
        if object.get("default model variant").is_some() {
            let variant = text(object, "default model variant")?;
            block.fixups.retain(|fixup| fixup.offset != 0x30);
            block.put_u32(0x30, 0);
            block.string_id(0x30, &variant);
            copied.push("item.object.default model variant".into());
        }
        if object
            .block("attachments")
            .is_some_and(|rows| !rows.is_empty())
        {
            gaps.push("item.object.attachments: source marker and primary/secondary scale names require attachment/effect dependency conversion; existing attachment bindings are unchanged".into());
        }
    }
    let mut markers = Report::default();
    topology(
        &source.root,
        "barrels",
        &mut block,
        0x2d0,
        0xec,
        &mut markers,
        |row, p, child, base, report| {
            let field = "optional barrel marker name";
            if row.get(field).is_some() {
                let marker = text(row, field)?;
                let offset = (base + 0x30) as u32;
                child.fixups.retain(|fixup| fixup.offset != offset);
                child.put_u32(offset as usize, 0);
                child.string_id(offset, &marker);
                report.copied.insert(path(p, field));
            } else {
                report.gaps.push(format!(
                    "{p}.{field}: absent from source; existing marker binding retained"
                ));
            }
            deferred_lookup(
                row,
                "heat generated per round function",
                p,
                &mut report.gaps,
            );
            if let Some(firing) = row.structure("firing") {
                for field in ["rate of fire acceleration", "rate of fire deceleration"] {
                    deferred_lookup(firing, field, &format!("{p}.firing"), &mut report.gaps);
                }
            }
            Ok(())
        },
    )?;
    copied.extend(markers.copied);
    gaps.extend(markers.gaps);
    deferred_lookup(&source.root, "unit stow anchor name", "", &mut gaps);
    if block
        .fixups
        .iter()
        .any(|f| f.offset == 0x94 && matches!(&f.kind, FixupKind::Block {count,..} if *count > 0))
    {
        gaps.push("item.object.attachments: existing effect attachment markers and scale functions require validation against the installed source model; effect dependencies are not replaced by source_identity".into());
    }
    Ok(Converted {
        block,
        copied,
        gaps,
    })
}

fn deferred_lookup(row: &Struct, field: &str, prefix: &str, gaps: &mut Vec<String>) {
    match (row.get(field),row.string_id_text(field)) {
        (None,_) | (Some(Value::StringId(0)),None) | (_,Some("")) => {},
        (_,Some(value)) => gaps.push(format!("{}: source lookup {value:?} has no equivalent canonical field; source behavior requires conversion",path(prefix,field))),
        (Some(_),None) => gaps.push(format!("{}: source string-ID text unresolved and no equivalent canonical field exists",path(prefix,field))),
    }
}

/// Apply a weapon's supported tuning without changing the donor's references.
///
/// Magazine, trigger and barrel topology must match. A differing topology needs
/// animations and dependency conversion, and is refused rather than guessed.
pub fn weapon(source: &Tag, donor: &Block) -> Result<Converted, String> {
    check(source, "weap", donor, 0x31c)?;
    let mut block = donor.clone();
    block.share = None;
    let mut report = Report::default();
    let root = &source.root;
    reals(
        root,
        "",
        &mut block,
        0,
        &mut report,
        &[
            ("turn on time", 0x138),
            ("ready time", 0x13c),
            ("heat recovery threshold", 0x150),
            ("overheated threshold", 0x154),
            ("heat detonation threshold", 0x158),
            ("heat detonation fraction", 0x15c),
            ("heat loss per second", 0x160),
            ("heat illumination", 0x164),
            ("overheated heat loss per second", 0x168),
            ("forward movement penalty", 0x230),
            ("sideways movement penalty", 0x234),
            ("AI scariness", 0x238),
            ("weapon power-on time", 0x23c),
            ("weapon power-off time", 0x240),
            ("age heat recovery penalty", 0x254),
            ("age rate of fire penalty", 0x258),
            ("age misfire start", 0x25c),
            ("age misfire chance", 0x260),
            ("active camo ding", 0x27c),
            ("max movement acceleration", 0x2e0),
            ("max movement velocity", 0x2e4),
            ("max turning acceleration", 0x2e8),
            ("max turning velocity", 0x2ec),
        ],
    )?;
    integers(
        root,
        "",
        &mut block,
        0,
        &mut report,
        &[
            ("secondary trigger mode", 0x134),
            ("maximum alternate shots loaded", 0x136),
            ("movement penalized", 0x22c),
        ],
    )?;
    rates(
        root,
        "",
        &mut block,
        0,
        &mut report,
        &[
            ("weapon power-on time", 0x2d8),
            ("weapon power-off time", 0x2dc),
        ],
    )?;
    zoom(root, &mut block, &mut report)?;
    if let Some(aim) = root.structure("weapon aim assist") {
        reals(
            aim,
            "weapon aim assist",
            &mut block,
            0,
            &mut report,
            &[("deviation angle", 0x218)],
        )?;
        for (name, angle, range) in [("autoaim", 0x208, 0x20c), ("magnetism", 0x210, 0x214)] {
            if let Some(parameters) = aim.structure(name) {
                reals(
                    parameters,
                    &path("weapon aim assist", name),
                    &mut block,
                    0,
                    &mut report,
                    &[("angle", angle), ("range", range)],
                )?;
            }
        }
    }
    // The source's compact flag list differs from the host's. The mappings
    // below agree by meaning with h3-convert::arsenal::WEAPON_FLAGS_KEPT.
    flags(
        root,
        "",
        "flags",
        &mut block,
        0x12c,
        &mut report,
        &[
            (0, 3),
            (1, 4),
            (2, 5),
            (3, 6),
            (4, 9),
            (5, 10),
            (6, 11),
            (7, 12),
            (9, 15),
            (10, 16),
            (11, 17),
            (13, 19),
            (16, 22),
            (17, 23),
            (18, 24),
            (19, 25),
            (20, 26),
            (22, 29),
        ],
    )?;
    if root.flags("flags").is_some() {
        // Source says "allows binoculars"; the canonical bit says the inverse.
        let word = u32::from_le_bytes(block.bytes[0x12c..0x130].try_into().unwrap());
        block.put_u32(0x12c, word ^ (1 << 16));
    }
    topology(
        root,
        "magazines",
        &mut block,
        0x2c0,
        0x5c,
        &mut report,
        |s, p, b, base, r| {
            integers(
                s,
                p,
                b,
                base,
                r,
                &[
                    ("rounds recharged", 4),
                    ("rounds total initial", 6),
                    ("rounds total maximum", 8),
                    ("rounds loaded maximum", 0xa),
                    ("runtime rounds inventory maximum", 0xc),
                    ("rounds reloaded", 0x14),
                ],
            )?;
            flags(s, p, "flags", b, base, r, &[(0, 0), (1, 1)])
        },
    )?;
    topology(
        root,
        "new triggers",
        &mut block,
        0x2c8,
        0x40,
        &mut report,
        |s, p, b, base, r| {
            integers(
                s,
                p,
                b,
                base,
                r,
                &[
                    ("input", 4),
                    ("primary barrel", 8),
                    ("secondary barrel", 0xa),
                    ("prediction", 0xc),
                ],
            )?;
            if let Some(value) = s.get("behavior") {
                let Value::Integer(value) = value else {
                    return Err(format!("{p}.behavior is not an enum"));
                };
                let mapped = match value {
                    0..=2 => *value,
                    4 => 3,
                    5 => 4,
                    _ => {
                        return Err(format!(
                            "{p}.behavior {value} requires an Evolved weapon step"
                        ));
                    }
                };
                b.put_u16(base + 6, mapped as u16);
                r.copied.insert(path(p, "behavior"));
            }
            if let Some(a) = s.structure("autofire") {
                let ap = path(p, "autofire");
                reals(
                    a,
                    &ap,
                    b,
                    base,
                    r,
                    &[("autofire time", 0x10), ("autofire throw", 0x14)],
                )?;
                for (name, offset) in [("secondary action", 0x18), ("primary action", 0x1a)] {
                    if let Some(Value::Integer(value)) = a.get(name) {
                        let mapped = match value {
                            0 | 1 => *value,
                            2 => 3,
                            _ => return Err(format!("{ap}.{name}: unknown action {value}")),
                        };
                        b.put_u16(base + offset, mapped as u16);
                        r.copied.insert(path(&ap, name));
                    }
                }
            }
            if let Some(c) = s.structure("charging") {
                let cp = path(p, "charging");
                reals(
                    c,
                    &cp,
                    b,
                    base,
                    r,
                    &[
                        ("charging time", 0x1c),
                        ("charged time", 0x20),
                        ("charged illumination", 0x28),
                    ],
                )?;
                integers(c, &cp, b, base, r, &[("overcharged action", 0x24)])?;
            }
            Ok(())
        },
    )?;
    topology(
        root,
        "barrels",
        &mut block,
        0x2d0,
        0xec,
        &mut report,
        |s, p, b, base, r| {
            integers(
                s,
                p,
                b,
                base,
                r,
                &[
                    ("magazine", 0x28),
                    ("rounds per shot", 0x2a),
                    ("minimum rounds loaded", 0x2c),
                    ("rounds between tracers", 0x2e),
                    ("prediction type", 0x34),
                    ("firing noise", 0x36),
                    ("distribution function", 0x68),
                    ("projectiles per shot", 0x6a),
                ],
            )?;
            reals(
                s,
                p,
                b,
                base,
                r,
                &[
                    ("distribution angle", 0x6c),
                    ("minimum error", 0x58),
                    ("ejection port recovery time", 0x9c),
                    ("illumination recovery time", 0xa0),
                    ("heat generated per round", 0xa4),
                    ("age generated per round", 0xa8),
                    ("overload time", 0xac),
                ],
            )?;
            bounds(s, p, "error angle", b, base + 0x5c, r, false)?;
            flags(
                s,
                p,
                "flags",
                b,
                base,
                r,
                &[
                    (0, 1),
                    (1, 2),
                    (2, 3),
                    (3, 4),
                    (4, 6),
                    (5, 7),
                    (6, 8),
                    (7, 9),
                    (8, 10),
                    (9, 11),
                    (10, 12),
                ],
            )?;
            if let Some(firing) = s.structure("firing") {
                let fp = path(p, "firing");
                reals(
                    firing,
                    &fp,
                    b,
                    base,
                    r,
                    &[
                        ("acceleration time", 0xc),
                        ("deceleration time", 0x10),
                        ("barrel spin scale", 0x14),
                        ("blurred rate of fire", 0x18),
                        ("fire recovery time", 0x20),
                        ("soft recovery fraction", 0x24),
                    ],
                )?;
                bounds(firing, &fp, "rounds per second", b, base + 4, r, false)?;
                bounds(firing, &fp, "shots per fire", b, base + 0x1c, r, true)?;
                rates(
                    firing,
                    &fp,
                    b,
                    base,
                    r,
                    &[("acceleration time", 0xd4), ("deceleration time", 0xd8)],
                )?;
            }
            if let Some(error) = s.structure("firing error") {
                let ep = path(p, "firing error");
                reals(error, &ep, b, base, r, &[("deceleration time", 0x3c)])?;
                bounds(error, &ep, "damage error", b, base + 0x40, r, false)?;
                rates(error, &ep, b, base, r, &[("deceleration time", 0xe0)])?;
            }
            rates(
                s,
                p,
                b,
                base,
                r,
                &[
                    ("ejection port recovery time", 0xd0),
                    ("illumination recovery time", 0xcc),
                ],
            )?;
            Ok(())
        },
    )?;
    report.gaps.push("borrowed donor model, animations, HUD, effects, damage and projectile references; preserve their facet homes".into());
    report
        .gaps
        .push("magazine reload and chamber timing remains the donor's animation timing".into());
    finish(source, block, report)
}

/// Apply supported projectile flight and detonation tuning to a role donor.
/// Material responses, damage, effects and source-only steps remain named gaps.
pub fn projectile(source: &Tag, donor: &Block) -> Result<Converted, String> {
    check(source, "proj", donor, 0x1a4)?;
    let mut block = donor.clone();
    block.share = None;
    let mut report = Report::default();
    let root = &source.root;
    // Evolved's projectile flag vocabulary has no instantaneous-flight bit.
    // Its bullet's finite velocity must not inherit a hitscan donor's bit.
    let flight_flags = u32::from_le_bytes(block.bytes[0xbc..0xc0].try_into().unwrap());
    block.put_u32(0xbc, flight_flags & !(1 << 5));
    reals(
        root,
        "",
        &mut block,
        0,
        &mut report,
        &[
            ("collision radius", 0xc8),
            ("arming time", 0xcc),
            ("danger radius", 0xd0),
            ("minimum velocity", 0xdc),
            ("maximum range", 0xe0),
            ("material effect radius", 0x134),
            ("boarding detonation time", 0x150),
            ("air gravity scale", 0x164),
            ("water gravity scale", 0x170),
            ("initial velocity", 0x17c),
            ("final velocity", 0x180),
            ("guided angular velocity (upper)", 0x188),
            ("targeted leading fraction", 0x198),
        ],
    )?;
    integers(
        root,
        "",
        &mut block,
        0,
        &mut report,
        &[
            ("detonation timer starts", 0xc0),
            ("impact noise", 0xc2),
            ("detonation noise", 0xe4),
            ("super det. projectile count", 0xe6),
        ],
    )?;
    for (name, offset) in [
        ("timer", 0xd4),
        ("air damage range", 0x168),
        ("water damage range", 0x174),
        ("acceleration range", 0x18c),
    ] {
        bounds(root, "", name, &mut block, offset, &mut report, false)?;
    }
    if let Some(Value::Bounds([lo, hi])) = root.get("acceleration range") {
        block.put_f32(0x194, if hi > lo { 1.0 / (hi - lo) } else { 0.0 });
    }
    if let Some(lower) = root.structure("blah") {
        reals(
            lower,
            "blah",
            &mut block,
            0,
            &mut report,
            &[("guided angular velocity (lower)", 0x184)],
        )?;
    }
    flags(
        root,
        "",
        "flags",
        &mut block,
        0xbc,
        &mut report,
        &[
            (0, 0),
            (1, 1),
            (2, 2),
            (3, 4),
            (4, 6),
            (5, 7),
            (6, 8),
            (7, 9),
        ],
    )?;
    report.gaps.push(
        "borrowed donor model, material responses, damage and effects; preserve their facet homes"
            .into(),
    );
    finish(source, block, report)
}

fn check(source: &Tag, group: &str, donor: &Block, minimum: usize) -> Result<(), String> {
    if source.group != group {
        return Err(format!("expected {group}, got {}", source.group));
    }
    if donor.bytes.len() < minimum {
        return Err(format!(
            "{group} donor is shorter than canonical root {minimum:#x}"
        ));
    }
    Ok(())
}

fn zoom(source: &Struct, block: &mut Block, report: &mut Report) -> Result<(), String> {
    let Some(value) = source.get("zoom levels") else {
        return Ok(());
    };
    let Value::Block(levels) = value else {
        return Err("zoom levels is not a block".into());
    };
    let mut magnifications = Vec::new();
    for (i, level) in levels.iter().enumerate() {
        let value = level
            .real("magnification")
            .ok_or_else(|| format!("zoom levels[{i}].magnification is not a real"))?;
        if !value.is_finite() || value < 1.0 {
            return Err(format!(
                "zoom levels[{i}].magnification must be finite and at least one"
            ));
        }
        magnifications.push(value);
    }
    let count = i16::try_from(magnifications.len()).map_err(|_| "too many zoom levels")?;
    if magnifications.windows(2).any(|pair| pair[0] > pair[1]) {
        return Err("zoom levels have decreasing magnification".into());
    }
    if let (Some(&lo), Some(&hi)) = (magnifications.first(), magnifications.last()) {
        for (i, &actual) in magnifications.iter().enumerate() {
            let expected = if count == 1 {
                lo
            } else {
                lo * (hi / lo).powf(i as f32 / (count - 1) as f32)
            };
            if (actual - expected).abs() > 0.0001 * actual {
                report.gaps.push("zoom levels: non-geometric magnifications need an Evolved zoom step; donor zoom retained".into());
                return Ok(());
            }
        }
        block.put_f32(0x200, lo).put_f32(0x204, hi);
    } else {
        block.put_f32(0x200, 1.0).put_f32(0x204, 1.0);
    }
    block.put_u16(0x1fe, count as u16);
    if count > 0 {
        report.gaps.push("source zoom magnification applied; donor HUD scope widgets and labels require the HUD facet build".into());
    }
    for i in 0..levels.len() {
        report
            .copied
            .insert(format!("zoom levels[{i}].magnification"));
    }
    Ok(())
}

fn path(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.into()
    } else {
        format!("{prefix}.{name}")
    }
}

fn finite(value: f32, field: &str) -> Result<f32, String> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(format!("{field} is not finite"))
    }
}

fn reals(
    s: &Struct,
    p: &str,
    b: &mut Block,
    base: usize,
    r: &mut Report,
    fields: &[(&str, usize)],
) -> Result<(), String> {
    for &(name, offset) in fields {
        if let Some(value) = s.get(name) {
            let key = path(p, name);
            let Value::Real(value) = value else {
                return Err(format!("{key} is not a real"));
            };
            b.put_f32(base + offset, finite(*value, &key)?);
            r.copied.insert(key);
        }
    }
    Ok(())
}

fn integers(
    s: &Struct,
    p: &str,
    b: &mut Block,
    base: usize,
    r: &mut Report,
    fields: &[(&str, usize)],
) -> Result<(), String> {
    for &(name, offset) in fields {
        if let Some(value) = s.get(name) {
            let key = path(p, name);
            let Value::Integer(value) = value else {
                return Err(format!("{key} is not an integer"));
            };
            let value =
                i16::try_from(*value).map_err(|_| format!("{key} exceeds canonical i16"))?;
            b.put_u16(base + offset, value as u16);
            r.copied.insert(key);
        }
    }
    Ok(())
}

fn bounds(
    s: &Struct,
    p: &str,
    name: &str,
    b: &mut Block,
    offset: usize,
    r: &mut Report,
    short: bool,
) -> Result<(), String> {
    let Some(value) = s.get(name) else {
        return Ok(());
    };
    let key = path(p, name);
    let Value::Bounds(values) = value else {
        return Err(format!("{key} is not bounds"));
    };
    let [lo, hi] = *values;
    finite(lo, &key)?;
    finite(hi, &key)?;
    if lo > hi {
        return Err(format!("{key} has reversed bounds"));
    }
    for (i, &v) in values.iter().enumerate() {
        if short {
            if v.fract() != 0.0 || v < i16::MIN as f32 || v > i16::MAX as f32 {
                return Err(format!("{key} exceeds canonical short bounds"));
            }
            b.put_u16(offset + i * 2, v as i16 as u16);
        } else {
            b.put_f32(offset + i * 4, v);
        }
    }
    r.copied.insert(key);
    Ok(())
}

fn rates(
    s: &Struct,
    p: &str,
    b: &mut Block,
    base: usize,
    _r: &mut Report,
    fields: &[(&str, usize)],
) -> Result<(), String> {
    for &(name, offset) in fields {
        if let Some(value) = s.get(name) {
            let key = path(p, name);
            let Value::Real(time) = value else {
                return Err(format!("{key} is not a real"));
            };
            finite(*time, &key)?;
            if *time < 0.0 {
                return Err(format!("{key} is a negative duration"));
            }
            b.put_f32(
                base + offset,
                if *time == 0.0 { 1000.0 } else { 1.0 / time },
            );
        }
    }
    Ok(())
}

fn flags(
    s: &Struct,
    p: &str,
    name: &str,
    b: &mut Block,
    offset: usize,
    r: &mut Report,
    pairs: &[(u32, u32)],
) -> Result<(), String> {
    let Some(value) = s.get(name) else {
        return Ok(());
    };
    let key = path(p, name);
    let Value::Flags(source) = value else {
        return Err(format!("{key} is not flags"));
    };
    let mut target = u32::from_le_bytes(b.bytes[offset..offset + 4].try_into().unwrap());
    let mut supported = 0u64;
    let mut target_mask = 0u32;
    for &(from, to) in pairs {
        supported |= 1u64 << from;
        target_mask |= 1u32 << to;
        target &= !(1u32 << to);
        target |= (((source >> from) & 1) as u32) << to;
    }
    b.put_u32(offset, target);
    r.copied.insert(key.clone());
    if target & !target_mask != 0 {
        r.gaps.push(format!(
            "{key}: donor-only canonical flags {:#x} retained; no verified source mapping",
            target & !target_mask
        ));
    }
    if source & !supported != 0 {
        r.gaps.push(format!(
            "{key}: unsupported source flags {:#x}; donor values retained for unmapped host bits",
            source & !supported
        ));
    }
    Ok(())
}

fn topology(
    s: &Struct,
    name: &str,
    b: &mut Block,
    offset: u32,
    stride: usize,
    r: &mut Report,
    apply: impl Fn(&Struct, &str, &mut Block, usize, &mut Report) -> Result<(), String>,
) -> Result<(), String> {
    let Some(value) = s.get(name) else {
        return Ok(());
    };
    let Value::Block(rows) = value else {
        return Err(format!("{name} is not a block"));
    };
    let fixup = b.fixups.iter_mut().find(|f| f.offset == offset);
    let Some(fixup) = fixup else {
        if rows.is_empty()
            && b.bytes[offset as usize..offset as usize + 8]
                .iter()
                .all(|v| *v == 0)
        {
            return Ok(());
        }
        return Err(format!(
            "{name}: donor requires a materialized canonical block"
        ));
    };
    let FixupKind::Block { count, child } = &mut fixup.kind else {
        return Err(format!("{name}: donor block is not materialized"));
    };
    if *count as usize != rows.len() || child.bytes.len() != rows.len() * stride {
        return Err(format!(
            "{name}: source {} rows differs from donor {} rows / {} bytes; dependency conversion required",
            rows.len(),
            count,
            child.bytes.len()
        ));
    }
    child.share = None;
    for (i, row) in rows.iter().enumerate() {
        apply(row, &format!("{name}[{i}]"), child, i * stride, r)?;
    }
    Ok(())
}

fn finish(source: &Tag, block: Block, mut report: Report) -> Result<Converted, String> {
    fn walk(s: &Struct, p: &str, r: &mut Report) {
        for f in &s.fields {
            if f.name.is_empty() {
                continue;
            }
            let key = path(p, &f.name);
            match &f.value {
                Value::Struct(s) => walk(s, &key, r),
                Value::Block(rows) | Value::Array(rows) => {
                    for (i, row) in rows.iter().enumerate() {
                        walk(row, &format!("{key}[{i}]"), r);
                    }
                }
                _ if !r.copied.contains(&key) => r
                    .gaps
                    .push(format!("{key}: not converted; donor value retained")),
                _ => {}
            }
        }
    }
    walk(&source.root, "", &mut report);
    Ok(Converted {
        block,
        copied: report.copied.into_iter().collect(),
        gaps: report.gaps,
    })
}

#[cfg(test)]
#[path = "weapon_tests.rs"]
mod tests;
