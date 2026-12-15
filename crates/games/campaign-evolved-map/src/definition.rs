//! Runtime descriptions of tag classes. The caller supplies the JSON files;
//! no game definitions are distributed with this crate.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use serde_json::Value;

/// A tag class description loaded from JSON.
#[derive(Debug, Clone, Deserialize)]
pub struct Definition {
    /// Class name.
    pub name: String,
    /// Four-character tag group.
    pub tag: String,
    /// Tag definition version.
    pub version: u32,
    /// Name of the root block.
    pub block: String,
    /// Named block definitions.
    pub blocks: BTreeMap<String, BlockDefinition>,
    /// Named structure definitions.
    pub structs: BTreeMap<String, StructDefinition>,
    /// Named inline array definitions.
    #[serde(default)]
    pub arrays: BTreeMap<String, ArrayDefinition>,
    /// Named enumerations and flag sets.
    #[serde(default)]
    pub enums_flags: BTreeMap<String, EnumDefinition>,
    /// Named variable-length data definitions.
    #[serde(default)]
    pub datas: BTreeMap<String, Value>,
}

/// A block's element type and maximum permitted count.
#[derive(Debug, Clone, Deserialize)]
pub struct BlockDefinition {
    /// Maximum element count.
    pub max_count: u32,
    /// Name of the element structure.
    #[serde(rename = "struct")]
    pub structure: String,
}

/// A structure's in-memory size and ordered fields.
#[derive(Debug, Clone, Deserialize)]
pub struct StructDefinition {
    /// Structure identifier, when present.
    #[serde(default)]
    pub guid: String,
    /// Structure size in bytes.
    pub size: usize,
    /// Ordered field descriptions.
    pub fields: Vec<FieldDefinition>,
}

/// One field in a structure.
#[derive(Debug, Clone, Deserialize)]
pub struct FieldDefinition {
    /// Wire field type name.
    #[serde(rename = "type")]
    pub field_type: String,
    /// Original field name, including any metadata suffix.
    #[serde(default, deserialize_with = "null_name")]
    pub name: String,
    /// Type-specific definition: a name, number, object, or null.
    #[serde(default)]
    pub definition: Value,
}

/// An inline array's element type and count.
#[derive(Debug, Clone, Deserialize)]
pub struct ArrayDefinition {
    /// Number of elements.
    pub count: usize,
    /// Name of the element structure.
    #[serde(rename = "struct")]
    pub structure: String,
}

/// Names of an enumeration's values or a flag set's bits.
#[derive(Debug, Clone, Deserialize)]
pub struct EnumDefinition {
    /// Names in numeric order.
    pub options: Vec<String>,
}

/// A definition could not be loaded or decoded.
#[derive(Debug, thiserror::Error)]
pub enum DefinitionError {
    /// A file or directory could not be read.
    #[error("definition I/O: {0}")]
    Io(#[from] std::io::Error),
    /// JSON did not match the definition schema.
    #[error("definition JSON: {0}")]
    Json(#[from] serde_json::Error),
    /// No definition for this group exists in the directory.
    #[error("no definition for tag group {0}")]
    NotFound(String),
    /// More than one file describes this group.
    #[error("multiple definitions for tag group {0}")]
    Duplicate(String),
}

impl Definition {
    /// Parse a single JSON class definition.
    pub fn from_json(json: &str) -> Result<Self, DefinitionError> {
        Ok(serde_json::from_str(json)?)
    }

    /// Find a class by its group code in a directory of JSON definitions.
    /// Files without a matching `tag` are ignored, including class indexes.
    pub fn load_for_group(dir: impl AsRef<Path>, group: &str) -> Result<Self, DefinitionError> {
        let mut found = None;
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            if entry.path().extension().and_then(|s| s.to_str()) != Some("json") {
                continue;
            }
            let bytes = std::fs::read(entry.path())?;
            let value: Value = serde_json::from_slice(&bytes)?;
            if value.get("tag").and_then(Value::as_str) != Some(group) {
                continue;
            }
            if found.is_some() {
                return Err(DefinitionError::Duplicate(group.to_owned()));
            }
            found = Some(serde_json::from_value(value)?);
        }
        found.ok_or_else(|| DefinitionError::NotFound(group.to_owned()))
    }

    /// Resolve the root structure named by the root block.
    pub fn root_struct(&self) -> Option<&StructDefinition> {
        self.structs.get(&self.blocks.get(&self.block)?.structure)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_small_definition_and_preserves_field_order() {
        let json = r#"{"name":"invented","tag":"test","version":1,"block":"root",
            "blocks":{"root":{"max_count":1,"struct":"record"}},
            "structs":{"record":{"size":4,"fields":[
                {"type":"short_integer","name":"first"},
                {"type":"pad","name":"padding","definition":2}]}}}"#;
        let def = Definition::from_json(json).unwrap();
        let root = def.root_struct().unwrap();
        assert_eq!(root.fields[0].name, "first");
        assert_eq!(root.fields[1].definition, 2);
    }
}

fn null_name<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}
