//! The HUD of the paired game held at a state (`hud.inputs.set`), for the
//! picture of the HUD and menu screen to be compared with
//! (docs/apps/studio/design/hud-ui.md, "State").

use agent_proto::method::HUD_INPUTS_SET;
use serde_json::{Value, json};

use super::Play;
use super::link::Purpose;

impl Play {
    /// Why the game can't hold its HUD.
    pub fn hud_hold_off(&self) -> Option<String> {
        if !self.is_paired() {
            return Some("No game is paired".into());
        }
        self.require_method(HUD_INPUTS_SET).err()
    }

    /// Hold the HUD at `inputs`, by name, or let it go with none. The
    /// player's own shield and rounds are not changed.
    pub fn hold_hud(&self, inputs: Option<Value>) {
        let params = match inputs {
            Some(inputs) => json!({ "inputs": inputs }),
            None => json!({"inputs": {}, "clear": true}),
        };
        self.call(HUD_INPUTS_SET, params, Purpose::Other);
    }
}

/// Only the inputs the State pane sends. A release lets these inputs go
/// individually so it does not clear unrelated renderer overrides.
const INPUTS: [u8; 7] = [16, 17, 20, 21, 0x31, 0x36, 0x38];
type Values = [f32; INPUTS.len()];

#[derive(Default)]
pub(super) struct SandboxHold {
    last: Option<Values>,
    pending: bool,
    release_on_close: bool,
    release_failed: bool,
}

impl SandboxHold {
    fn params(values: Option<Values>) -> Value {
        let inputs: serde_json::Map<String, Value> = INPUTS.iter().enumerate()
            .map(|(i, name)| (name.to_string(), values.map_or(Value::Null, |v| json!(v[i]))))
            .collect();
        json!({"inputs": inputs})
    }

    fn next(&mut self, values: Option<Values>) -> Option<Value> {
        if self.pending {
            return None;
        }
        let needed = if let Some(values) = values {
            self.last != Some(values)
        } else {
            self.release_on_close && !self.release_failed
        };
        if !needed {
            return None;
        }
        self.pending = true;
        self.last = values;
        self.release_on_close = true;
        self.release_failed = false;
        Some(Self::params(values))
    }

    fn answered(&mut self, released: bool, accepted: bool) {
        self.pending = false;
        if released {
            self.release_on_close = !accepted;
            self.release_failed = !accepted;
        }
    }

    /// The last change may have reached the same game before its link broke.
    pub(super) fn lost(&mut self) {
        self.pending = false;
        self.last = None;
        self.release_failed = false;
    }

    pub(super) fn close(&mut self) -> Option<super::link::Call> {
        let old = std::mem::take(self);
        old.release_on_close.then(|| super::link::Call {
            method: HUD_INPUTS_SET.into(),
            params: Self::params(None),
            purpose: Purpose::SandboxHudHold(true),
        })
    }
}

impl Play {
    pub(super) fn drive_sandbox_hold(&mut self, app: &mut crate::App) {
        let desk = &mut app.sandbox_design;
        desk.hold_in_game &= self.is_paired();
        if self.hud_hold_off().is_some() {
            return;
        }
        let held = desk.hold_in_game
            && desk.mode == crate::ui::sandbox::Mode::Design
            && crate::ui::sandbox::editing(app);
        app.sandbox_design.hold_in_game = held;
        let values = held.then(|| {
            let frame = crate::ui::sandbox::playback::state(app);
            INPUTS.map(|n| frame.input(n).0)
        });
        if let Some(params) = self.sandbox_hold.next(values) {
            self.call(HUD_INPUTS_SET, params, Purpose::SandboxHudHold(!held));
        }
    }

    pub(super) fn sandbox_hold_answer(
        &mut self,
        app: &mut crate::App,
        released: bool,
        result: Result<Value, agent_proto::RpcError>,
    ) {
        self.sandbox_hold.answered(released, result.is_ok());
        if let Err(why) = result {
            if !released {
                app.sandbox_design.hold_in_game = false;
            }
            app.error(format!("HUD preview: {}", why.message));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sandbox_hold_sends_changes_and_releases_only_its_inputs() {
        let mut hold = SandboxHold::default();
        let initial = [0.65, 0.75, 2.0, 1.0, 0.0, 0.4, 1.0];
        let first = hold.next(Some(initial)).unwrap();
        assert_eq!(first["inputs"]["16"], json!(0.65f32));
        assert!(hold.next(None).is_none());
        hold.answered(false, true);
        assert!(hold.next(Some(initial)).is_none());

        let mut changed = initial;
        changed[0] = 0.43;
        assert_eq!(hold.next(Some(changed)).unwrap()["inputs"]["16"], json!(0.43f32));
        // A dropped reply could mean the game applied the last change.
        hold.lost();
        let release = hold.next(None).unwrap();
        assert!(release.get("clear").is_none());
        assert_eq!(release["inputs"].as_object().unwrap().len(), INPUTS.len());
        assert!(release["inputs"].as_object().unwrap().values().all(Value::is_null));
        hold.answered(true, true);
        assert!(hold.next(None).is_none());
        assert!(hold.close().is_none());

        hold.next(Some(initial)).unwrap();
        assert_eq!(hold.close().unwrap().params, release);
    }
}
