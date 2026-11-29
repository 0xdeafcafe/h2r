//! `AiTags`: the scenario's AI data as typed views, built at map load and
//! declared as `sim-objects/src/defs.rs` declares object tags: characters,
//! styles, dialogue tags, the scenario's squads, zones, firing positions,
//! orders, point sets and flocks (docs/engine/ai-port-plan.md, "The store").
//! Static: nothing in it changes during a tick. A lane adds the views it reads.

/// The AI's static tag data.
#[derive(Clone, Debug, Default)]
pub struct AiTags {}
