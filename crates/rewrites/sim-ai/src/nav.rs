//! `Nav`: the navigation data per structure BSP (sectors, links, refs, the 2D
//! BSP, hints, object refs), over `tags::pathfinding::PathfindingData`
//! (docs/rewrites/sim-ai/ai-port-plan.md, "The store"). Static. Lane 3 fills it.

/// The AI's static navigation data.
#[derive(Clone, Debug, Default)]
pub struct Nav {}
