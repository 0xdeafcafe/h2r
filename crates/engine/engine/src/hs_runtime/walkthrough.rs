//! Presentation gates for an editor campaign walkthrough. The VM keeps
//! evaluating mission scripts, with their ordinary waits and state changes.
use hs::vm::{Cell, EngineCall};

/// Read from the same process mode as actor placement and AI updates.
pub(super) fn answer(call: &EngineCall<'_>) -> Option<Cell> {
    if !sim_ai::lifecycle::walkthrough() {
        return None;
    }
    suppressed(call)
}

fn suppressed(call: &EngineCall<'_>) -> Option<Cell> {
    let name = sim_script::natives::lookup(call.evaluate)
        .map(|spec| spec.name)
        .or(call.name)
        .unwrap_or_default();
    // Both ai_place overloads share the squad placer. The native AI
    // placement gate also covers callers that do not pass through scripts.
    let place = matches!(call.index, 290 | 291) || name.starts_with("ai_place");
    let presentation = name.starts_with("cinematic_")
        || name.starts_with("camera_set")
        || matches!(
            name,
            "camera_control"
                | "camera_time"
                | "fade_in"
                | "fade_out"
                | "hud_cinematic_fade"
                | "play_credits"
                | "player_camera_control"
                | "player_disable_movement"
                | "player_enable_input"
        );
    (place || presentation).then(|| {
        if call.return_type.is_object() {
            Cell::NONE
        } else {
            Cell::ZERO
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use hs::vm::HsType;

    fn call(name: Option<&str>, evaluate: u32) -> EngineCall<'_> {
        EngineCall {
            index: 0,
            name,
            evaluate,
            return_type: HsType::VOID,
            parameters: &[],
            arguments: &[],
            thread: 0,
        }
    }

    #[test]
    fn hides_presentation_even_without_a_name_from_map_tokens() {
        for evaluate in [
            0x002a_8970,
            0x002a_89b0,
            0x002a_8ee0,
            0x002a_9690,
            0x002a_9740,
        ] {
            assert_eq!(suppressed(&call(None, evaluate)), Some(Cell::ZERO));
        }
    }

    #[test]
    fn keeps_mission_logic_and_only_mutes_placement_calls() {
        for name in [
            "game_save",
            "game_save_cinematic_skip",
            "volume_test_objects",
            "object_create",
            "ai_living_count",
        ] {
            assert_eq!(suppressed(&call(Some(name), 0)), None);
        }
        for index in [290, 291] {
            assert_eq!(
                suppressed(&EngineCall {
                    index,
                    ..call(None, 0)
                }),
                Some(Cell::ZERO)
            );
        }
    }
}
