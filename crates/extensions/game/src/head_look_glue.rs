//! The VR head-look offset's render side
//! (docs/extensions/game/vr-head-look.md): the glue between the offset a
//! producer sets (`input::head_look`) and the frame step that turns the
//! drawn camera by it (`render_bridge::scene_step`).
//!
//! One render row, at each view's start, publishes the offset; from there
//! `scene_step::game_record` turns the offset's own game view with it,
//! before anything is gathered or drawn. Nothing the game simulates —
//! the player's aim, movement, vehicles, netcode — reads the turned
//! camera: the game's own camera record keeps the controller's view, as
//! it does with no head at all. The co-op look prediction turns the same
//! views through its own copy of the record; the two offsets compose,
//! each unknown to the other.
//!
//! The offset itself lives in the platform's input crate, so a mouse
//! drag, the agent API (`render.head`) and later a headset over the
//! network are all just producers of it.

use agent_proto::{HeadAppliedView, HeadCurrent, HeadParams, HeadRequest, RpcError, code, method};
use hooks::{Builder, Feature, Manifest, Registry};

/// The feature's name (`H2_FEATURES=head-look=off` draws the game's own
/// cameras, whatever a producer sets).
pub const FEATURE: &str = "head-look";

fn invalid(message: impl Into<String>) -> RpcError {
    RpcError::new(code::INVALID_PARAMS, message)
}

/// The offset the frame step draws with, as the glue publishes it.
fn published() -> Option<render_bridge::scene_step::HeadLook> {
    input::head_look::current().map(|offset| render_bridge::scene_step::HeadLook {
        player: offset.player,
        yaw: offset.yaw,
        pitch: offset.pitch,
    })
}

/// The tick hook.
pub struct HeadLookGlue;

impl Feature for HeadLookGlue {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            FEATURE,
            "Look around with the head, aim with the controller",
        )
        .doc("docs/extensions/game/vr-head-look.md")
        .presentation_only()
    }

    fn build(&self, b: &mut Builder) -> Result<(), hooks::BuildError> {
        b.render_row(
            hooks::render_rows::At::View,
            hooks::Kind::ObserveBefore,
            "publish the head-look offset",
            move |_, _| render_bridge::scene_step::set_head_look(published()),
        )
        // Reads no guest memory and writes none: only the frame step's
        // own state.
        .context_only()
        .optional();
        Ok(())
    }
}

/// `render.head.current`'s reply: the offset a producer set, and the game
/// views the last scene turned by it.
fn current() -> HeadCurrent {
    let (yaw_limit, pitch_limit) = input::head_look::limits();
    match input::head_look::current() {
        Some(offset) => HeadCurrent {
            enabled: true,
            player: offset.player,
            yaw: offset.yaw,
            pitch: offset.pitch,
            yaw_limit,
            pitch_limit,
            applied: render_bridge::scene_step::head_applied()
                .into_iter()
                .map(|view| HeadAppliedView {
                    view: view.view,
                    player: view.player,
                    yaw: view.yaw,
                    pitch: view.pitch,
                })
                .collect(),
        },
        None => HeadCurrent {
            enabled: false,
            player: 0,
            yaw: 0.0,
            pitch: 0.0,
            yaw_limit,
            pitch_limit,
            applied: Vec::new(),
        },
    }
}

/// The agent API's two methods, on the tick boundary: setting the offset
/// between ticks keeps a scene's views agreed on one pose.
fn install_methods(agent: &agent::Agent) {
    agent.add_game_method(method::RENDER_HEAD, agent::Access::Act, |params, _| {
        let request = serde_json::from_value::<HeadParams>(params)
            .map_err(|err| invalid(err.to_string()))?
            .check()
            .map_err(invalid)?;
        match request {
            HeadRequest::Set { player, yaw, pitch } => input::head_look::set(player, yaw, pitch),
            HeadRequest::Reset => input::head_look::recenter(),
        }
        Ok(serde_json::Value::Null)
    });
    agent.add_game_method(method::RENDER_HEAD_CURRENT, agent::Access::Read, |_, _| {
        serde_json::to_value(current())
            .map_err(|err| RpcError::new(code::UNAVAILABLE, err.to_string()))
    });
}

/// Adds the head-look glue to `registry`; from then a producer's offset
/// turns the drawn camera of its own view. With the feature off the
/// published offset is cleared and the drawn camera is the game's own.
pub fn install(registry: &mut Registry, agent: Option<&agent::Agent>) -> anyhow::Result<bool> {
    let added = registry
        .add(&HeadLookGlue)
        .map_err(|e| anyhow::anyhow!("head look: {e}"))?;
    if !added {
        render_bridge::scene_step::set_head_look(None);
        logging::info!(target: "head_look", "off (H2_FEATURES); the drawn camera is the game's own");
    } else if let Some(agent) = agent {
        install_methods(agent);
    }
    Ok(added)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests share the accumulator's statics; one at a time.
    fn lock() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn the_published_offset_keeps_its_player_and_angles() {
        let _g = lock();
        input::head_look::clear();
        assert_eq!(published(), None, "no producer has spoken");
        input::head_look::set(1, 0.3, -0.2);
        assert_eq!(
            published(),
            Some(render_bridge::scene_step::HeadLook {
                player: 1,
                yaw: 0.3,
                pitch: -0.2
            })
        );
        // The reply the agent reads says the same, with the clamps.
        let current = current();
        assert!(current.enabled);
        assert_eq!(current.player, 1);
        assert!((current.yaw - 0.3).abs() < 1e-6);
        assert!((current.pitch + 0.2).abs() < 1e-6);
        assert_eq!(current.yaw_limit, input::head_look::YAW_LIMIT);
        assert_eq!(current.pitch_limit, input::head_look::PITCH_LIMIT);
        assert!(current.applied.is_empty(), "no scene has drawn");
        input::head_look::clear();
    }

    #[test]
    fn a_disabled_producer_reports_disabled() {
        let _g = lock();
        input::head_look::clear();
        let current = current();
        assert!(!current.enabled);
        assert_eq!(current.yaw_limit, input::head_look::YAW_LIMIT);
        input::head_look::clear();
    }
}
