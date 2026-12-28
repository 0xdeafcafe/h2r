//! A model's parts as meshes by themselves, with their pictures: what
//! **Build it here** takes from the models of the game
//! (`app/model_build.rs`). Each is in the model's own place, in world units
//! with Z up, at the finest level the model has.
use std::sync::Arc;

use cmd_live::live_models as live;
use map::TagId;
use ::structure_import::{Material, Picture};

use super::{Read, materials, sets};
use crate::app::App;
use crate::app::extract::Options;
use crate::app::model_build::Parts;

/// The parts of the model of `tag`, as its usual look has them.
pub(crate) fn parts(app: &App, tag: TagId) -> Result<Parts, String> {
    let r = Read::new(app, tag)?;
    let o = Options::default();
    // What a picture could not be read of is plain, as Extract has it.
    let looks = materials(app, &r, &o, &mut Vec::new())?.0;
    let usual = r.target.default_variant.and_then(|n| r.variants.get(n)).map(|v| v.name.clone());
    let (all, _) = sets(&r, &o);
    let look = all.iter().find(|s| Some(&s.name) == usual.as_ref()).or(all.first()).ok_or("It has no parts")?;
    let mesh = |&(region, permutation): &(usize, usize)| {
        let section = r.geo.regions.get(region)?.permutations.get(permutation)?.best_section()?;
        Parts::mesh(&r.geo, r.region_name(region), section).map(Arc::new)
    };
    let meshes: Vec<_> = look.picks.iter().filter_map(mesh).collect();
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
