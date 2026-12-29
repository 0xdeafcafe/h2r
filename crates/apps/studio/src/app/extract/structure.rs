//! A structure BSP (`sbsp`) as glTF 2.0 (`.glb`), with OBJ beside it when
//! asked: every cluster and placed instance a mesh of its own, read and
//! written by the structure export (`structure_import::level::export`,
//! `structure_import::glb::write`), so a glb here is the one
//! `structure.export` writes and a mesh import reads back.
//!
//! | Option    | What it writes                                             |
//! |-----------|------------------------------------------------------------|
//! | OBJ       | `<stem>.obj` and `.mtl`, the materials by name, no pictures |
//! | materials | each shader's base map embedded in the glb; off, its name  |
//! | collision | the `collision` and `portals` meshes                       |
//! | up, units | Y or Z up; metres or world units                           |
//!
//! A level's BSP takes seconds to read, so a window's run writes it on a
//! thread ([`Work`] is `Send`) where the other kinds take a frame each.
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use assets::ResourceFiles;
use cmd_live::live_models::{self as live, Primitive};
use map::{Map, TagId};
use scenario_edit::MapSource;
use structure_import::level::{ExportOptions, export};
use structure_import::scene::{Mesh, Scene, Up as SceneUp};

use super::{Item, Options, Out, Up, model, with_suffix};
use crate::app::App;
use crate::app::tag_browse::Locator;

/// The files a structure writes. They do not depend on what is in it.
pub(super) fn plan(base: &Path, o: &Options) -> Result<(Vec<PathBuf>, Vec<String>), String> {
    let mut files = vec![with_suffix(base, ".glb")];
    if o.obj {
        files.extend([with_suffix(base, ".obj"), with_suffix(base, ".mtl")]);
    }
    Ok((files, Vec::new()))
}

/// The map the structure is read from, opened where it is read.
enum Place {
    /// A map the Tags tool browses, by name.
    Browsed(Locator, String),
    Open(MapSource),
}

/// One structure to write: what a thread needs of the app.
pub(super) struct Work {
    from: Place,
    tag: TagId,
    base: PathBuf,
    options: Options,
}

impl Work {
    pub(super) fn new(app: &App, item: &Item, base: &Path, o: &Options) -> Result<Self, String> {
        let from = match app.browsing() {
            Some(name) => {
                let source = app.source.as_ref().ok_or("open a disc, map or folder first")?;
                let name = name.to_owned();
                Place::Browsed(Locator::new(source, std::slice::from_ref(&name)), name)
            }
            None => Place::Open(app.session.source().ok_or("no level is open")?.clone()),
        };
        Ok(Self { from, tag: item.tag, base: base.to_path_buf(), options: o.clone() })
    }

    /// Read the structure and make its files.
    pub(super) fn run(self) -> Result<Vec<Out>, String> {
        match &self.from {
            Place::Browsed(maps, name) => {
                let (mut map, mut files) = maps.open_map(name)?;
                self.files(&mut map, &mut maps.raw_files(name)?, &mut files)
            }
            Place::Open(source) => {
                let mut map = source.open().map_err(|e| e.to_string())?;
                let open = || {
                    let mut files = ResourceFiles::new();
                    scenario_edit::scene::set_resource_files(&mut files, source).map_err(|e| e.to_string())?;
                    Ok::<_, String>(files)
                };
                self.files(&mut map, &mut open()?, &mut open()?)
            }
        }
    }

    /// `sections` serves the geometry and `pictures` the bitmaps: two sets
    /// of the same files, since the export reads through both at once.
    fn files<R: Read + Seek>(
        &self,
        map: &mut Map<R>,
        sections: &mut ResourceFiles,
        pictures: &mut ResourceFiles,
    ) -> Result<Vec<Out>, String> {
        let o = &self.options;
        let bsp = scenario_edit::geometry::scenario_bsps(map)
            .map_err(|e| e.to_string())?
            .iter()
            .position(|&id| id == self.tag)
            .ok_or("the map's scenario does not name this structure")?;
        let with = ExportOptions { collision: o.collision, portals: o.collision };
        let made = export(map, &mut live::Res(sections), pictures, bsp, &with).map_err(|e| e.to_string())?;
        let mut scene = made.scene;
        let mut out: Vec<Out> = made.notes.into_iter().map(Out::Note).collect();
        if !o.materials {
            scene.materials.iter_mut().for_each(|m| m.picture = None);
        }
        if o.obj {
            let (groups, materials) = obj_parts(&scene);
            let mtl = with_suffix(&self.base, ".mtl");
            let name = model::file_name(&mtl);
            let text = model::obj(&groups, &materials, Some(&name), o);
            out.push(Out::File(with_suffix(&self.base, ".obj"), text.into_bytes()));
            out.push(Out::File(mtl, model::mtl_text(&materials, &self.base, o).into_bytes()));
        }
        // The writer turns a Z up scene to glTF's frame and scales by the
        // unit; a scene called Y up keeps its axes.
        scene.up = match o.up {
            Up::Y => SceneUp::Z,
            Up::Z => SceneUp::Y,
        };
        scene.metres = Some(o.scale());
        let glb = structure_import::glb::write(&scene).map_err(|e| e.to_string())?;
        out.push(Out::File(with_suffix(&self.base, ".glb"), glb));
        Ok(out)
    }
}

/// `scene`, in the game's frame, as the OBJ writer takes it: a group per
/// mesh, a primitive per material the mesh uses in first-use order.
fn obj_parts(scene: &Scene) -> (Vec<(String, Vec<Primitive>)>, Vec<live::Material>) {
    let materials = scene
        .materials
        .iter()
        .map(|m| live::Material { name: m.name.clone(), ..live::Material::default() })
        .collect();
    (scene.meshes.iter().map(|m| (m.name.clone(), primitives(m))).collect(), materials)
}

fn primitives(mesh: &Mesh) -> Vec<Primitive> {
    let mut parts: Vec<(Option<u32>, Primitive, std::collections::HashMap<u32, u32>)> = Vec::new();
    for t in &mesh.triangles {
        let at = parts.iter().position(|p| p.0 == t.material).unwrap_or_else(|| {
            // A triangle with no material names none the list has.
            let material = t.material.map_or(usize::MAX, |m| m as usize);
            parts.push((t.material, Primitive { material, ..Primitive::default() }, Default::default()));
            parts.len() - 1
        });
        let (_, prim, seen) = &mut parts[at];
        for v in t.vertices {
            let i = *seen.entry(v).or_insert_with(|| {
                let v = v as usize;
                prim.positions.push(mesh.positions[v]);
                prim.normals.extend(mesh.normals.get(v));
                prim.uvs.extend(mesh.uvs.get(v));
                (prim.positions.len() - 1) as u32
            });
            prim.indices.push(i);
        }
    }
    parts.into_iter().map(|p| p.1).collect()
}

#[cfg(test)]
mod tests {
    use structure_import::scene::Triangle;

    use super::*;

    #[test]
    fn a_mesh_is_a_primitive_per_material_with_its_own_vertices() {
        let mesh = Mesh {
            name: "cluster_0".into(),
            object: None,
            positions: vec![[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            uvs: Vec::new(),
            triangles: vec![
                Triangle { vertices: [0, 1, 2], material: Some(1) },
                Triangle { vertices: [2, 1, 3], material: None },
                Triangle { vertices: [0, 2, 1], material: Some(1) },
            ],
        };
        let parts = primitives(&mesh);
        assert_eq!(parts.len(), 2);
        assert_eq!((parts[0].material, parts[0].positions.len(), parts[0].indices.len()), (1, 3, 6));
        assert_eq!((parts[1].material, parts[1].positions.len(), parts[1].indices.len()), (usize::MAX, 3, 3));
        assert_eq!((parts[1].normals.len(), parts[1].uvs.len()), (3, 0));
        // A mesh with no material names none in the OBJ.
        let text = model::obj(&[("cluster_0".into(), parts[1..].to_vec())], &[], None, &Options::default());
        assert!(!text.contains("usemtl"), "{text}");
        assert_eq!(text.lines().filter(|l| l.starts_with("f ")).count(), 1);
    }
}
