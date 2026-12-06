//! Why an object has no render records (`render.object`,
//! docs/extensions/agent/agent-api-render-checks.md): the checks
//! [`model_records`] makes before it walks the model, read again for one
//! object, with the values they tested. [`frame_models`] answers an empty
//! list for each of them without a word; this names which.

use super::*;

/// What the guest holds of one object, read for `render.object`.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectFacts {
    /// The header's flag byte ([`guest_layout::object::header`]).
    pub header_flags: u8,
    /// The header's type byte.
    pub kind: u8,
    /// The header's cluster (likely: where the object is).
    pub cluster: u16,
    /// Body `+4`.
    pub body_flags: u32,
    /// Body `+0x14`; `u32::MAX` for none.
    pub parent: u32,
    /// The definition tag datum (body `+0`).
    pub definition: u32,
    /// The definition's render model datum (`+0x38`); `u32::MAX` for none.
    pub render_model: Option<u32>,
    /// Body `+0x64`: the object's origin, which is not where a cinematic's
    /// animated nodes put it.
    pub position: [f32; 3],
    /// Body `+0x30` and `+0x3c`: the bounding sphere the visibility and the
    /// LOD read.
    pub bound_centre: [f32; 3],
    pub bound_radius: f32,
    /// Body `+0x1a`, signed: the scenario placement; negative for none.
    pub placement: i16,
    /// The scene block's lights now (`[0x004de2f4] + 0x1c`, `0x54` bytes),
    /// which a cinematic-lit object (body `+4` bit 24) takes as its light;
    /// `None` when the block does not read.
    pub scene_lights: Option<[u32; SCENE_LIGHT_WORDS]>,
    /// The level is a Halo 1 conversion, so the light build takes Halo 1's
    /// arm (`engine::render::object_lighting::light::halo1_level`).
    pub halo1_lighting: bool,
    /// Body `+0xd0`: the active structure's light the object takes in
    /// place of a sample; `u16::MAX` for none.
    pub structure_light: u16,
    /// Body `+0xc1` bit 0: the body holds its sample, so a lit record is
    /// not sampled again (`0x0003dfe0`'s `Held`).
    pub holds_sample: bool,
}

/// Words of the scene block's lights (`0x54` bytes from `+0x1c`).
pub const SCENE_LIGHT_WORDS: usize = 0x54 / 4;

/// The scene block's lights as the cinematic lighting builtins leave them
/// (`0x000bbfc0`, `0x000bc070`, `0x002a2320`), read from guest memory.
pub fn scene_lights(m: &dyn GuestMemory) -> Option<[u32; SCENE_LIGHT_WORDS]> {
    let block = m.u32(0x004d_e2f4).ok()?;
    let mut words = [0u32; SCENE_LIGHT_WORDS];
    for (i, w) in words.iter_mut().enumerate() {
        *w = m.u32(block.checked_add(0x1c + 4 * i as u32)?).ok()?;
    }
    Some(words)
}

/// Why [`frame_models`] had no records for an object that read without a
/// refusal.
#[derive(Clone, Debug, PartialEq)]
pub enum NoRecords {
    /// The object, or an ancestor it is attached to, is deleted (header
    /// flag `0x10`) or hidden (body `+4` bit 0): `0x0004b0b0`'s suppression
    /// ([`sections::suppressed`]), which skips the whole chain.
    Suppressed { by: u32, deleted: bool, hidden: bool },
    /// The definition has no render model (`+0x38` none).
    NoModel { definition: u32 },
    /// The LOD byte for its size and distance is 0 (a model with no tiers
    /// drawn at this range), after the force-full-detail and body bit 19
    /// exits: `opacity` read 0 at `pixels` projected pixels and `distance`.
    Faded { pixels: f32, distance: f32, radius: f32 },
    /// None of the above: the model walk selected nothing to draw (no
    /// permutation or region picked, or every attachment's too).
    NothingSelected,
    /// The reads for the answer did not read.
    Unread(String),
}

impl NoRecords {
    /// The cause as the sentence `render.object` and the scene dump carry.
    pub fn sentence(&self) -> String {
        match self {
            Self::Suppressed { by, deleted, hidden } => format!(
                "suppressed: object {by:#010x} in its attachment chain is {}",
                match (deleted, hidden) {
                    (true, true) => "deleted and hidden",
                    (true, false) => "marked deleted (header flag 0x10)",
                    _ => "hidden (body flag bit 0)",
                }
            ),
            Self::NoModel { definition } => {
                format!("its definition {definition:#010x} has no render model")
            }
            Self::Faded { pixels, distance, radius } => format!(
                "the LOD opacity is 0 at {pixels:.1} projected pixels, distance {distance:.2}, radius {radius:.2}"
            ),
            Self::NothingSelected => "the model walk selected no render record: no permutation or region picked a drawable section".to_owned(),
            Self::Unread(why) => format!("its state did not read: {why}"),
        }
    }
}

/// The guest's state for `handle`, or why it does not read (a free slot, a
/// salt another object holds).
pub fn object_facts(m: &dyn GuestMemory, handle: u32) -> std::result::Result<ObjectFacts, String> {
    let read = || -> Result<ObjectFacts> {
        let objects = Pool::read(m, ptr(m, OBJECTS)?, 12)?;
        let slot = objects.slot(m, handle)?;
        let body = ptr(m, at(slot, 8)?)?;
        let definition = m.u32(body)?;
        let render_model = tag(m, ptr(m, TAGS)?, definition)
            .and_then(|object| Ok(m.u32(at(object, 0x38)?)?))
            .ok();
        Ok(ObjectFacts {
            header_flags: m.u8(at(slot, 2)?)?,
            kind: m.u8(at(slot, 3)?)?,
            cluster: m.u16(at(slot, 4)?)?,
            body_flags: m.u32(at(body, 4)?)?,
            parent: m.u32(at(body, 0x14)?)?,
            definition,
            render_model,
            position: m.vec3(at(body, 0x64)?)?,
            bound_centre: m.vec3(at(body, 0x30)?)?,
            bound_radius: m.f32(at(body, 0x3c)?)?,
            placement: m.u16(at(body, 0x1a)?)? as i16,
            scene_lights: scene_lights(m),
            halo1_lighting: engine::render::object_lighting::light::halo1_level(m),
            structure_light: m.u16(at(body, 0xd0)?)?,
            holds_sample: m.u8(at(body, 0xc1)?)? & 1 != 0,
        })
    };
    read().map_err(|why| match why {
        Refusal::Layout => format!(
            "handle {handle:#010x} is not a live object (the objects array holds no such slot, or another salt)"
        ),
        other => format!("{other:?}"),
    })
}

/// Which check [`model_records`] stopped at for an object whose records came
/// back empty ([`frame_models`] returned `Ok` with none), with the view's
/// globals from `view`, the record [`frame_models`] read.
pub fn why_no_records(m: &dyn GuestMemory, view: &frame_scene::ViewRecord, handle: u32, lod: LodDetail) -> NoRecords {
    try_why(m, SceneView::Record(view), handle, lod).unwrap_or_else(|why| NoRecords::Unread(format!("{why:?}")))
}

fn try_why(m: &dyn GuestMemory, view: SceneView<'_>, handle: u32, lod: LodDetail) -> Result<NoRecords> {
    let objects = Pool::read(m, ptr(m, OBJECTS)?, 12)?;
    let mut at_handle = handle;
    for _ in 0..objects.end {
        let slot = objects.slot(m, at_handle)?;
        let body = ptr(m, at(slot, 8)?)?;
        let deleted = m.u8(at(slot, 2)?)? & 0x10 != 0;
        let hidden = m.u32(at(body, 4)?)? & 1 != 0;
        if deleted || hidden {
            return Ok(NoRecords::Suppressed { by: at_handle, deleted, hidden });
        }
        at_handle = m.u32(at(body, 0x14)?)?;
        if at_handle == NONE {
            break;
        }
    }
    let body = objects.body(m, handle)?;
    let tags = ptr(m, TAGS)?;
    let definition = m.u32(body)?;
    if m.u32(at(tag(m, tags, definition)?, 0x38)?)? == NONE {
        return Ok(NoRecords::NoModel { definition });
    }
    let (_, radius, pixels, distance) = projected(m, view, body)?;
    let _ = lod;
    // `model_records` fades at the reach distance (`draw_reach`).
    let reach = reach_distance(distance, frame_types::draw_reach::objects());
    let (opacity, _) = lod_bytes(m, view, tags, handle, body, reach, radius)?;
    Ok(if opacity == 0 {
        NoRecords::Faded { pixels, distance, radius }
    } else {
        NoRecords::NothingSelected
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn a_sentence_names_each_cause() {
        let s = |n: NoRecords| n.sentence();
        assert!(s(NoRecords::Suppressed { by: 0xe1, deleted: false, hidden: true }).contains("hidden (body flag bit 0)"));
        assert!(s(NoRecords::Suppressed { by: 0xe1, deleted: true, hidden: false }).contains("deleted"));
        assert!(s(NoRecords::NoModel { definition: 7 }).contains("no render model"));
        assert!(s(NoRecords::Faded { pixels: 1.5, distance: 90.0, radius: 0.5 }).contains("opacity is 0"));
        assert!(s(NoRecords::NothingSelected).contains("no permutation or region"));
    }

    #[test]
    fn an_object_that_is_not_there_says_so() {
        let g = FakeGuest::new();
        let why = object_facts(&g, 0xe3d0_0161).unwrap_err();
        assert!(!why.is_empty());
    }
}
