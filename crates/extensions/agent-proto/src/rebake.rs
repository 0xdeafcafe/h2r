//! `lighting.rebake` (docs/rewrites/native-render/lighting/gpu-lightmaps.md,
//! "Rebake from the game"): the game never bakes lightmaps, so a rebake
//! asked for in the game is a handoff to the `h2 play` that started it.
//!
//! ```text
//!  debug menu / h2 agent          the game (lighting.rebake)        h2 play
//!  ---------------------          --------------------------        -------
//!  Rebake  ------------------->   checks h2 play offered the loop
//!                                 plans the map's BSPs and level
//!                                 [`request`]s the [`Handoff`]
//!                                 closes the window (host.quit) -->  the run returns
//!                                                                    [`take`]s the handoff
//!                                                                    runs `h2 lighting lightmaps`
//!                                                                    per BSP, output on the terminal
//!                                                                    starts itself again on the level
//! ```
//!
//! The handoff is a process-wide slot, not a file: the window closes and
//! the run returns in the same process that baked nothing, and the bake
//! runs as a child process with the game gone. [`offer`] is `h2 play`'s
//! promise that it reads the slot after the run; without it the method
//! refuses and names the command to run by hand. Wire types and the slot
//! only; no game dependencies.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// The method: plan, hand off, close the window ([`RebakeParams`],
/// [`RebakeReply`]). An act.
pub const REBAKE: &str = "lighting.rebake";

/// `lighting.rebake`'s params.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RebakeParams {
    /// Every loaded BSP of the map, current ones too. Default: only the
    /// BSPs that draw a stale bundle or retail lightmaps.
    pub all: bool,
    /// Only this BSP (loaded or not).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bsp: Option<u16>,
    /// The campaign difficulty to come back on (`easy`, `normal`, `heroic`,
    /// `legendary`). Default: the one `h2 play` was started with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<String>,
}

/// What the game hands `h2 play`: what to bake, and where to come back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Handoff {
    /// The map as `h2 lighting lightmaps` and `h2 play --level` take it
    /// (`03a_oldmombasa`, `ascension`).
    pub map: String,
    /// The BSPs to bake, one bake each.
    pub bsps: Vec<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub difficulty: Option<String>,
}

impl Handoff {
    /// The `h2` arguments of each bake, in order, before `h2 play`'s own
    /// `--disc`, `--data` and `--out`.
    pub fn bake_args(&self) -> Vec<Vec<String>> {
        self.bsps
            .iter()
            .map(|b| {
                ["lighting", "lightmaps", &self.map, "--bsp", &b.to_string()]
                    .map(str::to_owned)
                    .to_vec()
            })
            .collect()
    }

    /// Each bake as a command line (`h2 lighting lightmaps ascension --bsp 1`).
    pub fn commands(&self) -> Vec<String> {
        self.bake_args().iter().map(|a| format!("h2 {}", a.join(" "))).collect()
    }
}

/// `lighting.rebake`'s answer: the window is closing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RebakeReply {
    pub closing: bool,
    pub map: String,
    pub bsps: Vec<u16>,
    /// What `h2 play` runs, in order.
    pub commands: Vec<String>,
}

struct Slot {
    offered: bool,
    pending: Option<Handoff>,
}

static SLOT: Mutex<Slot> = Mutex::new(Slot { offered: false, pending: None });

fn slot() -> std::sync::MutexGuard<'static, Slot> {
    SLOT.lock().unwrap_or_else(|e| e.into_inner())
}

/// `h2 play` reads the slot after the run, bakes and starts again.
pub fn offer() {
    slot().offered = true;
}

/// Whether a rebake can come back: `h2 play` [`offer`]ed the loop.
pub fn offered() -> bool {
    slot().offered
}

/// Why a rebake can't be asked for here, or `None` when it can.
pub const NOT_OFFERED: &str = "only h2 play can close the game, bake and start it again; \
                               close the game and run the bake command";

/// The game asks for `h`; a later request replaces it.
pub fn request(h: Handoff) {
    slot().pending = Some(h);
}

/// The request is withdrawn (the window would not close).
pub fn cancel() {
    slot().pending = None;
}

/// `h2 play`, after the run: the request, once.
pub fn take() -> Option<Handoff> {
    slot().pending.take()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn params_default_to_the_stale_bsps_and_refuse_unknown_keys() {
        let p: RebakeParams = serde_json::from_value(json!({})).unwrap();
        assert_eq!(p, RebakeParams::default());
        let p: RebakeParams = serde_json::from_value(json!({"all": true, "difficulty": "heroic"})).unwrap();
        assert!(p.all);
        assert_eq!(p.difficulty.as_deref(), Some("heroic"));
        assert!(serde_json::from_value::<RebakeParams>(json!({"now": true})).is_err());
    }

    #[test]
    fn a_handoff_is_one_bake_per_bsp() {
        let h = Handoff { map: "ascension".into(), bsps: vec![0, 2], difficulty: None };
        assert_eq!(h.commands(), ["h2 lighting lightmaps ascension --bsp 0", "h2 lighting lightmaps ascension --bsp 2"]);
        assert_eq!(h.bake_args()[1], ["lighting", "lightmaps", "ascension", "--bsp", "2"]);
    }

    #[test]
    fn the_slot_hands_one_request_over_once() {
        // The process-wide slot: one test owns it.
        assert!(take().is_none());
        let h = Handoff { map: "a".into(), bsps: vec![1], difficulty: None };
        request(h.clone());
        cancel();
        assert!(take().is_none(), "withdrawn");
        request(h.clone());
        assert_eq!(take(), Some(h));
        assert!(take().is_none(), "once");
        offer();
        assert!(offered());
    }
}
