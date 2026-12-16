//! Declared Blueprint field schemas from cooked UClass exports.
//!
//! The class's own UObject properties use its recovered native schema. The
//! following UStruct serialization declares the super, child functions and
//! FField properties. This reader follows those records in order; it neither
//! searches a CDO for object-looking integers nor infers component variables
//! from exported names.
//!
//! Format reference: Marauder, MIT, Anastasios Antoniadis, commit
//! `58b385b63bd76f8353fa5aa28ac23e33635db2f0`, `engine/anim_structs.py`.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::{
    ObjectIndex, ObjectRef, ZenPackage,
    bindings::{self, ObjectTarget, Property, PropertyType, Schema, Schemas},
    script_objects::ScriptObjects,
};

const MAX_FIELDS: usize = 4096;
const MAX_DEPTH: usize = 32;
const MAX_SCRIPT: usize = 8 << 20;

/// A declared serialized field type, retaining external struct/enum identities.
#[derive(Clone, Debug, Serialize)]
pub enum Type {
    /// A supported value with a known cooked representation.
    Value(PropertyType),
    /// A reflected struct, resolved by exact source object identity.
    Struct(ObjectTarget),
    /// A byte or enum whose serialized integer representation is explicit.
    Enum {
        /// Exact enum export identity, if the source declares one.
        target: Option<ObjectTarget>,
        /// Serialized underlying type.
        underlying: Box<Type>,
    },
    /// A counted array.
    Array(Box<Type>),
    /// A counted set with removed elements.
    Set(Box<Type>),
    /// A counted map with removed keys.
    Map(Box<Type>, Box<Type>),
    /// Serialized metadata is readable, but the value decoder lacks this type.
    Unsupported(String),
}

/// One declared property; a fixed array occupies `array_dim` consecutive slots.
#[derive(Clone, Debug, Serialize)]
pub struct DeclaredProperty {
    /// Source reflected field name, not a component label inferred from a path.
    pub name: String,
    /// Number of fixed array elements in the schema.
    pub array_dim: u32,
    /// Native element size from FProperty metadata, not a cooked byte skip.
    pub element_size: u32,
    /// Source property flags, retained without pruning schema indices.
    pub flags: u64,
    /// Declared cooked representation.
    pub kind: Type,
}

/// Source schema of one generated class, before resolving its parent package.
#[derive(Clone, Debug, Serialize)]
pub struct BlueprintClass {
    /// Exact class export name, including its generated-class suffix.
    pub name: String,
    /// Explicit serialized superclass export or native script identity.
    pub parent: Option<ObjectTarget>,
    /// Local export carrying RF_ClassDefaultObject and this exact class identity.
    pub default_object: Option<ObjectTarget>,
    /// Source fields in declaration order.
    pub properties: Vec<DeclaredProperty>,
    /// Children are source function/property object references, not schema fields.
    pub children: Vec<ObjectTarget>,
    /// Serialized bytecode length; the bytecode itself is not executed.
    pub script_bytes: u32,
    /// Boundary after UStruct, before the remaining native UClass serialization.
    pub native_offset: usize,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    values: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let end = self
            .at
            .checked_add(n)
            .ok_or("Blueprint schema byte range overflow")?;
        let bytes = self
            .bytes
            .get(self.at..end)
            .ok_or("Blueprint schema is truncated")?;
        self.at = end;
        Ok(bytes)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn i32(&mut self) -> Result<i32, String> {
        Ok(self.u32()? as i32)
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn count(&mut self, limit: usize) -> Result<usize, String> {
        let n = self.i32()?;
        if n < 0 || n as usize > limit {
            return Err("Blueprint schema count exceeds limit".into());
        }
        Ok(n as usize)
    }
    fn name(&mut self, zen: &ZenPackage) -> Result<String, String> {
        let index = self.u32()?;
        let number = self.u32()?;
        if index & 0xc000_0000 != 0 {
            return Err("Blueprint field uses a non-package name batch".into());
        }
        let name = zen
            .names
            .get(index as usize)
            .ok_or("Blueprint field name index is out of range")?;
        if name.is_empty() || name.len() > 1024 {
            return Err("Blueprint field name exceeds limit".into());
        }
        Ok(if number == 0 {
            name.clone()
        } else {
            format!("{name}_{}", number - 1)
        })
    }
    fn object(
        &mut self,
        zen: &ZenPackage,
        imports: &[String],
    ) -> Result<Option<ObjectTarget>, String> {
        bindings::resolve_object(zen, imports, self.i32()?)
    }
    fn required_object(
        &mut self,
        zen: &ZenPackage,
        imports: &[String],
    ) -> Result<ObjectTarget, String> {
        self.object(zen, imports)?
            .ok_or_else(|| "Blueprint type references a null definition".into())
    }

    fn single(
        &mut self,
        zen: &ZenPackage,
        imports: &[String],
        depth: usize,
    ) -> Result<Option<DeclaredProperty>, String> {
        let kind = self.name(zen)?;
        if kind == "None" {
            return Ok(None);
        }
        self.field(zen, imports, &kind, depth).map(Some)
    }

    fn field(
        &mut self,
        zen: &ZenPackage,
        imports: &[String],
        typename: &str,
        depth: usize,
    ) -> Result<DeclaredProperty, String> {
        if depth > MAX_DEPTH || self.values >= MAX_FIELDS * 4 {
            return Err("Blueprint field tree exceeds budget".into());
        }
        self.values += 1;
        let name = self.name(zen)?;
        self.u32()?; // FField object flags
        let array_dim = self.count(MAX_FIELDS)? as u32;
        if array_dim == 0 {
            return Err("Blueprint field has zero fixed array dimension".into());
        }
        let element_size = self.count(1 << 20)? as u32;
        let flags = self.u64()?;
        self.u16()?; // replication index
        self.name(zen)?; // replication notification function
        let condition = self.u8()?;
        if condition > 32 {
            return Err("unsupported Blueprint replication condition".into());
        }
        let primitive = |kind| Type::Value(kind);
        let kind = match typename {
            "IntProperty" => primitive(PropertyType::I32),
            "UInt32Property" => primitive(PropertyType::U32),
            "Int64Property" => primitive(PropertyType::I64),
            "UInt64Property" => primitive(PropertyType::U64),
            "FloatProperty" => primitive(PropertyType::Float),
            "DoubleProperty" | "LargeWorldCoordinatesRealProperty" => {
                primitive(PropertyType::Double)
            }
            "NameProperty" => primitive(PropertyType::Name),
            "StrProperty" => primitive(PropertyType::String),
            "Int8Property" | "Int16Property" | "UInt16Property" | "TextProperty"
            | "Utf8StrProperty" | "AnsiStrProperty" => Type::Unsupported(typename.into()),
            "ObjectProperty" | "ObjectPtrProperty" | "WeakObjectProperty"
            | "LazyObjectProperty" | "InterfaceProperty" => {
                self.object(zen, imports)?;
                if matches!(typename, "ObjectProperty" | "ObjectPtrProperty") {
                    primitive(PropertyType::Object)
                } else {
                    Type::Unsupported(typename.into())
                }
            }
            "SoftObjectProperty" => {
                self.object(zen, imports)?;
                primitive(PropertyType::SoftObject)
            }
            "DelegateProperty"
            | "MulticastDelegateProperty"
            | "MulticastInlineDelegateProperty"
            | "MulticastSparseDelegateProperty" => {
                self.object(zen, imports)?;
                Type::Unsupported(typename.into())
            }
            "ClassProperty" | "ClassPtrProperty" => {
                self.object(zen, imports)?;
                self.object(zen, imports)?;
                primitive(PropertyType::Object)
            }
            "SoftClassProperty" => {
                self.object(zen, imports)?;
                self.object(zen, imports)?;
                primitive(PropertyType::SoftObject)
            }
            "BoolProperty" => {
                // FBoolProperty serialized fields: FieldSize, ByteOffset,
                // ByteMask, FieldMask, default value, native-bool flag.
                let fields = self.take(6)?;
                if fields[0] == 0
                    || fields[0] > 8
                    || fields[1] >= 8
                    || fields[4] > 1
                    || fields[5] > 1
                {
                    return Err("invalid Blueprint bool property metadata".into());
                }
                primitive(PropertyType::Bool)
            }
            "StructProperty" => Type::Struct(self.required_object(zen, imports)?),
            "ByteProperty" => Type::Enum {
                target: self.object(zen, imports)?,
                underlying: Box::new(primitive(PropertyType::Byte)),
            },
            "EnumProperty" => {
                let target = Some(self.required_object(zen, imports)?);
                let underlying = self
                    .single(zen, imports, depth + 1)?
                    .ok_or("Blueprint enum has no underlying property")?
                    .kind;
                Type::Enum {
                    target,
                    underlying: Box::new(underlying),
                }
            }
            "ArrayProperty" | "SetProperty" | "OptionalProperty" => {
                let inner = self
                    .single(zen, imports, depth + 1)?
                    .ok_or("Blueprint container has no inner property")?
                    .kind;
                match typename {
                    "ArrayProperty" => Type::Array(Box::new(inner)),
                    "SetProperty" => Type::Set(Box::new(inner)),
                    _ => Type::Unsupported("OptionalProperty".into()),
                }
            }
            "MapProperty" => {
                let key = self
                    .single(zen, imports, depth + 1)?
                    .ok_or("Blueprint map has no key property")?
                    .kind;
                let value = self
                    .single(zen, imports, depth + 1)?
                    .ok_or("Blueprint map has no value property")?
                    .kind;
                Type::Map(Box::new(key), Box::new(value))
            }
            "FieldPathProperty" => {
                self.name(zen)?;
                Type::Unsupported(typename.into())
            }
            _ => {
                return Err(format!(
                    "unsupported cooked Blueprint field metadata {typename:?}"
                ));
            }
        };
        Ok(DeclaredProperty {
            name,
            array_dim,
            element_size,
            flags,
            kind,
        })
    }
}

fn object_index(
    zen: &ZenPackage,
    imports: &[String],
    index: ObjectIndex,
) -> Result<Option<ObjectTarget>, String> {
    Ok(Some(match index.resolve() {
        ObjectRef::Null => return Ok(None),
        ObjectRef::Export(i) => ObjectTarget::Export {
            index: i as usize,
            name: zen
                .exports
                .get(i as usize)
                .ok_or("Blueprint superclass export is out of range")?
                .name
                .clone(),
        },
        ObjectRef::ScriptImport(_) => ObjectTarget::Script { raw: index.raw },
        ObjectRef::PackageImport {
            package,
            export_hash,
        } => ObjectTarget::Package {
            package: imports
                .get(package as usize)
                .ok_or("Blueprint superclass package is out of range")?
                .clone(),
            public_export_hash: *zen
                .export_hashes
                .get(export_hash as usize)
                .ok_or("Blueprint superclass hash is out of range")?,
        },
    }))
}

/// Read a generated class through its declared native class schema. The
/// loader's script identities establish which native class serializer applies.
pub fn read(
    zen: &ZenPackage,
    package: &[u8],
    export: usize,
    scripts: &ScriptObjects,
    schemas: &Schemas,
) -> Result<BlueprintClass, String> {
    let entry = zen
        .exports
        .get(export)
        .ok_or("Blueprint class export is out of range")?;
    let class = scripts.class_path(entry.class)?;
    let class = class
        .rsplit('.')
        .next()
        .ok_or("Blueprint native class has no short name")?;
    if !matches!(
        class,
        "BlueprintGeneratedClass" | "WidgetBlueprintGeneratedClass" | "AnimBlueprintGeneratedClass"
    ) {
        return Err(format!(
            "export is {class}, not a supported generated class"
        ));
    }
    let decoded = bindings::decode(zen, package, export, class, schemas)?;
    read_native(zen, package, export, decoded.native_offset)
}

/// Parse UStruct fields at an already-proven native boundary. `native_offset`
/// comes from typed UObject decoding, never from searching for plausible bytes.
pub fn read_native(
    zen: &ZenPackage,
    package: &[u8],
    export: usize,
    native_offset: usize,
) -> Result<BlueprintClass, String> {
    let entry = zen
        .exports
        .get(export)
        .ok_or("Blueprint class export is out of range")?;
    let bytes = zen
        .export_payload(package, export)
        .map_err(|e| e.to_string())?;
    if bytes.len() > MAX_SCRIPT {
        return Err("Blueprint class export exceeds byte budget".into());
    }
    let imports = crate::dependencies::imported_names(package).map_err(|e| e.to_string())?;
    let mut r = Reader {
        bytes,
        at: 0,
        values: 0,
    };
    r.take(native_offset)?;
    let parent = r.object(zen, &imports)?;
    let declared_parent = object_index(zen, &imports, entry.super_)?;
    if declared_parent.is_some() && parent != declared_parent {
        return Err("Blueprint serialized superclass disagrees with export metadata".into());
    }
    let count = r.count(MAX_FIELDS)?;
    let mut children = Vec::with_capacity(count);
    for _ in 0..count {
        children.push(r.required_object(zen, &imports)?);
    }
    let count = r.count(MAX_FIELDS)?;
    let mut properties = Vec::with_capacity(count);
    let mut slots = 0usize;
    let mut seen = BTreeSet::new();
    for _ in 0..count {
        let property = r
            .single(zen, &imports, 0)?
            .ok_or("null Blueprint declared field")?;
        if !seen.insert(property.name.to_ascii_lowercase()) {
            return Err("Blueprint has duplicate declared field names".into());
        }
        slots = slots
            .checked_add(property.array_dim as usize)
            .ok_or("Blueprint fixed array slots overflow")?;
        if slots > MAX_FIELDS {
            return Err("Blueprint declared slots exceed budget".into());
        }
        properties.push(property);
    }
    let script_bytes = r.count(MAX_SCRIPT)? as u32;
    let stored = r.count(MAX_SCRIPT)?;
    r.take(stored)?;
    // UStruct and UClass native tails are separate. Schema fields are fully
    // framed before script data; this reader does not claim the class tail.
    Ok(BlueprintClass {
        name: entry.name.clone(),
        parent,
        default_object: default_object(zen, package, export)?,
        properties,
        children,
        script_bytes,
        native_offset: r.at,
    })
}

/// Select the CDO by its exact class identity and RF_ClassDefaultObject flag.
/// No generated-name spelling is used to establish the default object.
pub fn default_object(
    zen: &ZenPackage,
    package: &[u8],
    class_export: usize,
) -> Result<Option<ObjectTarget>, String> {
    zen.exports
        .get(class_export)
        .ok_or("Blueprint class export is out of range")?;
    let start = u32::from_le_bytes(
        package
            .get(0x20..0x24)
            .ok_or("Blueprint export map is truncated")?
            .try_into()
            .unwrap(),
    ) as usize;
    let mut found = None;
    for (index, export) in zen.exports.iter().enumerate() {
        if export.class.resolve() != ObjectRef::Export(class_export as u32) {
            continue;
        }
        let at = start
            .checked_add(
                index
                    .checked_mul(72)
                    .ok_or("Blueprint export map offset overflow")?,
            )
            .and_then(|n| n.checked_add(64))
            .ok_or("Blueprint export map offset overflow")?;
        let flags = u32::from_le_bytes(
            package
                .get(at..at + 4)
                .ok_or("Blueprint export flags are truncated")?
                .try_into()
                .unwrap(),
        );
        if flags & 0x10 == 0 {
            continue;
        }
        if found
            .replace(ObjectTarget::Export {
                index,
                name: export.name.clone(),
            })
            .is_some()
        {
            return Err("Blueprint class has multiple flagged default objects".into());
        }
    }
    Ok(found)
}

/// Known own fields plus inherited schema, with unsupported own types left as
/// holes. A selected missing field is refused by the normal binding decoder.
/// `resolve_struct` must resolve the exact object reference to a native or
/// package-qualified schema name; matching a filename stem is insufficient.
pub fn schema(
    class: &BlueprintClass,
    parent: &Schema,
    resolve_struct: &impl Fn(&ObjectTarget) -> Result<String, String>,
) -> Result<Schema, String> {
    schema_with_native(class, parent, resolve_struct, &BTreeMap::new())
}

/// Compose generated fields using the same explicitly verified native struct
/// archive profile as the inherited reflected fields. A native Vector or
/// Quat is not an unversioned UObject-property struct.
pub fn schema_with_native(
    class: &BlueprintClass,
    parent: &Schema,
    resolve_struct: &impl Fn(&ObjectTarget) -> Result<String, String>,
    native: &BTreeMap<String, usize>,
) -> Result<Schema, String> {
    fn kind(
        value: &Type,
        resolve: &impl Fn(&ObjectTarget) -> Result<String, String>,
        native: &BTreeMap<String, usize>,
    ) -> Result<PropertyType, String> {
        Ok(match value {
            Type::Value(value) => value.clone(),
            Type::Struct(target) => bindings::struct_type(&resolve(target)?, native),
            Type::Enum { underlying, .. } => kind(underlying, resolve, native)?,
            Type::Array(inner) => PropertyType::Array(Box::new(kind(inner, resolve, native)?)),
            Type::Set(inner) => PropertyType::Set(Box::new(kind(inner, resolve, native)?)),
            Type::Map(key, value) => PropertyType::Map(
                Box::new(kind(key, resolve, native)?),
                Box::new(kind(value, resolve, native)?),
            ),
            Type::Unsupported(name) => {
                return Err(format!("unsupported Blueprint property {name}"));
            }
        })
    }
    let mut fields = BTreeMap::new();
    let mut offset = 0u32;
    for property in &class.properties {
        let value = kind(&property.kind, resolve_struct, native);
        for index in 0..property.array_dim {
            if let Ok(value) = &value {
                fields.insert(
                    offset + index,
                    Property {
                        name: if property.array_dim == 1 {
                            property.name.clone()
                        } else {
                            format!("{}[{index}]", property.name)
                        },
                        kind: value.clone(),
                    },
                );
            }
        }
        offset = offset
            .checked_add(property.array_dim)
            .ok_or("Blueprint slot offset overflow")?;
    }
    for (index, property) in &parent.fields {
        fields.insert(
            offset
                .checked_add(*index)
                .ok_or("Blueprint inherited slot overflow")?,
            property.clone(),
        );
    }
    Ok(Schema {
        name: class.name.clone(),
        fields,
    })
}

#[cfg(test)]
#[path = "blueprint_schema_tests.rs"]
mod tests;
