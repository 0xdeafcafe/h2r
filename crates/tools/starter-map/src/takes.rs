//! What a map would take with these structures in it, counted before it is
//! built (docs/apps/studio/whole-levels.md, "What fits").

use std::path::Path;

use structure_import::{Options, Scene};
use structure_pack::{Packed, Stand};

use crate::build::{Own, own_structure, own_template};
use crate::{Error, Placements, Result, build, placed};

pub use structure_import::{Limit, Takes};

/// What map `name` would take with `placed` in it, its own ground, brushes
/// or mesh counted with them.
pub fn of_map(data_root: &Path, name: &str, placed: &Placements) -> Result<Takes> {
    let structures = placed::read_all(data_root, placed)?;
    let standing = placed.placed.iter().map(|p| p.stand()).zip(&structures);
    let standing: Vec<(Stand, &Packed)> = standing.collect();
    let (scene, options) = own_scene(data_root, name)?;
    count(scene, &options, &standing)
}

/// What a map takes with these standing in it and nothing else. They need
/// not be in the pack.
pub fn of(standing: &[(Stand, &Packed)]) -> Result<Takes> {
    count(empty(), &Options::default(), standing)
}

fn empty() -> Scene {
    Scene {
        up: structure_import::Up::Z,
        metres: Some(structure_import::level::METRES_PER_UNIT),
        materials: Vec::new(),
        meshes: Vec::new(),
        notes: Vec::new(),
    }
}

fn count(own: Scene, options: &Options, standing: &[(Stand, &Packed)]) -> Result<Takes> {
    let scene = placed::stand_bare(own, options, standing)?;
    let takes = structure_import::takes(&scene, options);
    takes.map_err(|e| Error::Structure(e.to_string()))
}

/// What the package `name` has besides its structures, without its pictures.
fn own_scene(data_root: &Path, name: &str) -> Result<(Scene, Options)> {
    let dir = content::store::maps_dir(data_root).join(name);
    let (_, template) = own_template(&dir, name, &build::own_report(&dir, name)?)?;
    let mesh = build::load_mesh(&dir, name)?;
    let own = match own_structure(mesh.as_ref(), &template)? {
        Own::Mesh(mesh) => Some((mesh.scene, mesh.options)),
        Own::Brushes(built) => Some((
            structure_import::join::of_brushed(&built.brushed),
            Options::default(),
        )),
        Own::Ground => None,
    };
    let Some(land) = &template.land else {
        return own.ok_or_else(|| Error::Structure(format!("{name} has nothing of its own")));
    };
    let ground = crate::ground::shaped(&land.recipe()?)?;
    ground.under(own.as_ref().map(|(scene, options)| (scene, options)))
}
