//! Schema-gated cooked UObject bindings. Import lists identify dependencies;
//! only typed properties identify selected variants, components and materials.
//! No class layouts, property offsets, asset suffixes or skin names are guessed.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::{ObjectRef, ZenPackage};

const MAX_FIELDS: usize = 65536;
const MAX_VALUES: usize = 1 << 20;
const MAX_DEPTH: usize = 32;

/// One field selected by an unversioned property header.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SerializedField {
    /// Flattened inherited property index from the matching cooked schema.
    pub index: u32,
    /// Whether the value is represented by a zero-mask bit, with no bytes.
    pub zero: bool,
}

/// Schema-independent header evidence, without interpreting field values.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UnversionedHeader {
    /// Serialized fields in source order.
    pub fields: Vec<SerializedField>,
    /// Byte offset of the first nonzero field value.
    pub values_offset: usize,
}
impl UnversionedHeader {
    /// Reads UE fragment/zero-mask framing without inventing property types.
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let mut r = Reader::new(bytes);
        header(&mut r)
    }
}

/// Property types supplied by verified cooked class metadata.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PropertyType {
    /// One-byte bool (not a native serialized bool32).
    Bool,
    /// One unsigned byte, including byte-backed enums.
    Byte,
    /// Signed byte.
    I8,
    /// Signed 16-bit integer.
    I16,
    /// Unsigned 16-bit integer.
    U16,
    /// Signed 32-bit integer or enum.
    I32,
    /// Unsigned 32-bit integer or enum.
    U32,
    /// Signed 64-bit integer.
    I64,
    /// Unsigned 64-bit integer.
    U64,
    /// IEEE single precision.
    Float,
    /// IEEE double precision.
    Double,
    /// An FName in the local package batch.
    Name,
    /// A signed 32-bit FPackageIndex (not a 64-bit Zen ObjectIndex).
    Object,
    /// UE5 FSoftObjectPath, including FTopLevelAssetPath and subobject text.
    SoftObject,
    /// Native FGuid, sixteen uninterpreted identity bytes.
    Guid,
    /// FString, length and NUL terminator included.
    String,
    /// A nested unversioned struct, by verified schema name.
    Struct(String),
    /// Counted elements, all of the declared type.
    Array(Box<PropertyType>),
    /// Removed elements followed by current elements.
    Set(Box<PropertyType>),
    /// Removed keys followed by current key/value pairs.
    Map(Box<PropertyType>, Box<PropertyType>),
    /// A verified fixed-size native value, preserved without interpretation.
    NativeBytes(usize),
    /// Native transform archive: quaternion, translation, scale; the explicit
    /// scalar profile distinguishes UE5 LWC doubles from Transform3f floats.
    Transform {
        /// True for 64-bit components; false for 32-bit components.
        double: bool,
    },
    /// Native vector archive of explicitly profiled scalar width and count.
    Vector {
        /// True for 64-bit components; false for 32-bit components.
        double: bool,
        /// Number of serialized vector components.
        components: u8,
    },
    /// Native quaternion archive, checked for a finite unit rotation.
    Quaternion {
        /// True for 64-bit components; false for 32-bit components.
        double: bool,
    },
}

/// One flattened schema field; unknown fields cannot be skipped by guessing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Property {
    /// The actual reflected property name.
    pub name: String,
    /// The actual reflected serialized type.
    pub kind: PropertyType,
}
/// A verified schema, including inherited indices and fixed array elements.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schema {
    /// Reflected class or struct name, retained in refusal messages.
    pub name: String,
    /// Flattened property index to named/type-checked field.
    pub fields: BTreeMap<u32, Property>,
}
/// Class and struct schemas from the same cook as the source packages.
pub type Schemas = BTreeMap<String, Schema>;

/// A recovered field or inherited tail which cannot yet be decoded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SchemaGap {
    /// Actual reflected class/struct name.
    pub schema: String,
    /// Flattened field index, or None for unresolved inheritance.
    pub index: Option<u32>,
    /// Concrete missing type or metadata identity.
    pub reason: String,
}
/// Usable verified schema prefixes plus explicit unsupported metadata.
#[derive(Clone, Debug, Serialize)]
pub struct RecoveredSchemas {
    /// Known indices only; unsupported fields retain holes in their slots.
    pub schemas: Schemas,
    /// Missing metadata, never silently relabelled as padding or empty structs.
    pub gaps: Vec<SchemaGap>,
}

/// Native archive widths for UE5's large-world-coordinate scalar profile.
/// These are serialized widths, not sizeof or reflected C++ field offsets.
/// The caller opts into this profile after establishing the source engine
/// generation; using these widths on a float-based legacy archive is unsafe.
pub fn ue5_native_types() -> BTreeMap<String, usize> {
    [
        ("Vector", 24),
        ("Rotator", 24),
        ("Vector3f", 12),
        ("Rotator3f", 12),
        ("Vector2D", 16),
        ("Vector2f", 8),
        ("Vector4", 32),
        ("Quat", 32),
        ("Plane", 32),
        ("Vector4f", 16),
        ("Quat4f", 16),
        ("Plane4f", 16),
        ("LinearColor", 16),
        ("Color", 4),
        ("IntPoint", 8),
        ("IntVector", 12),
        ("IntVector4", 16),
        ("DateTime", 8),
        ("Timespan", 8),
    ]
    .into_iter()
    .map(|(name, bytes)| (name.into(), bytes))
    .collect()
}

/// Resolve one declared struct with the caller's verified archive profile.
/// Reflection and generated Blueprint fields share this mapping. Missing
/// native widths retain schema-defined serialization, never a guessed skip.
pub fn struct_type(name: &str, native: &BTreeMap<String, usize>) -> PropertyType {
    match name {
        "Guid" => PropertyType::Guid,
        "SoftObjectPath" | "SoftClassPath" => PropertyType::SoftObject,
        "Quat" if native.get(name) == Some(&32) => PropertyType::Quaternion { double: true },
        "Quat4f" if native.get(name) == Some(&16) => PropertyType::Quaternion { double: false },
        "Vector" if native.get(name) == Some(&24) => PropertyType::Vector {
            double: true,
            components: 3,
        },
        "Vector3f" if native.get(name) == Some(&12) => PropertyType::Vector {
            double: false,
            components: 3,
        },
        _ => match native.get(name) {
            Some(size) => PropertyType::NativeBytes(*size),
            None => PropertyType::Struct(name.into()),
        },
    }
}

/// Adapts recovered UHT metadata without shifting indices past unsupported
/// fields. Native byte widths must be supplied from a verified engine layout;
/// the adapter never infers them from a C++ memory offset or neighboring field.
pub fn from_reflection(
    reflection: &crate::reflection::Reflection,
    native_types: &BTreeMap<String, usize>,
) -> Result<RecoveredSchemas, String> {
    fn kind(
        property: &crate::reflection::Property,
        native: &BTreeMap<String, usize>,
        depth: usize,
    ) -> Result<PropertyType, String> {
        if depth > MAX_DEPTH {
            return Err("reflection property type nesting exceeds limit".into());
        }
        let child = |index: usize| {
            property
                .children
                .get(index)
                .ok_or_else(|| format!("{} lacks container child {index}", property.name))
                .and_then(|p| kind(p, native, depth + 1))
        };
        Ok(match property.kind {
            0 => PropertyType::Byte,
            1 => PropertyType::I8,
            2 => PropertyType::I16,
            3 => PropertyType::I32,
            4 => PropertyType::I64,
            5 => PropertyType::U16,
            6 => PropertyType::U32,
            7 => PropertyType::U64,
            0x0a => PropertyType::Float,
            0x0b => PropertyType::Double,
            0x0c => PropertyType::Bool,
            0x0d | 0x10 => PropertyType::SoftObject,
            0x0e | 0x11 | 0x12 | 0x13 => PropertyType::Object,
            0x14 => PropertyType::Name,
            0x15 => PropertyType::String,
            0x16 => PropertyType::Array(Box::new(child(0)?)),
            0x17 => PropertyType::Map(Box::new(child(0)?), Box::new(child(1)?)),
            0x18 => PropertyType::Set(Box::new(child(0)?)),
            0x19 => {
                let name = property.type_name.as_ref().ok_or_else(|| {
                    format!(
                        "unresolved struct constructor {:#x}",
                        property.type_constructor
                    )
                })?;
                struct_type(name, native)
            }
            0x1e => child(0)?,
            value => {
                return Err(format!(
                    "unsupported reflected serialized property kind {value:#x}"
                ));
            }
        })
    }
    let mut schemas = Schemas::new();
    let mut gaps = Vec::new();
    for name in reflection.records.keys() {
        let (fields, unresolved) = reflection.fields_prefix(name)?;
        if fields.len() > MAX_FIELDS {
            return Err("recovered schema field limit exceeded".into());
        }
        let mut schema = Schema {
            name: name.clone(),
            fields: BTreeMap::new(),
        };
        let mut elements = BTreeMap::new();
        for (index, property) in fields.into_iter().enumerate() {
            let element = elements
                .entry((property.name.clone(), property.offset))
                .or_insert(0usize);
            let field_name = if property.array_dim > 1 {
                format!("{}[{}]", property.name, *element)
            } else {
                property.name.clone()
            };
            *element += 1;
            match kind(property, native_types, 0) {
                Ok(kind) => {
                    schema.fields.insert(
                        index as u32,
                        Property {
                            name: field_name,
                            kind,
                        },
                    );
                }
                Err(reason) => gaps.push(SchemaGap {
                    schema: name.clone(),
                    index: Some(index as u32),
                    reason: format!("{}: {reason}", property.name),
                }),
            }
        }
        if let Some(constructor) = unresolved {
            gaps.push(SchemaGap {
                schema: name.clone(),
                index: None,
                reason: format!("unresolved inherited constructor {constructor:#x}"),
            });
        }
        schemas.insert(name.clone(), schema);
    }
    Ok(RecoveredSchemas { schemas, gaps })
}

/// Exact target of an FPackageIndex. A package path alone does not establish
/// a material slot, component role or selected cosmetic permutation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum ObjectTarget {
    /// Exact serialized soft object path; no public export hash is invented.
    Soft {
        /// Explicit source package FName.
        package: String,
        /// Explicit source asset FName.
        asset: String,
        /// Explicit serialized subobject path.
        sub_path: String,
    },
    /// A local object of this package.
    Export {
        /// Export-map row.
        index: usize,
        /// Export object name.
        name: String,
    },
    /// An external cooked export, identified by path and public export hash.
    Package {
        /// Explicit imported package name, not a filename approximation.
        package: String,
        /// Hash naming the imported export inside that package.
        public_export_hash: u64,
    },
    /// A native script object; its name requires the global script table.
    Script {
        /// Full Zen script object identifier.
        raw: u64,
    },
}

/// Resolves positive local exports, negative imports and null without
/// scanning string tables for asset names.
pub fn resolve_object(
    zen: &ZenPackage,
    imports: &[String],
    index: i32,
) -> Result<Option<ObjectTarget>, String> {
    if index == 0 {
        return Ok(None);
    }
    if index > 0 {
        let i = index as usize - 1;
        let export = zen
            .exports
            .get(i)
            .ok_or("binding local export index out of range")?;
        return Ok(Some(ObjectTarget::Export {
            index: i,
            name: export.name.clone(),
        }));
    }
    let i = index
        .checked_neg()
        .and_then(|n| n.checked_sub(1))
        .ok_or("binding import index overflow")? as usize;
    let object = zen
        .imports
        .get(i)
        .ok_or("binding import index out of range")?;
    Ok(Some(match object.resolve() {
        ObjectRef::Null => return Ok(None),
        ObjectRef::ScriptImport(_) => ObjectTarget::Script { raw: object.raw },
        ObjectRef::PackageImport {
            package,
            export_hash,
        } => ObjectTarget::Package {
            package: imports
                .get(package as usize)
                .ok_or("binding imported package index out of range")?
                .clone(),
            public_export_hash: *zen
                .export_hashes
                .get(export_hash as usize)
                .ok_or("binding imported export hash index out of range")?,
        },
        ObjectRef::Export(i) => {
            let export = zen
                .exports
                .get(i as usize)
                .ok_or("binding import references an invalid local export")?;
            ObjectTarget::Export {
                index: i as usize,
                name: export.name.clone(),
            }
        }
    }))
}

/// Resolves an external target to one exact export of its declared package.
/// Public export hashes identify Blueprint generated classes without an `_C`
/// suffix guess. Soft references use their serialized asset name instead.
pub fn package_export(
    zen: &ZenPackage,
    package: &[u8],
    target: &ObjectTarget,
) -> Result<usize, String> {
    let matches: Vec<_> = match target {
        ObjectTarget::Package {
            package: path,
            public_export_hash,
        } => {
            if !zen.name.eq_ignore_ascii_case(path) {
                return Err("binding target names a different package".into());
            }
            let summary = package
                .get(0x20..0x24)
                .ok_or("binding export map offset truncated")?;
            let offset = u32::from_le_bytes(summary.try_into().unwrap()) as usize;
            let mut found = Vec::new();
            for index in 0..zen.exports.len() {
                let at = offset
                    .checked_add(index.checked_mul(72).ok_or("binding export map overflow")?)
                    .and_then(|n| n.checked_add(56))
                    .ok_or("binding export hash range overflow")?;
                let hash = package
                    .get(at..at + 8)
                    .ok_or("binding public export hash truncated")?;
                if u64::from_le_bytes(hash.try_into().unwrap()) == *public_export_hash {
                    found.push(index);
                }
            }
            found
        }
        ObjectTarget::Soft {
            package: path,
            asset,
            sub_path,
        } => {
            if !zen.name.eq_ignore_ascii_case(path) {
                return Err("binding soft target names a different package".into());
            }
            if !sub_path.is_empty() {
                return Err("binding soft subobject needs explicit outer-path resolution".into());
            }
            zen.exports
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.name.eq_ignore_ascii_case(asset))
                .map(|(index, _)| index)
                .collect()
        }
        ObjectTarget::Export { index, name } => {
            if zen
                .exports
                .get(*index)
                .is_none_or(|entry| entry.name != *name)
            {
                return Err("binding local export identity disagrees".into());
            }
            vec![*index]
        }
        ObjectTarget::Script { .. } => {
            return Err("a script object is not a cooked package export".into());
        }
    };
    match matches.as_slice() {
        [index] => Ok(*index),
        [] => Err("declared binding has no matching public export identity".into()),
        _ => Err("declared binding has ambiguous public export identities".into()),
    }
}

/// Finds component templates owned by the exact actor-class export and of
/// the caller's verified native script class. No generated-variable name or
/// package basename establishes the component relationship.
pub fn owned_components(
    zen: &ZenPackage,
    actor_class: usize,
    component_script_class: u64,
) -> Result<Vec<usize>, String> {
    if actor_class >= zen.exports.len() {
        return Err("binding actor class export index out of range".into());
    }
    Ok(zen.exports.iter().enumerate().filter(|(_, entry)| {
        entry.class.raw == component_script_class && matches!(entry.outer.resolve(), ObjectRef::Export(index) if index as usize == actor_class)
    }).map(|(index, _)| index).collect())
}

/// A schema-decoded value. Omitted fields are absent from their property map;
/// zero-masked structs stay explicit instead of acquiring fabricated fields.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub enum Value {
    /// Zero-masked compound native/struct value.
    Zero,
    /// Serialized bool.
    Bool(bool),
    /// Signed integer.
    Signed(i64),
    /// Unsigned integer.
    Unsigned(u64),
    /// Finite floating point number.
    Number(f64),
    /// Actual source FName or FString.
    Text(String),
    /// Proven source reference, or explicit null.
    Object(Option<ObjectTarget>),
    /// Guid or known native bytes.
    Bytes(Vec<u8>),
    /// Named fields decoded against a verified struct schema.
    Fields(BTreeMap<String, Value>),
    /// Source array or set order.
    Array(Vec<Value>),
    /// Source map key/value pairs.
    Map(Vec<(Value, Value)>),
}

/// Proven named fields and the remaining native byte boundary.
#[derive(Clone, Debug, Serialize)]
pub struct Decoded {
    /// Actual property names, never names inferred from imported files.
    pub fields: BTreeMap<String, Value>,
    /// First native byte after properties and UObject's optional GUID.
    pub native_offset: usize,
}

/// Decodes one cooked unversioned UObject export with an explicitly supplied
/// class schema. All selected fields must be known, including zero masks.
/// The result does not claim that remaining native data has been decoded.
pub fn decode(
    zen: &ZenPackage,
    package: &[u8],
    export: usize,
    class: &str,
    schemas: &Schemas,
) -> Result<Decoded, String> {
    decode_at(zen, package, export, class, schemas, 0)
}

fn decode_at(
    zen: &ZenPackage,
    package: &[u8],
    export: usize,
    class: &str,
    schemas: &Schemas,
    properties_offset: usize,
) -> Result<Decoded, String> {
    let bytes = zen
        .export_payload(package, export)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 8 << 20 {
        return Err("binding export exceeds byte budget".into());
    }
    let flags = package
        .get(0x10..0x14)
        .ok_or("binding package flags truncated")?;
    if u32::from_le_bytes(flags.try_into().unwrap()) & 0x2000 == 0 {
        return Err("binding decoder requires unversioned properties; tagged properties need a separate schema reader".into());
    }
    let imports = crate::dependencies::imported_names(package).map_err(|e| e.to_string())?;
    let mut r = Reader::new(bytes);
    r.take(properties_offset)?;
    let mut budget = MAX_VALUES;
    let fields = read_fields(&mut r, zen, &imports, schemas, class, 0, &mut budget)?;
    match r.u32()? {
        0 => {}
        1 => {
            r.take(16)?;
        }
        _ => return Err("binding UObject GUID flag is not a serialized boolean".into()),
    }
    Ok(Decoded {
        fields,
        native_offset: r.pos,
    })
}

/// Decoded Blam tag wrapper references, distinct from the tag's game-format
/// bulk data. A model wrapper alone need not name its owning actor class.
#[derive(Clone, Debug, Serialize)]
pub struct TagWrapper {
    /// Explicit AssetReference class, if serialized; never chosen by filename.
    pub asset_reference: Option<ObjectTarget>,
    /// Explicit DefaultAssetReference, retained separately from AssetReference.
    pub default_asset_reference: Option<ObjectTarget>,
    /// Declared CookedAssetsReferencedByTag, in their source serialization order.
    pub cooked_assets: Vec<ObjectTarget>,
    /// ModelRegionStringTable, when this wrapper declares one.
    pub model_region_string_table: Option<ObjectTarget>,
    /// Model's ObjectTagDataAsset, if explicitly serialized.
    pub object_tag: Option<ObjectTarget>,
    /// Full decoded fields including source RuntimeVariants.
    pub decoded: Decoded,
}

/// A model variant's declared region-to-permutation selection.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ModelVariant {
    /// Actual RuntimeVariants[].VariantName.
    pub name: String,
    /// Actual RuntimeVariants[].Permutations FName map.
    pub permutations: BTreeMap<String, String>,
}
/// Reads source model variants from their reflected fields. No ordinal
/// correspondence between hlmt, region tables or Blueprint maps is assumed.
pub fn wrapper_model_variants(wrapper: &TagWrapper) -> Result<Vec<ModelVariant>, String> {
    let Some(value) = wrapper.decoded.fields.get("RuntimeVariants") else {
        return Err(
            "source model wrapper omits RuntimeVariants; default selection is unresolved".into(),
        );
    };
    let Value::Array(values) = value else {
        return Err("source RuntimeVariants is not a typed array".into());
    };
    let mut variants = Vec::new();
    let mut names = BTreeSet::new();
    for value in values {
        let Value::Fields(fields) = value else {
            return Err("source model variant is not a typed struct".into());
        };
        let Some(Value::Text(name)) = fields.get("VariantName") else {
            return Err("source model variant lacks declared VariantName".into());
        };
        if !names.insert(name.to_ascii_lowercase()) {
            return Err(format!("ambiguous source model variant {name}"));
        }
        let Some(Value::Map(entries)) = fields.get("Permutations") else {
            return Err("source model variant lacks its typed Permutations map".into());
        };
        let mut permutations = BTreeMap::new();
        let mut regions = BTreeSet::new();
        for (region, permutation) in entries {
            let (Value::Text(region), Value::Text(permutation)) = (region, permutation) else {
                return Err(
                    "source model variant region/permutation is not a pair of FNames".into(),
                );
            };
            if !regions.insert(region.to_ascii_lowercase()) {
                return Err(format!("ambiguous source model region {region}"));
            }
            permutations.insert(region.clone(), permutation.clone());
        }
        variants.push(ModelVariant {
            name: name.clone(),
            permutations,
        });
    }
    Ok(variants)
}

/// Selects a declared source model variant by name, never by row number.
pub fn wrapper_model_variant(wrapper: &TagWrapper, name: &str) -> Result<ModelVariant, String> {
    wrapper_model_variants(wrapper)?
        .into_iter()
        .find(|variant| variant.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("source model has no declared variant {name}"))
}

/// Decodes the BlamTagDataAssetBase wrapper contract: four zero prefix bytes,
/// schema-defined properties and UObject GUID. The class name must come from
/// the export's global script identity. Only reflected wrapper field names
/// establish actor/model relationships; imported-package ordering does not.
pub fn tag_wrapper(
    zen: &ZenPackage,
    package: &[u8],
    export: usize,
    class: &str,
    schemas: &Schemas,
) -> Result<TagWrapper, String> {
    let schema = schemas
        .get(class)
        .ok_or_else(|| format!("missing cooked wrapper schema {class}"))?;
    let declares = |name| schema.fields.values().any(|property| property.name == name);
    if !declares("CookedAssetsReferencedByTag") || !declares("BinaryBlobSize") {
        return Err(
            "selected class does not declare the reflected Blam tag wrapper contract".into(),
        );
    }
    let bytes = zen
        .export_payload(package, export)
        .map_err(|why| why.to_string())?;
    if bytes.get(..4) != Some(&[0; 4]) {
        return Err("unsupported Blam tag wrapper prefix".into());
    }
    let decoded = decode_at(zen, package, export, class, schemas, 4)?;
    let object = |name| match decoded.fields.get(name) {
        None => Ok(None),
        Some(Value::Object(target)) => Ok(target.clone()),
        _ => Err(format!(
            "source wrapper {name} is not a typed object reference"
        )),
    };
    let asset_reference = object("AssetReference")?;
    let default_asset_reference = object("DefaultAssetReference")?;
    let model_region_string_table = object("ModelRegionStringTable")?;
    let object_tag = object("ObjectTagDataAsset")?;
    let mut cooked_assets = Vec::new();
    if let Some(value) = decoded.fields.get("CookedAssetsReferencedByTag") {
        let Value::Array(values) = value else {
            return Err("wrapper CookedAssetsReferencedByTag is not a typed array".into());
        };
        for value in values {
            match value {
                Value::Object(Some(target)) => cooked_assets.push(target.clone()),
                Value::Object(None) => {}
                _ => {
                    return Err(
                        "wrapper CookedAssetsReferencedByTag contains an untyped reference".into(),
                    );
                }
            }
        }
    }
    Ok(TagWrapper {
        asset_reference,
        default_asset_reference,
        cooked_assets,
        model_region_string_table,
        object_tag,
        decoded,
    })
}

fn read_fields(
    r: &mut Reader<'_>,
    zen: &ZenPackage,
    imports: &[String],
    schemas: &Schemas,
    name: &str,
    depth: usize,
    budget: &mut usize,
) -> Result<BTreeMap<String, Value>, String> {
    if depth > MAX_DEPTH {
        return Err("binding struct nesting exceeds limit".into());
    }
    let h = header(r)?;
    let schema = schemas.get(name).ok_or_else(|| {
        format!(
            "missing cooked schema {name}; serialized property indices {:?}",
            h.fields.iter().map(|f| f.index).collect::<Vec<_>>()
        )
    })?;
    let mut values = BTreeMap::new();
    for field in h.fields {
        let property = schema.fields.get(&field.index).ok_or_else(|| {
            format!(
                "missing cooked schema field {name}#{}; refusing to guess its byte width",
                field.index
            )
        })?;
        let value = read_value(
            r,
            zen,
            imports,
            schemas,
            &property.kind,
            field.zero,
            depth + 1,
            budget,
        )
        .map_err(|why| format!("{name}.{}: {why}", property.name))?;
        if values.insert(property.name.clone(), value).is_some() {
            return Err(format!(
                "schema {name} maps multiple indices to {}",
                property.name
            ));
        }
    }
    Ok(values)
}

fn read_value(
    r: &mut Reader<'_>,
    zen: &ZenPackage,
    imports: &[String],
    schemas: &Schemas,
    kind: &PropertyType,
    zero: bool,
    depth: usize,
    budget: &mut usize,
) -> Result<Value, String> {
    if depth > MAX_DEPTH || *budget == 0 {
        return Err("binding value budget exceeded".into());
    }
    *budget -= 1;
    if zero {
        return Ok(match kind {
            PropertyType::Bool => Value::Bool(false),
            PropertyType::Byte | PropertyType::U16 | PropertyType::U32 | PropertyType::U64 => {
                Value::Unsigned(0)
            }
            PropertyType::I8 | PropertyType::I16 | PropertyType::I32 | PropertyType::I64 => {
                Value::Signed(0)
            }
            PropertyType::Float | PropertyType::Double => Value::Number(0.0),
            PropertyType::Name => Value::Text("None".into()),
            PropertyType::String => Value::Text(String::new()),
            PropertyType::Object | PropertyType::SoftObject => Value::Object(None),
            PropertyType::Array(_) | PropertyType::Set(_) => Value::Array(Vec::new()),
            PropertyType::Map(_, _) => Value::Map(Vec::new()),
            PropertyType::Guid => Value::Bytes(vec![0; 16]),
            PropertyType::NativeBytes(_)
            | PropertyType::Struct(_)
            | PropertyType::Transform { .. }
            | PropertyType::Quaternion { .. } => Value::Zero,
            PropertyType::Vector { components, .. } => {
                Value::Array(vec![Value::Number(0.0); usize::from(*components)])
            }
        });
    }
    Ok(match kind {
        PropertyType::Bool => Value::Bool(match r.take(1)?[0] {
            0 => false,
            1 => true,
            _ => return Err("invalid binding property bool".into()),
        }),
        PropertyType::Byte => Value::Unsigned(u64::from(r.take(1)?[0])),
        PropertyType::I8 => Value::Signed(i64::from(r.take(1)?[0] as i8)),
        PropertyType::I16 => Value::Signed(i64::from(i16::from_le_bytes(
            r.take(2)?.try_into().unwrap(),
        ))),
        PropertyType::U16 => Value::Unsigned(u64::from(u16::from_le_bytes(
            r.take(2)?.try_into().unwrap(),
        ))),
        PropertyType::I32 => Value::Signed(i64::from(r.u32()? as i32)),
        PropertyType::U32 => Value::Unsigned(u64::from(r.u32()?)),
        PropertyType::I64 => Value::Signed(r.u64()? as i64),
        PropertyType::U64 => Value::Unsigned(r.u64()?),
        PropertyType::Float => Value::Number(finite(f64::from(f32::from_bits(r.u32()?)))?),
        PropertyType::Double => Value::Number(finite(f64::from_bits(r.u64()?))?),
        PropertyType::Name => {
            let index = r.u32()? as usize;
            let number = r.u32()?;
            let base = zen
                .names
                .get(index)
                .ok_or("binding FName index out of range")?;
            Value::Text(if number == 0 {
                base.clone()
            } else {
                format!("{base}_{}", number - 1)
            })
        }
        PropertyType::String => Value::Text(r.string()?),
        PropertyType::Object => Value::Object(resolve_object(zen, imports, r.u32()? as i32)?),
        PropertyType::SoftObject => {
            let package = r.name(zen)?;
            let asset = r.name(zen)?;
            let sub_path = r.string()?;
            if package == "None" && asset == "None" && sub_path.is_empty() {
                Value::Object(None)
            } else {
                if !package.starts_with('/') || asset == "None" {
                    return Err("invalid UE5 soft object package/asset path".into());
                }
                Value::Object(Some(ObjectTarget::Soft {
                    package,
                    asset,
                    sub_path,
                }))
            }
        }
        PropertyType::Guid => Value::Bytes(r.take(16)?.to_vec()),
        PropertyType::NativeBytes(n) => Value::Bytes(r.take(*n)?.to_vec()),
        PropertyType::Vector { double, components } => {
            if !(1..=4).contains(components) {
                return Err("unsupported native vector dimension".into());
            }
            Value::Array(
                read_reals(r, *double, usize::from(*components))?
                    .into_iter()
                    .map(Value::Number)
                    .collect(),
            )
        }
        PropertyType::Quaternion { double } => {
            let values = read_reals(r, *double, 4)?;
            let norm: f64 = values.iter().map(|n| n * n).sum();
            if !(0.98..=1.02).contains(&norm) {
                return Err("source quaternion is not normalized".into());
            }
            Value::Array(values.into_iter().map(Value::Number).collect())
        }
        PropertyType::Transform { double } => {
            let mut values = Vec::new();
            for _ in 0..10 {
                values.push(finite(if *double {
                    f64::from_bits(r.u64()?)
                } else {
                    f64::from(f32::from_bits(r.u32()?))
                })?);
            }
            let norm: f64 = values[..4].iter().map(|n| n * n).sum();
            if !(0.98..=1.02).contains(&norm) {
                return Err("source transform quaternion is not normalized".into());
            }
            let array = |range: std::ops::Range<usize>| {
                Value::Array(values[range].iter().map(|n| Value::Number(*n)).collect())
            };
            Value::Fields(BTreeMap::from([
                ("Rotation".into(), array(0..4)),
                ("Translation".into(), array(4..7)),
                ("Scale3D".into(), array(7..10)),
            ]))
        }
        PropertyType::Struct(name) => Value::Fields(read_fields(
            r,
            zen,
            imports,
            schemas,
            name,
            depth + 1,
            budget,
        )?),
        PropertyType::Array(inner) | PropertyType::Set(inner) => {
            if matches!(kind, PropertyType::Set(_)) {
                for _ in 0..r.count()? {
                    read_value(r, zen, imports, schemas, inner, false, depth + 1, budget)?;
                }
            }
            let count = r.count()?;
            let mut values = Vec::new();
            for _ in 0..count {
                values.push(read_value(
                    r,
                    zen,
                    imports,
                    schemas,
                    inner,
                    false,
                    depth + 1,
                    budget,
                )?);
            }
            Value::Array(values)
        }
        PropertyType::Map(key, value) => {
            for _ in 0..r.count()? {
                read_value(r, zen, imports, schemas, key, false, depth + 1, budget)?;
            }
            let count = r.count()?;
            let mut values = Vec::new();
            for _ in 0..count {
                let key = read_value(r, zen, imports, schemas, key, false, depth + 1, budget)?;
                let value = read_value(r, zen, imports, schemas, value, false, depth + 1, budget)?;
                values.push((key, value));
            }
            Value::Map(values)
        }
    })
}

/// One typed object reference and its actual named property path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ReferenceBinding {
    /// Actual reflected property names, plus source array/map indices.
    pub path: String,
    /// Exact source object identity.
    pub target: ObjectTarget,
}
/// Collects declared object bindings without assigning a shader/variant role
/// from the object filename or guessing collection correspondence by index.
pub fn references(fields: &BTreeMap<String, Value>) -> Vec<ReferenceBinding> {
    fn walk(path: String, value: &Value, out: &mut Vec<ReferenceBinding>) {
        match value {
            Value::Object(Some(target)) => out.push(ReferenceBinding {
                path,
                target: target.clone(),
            }),
            Value::Fields(fields) => {
                for (name, value) in fields {
                    walk(format!("{path}.{name}"), value, out);
                }
            }
            Value::Array(values) => {
                for (i, value) in values.iter().enumerate() {
                    walk(format!("{path}[{i}]"), value, out);
                }
            }
            Value::Map(values) => {
                for (i, (key, value)) in values.iter().enumerate() {
                    walk(format!("{path}[{i}].key"), key, out);
                    walk(format!("{path}[{i}].value"), value, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for (name, value) in fields {
        walk(name.clone(), value, &mut out);
    }
    out
}

/// A material parameter's complete identity. Layer/blend parameters with the
/// same name do not overwrite a global parameter or one another.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct ParameterIdentity {
    /// Actual ParameterInfo.Name.
    pub name: String,
    /// Source EMaterialParameterAssociation (0 layer, 1 blend, 2 global).
    pub association: u8,
    /// Source layer/blend index, including INDEX_NONE (-1).
    pub index: i32,
}
/// One declared material instance texture override, without a guessed shader role.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct TextureBinding {
    /// Complete source parameter identity.
    pub parameter: ParameterIdentity,
    /// Explicit source object, or an explicitly serialized null override.
    pub texture: Option<ObjectTarget>,
}

/// Reads named TextureParameterValues from already schema-decoded material
/// properties. Parent inheritance and shader interpretation remain explicit
/// caller responsibilities. Duplicate complete parameter identities refuse.
pub fn material_textures(fields: &BTreeMap<String, Value>) -> Result<Vec<TextureBinding>, String> {
    let Some(value) = fields.get("TextureParameterValues") else {
        return Ok(Vec::new());
    };
    let Value::Array(values) = value else {
        return Err("TextureParameterValues is not a typed source array".into());
    };
    let mut bindings = Vec::new();
    let mut seen = BTreeSet::new();
    for value in values {
        let Value::Fields(entry) = value else {
            return Err("texture parameter entry is not a typed source struct".into());
        };
        let Some(Value::Fields(info)) = entry.get("ParameterInfo") else {
            return Err("texture parameter lacks typed ParameterInfo".into());
        };
        let Some(Value::Text(name)) = info.get("Name") else {
            return Err("texture parameter lacks ParameterInfo.Name".into());
        };
        let integer = |name| match info.get(name) {
            Some(Value::Signed(n)) => Some(*n),
            Some(Value::Unsigned(n)) => i64::try_from(*n).ok(),
            _ => None,
        };
        let association = integer("Association")
            .filter(|n| (0..=2).contains(n))
            .ok_or("texture parameter association is absent or invalid")?
            as u8;
        let index = integer("Index")
            .and_then(|n| i32::try_from(n).ok())
            .ok_or("texture parameter index is absent or invalid")?;
        let parameter = ParameterIdentity {
            name: name.clone(),
            association,
            index,
        };
        if !seen.insert((name.to_ascii_lowercase(), association, index)) {
            return Err("duplicate source texture parameter identity".into());
        }
        let Some(Value::Object(texture)) = entry.get("ParameterValue") else {
            return Err("texture parameter lacks a typed ParameterValue reference".into());
        };
        bindings.push(TextureBinding {
            parameter,
            texture: texture.clone(),
        });
    }
    Ok(bindings)
}

/// Selects an exact declared FName key in a schema-decoded source map.
/// Duplicate case-insensitive identities refuse; no collection index or
/// asset basename determines the chosen variant/permutation.
pub fn named_map_entry<'a>(map: &'a Value, name: &str) -> Result<&'a Value, String> {
    let Value::Map(entries) = map else {
        return Err("variant selection requires a typed source map".into());
    };
    let mut selected = None;
    for (key, value) in entries {
        let Value::Text(key) = key else {
            return Err("variant map key is not a source FName".into());
        };
        if key.eq_ignore_ascii_case(name) && selected.replace(value).is_some() {
            return Err(format!("ambiguous declared source identity {name}"));
        }
    }
    selected.ok_or_else(|| format!("source map has no declared identity {name}"))
}

/// A declared source component kind; both collections are part of the visual
/// selection and must not be collapsed into a single guessed skeletal mesh.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum ComponentKind {
    /// Source SkeletalMeshes entry.
    Skeletal,
    /// Source StaticMeshes attachment entry.
    Static,
}
/// A material override bound by its declared slot name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MaterialOverride {
    /// Actual MaterialSlotName, matched against native mesh slot metadata.
    pub slot: String,
    /// Actual OverrideMaterial reference, including explicit null.
    pub material: Option<ObjectTarget>,
}
/// One selected source component. Remaining source fields are retained for
/// transform, parent bone, tags and component-class validation by the caller.
#[derive(Clone, Debug, Serialize)]
pub struct ComponentBinding {
    /// Original component collection kind.
    pub kind: ComponentKind,
    /// Exact declared source mesh asset, usually a UE soft object path.
    pub asset: ObjectTarget,
    /// Overrides keyed by source slot identity, never by collection index.
    pub materials: Vec<MaterialOverride>,
    /// Complete decoded source struct, including unconsumed behavior metadata.
    pub fields: BTreeMap<String, Value>,
}
/// Components proven for a caller-supplied source region/permutation pair.
#[derive(Clone, Debug, Serialize)]
pub struct RuntimeSelection {
    /// Declared source region identity requested by the caller.
    pub region: String,
    /// Declared source permutation identity requested by the caller.
    pub permutation: String,
    /// All selected skeletal and static component entries.
    pub components: Vec<ComponentBinding>,
    /// Omitted arrays whose constructor/template defaults remain unresolved.
    /// An empty component list with omissions is not proof of no visuals.
    pub omitted_arrays: Vec<String>,
}

/// Selects actual Blam runtime component properties by the source model's
/// named region/permutation pair. The caller supplies that pair from the
/// source hlmt; this function never substitutes a literal "default" skin.
pub fn runtime_components(
    fields: &BTreeMap<String, Value>,
    region: &str,
    permutation: &str,
) -> Result<RuntimeSelection, String> {
    let regions = fields
        .get("RuntimeRegions")
        .ok_or("source component has no decoded RuntimeRegions")?;
    let region_value = named_map_entry(regions, region)?;
    let Value::Fields(region_fields) = region_value else {
        return Err("source runtime region is not a typed struct".into());
    };
    let permutations = region_fields
        .get("Permutations")
        .ok_or("source runtime region has no decoded Permutations")?;
    let selected = named_map_entry(permutations, permutation)?;
    let Value::Fields(selected) = selected else {
        return Err("source runtime permutation is not a typed struct".into());
    };
    let mut result = RuntimeSelection {
        region: region.into(),
        permutation: permutation.into(),
        components: Vec::new(),
        omitted_arrays: Vec::new(),
    };
    for (name, kind) in [
        ("SkeletalMeshes", ComponentKind::Skeletal),
        ("StaticMeshes", ComponentKind::Static),
    ] {
        let Some(value) = selected.get(name) else {
            result.omitted_arrays.push(name.into());
            continue;
        };
        let Value::Array(values) = value else {
            return Err(format!("source {name} is not a typed array"));
        };
        for value in values {
            let Value::Fields(component) = value else {
                return Err(format!("source {name} entry is not a typed struct"));
            };
            let Some(Value::Object(Some(asset))) = component.get("Asset") else {
                return Err(format!("source {name} entry has no explicit mesh Asset"));
            };
            let mut materials = Vec::new();
            if let Some(value) = component.get("MaterialOverrides") {
                let Value::Array(overrides) = value else {
                    return Err("source MaterialOverrides is not a typed array".into());
                };
                let mut slots = BTreeSet::new();
                for value in overrides {
                    let Value::Fields(item) = value else {
                        return Err("source material override is not a typed struct".into());
                    };
                    let Some(Value::Text(slot)) = item.get("MaterialSlotName") else {
                        return Err("source override lacks declared MaterialSlotName".into());
                    };
                    if !slots.insert(slot.to_ascii_lowercase()) {
                        return Err(format!("ambiguous material override slot {slot}"));
                    }
                    let Some(Value::Object(material)) = item.get("OverrideMaterial") else {
                        return Err("source override lacks typed OverrideMaterial".into());
                    };
                    materials.push(MaterialOverride {
                        slot: slot.clone(),
                        material: material.clone(),
                    });
                }
            }
            result.components.push(ComponentBinding {
                kind,
                asset: asset.clone(),
                materials,
                fields: component.clone(),
            });
        }
    }
    Ok(result)
}

/// UV interpretation must come from the source mesh/material binding, not
/// merely from a texture's dimensions or number of virtual-texture blocks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UvSpace {
    /// Already normalized across the complete source atlas.
    Atlas,
    /// One UV unit per source UDIM tile; divide by the source block grid.
    Udim,
}
/// Converts proven source UV coordinates to a retained row-major atlas.
/// No wrapping, clamping, vertical flip or tile selection is inferred.
pub fn atlas_uv(uv: [f32; 2], blocks: [u32; 2], space: UvSpace) -> Result<[f32; 2], String> {
    if uv.iter().any(|v| !v.is_finite()) || blocks.contains(&0) || blocks.iter().any(|n| *n > 65536)
    {
        return Err("invalid source atlas UV or block grid".into());
    }
    Ok(match space {
        UvSpace::Atlas => uv,
        UvSpace::Udim => [uv[0] / blocks[0] as f32, uv[1] / blocks[1] as f32],
    })
}

fn finite(n: f64) -> Result<f64, String> {
    if n.is_finite() {
        Ok(n)
    } else {
        Err("non-finite binding number".into())
    }
}
fn read_reals(r: &mut Reader<'_>, double: bool, count: usize) -> Result<Vec<f64>, String> {
    (0..count)
        .map(|_| {
            finite(if double {
                f64::from_bits(r.u64()?)
            } else {
                f64::from(f32::from_bits(r.u32()?))
            })
        })
        .collect()
}
fn header(r: &mut Reader<'_>) -> Result<UnversionedHeader, String> {
    let mut fields = Vec::new();
    let mut mask_fields = Vec::new();
    let mut index = 0u32;
    let mut fragments = 0;
    loop {
        fragments += 1;
        if fragments > MAX_FIELDS {
            return Err("binding property fragment limit exceeded".into());
        }
        let fragment = u16::from_le_bytes(r.take(2)?.try_into().unwrap());
        index = index
            .checked_add(u32::from(fragment & 0x7f))
            .ok_or("binding property index overflow")?;
        for _ in 0..fragment >> 9 {
            if fields.len() >= MAX_FIELDS || index >= MAX_FIELDS as u32 {
                return Err("binding property field limit exceeded".into());
            }
            if fragment & 0x80 != 0 {
                mask_fields.push(fields.len());
            }
            fields.push(SerializedField { index, zero: false });
            index += 1;
        }
        if fragment & 0x100 != 0 {
            break;
        }
    }
    let bits = mask_fields.len();
    let bytes = match bits {
        0 => 0,
        1..=8 => 1,
        9..=16 => 2,
        _ => bits.div_ceil(32) * 4,
    };
    let mask = r.take(bytes)?;
    for (bit, field) in mask_fields.into_iter().enumerate() {
        fields[field].zero = mask[bit / 8] >> (bit % 8) & 1 != 0;
    }
    Ok(UnversionedHeader {
        fields,
        values_offset: r.pos,
    })
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}
impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, pos: 0 }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .pos
            .checked_add(n)
            .ok_or("binding byte range overflow")?;
        let b = self
            .bytes
            .get(self.pos..end)
            .ok_or("binding property payload truncated")?;
        self.pos = end;
        Ok(b)
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn count(&mut self) -> Result<usize, String> {
        let n = self.u32()? as usize;
        if n > MAX_VALUES {
            return Err("binding collection exceeds value budget".into());
        }
        Ok(n)
    }
    fn string(&mut self) -> Result<String, String> {
        let n = self.u32()? as i32;
        if n == 0 {
            return Ok(String::new());
        }
        let len = n.unsigned_abs() as usize;
        if len > MAX_VALUES {
            return Err("binding string exceeds byte budget".into());
        }
        if n > 0 {
            let b = self.take(len)?;
            if b.last() != Some(&0) {
                return Err("binding string lacks NUL terminator".into());
            }
            String::from_utf8(b[..len - 1].to_vec())
                .map_err(|_| "binding string is not UTF-8".into())
        } else {
            let b = self.take(len * 2)?;
            if b[b.len() - 2..] != [0, 0] {
                return Err("binding wide string lacks NUL terminator".into());
            }
            let words: Vec<_> = b[..b.len() - 2]
                .chunks_exact(2)
                .map(|p| u16::from_le_bytes(p.try_into().unwrap()))
                .collect();
            String::from_utf16(&words).map_err(|_| "binding string is not UTF-16".into())
        }
    }
    fn name(&mut self, zen: &ZenPackage) -> Result<String, String> {
        let index = self.u32()? as usize;
        let number = self.u32()?;
        let base = zen
            .names
            .get(index)
            .ok_or("binding FName index out of range")?;
        Ok(if number == 0 {
            base.clone()
        } else {
            format!("{base}_{}", number - 1)
        })
    }
}

#[cfg(test)]
#[path = "bindings_tests.rs"]
mod tests;
