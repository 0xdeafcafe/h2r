//! What the light host made of each light it was handed, last time
//! (docs/extensions/agent/agent-api-checks.md, "sim.lights", the `host`
//! field): the branch it took, each stage it tried with the parts it met
//! and the result, and what the stage's GPU record did. The host writes
//! it (`game_render::native_lights_glue::host`), `sim.lights` reads it by
//! the light's handle. Nothing draws from it.

use std::collections::HashMap;
use std::sync::Mutex;

/// The parts one stage's preparation reached.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    /// Structure parts whose bounds meet the stage's sphere, with a lit
    /// material, and the (layer, implementation) entries they gave.
    pub met: u32,
    /// Draws planned after resolving (joined runs count once).
    pub planned: u32,
    /// Entries refused by name (`part_refused`).
    pub refused: u32,
    /// Entries whose material variant is still building.
    pub pending: u32,
    /// Object parts of the open view inside the sphere.
    pub objects: u32,
}

/// One stage the host tried for a light.
#[derive(Clone, Debug, PartialEq)]
pub struct Stage {
    /// `every`, `replaced`, `spot`, `shadowed`, `local_shadow`.
    pub draws: &'static str,
    /// The sphere the stage's parts were picked by.
    pub origin: [f32; 3],
    pub radius: f32,
    /// Its layer-12 implementation by the light's own flags (the beam's
    /// for `spot`), for a plain sphere part; `None` for none.
    pub implementation: Option<u32>,
    /// The gel datum it binds, `None` for none.
    pub gel: Option<u32>,
    /// `drawn` (a stage was pushed), `no_part` (nothing to draw),
    /// `loading: <why>` (kept for a later frame) or `gap: <why>`.
    pub result: String,
    pub parts: Option<Parts>,
    /// How many times the stage draws over its parts: a headlight's beam
    /// splits its colour over several (`native_render::headlights::Beam`),
    /// every other stage draws once.
    pub passes: u32,
    /// What the pushed stage's record did on the GPU, the last time it
    /// ran: `drawn <n>` packets, `pending: <why>`, `skipped` (a Lighting
    /// that does not draw it) or `gap: <why>`.
    pub record: Option<String>,
}

/// The host's verdict on one light.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub view: u8,
    /// `local_shadow`, `shadowed`, `spot` (the flashlight), `headlight`,
    /// `every` (retail's one stage), `unlit`.
    pub branch: &'static str,
    /// Why it drew nothing, for `unlit`.
    pub why: Option<String>,
    /// The pass flags and the definition's first byte the choice read.
    pub flags: u32,
    pub definition_byte: u8,
    /// Whether its driving object (else its parent) is a vehicle; `None`
    /// when the branch did not ask.
    pub vehicle: Option<bool>,
    pub stages: Vec<Stage>,
}

static LAST: Mutex<Option<HashMap<u32, Outcome>>> = Mutex::new(None);

/// Light `handle`'s outcome this frame, over its last.
pub fn record(handle: u32, outcome: Outcome) {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(handle, outcome);
}

/// The GPU record of light `handle`'s stage `draws`, set on its outcome.
pub fn record_gpu(handle: u32, draws: &'static str, result: String) {
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(stage) = last
        .as_mut()
        .and_then(|m| m.get_mut(&handle))
        .and_then(|o| o.stages.iter_mut().find(|s| s.draws == draws))
    {
        stage.record = Some(result);
    }
}

/// Light `handle`'s last outcome.
pub fn of(handle: u32) -> Option<Outcome> {
    LAST.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(&handle).cloned()
}

/// A new map: no light has an outcome.
pub fn clear() {
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stage_takes_its_gpu_record_and_a_new_frame_replaces_the_outcome() {
        let stage = |draws| Stage {
            draws,
            origin: [0.0; 3],
            radius: 1.0,
            implementation: Some(3),
            gel: None,
            result: "drawn".into(),
            parts: Some(Parts { met: 2, planned: 1, ..Parts::default() }),
            passes: 1,
            record: None,
        };
        let o = Outcome {
            view: 0,
            branch: "headlight",
            why: None,
            flags: 0,
            definition_byte: 0,
            vehicle: Some(true),
            stages: vec![stage("replaced"), stage("spot")],
        };
        record(0xe9b7_004b, o.clone());
        record_gpu(0xe9b7_004b, "spot", "drawn 4".into());
        record_gpu(0xe9b7_004c, "spot", "drawn 1".into());
        let got = of(0xe9b7_004b).unwrap();
        assert_eq!(got.stages[1].record.as_deref(), Some("drawn 4"));
        assert_eq!(got.stages[0].record, None);
        assert!(of(0xe9b7_004c).is_none(), "no outcome, no record");
        record(0xe9b7_004b, o);
        assert_eq!(of(0xe9b7_004b).unwrap().stages[1].record, None, "the next frame starts over");
    }
}
