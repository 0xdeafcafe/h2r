//! `render.first_person` (docs/extensions/agent/agent-api-render-checks.md,
//! "render.first_person"): what the native first-person draw holds now,
//! per instance, and why nothing drew when nothing did.

use serde::{Deserialize, Serialize};

/// The loader's state for one first-person model (the `load` of `vr.body`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FirstPersonLoad {
    /// The draw asked for the model this map.
    pub asked: bool,
    /// It was sent to the load worker.
    pub tried: bool,
    /// Times it was sent, the first included.
    pub sends: u32,
    /// It is in the live set.
    pub loaded: bool,
    /// It is in a built set waiting to be swapped in.
    pub pending: bool,
    /// Why the worker could not build it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<String>,
    /// The load worker is running.
    pub worker: bool,
    /// What the worker is doing: empty while it sleeps.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub phase: String,
    /// For a model the worker left out: what its datum resolved to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}

/// A part's final skinning palette before display interpolation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FirstPersonPalette {
    pub matrices: u32,
    /// First 3x4 affine transform, with translation in the last column.
    pub first: [[f32; 4]; 3],
    /// Component-wise extrema of the matrix origins in world space.
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// Shortest and longest basis vector across all transforms.
    pub axis_lengths: [f32; 2],
}

/// One translated or native-family part of an instance.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FirstPersonPart {
    pub section: u16,
    pub part: u8,
    /// Absent for a native family pass outside the layer lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layer: Option<u8>,
    /// The part's shader tag datum.
    pub shader: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shader_path: Option<String>,
    #[serde(default)]
    pub auxiliary_depth: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<FirstPersonPalette>,
    /// Native material inputs in primary through quaternary order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub change_colours: Option<[[f32; 3]; 4]>,
    /// The draw kept the part this frame.
    pub drawn: bool,
    /// Why it did not draw; absent when drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// One object of the first-person view: the arms, the weapon, the body.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FirstPersonInstance {
    /// Which pass handles the instance's parts.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub family: String,
    /// The object's datum handle.
    pub object: u32,
    /// The object definition's tag datum and its path.
    pub definition: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition_path: Option<String>,
    /// The render model's tag datum and its path.
    pub model: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_path: Option<String>,
    /// The loader's state for the model; absent before a host exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load: Option<FirstPersonLoad>,
    /// Scene node count, or the native model's node count when loaded.
    pub nodes: u32,
    /// The sections its parts name, ascending.
    pub sections: Vec<u16>,
    pub parts: Vec<FirstPersonPart>,
    /// Parts of the instance drawn.
    pub parts_drawn: u32,
}

/// Items of one layer besides 3 in the view.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FirstPersonLayer {
    pub layer: u8,
    pub items: u32,
}

/// `render.first_person`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderFirstPerson {
    /// False before any first-person frame ran (the rest is empty).
    pub seen: bool,
    /// The render frame of the record.
    pub frame: u64,
    /// `drawn`; or why not: `no_host`, `no_pose` (the pose gather found no
    /// model; `detail` names the gate), `unresident` (a model is not
    /// loaded; `missing` says which), `sections`, `stale_set`,
    /// `pipelines_warming`, `nothing_drawn` (the view held no part the
    /// draw kept).
    pub outcome: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// The model the view waits on, when `unresident`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<FirstPersonInstance>,
    pub instances: Vec<FirstPersonInstance>,
    pub layers: Vec<FirstPersonLayer>,
    /// The draws submitted across translated layers and native families.
    pub submitted: u32,
}
