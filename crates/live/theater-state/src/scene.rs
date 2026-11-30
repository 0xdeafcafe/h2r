//! A [`FrameScene`] from playback: the renderer reads only the scene
//! (docs/rewrites/frame-scene/frame-scene.md section 2), so a film drawn from its state
//! track is a scene built from a [`Sample`], the rig's camera and the
//! particles, with no guest memory and no simulation.
//!
//! What an object's tag draws (its model and the parts of its permutation)
//! is [`Models`]': the native renderer's mounted geometry answers it, as it
//! answers a live game's objects. A tag it does not answer is a named gap,
//! logged once by the caller ([`Gaps::missing`]), with the object not drawn.

use std::collections::BTreeSet;
use std::sync::Arc;

use frame_scene::effect::{Billboard, BillboardPass, EffectItem};
use frame_scene::{
    BuildError, Camera, FrameScene, InstanceInput, InstanceKey, ItemKey, NodeMatrix, PartFlags, Row, SceneBuilder,
    SceneId, Stamp, ViewKey, ViewKind,
};

use crate::particles::Spark;
use crate::playback::Sample;

/// One part a model draws: what the live object path pushes for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub key: ItemKey,
    pub layer: u8,
    pub flags: PartFlags,
    pub rows: Vec<Row>,
}

/// A tag's model as drawn: the renderer's model id and its parts, in draw
/// order.
pub struct Model<'a> {
    pub model: u32,
    pub parts: &'a [Part],
}

/// The tags' models.
pub trait Models {
    /// The model object tag `tag` draws with these region permutations;
    /// `None` for a tag the renderer has not mounted.
    fn model(&self, tag: u32, permutations: &[u8]) -> Option<Model<'_>>;
}

/// What a scene could not draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gaps {
    /// Object tags [`Models`] did not answer.
    pub missing: BTreeSet<u32>,
    /// Writes the builder refused.
    pub refused: u64,
}

/// The view a film's playback draws.
pub const VIEW: ViewKey = ViewKey { kind: ViewKind::Game, player: 0, view: 0 };

/// Fill the open scene's view from `sample`: every object [`Models`]
/// answers, with its blended pose, then the sparks as billboards.
pub fn fill(
    builder: &mut SceneBuilder,
    camera: Camera,
    sample: &Sample<'_>,
    sparks: impl IntoIterator<Item = Spark>,
    models: &dyn Models,
    gaps: &mut Gaps,
) -> Result<(), BuildError> {
    builder.open_view(VIEW, camera)?;
    let mut nodes = Vec::new();
    for pose in sample.objects() {
        let Some(model) = models.model(pose.tag, &pose.permutations) else {
            gaps.missing.insert(pose.tag);
            continue;
        };
        nodes.clear();
        nodes.extend(pose.nodes.iter().map(NodeMatrix::from_words));
        let instance = match builder.push_instance(InstanceInput {
            key: InstanceKey(pose.id),
            definition: pose.tag,
            model: model.model,
            nodes: &nodes,
            sphere: pose.sphere,
            lighting: None,
            defaults: None,
        }) {
            Ok(i) => i,
            Err(_) => {
                gaps.refused += 1;
                continue;
            }
        };
        for (slot, part) in model.parts.iter().enumerate() {
            if builder
                .push_part_flagged(instance, slot as u32, part.key, part.layer, part.flags, None, &part.rows)
                .is_err()
            {
                gaps.refused += 1;
            }
        }
    }
    for spark in sparks {
        let alpha = ((spark.colour >> 24) as f32 * spark.fade.clamp(0.0, 1.0)).round() as u32;
        let half = spark.size * 0.5;
        builder.push_effect(EffectItem::Billboard(Billboard {
            position: spark.position,
            extent: [half, half],
            turn: [1.0, 0.0],
            colour: (spark.colour & 0x00ff_ffff) | alpha.min(255) << 24,
            depth_tested: true,
            pass: BillboardPass::LightVolume,
            material: spark.material,
        }))?;
    }
    Ok(())
}

/// One whole scene: begun, filled and sealed.
pub fn scene(
    builder: &mut SceneBuilder,
    id: SceneId,
    camera: Camera,
    sample: &Sample<'_>,
    sparks: impl IntoIterator<Item = Spark>,
    models: &dyn Models,
    gaps: &mut Gaps,
) -> Result<Option<Arc<FrameScene>>, BuildError> {
    builder.begin(id);
    fill(builder, camera, sample, sparks, models, gaps)?;
    Ok(builder.seal(Stamp { ticks_run: 1, ..Default::default() }))
}
