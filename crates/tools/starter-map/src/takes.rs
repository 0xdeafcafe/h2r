//! What a map would take with these structures in it, counted before it is
//! built (docs/apps/studio/whole-levels.md, "What fits").

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use structure_import::{Options, Scene};
use structure_pack::{Packed, Stand};

use crate::build::{Own, own_structure, own_template};
use crate::made::{self, Made};
use crate::{Error, Placements, Result, build, placed};

pub use structure_import::{Limit, Takes};

/// What map `name` would take with `placed` in it, its own ground, brushes
/// or mesh and the faces made by hand counted with them. `wholes` are the whole levels among them by key,
/// which need not be in the pack.
pub fn of_map(
    data_root: &Path,
    name: &str,
    placed: &Placements,
    wholes: &BTreeMap<String, Arc<Packed>>,
) -> Result<Takes> {
    let structures = placed::read_with(data_root, placed, wholes)?;
    let standing = placed.placed.iter().map(|p| p.stand()).zip(&structures);
    let standing: Vec<(Stand, &Packed)> = standing.collect();
    let (scene, options) = own_scene(data_root, name)?;
    let made = made::read(&content::store::maps_dir(data_root).join(name).join("sources").join(name))?;
    count(scene, &options, &standing, &made)
}

/// What a map takes with these standing in it and nothing else. They need
/// not be in the pack.
pub fn of(standing: &[(Stand, &Packed)]) -> Result<Takes> {
    count(empty(), &Options::default(), standing, &Made::default())
}

/// Says which limits `scene` passes, before the long part of a build.
pub(crate) fn refuse_too_much(scene: &Scene, options: &Options) -> Result<()> {
    let takes = structure_import::takes(scene, options);
    let takes = takes.map_err(|e| Error::Structure(e.to_string()))?;
    if takes.fits() {
        return Ok(());
    }
    let said: Vec<String> = takes.passed().map(Limit::said).collect();
    Err(Error::Structure(format!(
        "it is too much for one map. {}. Slice what stands in it and delete a part, or take something away",
        said.join(". ")
    )))
}

/// Nothing at all, to stand things in.
pub(crate) fn empty() -> Scene {
    Scene {
        up: structure_import::Up::Z,
        metres: Some(structure_import::level::METRES_PER_UNIT),
        materials: Vec::new(),
        meshes: Vec::new(),
        notes: Vec::new(),
    }
}

fn count(own: Scene, options: &Options, standing: &[(Stand, &Packed)], made: &Made) -> Result<Takes> {
    let scene = made.stand_in(placed::stand_bare(own, options, standing)?, options)?;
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
