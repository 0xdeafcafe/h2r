//! Structure import and export (docs/apps/studio/structure-import.md): a
//! level's geometry in from a mesh file, and out to one.
//!
//! - [`scene`]: what a mesh file holds, whatever its format: meshes of
//!   triangles with normals and texture coordinates, and the materials
//!   they name, each with its picture.
//! - [`gltf`], [`obj`]: the readers. [`read`] picks one by the file's
//!   extension.
//! - [`picture`]: a material's picture, decoded from and encoded to PNG.
//! - [`model`]: a scene and its bones to a model of its own, which
//!   `content_kit::brought` writes as its tags.
//! - [`names`]: what a material's name says: the special materials and the
//!   suffix symbols of the Halo 2 Editing Kit.
//! - [`build`]: a scene to a structure of faces, materials and collision
//!   that `content_kit::stage::kit::install_with` writes as the level's
//!   structure BSP.
//! - [`build::limits`]: what a scene would take of what a map can hold,
//!   counted before it is built.
//! - [`join`]: one scene stood in another, and brushes as a scene.
//! - [`glb`]: a scene written as a GLB, materials and pictures included.
//! - [`level`]: one structure BSP of a Halo 2 map read into a scene.
//! - [`sky`](mod@sky): a scene as one piece of a sky.
#![forbid(unsafe_code)]

pub mod build;
pub mod doc;
pub mod glb;
pub mod gltf;
pub mod join;
pub mod level;
pub mod model;
pub mod names;
pub mod obj;
pub mod picture;
pub mod scene;
pub mod sky;

use std::path::Path;

pub use build::limits::{Limit, Takes, takes};
pub use build::{Built, IdleNote, MaterialRow, Options, Report, build};
pub use scene::{Material, Mesh, Picture, Scene, Triangle, Up};

/// What can go wrong.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The file cannot be read as its format.
    #[error("structure import: {0}")]
    Read(String),
    /// The file is its format, and uses a part of it this reader does not take.
    #[error("structure import: not supported: {0}")]
    Unsupported(String),
    /// The file reads, and holds nothing but objects that are not triangle
    /// meshes. `file` is the file's name (`the file` before [`read_kept`]
    /// names it); `unit` says what `left_out` counts.
    #[error("{file} holds no triangles: {left_out} {unit} were left out (curves, points or empties)")]
    NoTriangles {
        file: String,
        left_out: usize,
        unit: &'static str,
    },
    /// The scene does not build to a structure.
    #[error("structure import build: {0}")]
    Build(String),
    /// The scene builds to more than a structure holds.
    #[error("structure import: {what}: {value} of at most {max}")]
    TooBig {
        what: &'static str,
        value: usize,
        max: usize,
    },
    /// The scene cannot be written.
    #[error("structure export: {0}")]
    Write(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// The extensions [`read`] takes, lower case, without the dot.
pub const EXTENSIONS: [&str; 3] = ["glb", "gltf", "obj"];

/// Reads the mesh file at `path` by its extension ([`EXTENSIONS`]). Files
/// beside it that it names (a `.gltf`'s buffers and images, an `.obj`'s
/// `.mtl` and its pictures) are read from its folder.
pub fn read(path: &Path) -> Result<Scene> {
    read_kept(path).map(|(scene, _)| scene)
}

/// [`read`], with the file's bytes when they are the scene's whole source:
/// a `.glb` or `.gltf` that names no file beside it ([`gltf::read_whole`]),
/// which a package keeps as it is rather than writing the scene again
/// ([`glb::write`]). An `.obj`, or a glTF that reads files beside it, gives
/// `None`.
pub fn read_kept(path: &Path) -> Result<(Scene, Option<Vec<u8>>)> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let bytes = hostfs::read(path).map_err(|e| Error::Read(format!("{}: {e}", path.display())))?;
    let dir = path.parent();
    let named = |e: Error| match e {
        Error::NoTriangles { left_out, unit, .. } => Error::NoTriangles {
            file: path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned()),
            left_out,
            unit,
        },
        other => other,
    };
    match ext.as_str() {
        "glb" | "gltf" => {
            let (scene, alone) = gltf::read_whole(&bytes, dir).map_err(named)?;
            Ok((scene, alone.then_some(bytes)))
        }
        "obj" => Ok((obj::read(&bytes, dir).map_err(named)?, None)),
        _ => Err(Error::Unsupported(format!(
            "{}: a .{ext} file; a structure is read from {}",
            path.display(),
            EXTENSIONS.map(|e| format!(".{e}")).join(", ")
        ))),
    }
}
