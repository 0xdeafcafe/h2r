//! `render.flares` (docs/extensions/agent/agent-api-render-checks.md,
//! "render.flares"): the lens flare array's entries, each one's visibility
//! test and what the view's last flare pass made of it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderFlaresParams {
    /// Only the entries of this view, `0..4`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<u32>,
    /// Only the entries whose lens tag name contains this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<String>,
}

/// One test slot of an entry, in query set `set`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlareSlot {
    pub set: u32,
    /// The set's bitmap bit: a test ended for the entry in this set.
    pub ended: bool,
    /// `none` (the native query holds no test), `pending` (its count is not
    /// back) or `counted`.
    pub state: String,
    /// The samples that passed the depth test, when `counted`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
}

/// One reflection the pass made.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FlareReflection {
    /// Its index in the lens's reflection list.
    pub index: u32,
    pub brightness: f32,
    pub radius: f32,
    pub colour: [f32; 3],
}

/// What the view's last flare pass made of an entry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FlarePassEntry {
    /// The frame (`[0x00485aa0]`) of that pass.
    pub frame: u32,
    /// Where the callback returned with nothing drawn: `no_lens`,
    /// `no_reflections` or `hidden`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped: Option<String>,
    /// The visibility the reflections take, the linked entry's folded in.
    pub visibility: f32,
    /// The entry's own visibility.
    pub own: f32,
    pub brightness: f32,
    pub reflections: Vec<FlareReflection>,
    /// Reflections passed over (no brightness or no size).
    pub skipped: u32,
    /// The entry went on the late glow list.
    pub late_glow: bool,
}

/// One in-use entry of the flare array (`0x0051f40c + 32 i`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FlareEntry {
    pub index: u32,
    pub view: u32,
    /// 0 to 3 the flares the draw pass walks, 4 the sun's, 5 the water's.
    pub class: u32,
    /// The key's owner field (bits 6..17 of the head): the submitter's
    /// owner, for an object attachment its object's index.
    pub owner: u32,
    /// The key's low bit: the submitter's first-person test.
    pub first_person: bool,
    /// Registered this frame.
    pub active: bool,
    /// The lens tag's datum, `0xe1230045`.
    pub datum: String,
    /// The lens tag's name, when the map's tag list reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lens: Option<String>,
    /// The lens tag's flag byte (`+0x28`).
    pub lens_flags: u32,
    /// The world point the entry was registered at.
    pub position: [f32; 3],
    /// The visibility byte the reader left (`+3`), and as `0..1`.
    pub byte: u32,
    pub visibility: f32,
    /// The expected count the last test stored (`+6`): the query quad's
    /// area in pixels.
    pub area: u32,
    /// Its test slot in each of the three sets.
    pub slots: Vec<FlareSlot>,
    /// What the view's last flare pass made of it, when the pass walked it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_pass: Option<FlarePassEntry>,
}

/// One view's last flare pass.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FlarePass {
    pub view: u32,
    pub frame: u32,
    /// The entries the callback was given.
    pub lenses: u32,
    pub reflections: u32,
    pub late_glows: u32,
}

/// Which sun placed the sky's lens flares.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SkyFlareSun {
    /// `tag` (the sky tag's own light angles) or `live` (the noted live
    /// sun: Studio's Environment, `sun.time`, `render.sun`): the latest
    /// submit's.
    pub source: String,
    /// Submits placed by the live sun, and by the tag's.
    pub live_submits: u64,
    pub tag_submits: u64,
    /// The sky lights the last live submit turned to the live sun.
    pub moved_lights: u32,
    /// The direction (towards the sun) the last live submit placed them at.
    pub direction: [f32; 3],
}

/// `render.flares`' answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RenderFlares {
    /// The array's enable byte.
    pub on: bool,
    /// The game's frame, and the frame the array was last built for.
    pub frame: u32,
    pub array_frame: u32,
    /// The view the array is current for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_view: Option<u32>,
    /// The array's entry count (in use or free).
    pub count: u32,
    /// The set this frame's test writes and the one its reader reads.
    pub query_set: u32,
    pub read_set: u32,
    pub entries: Vec<FlareEntry>,
    pub passes: Vec<FlarePass>,
    /// The native query's dropped calls and passes by cause.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub dropped: BTreeMap<String, u64>,
    /// Which sun placed the sky's flares (`tag` or `live`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sky_sun: Option<SkyFlareSun>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_flares_params_take_a_view_and_a_lens() {
        let p: RenderFlaresParams = serde_json::from_value(serde_json::json!({"view": 0, "lens": "needle"})).unwrap();
        assert_eq!((p.view, p.lens.as_deref()), (Some(0), Some("needle")));
        assert_eq!(serde_json::from_value::<RenderFlaresParams>(serde_json::json!({})).unwrap(), RenderFlaresParams::default());
        assert!(serde_json::from_value::<RenderFlaresParams>(serde_json::json!({"object": 1})).is_err());
    }

    #[test]
    fn an_entry_without_a_pass_leaves_it_out() {
        let e = FlareEntry { slots: vec![FlareSlot { set: 0, ended: true, state: "counted".into(), count: Some(12) }], ..Default::default() };
        let v = serde_json::to_value(&e).unwrap();
        assert!(v.get("last_pass").is_none() && v.get("lens").is_none(), "{v}");
        assert_eq!(v["slots"][0]["count"], 12);
        assert_eq!(serde_json::from_value::<FlareEntry>(v).unwrap(), e);
    }
}
