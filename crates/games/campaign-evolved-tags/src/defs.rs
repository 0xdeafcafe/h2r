//! Runtime tag definitions loaded from a caller-supplied JSON directory.

use std::{collections::BTreeMap, fs, path::Path};

use crate::Error;

/// The tag classes loaded from one directory.
#[derive(Clone, Debug)]
pub struct Definitions {
    classes: BTreeMap<String, Definition>,
    groups: BTreeMap<String, String>,
}

impl Definitions {
    /// Load the class JSON files in a definitions directory.
    pub fn load_dir(dir: &Path) -> Result<Self, Error> {
        let directory_error = |error| Error::Invalid(format!("{}: {error}", dir.display()));
        let mut paths = Vec::new();
        for entry in fs::read_dir(dir).map_err(directory_error)? {
            let path = entry.map_err(directory_error)?.path();
            if path.extension().is_some_and(|ext| ext == "json")
                && path.file_name().is_some_and(|name| name != "_meta.json")
            {
                paths.push(path);
            }
        }
        paths.sort();

        let mut classes = BTreeMap::new();
        let mut groups = BTreeMap::new();
        for path in paths {
            let json = fs::read_to_string(&path)
                .map_err(|error| Error::Invalid(format!("{}: {error}", path.display())))?;
            let def = Definition::from_json(&json)
                .map_err(|error| Error::Invalid(format!("{}: {error}", path.display())))?;
            if groups.insert(def.group.clone(), def.name.clone()).is_some() {
                return Err(Error::Invalid(format!(
                    "duplicate tag group {:?}",
                    def.group
                )));
            }
            if classes.insert(def.name.clone(), def).is_some() {
                return Err(Error::Invalid(format!(
                    "duplicate class in {}",
                    path.display()
                )));
            }
        }
        if classes.is_empty() {
            return Err(Error::Invalid(format!(
                "{}: no tag definitions found. Select the haloce_evolved schema JSON directory, not the game's Paks folder",
                dir.display()
            )));
        }
        Ok(Self { classes, groups })
    }

    /// Find a definition by class name or group code.
    pub fn get(&self, class_or_group: &str) -> Option<&Definition> {
        self.classes.get(class_or_group).or_else(|| {
            self.groups
                .get(class_or_group)
                .and_then(|name| self.classes.get(name))
        })
    }

    /// Visit each definition once, in class-name order.
    pub fn classes(&self) -> impl Iterator<Item = &Definition> {
        self.classes.values()
    }
}

/// A tag class and the named types its fields refer to.
#[derive(Clone, Debug)]
pub struct Definition {
    pub name: String,
    pub group: String,
    pub version: u32,
    root_block: String,
    blocks: BTreeMap<String, campaign_evolved_map::BlockDefinition>,
    structs: BTreeMap<String, StructDef>,
}

impl Definition {
    /// Load a single class definition from a JSON string.
    pub fn from_json(json: &str) -> Result<Self, Error> {
        let parsed = campaign_evolved_map::Definition::from_json(json)
            .map_err(|error| Error::Invalid(error.to_string()))?;
        let structs = parsed
            .structs
            .into_iter()
            .map(|(name, raw)| {
                let fields = raw
                    .fields
                    .into_iter()
                    .map(|field| {
                        let name = field
                            .name
                            .split(['#', ':', '*', '!', '^'])
                            .next()
                            .unwrap_or_default();
                        let definition = field.definition.as_str().unwrap_or_default().to_owned();
                        FieldDef {
                            name: name.to_owned(),
                            full_name: field.name,
                            ty: field.field_type,
                            definition,
                        }
                    })
                    .collect();
                let def = StructDef {
                    name: name.clone(),
                    size: raw.size,
                    fields,
                };
                (name, def)
            })
            .collect();

        Ok(Self {
            name: parsed.name,
            group: parsed.tag,
            version: parsed.version,
            root_block: parsed.block,
            blocks: parsed.blocks,
            structs,
        })
    }

    /// Resolve the tag's root structure.
    pub fn root_struct(&self) -> Option<&StructDef> {
        self.block_struct(&self.root_block)
    }

    /// Resolve the structure of a block's elements.
    pub fn block_struct(&self, block_name: &str) -> Option<&StructDef> {
        self.struct_def(&self.blocks.get(block_name)?.structure)
    }

    /// Resolve a named structure.
    pub fn struct_def(&self, name: &str) -> Option<&StructDef> {
        self.structs.get(name)
    }
}

/// A structure's in-memory size and fields in definition order.
#[derive(Clone, Debug)]
pub struct StructDef {
    pub name: String,
    pub size: usize,
    pub fields: Vec<FieldDef>,
}

/// A field in a structure definition.
#[derive(Clone, Debug)]
pub struct FieldDef {
    /// Field name with comment, unit and editor metadata suffixes removed.
    pub name: String,
    /// Original definition name.
    pub full_name: String,
    /// Definition field type.
    pub ty: String,
    /// String-valued definition, if supplied.
    pub definition: String,
}
