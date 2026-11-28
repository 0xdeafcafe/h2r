//! Shared refusal accounting for the light handoff.

use engine::render::light_gather::Refusal;
use timeline::native::{SceneList, SceneListResult};

pub(super) fn refused(stage: SceneList, why: Refusal) {
    stage.count(SceneListResult::Fallback);
    stage.count(match why {
        Refusal::Memory => SceneListResult::Memory,
        Refusal::Layout => SceneListResult::Layout,
        Refusal::Unsupported => SceneListResult::Unsupported,
        Refusal::Residency => SceneListResult::Residency,
    });
}
