//! The driver's side of the lab: finds a host on the network, pairs with
//! it, sends it jobs, brings back what they left, and relays a session with
//! a game there (docs/apps/cli/lab.md). It builds on Windows, macOS and
//! Linux. The `h2-lab` program is this and, on Unix, the host.
//!
//! Clients speak [`proto`]'s JSON lines over paired TLS on the LAN, or a
//! private local socket on the host itself. What both ends share ([`proto`],
//! [`transfer`], [`lan`], and each job's request and summary) is here, and
//! the host uses it from here.

pub mod bake;
pub mod buildtime;
pub mod client;
pub mod discovery;
pub mod forensics;
pub mod lan;
pub mod private;
pub mod proto;
pub mod simbench;
pub mod transfer;

use std::path::PathBuf;

use anyhow::Result;
use cli_help::Help;

pub static HELP: Help = Help {
    name: "h2 lab",
    usage: &["h2 lab <COMMAND> [OPTIONS]", "h2 lab <COMMAND> --help"],
    summary: "Run games on another Mac over the LAN, replay input recordings and bring back stats, profiles and logs.",
    commands: &[
        ("host", "serve the lab on the Mac that plays, or install, update and watch it"),
        ("pair HOST CODE", "pair this driver with a host"),
        ("record", "play a level with your input recorded"),
        ("status", "the host, its checkout and active jobs"),
        ("update", "pull, build and restart an idle installed host"),
        ("kache", "inspect the compiler cache, set its limit or upgrade it on an idle host"),
        ("run", "start a game, a dedicated host or a bot game"),
        ("agent", "one `h2 agent` call against a run's game"),
        ("studio", "relay an agent API session on stdin to a game, for Studio"),
        ("bench", "capture a level's frame times and print one summary line"),
        ("sim", "benchmark `h2 sim run` or `h2 sim batch`"),
        ("buildtime", "time Rust edit-loop builds, one arm per revision"),
        ("bake", "bake lightmaps on the host"),
        ("build", "build a commit's image or check selected Rust packages"),
        ("test", "run Rust test suites with cargo xtask test"),
        ("wait <ID>", "wait for a job to finish"),
        ("stop <ID>", "stop a job (SIGTERM, then SIGKILL after 5 s)"),
        ("clean", "free the host's disk"),
        ("runs", "list recent jobs"),
        ("mem <ID>", "fetch memory evidence and print its largest growers"),
        ("logs <ID|current>", "show a job's recent output"),
        ("player-data", "fetch the player's newest `h2 play` sessions"),
        ("games", "list the games the player started on the host"),
        ("fetch <ID>", "copy a job's runs/<id> folder here"),
        ("put FILE", "upload an input recording or PGO profile"),
        ("recordings", "list the host's recordings"),
        ("sync", "send branches to the host's checkout"),
    ],
    options: &[
        ("--host <NAME|IP[:PORT]|local>", "the lab host (default: $H2_LAB_HOST); LAN commands need pairing"),
        ("--socket <PATH>", "with --host local, the host's socket (default: $H2_LAB_SOCKET)"),
    ],
    sections: &[(
        "ENVIRONMENT",
        &[
            ("H2_LAB_HOST", "the host every client command uses without --host"),
            ("H2_LAB_SOCKET", "the host's private Unix socket (default: lab.sock in the cache folder)"),
            ("RUSH_KEEP", "where fetch, mem and player-data copy to, in lab/ (default: ./lab)"),
        ],
    )],
    examples: &[
        "h2 lab host install",
        "h2 lab run --host my-mac --name smoke --level lockout --frames 600 --wait",
        "h2 lab bench --host my-mac --name base --level lockout",
        "h2 lab run --help",
    ],
    see: &["docs/apps/cli/lab.md", "docs/apps/cli/lab-runs.md"],
};

pub static HELP_PAIR: Help = Help {
    name: "h2 lab pair",
    usage: &["h2 lab pair <HOST> <CODE>"],
    summary: "Pair this driver with a lab host, by Bonjour name, IP or IP:port.",
    commands: &[],
    options: &[],
    sections: &[],
    examples: &["h2 lab pair my-mac \"$(ssh my-mac h2 lab host pair-code)\""],
    see: &["docs/apps/cli/lab.md"],
};

/// The help of a driver's `verb`, when it has flags of its own.
pub fn verb_help(verb: &str) -> Option<&'static Help> {
    Some(match verb {
        "pair" => &HELP_PAIR,
        "record" => &client::HELP_RECORD,
        "run" => &client::HELP_RUN,
        "agent" => &client::HELP_AGENT,
        "studio" => &client::HELP_STUDIO,
        "bench" => &client::HELP_BENCH,
        "sim" => &simbench::HELP_SIM,
        "buildtime" => &buildtime::HELP_BUILDTIME,
        "bake" => &bake::HELP_BAKE,
        "build" => &client::HELP_BUILD,
        "test" => &client::HELP_TEST,
        "wait" => &client::HELP_WAIT,
        "clean" => &client::HELP_CLEAN,
        "kache" => &client::HELP_KACHE,
        "runs" => &client::HELP_RUNS,
        "logs" => &client::HELP_LOGS,
        "fetch" => &client::HELP_FETCH,
        "mem" => &client::HELP_MEM,
        "player-data" => &client::HELP_PLAYER_DATA,
        "put" => &client::HELP_PUT,
        "sync" => &client::HELP_SYNC,
        _ => return None,
    })
}

/// `h2 lab pair HOST CODE`.
pub fn pair(args: &[String]) -> Result<()> {
    let [host, code] = args else {
        return Err(HELP_PAIR.error("pair needs a HOST and a CODE"));
    };
    lan::pair(host, discovery::resolve(host)?, code)?;
    println!("Paired with {host}");
    Ok(())
}

/// The cache directory the agent socket lives in too:
/// [`agent_proto::cache_dir`].
pub fn cache_dir() -> PathBuf {
    agent_proto::cache_dir()
}

/// The host's socket: `$H2_LAB_SOCKET`, else `<cache>/lab.sock`.
pub fn default_socket() -> PathBuf {
    std::env::var_os("H2_LAB_SOCKET")
        .filter(|s| !s.is_empty())
        .map_or_else(|| cache_dir().join("lab.sock"), PathBuf::from)
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        // --host and --socket are the client commands' flags, read in client.rs; the umbrella help lists them.
        cli_help::assert_help_documented!([super::HELP, super::HELP_PAIR], &["--host", "--socket"]);
    }
}
