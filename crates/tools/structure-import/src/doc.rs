//! The package's record of an imported structure: `structure.yaml` beside
//! the `structure.glb` (or `structure.gltf`) it names, in `sources/<map>/`.

use serde::{Deserialize, Serialize};

use crate::{Error, Options, Result, Up};

/// The record's file name.
pub const FILE: &str = "structure.yaml";
/// The mesh the record names, as the package keeps it.
pub const MESH: &str = "structure.glb";
/// The mesh the record names when the package keeps a `.gltf` that stands
/// alone as it was imported (JSON, not a GLB).
pub const MESH_GLTF: &str = "structure.gltf";

fn default_mesh() -> String {
    MESH.to_owned()
}

fn default_max_picture() -> u32 {
    Options::default().max_picture
}

/// What `structure.yaml` holds: the mesh file beside it, where the user
/// imported it from, and the options the build takes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    /// The mesh, beside this file ([`MESH`]).
    #[serde(default = "default_mesh")]
    pub file: String,
    /// The path the user imported, for display.
    pub origin: String,
    /// Metres to the file's unit, when the user set one.
    #[serde(default)]
    pub scale: Option<f32>,
    /// The up axis, `y` or `z`, when the user set one.
    #[serde(default)]
    pub up: Option<String>,
    /// The largest side of a material's picture.
    #[serde(default = "default_max_picture")]
    pub max_picture: u32,
}

impl Document {
    /// The record of a structure imported from `origin` with `opts`.
    pub fn new(origin: &str, opts: &Options) -> Document {
        Document {
            file: MESH.to_owned(),
            origin: origin.to_owned(),
            scale: opts.scale,
            up: opts.up.map(|u| match u {
                Up::Y => "y".to_owned(),
                Up::Z => "z".to_owned(),
            }),
            max_picture: opts.max_picture,
        }
    }

    /// The build options the record holds; an `up` other than `y` or `z`
    /// is [`Error::Read`].
    pub fn options(&self) -> Result<Options> {
        let up = match self.up.as_deref() {
            None => None,
            Some("y") => Some(Up::Y),
            Some("z") => Some(Up::Z),
            Some(other) => {
                return Err(Error::Read(format!(
                    "{FILE}: up is {other:?}; it is \"y\" or \"z\""
                )));
            }
        };
        Ok(Options {
            scale: self.scale,
            up,
            max_picture: self.max_picture,
            ..Options::default()
        })
    }

    /// The record as YAML.
    pub fn to_yaml(&self) -> Result<String> {
        serde_yaml_ng::to_string(self).map_err(|e| Error::Write(format!("{FILE}: {e}")))
    }

    /// The record read from YAML.
    pub fn parse(yaml: &str) -> Result<Document> {
        serde_yaml_ng::from_str(yaml).map_err(|e| Error::Read(format!("{FILE}: {e}")))
    }
}

#[cfg(test)]
#[path = "doc_tests.rs"]
mod tests;
