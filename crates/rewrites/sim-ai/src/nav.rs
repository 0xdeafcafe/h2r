//! `Nav`: the navigation data per structure BSP (sectors, links, refs, the 2D
//! BSP, hints, object refs), over `tags::pathfinding::PathfindingData`
//! (docs/engine/ai-port-plan.md, "Not in the store"). Static. Lane 3 fills it.

/// The AI's static navigation data.
#[derive(Clone, Debug, Default)]
pub struct Nav {}
