//! The `h2-lab` binary's code, run by `h2 lab ...`: start levels on another Mac over the LAN, replay input recordings
//! and bring back frame stats, profiles and logs (docs/apps/cli/lab.md).
//!
//! The driver's commands are `h2-lab-client`'s, on every system. `h2 lab
//! host`, here, runs on the machine that plays, in the user's GUI session,
//! and owns a lab root. It is built on Unix only: elsewhere this binary is
//! a driver and says so when asked to host.

#[cfg(unix)]
mod advertise;
#[cfg(unix)]
mod build_cache;
#[cfg(unix)]
mod config;
#[cfg(unix)]
pub mod host;
#[cfg(unix)]
mod kache;
#[cfg(unix)]
mod lan;
#[cfg(unix)]
mod service;
#[cfg(unix)]
mod takeover;
#[cfg(unix)]
mod testrun;
#[cfg(unix)]
mod transfers;
#[cfg(unix)]
mod watch;

use anyhow::Result;
use cli_help::Help;
use h2_lab_client::proto::RunReq;
use h2_lab_client::{HELP, client, verb_help};

// What the host's modules share with the driver, under the names they use.
#[cfg(unix)]
use h2_lab_client::{bake, buildtime, cache_dir, default_socket, discovery, forensics, proto, simbench, transfer};
#[cfg(unix)]
use self::config::{DEFAULT_MAX_JOBS, HELP_HOST, host_config, install_config};

/// The help of `verb`, when it has flags of its own.
fn help_of(verb: &str) -> Option<&'static Help> {
    #[cfg(unix)]
    if verb == "host" {
        return Some(&HELP_HOST);
    }
    verb_help(verb)
}

/// Whether `args` ask for help before any `--` that starts play flags.
fn wants_help(args: &[String]) -> bool {
    args.iter()
        .take_while(|a| *a != "--")
        .any(|a| a == "-h" || a == "--help")
}

pub fn run(args: Vec<String>) -> Result<()> {
    let Some(cmd) = args.first().cloned() else {
        return Err(HELP.error("expected a command"));
    };
    let rest = args[1..].to_vec();
    if matches!(cmd.as_str(), "-h" | "--help" | "help") {
        rest.first().and_then(|v| help_of(v)).unwrap_or(&HELP).exit()
    }
    if wants_help(&rest) {
        help_of(&cmd).unwrap_or(&HELP).exit()
    }
    match cmd.as_str() {
        "host" => serve(&rest),
        "pair" => h2_lab_client::pair(&rest),
        "record" => client::record(rest, record_here),
        _ => client::run(&cmd, rest),
    }
}

/// `h2 lab host ...`.
#[cfg(unix)]
fn serve(args: &[String]) -> Result<()> {
    match args.first().map(String::as_str) {
        Some("watch") => watch::local(&args[1..]),
        Some("serve-installed") => service::managed(&args[1..]),
        Some(
            op @ ("install" | "uninstall" | "status" | "update" | "pair-code" | "unpair"
            | "service-abi"),
        ) => service::command(op, &args[1..]),
        Some("help") => HELP_HOST.exit(),
        _ => host::serve(host_config(args)?),
    }
}

/// `h2 lab record` with no host running: plays here, with the images and
/// the lab root of a host given `args`.
#[cfg(unix)]
fn record_here(args: &[String], run: &RunReq) -> Result<()> {
    use anyhow::ensure;

    let cfg = host_config(args)?;
    let name = run.record.as_deref().unwrap_or_default();
    eprintln!(
        "lab: no host on {}; recording {name} directly into {}",
        cfg.socket.display(),
        cfg.root.display()
    );
    let st = host::run_direct(&cfg, run)?;
    ensure!(st.success(), "the game exited with {st}");
    println!("{}", cfg.root.join("recordings").join(name).display());
    Ok(())
}

#[cfg(not(unix))]
const NO_HOST: &str = "this system drives a lab and can't be one: run `h2 lab host` on the Mac that plays, \
                       and name it here with --host";

#[cfg(not(unix))]
fn serve(_: &[String]) -> Result<()> {
    anyhow::bail!(NO_HOST)
}

#[cfg(not(unix))]
fn record_here(_: &[String], _: &RunReq) -> Result<()> {
    anyhow::bail!(NO_HOST)
}

#[cfg(all(test, not(unix)))]
mod tests {
    #[test]
    fn a_driver_says_it_is_no_host() {
        for words in ["host", "host install"] {
            let args = words.split(' ').map(str::to_owned).collect();
            assert!(super::run(args).unwrap_err().to_string().contains("can't be one"));
        }
    }
}
