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
//!
//! The bake beside the game runs with `--gpu-share low` and reads the
//! game's frame times from a pressure file: the window reports each frame
//! it shows ([`frame_shown`]), and the rebake writes [`pressure_line`] of
//! [`FrameWindow`]'s numbers for the child (`light_bake::pace`).

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The method: plan the bake and start it beside the running game (or,
/// with `restart`, hand it off and close the window) ([`RebakeParams`],
/// [`RebakeReply`]). An act.
pub const REBAKE: &str = "lighting.rebake";

/// Stops the running bake: its child process is killed and the BSPs it
/// held on retail lightmaps go back to what they drew before. An act, no
/// params.
pub const REBAKE_CANCEL: &str = "lighting.rebake.cancel";

/// The rebuild at launch: `{"pause": true}` stops its bake under way,
/// `{"pause": false}` carries on; the answer is `lighting.state`'s
/// `rebuild`. An act.
pub const REBUILD: &str = "lighting.rebuild";

/// Live light only: `{"on": true}` holds Lighting Dynamic on its live,
/// no-bake path (the live sun, the sky term and any live bounce file
/// already there; the bounce bake is never started), `{"on": false}` lets
/// it bake again; no params reads. The answer is `{"live_only": bool}`;
/// `lighting.state`'s `dynamic.live_only` says it too. Studio's editor
/// games start with it on (`h2 play --editor-live-only`). An act.
pub const LIVE_ONLY: &str = "lighting.live_only";

static REBUILD_OFFERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// `h2 play` offers the rebuild at launch: the player's own launch bakes
/// the maps that need it when `lighting.background_rebuild` is on (it is
/// off by default). `h2 serve`, `h2 run` and lab jobs don't, unless
/// `H2_LIGHTING_BACKGROUND_REBUILD=on` (`level_light::auto_rebake::opted_in`).
pub fn offer_rebuild() {
    REBUILD_OFFERED.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Whether `h2 play` [`offer_rebuild`]ed.
pub fn rebuild_offered() -> bool {
    REBUILD_OFFERED.load(std::sync::atomic::Ordering::SeqCst)
}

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
    /// <map> --bsp N --memory low --gpu-share low --disc --data --out`.
    /// `--memory low` holds one 384 MiB page group at a time, so the bake's
    /// GPU memory stays at the bake's smallest budget beside the game's;
    /// `--gpu-share low` paces its GPU work so the game keeps its frames.
    pub fn bake_args(&self, map: &str, bsp: u16) -> Vec<std::ffi::OsString> {
        self.bake_args_with(map, bsp, "low", false)
    }

    /// [`BakeEnv::bake_args`] at GPU share `share` (`full`, `low` or
    /// `menu`), with `--resume` when `resume`: the rebuild at launch bakes
    /// at `menu` in the menus, and keeps a bundle of the BSP's state that
    /// another bake wrote meanwhile (docs/engine/native-render/lighting/gpu-lightmaps.md,
    /// "Rebuild at launch"). The `menu` share runs `--memory balanced`
    /// ([`memory_for`]); the others `low`.
    pub fn bake_args_with(&self, map: &str, bsp: u16, share: &str, resume: bool) -> Vec<std::ffi::OsString> {
        let bsp = bsp.to_string();
        let mut a: Vec<std::ffi::OsString> =
            ["lighting", "lightmaps", map, "--bsp", bsp.as_str(), "--memory", memory_for(share), "--gpu-share", share]
                .map(std::ffi::OsString::from)
                .to_vec();
        if resume {
            a.push("--resume".into());
        }
        for (flag, path) in [("--disc", &self.disc), ("--data", &self.data), ("--out", &self.out)] {
            a.push(flag.into());
            a.push(path.clone().into());
        }
        a
    }
}

/// The `--memory` profile a bake at GPU share `share` runs: a menu draws
/// little, so its bake takes `balanced` (768 MiB page groups, the next
/// group's shading beside the paths); beside a level it holds `low`.
pub fn memory_for(share: &str) -> &'static str {
    if share == "menu" { "balanced" } else { "low" }
}

/// The frames the game showed over the last [`FrameWindow::SPAN`], by
/// when (any clock, one for all calls): the game's pace before a bake
/// ([`FrameWindow::median_ms`]) and now ([`FrameWindow::recent_ms`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrameWindow {
    shown: std::collections::VecDeque<Duration>,
}

impl FrameWindow {
    /// How far back the window holds frames.
    pub const SPAN: Duration = Duration::from_secs(2);
    /// The "recent" of [`FrameWindow::recent_ms`].
    pub const RECENT: Duration = Duration::from_millis(500);
    /// No frame shown for this long: the game is not drawing (hidden,
    /// minimised) and says nothing.
    pub const IDLE: Duration = Duration::from_secs(2);

    pub const fn new() -> Self {
        Self { shown: std::collections::VecDeque::new() }
    }

    /// A frame was shown at `at`.
    pub fn shown(&mut self, at: Duration) {
        while self.shown.front().is_some_and(|&t| at.saturating_sub(t) > Self::SPAN) {
            self.shown.pop_front();
        }
        self.shown.push_back(at);
    }

    /// The intervals between the frames held, oldest first.
    fn intervals(&self) -> impl Iterator<Item = (Duration, Duration)> + '_ {
        self.shown.iter().zip(self.shown.iter().skip(1)).map(|(&a, &b)| (b, b.saturating_sub(a)))
    }

    /// The game's frame interval now, in ms: the mean of the intervals
    /// ending in the last [`FrameWindow::RECENT`] (the last interval when
    /// none did), or the time since the last frame where that is longer.
    /// `None` with fewer than two frames, or none for [`FrameWindow::IDLE`].
    pub fn recent_ms(&self, now: Duration) -> Option<f32> {
        let last = *self.shown.back()?;
        let since = now.saturating_sub(last);
        if since > Self::IDLE || self.shown.len() < 2 {
            return None;
        }
        let from = now.saturating_sub(Self::RECENT);
        let recent: Vec<Duration> = self.intervals().filter(|&(end, _)| end >= from).map(|(_, d)| d).collect();
        let mean = if recent.is_empty() {
            self.intervals().last().map_or(Duration::ZERO, |(_, d)| d)
        } else {
            recent.iter().sum::<Duration>() / recent.len() as u32
        };
        Some(mean.max(since).as_secs_f32() * 1000.0)
    }

    /// The median interval over the window, in ms: the game's pace when a
    /// bake starts. `None` with fewer than two frames.
    pub fn median_ms(&self) -> Option<f32> {
        let mut d: Vec<Duration> = self.intervals().map(|(_, d)| d).collect();
        if d.is_empty() {
            return None;
        }
        d.sort();
        Some(d[d.len() / 2].as_secs_f32() * 1000.0)
    }
}

static FRAMES: Mutex<FrameWindow> = Mutex::new(FrameWindow::new());
static EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

fn since_epoch() -> Duration {
    EPOCH.get_or_init(std::time::Instant::now).elapsed()
}

/// The window showed a new game frame (`app::shell`).
pub fn frame_shown() {
    let at = since_epoch();
    FRAMES.lock().unwrap_or_else(|e| e.into_inner()).shown(at);
}

/// The game's frame interval now and over the window, in ms
/// ([`FrameWindow::recent_ms`], [`FrameWindow::median_ms`]).
pub fn frame_times() -> (Option<f32>, Option<f32>) {
    let now = since_epoch();
    let w = FRAMES.lock().unwrap_or_else(|e| e.into_inner());
    (w.recent_ms(now), w.median_ms())
}

/// The pressure file's line (`light_bake::pace::Pressure` reads it):
/// `h2-bake-pressure <written unix ms> <recent ms|-> <baseline ms|->`.
pub fn pressure_line(written_unix_ms: u64, recent_ms: Option<f32>, baseline_ms: Option<f32>) -> String {
    let ms = |v: Option<f32>| v.filter(|v| v.is_finite()).map_or("-".to_owned(), |v| format!("{v:.2}"));
    format!("h2-bake-pressure {written_unix_ms} {} {}\n", ms(recent_ms), ms(baseline_ms))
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
            [
                "lighting", "lightmaps", "ascension", "--bsp", "2", "--memory", "low", "--gpu-share", "low", "--disc", "/d.iso", "--data",
                "/data", "--out", "/img"
            ]
        );
        let auto: Vec<String> = env.bake_args_with("ascension", 0, "full", true).iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(
            auto[..10],
            ["lighting", "lightmaps", "ascension", "--bsp", "0", "--memory", "low", "--gpu-share", "full", "--resume"]
        );
        assert_eq!(auto.len(), 16);
        let menu: Vec<String> = env.bake_args_with("ascension", 0, "menu", true).iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(
            menu[..10],
            ["lighting", "lightmaps", "ascension", "--bsp", "0", "--memory", "balanced", "--gpu-share", "menu", "--resume"]
        );
        assert_eq!((memory_for("low"), memory_for("full"), memory_for("menu")), ("low", "low", "balanced"));
        // An old reply (no `started`) still reads.
        let r: RebakeReply = serde_json::from_value(json!({"closing": true, "map": "a", "bsps": [0], "commands": []})).unwrap();
        assert!(r.closing && !r.started);
    }

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    /// The window's pace: the median before a bake, the mean of the last
    /// half second now, the time since the last frame when the game stalls,
    /// and nothing from a game that stopped drawing.
    #[test]
    fn the_frame_window_says_the_games_pace() {
        let mut w = FrameWindow::new();
        assert_eq!((w.recent_ms(ms(0)), w.median_ms()), (None, None));
        for i in 0..60 {
            w.shown(ms(i * 17));
        }
        let now = ms(59 * 17);
        assert!((w.median_ms().unwrap() - 17.0).abs() < 0.01);
        assert!((w.recent_ms(now).unwrap() - 17.0).abs() < 0.01);
        // Older than the span is dropped.
        assert!(w.shown.len() <= (FrameWindow::SPAN.as_millis() / 17 + 2) as usize);
        // A bake that starves the GPU: frames 620 ms apart.
        let mut t = now;
        for _ in 0..3 {
            t += ms(620);
            w.shown(t);
        }
        assert!((w.recent_ms(t).unwrap() - 620.0).abs() < 0.01);
        // A stall reads as the time since the last frame.
        assert!((w.recent_ms(t + ms(900)).unwrap() - 900.0).abs() < 0.01);
        // A game not drawing for two seconds says nothing.
        assert_eq!(w.recent_ms(t + ms(2100)), None);
    }

    #[test]
    fn the_pressure_line_has_its_tag_time_and_frames() {
        assert_eq!(pressure_line(1234, Some(41.5), Some(16.666)), "h2-bake-pressure 1234 41.50 16.67\n");
        assert_eq!(pressure_line(5, None, Some(f32::NAN)), "h2-bake-pressure 5 - -\n");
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
