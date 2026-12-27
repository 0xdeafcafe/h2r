//! The lab's client commands (`h2 lab status|run|...`), and `h2 lab record`.

use std::cell::Cell;
use std::io::{self, BufRead, BufReader, IsTerminal, Read, Seek, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Command;

use agent_proto::local_socket::UnixStream;
use anyhow::{Context, Result, bail, ensure};
use cli_help::{Help, Row};
use content::disc_mark::{self, Way};
use serde_json::{Value, json};

use super::proto::{self, BuildSpec, RunReq, SimReq};
use super::transfer::Artifacts;
use super::{HELP, buildtime, default_socket, discovery, forensics, lan, simbench, transfer};

mod studio;

/// The flags every client command takes (see `remote`).
pub const CONNECT: &[Row] = &[
    ("--host <NAME|IP[:PORT]|local>", "the lab host: a Bonjour name, an address, or this Mac (default: $H2_LAB_HOST)"),
    ("--socket <PATH>", "with --host local, the host's socket (default: $H2_LAB_SOCKET, else the cache's lab.sock)"),
];

/// Which commit a run or build uses (see `Source`).
pub const SOURCE: &[Row] = &[
    ("--branch <NAME>", "build this branch, synced first (default: this checkout's branch)"),
    ("--rev <REV>", "build this commit, which the host already has"),
    ("--current", "run the host's own h2 and image as they are"),
    ("--no-sync", "use the host's last synced lab/<branch> without syncing"),
];

/// What a build is made with.
pub const BUILD: &[Row] = &[
    ("--feature <F>", "a cargo feature to build with (repeatable)"),
    ("--build-env <KEY=VALUE>", "a build variable such as H2_OPT=2 (repeatable)"),
];

const PLAY: &[Row] = &[
    ("--no-audio", "no sound"),
    ("--no-gamepads", "ignore gamepads"),
    ("--no-vsync", "do not wait for vertical sync"),
    ("--unpaced", "run as fast as possible"),
    ("--fullscreen", "fullscreen window"),
    ("--nearest", "nearest-neighbour scaling"),
    ("--no-watermark", "hide the development watermark"),
    ("--no-mappack", "skip installing the map pack"),
    ("--no-halo1", "skip Halo 1"),
    ("--status", "print frame rates once a second"),
    ("--offline", "no Live"),
    ("--fps <N>", "frame rate: 30, 60, 120 or uncapped"),
    ("--aspect <A>", "source, 4:3 or 16:9"),
    ("--scaling <S>", "fit, integer or stretch"),
    ("--icons <SET>", "button icons: auto, xbox, xbox360, playstation, keyboard or remote"),
    ("--slices <N>", "stop after N slices"),
    ("--transfers <N>", "transfers per slice"),
    ("--set <KEY=VALUE>", "a setting for this run (repeatable)"),
];

pub static HELP_RUN: Help = Help {
    name: "h2 lab run",
    usage: &[
        "h2 lab run --name <TEXT> [OPTIONS] [-- PLAY FLAGS]",
        "h2 lab run --name <TEXT> --dedicated [OPTIONS]",
        "h2 lab run --name <TEXT> --bots <N> --map <MAP> [OPTIONS]",
    ],
    summary: "Start a game on the lab host, building its image first unless cached, and print the job id.",
    commands: &[],
    options: &[
        ("--name <TEXT>", "the job's label, up to 60 characters (required)"),
        ("--level <MAP>", "the map to start; halo2/<MAP> or halo3/<MAP> where both hold it"),
        ("--difficulty <D>", "easy, normal, heroic or legendary"),
        ("--frames <N>", "stop after N presents"),
        ("--stats-from <N>", "report frame stats from present N"),
        ("--no-stats", "do not write frames.csv"),
        ("--replay <NAME>", "replay this recording's input"),
        ("--record <NAME>", "record input into this recording"),
        ("--film <NAME>", "record a film into the host's film library"),
        ("--perf", "profile into the run's profile/ (builds with feature perf)"),
        ("--env <KEY=VALUE>", "an environment variable for the game (repeatable)"),
        ("--fresh-data", "an empty data folder for this run only"),
        ("--own-data", "the host Mac's own data root, accounts and settings"),
        ("--mem-limit <SIZE>", "cap the game's memory footprint (default: the host's)"),
        ("--note <TEXT>", "a note kept in the run's metadata"),
        ("--serve", "no frame limit; drive it with agent until stop (not with --wait); a --level game never ends by itself"),
        ("--time-limit <SECS>", "with --level, the game's time limit; 0 for none and no score to win (default for --serve)"),
        ("--wait", "wait for the job, fetch it and print where it went"),
        ("--to <DIR>", "with --wait, where to fetch (default: $RUSH_KEEP/lab, else ./lab)"),
    ],
    sections: &[
        ("BUILD SOURCE", SOURCE),
        ("BUILD", BUILD),
        (
            "DEDICATED HOST",
            &[
                ("--dedicated", "a headless System Link host until stop, driven by agent (not with --wait)"),
                ("--host-bots", "let the host accept phantom bots"),
                ("--map <MAP>", "open a lobby on this map"),
                ("--variant <NAME>", "the lobby's game variant (needs --map; default Slayer); with --level, the stock game type played"),
                ("--max-players <N>", "the lobby's player limit, 1 to 16 (default 8)"),
                ("--base-port <PORT>", "XNet base UDP port (default 3174; never 3074-3080)"),
            ],
        ),
        (
            "BOT GAME",
            &[
                ("--bots <N>", "a rendered Clankers custom game with N bots, 1 to 15"),
                ("--map <MAP>", "the map it plays (required)"),
            ],
        ),
        ("PLAY FLAGS (after --)", PLAY),
        ("CONNECTION", CONNECT),
    ],
    examples: &[
        "h2 lab run --host mac --name smoke --level lockout --frames 600 --wait",
        "h2 lab run --host mac --name film --level lockout --film demo --wait",
        "h2 lab run --host mac --name lobby --dedicated --map lockout",
        "h2 lab run --host mac --name bots --bots 7 --map lockout --serve",
    ],
    see: &["docs/apps/cli/lab-runs.md"],
};

pub static HELP_AGENT: Help = Help {
    name: "h2 lab agent",
    usage: &["h2 lab agent <ID|player> <METHOD> [JSON-PARAMS] [--timeout <S>] [--pid <N>] [--act]"],
    summary: "Make one `h2 agent` call against a run's game, on the host.",
    commands: &[],
    options: &[
        ("--timeout <S>", "seconds the call may take"),
        ("--pid <N>", "with player, which game when several are open"),
        ("--act", "with player, allow calls that claim or change the game"),
    ],
    sections: &[(
        "ARGUMENTS",
        &[
            ("<ID|player>", "a run's job id, or player for the game the player started"),
            ("<METHOD>", "an agent API method (`session.methods` lists them); `-` reads a script from stdin"),
        ],
    ), ("CONNECTION", CONNECT)],
    examples: &[
        "h2 lab agent --host mac 0003 session.methods",
        "h2 lab agent --host mac player session.methods --pid 4242",
    ],
    see: &["docs/apps/cli/lab-runs.md"],
};

pub static HELP_BENCH: Help = Help {
    name: "h2 lab bench",
    usage: &["h2 lab bench --name <TEXT> --level <MAP> [OPTIONS] [-- PLAY FLAGS]"],
    summary: "Run a level on the host, capture its ticks and print one summary line of the frame times.",
    commands: &[],
    options: &[
        ("--name <TEXT>", "the job's label (required)"),
        ("--level <MAP>", "the map to play (required)"),
        ("--difficulty <D>", "easy, normal, heroic or legendary"),
        ("--scale <N>", "render scale (sets H2_RENDER_SCALE)"),
        ("--ticks <N>", "ticks to capture, 1 to 36000 (default 600)"),
        ("--timeout <S>", "seconds to wait for gameplay (default 600)"),
        ("--env <KEY=VALUE>", "an environment variable for the game (repeatable)"),
        ("--fresh-data", "an empty data folder for this run only"),
        ("--note <TEXT>", "a note kept in the run's metadata"),
        ("--to <DIR>", "where to fetch the run (default: $RUSH_KEEP/lab, else ./lab)"),
    ],
    sections: &[
        ("BUILD SOURCE", SOURCE),
        ("BUILD", BUILD),
        ("PLAY FLAGS (after --)", PLAY),
        ("CONNECTION", CONNECT),
    ],
    examples: &[
        "h2 lab bench --host mac --name base --level lockout",
        "h2 lab bench --host mac --name scale2 --level lockout --scale 2 --ticks 1200",
    ],
    see: &["docs/apps/cli/lab-runs.md"],
};

pub static HELP_RECORD: Help = Help {
    name: "h2 lab record",
    usage: &["h2 lab record --name <TEXT> --level <MAP> [OPTIONS] [-- PLAY FLAGS]"],
    summary: "Play a level with your input recorded, through the host when it runs, else directly.",
    commands: &[],
    options: &[
        ("--name <TEXT>", "the job's label (required)"),
        ("--level <MAP>", "the map to play (required)"),
        ("--difficulty <D>", "easy, normal, heroic or legendary"),
        ("--record <NAME>", "the recording's name (default: the job name)"),
        ("--socket <PATH>", "the host's socket (default: $H2_LAB_SOCKET, else the cache's lab.sock)"),
    ],
    sections: &[
        (
            "WITH NO HOST RUNNING",
            &[
                ("--root <DIR>", "the lab root"),
                ("--repo <DIR>", "the checkout to build from"),
                ("--disc <ISO>", "the disc to play"),
                ("--h2 <PATH>", "the h2 to play with"),
                ("--out <DIR>", "the image folder"),
                ("--data <DIR>", "the data root"),
            ],
        ),
        ("PLAY FLAGS (after --)", PLAY),
    ],
    examples: &["h2 lab record --name lap --level lockout", "h2 lab record --name lap --level lockout --record lockout-lap"],
    see: &["docs/apps/cli/lab-runs.md"],
};

pub static HELP_BUILD: Help = Help {
    name: "h2 lab build",
    usage: &["h2 lab build [--branch <NAME> | --rev <REV>] [OPTIONS]"],
    summary: "Build an image or check selected Rust packages on the host.",
    commands: &[],
    options: &[
        ("--branch <NAME>", "build this branch, synced first (default: this checkout's branch)"),
        ("--rev <REV>", "build this commit, which the host already has"),
        ("--no-sync", "use the host's last synced lab/<branch> without syncing"),
        ("--check <PACKAGE>", "cargo check --locked --tests for this package (repeatable, no image or build options)"),
        ("--wait", "wait for the build or check to finish"),
    ],
    sections: &[("BUILD", BUILD), ("CONNECTION", CONNECT)],
    examples: &[
        "h2 lab build --host mac --wait",
        "h2 lab build --host mac --branch lane/x --feature perf",
        "h2 lab build --host mac --check map --check tags --wait",
    ],
    see: &["docs/apps/cli/lab.md"],
};

pub static HELP_TEST: Help = Help {
    name: "h2 lab test",
    usage: &["h2 lab test --name <TEXT> [--branch <NAME> | --rev <REV>] -p <PACKAGE>... [OPTIONS]"],
    summary: "Run Rust test suites on the host with cargo xtask test and summarize the results.",
    commands: &[],
    options: &[
        ("--name <TEXT>", "the job's label, up to 60 characters (required)"),
        ("-p, --package <PACKAGE>", "a package to test (repeatable, 1 to 32)"),
        ("-E, --filter <EXPR>", "a nextest filter expression (no ledger, no doctests)"),
        ("--disc", "the disc tier too, with the host's disc (H2_XBE, H2_DISC, H1_ISO)"),
        ("--branch <NAME>", "test this branch, synced first (default: this checkout's branch)"),
        ("--rev <REV>", "test this commit, which the host already has"),
        ("--no-sync", "use the host's last synced lab/<branch> without syncing"),
        ("--wait", "wait, fetch the run and print its summary; exit 1 when a test failed"),
        ("--to <DIR>", "with --wait, where to fetch (default: $RUSH_KEEP/lab, else ./lab)"),
    ],
    sections: &[("CONNECTION", CONNECT)],
    examples: &[
        "h2 lab test --host lab-mac --name map --branch master -p map --wait",
        "h2 lab test --host lab-mac --name 'engine disc' -p engine -p lift --disc --wait --to /tmp/lab",
        "h2 lab test --host lab-mac --name one -p h2-lab -E 'test(/summary/)' --wait",
    ],
    see: &["docs/apps/cli/lab.md"],
};

pub static HELP_WAIT: Help = Help {
    name: "h2 lab wait",
    usage: &["h2 lab wait <ID> [--until running] [--timeout <SECONDS>]"],
    summary: "Wait for a job to finish, or to start running, and print its state.",
    commands: &[],
    options: &[
        ("--until running", "return once the job runs (a run once its game's agent socket answers), or ends"),
        ("--timeout <SECONDS>", "stop waiting after this long"),
    ],
    sections: &[
        ("EXIT STATUS", &[("0", "done or skipped"), ("1", "failed or stopped"), ("3", "still running")]),
        (
            "EXIT STATUS WITH --until running",
            &[("0", "running"), ("1", "ended first: failed, stopped, skipped or done"), ("3", "timed out")],
        ),
        ("CONNECTION", CONNECT),
    ],
    examples: &[
        "h2 lab wait --host mac 0003",
        "h2 lab wait --host mac 0003 --timeout 600",
        "h2 lab wait --host mac 0003 --until running --timeout 1800",
    ],
    see: &["docs/apps/cli/lab.md"],
};

pub static HELP_KACHE: Help = Help {
    name: "h2 lab kache",
    usage: &["h2 lab kache status | limit <GiB> | update"],
    summary: "Inspect the host's compiler cache or maintain it between jobs.",
    commands: &[
        ("status", "show the installed version, daemon state and configured size limit"),
        ("limit <GiB>", "set the host user's local cache budget (2 to 128 GiB)"),
        ("update", "upgrade a supported Cargo installation without restarting the daemon"),
    ],
    options: &[],
    sections: &[("CONNECTION", CONNECT)],
    examples: &["h2 lab kache status --host lab-mac", "h2 lab kache limit 8 --host lab-mac"],
    see: &["docs/apps/cli/lab.md"],
};

fn kache_request(args: &[String]) -> Result<Value> {
    let req = match args {
        [op] if op == "status" => json!({"cmd": "kache_status"}),
        [op] if op == "update" => json!({"cmd": "kache_update"}),
        [op, size] if op == "limit" => {
            let gib = size.parse::<u32>().context("expected a size in whole GiB")?;
            proto::validate(&proto::Request::KacheLimit { gib })?;
            json!({"cmd": "kache_limit", "gib": gib})
        }
        _ => return Err(HELP_KACHE.error("expected status, limit <GiB> or update")),
    };
    Ok(req)
}

pub static HELP_CLEAN: Help = Help {
    name: "h2 lab clean",
    usage: &["h2 lab clean [--all]"],
    summary: "Free the host's disk: old runs, unused image folders, the object cache and the Cargo target.",
    commands: &[],
    options: &[("--all", "also empty the rest and the checkout")],
    sections: &[("CONNECTION", CONNECT)],
    examples: &["h2 lab clean --host mac", "h2 lab clean --host mac --all"],
    see: &["docs/apps/cli/lab.md"],
};

pub static HELP_RUNS: Help = Help {
    name: "h2 lab runs",
    usage: &["h2 lab runs [--limit <N>] [--json]"],
    summary: "List the host's recent jobs.",
    commands: &[],
    options: &[("--limit <N>", "how many jobs to list"), ("--json", "print the host's answer as JSON")],
    sections: &[("CONNECTION", CONNECT)],
    examples: &["h2 lab runs --host mac", "h2 lab runs --host mac --limit 5 --json"],
    see: &["docs/apps/cli/lab.md"],
};

pub static HELP_STUDIO: Help = Help {
    name: "h2 lab studio",
    usage: &["h2 lab studio <ID|player> [--pid <N>] [--act] [--connect <PATH>]"],
    summary: "Relay agent API requests from stdin to one game on the host, one session, responses on stdout.",
    commands: &[],
    options: &[
        ("--pid <N>", "with `player`, which of several games"),
        ("--act", "allow calls that may change the game, not only reads"),
        ("--connect <PATH>", "relay on the local socket listening at PATH instead of stdin and stdout"),
    ],
    sections: &[("CONNECTION", CONNECT)],
    examples: &["h2 lab studio --host mac player", "h2 lab studio --host mac 0003 --act"],
    see: &["docs/apps/cli/lab.md"],
};

pub static HELP_LOGS: Help = Help {
    name: "h2 lab logs",
    usage: &["h2 lab logs <ID|current> [--follow]"],
    summary: "Show recent output of one job or of the active job.",
    commands: &[],
    options: &[("--follow", "keep printing as the job writes")],
    sections: &[("CONNECTION", CONNECT)],
    examples: &["h2 lab logs --host mac current --follow", "h2 lab logs --host mac 0003"],
    see: &["docs/apps/cli/lab.md"],
};

pub static HELP_FETCH: Help = Help {
    name: "h2 lab fetch",
    usage: &["h2 lab fetch <ID> [--to <DIR>]"],
    summary: "Copy a job's runs/<id> folder here and print where it went.",
    commands: &[],
    options: &[("--to <DIR>", "where to copy (default: $RUSH_KEEP/lab, else ./lab)")],
    sections: &[("CONNECTION", CONNECT)],
    examples: &["h2 lab fetch --host mac 0003", "h2 lab fetch --host mac 0003 --to /tmp/lab"],
    see: &["docs/apps/cli/lab.md"],
};

pub static HELP_MEM: Help = Help {
    name: "h2 lab mem",
    usage: &["h2 lab mem <ID> [--to <DIR>]"],
    summary: "Fetch a job's memory evidence and print its largest growers.",
    commands: &[],
    options: &[("--to <DIR>", "where to copy (default: $RUSH_KEEP/lab, else ./lab)")],
    sections: &[("CONNECTION", CONNECT)],
    examples: &["h2 lab mem --host mac 0003"],
    see: &["docs/apps/cli/lab.md"],
};

pub static HELP_PLAYER_DATA: Help = Help {
    name: "h2 lab player-data",
    usage: &["h2 lab player-data [--last <N>] [--to <DIR>]"],
    summary: "Fetch the player's newest `h2 play` sessions from the host, with no consent, and print each headline.",
    commands: &[],
    options: &[
        ("--last <N>", "how many sessions (default 3)"),
        ("--to <DIR>", "where to copy (default: $RUSH_KEEP/lab/player, else ./lab/player)"),
    ],
    sections: &[("CONNECTION", CONNECT)],
    examples: &["h2 lab player-data --host mac", "h2 lab player-data --host mac --last 1 --to /tmp/player"],
    see: &["docs/apps/cli/lab-runs.md"],
};

pub static HELP_PUT: Help = Help {
    name: "h2 lab put",
    usage: &["h2 lab put <FILE> [--as <NAME>] [--level <MAP>] [--difficulty <D>] [--commit <SHA>] [--pgo]"],
    summary: "Upload an input recording, or a PGO profile, to the host.",
    commands: &[],
    options: &[
        ("--as <NAME>", "the name on the host (default: the file's name)"),
        ("--level <MAP>", "the map the recording plays"),
        ("--difficulty <D>", "the difficulty it plays"),
        ("--commit <SHA>", "the commit it was recorded on"),
        ("--pgo", "upload a PGO profile instead of a recording"),
    ],
    sections: &[("CONNECTION", CONNECT)],
    examples: &["h2 lab put --host mac lap.bin --as lap --level lockout"],
    see: &["docs/apps/cli/lab-runs.md"],
};

pub static HELP_SYNC: Help = Help {
    name: "h2 lab sync",
    usage: &["h2 lab sync [--branch <NAME>]..."],
    summary: "Send branches to the host's checkout as lab/<name>.",
    commands: &[],
    options: &[("--branch <NAME>", "a branch to send (repeatable; default: this checkout's branch)")],
    sections: &[("CONNECTION", CONNECT)],
    examples: &["h2 lab sync --host mac", "h2 lab sync --host mac --branch lane/a --branch lane/b"],
    see: &["docs/apps/cli/lab.md"],
};

enum Remote {
    Local(PathBuf),
    Unspecified,
    Lan {
        name: String,
        addr: Cell<Option<SocketAddr>>,
    },
    /// The near ends of connections a test answers, in order.
    #[cfg(test)]
    Memory(std::cell::RefCell<std::collections::VecDeque<wire_tests::Pipe>>),
}

impl Remote {
    fn connect(&self) -> Result<Conn> {
        match self {
            Self::Local(path) => {
                let socket = UnixStream::connect(path).with_context(|| {
                    format!(
                        "connecting to {}: is `h2 lab host` running?",
                        path.display()
                    )
                })?;
                Ok(Conn::new(socket))
            }
            Self::Unspecified => {
                bail!("which host? specify --host NAME|IP|local or set H2_LAB_HOST")
            }
            Self::Lan { name, addr } => {
                // Validate the command before Bonjour discovery or a TCP connection.
                let address = match addr.get() {
                    Some(address) => address,
                    None => {
                        let address = discovery::resolve(name)?;
                        addr.set(Some(address));
                        address
                    }
                };
                Ok(Conn::new(lan::connect(name, address)?))
            }
            #[cfg(test)]
            Self::Memory(pipes) => {
                let pipe = pipes.borrow_mut().pop_front();
                Ok(Conn::new(pipe.context("no connection is left")?))
            }
        }
    }
}

trait Wire: Read + Write {}
impl<T: Read + Write> Wire for T {}

struct Conn(BufReader<Box<dyn Wire>>);

impl Conn {
    fn new(socket: impl Wire + 'static) -> Self {
        Self(BufReader::new(Box::new(socket)))
    }

    fn request(&mut self, req: Value) -> Result<()> {
        let w = self.0.get_mut();
        writeln!(w, "{req}")?;
        w.flush()?;
        Ok(())
    }

    fn reply(&mut self) -> Result<Value> {
        read_reply(&mut self.0)
    }

    fn log_reply(&mut self) -> Result<Value> {
        read_reply((&mut self.0).take(transfer::FRAME_MAX as u64))
    }

    fn call(&mut self, req: Value) -> Result<Value> {
        self.request(req)?;
        self.reply()
    }
}

fn read_reply(mut reader: impl BufRead) -> Result<Value> {
    let mut line = String::new();
    if reader.read_line(&mut line)? == 0 {
        bail!("the lab host closed the connection");
    }
    ensure!(line.ends_with('\n'), "unterminated lab reply");
    let value: Value =
        serde_json::from_str(&line).with_context(|| format!("bad answer {line:?}"))?;
    if value["ok"] != Value::Bool(true) {
        bail!("{}", value["error"].as_str().unwrap_or("the host refused"));
    }
    Ok(value)
}

/// Options every client command takes; the rest stay for the command.
fn remote(args: Vec<String>) -> Result<(Remote, Vec<String>)> {
    let mut host = std::env::var("H2_LAB_HOST").ok().filter(|h| !h.is_empty());
    let mut socket = None;
    let mut rest = Vec::new();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--" => {
                rest.push(a);
                rest.extend(it.by_ref());
            }
            "--host" => host = Some(it.next().context("--host needs a name, address or local")?),
            "--socket" => socket = Some(it.next().context("--socket needs a path")?),
            _ => rest.push(a),
        }
    }
    let target = match host {
        None => Remote::Unspecified,
        Some(name) if name == "local" => {
            Remote::Local(socket.map_or_else(default_socket, PathBuf::from))
        }
        Some(name) => {
            ensure!(socket.is_none(), "--socket requires --host local");
            Remote::Lan {
                name,
                addr: Cell::new(None),
            }
        }
    };
    Ok((target, rest))
}

pub fn run(cmd: &str, args: Vec<String>) -> Result<()> {
    let (r, args) = remote(args)?;
    match cmd {
        "status" => {
            no_more(&args)?;
            print(&r.connect()?.call(json!({"cmd": "status"}))?)
        }
        "update" => {
            no_more(&args)?;
            print(&r.connect()?.call(json!({"cmd": "update"}))?)
        }
        "kache" => {
            let request = kache_request(&args)?;
            print(&r.connect()?.call(request)?)
        }
        "run" => run_cmd(&r, args),
        "agent" => agent_cmd(&r, args),
        "studio" => studio::run(&r, args),
        "games" => {
            no_more(&args)?;
            let v = r.connect()?.call(json!({"cmd": "games"}))?;
            let games = v["games"].as_array().cloned().unwrap_or_default();
            if games.is_empty() {
                println!("no game the player started is listening on the host");
            }
            for g in games {
                println!(
                    "pid {}\tmap {}\t{}{}",
                    g["pid"].as_u64().map_or("-".into(), |p| p.to_string()),
                    g["map"].as_str().unwrap_or("-"),
                    g["phase"].as_str().unwrap_or("-"),
                    match (g["paused"].as_bool(), g["note"].as_str()) {
                        (Some(true), _) => " (paused)".to_owned(),
                        (_, Some(n)) => format!("not answering: {n}"),
                        _ => String::new(),
                    }
                );
            }
            Ok(())
        }
        "player-data" => player_data_cmd(&r, args),
        "bench" => bench_cmd(&r, args),
        "sim" => sim_cmd(&r, args),
        "buildtime" => buildtime_cmd(&r, args),
        "bake" => bake_cmd(&r, args),
        "build" => build_cmd(&r, args),
        "test" => test_cmd(&r, args),
        "wait" => {
            let (id, timeout, until) = wait_args(&args)?;
            let mut c = r.connect()?;
            let v = c.call(wait_request(&id, timeout, until))?;
            print(&v)?;
            if until {
                std::process::exit(running_exit(&v));
            }
            finished_ok(&v)
        }
        "stop" => {
            let [id] = args.as_slice() else {
                return Err(HELP.error("stop needs one job id"))
            };
            print(&r.connect()?.call(json!({"cmd": "stop", "id": id}))?)
        }
        "clean" => {
            let all = match args.as_slice() {
                [] => false,
                [flag] if flag == "--all" => true,
                _ => return Err(HELP_CLEAN.error("clean takes only --all")),
            };
            print(&r.connect()?.call(json!({"cmd": "clean", "all": all}))?)
        }
        "runs" => runs_cmd(&r, args),
        "logs" => logs_cmd(&r, args),
        "fetch" => {
            let (id, to) = forensics::fetch_args(cmd, args)?;
            let dest = fetch(&r, &id, to)?;
            println!("{}", dest.display());
            Ok(())
        }
        "mem" => {
            let (id, to) = forensics::fetch_args(cmd, args)?;
            let (dest, summary) = fetch_artifacts(&r, &id, to, Artifacts::Memory, forensics::Summary::read)?;
            println!("Memory evidence: {}", dest.display());
            summary.print()
        }
        "put" => put_cmd(&r, args),
        "recordings" => {
            no_more(&args)?;
            print(&r.connect()?.call(json!({"cmd": "recordings"}))?)
        }
        "sync" => {
            let mut branches = Vec::new();
            let mut it = args.into_iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--branch" => branches.push(it.next().context("--branch needs a name")?),
                    _ => return Err(HELP_SYNC.unknown(&a)),
                }
            }
            if branches.is_empty() {
                branches.push(current_branch()?);
            }
            for (b, sha) in sync(&r, &branches)? {
                println!("lab/{b} {sha}");
            }
            Ok(())
        }
        _ => Err(HELP.error(format!("unknown lab command {cmd:?}"))),
    }
}

fn no_more(args: &[String]) -> Result<()> {
    match args.first() {
        None => Ok(()),
        Some(arg) => Err(HELP.unknown(arg)),
    }
}

fn print(v: &Value) -> Result<()> {
    let mut v = v.clone();
    if let Some(o) = v.as_object_mut() {
        o.remove("ok");
    }
    println!("{}", serde_json::to_string_pretty(&v)?);
    Ok(())
}

/// `h2 lab wait`'s job id, `--timeout` and whether `--until running` was
/// given.
fn wait_args(args: &[String]) -> Result<(String, Option<f64>, bool)> {
    let mut id = None;
    let mut timeout = None;
    let mut until = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--timeout" => {
                timeout = Some(
                    it.next()
                        .context("--timeout needs seconds")?
                        .parse::<f64>()?,
                )
            }
            "--until" => {
                let state = it.next().context("--until needs a state")?;
                ensure!(state == proto::WAIT_RUNNING, "--until takes only {}", proto::WAIT_RUNNING);
                until = true;
            }
            _ if id.is_none() => id = Some(a.clone()),
            _ => return Err(HELP_WAIT.unknown(a)),
        }
    }
    Ok((
        id.ok_or_else(|| HELP_WAIT.error("wait needs a job id"))?,
        timeout,
        until,
    ))
}

/// The `wait` request: `until` only when asked, so a plain wait is the
/// request it always was.
fn wait_request(id: &str, timeout: Option<f64>, until: bool) -> Value {
    let mut req = json!({"cmd": "wait", "id": id, "timeout": timeout});
    if until {
        req["until"] = proto::WAIT_RUNNING.into();
    }
    req
}

/// Exit status for `wait --until running`: 0 once the job runs, 1 when it
/// ended first (failed, stopped, skipped or done), 3 when the wait timed out.
fn running_exit(v: &Value) -> i32 {
    if v["running"] == Value::Bool(true) {
        0
    } else if v["finished"] == Value::Bool(true) {
        1
    } else {
        3
    }
}

/// Exit status for `wait`: 0 for completed and skipped jobs, 1 when
/// a job failed or was stopped, 3 when it is still going.
fn finished_ok(v: &Value) -> Result<()> {
    if v["finished"] != Value::Bool(true) {
        std::process::exit(3);
    }
    if v["job"]["state"] == "skipped" {
        match v["job"]["kind"].as_str() {
            Some("check") => bail!("the host skipped the Cargo check"),
            Some("test") => bail!("the host skipped the test run"),
            _ => {}
        }
    }
    if !matches!(v["job"]["state"].as_str(), Some("done" | "skipped")) {
        std::process::exit(1);
    }
    Ok(())
}

fn kv(s: &str, what: &str) -> Result<(String, String)> {
    let (k, v) = s
        .split_once('=')
        .with_context(|| format!("{what} needs KEY=VALUE, not {s:?}"))?;
    Ok((k.to_string(), v.to_string()))
}

/// Which commit a run or build uses, from --branch/--rev/--current.
#[derive(Debug, Default)]
struct Source {
    branch: Option<String>,
    rev: Option<String>,
    current: bool,
    no_sync: bool,
}

impl Source {
    fn take(&mut self, a: &str, it: &mut impl Iterator<Item = String>) -> Result<bool> {
        match a {
            "--branch" => self.branch = Some(it.next().context("--branch needs a name")?),
            "--rev" => self.rev = Some(it.next().context("--rev needs a commit")?),
            "--current" => self.current = true,
            "--no-sync" => self.no_sync = true,
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Sets the request's rev, and the branch it came from for the player's
    /// consent prompt (none for --rev and --current).
    fn apply(&self, r: &Remote, build: &mut BuildSpec) -> Result<()> {
        build.rev = self.resolve(r)?;
        build.branch = (build.rev.is_some() && self.rev.is_none())
            .then(|| match &self.branch {
                Some(b) => Ok(b.clone()),
                None => current_branch(),
            })
            .transpose()?;
        Ok(())
    }

    /// The rev for the request: none for --current; --rev as given (it must
    /// be on the host already); else the branch, synced first and named by
    /// its commit, or `lab/<branch>` as last synced with --no-sync.
    fn resolve(&self, r: &Remote) -> Result<Option<String>> {
        ensure!(
            [self.branch.is_some(), self.rev.is_some(), self.current]
                .iter()
                .filter(|b| **b)
                .count()
                <= 1,
            "--branch, --rev and --current are exclusive"
        );
        if self.current {
            return Ok(None);
        }
        if let Some(rev) = &self.rev {
            return Ok(Some(rev.clone()));
        }
        let branch = match &self.branch {
            Some(b) => b.clone(),
            None => current_branch()?,
        };
        if self.no_sync {
            return Ok(Some(format!("lab/{branch}")));
        }
        let synced = sync(r, std::slice::from_ref(&branch))?;
        Ok(Some(synced[0].1.clone()))
    }
}

/// What `h2 lab run` was asked: the request, its build source, `--wait`
/// and `--to`.
type RunArgs = (RunReq, Source, bool, Option<PathBuf>);

fn run_cmd(r: &Remote, args: Vec<String>) -> Result<()> {
    let (req, src, wait, to) = parse_run_args(args)?;
    let (mut c, v) = launch(r, req, &src)?;
    let id = v["id"].as_str().context("no id in the answer")?.to_string();
    if !wait {
        print(&v)?;
        return Ok(());
    }
    eprintln!("lab: job {id} started");
    wait_and_fetch(r, &mut c, &id, to)
}

fn parse_run_args(args: Vec<String>) -> Result<RunArgs> {
    let mut req = RunReq::default();
    let mut src = Source::default();
    let mut wait = false;
    let mut to = None;
    let mut dedicated = false;
    let mut map = None;
    let mut bots = None;
    let mut host_opts = Vec::new();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if src.take(&a, &mut it)? {
            continue;
        }
        if let Some(opt) = take_dedicated(&a, &mut it, &mut req)? {
            host_opts.push(opt);
            continue;
        }
        let mut val = || it.next().with_context(|| format!("{a} needs a value"));
        match a.as_str() {
            "--level" => req.level = Some(val()?),
            "--name" => req.name = proto::job_name(&val()?)?.into(),
            "--difficulty" => req.difficulty = Some(val()?),
            "--mem-limit" => {
                req.mem_limit = Some(mem_watch::parse_size(&val()?).map_err(anyhow::Error::msg)?)
            }
            "--frames" => req.frames = Some(val()?.parse().context("--frames needs a count")?),
            "--stats-from" => {
                req.stats_from = Some(val()?.parse().context("--stats-from needs a present")?)
            }
            "--no-stats" => req.stats = Some(false),
            "--replay" => req.replay = Some(val()?),
            "--record" => req.record = Some(val()?),
            "--film" => req.film = Some(val()?),
            "--perf" => req.perf = true,
            "--env" => {
                let (k, v) = kv(&val()?, "--env")?;
                req.env.insert(k, v);
            }
            "--feature" => req.build.features.push(val()?),
            "--build-env" => {
                let (k, v) = kv(&val()?, "--build-env")?;
                req.build.env.insert(k, v);
            }
            "--fresh-data" => req.fresh_data = true,
            "--own-data" => req.own_data = true,
            "--note" => req.note = Some(val()?),
            "--serve" => req.serve = true,
            "--time-limit" => {
                req.time_limit =
                    Some(val()?.parse().context("--time-limit needs a number of seconds, 0 for none")?)
            }
            "--dedicated" => dedicated = true,
            "--bots" => {
                bots = Some(
                    val()?
                        .parse::<u8>()
                        .with_context(|| format!("--bots needs a count from 1 to {}", proto::MAX_BOTS))?,
                )
            }
            "--map" => map = Some(val()?),
            "--wait" => wait = true,
            "--to" => to = Some(PathBuf::from(val()?)),
            "--" => req.args.extend(it.by_ref()),
            _ => return Err(HELP_RUN.unknown(&a)),
        }
    }
    ensure!(
        !(req.own_data && req.fresh_data),
        "--own-data plays on the host's own data; --fresh-data asks for an empty one"
    );
    ensure!(
        !(wait && req.serve),
        "--serve runs until `h2 lab stop`; --wait would wait forever (h2 lab bench does the whole loop)"
    );
    if dedicated {
        req.dedicated.get_or_insert_default().map = map.take();
        ensure!(
            !wait,
            "a --dedicated host runs until `h2 lab stop`; --wait would wait forever"
        );
    } else {
        // Without --dedicated, --variant is the game type a --level run plays.
        if host_opts.contains(&"--variant") {
            req.variant = req.dedicated.as_mut().and_then(|d| d.variant.take());
            host_opts.retain(|o| *o != "--variant");
        }
        if let Some(opt) = host_opts.first() {
            bail!("{opt} sets up a --dedicated host; add --dedicated");
        }
        req.dedicated = None;
    }
    if let Some(count) = bots {
        ensure!(!dedicated, "--bots is a game of its own; --dedicated is a host without one");
        let map = map.take().context("--bots needs --map MAP")?;
        req.bots = Some(proto::Bots { count, map });
    } else if map.is_some() {
        bail!("--map sets up a --dedicated host or a --bots game; add --dedicated or --bots N");
    }
    Ok((req, src, wait, to))
}

/// A `--dedicated` host's own flags, into `req.dedicated`. Returns the flag
/// when `a` is one.
fn take_dedicated(
    a: &str,
    it: &mut impl Iterator<Item = String>,
    req: &mut RunReq,
) -> Result<Option<&'static str>> {
    let flag = match a {
        "--host-bots" => "--host-bots",
        "--variant" => "--variant",
        "--max-players" => "--max-players",
        "--base-port" => "--base-port",
        _ => return Ok(None),
    };
    let d = req.dedicated.get_or_insert_default();
    let mut val = || it.next().with_context(|| format!("{flag} needs a value"));
    match flag {
        "--host-bots" => d.bots = true,
        "--variant" => d.variant = Some(val()?),
        "--max-players" => {
            d.max_players = Some(
                val()?
                    .parse()
                    .context("--max-players needs a count from 1 to 16")?,
            )
        }
        _ => d.base_port = Some(val()?.parse().context("--base-port needs a UDP port")?),
    }
    Ok(Some(flag))
}

/// Validates `req`, resolves and syncs its build, and starts it. Returns
/// the connection and the host's answer (with the job's `id`).
fn launch(r: &Remote, mut req: RunReq, src: &Source) -> Result<(Conn, Value)> {
    if req.perf && !req.build.features.iter().any(|f| f == "perf") && !src.current {
        req.build.features.push("perf".into());
    }
    // Instruction lines in a profile need the image built with line tables;
    // --current runs the host's image as it is.
    if req.perf && !src.current {
        req.build.env.entry("H2_DEBUG".into()).or_insert_with(|| "lines".into());
    }
    // Refuse what the host would before syncing anything.
    proto::validate_run(&RunReq {
        build: BuildSpec {
            rev: Some("x".into()),
            ..req.build.clone()
        },
        ..req.clone()
    })?;
    src.apply(r, &mut req.build)?;
    proto::validate_run(&req)?;
    let mut c = r.connect()?;
    let mut body = serde_json::to_value(&req)?;
    body["cmd"] = "run".into();
    let v = c.call(body)?;
    Ok((c, v))
}

/// `h2 lab sim`: uploads a match, batch or sweep file (with the batch, match
/// and tuning files it names) as a sim benchmark job. With `--wait`, fetches the run and prints
/// its summary (`simbench`).
fn sim_cmd(r: &Remote, args: Vec<String>) -> Result<()> {
    let mut src = Source::default();
    let mut rest = Vec::new();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if !src.take(&a, &mut it)? {
            rest.push(a);
        }
    }
    let simbench::Parsed { mut req, path, data, wait, to } = simbench::parse_args(rest)?;
    let loaded = simbench::load_files(&path)?;
    // The bots' meshes come from this Mac's data root; a map without one
    // is refused before anything syncs.
    let root = data.unwrap_or_else(content::store::default_data_root);
    req.data = simbench::bot_data(&loaded.maps, &root)?;
    req.file = loaded.file;
    req.batch = loaded.batch;
    req.sweep = loaded.sweep;
    req.files = loaded.files;
    // Refuse what the host would before syncing anything.
    proto::validate_sim(&SimReq {
        build: BuildSpec {
            rev: Some("x".into()),
            ..req.build.clone()
        },
        ..req.clone()
    })?;
    src.apply(r, &mut req.build)?;
    proto::validate_sim(&req)?;
    let mut c = r.connect()?;
    let mut body = serde_json::to_value(&req)?;
    body["cmd"] = "sim".into();
    let v = c.call(body)?;
    let id = v["id"].as_str().context("no id in the answer")?.to_string();
    if !wait {
        return print(&v);
    }
    eprintln!("lab: sim job {id} started");
    let v = c.call(json!({"cmd": "wait", "id": id}))?;
    let dest = fetch(r, &id, to)?;
    print(&v)?;
    match std::fs::read_to_string(dest.join(simbench::SUMMARY_TEXT)) {
        Ok(text) => print!("{text}"),
        Err(e) => eprintln!("lab: no {} in {}: {e}", simbench::SUMMARY_TEXT, dest.display()),
    }
    println!("{}", dest.display());
    finished_ok(&v)
}

/// `h2 lab buildtime`: times Rust edit-loop builds of each named revision on
/// the host. Branches are synced first (unless `--no-sync`); a `--rev` must
/// be on the host already. With `--wait`, fetches the run and prints its
/// table.
fn buildtime_cmd(r: &Remote, args: Vec<String>) -> Result<()> {
    let buildtime::Parsed { mut req, revs, no_sync, wait, to } = buildtime::parse_args(args)?;
    // Refuse what the host would before syncing anything.
    for arm in &mut req.arms {
        arm.rev = "x".into();
    }
    proto::validate_buildtime(&req)?;
    let branches: Vec<String> = revs
        .iter()
        .filter_map(|rev| match rev {
            buildtime::RevArg::Branch(b) => Some(b.clone()),
            buildtime::RevArg::Rev(_) => None,
        })
        .collect();
    let synced = if no_sync || branches.is_empty() {
        Vec::new()
    } else {
        sync(r, &branches)?
    };
    for (arm, rev) in req.arms.iter_mut().zip(&revs) {
        arm.rev = match rev {
            buildtime::RevArg::Rev(rev) => rev.clone(),
            buildtime::RevArg::Branch(b) if no_sync => format!("lab/{b}"),
            buildtime::RevArg::Branch(b) => synced
                .iter()
                .find(|(branch, _)| branch == b)
                .map(|(_, commit)| commit.clone())
                .with_context(|| format!("branch {b} was not synced"))?,
        };
    }
    proto::validate_buildtime(&req)?;
    let mut c = r.connect()?;
    let mut body = serde_json::to_value(&req)?;
    body["cmd"] = "buildtime".into();
    let v = c.call(body)?;
    let id = v["id"].as_str().context("no id in the answer")?.to_string();
    if !wait {
        return print(&v);
    }
    eprintln!("lab: buildtime job {id} started");
    let v = c.call(json!({"cmd": "wait", "id": id}))?;
    let dest = fetch(r, &id, to)?;
    print(&v)?;
    match std::fs::read_to_string(dest.join(buildtime::TSV)) {
        Ok(text) => print!("{text}"),
        Err(e) => eprintln!("lab: no {} in {}: {e}", buildtime::TSV, dest.display()),
    }
    println!("{}", dest.display());
    finished_ok(&v)
}

/// Baking is an offline Studio job for custom maps.
fn bake_cmd(_r: &Remote, _args: Vec<String>) -> Result<()> {
    anyhow::bail!("Use Studio to bake custom maps. Retail maps use their shipped lightmaps.")
}

fn parse_build_args(args: Vec<String>) -> Result<(BuildSpec, Source, Vec<String>, bool)> {
    let mut spec = BuildSpec::default();
    let mut src = Source::default();
    let mut packages = Vec::new();
    let mut wait = false;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if src.take(&a, &mut it)? {
            continue;
        }
        let mut val = || it.next().with_context(|| format!("{a} needs a value"));
        match a.as_str() {
            "--check" => packages.push(val()?),
            "--feature" => spec.features.push(val()?),
            "--build-env" => {
                let (k, v) = kv(&val()?, "--build-env")?;
                spec.env.insert(k, v);
            }
            "--wait" => wait = true,
            _ => return Err(HELP_BUILD.unknown(&a)),
        }
    }
    ensure!(
        !src.current,
        "build needs a branch or commit; --current is the host's own image"
    );
    // Refuse malformed package selections before syncing a branch.
    if !packages.is_empty() {
        proto::validate_check(&proto::CheckReq {
            build: BuildSpec { rev: Some("x".into()), ..spec.clone() },
            packages: packages.clone(),
        })?;
    }
    Ok((spec, src, packages, wait))
}

fn build_request(spec: BuildSpec, packages: Vec<String>) -> Result<Value> {
    let (cmd, mut body) = if packages.is_empty() {
        proto::validate_build(&spec)?;
        ("build", serde_json::to_value(&spec)?)
    } else {
        let req = proto::CheckReq { build: spec, packages };
        proto::validate_check(&req)?;
        ("check", serde_json::to_value(&req)?)
    };
    body["cmd"] = cmd.into();
    Ok(body)
}

fn build_cmd(r: &Remote, args: Vec<String>) -> Result<()> {
    let (mut spec, src, packages, wait) = parse_build_args(args)?;
    src.apply(r, &mut spec)?;
    let body = build_request(spec, packages)?;
    let mut c = r.connect()?;
    let v = c.call(body)?;
    if !wait {
        return print(&v);
    }
    let id = v["id"].as_str().context("no id in the answer")?.to_string();
    let v = c.call(json!({"cmd": "wait", "id": id}))?;
    print(&v)?;
    finished_ok(&v)
}

/// `h2 lab test`'s flags once `--branch`, `--rev`, `--current` and
/// `--no-sync` are taken by `src`: the request (its rev still unset),
/// `--wait` and `--to`. Refuses what the host would before syncing.
fn parse_test_args(args: Vec<String>, src: &mut Source) -> Result<(proto::TestReq, bool, Option<PathBuf>)> {
    let mut req = proto::TestReq {
        name: String::new(),
        build: BuildSpec::default(),
        packages: Vec::new(),
        filter: None,
        disc: false,
    };
    let (mut wait, mut to, mut name) = (false, None, None);
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if src.take(&a, &mut it)? {
            continue;
        }
        // `--package=map` and `--filter=EXPR` as well as the spaced forms.
        let (flag, inline) = match a.split_once('=') {
            Some((f, v)) if matches!(f, "--name" | "--package" | "--filter" | "--to") => (f.to_owned(), Some(v.to_owned())),
            _ => (a.clone(), None),
        };
        let mut val = || match inline.clone() {
            Some(v) => Ok(v),
            None => it.next().with_context(|| format!("{flag} needs a value")),
        };
        match flag.as_str() {
            "--name" => name = Some(proto::job_name(&val()?)?.to_owned()),
            "-p" | "--package" => req.packages.push(val()?),
            "-E" | "--filter" => {
                ensure!(req.filter.is_none(), "give one -E filter; nextest's `|` joins expressions");
                req.filter = Some(val()?);
            }
            "--disc" => req.disc = true,
            "--wait" => wait = true,
            "--to" => to = Some(PathBuf::from(val()?)),
            _ => return Err(HELP_TEST.unknown(&a)),
        }
    }
    req.name = name.ok_or_else(|| HELP_TEST.error("h2 lab test needs --name TEXT"))?;
    ensure!(!src.current, "h2 lab test needs a branch or commit; --current has no checkout");
    ensure!(to.is_none() || wait, "--to needs --wait");
    // Refuse malformed packages and filters before syncing a branch.
    proto::validate_test(&proto::TestReq {
        build: BuildSpec { rev: Some("x".into()), ..BuildSpec::default() },
        ..req.clone()
    })?;
    Ok((req, wait, to))
}

fn test_cmd(r: &Remote, args: Vec<String>) -> Result<()> {
    let mut src = Source::default();
    let (mut req, wait, to) = parse_test_args(args, &mut src)?;
    src.apply(r, &mut req.build)?;
    proto::validate_test(&req)?;
    let mut body = serde_json::to_value(&req)?;
    body["cmd"] = "test".into();
    let mut c = r.connect()?;
    let v = c.call(body)?;
    if !wait {
        return print(&v);
    }
    let id = v["id"].as_str().context("no id in the answer")?.to_string();
    eprintln!("lab: test job {id} started");
    let v = c.call(json!({"cmd": "wait", "id": id}))?;
    let dest = fetch(r, &id, to)?;
    print(&v)?;
    for line in v["job"]["summary"].as_array().into_iter().flatten() {
        println!("{}", line.as_str().unwrap_or(""));
    }
    println!("{}", dest.display());
    finished_ok(&v)
}

/// Waits for `id`, fetches its directory and prints its metadata and where
/// it went.
fn wait_and_fetch(r: &Remote, c: &mut Conn, id: &str, to: Option<PathBuf>) -> Result<()> {
    let v = c.call(json!({"cmd": "wait", "id": id}))?;
    let dest = fetch(r, id, to)?;
    print(&v)?;
    println!("{}", dest.display());
    finished_ok(&v)
}

/// Copies the host's `runs/<id>` into `to` as `<to>/<id>`.
fn fetch(r: &Remote, id: &str, to: Option<PathBuf>) -> Result<PathBuf> {
    fetch_artifacts(r, id, to, Artifacts::Run, |_| ()).map(|(path, ())| path)
}

fn fetch_artifacts<T>(
    r: &Remote,
    id: &str,
    to: Option<PathBuf>,
    artifacts: Artifacts,
    inspect: impl FnOnce(&Path) -> T,
) -> Result<(PathBuf, T)> {
    proto::check_job_id(id)?;
    let to = to.unwrap_or_else(
        || match std::env::var_os("RUSH_KEEP").filter(|v| !v.is_empty()) {
            Some(k) => PathBuf::from(k).join("lab"),
            None => PathBuf::from("lab"),
        },
    );
    let mut archive = transfer::TempFile::new(&std::env::temp_dir())?;
    let mut conn = r.connect()?;
    conn.call(json!({"cmd": artifacts.command(), "id": id}))?;
    transfer::receive_archive(&mut conn.0, &mut archive.file)?;
    conn.reply()?;
    std::fs::create_dir_all(&to).with_context(|| format!("creating {}", to.display()))?;
    transfer::extract(&archive.path, &to, id, artifacts, inspect)
}

/// `player-data`: the player's newest sessions to `<to>/<unix>-<pid>/`, and
/// each summary's headline.
fn player_data_cmd(r: &Remote, args: Vec<String>) -> Result<()> {
    let (mut last, mut to) = (proto::PLAYER_DATA_LAST, None);
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--last" => last = it.next().context("--last needs a count")?.parse()?,
            "--to" => to = Some(PathBuf::from(it.next().context("--to needs a directory")?)),
            _ => return Err(HELP_PLAYER_DATA.unknown(&a)),
        }
    }
    proto::validate(&proto::Request::PlayerData { last: Some(last) })?;
    let to = to.unwrap_or_else(|| match std::env::var_os("RUSH_KEEP").filter(|v| !v.is_empty()) {
        Some(k) => PathBuf::from(k).join("lab/player"),
        None => PathBuf::from("lab/player"),
    });
    let mut archive = transfer::TempFile::new(&std::env::temp_dir())?;
    let mut conn = r.connect()?;
    conn.call(json!({"cmd": "player_data", "last": last}))?;
    transfer::receive_archive(&mut conn.0, &mut archive.file)?;
    conn.reply()?;
    std::fs::create_dir_all(&to).with_context(|| format!("creating {}", to.display()))?;
    let sessions = transfer::extract_sessions(&archive.path, &to)?;
    for dir in &sessions {
        println!("{}", dir.display());
        match std::fs::read_to_string(dir.join("summary.json")) {
            Ok(text) => match serde_json::from_str::<cmd::play_session::Summary>(&text) {
                Ok(s) => print!("{}", s.headline()),
                Err(e) => println!("  summary.json unreadable: {e}"),
            },
            Err(_) => println!("  no summary.json (the game has not written one)"),
        }
    }
    Ok(())
}

/// One line of a job's output, its `[0007]` coloured on a terminal.
pub fn write_line(out: &mut impl Write, line: &str, color: bool) -> io::Result<()> {
    if color && let Some((prefix, rest)) = line.split_once(']') {
        writeln!(out, "\x1b[36m{prefix}]\x1b[0m{rest}")?;
    } else {
        writeln!(out, "{line}")?;
    }
    out.flush()
}

fn logs_cmd(r: &Remote, args: Vec<String>) -> Result<()> {
    let mut id = None;
    let mut follow = false;
    for arg in args {
        match arg.as_str() {
            "--follow" if !follow => follow = true,
            _ if id.is_none() && !arg.starts_with('-') => id = Some(arg),
            _ => return Err(HELP_LOGS.unknown(&arg)),
        }
    }
    let id = id.ok_or_else(|| HELP_LOGS.error("logs needs a job id or `current`"))?;
    proto::check_log_id(&id)?;

    let mut conn = r.connect()?;
    conn.request(json!({"cmd": "logs", "id": id, "follow": follow}))?;
    conn.log_reply()?;

    let mut stdout = io::stdout().lock();
    let color = stdout.is_terminal();
    let received = transfer::receive_logs(&mut conn.0, |line| {
        write_line(&mut stdout, line, color)
    });
    if received
        .as_ref()
        .err()
        .and_then(|error| error.downcast_ref::<io::Error>())
        .is_some_and(|e| e.kind() == io::ErrorKind::BrokenPipe)
    {
        return Ok(());
    }
    received?;
    conn.log_reply()?;
    Ok(())
}

fn runs_cmd(r: &Remote, args: Vec<String>) -> Result<()> {
    let mut limit = None;
    let mut as_json = false;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--limit" => {
                limit = Some(
                    it.next()
                        .context("--limit needs a count")?
                        .parse::<usize>()?,
                )
            }
            "--json" => as_json = true,
            _ => return Err(HELP_RUNS.unknown(&a)),
        }
    }
    let v = r.connect()?.call(json!({"cmd": "runs", "limit": limit}))?;
    if as_json {
        return print(&v);
    }
    for j in v["runs"].as_array().into_iter().flatten() {
        let s = |k: &str| j[k].as_str().unwrap_or("-").to_string();
        let commit: String = s("commit").chars().take(10).collect();
        let dur = j["duration_s"]
            .as_f64()
            .map_or("-".into(), |d| format!("{d:.1}s"));
        let exit = match (j["exit_code"].as_i64(), j["signal"].as_i64()) {
            (Some(c), _) => format!("exit {c}"),
            (_, Some(s)) => format!("signal {s}"),
            _ => "-".into(),
        };
        println!(
            "{} {} {} {} {} {} {} {}",
            s("id"),
            s("kind"),
            s("state"),
            exit,
            dur,
            commit,
            s("level"),
            s("name")
        );
        if let (Some(last), Some(peak)) = (
            j["last_footprint_bytes"].as_u64(),
            j["peak_footprint_bytes"].as_u64(),
        ) {
            println!("    game memory: {last} bytes last, {peak} bytes peak");
        }
        if let Some(e) = j["error"].as_str() {
            println!("    error: {e}");
        }
        if let Some(addr) = j["system_link"].as_str() {
            println!("    System Link host at {addr}");
        }
        if let Some(reason) = j["skip_reason"].as_str() {
            println!("    {reason}");
        }
        for l in j["summary"].as_array().into_iter().flatten() {
            println!("    {}", l.as_str().unwrap_or(""));
        }
    }
    Ok(())
}

fn put_cmd(r: &Remote, args: Vec<String>) -> Result<()> {
    let mut file = None;
    let mut name = None;
    let mut level = None;
    let mut difficulty = None;
    let mut commit = None;
    let mut pgo = false;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().with_context(|| format!("{a} needs a value"));
        match a.as_str() {
            "--as" => name = Some(val()?),
            "--level" => level = Some(val()?),
            "--difficulty" => difficulty = Some(val()?),
            "--commit" => commit = Some(val()?),
            "--pgo" => pgo = true,
            _ if file.is_none() && !a.starts_with('-') => file = Some(PathBuf::from(a)),
            _ => return Err(HELP_PUT.unknown(&a)),
        }
    }
    let file = file.ok_or_else(|| HELP_PUT.error("put needs a FILE"))?;
    let name = match name {
        Some(n) => n,
        None => file
            .file_name()
            .and_then(|n| n.to_str())
            .context("name it with --as")?
            .to_string(),
    };
    let bytes = std::fs::read(&file).with_context(|| format!("reading {}", file.display()))?;
    disc_mark::check(&file.display().to_string(), &bytes, Way::Lab)?;
    ensure!(
        bytes.len() <= proto::PUT_MAX,
        "{} is over {} MiB",
        file.display(),
        proto::PUT_MAX >> 20
    );
    let mut req = json!({"cmd": "put", "name": name, "hex": proto::to_hex(&bytes)});
    if pgo {
        req["kind"] = "pgo".into();
    }
    for (k, v) in [
        ("level", level),
        ("difficulty", difficulty),
        ("commit", commit),
    ] {
        if let Some(v) = v {
            req[k] = v.into();
        }
    }
    print(&r.connect()?.call(req)?)
}

/// This checkout's branch.
fn current_branch() -> Result<String> {
    let o = Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .output()
        .context("running git")?;
    ensure!(o.status.success(), "not in a git checkout; name a --branch");
    let b = String::from_utf8_lossy(&o.stdout).trim().to_string();
    ensure!(
        b != "HEAD",
        "HEAD is detached here; name a --branch or a --rev the host has"
    );
    Ok(b)
}

/// Sends committed branch contents as git bundles and updates the host's
/// lab refs. Known commits only need a ref update.
fn sync(r: &Remote, branches: &[String]) -> Result<Vec<(String, String)>> {
    sync_from(Path::new("."), r, branches)
}

fn sync_from(repo: &Path, r: &Remote, branches: &[String]) -> Result<Vec<(String, String)>> {
    let dirty = transfer::git(repo)
        .args(["status", "--porcelain", "--untracked-files=no"])
        .output()?;
    if !dirty.stdout.is_empty() {
        eprintln!("lab: this checkout has uncommitted changes; the host builds commits only");
    }
    let mut synced = Vec::new();
    for branch in branches {
        let (source, _) = transfer::branch_refs(branch)?;
        let commit = transfer::resolve_commit(repo, &source)?
            .with_context(|| format!("no local branch {branch}"))?;
        let info = r
            .connect()?
            .call(json!({"cmd": "sync_bases", "branch": branch, "commit": commit}))?;
        let mut bundle = if info["known"] == true {
            None
        } else {
            let bases: Vec<String> = serde_json::from_value(info["bases"].clone())?;
            transfer::check_marks(repo, &source, &bases)?;
            Some(transfer::make_bundle(repo, &source, &bases)?)
        };
        let bytes = match &bundle {
            Some(bundle) => bundle.file.metadata()?.len(),
            None => 0,
        };
        ensure!(
            bytes <= proto::BUNDLE_MAX,
            "git bundle is too large for lab sync"
        );
        let mut conn = r.connect()?;
        conn.call(json!({"cmd": "sync", "branch": branch, "commit": commit, "bytes": bytes}))?;
        if let Some(bundle) = &mut bundle {
            bundle.file.rewind()?;
            let w = conn.0.get_mut();
            io::copy(&mut bundle.file, &mut *w)?;
            w.flush()?;
        }
        let result = conn.reply()?;
        ensure!(
            result["commit"].as_str() == Some(commit.as_str()),
            "unexpected commit from server"
        );
        synced.push((branch.clone(), commit));
    }
    Ok(synced)
}

/// `h2 lab record`: the user plays; their input goes to
/// `recordings/<name>`. Through the host when it is up (so the agent sees
/// the run), else `direct` plays it from here, given the host's own
/// arguments and the run.
pub fn record(args: Vec<String>, direct: impl FnOnce(&[String], &RunReq) -> Result<()>) -> Result<()> {
    let mut req = RunReq {
        stats: Some(false),
        ..RunReq::default()
    };
    let mut recording = None;
    let mut socket = None;
    let mut host_args = Vec::new();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().with_context(|| format!("{a} needs a value"));
        match a.as_str() {
            "--level" => req.level = Some(val()?),
            "--name" => req.name = proto::job_name(&val()?)?.into(),
            "--difficulty" => req.difficulty = Some(val()?),
            "--record" => recording = Some(val()?),
            "--socket" => socket = Some(PathBuf::from(val()?)),
            "--root" | "--repo" | "--disc" | "--h2" | "--out" | "--data" => {
                host_args.push(a.clone());
                host_args.push(val()?);
            }
            "--" => req.args.extend(it.by_ref()),
            _ => return Err(HELP_RECORD.unknown(&a)),
        }
    }
    proto::job_name(&req.name)?;
    let level = req
        .level
        .clone()
        .context("h2 lab record needs --level MAP")?;
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let name = recording.unwrap_or_else(|| {
        if proto::check_name("recording", &req.name).is_ok() {
            req.name.clone()
        } else {
            format!("{:.40}-{secs}", level.replace('/', "_"))
        }
    });
    req.record = Some(name.clone());
    proto::validate_run(&req)?;
    let socket = socket.unwrap_or_else(default_socket);
    if let Ok(socket) = UnixStream::connect(&socket) {
        let mut c = Conn::new(socket);
        let mut body = serde_json::to_value(&req)?;
        body["cmd"] = "run".into();
        let v = c.call(body)?;
        let id = v["id"].as_str().unwrap_or("?").to_string();
        eprintln!("lab: recording {name} in run {id} through the host; quit the game to finish");
        let v = c.call(json!({"cmd": "wait", "id": id}))?;
        print(&v)?;
        return finished_ok(&v);
    }
    host_args.push("--socket".into());
    host_args.push(socket.display().to_string());
    direct(&host_args, &req)
}

/// What one forwarded `h2 agent` call answered.
struct AgentAnswer {
    exit: i32,
    stdout: String,
    stderr: String,
}

fn agent_request(
    c: &mut Conn,
    id: &str,
    args: &[String],
    timeout: Option<f64>,
    stdin: Option<String>,
) -> Result<AgentAnswer> {
    let mut req = json!({"cmd": "agent", "id": id, "args": args});
    if let Some(t) = timeout {
        req["timeout"] = t.into();
    }
    if let Some(s) = stdin {
        req["stdin"] = s.into();
    }
    let v = c.call(req)?;
    Ok(AgentAnswer {
        exit: v["exit"].as_i64().unwrap_or(1) as i32,
        stdout: v["stdout"].as_str().unwrap_or("").to_string(),
        stderr: v["stderr"].as_str().unwrap_or("").to_string(),
    })
}

/// `h2 lab agent <id> <method> [json-params] [--timeout S]`: the host runs
/// `h2 agent ...` against run `<id>`'s game. With `player` for the id, the
/// game the player started there ([`proto::Request::PlayerAgent`]; `--pid N`
/// picks one of several, `--act` allows calls that claim or change it). What it printed comes out here
/// unchanged and so does its exit code. `-` reads a script from stdin.
fn agent_cmd(r: &Remote, args: Vec<String>) -> Result<()> {
    let mut id: Option<String> = None;
    let mut timeout = None;
    let mut pid = None;
    let mut act = false;
    let mut call = Vec::new();
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        let player = id.as_deref() == Some("player");
        match a.as_str() {
            "--pid" if player => {
                pid = Some(
                    it.next()
                        .context("--pid needs a process id")?
                        .parse::<u32>()
                        .context("--pid needs a process id")?,
                )
            }
            "--act" if player => act = true,
            "--timeout" if id.is_some() => {
                timeout = Some(
                    it.next()
                        .context("--timeout needs seconds")?
                        .parse::<f64>()
                        .context("--timeout needs seconds")?,
                )
            }
            _ if id.is_none() => id = Some(a),
            _ => call.push(a),
        }
    }
    let id = id.ok_or_else(|| HELP_AGENT.error("agent needs a job id (or `player`) and a method"))?;
    if call.is_empty() {
        return Err(HELP_AGENT.error("which call? agent needs a method after the job id"));
    }
    let player = id == "player";
    if !player {
        proto::check_name("id", &id)?;
    }
    proto::check_agent_args(&call)?;
    if player && !act && let Some(why) = proto::player_refusal(&call) {
        bail!("{why}");
    }
    let stdin = if call == ["-"] {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s)?;
        Some(s)
    } else {
        None
    };
    let a = if player {
        let mut req = json!({"cmd": "player_agent", "args": call, "act": act});
        if let Some(p) = pid {
            req["pid"] = p.into();
        }
        if let Some(t) = timeout {
            req["timeout"] = t.into();
        }
        if let Some(s) = stdin {
            req["stdin"] = s.into();
        }
        let v = r.connect()?.call(req)?;
        AgentAnswer {
            exit: v["exit"].as_i64().unwrap_or(1) as i32,
            stdout: v["stdout"].as_str().unwrap_or("").to_string(),
            stderr: v["stderr"].as_str().unwrap_or("").to_string(),
        }
    } else {
        agent_request(&mut r.connect()?, &id, &call, timeout, stdin)?
    };
    print!("{}", a.stdout);
    eprint!("{}", a.stderr);
    std::io::stdout().flush()?;
    if a.exit != 0 {
        std::process::exit(a.exit);
    }
    Ok(())
}

/// `h2 lab bench`: a `--serve` run of `--level`, the agent waiting for
/// gameplay, a capture, `render.stats` and `profile.counters`, then stop and
/// fetch. The three answers are saved into the fetched run directory and one
/// line summarises them, so two invocations with different `--env` are an A/B.
fn bench_cmd(r: &Remote, args: Vec<String>) -> Result<()> {
    let mut req = RunReq {
        serve: true,
        bench: true,
        ..RunReq::default()
    };
    let mut src = Source::default();
    let mut ticks = 600u64;
    let mut gameplay_timeout = 600.0f64;
    let mut to = None;
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        if src.take(&a, &mut it)? {
            continue;
        }
        let mut val = || it.next().with_context(|| format!("{a} needs a value"));
        match a.as_str() {
            "--level" => req.level = Some(val()?),
            "--name" => req.name = proto::job_name(&val()?)?.into(),
            "--difficulty" => req.difficulty = Some(val()?),
            "--scale" => {
                let n: u32 = val()?.parse().context("--scale needs a number")?;
                req.env.insert("H2_RENDER_SCALE".into(), n.to_string());
            }
            "--ticks" => ticks = val()?.parse().context("--ticks needs a count")?,
            "--timeout" => gameplay_timeout = val()?.parse().context("--timeout needs seconds")?,
            "--env" => {
                let (k, v) = kv(&val()?, "--env")?;
                req.env.insert(k, v);
            }
            "--feature" => req.build.features.push(val()?),
            "--build-env" => {
                let (k, v) = kv(&val()?, "--build-env")?;
                req.build.env.insert(k, v);
            }
            "--fresh-data" => req.fresh_data = true,
            "--note" => req.note = Some(val()?),
            "--to" => to = Some(PathBuf::from(val()?)),
            "--" => req.args.extend(it.by_ref()),
            _ => return Err(HELP_BENCH.unknown(&a)),
        }
    }
    proto::job_name(&req.name)?;
    ensure!(req.level.is_some(), "h2 lab bench needs --level MAP");
    ensure!(
        (1..=36_000).contains(&ticks),
        "--ticks is 1 to 36000 (profile.capture's limit)"
    );
    ensure!(
        gameplay_timeout.is_finite() && gameplay_timeout > 0.0,
        "--timeout needs positive seconds"
    );
    let (mut c, v) = launch(r, req.clone(), &src)?;
    let id = v["id"].as_str().context("no id in the answer")?.to_string();
    eprintln!("lab: bench job {id} started");
    let measured = match bench_measure(&mut c, &id, ticks, gameplay_timeout) {
        Ok(BenchOutcome::Skipped(v)) => return print(&v),
        Ok(BenchOutcome::Captured(m)) => Ok(m),
        Err(e) => Err(e),
    };
    // Whatever happened, the game does not stay up.
    let _ = c.call(json!({"cmd": "stop", "id": id}));
    let ended = c.call(json!({"cmd": "wait", "id": id, "timeout": 60}));
    let m = match measured {
        Ok(m) => m,
        Err(e) => {
            let state = ended.ok().map(|v| v["job"]["state"].to_string());
            bail!(
                "bench run {id} failed: {e:#} (run state {}; h2 lab fetch {id} for its logs)",
                state.as_deref().unwrap_or("unknown")
            );
        }
    };
    let dest = fetch(r, &id, to)?;
    for (name, text) in [
        ("capture.json", &m.capture),
        ("render-stats.json", &m.render),
        ("profile-counters.json", &m.counters),
    ] {
        let mut file = transfer::TempFile::new(&dest)?;
        file.file.write_all(text.as_bytes())?;
        std::fs::rename(&file.path, dest.join(name))
            .with_context(|| format!("saving {}", dest.join(name).display()))?;
    }
    let tag = {
        let mut t: Vec<String> = req.env.iter().map(|(k, v)| format!("{k}={v}")).collect();
        t.extend(req.build.env.iter().map(|(k, v)| format!("{k}={v}")));
        t.join(" ")
    };
    let line = bench_summary(
        &serde_json::from_str(&m.capture).unwrap_or(Value::Null),
        req.level.as_deref().unwrap_or("?"),
        &tag,
    );
    println!("{line}");
    println!("{}", dest.display());
    Ok(())
}

/// The three answers a bench keeps, as the JSON `h2 agent` printed.
struct Measured {
    capture: String,
    render: String,
    counters: String,
}

enum BenchOutcome {
    Captured(Measured),
    Skipped(Value),
}

/// With the job started: waits for it to run, then for gameplay with
/// `map_ticks >= 30`, then reads the capture, `render.stats` and
/// `profile.counters`.
fn bench_measure(
    c: &mut Conn,
    id: &str,
    ticks: u64,
    gameplay_timeout: f64,
) -> Result<BenchOutcome> {
    // The build can take a long time; the game then has to boot.
    loop {
        let v = c.call(json!({"cmd": "wait", "id": id, "timeout": 0}))?;
        if v["finished"] == Value::Bool(true) {
            if v["job"]["state"] == "skipped" {
                return Ok(BenchOutcome::Skipped(v));
            }
            bail!(
                "the job ended before gameplay ({}{})",
                v["job"]["state"].as_str().unwrap_or("?"),
                v["job"]["error"]
                    .as_str()
                    .map_or(String::new(), |e| format!(": {e}"))
            );
        }
        if v["job"]["state"] == "running" {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let ms = ((gameplay_timeout * 1000.0) as u64).to_string();
    let call = |c: &mut Conn, args: &[&str], timeout: f64| -> Result<String> {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let a = agent_request(c, id, &args, Some(timeout), None)?;
        ensure!(
            a.exit == 0,
            "h2 agent {} exited {}: {}",
            args.join(" "),
            a.exit,
            a.stderr.trim()
        );
        Ok(a.stdout)
    };
    let until = r#"{"phase":"gameplay","map_ticks":30}"#;
    // Two minutes more than the wait itself for the game's socket to open.
    call(c, &["wait", until, ms.as_str()], gameplay_timeout + 150.0)
        .context("waiting for gameplay")?;
    let capture = call(
        c,
        &["capture", ticks.to_string().as_str()],
        ticks as f64 / 5.0 + 90.0,
    )
    .context("capturing")?;
    let parsed: Value = serde_json::from_str(&capture)
        .with_context(|| format!("the capture answer is not JSON: {}", capture.trim()))?;
    ensure!(
        parsed["frames"].as_u64().unwrap_or(0) > 0,
        "the capture read zero frames: {}",
        capture.trim()
    );
    let render = call(c, &["render"], 60.0).context("render.stats")?;
    let counters = call(c, &["counters"], 60.0).context("profile.counters")?;
    Ok(BenchOutcome::Captured(Measured {
        capture,
        render,
        counters,
    }))
}

/// One line for a `profile.capture` answer: fps, busy-time percentiles and
/// each phase's mean ms per frame, biggest first (pacing left out).
pub fn bench_summary(cap: &Value, level: &str, tag: &str) -> String {
    let n = |v: &Value| v.as_f64().unwrap_or(f64::NAN);
    let mut phases: Vec<(&str, f64)> = cap["phases"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| k.as_str() != "pace")
        .map(|(k, v)| (k.as_str(), n(&v["mean"])))
        .collect();
    phases.sort_by(|a, b| b.1.total_cmp(&a.1));
    let phases: Vec<String> = phases.iter().map(|(k, m)| format!("{k} {m:.2}")).collect();
    let mut s = format!(
        "bench {level}{}{}: {:.1} fps, busy p50 {:.2} p95 {:.2} ms over {} frames ({} over {:.1} ms); phase mean ms: {}",
        if tag.is_empty() { "" } else { " " },
        tag,
        n(&cap["fps"]),
        n(&cap["busy_ms"]["p50"]),
        n(&cap["busy_ms"]["p95"]),
        cap["frames"].as_u64().unwrap_or(0),
        cap["over_budget"].as_u64().unwrap_or(0),
        n(&cap["budget_ms"]),
        phases.join(", ")
    );
    if cap["complete"] == Value::Bool(false) {
        s += " [capture incomplete: it ran out of time]";
    }
    s
}

#[cfg(test)]
mod wire_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn maintenance_requests_validate_before_connecting() {
        use super::kache_request;
        assert_eq!(kache_request(&["status".into()]).unwrap()["cmd"], "kache_status");
        assert_eq!(kache_request(&["update".into()]).unwrap()["cmd"], "kache_update");
        assert_eq!(kache_request(&["limit".into(), "8".into()]).unwrap()["gib"], 8);
        assert!(kache_request(&["limit".into(), "0".into()]).is_err());
        assert!(kache_request(&["update".into(), "extra".into()]).is_err());
        let skipped = serde_json::json!({"finished":true, "job":{"kind":"check", "state":"skipped"}});
        assert!(super::finished_ok(&skipped).is_err());
    }

    #[test]
    fn help_documents_every_flag() {
        // --abbrev-ref and --porcelain are arguments to git.
        // The other flags are the play flags a run passes on after `--`; proto.rs checks them.
        cli_help::assert_help_documented!(
            [super::HELP_RUN, super::HELP_AGENT, super::HELP_BENCH, super::HELP_RECORD, super::HELP_BUILD, super::HELP_TEST, super::HELP_WAIT, super::HELP_CLEAN, super::HELP_RUNS, super::HELP_LOGS, super::HELP_FETCH, super::HELP_MEM, super::HELP_PLAYER_DATA, super::HELP_PUT, super::HELP_SYNC],
            &[
            "--abbrev-ref",
            "--porcelain",
            "--aspect",
            "--fps",
            "--icons",
            "--scaling",
            "--set",
            "--slices",
            "--transfers",
            ],
        );
    }

    use super::*;

    #[test]
    fn check_is_explicit_and_cannot_fall_back_to_an_image_build() {
        let parse = |args: &[&str]| parse_build_args(args.iter().map(|a| a.to_string()).collect());
        for args in [
            &["--check"][..],
            &["--check", "--wait"],
            &["--check", "map", "--current"],
            &["--check", "map", "--feature", "perf"],
            &["--build-env", "H2_OPT=2", "--check", "map"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
        let (mut spec, src, packages, wait) =
            parse(&["--rev", "HEAD", "--check", "map", "--check", "h2-lab", "--wait"]).unwrap();
        assert!(wait);
        spec.rev = src.rev;
        let body = build_request(spec.clone(), packages).unwrap();
        assert_eq!(body["cmd"], "check");
        assert_eq!(body["packages"], json!(["map", "h2-lab"]));
        assert_eq!(body["build"]["rev"], "HEAD");
        let image = build_request(spec, vec![]).unwrap();
        assert_eq!(image, json!({"cmd":"build","rev":"HEAD","features":[],"env":{}}));
    }

    #[test]
    fn wait_until_running_sends_until_and_exits_by_where_the_job_got() {
        let args = |a: &[&str]| wait_args(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        let (id, timeout, until) = args(&["0007", "--until", "running", "--timeout", "90"]).unwrap();
        assert_eq!((id.as_str(), timeout, until), ("0007", Some(90.0), true));
        assert_eq!(wait_request(&id, timeout, until)["until"], "running");
        // A plain wait sends no `until`.
        let (id, timeout, until) = args(&["0007"]).unwrap();
        assert!(wait_request(&id, timeout, until).get("until").is_none());
        assert!(args(&["0007", "--until", "done"]).is_err());
        assert!(args(&["0007", "--until"]).is_err());
        assert!(args(&["--until", "running"]).is_err());
        assert_eq!(running_exit(&json!({"running": true, "finished": false})), 0);
        assert_eq!(running_exit(&json!({"running": false, "finished": true})), 1);
        assert_eq!(running_exit(&json!({"running": false, "finished": false})), 3);
    }

    #[test]
    fn test_takes_a_name_packages_a_filter_and_the_disc_before_syncing() {
        let parse = |args: &[&str]| {
            let mut src = Source::default();
            parse_test_args(args.iter().map(|a| a.to_string()).collect(), &mut src).map(|p| (p, src))
        };
        let ((req, wait, to), src) = parse(&[
            "--name", "suite", "--rev", "HEAD", "-p", "map", "--package=h2-lab", "-E", "test(=a::b) | test(/c/)",
            "--disc", "--wait", "--to", "/tmp/lab",
        ])
        .unwrap();
        assert_eq!(req.name, "suite");
        assert_eq!(req.packages, ["map", "h2-lab"]);
        assert_eq!(req.filter.as_deref(), Some("test(=a::b) | test(/c/)"));
        assert!(req.disc && wait);
        assert_eq!(to, Some(PathBuf::from("/tmp/lab")));
        assert_eq!(src.rev.as_deref(), Some("HEAD"));
        // The rev comes from the source; the build carries nothing else.
        assert_eq!(req.build, BuildSpec::default());
        let ((req, wait, _), _) = parse(&["--name", "t", "--package", "map", "--filter=test(=x)"]).unwrap();
        assert_eq!(req.filter.as_deref(), Some("test(=x)"));
        assert!(!req.disc && !wait);
        for args in [
            &["-p", "map"][..],
            &["--name", "  ", "-p", "map"],
            &["--name", "t"],
            &["--name", "t", "-p"],
            &["--name", "t", "-p", "map", "-p", "map"],
            &["--name", "t", "-p", "--workspace"],
            &["--name", "t", "-p", "map", "--current"],
            &["--name", "t", "-p", "map", "--feature", "perf"],
            &["--name", "t", "-p", "map", "-E", "a", "-E", "b"],
            &["--name", "t", "-p", "map", "-E", "--all"],
            &["--name", "t", "-p", "map", "--to", "/tmp/lab"],
            &["--name", "t", "-p", "map", "--check", "map"],
        ] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn each_game_command_requires_a_label_before_discovering_the_host() {
        for name in [None, Some("  ")] {
            let mut args = vec!["--level".into(), "fixture".into()];
            if let Some(label) = name {
                args.extend(["--name".into(), label.into()]);
            }
            assert!(
                record(args.clone(), |_, _| panic!("nothing plays without a name"))
                    .unwrap_err()
                    .to_string()
                    .contains("--name")
            );
            args.extend(["--host".into(), "missing.invalid".into()]);
            for cmd in ["run", "bench"] {
                assert!(
                    run(cmd, args.clone())
                        .unwrap_err()
                        .to_string()
                        .contains("--name")
                );
            }
        }
    }

    #[test]
    fn own_data_parses_and_refuses_fresh_data() {
        let a = |extra: &[&str]| {
            let mut v: Vec<String> = ["--name", "Play", "--level", "x", "--serve"]
                .map(String::from)
                .into();
            v.extend(extra.iter().map(|s| s.to_string()));
            parse_run_args(v)
        };
        let (req, ..) = a(&["--own-data"]).unwrap();
        assert!(req.own_data && !req.fresh_data && req.serve);
        assert!(!a(&[]).unwrap().0.own_data);
        for extra in [["--own-data", "--fresh-data"], ["--fresh-data", "--own-data"]] {
            let e = a(&extra).unwrap_err().to_string();
            assert!(e.contains("--own-data") && e.contains("--fresh-data"), "{e}");
        }
    }

    #[test]
    fn the_bench_line_has_fps_busy_percentiles_and_phases_biggest_first() {
        let cap = json!({
            "frames": 600, "fps": 29.97, "budget_ms": 33.3, "over_budget": 4, "complete": true,
            "busy_ms": {"mean": 10.0, "p50": 9.5, "p95": 14.25},
            "phases": {
                "cpu": {"mean": 3.0}, "render": {"mean": 5.5},
                "pace": {"mean": 20.0}, "d3d": {"mean": 1.0}
            }
        });
        let s = bench_summary(&cap, "03a_oldmombasa", "H2_RENDER_SCALE=4");
        assert_eq!(
            s,
            "bench 03a_oldmombasa H2_RENDER_SCALE=4: 30.0 fps, busy p50 9.50 p95 14.25 ms over 600 frames (4 over 33.3 ms); phase mean ms: render 5.50, cpu 3.00, d3d 1.00"
        );
        assert!(!s.contains("pace"));
    }

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_owned).collect()
    }

    #[test]
    fn dedicated_flags_fill_the_dedicated_request() {
        let (req, src, wait, _) = parse_run_args(words(
            "--name Join --dedicated --host-bots --map lockout --variant slayer \
             --max-players 4 --base-port 31000 --rev master --env H2_FEATURES=x",
        ))
        .unwrap();
        assert!(!wait && src.rev.as_deref() == Some("master"));
        let d = req.dedicated.as_ref().unwrap();
        assert!(d.bots);
        assert_eq!(d.map.as_deref(), Some("lockout"));
        assert_eq!(d.variant.as_deref(), Some("slayer"));
        assert_eq!((d.max_players, d.base_port), (Some(4), Some(31000)));
        assert_eq!(req.env["H2_FEATURES"], "x");
        proto::validate_run(&req).unwrap();

        let (req, ..) = parse_run_args(words("--name Join --dedicated")).unwrap();
        assert_eq!(req.dedicated, Some(proto::Dedicated::default()));
        let (req, ..) = parse_run_args(words("--name Join --serve")).unwrap();
        assert!(req.dedicated.is_none());
    }

    #[test]
    fn a_level_run_takes_variant_and_time_limit() {
        let (req, ..) = parse_run_args(words(
            "--name Tune --level zanzibar --serve --variant ctf --time-limit 0",
        ))
        .unwrap();
        assert_eq!(req.variant.as_deref(), Some("ctf"));
        assert_eq!(req.time_limit, Some(0));
        assert!(req.dedicated.is_none());
        proto::validate_run(&req).unwrap();
        assert_eq!(proto::variant_args(&req), ["--variant", "ctf", "--endless"]);

        // --variant alone is the level game's, not a dedicated host's.
        let (req, ..) = parse_run_args(words("--name Tune --level zanzibar --variant king")).unwrap();
        assert!(req.dedicated.is_none() && req.variant.as_deref() == Some("king"));
        // A time limit needs a level and a number.
        let (req, ..) = parse_run_args(words("--name Tune --serve --time-limit 60")).unwrap();
        assert!(proto::validate_run(&req).is_err());
        assert!(parse_run_args(words("--name Tune --level x --time-limit soon")).is_err());
        // A dedicated host keeps --variant for its lobby.
        let (req, ..) = parse_run_args(words("--name J --dedicated --map lockout --variant slayer")).unwrap();
        assert!(req.variant.is_none());
        assert_eq!(req.dedicated.unwrap().variant.as_deref(), Some("slayer"));
    }

    #[test]
    fn dedicated_flags_need_dedicated_and_never_wait() {
        let err = |s: &str| match parse_run_args(words(s)) {
            Ok(_) => panic!("{s} parsed"),
            Err(e) => e.to_string(),
        };
        assert!(err("--name Join --map lockout").contains("add --dedicated"));
        assert!(err("--name Join --host-bots").contains("add --dedicated"));
        assert!(err("--name Join --dedicated --wait").contains("--wait"));
        assert!(err("--name Join --dedicated --max-players many").contains("--max-players"));
        assert!(err("--name Join --dedicated --base-port 70000").contains("--base-port"));
        assert!(err("--name Join --dedicated --map").contains("needs a value"));
    }

    #[test]
    fn bots_flags_fill_the_bots_request() {
        let (req, ..) = parse_run_args(words(
            "--name T --bots 7 --map lockout --frames 900 --stats-from 100",
        ))
        .unwrap();
        assert_eq!(
            req.bots,
            Some(proto::Bots {
                count: 7,
                map: "lockout".into()
            })
        );
        assert!(req.dedicated.is_none() && req.level.is_none());
        assert_eq!((req.frames, req.stats_from), (Some(900), Some(100)));
        proto::validate_run(&req).unwrap();
        let err = |s: &str| match parse_run_args(words(s)) {
            Ok(_) => panic!("{s} parsed"),
            Err(e) => e.to_string(),
        };
        assert!(err("--name T --bots 3").contains("--map"));
        assert!(err("--name T --bots many --map lockout").contains("--bots"));
        assert!(err("--name T --bots 3 --map lockout --dedicated").contains("--dedicated"));
    }

    #[test]
    fn an_incomplete_capture_says_so() {
        let s = bench_summary(&json!({"complete": false}), "x", "");
        assert!(
            s.ends_with("[capture incomplete: it ran out of time]"),
            "{s}"
        );
    }
}
