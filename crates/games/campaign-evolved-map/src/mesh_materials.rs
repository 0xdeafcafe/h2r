//! Cooked mesh material slots, retaining source FName identities and object refs.
//!
//! Format reference: unrealfs, MIT, commit
//! `e4f9b0f44ec1117ed178fb9f972194a6e7fca9f3`, static_mesh.rs and
//! skeletal_mesh.rs (<https://github.com/lmmtrr/unrealfs>). These readers
//! validate complete native table boundaries instead of adding missing slots
//! or selecting a material by its filename.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    ZenPackage,
    bindings::{self, ObjectTarget, Value},
    dependencies, reference_skeleton,
};

const MAX_SLOTS: usize = 256;
const MAX_SKELETAL_HEADER: usize = 64 << 10;

/// Source UV density metadata; it is not a UV transform or material binding.
#[derive(Clone, Debug, PartialEq)]
pub struct UvDensity {
    /// Whether the source initialized the UV density information.
    pub initialized: bool,
    /// Whether source density estimates are explicitly overridden.
    pub overridden: bool,
    /// Density estimates for four source UV channels.
    pub channels: [f32; 4],
}

/// One native material slot, in exact source section-index order.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialSlot {
    /// Source MaterialSlotName, including its FName number when nonzero.
    pub name: String,
    /// Exact material target, or an explicitly serialized null.
    pub material: Option<ObjectTarget>,
    /// Optional source editor/import identity, retained separately.
    pub imported_name: Option<String>,
    /// Native source density metadata, absent on a property-only read.
    pub uv: Option<UvDensity>,
}

/// A validated source material table; no synthetic slots are appended.
#[derive(Clone, Debug, PartialEq)]
pub struct Materials {
    /// Package byte offset of the table's count word. Property reads use None.
    pub offset: Option<usize>,
    /// Native bytes consumed, including the count; zero for property reads.
    pub consumed: usize,
    /// Slots in source order.
    pub slots: Vec<MaterialSlot>,
}

/// Static mesh serialization distinguishes cooked and imported-name records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaticLayout {
    /// Material reference, FName and UV metadata: 36 bytes per entry.
    Cooked,
    /// Also includes ImportedMaterialSlotName: 44 bytes per entry.
    ImportedName,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(n)
            .ok_or("mesh material offset overflow")?;
        let b = self
            .bytes
            .get(self.at..end)
            .ok_or("truncated mesh material table")?;
        self.at = end;
        Ok(b)
    }
    fn word(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn boolean(&mut self) -> Result<bool, String> {
        match self.word()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("invalid mesh material bool32".into()),
        }
    }
    fn name(&mut self, names: &[String]) -> Result<String, String> {
        let index = self.word()?;
        if index >> 30 != 0 {
            return Err("nonlocal mesh material FName is unsupported".into());
        }
        let base = names
            .get(index as usize)
            .filter(|s| !s.is_empty() && s.len() <= 1024 && !s.contains('\0'))
            .ok_or("mesh material slot FName is outside its name batch")?;
        let number = self.word()?;
        if number > 1_000_000 {
            return Err("mesh material FName number exceeds limit".into());
        }
        Ok(if number == 0 {
            base.clone()
        } else {
            format!("{base}_{}", number - 1)
        })
    }
    fn uv(&mut self) -> Result<UvDensity, String> {
        let initialized = self.boolean()?;
        let overridden = self.boolean()?;
        let mut channels = [0.; 4];
        for channel in &mut channels {
            *channel = f32::from_bits(self.word()?);
            if !channel.is_finite() || !(0.0..=1e12).contains(channel) {
                return Err("mesh material UV density is invalid".into());
            }
        }
        Ok(UvDensity {
            initialized,
            overridden,
            channels,
        })
    }
}

fn count(r: &mut Reader<'_>, required: usize) -> Result<usize, String> {
    let n = r.word()? as usize;
    if n > MAX_SLOTS || n < required || required > MAX_SLOTS {
        return Err(
            "mesh material count does not cover required source slots or exceeds limit".into(),
        );
    }
    Ok(n)
}

fn unique(slots: &[MaterialSlot]) -> Result<(), String> {
    let mut names = BTreeSet::new();
    for slot in slots {
        if !names.insert(slot.name.to_ascii_lowercase()) {
            return Err(format!("ambiguous native material slot {:?}", slot.name));
        }
    }
    Ok(())
}

/// Decode a static material table at a known native boundary. The returned
/// consumed extent lets a schema-aware caller validate its following record.
pub fn read_static_table(
    zen: &ZenPackage,
    imports: &[String],
    bytes: &[u8],
    layout: StaticLayout,
    required: usize,
) -> Result<Materials, String> {
    let mut r = Reader { bytes, at: 0 };
    let n = count(&mut r, required)?;
    let stride = if layout == StaticLayout::Cooked {
        36
    } else {
        44
    };
    if n > r.bytes.len().saturating_sub(4) / stride {
        return Err("truncated static material entries".into());
    }
    let mut slots = Vec::with_capacity(n);
    for _ in 0..n {
        let index = r.word()? as i32;
        let material = bindings::resolve_object(zen, imports, index)?;
        if matches!(material, Some(ObjectTarget::Script { .. })) {
            return Err("mesh material target is a native class instead of an asset".into());
        }
        let name = r.name(&zen.names)?;
        let imported_name = if layout == StaticLayout::ImportedName {
            Some(r.name(&zen.names)?)
        } else {
            None
        };
        let uv = Some(r.uv()?);
        slots.push(MaterialSlot {
            name,
            material,
            imported_name,
            uv,
        });
    }
    unique(&slots)?;
    Ok(Materials {
        offset: None,
        consumed: r.at,
        slots,
    })
}

/// Decode a cooked skeletal material table at a known native boundary.
/// `extra_uv_word` is an explicit serialization profile, not a byte-size guess.
pub fn read_skeletal_table(
    zen: &ZenPackage,
    imports: &[String],
    bytes: &[u8],
    extra_uv_word: bool,
    required: usize,
) -> Result<Materials, String> {
    let mut r = Reader { bytes, at: 0 };
    let n = count(&mut r, required)?;
    if n > r.bytes.len().saturating_sub(4) / 40 {
        return Err("truncated skeletal material entries".into());
    }
    let mut slots = Vec::with_capacity(n);
    for _ in 0..n {
        let index = r.word()? as i32;
        let material = bindings::resolve_object(zen, imports, index)?;
        if matches!(material, Some(ObjectTarget::Script { .. })) {
            return Err("mesh material target is a native class instead of an asset".into());
        }
        let name = r.name(&zen.names)?;
        let imported_name = if r.boolean()? {
            Some(r.name(&zen.names)?)
        } else {
            None
        };
        let uv = Some(r.uv()?);
        // Profile with one trailing scalar is supported only with its known
        // zero default; an unknown nonzero field is not silently discarded.
        if extra_uv_word && r.word()? != 0 {
            return Err("unsupported skeletal material extension".into());
        }
        slots.push(MaterialSlot {
            name,
            material,
            imported_name,
            uv,
        });
    }
    unique(&slots)?;
    Ok(Materials {
        offset: None,
        consumed: r.at,
        slots,
    })
}

fn extent(zen: &ZenPackage, package: &[u8], export: usize) -> Result<(usize, usize), String> {
    let e = zen
        .exports
        .get(export)
        .ok_or("mesh material export index out of range")?;
    let from = u64::from(zen.header_size)
        .checked_add(e.serial_offset)
        .ok_or("mesh export offset overflow")?;
    let end = from
        .checked_add(e.serial_size)
        .ok_or("mesh export size overflow")?;
    let from = usize::try_from(from).map_err(|_| "mesh export offset overflow")?;
    let end = usize::try_from(end).map_err(|_| "mesh export end overflow")?;
    if end > package.len() {
        return Err("mesh export extends past package".into());
    }
    Ok((from, end))
}

fn one(found: Vec<Materials>) -> Result<Materials, String> {
    let mut found = found.into_iter();
    let value = found.next().ok_or("no complete supported native material table; a source schema or another serialization profile is required")?;
    if found.next().is_some() {
        return Err("ambiguous native material tables; supply a schema-resolved boundary".into());
    }
    Ok(value)
}

/// Discover a static table which ends exactly at the selected export's native
/// boundary. Known 36/44-byte profiles are fully parsed and must agree with
/// FNames, object indexes, flags, densities and the required material slots.
/// No trailer is skipped and no first successful candidate is chosen.
pub fn static_discover(
    zen: &ZenPackage,
    package: &[u8],
    export: usize,
    required: usize,
) -> Result<Materials, String> {
    if required == 0 || required > MAX_SLOTS {
        return Err("static material discovery requires nonzero source material usage".into());
    }
    let (from, end) = extent(zen, package, export)?;
    let imports = dependencies::imported_names(package).map_err(|e| e.to_string())?;
    let mut found = Vec::new();
    for layout in [StaticLayout::Cooked, StaticLayout::ImportedName] {
        let stride = if layout == StaticLayout::Cooked {
            36
        } else {
            44
        };
        for n in required..=MAX_SLOTS {
            let Some(at) = end.checked_sub(4 + n * stride).filter(|at| *at >= from) else {
                continue;
            };
            if let Ok(mut table) =
                read_static_table(zen, &imports, &package[at..end], layout, required)
                && table.slots.len() == n
                && table.consumed == end - at
            {
                table.offset = Some(at);
                found.push(table);
            }
        }
    }
    one(found)
}

/// Discover the unique skeletal table immediately before an independently
/// validated reference skeleton. `reference_offset` is an absolute package
/// byte offset, not a guessed source-specific location.
pub fn skeletal_discover(
    zen: &ZenPackage,
    package: &[u8],
    export: usize,
    reference_offset: usize,
    required: usize,
) -> Result<Materials, String> {
    if required == 0 || required > MAX_SLOTS {
        return Err("skeletal material discovery requires nonzero source material usage".into());
    }
    let (from, end) = extent(zen, package, export)?;
    if !(from..end).contains(&reference_offset) {
        return Err("reference skeleton is outside selected mesh export".into());
    }
    if ![false, true].into_iter().any(|double| {
        reference_skeleton::read_with_precision(
            &package[reference_offset..end],
            &zen.names,
            4096,
            double,
        )
        .is_ok()
    }) {
        return Err(
            "material boundary is not followed by a validated source reference skeleton".into(),
        );
    }
    let imports = dependencies::imported_names(package).map_err(|e| e.to_string())?;
    let mut found = Vec::new();
    for at in reference_offset
        .saturating_sub(MAX_SKELETAL_HEADER)
        .max(from)..reference_offset
    {
        let mut count = Reader {
            bytes: &package[at..reference_offset],
            at: 0,
        };
        if !matches!(count.word(),Ok(n) if n as usize>=required && n as usize<=MAX_SLOTS) {
            continue;
        }
        for extra in [false, true] {
            if let Ok(mut table) = read_skeletal_table(
                zen,
                &imports,
                &package[at..reference_offset],
                extra,
                required,
            ) && table.consumed == reference_offset - at
            {
                table.offset = Some(at);
                found.push(table);
            }
        }
    }
    one(found)
}

/// Read an explicitly schema-decoded StaticMaterials or Materials property.
/// No fallback name or object is substituted for a missing/malformed field.
pub fn from_properties(
    fields: &BTreeMap<String, Value>,
    property: &str,
    required: usize,
) -> Result<Materials, String> {
    let Some(Value::Array(entries)) = fields.get(property) else {
        return Err(format!(
            "source property {property} is absent or not a material array"
        ));
    };
    if entries.len() < required || entries.len() > MAX_SLOTS {
        return Err("source material property does not cover used section slots".into());
    }
    let mut slots = Vec::with_capacity(entries.len());
    for entry in entries {
        let Value::Fields(fields) = entry else {
            return Err("source material entry is not a typed struct".into());
        };
        let Some(Value::Text(name)) = fields.get("MaterialSlotName") else {
            return Err("source material entry has no MaterialSlotName".into());
        };
        if name.is_empty() {
            return Err("source material entry has an empty slot name".into());
        }
        let Some(Value::Object(material)) = fields.get("MaterialInterface") else {
            return Err("source material entry has no typed MaterialInterface".into());
        };
        let imported_name = match fields.get("ImportedMaterialSlotName") {
            None => None,
            Some(Value::Text(name)) => Some(name.clone()),
            _ => return Err("source ImportedMaterialSlotName is not a name".into()),
        };
        slots.push(MaterialSlot {
            name: name.clone(),
            material: material.clone(),
            imported_name,
            uv: None,
        });
    }
    unique(&slots)?;
    Ok(Materials {
        offset: None,
        consumed: 0,
        slots,
    })
}

#[cfg(test)]
#[path = "mesh_materials_tests.rs"]
mod tests;
