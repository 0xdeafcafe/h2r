//! A model's parts as meshes by themselves, with their pictures: what
//! **Build it here** takes from the models of the game
//! (`app/model_build.rs`). Each is in the model's own place, in world units
//! with Z up, at the finest level the model has.
use std::sync::Arc;

use cmd_live::live_models as live;
use map::TagId;
use ::structure_import::{Material, Mesh, Picture, Triangle};

use super::{Read, materials, sections_of, sets};
use crate::app::App;
use crate::app::extract::Options;

/// The parts of one model.
#[derive(Clone, Debug)]
pub(crate) struct Parts {
    /// A mesh a region that draws something, called what the region is.
    pub meshes: Vec<Arc<Mesh>>,
    /// What [`Triangle::material`] counts in.
    pub materials: Arc<Vec<Material>>,
}

/// The parts of the model of `tag`, as its usual look has them.
pub(crate) fn parts(app: &App, tag: TagId) -> Result<Parts, String> {
    let r = Read::new(app, tag)?;
    let o = Options::default();
    // What a picture could not be read of is plain, as Extract has it.
    let looks = materials(app, &r, &o, &mut Vec::new())?.0;
    let usual = r.target.default_variant.and_then(|n| r.variants.get(n)).map(|v| v.name.clone());
    let (all, _) = sets(&r, &o);
    let look = all.iter().find(|s| Some(&s.name) == usual.as_ref()).or(all.first()).ok_or("It has no parts")?;
    let rest = live::rest_world(&r.bones);
    let skip = vec![false; r.geo.materials.len()];
    let mut meshes = Vec::new();
    for pick in &look.picks {
        let source = live::Source { bones: r.bones.clone(), pieces: live::pieces(&r.geo, &sections_of(&r, &[*pick], None), &skip), ..live::Source::default() };
        let mut mesh = Mesh { name: r.region_name(pick.0), positions: Vec::new(), normals: Vec::new(), uvs: Vec::new(), triangles: Vec::new() };
        for p in live::pose_mesh(&source, &rest) {
            let base = mesh.positions.len() as u32;
            let material = Some(p.material as u32).filter(|m| (*m as usize) < looks.len());
            mesh.triangles.extend(p.indices.chunks_exact(3).map(|t| Triangle { vertices: [t[0], t[1], t[2]].map(|i| base + i), material }));
            mesh.positions.extend(p.positions);
            mesh.normals.extend(p.normals);
            mesh.uvs.extend(p.uvs);
        }
        if !mesh.triangles.is_empty() {
            meshes.push(Arc::new(mesh));
        }
    }
    if meshes.is_empty() {
        return Err("It has nothing to draw".into());
    }
    let material = |m: live::Material| Material {
        picture: m.texture.map(|t| Picture { name: m.name.clone(), width: t.width, height: t.height, rgba: t.rgba }),
        name: m.name,
        colour: [1.0; 4],
        two_sided: false,
        cut_out: m.blend == live::Blend::Mask,
    };
    Ok(Parts { meshes, materials: Arc::new(looks.into_iter().map(material).collect()) })
}
