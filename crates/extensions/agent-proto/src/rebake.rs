//! The launch rebuild's wire names and process-wide slots
//! (docs/engine/native-render/lighting/gpu-lightmaps.md, "Rebuild at
//! launch"): the pause method, the offer `h2 play` makes, and the
//! [`BakeEnv`] a child `h2` process (the import of a converted level's own
//! lighting) runs with. Wire types and the slots only; no game dependencies.
//!
//! Retail maps are never rebaked: the game draws each map's shipped
//! lightmaps as they are.

use std::path::PathBuf;
use std::sync::Mutex;

/// The rebuild at launch: `{"pause": true}` stops its import under way,
/// `{"pause": false}` carries on; the answer is `lighting.state`'s
/// `rebuild`. An act.
pub const REBUILD: &str = "lighting.rebuild";

static REBUILD_OFFERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `h2 play` offers the rebuild at launch: the player's own launch imports
/// the converted levels' lighting that is missing when
/// `lighting.background_rebuild` is on. `h2 serve`, `h2 run` and lab jobs
/// don't, unless `H2_LIGHTING_BACKGROUND_REBUILD=on`
/// (`level_light::auto_rebake::opted_in`).
pub fn offer_rebuild() {
    REBUILD_OFFERED.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Whether `h2 play` [`offer_rebuild`]ed.
pub fn rebuild_offered() -> bool {
    REBUILD_OFFERED.load(std::sync::atomic::Ordering::SeqCst)
}

/// Where a child process started from the game finds what it runs with:
/// the `h2` binary and this start's disc, data root and image directory
/// (`--out`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BakeEnv {
    pub exe: PathBuf,
    pub disc: PathBuf,
    pub data: PathBuf,
    pub out: PathBuf,
    /// The game code tier this start runs (`clang`, `fast`), set as the
    /// child's `H2_TIER` so its boot to the game's files takes the module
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
}

static ENV: Mutex<Option<BakeEnv>> = Mutex::new(None);

/// This start's [`BakeEnv`]: `h2 play`, `h2 run` and `h2 serve` set it
/// before the run, so the launch rebuild can run a child beside it.
pub fn set_env(env: BakeEnv) {
    *ENV.lock().unwrap_or_else(|e| e.into_inner()) = Some(env);
}

/// The [`BakeEnv`] set at start, if any.
pub fn env() -> Option<BakeEnv> {
    ENV.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
