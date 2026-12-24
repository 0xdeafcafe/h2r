//! Both multiplayer biped templates request the model variant `default`.
//! Without it the game picks randomly among each region's eligible rows
//! (docs/formats/tags/objects.md, "The pick with no variant").

use super::{ELITE, Player, SPARTAN};
use crate::objects::{HlmtVariant, hlmt_variants};
use crate::{Result, invalid};
use h1_assets::models::h1::Model;
use map::FourCC;
use tags::defs::{self, Defs, Record, Val};

pub(super) fn convert(player: &Player, model: &Model) -> Result<Vec<Record>> {
    if player.biped != SPARTAN.biped && player.biped != ELITE.biped {
        return Ok(Vec::new());
    }
    let mut regions = Vec::new();
    let mut hidden = Vec::new();
    for (index, region) in model.regions.iter().enumerate() {
        // The base chest is part of the torso. Every separate chest mesh
        // on the retail models is optional. The Elite's base head and
        // shoulders have nonzero and different indices.
        let choices = match region.permutations.iter().position(|p| p.name == "base") {
            Some(p) => vec![(p, 1.0)],
            None if region.name == "chest" => {
                hidden.push(index);
                Vec::new()
            }
            None => {
                return Err(invalid(format!(
                    "{}: region {} has no base permutation",
                    player.biped, region.name
                )));
            }
        };
        regions.push((index, choices));
    }
    let mut variants = hlmt_variants(
        model,
        &[HlmtVariant {
            name: "default".into(),
            regions,
            objects: Vec::new(),
            states: Vec::new(),
        }],
    )?;
    // An empty candidate list leaves the region to the random picker.
    // Select the signed -1 permutation explicitly, as on Halo 2's elite_mp.
    for slot in hidden {
        let def = Defs::builtin().group(FourCC(*b"hlmt")).expect("hlmt");
        let mut pick = defs::default_record(
            def.child("variants.regions.permutations")
                .expect("variant permutations"),
        );
        pick.set("permutation", Val::text(""))
            .and_then(|_| pick.set("runtime_model_permutation_index", Val::Int(-1)))
            .and_then(|_| pick.set("probability", Val::Float(1.0)))
            .and_then(|_| {
                variants[0].set(
                    &format!("regions[{slot}].permutations"),
                    Val::Block(vec![pick]),
                )
            })
            .map_err(|e| invalid(format!("{}: hidden region {slot}: {e}", player.biped)))?;
    }
    Ok(variants)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::CHIEF;
    use h1_assets::models::h1::{Permutation, Region};

    fn region(name: &str, choices: &[&str]) -> Region {
        Region {
            name: name.into(),
            permutations: choices
                .iter()
                .map(|&name| Permutation {
                    name: name.into(),
                    flags: 0,
                    lods: [0; 5],
                })
                .collect(),
        }
    }

    #[test]
    fn multiplayer_armour_hides_the_optional_chest_and_resolves_base_by_name() {
        let model = Model {
            flags: 0,
            node_list_checksum: 0,
            lod_cutoffs: [0.; 5],
            base_map_scale: [1.; 2],
            markers: vec![],
            nodes: vec![],
            regions: vec![
                region("head", &["mp_raptor", "mp_blades", "base"]),
                region("chest", &["mp_raptor", "mp_blades"]),
                region("rightshoulder", &["mp_raptor", "base"]),
            ],
            geometries: vec![],
            shaders: vec![],
        };
        assert!(convert(&CHIEF, &model).unwrap().is_empty());
        let variants = convert(&ELITE, &model).unwrap();
        let v = &variants[0];
        assert_eq!(v.get("name"), Some(&Val::text("default")));
        for (i, (name, index)) in [("base", 2), ("", -1), ("base", 1)].into_iter().enumerate() {
            let path = format!("regions[{i}].permutations[0]");
            assert_eq!(v.at(&format!("{path}.permutation")), Some(&Val::text(name)));
            assert_eq!(
                v.at(&format!("{path}.runtime_model_permutation_index")),
                Some(&Val::Int(index))
            );
            assert_eq!(v.at(&format!("{path}.probability")), Some(&Val::Float(1.0)));
        }
        let mut bad = model;
        bad.regions[0].permutations.pop();
        assert!(convert(&SPARTAN, &bad).is_err());
    }
}
