//! `lighting.rebake` (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "Rebake from the game"): wire types and process-wide slots of the
//! rebake asked for in the game.
//!
//! The game bakes nothing in its own process. By default it runs
//! `h2 lighting lightmaps` as a background child process with this start's
//! [`BakeEnv`] (the `h2` binary, disc, data root and image, which `h2 play`,
//! `h2 run` and `h2 serve` [`set_env`] before the run) and swaps the new
//! bundle in when it ends (`game_render::rebake_job`). With `restart: true`
//! it hands the bake to the `h2 play` that started it instead, the
//! fallback that closes the game:
//!
//! ```text
//!  debug menu / h2 agent     the game (lighting.rebake)          h2 play
//!  ---------------------     --------------------------          -------
//!  Rebake ---------------->  plans the map's BSPs
//!                            default: rebake_job::start (child process,
//!                              the game keeps running)
//!  {restart: true} ------->  checks h2 play offered the loop
//!                            [`request`]s the [`Handoff`]
//!                            closes the window (host.quit) -->   the run returns
//!                                                                [`take`]s the handoff
//!                                                                runs `h2 lighting lightmaps`
//!                                                                starts itself again on the level
//! ```
//!
//! [`offer`] is `h2 play`'s promise that it reads the handoff slot after
//! the run. Wire types and the slots only; no game dependencies.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// The method: plan the bake and start it beside the running game (or,
/// with `restart`, hand it off and close the window) ([`RebakeParams`],
/// [`RebakeReply`]). An act.
pub const REBAKE: &str = "lighting.rebake";

/// Stops the running bake: its child process is killed and the BSPs it
/// held on retail lightmaps go back to what they drew before. An act, no
/// params.
pub const REBAKE_CANCEL: &str = "lighting.rebake.cancel";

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
    /// The fallback: close the game, bake with it gone and start it again
    /// (`h2 play` only). Default: bake beside the running game.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub restart: bool,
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

/// `lighting.rebake`'s answer: the bake started beside the game
/// (`started`), or, with `restart`, the window is closing (`closing`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RebakeReply {
    pub closing: bool,
    #[serde(default)]
    pub started: bool,
    pub map: String,
    pub bsps: Vec<u16>,
    /// What `h2 play` runs, in order.
    pub commands: Vec<String>,
}

/// Where a bake started from the game finds what it bakes with: the `h2`
/// binary and this start's disc, data root and image directory (`--out`),
/// as `h2 lighting lightmaps --disc --data --out` takes them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BakeEnv {
    pub exe: PathBuf,
    pub disc: PathBuf,
    pub data: PathBuf,
    pub out: PathBuf,
    /// The game code tier this start runs (`clang`, `fast`), set as the
    /// bake's `H2_TIER` so its boot to the game's files takes the module
    /// already built rather than building another; `None` leaves the
    /// environment's.
    pub tier: Option<String>,
}

impl BakeEnv {
    /// This process's binary (the `h2` that runs the game) with the start's
    /// paths; `None` when the binary can't be found.
    pub fn of_this_process(disc: PathBuf, data: PathBuf, out: PathBuf, tier: Option<&str>) -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        Some(Self { exe, disc, data, out, tier: tier.map(str::to_owned) })
    }

    /// `h2`'s arguments for one BSP's bake of `map`: `lighting lightmaps
    /// <map> --bsp N --memory low --disc --data --out`. `--memory low`
    /// holds one 384 MiB page group at a time, so the bake's GPU memory
    /// stays at the bake's smallest budget beside the game's.
    pub fn bake_args(&self, map: &str, bsp: u16) -> Vec<std::ffi::OsString> {
        let bsp = bsp.to_string();
        let mut a: Vec<std::ffi::OsString> =
            ["lighting", "lightmaps", map, "--bsp", bsp.as_str(), "--memory", "low"].map(std::ffi::OsString::from).to_vec();
        for (flag, path) in [("--disc", &self.disc), ("--data", &self.data), ("--out", &self.out)] {
            a.push(flag.into());
            a.push(path.clone().into());
        }
        a
    }
}

static ENV: Mutex<Option<BakeEnv>> = Mutex::new(None);

/// This start's [`BakeEnv`]: `h2 play`, `h2 run` and `h2 serve` set it
/// before the run, so a rebake asked in the game can bake beside it.
pub fn set_env(env: BakeEnv) {
    *ENV.lock().unwrap_or_else(|e| e.into_inner()) = Some(env);
}

/// The [`BakeEnv`] set at start, if any.
pub fn env() -> Option<BakeEnv> {
    ENV.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Why a rebake can't run beside this game.
pub const NO_ENV: &str = "this game was not started by h2 play, h2 run or h2 serve, so it does not know \
                          the h2 binary, disc and image to bake with; run the bake command";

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

/// Why a rebake with `restart` can't be asked for here.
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
        assert!(!p.restart, "the default bakes beside the game");
        let p: RebakeParams = serde_json::from_value(json!({"restart": true})).unwrap();
        assert!(p.restart);
    }

    #[test]
    fn a_bake_beside_the_game_takes_this_starts_paths_and_the_low_memory_profile() {
        let env = BakeEnv { exe: "/b/h2".into(), disc: "/d.iso".into(), data: "/data".into(), out: "/img".into(), tier: None };
        let args: Vec<String> = env.bake_args("ascension", 2).iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(
            args,
            ["lighting", "lightmaps", "ascension", "--bsp", "2", "--memory", "low", "--disc", "/d.iso", "--data", "/data", "--out", "/img"]
        );
        // An old reply (no `started`) still reads.
        let r: RebakeReply = serde_json::from_value(json!({"closing": true, "map": "a", "bsps": [0], "commands": []})).unwrap();
        assert!(r.closing && !r.started);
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
