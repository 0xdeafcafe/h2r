//! Render models and animation graphs into the tag store
//! (docs/tools/h1/asset-store.md, "Assets into the store").

use h1map::Tag;
use h1store::Refs;

use crate::models::{Converted, graph_from_map_with, h1, jmad, mode, short_name, tag_address};
use crate::store::{Ctx, Result, Stored, datum, shader_key};

/// Converts the `mode` `tag` and puts it as `halo1\<path>.mode`, each
/// material naming the `halo1\<shader path>.shad` of its Halo 1 shader.
///
/// `sky` is the model of a sky ([`crate::sky::store::SkyUse`]): drawn as
/// strips, with the edge-on triangles dropped. `native` are the shader
/// group codes stored as they are: a material whose shader is of one names
/// `halo1\<shader path>.<its group>` ([`shader_key`]). `markers` are what
/// the objects showing the model add to it (a vehicle's powered mass
/// points, `h1objects::convert::vehicle_model_markers`), each kept unless
/// the model has a marker of its name ([`h1::Model::add_markers`]).
pub fn model_to_store(
    ctx: &mut Ctx<'_>,
    tag: &Tag,
    sky: bool,
    native: &[[u8; 4]],
    markers: &[h1::Marker],
) -> Result<Stored> {
    let key = ctx.key(tag, b"mode")?;
    let at = tag_address(ctx.map, tag, b"mode").map_err(|e| ctx.fail(tag, e))?;
    let mut model = h1::Model::read(ctx.map, at).map_err(|e| ctx.fail(tag, e))?;
    model.add_markers(markers);
    let mut refs = Refs::new();
    let mut shaders = Vec::new();
    for s in &model.shaders {
        let k = shader_key(ctx, tag, s.tag, native)?;
        shaders.push(datum(&mut refs, k.as_ref()));
    }
    let opts = mode::ModelOptions {
        shaders,
        strips: sky,
    };
    if sky {
        crate::sky::convert::drop_edge_on(&mut model);
    }
    let converted: Converted = mode::convert_model(&model, short_name(&tag.name), &opts)
        .map_err(|e| ctx.fail(tag, e))?;
    ctx.put_converted(tag, key, &converted, &refs, None)
}

/// Converts the `antr` `tag` and puts it as `halo1\<path>.jmad`.
///
/// A graph with no node block of its own (a vehicle's or scenery's) takes
/// its skeleton from the object's `model`; without one it is a named
/// error, and the object's own entry (slice 4) passes it. The graph's role
/// (campaign player, player, sentinel, biped) is read from the source map.
pub fn graph_to_store(
    ctx: &mut Ctx<'_>,
    tag: &Tag,
    model: Option<&Tag>,
    opts: &jmad::GraphOptions,
) -> Result<Stored> {
    let key = ctx.key(tag, b"jmad")?;
    let mut refs = Refs::new();
    let mut opts = opts.clone();
    if let Some(parent) = crate::models::graph_parent(ctx.map, tag).map_err(|e| ctx.fail(tag, e))? {
        let (_, report, _) =
            graph_from_map_with(ctx.map, &parent, None, &jmad::GraphOptions::default())
                .map_err(|e| ctx.fail(&parent, e))?;
        let parent_key = ctx.key(&parent, b"jmad")?;
        opts.parents.push(jmad::Parent {
            id: refs.id(&parent_key),
            report,
        });
    }
    let (_, _, converted) =
        graph_from_map_with(ctx.map, tag, model, &opts).map_err(|e| ctx.fail(tag, e))?;
    ctx.put_converted(tag, key, &converted, &refs, None)
}
