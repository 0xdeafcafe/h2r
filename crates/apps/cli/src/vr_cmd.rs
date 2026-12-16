//! `h2 vr`: VR play in one command (docs/extensions/game/vr-head-look.md,
//! "`h2 vr`"). It is `h2 play` with the VR defaults filled in (the VR data
//! directory, the head pose server on 8765 with the USB route to the
//! headset, the agent socket), a check that a headset is there, and the
//! session's motion recording saved when the run ends. `--range` plays the
//! weapon range map ([`crate::starter_serve`]: the `range` template built headless
//! and served for its base's level); on a campaign level (`--level`) it
//! lays the level's weapons on the floor in front of the player and stands
//! a few enemies down the range ([`range`]).

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agent_proto::{CallError, Client, method};
use anyhow::{Context, Result, bail};
use cli_help::Help;
use serde_json::{Value, json};

mod range;

use crate::starter_serve;

use range::{Lying, Pose, Slot, Squad, TagRow};

static HELP: Help = Help {
    name: "h2 vr",
    usage: &["h2 vr [DISC] [--level <MAP>] [--range] [--no-adb] [PLAY OPTIONS]"],
    summary: "Play in VR: `h2 play` with the VR data folder, head pose server and agent socket set up.",
    commands: &[],
    options: &[
        ("--level <MAP>", "boot straight into this level"),
        ("--range", "play the weapon range map (see RANGE)"),
        ("--no-adb", "skip the headset check and the adb route"),
        ("--data <PATH>", "the data folder (default: data-vr beside the data root)"),
        ("--game-variant <PATH>", "the game variant to play (passed to `h2 play`; wins over the range's)"),
    ],
    sections: &[
        (
            "PLAY OPTIONS",
            &[("any other option", "passed on to `h2 play` (see `h2 play --help`), with the disc")],
        ),
        (
            "ENVIRONMENT",
            &[
                ("H2_DISC", "the disc, when none is given"),
                ("H2_HEAD_POSE", "the head pose server port (default: 8765)"),
                ("H2_HEAD_POSE_ADB", "route the headset's ports over adb (default: 1)"),
                ("H2_AGENT", "the agent socket (default: agent.sock in the cache folder)"),
            ],
        ),
        (
            "RANGE",
            &[
                ("--range", "a multiplayer test map built from the `range` template, needs the disc"),
                ("bench", "every multiplayer weapon at waist height, 2 units ahead of the spawn"),
                ("targets", "walls and pillars at 10, 25 and 45 units"),
                ("--range --level MAP", "the weapons on the floor ahead of you and enemies 15 to 25 units out"),
            ],
        ),
        (
            "NOTES",
            &[
                ("headset", "needs adb and a headset on USB with debugging allowed"),
                ("recording", "the motion recording is saved on exit and on Ctrl-C"),
                ("set by you", "a variable already set, or a --data given, wins"),
            ],
        ),
    ],
    examples: &["h2 vr", "h2 vr disc/halo2.iso --level 01a_tutorial", "h2 vr --range", "h2 vr --no-adb --range --level 06b_floodzone"],
    see: &["docs/extensions/game/vr-head-look.md"],
};

/// The level `--range` falls back to when the range map cannot be built: of
/// the campaign maps, the one whose tag list (`<data>/tags/maps/*.txt`)
/// holds the most `weap` tags (37, against 35 for 05a_deltaapproach and
/// 03b_newmombasa), and enemy squads of several characters.
const RANGE_LEVEL: &str = "06b_floodzone";

const HEAD_POSE_PORT: &str = "8765";
/// How long `adb devices` has to answer before it is called hung.
const ADB_WAIT: Duration = Duration::from_secs(8);
/// How often the session's recording is written while the run goes on.
const AUTOSAVE: Duration = Duration::from_secs(30);
/// How long the range waits for the game's socket and then for gameplay.
const SOCKET_WAIT: Duration = Duration::from_secs(1800);
const GAMEPLAY_WAIT: Duration = Duration::from_secs(600);
/// How often the range map's bench is checked for weapons that are gone.
const BENCH_EVERY: Duration = Duration::from_secs(10);

#[derive(Debug, Default, PartialEq)]
struct Options {
    level: Option<String>,
    range: bool,
    /// `--range` with no `--level`: the range map is played ([`crate::starter_serve`]),
    /// its level the base the map stands in for.
    range_map: bool,
    /// The game variant the range map plays (`--game-variant`): Slayer with
    /// no time limit or score to win ([`starter_serve::write_variant`]).
    variant: Option<PathBuf>,
    no_adb: bool,
    data: Option<PathBuf>,
    /// Arguments for `h2 play`, in order (the disc among them).
    play: Vec<String>,
}

impl Options {
    fn parse(args: Vec<String>) -> Result<Options> {
        let mut o = Options::default();
        let mut it = args.into_iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "-h" | "--help" => HELP.exit(),
                "--range" => o.range = true,
                "--no-adb" => o.no_adb = true,
                "--level" => {
                    o.level = Some(it.next().ok_or_else(|| HELP.error("--level needs a value"))?)
                }
                "--data" => {
                    o.data = Some(PathBuf::from(
                        it.next().ok_or_else(|| HELP.error("--data needs a value"))?,
                    ))
                }
                _ => o.play.push(a),
            }
        }
        o.range_map = o.range && o.level.is_none();
        Ok(o)
    }

    /// The arguments `h2 play` is run with.
    fn play_args(&self, vr_data: PathBuf) -> Vec<String> {
        let mut args = self.play.clone();
        args.push("--data".into());
        args.push(self.data.clone().unwrap_or(vr_data).display().to_string());
        if let Some(level) = &self.level {
            args.push("--level".into());
            args.push(level.clone());
        }
        if let Some(variant) = &self.variant {
            args.push("--game-variant".into());
            args.push(variant.display().to_string());
        }
        args
    }
}

/// The disc `h2 play` is run on: the first argument that is no flag, else
/// `$H2_DISC`.
fn disc_of(play: &[String]) -> Option<PathBuf> {
    play.iter()
        .find(|a| !a.starts_with('-'))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("H2_DISC").map(PathBuf::from))
}

/// Builds the range map if it is missing or stale and points the game at
/// it: `H2_MAP_DIR` serves it for its base's level, which becomes the level.
/// On failure the run goes on the campaign level with the weapons laid at
/// run time, and says why.
fn prepare_range_map(opts: &mut Options, data: &Path) {
    let served = disc_of(&opts.play)
        .context("no disc: give one as the first argument or set H2_DISC")
        .and_then(|disc| starter_serve::ensure(starter_serve::RANGE, &disc, data));
    match served {
        Ok(s) => {
            eprintln!(
                "h2 vr: weapon range map {} in {}: {} weapons on the bench, no enemies (a multiplayer map has no squads)",
                if s.built { "built" } else { "is current" },
                s.dir.display(),
                s.weapons,
            );
            // SAFETY: called from `run` before it starts any thread of its
            // own; the build's workers are idle.
            unsafe { std::env::set_var("H2_MAP_DIR", &s.dir) };
            opts.level = Some(s.level);
            // A variant the caller gave wins; else the round never ends.
            if !opts.play.iter().any(|a| a == "--game-variant") {
                match starter_serve::write_variant(starter_serve::RANGE, &s.dir) {
                    Ok(file) => opts.variant = Some(file),
                    Err(e) => eprintln!(
                        "h2 vr: the range's game variant was not written ({e:#}); Slayer ends on its time limit"
                    ),
                }
            }
        }
        Err(e) => {
            eprintln!(
                "h2 vr: the weapon range map was not built ({e:#}); playing {RANGE_LEVEL} with its weapons laid at run time"
            );
            opts.range_map = false;
            opts.level = Some(RANGE_LEVEL.to_owned());
        }
    }
}

/// `~/Library/Application Support/h2recomp/data-vr`: beside the default
/// data directory.
fn vr_data_dir() -> PathBuf {
    let default = content::store::default_data_root();
    default.with_file_name("data-vr")
}

/// What `adb devices` found.
#[derive(Debug, PartialEq, Eq)]
enum Headset {
    Ready(usize),
    Unauthorized,
    Offline,
    None,
}

/// `adb devices` read as the game's headset watcher reads it
/// (`game::vr_headset::parse_devices`).
fn headset(devices: &str) -> Headset {
    let listed = game::vr_headset::parse_devices(devices);
    let states: Vec<&str> = listed.iter().map(|d| d.state.as_str()).collect();
    let ready = states.iter().filter(|s| **s == "device").count();
    if ready > 0 {
        Headset::Ready(ready)
    } else if states.contains(&"unauthorized") {
        Headset::Unauthorized
    } else if states.is_empty() {
        Headset::None
    } else {
        Headset::Offline
    }
}

/// Asks adb for the headset, with a deadline: a missing adb, no headset,
/// an unaccepted USB prompt or a stuck adb server each end in a message.
fn check_headset() -> Result<()> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(std::process::Command::new("adb").arg("devices").output());
    });
    let out = match rx.recv_timeout(ADB_WAIT) {
        Ok(Ok(out)) => out,
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::NotFound => bail!(
            "h2 vr: adb is not installed (it is in Android platform-tools, `brew install android-platform-tools`); \
             --no-adb runs without the headset route"
        ),
        Ok(Err(e)) => bail!("h2 vr: running adb: {e}"),
        Err(_) => bail!(
            "h2 vr: adb did not answer in {ADB_WAIT:?}; try `adb kill-server` and run this again"
        ),
    };
    match headset(&String::from_utf8_lossy(&out.stdout)) {
        Headset::Ready(n) => {
            eprintln!("h2 vr: {n} headset(s) on adb");
            Ok(())
        }
        Headset::Unauthorized => bail!(
            "h2 vr: the headset is plugged in but has not allowed this computer: put it on and accept \"Allow USB debugging\""
        ),
        Headset::Offline => bail!("h2 vr: adb sees the headset offline: unplug it, plug it in and wake it"),
        Headset::None => bail!(
            "h2 vr: no headset on adb: plug the Quest in by USB with developer mode and USB debugging on, \
             or --no-adb to run without it"
        ),
    }
}

fn set_default(key: &str, value: impl AsRef<std::ffi::OsStr>) {
    if std::env::var_os(key).is_none_or(|v| v.is_empty()) {
        // SAFETY: called from `run` before any thread of ours exists.
        unsafe { std::env::set_var(key, value) };
    }
}

fn unix_s() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The session's recording, saved under `name` (replacing the file of
/// that name): what `vr.record.save {name}` writes, called in-process so
/// it works after the game's agent socket is gone.
fn save_recording(name: &str, say: bool) {
    match game::vr_record::save(Some(name)) {
        Ok(info) => {
            if say {
                eprintln!("h2 vr: saved {} samples, {:.1} s to {}", info.samples, info.span_s, info.path);
            }
        }
        Err(why) => {
            if say {
                eprintln!("h2 vr: no recording saved ({why})");
            }
        }
    }
}

pub fn run(args: Vec<String>) -> Result<()> {
    let mut opts = Options::parse(args)?;
    if !opts.no_adb {
        check_headset()?;
    }
    if opts.range_map {
        let data = opts.data.clone().unwrap_or_else(vr_data_dir);
        prepare_range_map(&mut opts, &data);
    }
    set_default("H2_HEAD_POSE", HEAD_POSE_PORT);
    if !opts.no_adb {
        set_default("H2_HEAD_POSE_ADB", "1");
    }
    set_default("H2_AGENT", agent_proto::default_socket());
    let socket = agent_proto::default_socket();
    let name = format!("vr-{}", unix_s());

    // The play command blocks these signals for its own watcher; blocking
    // them first means the threads started here never take one.
    #[cfg(unix)]
    block_signals();

    let _ = std::thread::Builder::new().name("vr-autosave".into()).spawn({
        let name = name.clone();
        move || loop {
            std::thread::sleep(AUTOSAVE);
            save_recording(&name, false);
        }
    });
    // The range map has its weapons on the bench and no squads to place; a
    // campaign level has the weapons and enemies laid at run time.
    if opts.range && !opts.range_map {
        let socket = socket.clone();
        let _ = std::thread::Builder::new().name("vr-range".into()).spawn(move || {
            match build_range(&socket) {
                Ok(report) => eprintln!("{report}"),
                Err(e) => eprintln!("h2 vr: the weapon range was not built: {e:#}"),
            }
        });
    }

    // The range map's netgame equipment does not spawn: the weapons are
    // made on the bench once play starts and made again as they go.
    if opts.range && opts.range_map {
        let _ = std::thread::Builder::new().name("vr-bench".into()).spawn(move || {
            match keep_bench(&socket) {
                Ok(report) => eprintln!("{report}"),
                Err(e) => eprintln!("h2 vr: the bench is no longer kept: {e:#}"),
            }
        });
    }

    let result = crate::play_cmd::run(opts.play_args(vr_data_dir()));
    save_recording(&name, true);
    result
}

#[cfg(unix)]
fn block_signals() {
    // SAFETY: plain libc signal-mask calls on a local, initialised set.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
    }
}

fn call(c: &mut Client, m: &str, p: Value) -> Result<Value> {
    c.call(m, p).map_err(|e| match e {
        CallError::Rpc(e) => anyhow::anyhow!("{m}: {}", e.message),
        e => anyhow::anyhow!("{m}: {e}"),
    })
}

/// Connects to the game's socket once it is up.
fn connect(socket: &Path) -> Result<Client> {
    let until = std::time::Instant::now() + SOCKET_WAIT;
    loop {
        if let Ok(c) = Client::connect(socket) {
            c.set_timeout(Some(Duration::from_secs(60)))?;
            return Ok(c);
        }
        if std::time::Instant::now() >= until {
            bail!("no agent socket at {} after {SOCKET_WAIT:?}", socket.display());
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// Whether the stamp says a level is in gameplay, past its first second.
fn in_gameplay(at: &Value) -> bool {
    at["phase"] == "gameplay" && at["map_ticks"].as_u64().is_some_and(|t| t >= 30)
}

fn tag_rows(v: &Value) -> Vec<TagRow> {
    let text = |t: &Value, k: &str| match &t[k] {
        Value::String(s) => s.clone(),
        Value::Number(n) => format!("{:#x}", n.as_u64().unwrap_or(0)),
        _ => String::new(),
    };
    v["tags"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|t| TagRow {
                    tag: text(t, "tag"),
                    group: text(t, "group"),
                    name: text(t, "name"),
                    defined: t["defined"].as_bool().unwrap_or(true),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn player_pose(v: &Value) -> Option<Pose> {
    let p = v["objects"].as_array()?.first()?;
    let pos = p["pos"].as_array()?;
    Some(Pose {
        pos: [pos.first()?.as_f64()?, pos.get(1)?.as_f64()?, pos.get(2)?.as_f64()?],
        yaw: p["yaw"].as_f64()?,
    })
}

fn squads(v: &Value) -> Vec<Squad> {
    v["squads"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| {
                    Some(Squad {
                        index: s["index"].as_u64()? as u16,
                        name: s["name"].as_str().unwrap_or_default().to_owned(),
                        team: s["team"].as_u64()? as u16,
                        character: s["character"].as_i64()? as i16,
                        character_name: s["character_name"].as_str().map(str::to_owned),
                        starts: s["starts"].as_u64().unwrap_or(0) as u16,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Waits for gameplay.
fn wait_gameplay(c: &mut Client) -> Result<()> {
    let until = std::time::Instant::now() + GAMEPLAY_WAIT;
    loop {
        let s = call(c, method::STATUS, Value::Null)?;
        if in_gameplay(&s["at"]) {
            return Ok(());
        }
        if std::time::Instant::now() >= until {
            bail!("no level in gameplay after {GAMEPLAY_WAIT:?}");
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// The weapons `world.query` lists lying in the world.
fn lying_weapons(v: &Value) -> Vec<Lying> {
    v["objects"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|o| {
                    let pos = o["pos"].as_array()?;
                    Some(Lying {
                        id: o["id"].as_str()?.to_owned(),
                        pos: [pos.first()?.as_f64()?, pos.get(1)?.as_f64()?, pos.get(2)?.as_f64()?],
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The range map's weapons: one `sim.spawn` per `weap` tag on the bench
/// once gameplay starts, then every [`BENCH_EVERY`] a spawn again of each
/// that is gone (multiplayer cleans weapons off the floor; one in a
/// player's hand counts as gone), until the game ends.
fn keep_bench(socket: &Path) -> Result<String> {
    let mut c = connect(socket)?;
    wait_gameplay(&mut c)?;
    let tags = call(&mut c, "edit.tags", json!({"group": "weap", "limit": 1000}))?;
    let weapons = range::weapon_list(&tag_rows(&tags));
    let mut slots: Vec<Slot> = weapons
        .iter()
        .zip(range::bench_places(weapons.len()))
        .map(|(w, pos)| Slot { tag: w.tag.clone(), pos, object: None })
        .collect();
    let all: Vec<usize> = (0..slots.len()).collect();
    let laid = lay(&mut c, &mut slots, &all);
    eprintln!(
        "h2 vr: weapon range bench, {laid} of {} weapons, left to right; made again as they go, until the game ends",
        slots.len()
    );
    loop {
        std::thread::sleep(BENCH_EVERY);
        let listed = match c.call("world.query", json!({"kind": ["weapon"], "fields": ["pos"], "limit": 500})) {
            Ok(v) => v,
            // The game refused this one; the next round asks again.
            Err(CallError::Rpc(_)) => continue,
            // The socket is gone: the game ended.
            Err(_) => return Ok("h2 vr: the game ended; the bench is no longer kept".into()),
        };
        let gone = range::respawn_plan(&slots, &lying_weapons(&listed));
        if !gone.is_empty() {
            lay(&mut c, &mut slots, &gone);
        }
    }
}

/// Makes the weapons of the slots in `which` and notes each one's object;
/// how many were made.
fn lay(c: &mut Client, slots: &mut [Slot], which: &[usize]) -> usize {
    let mut laid = 0;
    for &i in which {
        let slot = &mut slots[i];
        match call(c, "sim.spawn", json!({"tag": slot.tag, "pos": slot.pos, "yaw": 0.0})) {
            Ok(v) => {
                slot.object = v["object"].as_str().map(range::handle);
                laid += 1;
            }
            Err(_) => slot.object = None,
        }
    }
    laid
}

/// Waits for gameplay, then lays the range out; the report is the list of
/// what stands where (the labels: weapon names in order from the left).
fn build_range(socket: &Path) -> Result<String> {
    let mut c = connect(socket)?;
    let until = std::time::Instant::now() + GAMEPLAY_WAIT;
    loop {
        let s = call(&mut c, method::STATUS, Value::Null)?;
        if in_gameplay(&s["at"]) {
            break;
        }
        if std::time::Instant::now() >= until {
            bail!("no level in gameplay after {GAMEPLAY_WAIT:?}");
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let tags = call(&mut c, "edit.tags", json!({"group": "weap", "limit": 1000}))?;
    let weapons = range::weapon_list(&tag_rows(&tags));
    let who = call(
        &mut c,
        "world.query",
        json!({"kind": ["player"], "fields": ["pos", "yaw"], "limit": 1}),
    )?;
    let pose = player_pose(&who).context("world.query found no player with a position")?;

    let mut report = format!("h2 vr: weapon range, {} weapons, left to right:\n", weapons.len());
    let mut laid = 0;
    for (w, pos) in weapons.iter().zip(range::weapon_places(&pose, weapons.len())) {
        let short = w.name.rsplit(['\\', '/']).next().unwrap_or(&w.name);
        match call(&mut c, "sim.spawn", json!({"tag": w.tag, "pos": pos, "yaw": pose.yaw})) {
            Ok(_) => {
                laid += 1;
                report.push_str(&format!("  {:>2}  {short}\n", laid));
            }
            Err(e) => report.push_str(&format!("  --  {short}: {e:#}\n")),
        }
    }
    let squads = squads(&call(&mut c, "sim.ai.squads", Value::Null)?);
    let places = range::enemy_places(&pose, &squads);
    for e in &places {
        match call(
            &mut c,
            "sim.ai.place",
            json!({"squad": e.squad, "count": range::ENEMY_COUNT, "pos": e.pos, "spread": range::ENEMY_SPREAD}),
        ) {
            Ok(_) => report.push_str(&format!("  enemies: {} x{} at {:.0?}\n", e.label, range::ENEMY_COUNT, e.pos)),
            Err(err) => report.push_str(&format!("  enemies: {}: {err:#}\n", e.label)),
        }
    }
    if places.is_empty() {
        report.push_str("  no enemy squad in this level\n");
    }
    Ok(report)
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }

    use super::*;

    fn args(s: &[&str]) -> Vec<String> {
        s.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn range_alone_chooses_the_range_map() {
        // The level is filled in once the map is built: it is the level the
        // map stands in for.
        let o = Options::parse(args(&["--range"])).unwrap();
        assert!(o.range && o.range_map);
        assert_eq!(o.level, None);
    }

    #[test]
    fn a_level_given_wins_and_no_range_means_no_range_map() {
        let o = Options::parse(args(&["--range", "--level", "03a_oldmombasa"])).unwrap();
        assert_eq!(o.level.as_deref(), Some("03a_oldmombasa"));
        assert!(o.range && !o.range_map, "the range is that level's, laid at run time");
        let o = Options::parse(args(&[])).unwrap();
        assert_eq!((o.level, o.range, o.range_map), (None, false, false));
        let o = Options::parse(args(&["--level", "03a_oldmombasa"])).unwrap();
        assert!(!o.range_map);
    }

    #[test]
    fn the_disc_is_the_first_argument_that_is_no_flag() {
        assert_eq!(disc_of(&args(&["/d/halo2.iso", "--fullscreen"])), Some(PathBuf::from("/d/halo2.iso")));
        assert_eq!(disc_of(&args(&["--fullscreen", "/d/x.iso"])), Some(PathBuf::from("/d/x.iso")));
    }

    #[test]
    fn the_rest_goes_to_play_and_the_data_dir_is_filled_in() {
        let o = Options::parse(args(&["/d/halo2.iso", "--fullscreen", "--level", "01a_tutorial"])).unwrap();
        assert_eq!(
            o.play_args("/v/data-vr".into()),
            ["/d/halo2.iso", "--fullscreen", "--data", "/v/data-vr", "--level", "01a_tutorial"]
        );
        let o = Options::parse(args(&["--data", "/mine"])).unwrap();
        assert_eq!(o.play_args("/v/data-vr".into()), ["--data", "/mine"]);
    }

    #[test]
    fn a_flag_without_its_value_is_refused() {
        assert!(Options::parse(args(&["--level"])).is_err());
    }

    #[test]
    fn adb_devices_is_read_for_the_headset() {
        let head = "List of devices attached\n";
        assert_eq!(headset(head), Headset::None);
        assert_eq!(headset(&format!("{head}2G0YC1\tdevice\n\n")), Headset::Ready(1));
        assert_eq!(headset(&format!("{head}2G0YC1\tunauthorized\n")), Headset::Unauthorized);
        assert_eq!(headset(&format!("{head}2G0YC1\toffline\n")), Headset::Offline);
        assert_eq!(
            headset("* daemon not running; starting now\n* daemon started\nList of devices attached\nA\tdevice\n"),
            Headset::Ready(1)
        );
    }

    #[test]
    fn the_bench_watcher_reads_the_lying_weapons() {
        let got = lying_weapons(&json!({"objects": [
            {"id": "weapon.e54d02cd", "kind": "weapon", "pos": [2.3, 1.0, 0.39]},
            {"id": "weapon.1", "kind": "weapon"},
        ]}));
        assert_eq!(got, [Lying { id: "weapon.e54d02cd".into(), pos: [2.3, 1.0, 0.39] }]);
        assert!(lying_weapons(&json!({})).is_empty());
    }

    #[test]
    fn the_range_reads_the_games_answers() {
        let tags = json!({"tags": [
            {"tag": "0xe1230045", "group": "weap", "name": "objects\\weapons\\x", "defined": true},
            {"tag": 3, "group": "weap", "name": "y"},
        ]});
        let rows = tag_rows(&tags);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].tag, "0x3");
        assert!(rows[1].defined);
        let who = json!({"objects": [{"id": "player.0", "pos": [1.0, 2.0, 3.0], "yaw": 90.0}]});
        assert_eq!(player_pose(&who), Some(Pose { pos: [1.0, 2.0, 3.0], yaw: 90.0 }));
        assert_eq!(player_pose(&json!({"objects": []})), None);
        let s = squads(&json!({"squads": [{"index": 2, "name": "a", "team": 3, "character": 1, "starts": 2}]}));
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].starts, 2);
        assert!(in_gameplay(&json!({"phase": "gameplay", "map_ticks": 40})));
        assert!(!in_gameplay(&json!({"phase": "gameplay", "map_ticks": 3})));
    }
}
