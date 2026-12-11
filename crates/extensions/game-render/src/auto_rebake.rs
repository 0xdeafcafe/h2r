//! The rebuild at launch (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "Rebuild at launch"): with `BakeEnv` set and the `lighting.background_rebuild`
//! setting on, the first frame starts a thread that reads every disc map's
//! BSPs' state hashes, and when some have no bundle of their state, bakes
//! them, two at a time in the menus, through the rebake beside the game (`rebake_job`),
//! the loaded map first. A converted level (`level_light::auto_rebake::ImportSource`,
//! registered by its game) whose own lightmap import is missing or outdated
//! is imported again first, by a child `h2 import ... --lightmaps-only`, and
//! its BSPs are scanned and baked after it. The main menu shows a card with why, the bar, the
//! map and the time left; a level shows a corner line now and then.
//!
//! ```text
//!  frame start ──> phase (menu, loading, playing, cutscene); the first one starts:
//!  thread "rebuild" ──> scan: native_map::open each map, its BSPs' state hashes,
//!                         the bundle of each kept? (auto_rebake::keeps)
//!                       none missing ──> Current: nothing drawn
//!                       a converted level's import missing or outdated ──> its Import item first
//!                         (child process; its BSPs are scanned and queued when it ends)
//!                       per BSP: rebake_job::start_slot(--gpu-share by phase, --resume), 2 in the menus, 1 loading
//!                         the bakes when a level starts ──> both stopped, queued first in order
//!                         paused / setting off ──> stopped, queued first again
//!                       all ended ──> "Lighting updated" once
//!  views end ──> the card (main menu) or the corner line (a level), on the overlay
//! ```
//!
//! The pure parts (the plan, the order, the share, the progress, the card
//! and the corner line) are `level_light::auto_rebake`'s.
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use agent_proto::rebake::{BakeEnv, Handoff};
use frame_scene::{ClipRect, Overlay, OverlayBlend};
use guest_layout::GuestMemory;
use hooks::render_rows::At;
use hooks::{Builder, Feature, Manifest};
use level_light::auto_rebake::{self as auto, Bundle, Converted, Corner, ImportSource, Item, Kind, Level, Outcome, Phase, Run, Scanned};
use level_packs::lightmap_recipe::Tier;
use serde_json::{Value, json};

use crate::rebake_job::{self, Opts, State};

pub const ID: &str = "lighting-rebuild";

/// How often the thread looks at the bake and the game's phase.
const POLL: Duration = Duration::from_millis(250);

/// Where the rebuild stands.
#[derive(Clone, Debug, PartialEq)]
enum Status {
    /// Not started: no frame yet, no `BakeEnv`, or the setting off at launch.
    Idle,
    /// Reading the maps' state hashes: maps read of all.
    Scanning { read: usize, total: usize },
    /// Every BSP has the bundle of its state: nothing runs.
    Current,
    Running(Run),
    /// The scan could not list the disc's maps.
    Failed(String),
}

struct Auto {
    status: Status,
    corner: Corner,
    phase: Phase,
}

static AUTO: Mutex<Auto> = Mutex::new(Auto { status: Status::Idle, corner: Corner::new(), phase: Phase::Menu });
/// The setting (`lighting.background_rebuild`): off, its default, until
/// [`install_setting`] reads the store. It holds Dynamic's own bake too
/// ([`crate::dynamic_prep::frame`]).
static ENABLED: AtomicBool = AtomicBool::new(false);
/// [`install_setting`] read the store, so `ENABLED` follows it. Without
/// one (`h2 serve`, `h2 run`) the variable alone says ([`enabled`]).
static INSTALLED: AtomicBool = AtomicBool::new(false);
/// The thread was started.
static STARTED: AtomicBool = AtomicBool::new(false);
/// A game a tool holds at rest leaves the rebuild for Play: its scan and
/// bakes compete with the level's first frames, and nothing at rest reads
/// them (docs/apps/studio/notes/2026-12-07-game-boot-timeline.md).
static WAITS_FOR_PLAY: AtomicBool = AtomicBool::new(false);

/// The rebuild waits for the first mount of the simulation
/// (`game_core::sim_mount`), as the bots' nav worker does.
pub fn wait_for_play() {
    WAITS_FOR_PLAY.store(true, Ordering::SeqCst);
    game_core::sim_mount::on_next_mount(|| WAITS_FOR_PLAY.store(false, Ordering::SeqCst));
}

fn with<T>(f: impl FnOnce(&mut Auto) -> T) -> T {
    f(&mut AUTO.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Seconds since the first ask, the run's clock.
fn now() -> f64 {
    static BASE: OnceLock<Instant> = OnceLock::new();
    BASE.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Reads the setting now and follows its changes: off stops the bake
/// under way (it is queued first again), on carries on, or starts the
/// rebuild when it was off at launch.
pub fn install_setting(store: &Arc<settings::Store>) {
    ENABLED.store(crate::setting_defs::background_rebuild(store), Ordering::SeqCst);
    INSTALLED.store(true, Ordering::SeqCst);
    store.on_change(crate::setting_defs::BACKGROUND_REBUILD.key, |v| {
        ENABLED.store(!matches!(v, settings::Value::Int(0)), Ordering::SeqCst);
    });
}

/// Whether the game bakes on its own (`lighting.background_rebuild`,
/// off by default): the launch rebuild and Dynamic's own bake both wait
/// on it. With no store the variable alone turns it on, as the opt-in
/// reads it.
pub fn enabled() -> bool {
    if INSTALLED.load(Ordering::SeqCst) {
        return ENABLED.load(Ordering::SeqCst);
    }
    auto::opted_in(false, false, std::env::var(ENV).ok().as_deref())
}

/// A test sets the setting as a store would, with no store.
#[cfg(test)]
pub(crate) fn set_enabled_for_test(on: bool) {
    ENABLED.store(on, Ordering::SeqCst);
    INSTALLED.store(true, Ordering::SeqCst);
}

/// The game's phase from guest memory: a load running, a level (played or
/// in a cutscene), else the menus.
fn phase_of(mem: &dyn GuestMemory) -> Phase {
    if render_bridge::load_progress::snapshot().phase != render_bridge::load_progress::Phase::Idle {
        return Phase::Loading;
    }
    let mode = crate::level_boot::active_mode(&crate::layout_glue::ReadGm(mem));
    if !matches!(mode, Some(crate::level_boot::MODE_CAMPAIGN | crate::level_boot::MODE_MULTIPLAYER)) {
        return Phase::Menu;
    }
    // The byte the game itself asks (`0x0013cb40`): the cinematic globals' `+5`.
    let globals = mem.u32(guest_layout::global::CINEMATIC_GLOBALS.base).unwrap_or(0);
    let cinematic = globals != 0 && mem.u8(globals + 5).is_ok_and(|b| b != 0);
    if cinematic { Phase::Cinematic } else { Phase::Playing }
}

fn phase() -> Phase {
    with(|a| a.phase)
}

/// The first frame with a `BakeEnv` and the setting on starts the thread.
fn frame_start(mem: &dyn GuestMemory) {
    let phase = phase_of(mem);
    with(|a| a.phase = phase);
    if STARTED.load(Ordering::SeqCst) || !enabled() || WAITS_FOR_PLAY.load(Ordering::SeqCst) {
        return;
    }
    let Some(env) = agent_proto::rebake::env() else { return };
    if !opted_in() {
        return;
    }
    STARTED.store(true, Ordering::SeqCst);
    let spawned = std::thread::Builder::new().name("rebuild".into()).spawn(move || rebuild(env));
    if let Err(e) = spawned {
        with(|a| a.status = Status::Failed(format!("the rebuild's thread could not start ({e})")));
    }
}

/// The thread: the scan, then each BSP in turn.
fn rebuild(env: BakeEnv) {
    let levels = match crate::level_boot::disc_levels(&env.disc) {
        Ok(l) => l,
        Err(e) => {
            let why = format!("the disc's maps do not list ({e:#})");
            logging::info!(target: "native_world", "lighting rebuild: {why}");
            with(|a| a.status = Status::Failed(why));
            return;
        }
    };
    let levels: Vec<Level> = levels
        .into_iter()
        .map(|l| Level {
            kind: match l.kind {
                crate::level_boot::Kind::Campaign => Kind::Campaign,
                crate::level_boot::Kind::Multiplayer => Kind::Multiplayer,
            },
            name: l.name,
        })
        .collect();
    let listed = levels_list();
    let playing = crate::native_map::running_name();
    let (maps, unlisted) = auto::order(&levels, &listed, playing.as_deref());
    for map in &unlisted {
        logging::info!(target: "native_world", "lighting rebuild: {map} is not in the main menu's levels list; baked last, named by its file");
    }
    // The converted levels follow the disc's maps, though the list names none.
    let converted = auto::converted(&auto::import_sources(), &env.data);
    let maps = auto::with_converted(maps, &converted);
    let imports = auto::imports_needed(&converted);
    for c in &converted {
        logging::info!(
            target: "native_world",
            "lighting rebuild: {} ({}): {}",
            c.map,
            c.source.name(),
            if c.state == auto::ImportState::Missing { "its imported lighting is missing or outdated; imported first" } else { "its imported lighting is current" }
        );
    }
    with(|a| a.status = Status::Scanning { read: 0, total: maps.len() });
    let checkout = crate::native_map::checkout();
    let mut scanned = Vec::new();
    for (i, map) in maps.iter().enumerate() {
        // A level to import again has no scan yet: its bakes are fitted to the import.
        if !imports.iter().any(|m| m.map.eq_ignore_ascii_case(map)) {
            match scan_map(map, &checkout, &env.data, owner_of(&converted, map)) {
                Ok(s) => scanned.extend(s),
                Err(e) => logging::info!(target: "native_world", "lighting rebuild: {map}: not read ({e}); skipped"),
            }
        }
        with(|a| a.status = Status::Scanning { read: i + 1, total: maps.len() });
    }
    let items = auto::plan(true, &maps, &scanned, &imports);
    if items.is_empty() {
        logging::info!(target: "native_world", "lighting rebuild: every map's lightmaps are current");
        with(|a| a.status = Status::Current);
        return;
    }
    let mut run = Run::new(items);
    run.names = listed;
    logging::info!(
        target: "native_world",
        "lighting rebuild: {} steps (BSP bakes and imports) of {} maps have no lightmaps of their state; running them in the background",
        run.total,
        run.maps.len()
    );
    with(|a| a.status = Status::Running(run));
    drive(&env, &converted);
}

/// The source that owns converted level `map`.
fn owner_of<'a>(converted: &'a [Converted], map: &str) -> Option<&'a Arc<dyn ImportSource>> {
    converted.iter().find(|c| c.map.eq_ignore_ascii_case(map)).map(|c| &c.source)
}

/// Whether this launch rebuilds (`auto_rebake::opted_in`): `h2 play`
/// offers it (`agent_proto::rebake::offer_rebuild`) unless it is a lab job
/// (`H2_LAB_JOB_ID`); `H2_LIGHTING_BACKGROUND_REBUILD=on` turns it on anywhere.
fn opted_in() -> bool {
    let env = std::env::var(ENV).ok();
    auto::opted_in(agent_proto::rebake::rebuild_offered(), std::env::var_os("H2_LAB_JOB_ID").is_some(), env.as_deref())
}

/// The setting's variable, read again here for the opt-in.
const ENV: &str = "H2_LIGHTING_BACKGROUND_REBUILD";

/// The main menu's levels lists as the game shows them (`tags::ui_levels`):
/// the multiplayer list by its sort order, then the campaign's level
/// select in play order. A list that does not read is logged, and every
/// map is then baked by its stem after the listed ones.
fn levels_list() -> Vec<auto::Listed> {
    let (mut menu, _files) = match crate::native_map::open("mainmenu") {
        Ok(m) => m,
        Err(e) => {
            logging::info!(target: "native_world", "lighting rebuild: the main menu map does not open ({e}); maps are ordered and named by their files");
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    match tags::ui_levels::read_mp(&mut menu) {
        Ok(mut mp) => {
            // A stable sort: the list's own order breaks a tie.
            mp.sort_by_key(|l| l.sort);
            out.extend(mp.iter().filter_map(|l| {
                Some(auto::Listed { map: l.stem()?.to_owned(), name: l.name.clone(), kind: Kind::Multiplayer })
            }));
        }
        Err(e) => logging::info!(target: "native_world", "lighting rebuild: the multiplayer list does not read ({e}); those maps are named by their files"),
    }
    match tags::ui_levels::read_campaign(&mut menu) {
        Ok(campaign) => out.extend(campaign.iter().filter_map(|l| {
            Some(auto::Listed { map: l.stem()?.to_owned(), name: l.name.clone(), kind: Kind::Campaign })
        })),
        Err(e) => logging::info!(target: "native_world", "lighting rebuild: the campaign list does not read ({e}); those levels are named by their files"),
    }
    out
}

/// `map`'s BSPs with a lightmap and whether each has the bundle of its
/// state, read as the game's loader reads the map (`native_map::open`). A
/// converted level (`owner`) is baked fitted to its import, so its bundle is
/// named by the state of the import ([`ImportSource::import_hash`]); a BSP
/// with no import is left out.
fn scan_map(map: &str, checkout: &Path, root: &Path, owner: Option<&Arc<dyn ImportSource>>) -> Result<Vec<Scanned>, String> {
    let (mut level, _files) = crate::native_map::open(map).map_err(|e| e.to_string())?;
    let pairs = tags::lighting::bsp_lightmaps(&mut level).map_err(|e| format!("the BSP list ({e})"))?;
    let (name, map_checksum) = {
        let h = level.header();
        (h.name.clone(), h.checksum)
    };
    let mut out = Vec::new();
    for (i, (bsp_tag, ltmp)) in pairs.iter().enumerate() {
        if ltmp.is_none() {
            continue;
        }
        let bsp = u16::try_from(i).map_err(|_| "BSP index past u16".to_owned())?;
        let checksum = match tags::structure::StructureRender::read(&mut level, *bsp_tag) {
            Ok(s) => s.checksum,
            Err(e) => {
                logging::info!(target: "native_world", "lighting rebuild: {map} BSP {bsp}: the BSP does not read ({e}); skipped");
                continue;
            }
        };
        let (hash, recipe) = level_light::lightmap_state::expected_state(&mut level, &name, checksum, map_checksum, checkout, Some(root));
        let (Ok(hash), Some(recipe)) = (hash, recipe) else {
            // A state that can't be taken bakes no bundle the loader would take.
            logging::info!(target: "native_world", "lighting rebuild: {map} BSP {bsp}: its state hash is not known; skipped");
            continue;
        };
        let hash = match owner {
            None => hash,
            Some(o) => match o.import_hash(root, bsp, checksum) {
                Some(import) => level_packs::lightmap_recipe::fitted_state(hash, import),
                None => {
                    logging::info!(target: "native_world", "lighting rebuild: {map} BSP {bsp}: no import to fit to; skipped");
                    continue;
                }
            },
        };
        let path = level_packs::lightmap_bundle::path_for(root, &name, bsp, &hash);
        let bundle = if bundle_keeps(&path, recipe.tier) { Bundle::Current } else { Bundle::Missing };
        out.push(Scanned { map: map.to_owned(), bsp, bundle });
    }
    Ok(out)
}

/// Whether the bundle at `path` stands for a bake at `tier`
/// (`auto_rebake::keeps`): it reads, its tier is the bake's or higher, and
/// the live bounce beside it is its own.
fn bundle_keeps(path: &Path, tier: Tier) -> bool {
    use level_packs::live_bounce::LiveBounce;
    let manifest = level_packs::lightmap_bundle::Bundle::read_manifest(path).ok();
    let live = manifest
        .as_ref()
        .is_some_and(|m| LiveBounce::read(&LiveBounce::path_beside(path)).is_ok_and(|lb| lb.state_hash == m.state_hash));
    auto::keeps(manifest.as_ref().map(|m| m.tier.as_str()), live, tier)
}

/// Whether the run may start a bake now: the setting on and not paused.
fn going() -> bool {
    enabled() && with(|a| matches!(&a.status, Status::Running(r) if !r.paused))
}

fn with_run<T>(f: impl FnOnce(&mut Run) -> T) -> Option<T> {
    with(|a| match &mut a.status {
        Status::Running(r) => Some(f(r)),
        _ => None,
    })
}

/// How an import child ends: the exit, or the last lines it said.
enum Imported {
    Done,
    Failed(String),
    /// Stopped by the rebuild (paused, setting off).
    Stopped,
}

/// Runs `item`'s import (`ImportSource::import_args`) as a child `h2`, under
/// `nice` where the system has it, and waits for it, killing it when the
/// rebuild must not run (paused, the setting off).
fn import_one(env: &BakeEnv, source: &Arc<dyn ImportSource>, item: &Item) -> Imported {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};
    let nice = cfg!(unix) && Path::new(rebake_job::NICE_BIN).is_file();
    let mut c = if nice {
        let mut c = Command::new(rebake_job::NICE_BIN);
        c.args(["-n", rebake_job::NICE]).arg(&env.exe);
        c
    } else {
        Command::new(&env.exe)
    };
    c.args(source.import_args(&item.map, &env.disc, &env.data)).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(tier) = &env.tier {
        c.env("H2_TIER", tier);
    }
    let mut child = match c.spawn() {
        Ok(c) => c,
        Err(e) => return Imported::Failed(format!("the import did not start ({e})")),
    };
    // Both pipes are read to their end so the child never blocks on a full one;
    // the last lines are its reason when it fails.
    let tail = Arc::new(Mutex::new(std::collections::VecDeque::<String>::new()));
    let readers: Vec<_> = [
        child.stdout.take().map(|o| Box::new(o) as Box<dyn std::io::Read + Send>),
        child.stderr.take().map(|e| Box::new(e) as Box<dyn std::io::Read + Send>),
    ]
    .into_iter()
    .flatten()
    .map(|pipe| {
        let tail = tail.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(pipe).lines().map_while(Result::ok) {
                let mut t = tail.lock().unwrap_or_else(|e| e.into_inner());
                if t.len() == 6 {
                    t.pop_front();
                }
                t.push_back(line);
            }
        })
    })
    .collect();
    let status = loop {
        if !going() {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        match child.try_wait() {
            Ok(Some(s)) => break Some(Ok(s)),
            Ok(None) => std::thread::sleep(POLL),
            Err(e) => break Some(Err(e)),
        }
    };
    for r in readers {
        let _ = r.join();
    }
    match status {
        None => Imported::Stopped,
        Some(Ok(s)) if s.success() => Imported::Done,
        Some(Ok(s)) => {
            let said = tail.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect::<Vec<_>>().join(" | ");
            Imported::Failed(format!("the import ended with {s}: {said}"))
        }
        Some(Err(e)) => Imported::Failed(format!("the import's exit was not read ({e})")),
    }
}

/// An import's step of the run: the child, then the level's BSPs scanned and
/// queued after it (they are fitted to the import, so none was scanned before).
fn do_import(env: &BakeEnv, converted: &[Converted], item: &Item) {
    logging::info!(target: "native_world", "lighting rebuild: {} importing its own lighting", item.map);
    let outcome = match owner_of(converted, &item.map) {
        None => Outcome::Failed("no import source owns the level".into()),
        Some(source) => match import_one(env, source, item) {
            Imported::Stopped => Outcome::Stopped,
            Imported::Failed(why) => Outcome::Failed(why),
            Imported::Done => {
                match scan_map(&item.map, &crate::native_map::checkout(), &env.data, Some(source)) {
                    Ok(scanned) => {
                        let bakes: Vec<Item> =
                            scanned.iter().filter(|s| s.bundle == Bundle::Missing).map(|s| Item::bake(&item.map, s.bsp)).collect();
                        logging::info!(target: "native_world", "lighting rebuild: {} imported; {} BSPs to bake", item.map, bakes.len());
                        with_run(|r| r.extend(bakes));
                    }
                    Err(e) => logging::info!(target: "native_world", "lighting rebuild: {} imported; its BSPs are not read ({e}); none baked", item.map),
                }
                Outcome::Baked
            }
        },
    };
    if let Outcome::Failed(why) = &outcome {
        logging::info!(target: "native_world", "lighting rebuild: {} import failed ({why}); tried again at the next launch", item.map);
    }
    let t = now();
    with_run(|r| r.ended(item, outcome, t));
}

/// One BSP baking: its item in the run and its bake's process.
struct Live {
    item: Item,
    bake: Arc<rebake_job::Bake>,
    /// The rebuild stopped it (a level started, a pause, the setting off).
    stopping: bool,
}

/// Each step of the run: an import as a child process, alone, and the BSPs
/// as `rebake_job` bakes, as many at once as the phase allows
/// (`auto_rebake::slots_for`: two in the menus).
fn drive(env: &BakeEnv, converted: &[Converted]) {
    let mut live: Vec<Live> = Vec::new();
    loop {
        // The map the player loaded bakes next.
        if let Some(name) = crate::native_map::running_name() {
            with_run(|r| r.prefer(&name));
        }
        let p = phase();
        // What the bakes baking say, and whether they must stop.
        let restart = with_run(|r| {
            r.phase = p;
            r.restart_due(p)
        })
        .unwrap_or(false);
        let stop_all = restart || !going();
        for l in &mut live {
            if let Some((frac, left)) = l.bake.progress() {
                with_run(|r| r.progress(&l.item, frac, left));
            }
            if !l.stopping && stop_all && l.bake.running() {
                l.bake.stop();
                l.stopping = true;
            }
        }
        // The ones that ended.
        let mut i = 0;
        while i < live.len() {
            if live[i].bake.running() {
                i += 1;
                continue;
            }
            let l = live.remove(i);
            let (state, error) = l.bake.outcome();
            let outcome = match state {
                _ if l.stopping => Outcome::Stopped,
                // Cancelled by hand (`lighting.rebake.cancel`): the run waits
                // until it is resumed.
                State::Cancelled => {
                    with_run(|r| r.paused = true);
                    Outcome::Stopped
                }
                State::Failed => Outcome::Failed(error.unwrap_or_else(|| "the bake failed".into())),
                _ => Outcome::Baked,
            };
            let t = now();
            let failed = matches!(outcome, Outcome::Failed(_));
            let (map_done, disk_full, clean) = with_run(|r| {
                let map_done = r.ended(&l.item, outcome, t);
                let clean = !r.failed.iter().any(|(i, _)| i.map.eq_ignore_ascii_case(&l.item.map));
                (map_done, r.disk_full, clean)
            })
            .unwrap_or_default();
            if disk_full && failed {
                logging::warn!(target: "native_world", "lighting rebuild: paused, the disk is full ({} BSP {} goes first again once there is room)", l.item.map, l.item.bsp);
            } else if map_done && clean {
                logging::info!(target: "native_world", "lighting rebuild: {} has its new lightmaps", l.item.map);
            } else if map_done {
                logging::info!(target: "native_world", "lighting rebuild: {} ended with failed BSPs (tried again at the next launch)", l.item.map);
            }
        }
        if live.is_empty() && with_run(|r| r.finished()).unwrap_or(true) {
            break;
        }
        // A bake asked for by hand (`lighting.rebake`, Dynamic's own) goes first.
        if going() && !rebake_job::hand_running() {
            while let Some((item, share)) = with_run(|r| r.next(p, now())).flatten() {
                if item.is_import() {
                    do_import(env, converted, &item);
                    break;
                }
                let plan = Handoff { map: item.map.clone(), bsps: vec![item.bsp], difficulty: None };
                let hooks = rebake_job::Hooks { active: crate::lightmap_state::active, reload: crate::lightmap_state::reload_active };
                let opts = Opts { share: share.name(), resume: true, drop_caches: true };
                logging::info!(target: "native_world", "lighting rebuild: {} BSP {} at GPU share {} ({} baking)", item.map, item.bsp, share.name(), live.len() + 1);
                match rebake_job::start_slot(plan, env.clone(), hooks, opts) {
                    Ok(bake) => live.push(Live { item, bake, stopping: false }),
                    Err(e) => {
                        // Another bake took the slot first: this one goes again.
                        logging::info!(target: "native_world", "lighting rebuild: {} BSP {} did not start ({e})", item.map, item.bsp);
                        let t = now();
                        with_run(|r| r.ended(&item, Outcome::Stopped, t));
                        break;
                    }
                }
            }
        }
        std::thread::sleep(POLL);
    }
    let said = with_run(|r| (r.done, r.failed.len())).unwrap_or_default();
    logging::info!(target: "native_world", "lighting rebuild: done, {} BSPs ended, {} failed (tried again at the next launch)", said.0, said.1);
}

/// `lighting.rebuild`'s pause: `true` stops the bake under way (it goes
/// first again on resume), `false` carries on. Errs with no run.
pub(crate) fn set_paused(paused: bool) -> Result<(), String> {
    with_run(|r| {
        r.paused = paused;
        if !paused {
            r.disk_full = false;
        }
    })
    .ok_or_else(|| "no rebuild is running".to_owned())
}

/// `lighting.state`'s `rebuild`: the setting, where the rebuild stands,
/// and while it runs its progress across every BSP.
pub fn state() -> Value {
    let enabled = enabled();
    let env = agent_proto::rebake::env().is_some();
    with(|a| {
        let mut v = match &a.status {
            Status::Idle => {
                let s = if !env {
                    "no_env"
                } else if !opted_in() {
                    "not_offered"
                } else if !enabled {
                    "off"
                } else {
                    "idle"
                };
                json!({"state": s})
            }
            Status::Scanning { read, total } => json!({"state": "scanning", "maps_read": read, "maps_total": total}),
            Status::Current => json!({"state": "current"}),
            Status::Failed(why) => json!({"state": "failed", "error": why}),
            Status::Running(run) => {
                let mut v = run.json();
                if !enabled && !run.finished() {
                    v["state"] = json!("off");
                }
                v
            }
        };
        v["enabled"] = json!(enabled);
        v["phase"] = json!(a.phase.name());
        v["why"] = json!(auto::WHY);
        v
    })
}

// The draw: the game's body font on the overlay, in the menus' colours
// (`ui_kit`'s panel, `theater_ui::playback_page`'s track and fill).
const FONT: i16 = 1;
const CANVAS: [u32; 2] = [640, 480];
const PANEL: [f32; 4] = [12.0 / 255.0, 23.0 / 255.0, 39.0 / 255.0, 238.0 / 255.0];
const TRACK: [f32; 4] = [60.0 / 255.0, 78.0 / 255.0, 104.0 / 255.0, 1.0];
const FILL: [f32; 4] = [230.0 / 255.0, 238.0 / 255.0, 1.0, 1.0];
const BODY: [f32; 3] = [1.0, 1.0, 1.0];
const MUTED: [f32; 3] = [0.678_431, 0.764_706, 0.847_059];
/// The title-safe area's right and bottom edges, on the 640 x 480 canvas.
const RIGHT: f32 = 592.0;
const BOTTOM: f32 = 444.0;
const CARD_WIDTH: f32 = 300.0;
const PAD: f32 = 10.0;
const GAP: f32 = 6.0;
const BAR_HEIGHT: f32 = 6.0;

type Fonts = hud_edit::render::Fonts;

/// `text`'s glyphs from `left`, `top`, and its width and line height.
fn glyphs(fonts: &Fonts, text: &str, left: f32, top: f32) -> Option<(Vec<frame_scene::OverlayGlyph>, f32, f32)> {
    let (laid, line) = fonts.layout(FONT, text)?;
    let glyphs: Vec<frame_scene::OverlayGlyph> = laid
        .glyphs
        .iter()
        .filter(|g| g.width != 0 && g.height != 0)
        .map(|g| frame_scene::OverlayGlyph {
            index: g.index,
            rect: [
                left + g.x as f32,
                top + g.y as f32,
                left + (g.x + i64::from(g.width)) as f32,
                top + (g.y + i64::from(g.height)) as f32,
            ],
        })
        .collect();
    Some((glyphs, laid.width as f32, line as f32))
}

fn width(fonts: &Fonts, text: &str) -> f32 {
    fonts.layout(FONT, text).map_or(text.chars().count() as f32 * 6.0, |(l, _)| l.width as f32)
}

fn line_height(fonts: &Fonts) -> f32 {
    fonts.layout(FONT, "Ag").map_or(16.0, |(_, line)| line as f32)
}

/// `text` broken at spaces into lines no wider than `room`.
fn wrap(fonts: &Fonts, text: &str, room: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let candidate = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
        if !line.is_empty() && width(fonts, &candidate) > room {
            lines.push(std::mem::replace(&mut line, word.to_owned()));
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn put_text(o: &mut Overlay, fonts: &Fonts, text: &str, left: f32, top: f32, colour: [f32; 3], alpha: f32) {
    let Some((g, _, _)) = glyphs(fonts, text, left, top) else { return };
    if g.is_empty() {
        return;
    }
    let clip = ClipRect::full(o.size);
    let [r, gr, b] = colour;
    let _ = o.push_text_run(frame_scene::OverlayMaterial::text(FONT as u16), clip, [r, gr, b, alpha], &g);
}

fn put_fill(o: &mut Overlay, rect: [f32; 4], rgba: [f32; 4]) {
    if rect[2] - rect[0] < 0.5 || rect[3] - rect[1] < 0.5 {
        return;
    }
    let clip = ClipRect::full(o.size);
    let _ = o.push_fill(clip, rect, rgba, OverlayBlend::ALPHA);
}

/// The main menu's card, in the title-safe bottom right.
fn card_overlay(fonts: &Fonts, card: &auto::Card) -> Overlay {
    let room = CARD_WIDTH - 2.0 * PAD;
    let line = line_height(fonts);
    let why = wrap(fonts, &card.why.join(" "), room);
    let height = 2.0 * PAD + line * (4 + why.len()) as f32 + GAP + 2.0 * GAP + BAR_HEIGHT;
    let (left, top) = (RIGHT - CARD_WIDTH, BOTTOM - height);
    let mut o = Overlay::new(CANVAS);
    put_fill(&mut o, [left, top, RIGHT, BOTTOM], PANEL);
    let x = left + PAD;
    let mut y = top + PAD;
    put_text(&mut o, fonts, &card.title, x, y, BODY, 1.0);
    y += line + GAP;
    for l in &why {
        put_text(&mut o, fonts, l, x, y, MUTED, 1.0);
        y += line;
    }
    y += GAP;
    put_fill(&mut o, [x, y, x + room, y + BAR_HEIGHT], TRACK);
    put_fill(&mut o, [x, y, x + room * card.bar.clamp(0.0, 1.0), y + BAR_HEIGHT], FILL);
    y += BAR_HEIGHT + GAP;
    put_text(&mut o, fonts, &card.map_line, x, y, BODY, 1.0);
    y += line;
    put_text(&mut o, fonts, &card.time_line, x, y, MUTED, 1.0);
    y += line;
    let prompt = format!("{} in Settings > Video", card.prompt);
    put_text(&mut o, fonts, &prompt, x, y, MUTED, 1.0);
    o
}

/// The corner line: in a level, bare text in the bottom right; in the
/// menus (the done notice), on a plate where the card was.
fn line_overlay(fonts: &Fonts, line: &auto::Line, plate: bool) -> Overlay {
    let w = width(fonts, &line.text);
    let h = line_height(fonts);
    let (left, top) = (RIGHT - w - if plate { PAD } else { 0.0 }, BOTTOM - h - if plate { PAD } else { 0.0 });
    let mut o = Overlay::new(CANVAS);
    if plate {
        put_fill(&mut o, [left - PAD, top - PAD, RIGHT, BOTTOM], [PANEL[0], PANEL[1], PANEL[2], PANEL[3] * line.alpha]);
    }
    let colour = if plate { BODY } else { MUTED };
    put_text(&mut o, fonts, &line.text, left, top, colour, line.alpha);
    o
}

/// The views ended: the card on the main menu, the corner line in a level.
fn draw(mem: &mut dyn GuestMemory) {
    let t = now();
    let enabled = enabled();
    let (card, line, phase) = with(|a| {
        let phase = a.phase;
        let Status::Running(run) = &a.status else { return (None, None, phase) };
        let mut shown = run.clone();
        shown.paused |= !enabled;
        let card = if phase == Phase::Menu { auto::card(&shown) } else { None };
        let line = a.corner.tick(t, phase, run.percent(), run.maps_finished, run.finished());
        (card, line, phase)
    });
    if card.is_none() && line.is_none() {
        return;
    }
    let Some(fonts) = crate::hud_overlay::fonts() else { return };
    let overlay = match (&card, &line) {
        (Some(c), _) => card_overlay(&fonts, c),
        (None, Some(l)) => line_overlay(&fonts, l, phase == Phase::Menu),
        (None, None) => return,
    };
    if overlay.items.is_empty() {
        return;
    }
    if let Err(why) = crate::hud_overlay::place_string(mem, overlay, frame_scene::ViewSlot::Ui) {
        render_bridge::gap::once(format_args!("lighting rebuild: the card is not drawn ({why})"));
    }
}

/// The rebuild's rows: the phase and the start at each frame's start, the
/// card or the corner line when the views end.
pub struct LightingRebuild;

impl Feature for LightingRebuild {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "The lightmap rebuild at launch: its start, the game's phase and its card")
            .doc("docs/engine/native-render/lighting/gpu-lightmaps.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), hooks::BuildError> {
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        b.render_row(At::FrameStart, hooks::Kind::ObserveBefore, "read the game's phase for the lighting rebuild", |rt, _| {
            frame_start(&*rt.memory());
        });
        b.render_row(At::End, hooks::Kind::ObserveAfter, "draw the lighting rebuild's card", |rt, _| {
            draw(&mut *rt.memory());
        });
        Ok(())
    }
}

pub fn install(registry: &mut hooks::Registry) -> anyhow::Result<()> {
    registry.add(&LightingRebuild).map_err(|e| anyhow::anyhow!("lighting rebuild: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A rebuild left for Play waits until the simulation first mounts,
    /// then no longer.
    #[test]
    fn the_rebuild_left_for_play_starts_at_the_next_mount() {
        wait_for_play();
        assert!(WAITS_FOR_PLAY.load(Ordering::SeqCst));
        game_core::sim_mount::set_mounted(false);
        assert!(WAITS_FOR_PLAY.load(Ordering::SeqCst), "not at the hold");
        game_core::sim_mount::set_mounted(true);
        assert!(!WAITS_FOR_PLAY.load(Ordering::SeqCst));
    }
}
