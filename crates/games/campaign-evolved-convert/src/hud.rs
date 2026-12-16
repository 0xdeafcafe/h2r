//! Source HUD layout on a canonical donor, with donor appearance kept explicit.
//!
//! Campaign Evolved's CHUD tags carry layout and game inputs but no bitmap
//! references. Its visible HUD is Unreal UI. This module can reconstruct
//! unambiguous number placements on an existing `nhdt`; it never describes the
//! donor's art, font, shader, visibility gates or behavior as source content.
//! Canonical offsets come from `tag-defs-data/defs/nhdt.txt`.

use std::collections::BTreeMap;

use campaign_evolved_tags::{Struct, Tag, Value};
use map::build::{Block, FixupKind};

/// The host's HUD-safe rectangle, measured in canonical HUD pixels.
pub const FRAME: [f32; 2] = [544.0, 408.0];

/// Supported source view. Split-screen placement has a separate transform and
/// is retained from the donor until that transform has a source-backed plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    FullscreenWide,
    FullscreenStandard,
}

impl View {
    fn flag(self) -> u64 {
        match self {
            Self::FullscreenWide => 1,
            Self::FullscreenStandard => 2,
        }
    }
}

/// Source sensor geometry normalized into the canonical HUD-safe rectangle.
/// This is a report, not a sensor-model activation. The caller must retain the
/// host model unless it also supplies a consistent sensor art and blip route.
#[derive(Clone, Debug, PartialEq)]
pub struct SensorLayout {
    pub skin: i64,
    pub view: View,
    pub virtual_size: [f32; 2],
    /// Source coordinates from the top left, before normalization.
    pub source_origin: [f32; 2],
    pub source_radius: f32,
    /// Canonical offset from bottom left, positive y down.
    pub centre: [i16; 2],
    /// Horizontal and vertical radii. They differ when the source frame's
    /// aspect ratio differs from the canonical rectangle; no circular radius
    /// or donor scale is guessed from that pair.
    pub radius: [f32; 2],
}

/// A number's game meaning, matched through its input rather than row order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum TextRole {
    LoadedAmmo,
    ReserveAmmo,
    BatteryPercent,
}

impl TextRole {
    pub fn canonical_input(self) -> u8 {
        match self {
            Self::LoadedAmmo => 0x30,
            Self::ReserveAmmo => 0x33,
            Self::BatteryPercent => 0x32,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::LoadedAmmo => "weapon ammo loaded",
            Self::ReserveAmmo => "weapon ammo reserve",
            Self::BatteryPercent => "weapon battery",
        }
    }

    fn source(value: i64) -> Option<Self> {
        // chud_render_external_input_enum, CHUD version 1.
        match value {
            47 => Some(Self::LoadedAmmo),
            48 => Some(Self::ReserveAmmo),
            52 => Some(Self::BatteryPercent),
            _ => None,
        }
    }
}

/// One source number whose anchor and fullscreen point are representable.
#[derive(Clone, Debug, PartialEq)]
pub struct TextPlacement {
    pub role: TextRole,
    pub source_path: String,
    /// Halo 2 anchor enumeration, not Campaign Evolved's enumeration.
    pub anchor: u16,
    pub offset: [i16; 2],
}

/// Source metadata and the mappings that can be applied without guessing.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub sensor: SensorLayout,
    pub texts: Vec<TextPlacement>,
    pub gaps: Vec<String>,
}

/// A reconstructed layout whose appearance and game behavior remain donated.
#[derive(Clone, Debug, PartialEq)]
pub struct Converted {
    pub block: Block,
    pub copied: Vec<String>,
    pub gaps: Vec<String>,
    pub sensor: SensorLayout,
}

/// Read exactly one skin and one matching view by their semantic flags. Array
/// order is not a skin/view identifier. Missing and duplicate matches refuse.
pub fn sensor_layout(source: &Tag, skin: i64, view: View) -> Result<SensorLayout, String> {
    group(source, "chgd")?;
    let skins = required_block(&source.root, "skins", "chgd")?;
    let selected = unique(skins.iter().filter(|s| s.integer("type") == Some(skin)), "chgd skin")?;
    let views = required_block(selected, "curvature infos", "chgd skin")?;
    let selected = unique(views.iter().filter(|v| v.flags("res flags").is_some_and(|f| f & view.flag() != 0)), "chgd fullscreen view")?;
    let dimensions = [positive_integer(selected, "virtual width")?, positive_integer(selected, "virtual height")?];
    let origin = point(selected, "sensor origin")?;
    let radius = real(selected, "sensor radius")?;
    if radius <= 0.0 { return Err("chgd sensor radius must be positive".into()); }
    if origin[0] < 0.0 || origin[1] < 0.0 || origin[0] > dimensions[0] || origin[1] > dimensions[1] {
        return Err("chgd sensor origin lies outside its virtual frame".into());
    }
    let scale = [FRAME[0] / dimensions[0], FRAME[1] / dimensions[1]];
    Ok(SensorLayout {
        skin, view, virtual_size: dimensions, source_origin: origin, source_radius: radius,
        centre: [coordinate(origin[0] * scale[0])?, coordinate((origin[1] - dimensions[1]) * scale[1])?],
        radius: [radius * scale[0], radius * scale[1]],
    })
}

/// Build a metadata plan. Text roles repeated in multiple collections are
/// ambiguous (often zoom variants) and remain gaps, never chosen by index.
pub fn plan(source: &Tag, globals: &Tag, skin: i64, view: View) -> Result<Plan, String> {
    group(source, "chdt")?;
    let sensor = sensor_layout(globals, skin, view)?;
    let collections = required_block(&source.root, "widget collections", "chdt")?;
    let mut candidates: BTreeMap<TextRole, Vec<TextPlacement>> = BTreeMap::new();
    let mut role_counts = BTreeMap::<TextRole, usize>::new();
    let mut gaps = vec![
        "HUD appearance is reconstructed: donor bitmaps, fonts, shaders, states and animation remain; source Unreal widgets/materials/textures are not converted".into(),
        "sensor geometry is reported only: retain the host sensor/blip model until its art and runtime centre have a consistent bridge".into(),
        "source colors, scissor, render outputs, curvature, safe-frame policy, split-screen positions and custom strings are not applied".into(),
    ];
    for (ci, collection) in collections.iter().enumerate() {
        let parent = collection.structure("base");
        for (ti, text) in collection.block("text widgets").unwrap_or(&[]).iter().enumerate() {
            let path = format!("widget collections[{ci}].text widgets[{ti}]");
            let Some(base) = text.structure("base") else { gaps.push(format!("{path}: no base")); continue };
            let Some(role) = base.integer("external input A").and_then(TextRole::source) else {
                gaps.push(format!("{path}: external input A is not a supported ammo number role")); continue;
            };
            *role_counts.entry(role).or_default() += 1;
            let flags = text.flags("flags").unwrap_or(0);
            if flags & 1 == 0 || flags & !7 != 0 {
                gaps.push(format!("{path}: text is not an ordinary integer number")); continue;
            }
            // Flags 0..2 are the same number/padding meanings. The donor keeps
            // its formatting, so only the number's point can be reconstructed.
            let placed = text_point(base, parent, &sensor, view).map(|(anchor, offset)| TextPlacement { role, source_path: path.clone(), anchor, offset });
            match placed {
                Ok(placed) => candidates.entry(role).or_default().push(placed),
                Err(why) => gaps.push(format!("{path}: {why}")),
            }
        }
        for (kind, label) in [("bitmap widgets", "source bitmap artwork"), ("object highlight widgets", "source object highlights")] {
            let count = collection.block(kind).map_or(0, |b| b.len());
            if count > 0 { gaps.push(format!("widget collections[{ci}].{kind}: {count} {label} not converted")); }
        }
    }
    let mut texts = Vec::new();
    for (role, mut placed) in candidates {
        if placed.len() == 1 && role_counts[&role] == 1 { texts.push(placed.remove(0)); }
        else { gaps.push(format!("{}: {} source number placements are ambiguous; donor placement retained", role.name(), role_counts[&role])); }
    }
    Ok(Plan { sensor, texts, gaps })
}

/// Apply the plan to a canonical relocatable donor. Only number-text
/// fullscreen anchor and offsets change. References, text formatting and all
/// other bytes/fixups stay attached to the donor. An unsupported or ambiguous
/// donor returns an error or leaves that source role as a named gap.
pub fn hud(source: &Tag, globals: &Tag, donor: &Block, skin: i64, view: View) -> Result<Converted, String> {
    let plan = plan(source, globals, skin, view)?;
    if donor.bytes.len() < 0x28 { return Err("HUD donor is shorter than canonical nhdt root (0x28)".into()); }
    let mut block = donor.clone();
    let text_fixups: Vec<_> = block.fixups.iter().enumerate().filter(|(_, f)| f.offset == 0x10).map(|(i, _)| i).collect();
    if text_fixups.len() != 1 { return Err("HUD donor needs one relocatable text_widgets block at nhdt +0x10".into()); }
    let FixupKind::Block { count, child } = &mut block.fixups[text_fixups[0]].kind else {
        return Err("HUD donor text_widgets is not a relocatable Block; materialize its tag offsets first".into());
    };
    const STRIDE: usize = 0x54;
    let bytes = (*count as usize).checked_mul(STRIDE).ok_or("HUD text count overflow")?;
    if child.bytes.len() != bytes { return Err("HUD donor text_widgets has inconsistent count/stride".into()); }
    let mut copied = Vec::new();
    let mut gaps = plan.gaps;
    for placed in plan.texts {
        let matches: Vec<_> = (0..*count as usize).filter(|i| {
            let at = i * STRIDE;
            let flags = u16::from_le_bytes([child.bytes[at + 0x1e], child.bytes[at + 0x1f]]);
            child.bytes[at + 4] == placed.role.canonical_input() && flags & 1 != 0
                && child.fixups.iter().any(|f| f.offset == (at + 0x28) as u32 && matches!(&f.kind, FixupKind::StringId(s) if s == "hud_input1"))
        }).collect();
        if matches.len() != 1 {
            gaps.push(format!("{}: {} canonical number matches; donor placement retained", placed.role.name(), matches.len()));
            continue;
        }
        let at = matches[0] * STRIDE;
        let donor_anchor = u16::from_le_bytes([child.bytes[at + 0x1c], child.bytes[at + 0x1d]]);
        if donor_anchor != placed.anchor {
            gaps.push(format!("{}: anchor differs; a shared anchor change would move donor split-screen widgets", placed.role.name()));
            continue;
        }
        let justification = u16::from_le_bytes([child.bytes[at + 0x2c], child.bytes[at + 0x2d]]);
        if justification != 0 {
            gaps.push(format!("{}: donor number is not start-justified; source font metrics are unavailable", placed.role.name()));
            continue;
        }
        let touched = [at + 0x40..at + 0x44];
        if child.fixups.iter().any(|f| touched.iter().any(|range| range.contains(&(f.offset as usize)))) {
            gaps.push(format!("{}: canonical placement overlaps a relocation", placed.role.name()));
            continue;
        }
        child.bytes[at + 0x40..at + 0x42].copy_from_slice(&placed.offset[0].to_le_bytes());
        child.bytes[at + 0x42..at + 0x44].copy_from_slice(&placed.offset[1].to_le_bytes());
        copied.push(format!("{} -> text_widgets {} fullscreen point ({})", placed.source_path, matches[0], placed.role.name()));
    }
    if copied.is_empty() { return Err(format!("no unambiguous supported HUD number placement: {}", gaps.join("; "))); }
    child.share = None;
    block.share = None;
    Ok(Converted { block, copied, gaps, sensor: plan.sensor })
}

#[derive(Clone, Copy)]
struct Placement { anchor: i64, offset: [f32; 2], origin: [f32; 2], scale: [f32; 2] }

fn text_point(base: &Struct, parent: Option<&Struct>, sensor: &SensorLayout, view: View) -> Result<(u16, [i16; 2]), String> {
    no_animation(base)?;
    if let Some(parent) = parent { no_animation(parent)?; }
    let own = placement(base, view)?;
    let parent = parent.map(|p| placement(p, view)).transpose()?;
    let anchor = if own.anchor == 0 { parent.as_ref().map(|p| p.anchor).ok_or("parent anchor has no collection placement")? } else { own.anchor };
    // The donor's font owns glyph extents. A source text registered at its top
    // left can be placed exactly without guessing another font's ink bounds.
    if own.origin != [-1.0, -1.0] { return Err("text registration is not top-left; source font metrics are unavailable".into()); }
    if own.scale != [1.0; 2] || parent.is_some_and(|p| p.scale != [1.0; 2]) {
        return Err("non-unit source text scale requires source font conversion".into());
    }
    let mut offset = own.offset;
    if let Some(parent) = parent { for i in 0..2 { offset[i] += parent.offset[i]; } }
    let w = sensor.virtual_size[0];
    let h = sensor.virtual_size[1];
    // The anchor values are chud_anchor_type_enum from CHUD v1. The target
    // points are normalized per axis into FRAME; this moves layout only and
    // never stretches donor glyphs or sensor art.
    let (canonical, shift) = match anchor {
        1 => (1u16, [0.0, 0.0]),
        2 => (1, [w * 0.5, 0.0]),
        3 => (0, [0.0, 0.0]),
        4 => (1, [w * 0.5, h * 0.5]),
        5 => (2, [0.0, 0.0]),
        6 => (2, [w * 0.5, 0.0]),
        7 => (3, [0.0, 0.0]),
        _ => return Err(format!("source anchor {anchor} requires an unsupported dynamic anchor")),
    };
    Ok((canonical, [coordinate((offset[0] + shift[0]) * FRAME[0] / w)?, coordinate((offset[1] + shift[1]) * FRAME[1] / h)?]))
}

fn placement(base: &Struct, view: View) -> Result<Placement, String> {
    let data = base.structure("placement data").ok_or("no placement data struct")?;
    if data.reference("placement data template").is_some_and(|r| !r.path.is_empty()) {
        return Err("placement template must be resolved before HUD conversion".into());
    }
    let items = required_block(data, "placement data", "widget placement")?;
    let p = unique(items.iter().filter(|p| p.flags("window state").is_some_and(|f| f & view.flag() != 0)), "widget fullscreen placement")?;
    if p.flags("anchor flags").unwrap_or(0) != 0 { return Err("source anchor clamp/rotation flags are not implemented".into()); }
    Ok(Placement { anchor: p.integer("anchor type").ok_or("anchor type is not an integer")?,
        offset: point(p, "origin offset")?, origin: point(p, "widget origin")?, scale: point(p, "widget scale")? })
}

fn no_animation(base: &Struct) -> Result<(), String> {
    if let Some(data) = base.structure("animation data") {
        if data.reference("animation data template").is_some_and(|r| !r.path.is_empty())
            || data.block("animation data").is_some_and(|b| !b.is_empty()) {
            return Err("animated source placement requires its animation conversion".into());
        }
    }
    Ok(())
}

fn group(tag: &Tag, group: &str) -> Result<(), String> {
    if tag.group == group && tag.version == 1 { Ok(()) }
    else { Err(format!("HUD layout requires {group} version 1, got {} version {}", tag.group, tag.version)) }
}
fn required_block<'a>(s: &'a Struct, name: &str, path: &str) -> Result<&'a [Struct], String> {
    s.block(name).ok_or_else(|| format!("{path}.{name} must be a block"))
}
fn unique<'a>(mut values: impl Iterator<Item=&'a Struct>, what: &str) -> Result<&'a Struct, String> {
    let first = values.next().ok_or_else(|| format!("no {what} matches"))?;
    if values.next().is_some() { return Err(format!("multiple {what} matches")); }
    Ok(first)
}
fn point(s: &Struct, name: &str) -> Result<[f32; 2], String> {
    let Some(Value::Point2(value)) = s.get(name) else { return Err(format!("{name} must be a point2")) };
    if value.iter().all(|v| v.is_finite()) { Ok(*value) } else { Err(format!("{name} must be finite")) }
}
fn real(s: &Struct, name: &str) -> Result<f32, String> {
    let value = s.real(name).ok_or_else(|| format!("{name} must be real"))?;
    if value.is_finite() { Ok(value) } else { Err(format!("{name} must be finite")) }
}
fn positive_integer(s: &Struct, name: &str) -> Result<f32, String> {
    let value = s.integer(name).filter(|v| *v > 0 && *v <= i32::MAX as i64).ok_or_else(|| format!("{name} must be a positive 32-bit integer"))?;
    Ok(value as f32)
}
fn coordinate(value: f32) -> Result<i16, String> {
    let rounded = value.round();
    if rounded.is_finite() && rounded >= i16::MIN as f32 && rounded <= i16::MAX as f32 { Ok(rounded as i16) }
    else { Err("canonical HUD coordinate is not finite or exceeds i16".into()) }
}

#[cfg(test)]
#[path = "hud_tests.rs"]
mod tests;
