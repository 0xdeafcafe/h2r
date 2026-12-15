//! `h2 agent`: talk to a running game's agent API (docs/extensions/agent/agent-api.md).
//!
//! One call per run, or a script of calls on one connection (`-`), which is
//! what pausing and stepping need: control ends when the connection does.

use std::io::BufRead;
use std::path::PathBuf;
use std::time::Duration;

use agent_proto::{CallError, Client, method};
use anyhow::{Context, Result, bail};
use cli_help::Help;
use serde_json::{Value, json};

pub(crate) static HELP: Help = Help {
    name: "h2 agent",
    usage: &[
        "h2 agent <CALL> [ARGS] [OPTIONS]",
        "h2 agent - [OPTIONS]",
        "h2 agent run <SCRIPT|-> [OPTIONS]",
        "h2 agent watch [EVENT...] [OPTIONS]",
    ],
    summary: "Call a running game's agent API: one call per run, or a script of calls on one connection.",
    commands: &[
        ("games", "list the games listening (needs no game)"),
        ("status", "session.status"),
        ("methods", "session.methods: every call this game offers"),
        ("count [kind|team]", "world.count, grouped"),
        ("query [JSON]", "world.query: find objects (see QUERY)"),
        ("object <ID>", "world.object, e.g. actor.e1230045"),
        ("ui", "ui.screen: the menu screen player one's input goes to"),
        ("features", "features.list"),
        ("loads [N]", "load.timeline: the last N (8) level loads and stalls"),
        ("watch [EVENT...]", "print events until the game exits (default: phase map bsp pause)"),
        ("<METHOD> [JSON]", "any method by name, e.g. session.wait '{\"until\":{\"phase\":\"gameplay\"}}'"),
    ],
    options: &[
        ("--socket <PATH>", "the game's socket, a path or tcp://HOST:PORT"),
        ("--xbox [HOST]", "the Xbox app at tcp://HOST:4720 (default HOST: $H2_XBOX)"),
        ("--timeout <SECONDS>", "give up on a call after this long"),
    ],
    sections: &[
        ("QUERY", &[
            ("kinds", "player actor vehicle machine body scenery weapon equipment control crate creature"),
            ("near", "'{\"kind\":[\"actor\"],\"near\":{\"player\":0,\"radius\":20}}'"),
            ("tag", "'{\"kind\":[\"scenery\"],\"tag\":\"teleporter_base\"}': a datum or part of a name"),
            ("forward", "a unit's aim, yaw and pitch in degrees (body_forward is its body's)"),
        ]),
        ("CONTROL", &[
            ("claim | release", "take or give up control (only the holder may send input)"),
            ("pause [MAX_MS]", "session.pause; needs a claim, so use it in a script"),
            ("resume", "session.resume"),
            ("step <TICKS>", "session.step"),
            ("wait <JSON> [TIMEOUT_MS]", "session.wait until the condition holds"),
            ("when <JSON> <TIMEOUT_MS>", "session.when: wait with the timeout required"),
            ("sleep <MS>", "scripts only: wait before the next line"),
        ]),
        ("INPUT", &[
            ("press <B[+B...]> [MS]", "input.pad: hold buttons (default 150 ms)"),
            ("stick <left|right> X Y [MS]", "input.pad: a stick, -1 to 1, +y up (no MS: until changed)"),
            ("pad <JSON>", "input.pad steps, e.g. '{\"steps\":[{\"buttons\":[\"start\"],\"ms\":100}]}'"),
            ("route <JSON>", "input.route legs, e.g. '[{\"move_to\":[1,2,3],\"crouch\":false}]'"),
            ("route-status [PLAYER]", "input.route.status for a controller port (default 0)"),
            ("unpress", "input.release: let go of everything"),
            ("padstate", "input.state: every player's pad, recording or replay"),
            ("hostpads", "input.host: the host controllers"),
            ("record <NAME> [replace]", "input.record: log controller reads to inputs/NAME.input"),
            ("replay <NAME>", "input.replay: answer controller reads from that log"),
            ("stop", "input.stop: end the recording or replay"),
            ("buttons", "a b x y black white lt rt up down left right start back ls rs"),
        ]),
        ("PICTURE AND FRAMES", &[
            ("picture", "render.picture: show the game's picture in a window"),
            ("picture --stream", "read JPEG frames on the connection (always for tcp://)"),
            ("picture --width <N>", "the picture's width in pixels"),
            ("picture --fps <N>", "the frame rate"),
            ("picture --frames <N>", "no window: read N frames, print sizes, rate and ticks"),
            ("render", "render.stats: in-between frames and why they held"),
            ("frame", "render.frame: the next frame's passes and copies"),
            ("frame draws", "list each draw: shader, primitive, counts, state"),
            ("frame max <N>", "most draws listed (default 2000)"),
            ("frame constants <R[..S],...>", "view constants c0..c17 per draw (max 32); implies draws"),
            ("frame snap <N[,M...]>", "read passes back as PNGs under frames/ (waits up to 10 s)"),
            ("frame compare <A> <B>", "compare two PNGs, no game; exit 1 outside the parity bar"),
            ("frame compare --diff <PATH>", "also write the difference image"),
        ]),
        ("PROFILE", &[
            ("capture <N|Nms> [sample]", "profile.capture: frame percentiles, spikes, CSV; sample runs the sampler"),
            ("counters", "profile.counters: the frame-stats window"),
            ("fallbacks [N]", "profile.fallbacks: the N (20) entries that interpreted most"),
            ("flatmem", "profile.memory: the flat RAM window's fixups and pages outside it"),
            ("slowpages [on|off|N]", "profile.memory.pages: pages outside the window (on/off: census)"),
            ("faults [N]", "profile.faults: the fault census, N (20) most frequent PCs"),
            ("stores [reset|N]", "profile.stores: what each store seam cost, N (20) costliest"),
            ("sample-start [HZ]", "profile.sample.start (the game thread; the Xbox app)"),
            ("sample-stop", "profile.sample.stop: writes LocalState\\profile.h2prof"),
            ("sample-status", "profile.sample.status"),
            ("hostperf", "host.perf: the newest host perf line"),
            ("hostmemory [report]", "host.memory: footprint, peak, queue sizes, reports"),
            ("hostmetrics", "host.metrics: tick cost, CPU and RSS"),
            ("hostthreads [MS]", "host.threads: CPU per thread name over a window (default 1000 ms)"),
            ("hostaudit", "host.audit: coverage and attribution so far"),
            ("postmortem --pid <N>", "explain memory growth offline, from a process's recording"),
            ("postmortem [FILE]", "the same, from a saved recording (see h2 mem)"),
        ]),
        ("STATE", &[
            ("state save <NAME> [replace]", "state.save: the whole machine, at the next quiet tick"),
            ("state load <NAME>", "state.load: back to that moment"),
            ("state list", "state.list: this build's snapshots"),
            ("state drop <NAME>", "state.drop"),
            ("state fork <FROM> <NAME>", "state.fork: load FROM, save it as NAME (add replace)"),
        ]),
        ("OBJECTS AND TRACES", &[
            ("raw <ID> [PARTS] [LEN]", "world.raw: body, physics, entity, motion, shape as hex"),
            ("raw-diff <A> <B>", "the words that differ between two raw answers; no game"),
            ("poke <ID> <PART> <OFFSET> <HEX>", "world.poke: write 1 to 64 bytes at a tick boundary"),
            ("trace start <IDS> [FIELDS] [PATH]", "trace.start: one JSONL row per tick, under traces/"),
            ("trace stop | status", "trace.stop (flushes) or trace.status"),
            ("flight start <IDS> [FIELDS] [SECONDS]", "flight.start: keep the last SECONDS (30) in memory"),
            ("flight dump [PATH]", "flight.dump: write the ring to flights/ (or PATH)"),
            ("flight stop | status", "flight.stop or flight.status"),
            ("flight show <FILE>", "print a trace or flight file's rows"),
            ("flight show --remote", "read FILE (a bare name) from the game's socket"),
            ("flight show --kind <trace|flight>", "which kind to read (selects the game's socket)"),
            ("flight show --from <TICK>", "first tick to print"),
            ("flight show --to <TICK>", "last tick to print"),
            ("flight show --field <PATH>", "print this dotted path per object, or `input` (repeats)"),
        ]),
        ("EDIT AND RENDER", &[
            ("edit tags [GROUP] [NAME]", "edit.tags: the loaded map's tags"),
            ("edit get <TAG> [PATH]", "edit.get: a field; TAG is a datum or a name"),
            ("edit set <TAG> <PATH> <VALUE>", "edit.set: write it now, journalled (JSON or text)"),
            ("edit changes", "edit.changes: what was changed, live or not"),
            ("edit revert [ID]", "edit.revert: put one change (or all) back"),
            ("render overrides", "render.overrides: the WGSL override directory and states"),
            ("render reload [DIR]", "render.reload: read the directory again (DIR moves it)"),
            ("render programs [microcode|pretransformed]", "render.programs: translated program ids"),
            ("render dump [ID|all] [DIR]", "render.dump: write translated WGSL to start an override"),
            ("render param [NAME [VALUE|reset]]", "render.param: list, read, set or reset"),
            ("render toggle [NAME [on|off|reset]]", "render.toggle: list, read, set or reset"),
        ]),
        ("SIMULATED PLAYERS", &[
            ("sim add phantom [KIND] xuid=X gamertag=G", "sim.player.add; KIND script|recording|brain (default brain); also team=N steps=JSON recording=NAME"),
            ("sim remove <sim.N|all>", "sim.player.remove"),
            ("sim list", "sim.player.list"),
            ("sim pad <sim.N> <JSON> [append]", "sim.player.pad steps"),
            ("sim set <PLAYER> key=JSON...", "sim.state.set: pos, yaw, pitch, facing, team, health, shield, grenades, ammo (host only, not co-op)"),
            ("sim give <PLAYER> <WEAP> [loaded=N] [reserve=N] [keep]", "sim.give: make the weapon and hold it (keep: add beside the others)"),
            ("sim spawn <TAG> pos=[x,y,z] [yaw=DEG]", "sim.spawn: make an object (vehi, weap, eqip, scen, bipd)"),
            ("sim view [ROOT...]", "sim.view: session ui player object count sim input"),
            ("sim expect <POINTER> <OP> [JSON]", "sim.expect, judged in the game at one tick"),
            ("sim until <TICKS> <POINTER> <OP> [JSON]", "sim.expect every 5 ticks until it passes"),
            ("sim session", "sim.session: the session kind and whether writes are allowed"),
            ("sim lobby mode <MODE>", "MODE: campaign xbox_live split_screen system_link"),
            ("sim lobby host|invite|start|press ...", "menu steps on player one's pad (host live_coop; invite [ROW]; press <B[+B...]>)"),
            ("sim run <SCRIPT|->", "run, then sim.player.remove for what it added"),
        ]),
        ("TEST MAPS", &[
            ("maps [list [NAME]]", "maps.test.list: the built-in recipes and test maps built"),
            ("maps create <RECIPE|FILE> [base=MAP] [replace] [nowait]", "maps.test.create: build a recipe (.toml or .json); waits up to 5 min"),
            ("maps load <NAME> [nowait]", "maps.test.load: queue it as the next game; waits up to 2 min"),
            ("maps remove <NAME>", "maps.test.remove: delete its package"),
        ]),
        ("SCRIPTS", &[
            ("-", "calls from stdin, one per line, on one connection"),
            ("run <SCRIPT|->", "run a script; its `expect <POINTER> <OP> [JSON]` and `keep` lines give one JSON verdict"),
        ]),
        ("UI AUDIT", &[
            ("ui-crawl", "audit menu navigation; findings as JSON; exit 1 on findings or interruption"),
            ("ui-crawl --depth <N>", "menu levels to follow (default 6, at most 32)"),
            ("ui-crawl --budget-ms <N>", "time to spend (default 120000, 1 to 600000)"),
            ("ui-crawl --from-current", "start at the open screen, not the main menu"),
            ("ui-crawl --require-clanker", "fail unless a Recent Players entry opened a Clanker card"),
        ]),
        ("WHICH GAME", &[
            ("1", "--socket, else --xbox"),
            ("2", "$H2_AGENT"),
            ("3", "agent.sock in the h2recomp cache directory (where `h2 serve` listens)"),
            ("4", "the one game in the agents/ directory (where `h2 play` listens)"),
        ]),
        ("ENVIRONMENT", &[
            ("H2_AGENT", "the game's socket"),
            ("H2_XBOX", "the console's address for --xbox"),
            ("H2_UI_WATCH", "1 in the game, for ui and sim lobby"),
        ]),
        ("EXIT STATUS", &[
            ("0", "the call or script finished"),
            ("1", "an error (a script stops at its first), a failed run or ui-crawl, or frame compare outside the bar"),
        ]),
    ],
    examples: &[
        "h2 agent status",
        "h2 agent query '{\"kind\":[\"actor\"],\"near\":{\"player\":0,\"radius\":20}}'",
        "h2 agent capture 300",
        "h2 agent frame draws max 20",
    ],
    see: &["docs/extensions/agent/agent-api.md"],
};

/// The one game running in the agents directory, when no socket is named
/// (`$H2_AGENT` unset, nothing at the default socket) and there is exactly
/// one: `h2 play` opens it by default ([`agent_proto::discover`]).
pub fn only_game() -> Option<PathBuf> {
    if std::env::var_os(agent_proto::ENV).is_some_and(|v| !v.is_empty())
        || agent_proto::discover::is_socket(&agent_proto::default_socket())
    {
        return None;
    }
    let found = agent_proto::discover::scan(&agent_proto::discover::dir(), agent_proto::discover::PROBE_TIMEOUT);
    match found.as_slice() {
        [one] => {
            eprintln!("agent: using the game at {}", one.path.display());
            Some(one.path.clone())
        }
        _ => None,
    }
}

/// `h2 agent games`: the games listening in the agents directory.
fn games() -> Result<()> {
    let dir = agent_proto::discover::dir();
    let found = agent_proto::discover::scan(&dir, agent_proto::discover::PROBE_TIMEOUT);
    if found.is_empty() {
        println!("no game is listening in {}", dir.display());
    }
    for f in found {
        let at = f.status.as_ref().map(|s| &s.at);
        println!(
            "{}\tpid {}\tmap {}\t{}",
            f.path.display(),
            f.pid.map_or("-".into(), |p| p.to_string()),
            f.map().unwrap_or("-"),
            match (at, &f.note) {
                (Some(a), _) if a.paused => "paused".to_owned(),
                (Some(a), _) => format!("{:?} tick {}", a.phase, a.tick.unwrap_or(a.ticks)).to_lowercase(),
                (None, Some(n)) => format!("not answering: {n}"),
                (None, None) => String::new(),
            }
        );
    }
    Ok(())
}

pub fn run(args: Vec<String>) -> Result<()> {
    let mut socket = None;
    let mut timeout = None;
    let mut rest = Vec::new();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--socket" => socket = Some(PathBuf::from(it.next().context("--socket needs a path")?)),
            "--xbox" => {
                // A host may follow; a call never looks like one.
                let host = match it.as_slice().first() {
                    Some(h) if looks_like_host(h) => it.next(),
                    _ => std::env::var("H2_XBOX").ok().filter(|h| !h.is_empty()),
                }
                .context("--xbox needs the console's address (or set H2_XBOX)")?;
                socket = Some(PathBuf::from(xbox_endpoint(&host)));
            }
            "--timeout" => {
                let s: f64 = it
                    .next()
                    .context("--timeout needs seconds")?
                    .parse()
                    .context("--timeout needs seconds")?;
                timeout = Some(
                    Duration::try_from_secs_f64(s)
                        .ok()
                        .filter(|d| !d.is_zero())
                        .context("--timeout needs a positive number of seconds")?,
                );
            }
            "-h" | "--help" => HELP.exit(),
            flag if rest.is_empty() && flag.starts_with('-') && flag != "-" => {
                return Err(HELP.unknown(flag));
            }
            _ => rest.push(a),
        }
    }
    let Some(first) = rest.first().cloned() else {
        return Err(HELP.error("expected a call"));
    };
    if first == "postmortem" {
        return crate::mem_cmd::run(&rest);
    }
    if first == "flight" && rest.get(1).is_some_and(|w| w == "show") {
        return crate::agent_flight::show(&rest[2..], || connect(socket, timeout));
    }
    if first == "raw-diff" {
        return crate::agent_raw::diff_files(&rest[1..]);
    }
    if first == "frame" && rest.get(1).is_some_and(|w| w == "compare") {
        return frame_compare(&rest[2..]);
    }
    // Lists the games' sockets; no connection of ours is held.
    if first == "games" {
        return games();
    }
    // A game over TCP can't share memory: its picture comes as a stream.
    let remote = socket
        .clone()
        .unwrap_or_else(agent_proto::default_socket)
        .to_string_lossy()
        .starts_with("tcp://");
    let mut c = connect(socket, timeout)?;
    match first.as_str() {
        "picture" => {
            #[cfg(feature = "desktop")]
            return crate::agent_picture::run(c, &rest[1..], remote);
            #[cfg(not(feature = "desktop"))]
            {
                let _ = (c, remote);
                bail!("h2 agent picture needs the desktop build");
            }
        }
        "-" => script(&mut c),
        "ui-crawl" => crate::agent_ui_crawl::run(&mut c, &rest[1..], timeout),
        "watch" => watch(&mut c, &rest[1..]),
        "run" => run_script(&mut c, &rest[1..], false),
        "sim" if rest.get(1).is_some_and(|w| w == "run") => run_script(&mut c, &rest[2..], true),
        "sim" => {
            let v = sim(&mut c, &rest[1..])?;
            println!("{}", serde_json::to_string_pretty(&v)?);
            Ok(())
        }
        "frame" => {
            let v = frame(&mut c, &rest)?;
            println!("{}", serde_json::to_string_pretty(&v)?);
            Ok(())
        }
        "maps" => {
            let v = crate::agent_maps::run(&mut c, &rest[1..])?;
            println!("{}", serde_json::to_string_pretty(&v)?);
            Ok(())
        }
        _ => {
            let (m, p) = parse_call(&rest)?;
            if first == "poke" {
                call(&mut c, method::CLAIM, Value::Null)?;
            }
            let v = call(&mut c, &m, p)?;
            println!("{}", serde_json::to_string_pretty(&v)?);
            Ok(())
        }
    }
}

pub fn connect(socket: Option<PathBuf>, timeout: Option<Duration>) -> Result<Client> {
    let path = socket.unwrap_or_else(|| only_game().unwrap_or_else(agent_proto::default_socket));
    let client = Client::connect(&path).with_context(|| {
        format!(
            "connecting to {}: is `h2 serve` (or a game with H2_AGENT) running?",
            path.display()
        )
    })?;
    client.set_timeout(timeout)?;
    Ok(client)
}

/// Whether `--xbox`'s next word is an address rather than a call.
fn looks_like_host(w: &str) -> bool {
    !w.starts_with('-') && (w.contains('.') || w.contains(':')) && !w.contains("..") && {
        let head = w.split(':').next().unwrap_or(w);
        head.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
            && !agent_proto::method::ALL.contains(&w)
            && !agent_proto::sim::method::EDITS.contains(&w)
            && w != agent_proto::sim::method::SANDBOX_APPLY
            && !agent_proto::collision::method::ALL.contains(&w)
            && !w.starts_with("input.")
            && !w.starts_with("profile.")
            && !w.starts_with("host.")
            && !w.starts_with("world.")
            && !w.starts_with("session.")
            && !w.starts_with("features.")
            && !w.starts_with("load.")
            && !w.starts_with("edit.")
            && !w.starts_with("render.")
            && !w.starts_with("sim.")
            && !w.starts_with("maps.")
            && !w.starts_with("trace.")
            && !w.starts_with("flight.")
    }
}

/// `tcp://HOST:4720` for a console address (a port given wins; an
/// `https://...:11443` Device Portal URL gives its host).
fn xbox_endpoint(host: &str) -> String {
    let h = host
        .split("://")
        .last()
        .unwrap_or(host)
        .trim_end_matches('/');
    let h = h.split('/').next().unwrap_or(h);
    match h.rsplit_once(':') {
        Some((name, port)) if port != "11443" && port.parse::<u16>().is_ok() => {
            format!("tcp://{name}:{port}")
        }
        Some((name, _)) => format!("tcp://{name}:{}", agent_proto::XBOX_PORT),
        None => format!("tcp://{h}:{}", agent_proto::XBOX_PORT),
    }
}

fn call(c: &mut Client, m: &str, p: Value) -> Result<Value> {
    match c.call(m, p) {
        Ok(v) => Ok(v),
        Err(CallError::Rpc(e)) => {
            eprintln!("{}", serde_json::to_string_pretty(&e)?);
            std::process::exit(1);
        }
        Err(e) => Err(anyhow::anyhow!("{m}: {e}")),
    }
}

fn script(c: &mut Client) -> Result<()> {
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let words = split(line)?;
        if words[0] == "sleep" {
            let ms: u64 = words.get(1).context("sleep needs milliseconds")?.parse()?;
            std::thread::sleep(Duration::from_millis(ms));
            continue;
        }
        let v = if words[0] == "frame" {
            frame(c, &words)?
        } else if words[0] == "sim" {
            sim(c, &words[1..])?
        } else if words[0] == "maps" {
            crate::agent_maps::run(c, &words[1..])?
        } else {
            let (m, p) = parse_call(&words)?;
            call(c, &m, p)?
        };
        println!("{}", serde_json::to_string(&v)?);
    }
    Ok(())
}

/// The words of a script line (for the `agent_run` and `agent_sim` tests).
#[cfg(test)]
pub fn split_words(line: &str) -> Result<Vec<String>> {
    split(line)
}

/// A `sim` verb (`agent_sim`); an error prints as `call`'s do.
fn sim(c: &mut Client, words: &[String]) -> Result<Value> {
    match crate::agent_sim::call(c, words) {
        Ok(v) => Ok(v),
        Err(e) => {
            eprintln!("{}", serde_json::to_string_pretty(&e)?);
            std::process::exit(1);
        }
    }
}

/// `h2 agent run`: the script, then its verdict. `sim run` (`sim`) also
/// removes the simulated players once a script has added any.
fn run_script(c: &mut Client, args: &[String], sim: bool) -> Result<()> {
    let [path] = args else {
        bail!("run needs one script file (or - for stdin)")
    };
    let text = if path == "-" {
        std::io::read_to_string(std::io::stdin())?
    } else {
        std::fs::read_to_string(path).with_context(|| format!("reading {path}"))?
    };
    let lines = crate::agent_run::parse(&text, split)?;
    let mut added = false;
    let mut verdict = crate::agent_run::execute(
        &lines,
        |words| {
            if words[0] == "frame" {
                return frame(c, words).map_err(|e| format!("{e:#}"));
            }
            if words[0] == "maps" {
                return crate::agent_maps::run(c, &words[1..]).map_err(|e| format!("{e:#}"));
            }
            if words[0] == "sim" {
                added |= words.get(1).is_some_and(|w| w == "add");
                return crate::agent_sim::call(c, &words[1..])
                    .map_err(|e| serde_json::to_string(&e).unwrap_or_default());
            }
            let (m, p) = parse_call(words).map_err(|e| format!("{e:#}"))?;
            c.call(&m, p).map_err(|e| match e {
                CallError::Rpc(e) => serde_json::to_string(&e).unwrap_or_default(),
                e => format!("{m}: {e}"),
            })
        },
        |ms| std::thread::sleep(Duration::from_millis(ms)),
    );
    if sim && added {
        verdict["cleanup"] = crate::agent_sim::cleanup(c);
    }
    println!("{}", serde_json::to_string_pretty(&verdict)?);
    if verdict["pass"] != true {
        std::process::exit(1);
    }
    Ok(())
}

/// How long `frame` waits for the frame it armed.
const FRAME_WAIT: Duration = Duration::from_secs(10);

/// `frame`'s arming params from its words.
fn frame_params(words: &[String]) -> Result<Value> {
    let mut p = json!({ "arm": true });
    let mut it = words[1..].iter();
    while let Some(w) = it.next() {
        match w.as_str() {
            "draws" => p["draws"] = json!(true),
            "snap" => {
                let list = it
                    .next()
                    .context("snap needs pass numbers, e.g. snap 0,3")?;
                let passes: Vec<u64> = list
                    .split(',')
                    .map(|n| n.trim().parse::<u64>())
                    .collect::<Result<_, _>>()
                    .with_context(|| format!("snap: pass numbers, not {list}"))?;
                p["snap"] = json!(passes);
            }
            "max" => {
                let n = it.next().context("max needs a draw count, e.g. max 5000")?;
                let n: u64 = n
                    .parse()
                    .with_context(|| format!("max: a draw count, not {n}"))?;
                p["max_draws"] = json!(n);
            }
            "constants" => {
                let list = it
                    .next()
                    .context("constants needs registers, e.g. constants 0..3,10")?;
                p["constants"] = json!(constant_registers(list)?);
                p["draws"] = json!(true);
            }
            other => bail!(
                "frame: unexpected {other} (draws, max N, constants R[..S][,...], snap N[,M...])"
            ),
        }
    }
    Ok(p)
}

/// `constants`' registers: `N` or an inclusive range `A..B`, by commas
/// (`0..3,10`).
fn constant_registers(list: &str) -> Result<Vec<i32>> {
    let mut regs = Vec::new();
    for item in list.split(',') {
        let item = item.trim();
        let reg = |s: &str| {
            s.trim()
                .trim_start_matches('c')
                .parse::<i32>()
                .with_context(|| format!("constants: a register number, not {s}"))
        };
        match item.split_once("..") {
            Some((a, b)) => {
                let (a, b) = (reg(a)?, reg(b)?);
                if b < a {
                    bail!("constants: {item} runs backwards");
                }
                regs.extend(a..=b);
            }
            None => regs.push(reg(item)?),
        }
    }
    Ok(regs)
}

/// `render.frame`: arms, then reads until the frame it armed is in.
fn frame(c: &mut Client, words: &[String]) -> Result<Value> {
    let armed = call(c, agent_proto_render::method::RENDER_FRAME, frame_params(words)?)?;
    let seq = armed["seq"].clone();
    let deadline = std::time::Instant::now() + FRAME_WAIT;
    loop {
        let r = call(c, agent_proto_render::method::RENDER_FRAME, Value::Null)?;
        if !r["frame"].is_null()
            && r["frame"]["seq"] == seq
            && !r["armed"].as_bool().unwrap_or(false)
        {
            return Ok(r["frame"].clone());
        }
        if std::time::Instant::now() > deadline {
            bail!(
                "frame: no whole frame within {} s (armed at present {}; a paused or loading game presents nothing)",
                FRAME_WAIT.as_secs(),
                armed["armed_at_present"]
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// `frame compare`'s params from its words: two files, `--diff D`.
fn compare_params(args: &[String]) -> Result<agent_proto_render::CompareParams> {
    let mut files = Vec::new();
    let mut diff = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--diff" => diff = Some(it.next().context("--diff needs a path")?.clone()),
            _ => files.push(a.clone()),
        }
    }
    let [a, b] = <[String; 2]>::try_from(files).map_err(|_| {
        anyhow::anyhow!("frame compare needs two PNG files: frame compare A B [--diff D]")
    })?;
    Ok(agent_proto_render::CompareParams { a, b, diff })
}

/// `h2 agent frame compare A B [--diff D]`: `render.compare` here, with no
/// socket. Exits 1 when the frames are outside the parity bar, or on an
/// error (printed as the method's error would be).
fn frame_compare(args: &[String]) -> Result<()> {
    let p = compare_params(args)?;
    match agent_proto_render::compare::compare_files(&p) {
        Ok(r) => {
            println!("{}", serde_json::to_string_pretty(&r)?);
            if !r.within_bar {
                std::process::exit(1);
            }
            Ok(())
        }
        Err(e) => {
            eprintln!("{}", serde_json::to_string_pretty(&e.rpc())?);
            std::process::exit(1);
        }
    }
}

fn watch(c: &mut Client, kinds: &[String]) -> Result<()> {
    let kinds: Vec<Value> = if kinds.is_empty() {
        ["phase", "map", "bsp", "pause"]
            .into_iter()
            .map(Value::from)
            .collect()
    } else {
        kinds.iter().map(|k| Value::from(k.as_str())).collect()
    };
    call(c, method::SUBSCRIBE, json!({ "events": kinds }))?;
    c.set_timeout(None)?;
    loop {
        match c.next_event() {
            Ok(e) => println!("{}", serde_json::to_string(&e)?),
            Err(CallError::Io(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => bail!("watch: {e}"),
        }
    }
}

/// Splits a script line into words; a JSON value (`{…}` or `[…]`) is one
/// word whatever spaces it holds.
fn split(line: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut rest = line.trim_start();
    while !rest.is_empty() {
        if rest.starts_with('{') || rest.starts_with('[') {
            let mut de = serde_json::Deserializer::from_str(rest).into_iter::<Value>();
            de.next()
                .context("empty JSON")?
                .with_context(|| format!("bad JSON in {line}"))?;
            let n = de.byte_offset();
            out.push(rest[..n].to_owned());
            rest = rest[n..].trim_start();
        } else {
            let n = rest.find(char::is_whitespace).unwrap_or(rest.len());
            out.push(rest[..n].to_owned());
            rest = rest[n..].trim_start();
        }
    }
    Ok(out)
}

fn json_arg(s: Option<&String>) -> Result<Value> {
    match s {
        None => Ok(Value::Null),
        Some(s) => serde_json::from_str(s).with_context(|| format!("not JSON: {s}")),
    }
}

fn number(s: Option<&String>, what: &str) -> Result<u64> {
    s.with_context(|| format!("{what} needs a number"))?
        .parse()
        .with_context(|| format!("{what} needs a number"))
}

/// `state <save|load|list|drop|fork> ...`.
fn state_call(words: &[String]) -> Result<(String, Value)> {
    use agent_proto::state::method as state;
    const HOW: &str = "state save|load|drop <name>, state fork <from> <name>, or state list";
    let w = |i: usize| words.get(i).map(String::as_str);
    let replace = |i: usize| -> Result<bool> {
        match w(i) {
            None => Ok(false),
            Some("replace") => Ok(true),
            Some(other) => bail!("state: unexpected {other} (only `replace`)"),
        }
    };
    let name = |i: usize| w(i).with_context(|| format!("{HOW}: a name is missing"));
    let (m, p, n) = match w(0) {
        Some("list") => (state::LIST, Value::Null, 1),
        Some("save") => (
            state::SAVE,
            json!({ "name": name(1)?, "replace": replace(2)? }),
            3,
        ),
        Some("load") => (state::LOAD, json!({ "name": name(1)? }), 2),
        Some("drop") => (state::DROP, json!({ "name": name(1)? }), 2),
        Some("fork") => (
            state::FORK,
            json!({ "from": name(1)?, "name": name(2)?, "replace": replace(3)? }),
            4,
        ),
        _ => bail!("{HOW}"),
    };
    if let Some(extra) = words.get(n) {
        bail!("state: unexpected {extra}");
    }
    Ok((m.into(), p))
}

/// A call's method and params from its words.
/// The method a call makes, for a policy check; `None` for a form that
/// isn't one call (`watch`, `picture`, `frame`, `flight show`) or that
/// doesn't parse.
pub fn call_method(words: &[String]) -> Option<String> {
    let first = words.first().map(String::as_str);
    if matches!(first, Some("watch" | "picture" | "frame" | "games" | "postmortem" | "raw-diff"))
        || (first == Some("flight") && words.get(1).is_some_and(|w| w == "show"))
    {
        return None;
    }
    parse_call(words).ok().map(|(m, _)| m)
}

fn parse_call(words: &[String]) -> Result<(String, Value)> {
    if let Some(hot) = crate::agent_hot_cmd::parse(words) {
        return hot;
    }
    if let Some(r) = crate::agent_flight::parse(words) {
        return r;
    }
    if let Some(r) = crate::agent_raw::parse(words) {
        return r;
    }
    let name = words[0].as_str();
    let arg = words.get(1);
    let extra = |n: usize| -> Result<()> {
        if words.len() > n {
            bail!("{name}: unexpected {}", words[n]);
        }
        Ok(())
    };
    let bare = match name {
        "status" => Some(method::STATUS),
        "methods" => Some(method::METHODS),
        "counters" => Some(method::PROFILE_COUNTERS),
        "features" => Some(method::FEATURES),
        "claim" => Some(method::CLAIM),
        "release" => Some(method::RELEASE),
        "resume" => Some(method::RESUME),
        "stop" => Some(method::INPUT_STOP),
        "unpress" => Some(method::INPUT_RELEASE),
        "padstate" => Some(method::INPUT_STATE),
        "hostpads" => Some(method::INPUT_HOST),
        "sample-stop" => Some(method::SAMPLE_STOP),
        "sample-status" => Some(method::SAMPLE_STATUS),
        "hostperf" => Some(method::HOST_PERF),
        "hostmetrics" => Some(method::HOST_METRICS),
        "hostaudit" => Some(method::HOST_AUDIT),
        "render" => Some(agent_proto_render::method::RENDER_STATS),
        "flatmem" => Some(method::PROFILE_MEMORY),
        "ui" => Some(method::UI_SCREEN),
        _ => None,
    };
    if let Some(m) = bare {
        extra(1)?;
        return Ok((m.into(), Value::Null));
    }
    let (m, p) = match name {
        "count" => (
            method::WORLD_COUNT,
            match arg {
                None => Value::Null,
                Some(g) => json!({ "group_by": g }),
            },
        ),
        "hostmemory" => (
            method::HOST_MEMORY,
            match arg.map(String::as_str) {
                None => Value::Null,
                Some("report") => json!({ "report": true }),
                Some(_) => bail!("hostmemory takes only the optional argument report"),
            },
        ),
        "hostthreads" => (
            method::HOST_THREADS,
            match arg {
                None => Value::Null,
                Some(_) => json!({ "window_ms": number(arg, "hostthreads")? }),
            },
        ),
        "query" => (method::WORLD_QUERY, json_arg(arg)?),
        "loads" => (
            method::LOAD_TIMELINE,
            match arg {
                None => Value::Null,
                Some(_) => json!({ "last": number(arg, "loads")? }),
            },
        ),
        "fallbacks" => (
            method::PROFILE_FALLBACKS,
            match arg {
                None => Value::Null,
                Some(_) => json!({ "top": number(arg, "fallbacks")? }),
            },
        ),
        "slowpages" => (
            method::PROFILE_MEMORY_PAGES,
            match arg.map(String::as_str) {
                None => Value::Null,
                Some("on") => json!({ "census": true }),
                Some("off") => json!({ "census": false }),
                Some(_) => json!({ "top": number(arg, "slowpages")? }),
            },
        ),
        "faults" => (
            method::PROFILE_FAULTS,
            match arg {
                None => Value::Null,
                Some(_) => json!({ "top": number(arg, "faults")? }),
            },
        ),
        "stores" => (
            method::PROFILE_STORES,
            match arg.map(String::as_str) {
                None => Value::Null,
                Some("reset") => json!({ "reset": true }),
                Some(_) => json!({ "top": number(arg, "stores")? }),
            },
        ),
        "object" => (
            method::WORLD_OBJECT,
            json!({ "id": arg.context("object needs an id, e.g. actor.e1230045")? }),
        ),
        "pause" => (
            method::PAUSE,
            match arg {
                None => Value::Null,
                Some(_) => json!({ "max_ms": number(arg, "pause")? }),
            },
        ),
        "step" => (method::STEP, json!({ "ticks": number(arg, "step")? })),
        "press" => {
            let buttons: Vec<&str> = arg
                .context("press needs buttons, e.g. a or start+a")?
                .split('+')
                .filter(|b| !b.is_empty())
                .collect();
            let ms = match words.get(2) {
                Some(_) => number(words.get(2), "press's ms")?,
                None => 150,
            };
            extra(3)?;
            return Ok((
                method::INPUT_PAD.into(),
                json!({ "steps": [{ "buttons": buttons, "ms": ms }] }),
            ));
        }
        "stick" => {
            let side = arg.context("stick needs left or right")?;
            if side != "left" && side != "right" {
                bail!("stick: left or right, not {side}");
            }
            let axis = |i: usize| -> Result<f64> {
                words
                    .get(i)
                    .context("stick needs x and y, -1 to 1")?
                    .parse::<f64>()
                    .context("stick needs x and y, -1 to 1")
            };
            let mut step = json!({});
            step[side.as_str()] = json!([axis(2)?, axis(3)?]);
            if words.len() > 4 {
                step["ms"] = json!(number(words.get(4), "stick's ms")?);
            }
            extra(5)?;
            return Ok((method::INPUT_PAD.into(), json!({ "steps": [step] })));
        }
        "pad" => {
            let p = json_arg(arg)?;
            if !p.is_object() {
                bail!(
                    "pad needs JSON steps, e.g. '{{\"steps\":[{{\"buttons\":[\"a\"],\"ms\":100}}]}}'"
                );
            }
            (method::INPUT_PAD, p)
        }
        "route" => {
            let legs = json_arg(arg)?;
            if !legs.is_array() {
                bail!("route needs a JSON array of legs, e.g. '[{{\"wait\":30}}]'");
            }
            (method::INPUT_ROUTE, json!({ "legs": legs }))
        }
        "route-status" => (
            method::INPUT_ROUTE_STATUS,
            match arg {
                None => Value::Null,
                Some(_) => json!({ "player": number(arg, "route-status")? }),
            },
        ),
        "record" => {
            let name = arg.context("record needs a name")?;
            let p = match words.get(2).map(String::as_str) {
                None => json!({ "name": name }),
                Some("replace") => json!({ "name": name, "replace": true }),
                Some(other) => bail!("record: unexpected {other} (only `replace`)"),
            };
            extra(3)?;
            return Ok((method::INPUT_RECORD.into(), p));
        }
        "replay" => (
            method::INPUT_REPLAY,
            json!({ "name": arg.context("replay needs a name")? }),
        ),
        "capture" => {
            let n = arg.context("capture needs ticks (300) or milliseconds (5000ms)")?;
            let mut p = match n.strip_suffix("ms") {
                Some(ms) => json!({ "ms": number(Some(&ms.to_owned()), "capture")? }),
                None => json!({ "ticks": number(Some(n), "capture")? }),
            };
            match words.get(2).map(String::as_str) {
                None => {}
                Some("sample") => p["sample"] = json!(true),
                Some(other) => bail!("capture: unexpected {other} (only `sample`)"),
            }
            extra(3)?;
            return Ok((method::PROFILE_CAPTURE.into(), p));
        }
        "sample-start" => (
            method::SAMPLE_START,
            match arg {
                None => Value::Null,
                Some(_) => json!({ "hz": number(arg, "sample-start")? }),
            },
        ),
        "state" => return state_call(&words[1..]),
        "wait" => {
            let until = json_arg(arg)?;
            if until.is_null() {
                bail!("wait needs a JSON condition, e.g. '{{\"phase\":\"gameplay\"}}'");
            }
            let mut p = json!({ "until": until });
            if words.len() > 2 {
                p["timeout_ms"] = json!(number(words.get(2), "wait's timeout")?);
            }
            extra(3)?;
            return Ok((method::WAIT.into(), p));
        }
        "when" => {
            let until = json_arg(arg)?;
            if until.is_null() || words.len() < 3 {
                bail!("when needs a JSON condition and a timeout in ms, e.g. when '{{\"phase\":\"gameplay\"}}' 60000");
            }
            let p = json!({ "until": until, "timeout_ms": number(words.get(2), "when's timeout")? });
            extra(3)?;
            return Ok((method::WHEN.into(), p));
        }
        m if m.contains('.') => {
            extra(2)?;
            return Ok((m.into(), json_arg(arg)?));
        }
        other => return Err(HELP.error(format!("{other}: not a method or short form"))),
    };
    extra(2)?;
    Ok((m.into(), p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn help_documents_every_flag() {
        // The flags of picture, ui-crawl, flight show and postmortem are read
        // in agent_picture.rs, agent_ui_crawl.rs, agent_flight.rs and mem_cmd.rs;
        // `--diff` is read below a `#[cfg(test)]` helper, where the scan stops.
        cli_help::assert_help_documented!(
            super::HELP,
            &[
                "--stream", "--width", "--fps", "--frames", "--depth", "--budget-ms",
                "--from-current", "--require-clanker", "--remote", "--kind", "--from",
                "--to", "--field", "--pid", "--diff",
            ]
        );
        // Every flag those files read is in the one `h2 agent` help.
        let all: Vec<String> = HELP.flags().into_iter().collect();
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        for file in ["agent_picture", "agent_ui_crawl", "agent_flight", "agent_run", "agent_sim", "agent_maps", "agent_raw", "agent_hot_cmd"] {
            cli_help::check_source(
                &[&HELP],
                &format!("crates/apps/cmd-dev/src/{file}.rs"),
                env!("CARGO_MANIFEST_DIR"),
                &all,
            );
        }
    }

    fn words(s: &str) -> Vec<String> {
        split(s).unwrap()
    }

    #[test]
    fn frame_compare_takes_two_files_and_a_diff() {
        let p = compare_params(&words("a.png --diff d.png b.png")).unwrap();
        assert_eq!(
            p,
            agent_proto_render::CompareParams {
                a: "a.png".into(),
                b: "b.png".into(),
                diff: Some("d.png".into()),
            }
        );
        assert_eq!(compare_params(&words("a.png b.png")).unwrap().diff, None);
        assert!(compare_params(&words("a.png")).is_err());
        assert!(compare_params(&words("a.png b.png c.png")).is_err());
        assert!(compare_params(&words("a.png b.png --diff")).is_err());
    }

    #[test]
    fn json_stays_one_word() {
        assert_eq!(
            words(r#"query {"kind": ["actor"], "limit": 5}"#),
            ["query", r#"{"kind": ["actor"], "limit": 5}"#]
        );
        assert_eq!(words("  step   3 "), ["step", "3"]);
        assert!(split("query {oops").is_err());
    }

    #[test]
    fn short_forms_become_methods() {
        let c = |s: &str| parse_call(&words(s)).unwrap();
        assert_eq!(c("status"), ("session.status".into(), Value::Null));
        assert_eq!(
            c("count team"),
            ("world.count".into(), json!({"group_by": "team"}))
        );
        assert_eq!(
            c("object actor.e1230045"),
            ("world.object".into(), json!({"id": "actor.e1230045"}))
        );
        assert_eq!(c("step 30"), ("session.step".into(), json!({"ticks": 30})));
        assert_eq!(
            c("pause 5000"),
            ("session.pause".into(), json!({"max_ms": 5000}))
        );
        assert_eq!(
            c(r#"wait {"phase": "gameplay"} 9000"#),
            (
                "session.wait".into(),
                json!({"until": {"phase": "gameplay"}, "timeout_ms": 9000})
            )
        );
        assert_eq!(
            c(r#"when {"phase": "gameplay"} 9000"#),
            (
                "session.when".into(),
                json!({"until": {"phase": "gameplay"}, "timeout_ms": 9000})
            )
        );
        assert!(parse_call(&words(r#"when {"phase": "gameplay"}"#)).is_err());
        assert_eq!(
            c(r#"world.query {"limit": 1}"#),
            ("world.query".into(), json!({"limit": 1}))
        );
        assert_eq!(
            c(r#"pad {"player": 1, "steps": [{"buttons": ["a"], "ticks": 4}]}"#),
            (
                "input.pad".into(),
                json!({"player": 1, "steps": [{"buttons": ["a"], "ticks": 4}]})
            )
        );
        assert_eq!(
            c(r#"route [{"move_to": [1, 2, 3], "crouch": false}, {"wait": 30}]"#),
            (
                "input.route".into(),
                json!({"legs": [{"move_to": [1, 2, 3], "crouch": false}, {"wait": 30}]})
            )
        );
        assert_eq!(c("route-status"), ("input.route.status".into(), Value::Null));
        assert_eq!(
            c("route-status 1"),
            ("input.route.status".into(), json!({"player": 1}))
        );
        assert_eq!(c("padstate"), ("input.state".into(), Value::Null));
        assert_eq!(c("hostpads"), ("input.host".into(), Value::Null));
        assert_eq!(
            c("record fight replace"),
            (
                "input.record".into(),
                json!({"name": "fight", "replace": true})
            )
        );
        assert_eq!(
            c("replay fight"),
            ("input.replay".into(), json!({"name": "fight"}))
        );
        assert_eq!(c("stop"), ("input.stop".into(), Value::Null));
        assert_eq!(
            c("capture 300"),
            ("profile.capture".into(), json!({"ticks": 300}))
        );
        assert_eq!(
            c("capture 5000ms sample"),
            (
                "profile.capture".into(),
                json!({"ms": 5000, "sample": true})
            )
        );

        assert_eq!(
            c("press start+a"),
            (
                "input.pad".into(),
                json!({"steps": [{"buttons": ["start", "a"], "ms": 150}]})
            )
        );
        assert_eq!(
            c("press rt 400"),
            (
                "input.pad".into(),
                json!({"steps": [{"buttons": ["rt"], "ms": 400}]})
            )
        );
        assert_eq!(
            c("stick left 0 1 2000"),
            (
                "input.pad".into(),
                json!({"steps": [{"left": [0.0, 1.0], "ms": 2000}]})
            )
        );
        assert_eq!(
            c("stick right -0.5 0"),
            (
                "input.pad".into(),
                json!({"steps": [{"right": [-0.5, 0.0]}]})
            )
        );
        assert_eq!(c("unpress"), ("input.release".into(), Value::Null));
        assert_eq!(
            c("sample-start 2000"),
            ("profile.sample.start".into(), json!({"hz": 2000}))
        );
        assert_eq!(
            c("sample-stop"),
            ("profile.sample.stop".into(), Value::Null)
        );
        assert_eq!(c("hostmemory"), ("host.memory".into(), Value::Null));
        assert_eq!(c("hostmemory report"), ("host.memory".into(), json!({"report": true})));
        assert_eq!(c("hostperf"), ("host.perf".into(), Value::Null));
        assert_eq!(c("hostmetrics"), ("host.metrics".into(), Value::Null));
        assert_eq!(c("hostthreads"), ("host.threads".into(), Value::Null));
        assert_eq!(c("hostthreads 250"), ("host.threads".into(), json!({"window_ms": 250})));
        assert_eq!(c("ui"), ("ui.screen".into(), Value::Null));
        assert_eq!(c("render"), ("render.stats".into(), Value::Null));
        assert_eq!(c("flatmem"), ("profile.memory".into(), Value::Null));
        assert_eq!(
            c("fallbacks 5"),
            ("profile.fallbacks".into(), json!({"top": 5}))
        );
        assert_eq!(c("fallbacks"), ("profile.fallbacks".into(), Value::Null));
        assert_eq!(c("faults 5"), ("profile.faults".into(), json!({"top": 5})));
        assert_eq!(c("slowpages"), ("profile.memory.pages".into(), Value::Null));
        assert_eq!(c("slowpages on"), ("profile.memory.pages".into(), json!({"census": true})));
        assert_eq!(c("slowpages off"), ("profile.memory.pages".into(), json!({"census": false})));
        assert_eq!(c("slowpages 5"), ("profile.memory.pages".into(), json!({"top": 5})));
        assert_eq!(c("faults"), ("profile.faults".into(), Value::Null));
        assert_eq!(c("stores"), ("profile.stores".into(), Value::Null));
        assert_eq!(c("stores 5"), ("profile.stores".into(), json!({"top": 5})));
        assert_eq!(c("stores reset"), ("profile.stores".into(), json!({"reset": true})));
        assert_eq!(c("loads 3"), ("load.timeline".into(), json!({"last": 3})));
        assert_eq!(
            c("state save fight"),
            (
                "state.save".into(),
                json!({"name": "fight", "replace": false})
            )
        );
        assert_eq!(
            c("state save fight replace"),
            (
                "state.save".into(),
                json!({"name": "fight", "replace": true})
            )
        );
        assert_eq!(
            c("state load fight"),
            ("state.load".into(), json!({"name": "fight"}))
        );
        assert_eq!(c("state list"), ("state.list".into(), Value::Null));
        assert_eq!(
            c("state drop fight"),
            ("state.drop".into(), json!({"name": "fight"}))
        );
        assert_eq!(
            c("state fork fight fight.b"),
            (
                "state.fork".into(),
                json!({"from": "fight", "name": "fight.b", "replace": false})
            )
        );
        assert_eq!(frame_params(&words("frame")).unwrap(), json!({"arm": true}));
        assert_eq!(
            frame_params(&words("frame draws snap 0,3")).unwrap(),
            json!({"arm": true, "draws": true, "snap": [0, 3]})
        );
        assert_eq!(
            frame_params(&words("frame constants 0..2,c10 max 50")).unwrap(),
            json!({
                "arm": true,
                "draws": true,
                "constants": [0, 1, 2, 10],
                "max_draws": 50
            })
        );
        for bad in [
            "frame loud",
            "frame snap",
            "frame snap x",
            "frame constants",
            "frame constants 5..3",
            "frame constants x",
            "frame max",
        ] {
            assert!(frame_params(&words(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn xbox_addresses_become_tcp_endpoints() {
        assert_eq!(xbox_endpoint("10.0.3.29"), "tcp://10.0.3.29:4720");
        assert_eq!(
            xbox_endpoint("https://10.0.3.29:11443/"),
            "tcp://10.0.3.29:4720"
        );
        assert_eq!(xbox_endpoint("10.0.3.29:5000"), "tcp://10.0.3.29:5000");
        assert!(looks_like_host("10.0.3.29") && looks_like_host("xbox.lan"));
        for call in [
            "status",
            "press",
            "session.status",
            "collision.trace",
            "input.pad",
            "-",
            "watch",
        ] {
            assert!(!looks_like_host(call), "{call}");
        }
        for call in agent_proto::sim::method::EDITS {
            assert!(!looks_like_host(call), "{call}");
        }
        assert!(!looks_like_host(agent_proto::sim::method::SANDBOX_APPLY));
    }

    #[test]
    fn mistakes_are_refused() {
        for s in [
            "press",
            "press a x",
            "stick up 0 1",
            "stick left 0",
            "step",
            "step x",
            "wait",
            "object",
            "status now",
            "dance",
            "query {}  extra",
            "pad",
            "pad [1]",
            "route",
            "route {}",
            "route [] extra",
            "route-status first",
            "record",
            "record a twice",
            "replay",
            "capture",
            "capture soon",
            "capture 30 loud",
            "fallbacks many",
            "state",
            "state save",
            "state load",
            "state list now",
            "state save a twice",
            "state fork a",
            "state nap a",
        ] {
            assert!(parse_call(&words(s)).is_err(), "{s}");
        }
    }
}
