//! `vr.body`: the VR own body as the newest first-person extract posed and
//! drew it (docs/extensions/agent/agent-api-input.md, "`vr.body`").

use serde::{Deserialize, Serialize};

use crate::VrFrame;

/// One node of the own body's model.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrBodyNode {
    pub index: usize,
    /// `head`, `neck`, `left_arm`, `right_arm`, `leg`, `torso`; null for
    /// an unnamed node with no head, arm or leg above it.
    pub part: Option<String>,
    pub parent: Option<usize>,
    /// Folded away (the head, the neck, an arm the IK draws).
    pub folded: bool,
    /// World position in the unit's pose (the row as read) and as drawn.
    pub unit: [f32; 3],
    /// The node's scale in the unit's pose.
    pub unit_scale: f32,
    pub drawn: [f32; 3],
}

/// One part of a section of the own body's model.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrBodyPart {
    pub section: u16,
    pub part: u8,
    /// The region and permutation of the section's first use (`-` when
    /// the model names none).
    pub region: String,
    pub permutation: String,
    /// Most of its skin weight hangs on folded nodes (the helmet, the
    /// third-person arms the IK arms replace): the walk does not draw it.
    pub folded: bool,
    /// The first-person walk drew it.
    pub drawn: bool,
    /// Its skin as drawn in eye space, world units along the headset's
    /// forward, left and up from the eye: least and greatest on each
    /// axis, and how many vertices. Null with no skin.
    pub eye_min: Option<[f32; 3]>,
    pub eye_max: Option<[f32; 3]>,
    pub vertices: usize,
    /// Its triangles the near clip cut.
    pub clipped: usize,
    /// Its triangles the draw keeps, and of those the ones whose
    /// geometric normal `(b - a) x (c - a)` points at the eye: 0 or all of
    /// `kept` puts the eye inside the part's shell, seeing its back faces.
    #[serde(default)]
    pub kept: usize,
    #[serde(default)]
    pub facing: usize,
    /// Why it did not draw: folded, the reason the first-person walk left
    /// it or its record out, or its section with no record. Null when
    /// drawn.
    pub why: Option<String>,
}

/// The first-person loader's state for the body's model.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrBodyLoad {
    /// The draw asked the loader for it this map.
    pub asked: bool,
    /// It went to the load worker, and how many times.
    pub tried: bool,
    pub sends: u32,
    /// In the live set, or built and waiting to be swapped in.
    pub loaded: bool,
    pub pending: bool,
    /// Why the worker could not build it.
    pub failed: Option<String>,
    /// The worker is running, and what it is doing: empty while it
    /// sleeps, else `lane`, `opening`, `loading 0x...` or `stopped: ...`.
    pub worker: bool,
    pub phase: String,
    /// For a model left out: the tag the datum resolved to (`group datum
    /// name`), or why none did.
    pub tag: Option<String>,
}

/// `vr.body`'s reply; world units.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct VrBodyReply {
    /// False before any extract with the gun at the hand.
    pub seen: bool,
    /// `drawn`, or why no body drew: `off`, `no_anchor`, `no_row`,
    /// `unloaded`, `no_rig`, `refused`, `node_count`, `not_posed`,
    /// `no_row_left`, `error`.
    pub outcome: String,
    pub detail: Option<String>,
    /// Where the row went: `replaced` (over retail's look-down row) or
    /// `own` (after the rows); null with none.
    pub row: Option<String>,
    pub row_index: Option<u32>,
    /// The row's model datum (the unit's own render model), its node count (`mode +0x48`), the rig's
    /// node count and the matrices the unit's pose holds.
    pub model: Option<u32>,
    pub model_nodes: Option<u32>,
    pub rig_nodes: usize,
    pub unit_nodes: Option<u32>,
    /// The unit's body flags (`+4`); bit 30 set with bit 29 clear: its
    /// pose waits to be evaluated, so the node block may be stale.
    pub unit_flags: Option<u32>,
    /// The unit's forward, the eye, the body heading, the neck pivot the
    /// head turns on (world), and the nearest drawn skinned vertex to the
    /// eye before the near clip.
    pub facing: Option<[f32; 3]>,
    pub eye: Option<[f32; 3]>,
    pub heading: Option<[f32; 3]>,
    pub neck_pivot: Option<[f32; 3]>,
    /// The eye's offset from the neck pivot, `[forward, up]` in the
    /// head's frame, world units.
    pub eye_from_neck: Option<[f32; 2]>,
    /// The biped's standing camera height (`bipd +0x218`) the offset came
    /// from; null: the tuning's.
    pub camera_height: Option<f32>,
    /// The neck pivot in eye space (forward, left, up of the head).
    pub neck_pivot_eye: Option<[f32; 3]>,
    /// The sternum (the drawn torso vertex farthest along the heading
    /// above mid-torso) in eye space, and the angle in degrees from the
    /// view direction to it.
    pub sternum_eye: Option<[f32; 3]>,
    pub sternum_angle: Option<f32>,
    /// The tuning's `own_body.torso_back` and `torso_down` the body hung
    /// by from the neck pivot (world units: back along the body's yaw,
    /// down).
    pub torso_back: Option<f32>,
    pub torso_down: Option<f32>,
    /// The tuning's `own_body.chest_cut` and `draw_arms_tp`, and
    /// `arm_ik.upper_arm`, as read this extract.
    pub chest_cut: Option<f32>,
    pub draw_arms_tp: Option<bool>,
    pub upper_arm: Option<bool>,
    /// The first-person arms' roots (right, left; world), and where each
    /// came from: `body` (the own body's shoulder socket) or `head` (the
    /// head-frame rule, with the body off or no arm node). Null for an
    /// arm the IK did not pose.
    pub shoulders: [Option<[f32; 3]>; 2],
    pub shoulder_sources: [Option<String>; 2],
    pub nearest: Option<f32>,
    /// The triangles the near clip cut this extract (`near_eye`).
    pub clipped: usize,
    /// The nearest vertex to the eye of the parts drawn (not folded away,
    /// not cut by the near clip), world units (0.049 is 0.15 m).
    pub nearest_drawn: Option<f32>,
    /// The move from the unit's pose to the drawn body.
    pub moved: Option<VrFrame>,
    pub nodes: Vec<VrBodyNode>,
    /// The skinned vertices as drawn, relative to the eye: least and
    /// greatest on each axis, and how many.
    pub skin_min: Option<[f32; 3]>,
    pub skin_max: Option<[f32; 3]>,
    pub skin_count: usize,
    /// The parts (section, part) the first-person walk drew of the body's
    /// row, and whether its instance took the posed nodes.
    pub drawn_parts: Vec<[u16; 2]>,
    pub instance_posed: Option<bool>,
    /// The model's sections by index, each `region/permutation/lod` (`;`
    /// between several uses).
    pub sections: Vec<String>,
    /// Every part of the model's sections: region, permutation, folded,
    /// drawn and its bounds in eye space.
    pub parts: Vec<VrBodyPart>,
    /// The loader's state for `model`; null before the draw asked.
    pub load: Option<VrBodyLoad>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unseen_body_reads_as_not_seen_with_no_nodes() {
        let r: VrBodyReply = serde_json::from_value(serde_json::to_value(VrBodyReply::default()).unwrap()).unwrap();
        assert!(!r.seen && r.nodes.is_empty() && r.row.is_none() && r.load.is_none());
    }
}
