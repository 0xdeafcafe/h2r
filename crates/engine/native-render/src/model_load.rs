//! An object definition's render model from the map: the definition's
//! `hlmt` and default variant (`tags::object`), the `mode` geometry
//! (`tags::model`), one section per region (the variant's permutation, the
//! highest LOD) and the nodes' inverse rest frames. Read from the user's
//! own map at run time; nothing is copied.
//!
//! An explicitly hidden region contributes no section. A model is refused
//! when a region's permutation is
//! chosen at run time (the variant lists more than one), when a variant
//! permutation does not name one of the model's, or when the `hlmt` and the
//! `mode` disagree on the node count (object node `i` must be mode node
//! `i`).

use std::io::{Read, Seek};

use map::{Map, TagId};
use tags::geometry::RawSource;
use tags::model::RenderModelGeometry;
use tags::object::{Context, RegionChoice, ResolvedModel};

use crate::load::{Error, PART_TRANSPARENT};
use crate::model::{BlendInput, Model, ModelInput, ModelPartInput, ModelSectionInput, NodeMatrix, SkinInput};

/// A model ready to upload, with its materials' shaders.
pub struct LoadedModel {
    pub mode: TagId,
    pub model: Model,
    /// Shader per model-local material (`mode +0x60`, stride `0x20`, shader
    /// reference at `+8`).
    pub shaders: Vec<TagId>,
    /// The decoded `mode`, for parts drawn through the game's programs
    /// (their streams as stored, `crate::object_program_gpu::lit_model`).
    pub geometry: RenderModelGeometry,
    /// The sections drawn, by index into `geometry.sections` (the render
    /// record key's section).
    pub sections: Vec<usize>,
    /// Every detail level's section of the permutations picked, highest
    /// first per region: the game draws a lower one for a distant object,
    /// its records naming that section.
    pub lod_sections: Vec<usize>,
}

/// A render-model region as the pick sees it: its name and, per
/// permutation, the name and its section per detail level (lowest first,
/// as `Permutation::lod_sections`).
pub struct RegionSections<'a> {
    pub name: Option<&'a str>,
    pub permutations: Vec<(Option<&'a str>, [Option<usize>; 6])>,
}

/// A variant region: its name and the permutation names it may pick.
pub struct VariantRegion<'a> {
    pub name: Option<&'a str>,
    pub permutations: Vec<Option<&'a str>>,
}

/// The section to draw per region: the highest detail level of the
/// permutation [`pick_permutations`] picks.
pub fn pick_sections(regions: &[RegionSections<'_>], variant: &[VariantRegion<'_>]) -> Result<Vec<usize>, String> {
    Ok(highest_sections(&pick_permutations(regions, variant)?))
}

fn highest_sections(permutations: &[&[Option<usize>; 6]]) -> Vec<usize> {
    let mut out = Vec::new();
    for lods in permutations {
        if let Some(&s) = lods.iter().rev().flatten().next()
            && !out.contains(&s)
        {
            out.push(s);
        }
    }
    out
}

/// Every detail level's section of the permutations [`pick_permutations`]
/// picks, highest first per region, each once.
pub fn pick_lod_sections(regions: &[RegionSections<'_>], variant: &[VariantRegion<'_>]) -> Result<Vec<usize>, String> {
    Ok(all_sections(&pick_permutations(regions, variant)?))
}

fn all_sections(permutations: &[&[Option<usize>; 6]]) -> Vec<usize> {
    let mut out = Vec::new();
    for lods in permutations {
        for &s in lods.iter().rev().flatten() {
            if !out.contains(&s) {
                out.push(s);
            }
        }
    }
    out
}

/// The permutation drawn per region (its sections per detail level): the
/// variant's one permutation when it lists the region, else the region's
/// first. `Err` when a listed region has several permutations (chosen at
/// run time) or names a permutation the render model lacks.
pub fn pick_permutations<'r>(regions: &'r [RegionSections<'_>], variant: &[VariantRegion<'_>]) -> Result<Vec<&'r [Option<usize>; 6]>, String> {
    let mut out = Vec::new();
    for r in regions {
        let chosen = match variant.iter().find(|v| v.name.is_some() && v.name == r.name) {
            Some(v) => {
                let [p] = v.permutations.as_slice() else {
                    return Err(format!(
                        "region {} picks among {} permutations at run time",
                        r.name.unwrap_or("?"),
                        v.permutations.len()
                    ));
                };
                Some(
                    &r.permutations
                        .iter()
                        .find(|(name, _)| name.is_some() && name == p)
                        .ok_or_else(|| format!("region {}: no permutation {}", r.name.unwrap_or("?"), p.unwrap_or("?")))?
                        .1,
                )
            }
            None => r.permutations.first().map(|p| &p.1),
        };
        out.extend(chosen);
    }
    Ok(out)
}

/// The detail level a caster of `permutations` is drawn at: the highest
/// level any of them has a section at. The record's own level is not known
/// where the caster's model is built, so its blend group is the highest
/// level's (`mode +0x3c + lod`), as the colour pass's is for a near object.
pub fn drawn_lod(permutations: &[&[Option<usize>; 6]]) -> Option<u8> {
    permutations.iter().filter_map(|lods| lods.iter().rposition(Option::is_some)).max().map(|l| l as u8)
}

/// The inverse rest frame of a mode node: the 13 words from node `+0x28`.
pub fn inverse_bind(words: &[f32]) -> Option<NodeMatrix> {
    let w: &[f32; 13] = words.get(..13)?.try_into().ok()?;
    let m = NodeMatrix::from_words(w);
    m.is_finite().then_some(m)
}

/// Loads the render model of object definition `definition`.
pub fn load_object_model<R: Read + Seek>(
    map: &mut Map<R>,
    ctx: &Context,
    raw: &mut dyn RawSource,
    definition: TagId,
) -> Result<LoadedModel, Error> {
    let object = ctx.resolve_object(definition)?;
    let resolved = object.model.ok_or("the object has no model")?;
    let mode = resolved.render_model.as_ref().ok_or("the model has no render model")?.id;
    let geo = RenderModelGeometry::read(map, mode, raw)?;
    object_model(geo, &resolved)
}

/// [`load_object_model`] on geometry already read: the render model `geo`
/// of the definition whose `hlmt` is `resolved`, with that model's default
/// variant.
pub fn object_model(geo: RenderModelGeometry, resolved: &ResolvedModel) -> Result<LoadedModel, Error> {
    let mode = resolved.render_model.as_ref().ok_or("the model has no render model")?.id;
    let built = default_model(&geo, resolved)?;
    let shaders = geo.materials.iter().map(|m| m.shader.id).collect();
    Ok(LoadedModel {
        mode,
        model: built.model,
        shaders,
        geometry: geo,
        sections: built.sections,
        lod_sections: built.lod_sections,
    })
}

/// A definition's model as [`object_model`] builds it, without its
/// geometry or shaders.
pub struct DefaultModel {
    pub model: Model,
    pub sections: Vec<usize>,
    pub lod_sections: Vec<usize>,
    /// The detail level `sections` are drawn at ([`drawn_lod`]), whose
    /// blend group the model's compound nodes are; `None` with no section.
    pub lod: Option<u8>,
}

/// The model of the definition whose `hlmt` is `resolved`, from its render
/// model `geo`: the default variant's sections, refused as
/// [`load_object_model`] refuses.
pub fn default_model(geo: &RenderModelGeometry, resolved: &ResolvedModel) -> Result<DefaultModel, Error> {
    if resolved.node_count as usize != geo.nodes.len() {
        return Err(format!("hlmt has {} nodes, mode {}", resolved.node_count, geo.nodes.len()).into());
    }
    let mut regions = section_table(geo);
    let variant = default_picks(&mut regions, &resolved.regions);
    require_opaque(build_variant(geo, &regions, &variant)?)
}

fn default_picks<'a>(regions: &mut [RegionSections<'_>], choices: &'a [RegionChoice]) -> Vec<VariantRegion<'a>> {
    choices
        .iter()
        .filter_map(|v| {
            let name = v.region.as_deref();
            // Omitting only the pick would draw the region's first permutation.
            // The resolver requires both a null string ID and a signed index of -1.
            if let [p] = v.permutations.as_slice()
                && p.hidden && name.is_some()
                && let Some(r) = regions.iter_mut().find(|r| r.name == name)
            {
                r.permutations.clear();
                return None;
            }
            Some(VariantRegion {
                name,
                permutations: v.permutations.iter().map(|p| p.name.as_deref()).collect(),
            })
        })
        .collect()
}

/// The render model `geo` with `variant`'s permutations picked
/// ([`pick_sections`]); an empty `variant` draws each region's first
/// permutation. A `mode` no `hlmt` names (a weapon's first-person model)
/// is drawn this way, and no node count is compared.
pub fn variant_model(geo: &RenderModelGeometry, variant: &[VariantRegion<'_>]) -> Result<DefaultModel, Error> {
    require_opaque(variant_model_any(geo, variant)?)
}

fn require_opaque(built: DefaultModel) -> Result<DefaultModel, Error> {
    if built.model.draws.is_empty() {
        return Err("nothing opaque to draw".into());
    }
    Ok(built)
}

/// [`variant_model`] without the refusal of a model with no opaque draws:
/// a model of transparent sections alone is returned with its
/// `transparents` (the Studio preview draws them).
pub fn variant_model_any(geo: &RenderModelGeometry, variant: &[VariantRegion<'_>]) -> Result<DefaultModel, Error> {
    build_variant(geo, &section_table(geo), variant)
}

fn section_table(geo: &RenderModelGeometry) -> Vec<RegionSections<'_>> {
    geo.regions
        .iter()
        .map(|r| RegionSections {
            name: r.name.as_deref(),
            permutations: r.permutations.iter().map(|p| (p.name.as_deref(), p.lod_sections)).collect(),
        })
        .collect()
}

fn build_variant(geo: &RenderModelGeometry, regions: &[RegionSections<'_>], variant: &[VariantRegion<'_>]) -> Result<DefaultModel, Error> {
    let permutations = pick_permutations(regions, variant)?;
    let sections = highest_sections(&permutations);
    let lod_sections = all_sections(&permutations);
    let lod = drawn_lod(&permutations);
    let inverse_binds = geo
        .nodes
        .iter()
        .map(|n| inverse_bind(&n.wire.unknown_028[..]))
        .collect::<Option<Vec<_>>>()
        .ok_or("a node's inverse rest frame is not finite")?;
    let mut input = ModelInput {
        inverse_binds,
        sections: Vec::new(),
    };
    let mut skin = SkinInput {
        name: geo.name.clone().unwrap_or_else(|| format!("{:?}", geo.id)),
        blends: lod
            .and_then(|lod| geo.blend_group(lod))
            .unwrap_or_default()
            .iter()
            .map(|b| BlendInput { indices: b.indices, weights: b.weights })
            .collect(),
        rigid_nodes: Vec::new(),
    };
    for &si in &sections {
        let Some(s) = geo.sections.get(si) else { continue };
        let v = &s.vertices;
        skin.rigid_nodes.push(u8::try_from(s.wire.rigid_node).ok());
        input.sections.push(ModelSectionInput {
            positions: v.positions.clone(),
            uvs: v.texcoords.clone(),
            normals: v.normals.clone(),
            node_indices: v.node_indices.clone(),
            node_weights: v.node_weights.clone(),
            node_map: s.node_map.clone(),
            parts: s
                .geometry
                .parts
                .iter()
                .filter(|p| p.is_drawn())
                .map(|p| ModelPartInput {
                    material: p.material,
                    transparent: p.kind == PART_TRANSPARENT,
                    triangles: s.geometry.part_triangles(p),
                })
                .collect(),
        });
    }
    let model = Model::build_skinned(&input, &skin);
    Ok(DefaultModel {
        model,
        sections,
        lod_sections,
        lod,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn region<'a>(name: &'a str, perms: &[(&'a str, usize)]) -> RegionSections<'a> {
        RegionSections {
            name: Some(name),
            permutations: perms
                .iter()
                .map(|&(n, s)| {
                    let mut lods = [None; 6];
                    lods[5] = Some(s);
                    (Some(n), lods)
                })
                .collect(),
        }
    }

    /// A distant object is drawn at a lower detail level: its records name
    /// that level's section, which the native parts must hold too.
    #[test]
    fn every_detail_level_of_the_picked_permutation_is_loaded_highest_first() {
        let lods = |s: [Option<usize>; 6]| s;
        let regions = [
            RegionSections {
                name: Some("body"),
                permutations: vec![
                    (Some("base"), lods([Some(4), Some(4), Some(2), None, None, Some(0)])),
                    (Some("damaged"), lods([None, None, None, None, None, Some(1)])),
                ],
            },
            RegionSections {
                name: Some("head"),
                permutations: vec![(Some("a"), lods([Some(5), None, None, None, None, Some(3)]))],
            },
        ];
        assert_eq!(pick_sections(&regions, &[]), Ok(vec![0, 3]), "the highest level per region");
        assert_eq!(pick_lod_sections(&regions, &[]), Ok(vec![0, 2, 4, 3, 5]), "every level, each once");
        let damaged = [VariantRegion {
            name: Some("body"),
            permutations: vec![Some("damaged")],
        }];
        assert_eq!(pick_lod_sections(&regions, &damaged), Ok(vec![1, 3, 5]));
    }

    #[test]
    fn the_variant_pins_one_permutation_per_region_or_the_first_is_drawn() {
        let regions = [region("body", &[("base", 0), ("damaged", 1)]), region("head", &[("a", 2), ("b", 3)])];
        let variant = [VariantRegion {
            name: Some("body"),
            permutations: vec![Some("damaged")],
        }];
        assert_eq!(pick_sections(&regions, &variant), Ok(vec![1, 2]));
        assert_eq!(pick_sections(&regions, &[]), Ok(vec![0, 2]));
    }

    #[test]
    fn a_run_time_choice_or_a_missing_permutation_refuses_the_model() {
        let regions = [region("head", &[("a", 2), ("b", 3)])];
        let random = [VariantRegion {
            name: Some("head"),
            permutations: vec![Some("a"), Some("b")],
        }];
        assert!(pick_sections(&regions, &random).unwrap_err().contains("run time"));
        let missing = [VariantRegion {
            name: Some("head"),
            permutations: vec![Some("c")],
        }];
        assert!(pick_sections(&regions, &missing).is_err());
    }

    #[test]
    fn default_picks_skip_only_an_explicitly_hidden_region() {
        use tags::object::PermutationChoice;

        let pick = |name: Option<&str>, hidden| PermutationChoice {
            name: name.map(str::to_owned),
            hidden,
            probability: 1.0,
            model_permutation: None,
        };
        let sections = |permutations| {
            let choices = [RegionChoice { region: Some("badge".into()), model_region: 1, permutations }];
            let mut regions = [region("body", &[("base", 0)]), region("badge", &[("plain", 1), ("gold", 2)])];
            let variant = default_picks(&mut regions, &choices);
            let sections = pick_sections(&regions, &variant)?;
            assert_eq!(pick_lod_sections(&regions, &variant)?, sections);
            Ok::<_, String>(sections)
        };
        assert_eq!(sections(vec![pick(None, true)]), Ok(vec![0]));
        assert_eq!(sections(vec![pick(Some("gold"), false)]), Ok(vec![0, 2]));
        assert!(sections(vec![pick(None, false)]).is_err());
        assert!(sections(vec![pick(Some("missing"), false)]).is_err());
        assert!(sections(vec![pick(None, true), pick(Some("gold"), false)]).is_err());
    }

    #[test]
    fn inverse_frames_read_from_the_nodes_words() {
        let mut w = [0f32; 14];
        w[..13].copy_from_slice(&[1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, -1.0, 0.0, 0.0]);
        w[13] = 0.25;
        let m = inverse_bind(&w).unwrap();
        assert_eq!(m.position, [-1.0, 0.0, 0.0]);
        w[3] = f32::NAN;
        assert_eq!(inverse_bind(&w), None);
        assert_eq!(inverse_bind(&w[..12]), None);
    }
}
