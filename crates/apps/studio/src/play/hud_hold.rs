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
