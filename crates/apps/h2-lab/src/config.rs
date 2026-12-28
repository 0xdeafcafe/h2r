//! `h2 lab host`'s command line: its help, and the configuration its
//! arguments give a host.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::time::Duration;

use agent_proto::takeover::MAX_TIMEOUT_SECONDS;
use anyhow::{Context, Result, ensure};
use cli_help::Help;
use h2_lab_client::{cache_dir, default_socket, discovery};

use super::{build_cache, host, lan, takeover};

pub(super) const DEFAULT_MAX_JOBS: usize = 1;

pub(super) static HELP_HOST: Help = Help {
    name: "h2 lab host",
    usage: &[
        "h2 lab host [OPTIONS]",
        "h2 lab host install [OPTIONS]",
        "h2 lab host status|update|uninstall",
        "h2 lab host watch [--root <DIR>]",
        "h2 lab host pair-code [--root <DIR>] [--socket <PATH>]",
        "h2 lab host unpair [--root <DIR>]",
    ],
    summary: "Serve the lab on the Mac that plays, in this terminal or as a LaunchAgent.",
    commands: &[
        ("install", "start an Aqua LaunchAgent with the LAN on, wait until it answers and print a pairing code"),
        ("status", "inspect the local LaunchAgent: launchd state, listener, last exit and stderr"),
        ("update", "update an idle installed host"),
        ("uninstall", "remove the LaunchAgent"),
        ("watch", "follow jobs and LaunchAgent logs on this Mac"),
        ("pair-code", "issue a fresh pairing code for the running host"),
        ("unpair", "revoke the paired driver"),
    ],
    options: &[
        ("--root <DIR>", "the lab root (default: lab in the cache folder)"),
        ("--socket <PATH>", "the private Unix socket (default: $H2_LAB_SOCKET, else lab.sock)"),
        ("--repo <DIR>", "the checkout it builds from (default: the one holding h2-lab, else the one the CLI was built from)"),
        ("--disc <ISO>", "the disc (default: $H2_DISC, else the checkout's disc/halo2.iso)"),
        ("--h2 <PATH>", "the h2 that plays (default: the one beside h2-lab)"),
        ("--out <DIR>", "the image folder for --current runs (default: the usual h2 play image)"),
        ("--data <DIR>", "the persistent data root (default: <root>/data)"),
        ("--cargo <PATH>", "the cargo to build with (default: cargo)"),
        ("--obj-cache-limit <SIZE>", "object cache budget (default 8 GiB)"),
        ("--target-limit <SIZE>", "Cargo target budget (default 32 GiB)"),
        ("--disk-floor <SIZE>", "free disk the host keeps before queueing builds (default 20 GiB)"),
        ("--listen <IP:PORT>", "also serve the LAN here (install: 0.0.0.0:29422)"),
        ("--name <NAME>", "the Bonjour service name (needs --listen)"),
        ("--max-jobs <N>", "only 1 is accepted: one job runs at a time, later ones queue (default 1)"),
        ("--takeover-timeout <SECONDS>", "how long the player has to answer a consent prompt, 1 to 3600 (default 60)"),
        ("--takeover-cooldown <SECONDS>", "after a decline, how long before asking again; 0 asks every time (default 1800)"),
        ("--local-only", "serve on the private socket only; refuses --listen, --name and install"),
    ],
    sections: &[],
    examples: &[
        "h2 lab host install",
        "h2 lab host --listen 0.0.0.0:29422 --name laptop",
        "h2 lab host pair-code",
        "h2 lab host watch",
    ],
    see: &["docs/apps/cli/lab.md"],
};

/// The `h2` the host runs games with when `--h2` names none: the one beside
/// this `h2-lab` (or beside the file it links to).
fn h2_beside_lab() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let name = format!("h2{}", std::env::consts::EXE_SUFFIX);
    let real = exe.canonicalize().ok();
    // A test binary sits in `deps/`, beside the directory that holds `h2`.
    let up = |p: &std::path::Path| {
        let dir = p.parent()?;
        (dir.file_name()? == "deps").then(|| dir.parent().map(std::path::Path::to_path_buf))?
    };
    let dirs = [
        exe.parent().map(std::path::Path::to_path_buf),
        real.as_deref().and_then(std::path::Path::parent).map(std::path::Path::to_path_buf),
        up(&exe),
    ];
    for dir in dirs.into_iter().flatten() {
        let path = dir.join(&name);
        if path.is_file() {
            return Ok(path);
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::NotFound,
        format!("h2 not found next to {}; pass --h2 PATH", exe.display()),
    ))
}

/// The checkout holding `path`: its nearest ancestor with a `Cargo.toml`
/// and a `.git`.
fn checkout_of(path: &std::path::Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|dir| dir.join("Cargo.toml").is_file() && dir.join(".git").exists())
        .map(std::path::Path::to_path_buf)
}

/// The checkout the host builds from when `--repo` names none, first that
/// exists: `$H2_REPO_ROOT`; the checkout holding this `h2-lab` (its
/// `target/`); the checkout the CLI was built from; the current directory's
/// checkout. A checkout renamed or moved since the build still resolves.
fn default_repo() -> Result<PathBuf> {
    let exe = std::env::current_exe().ok().and_then(|exe| exe.canonicalize().ok());
    let cwd = std::env::current_dir().ok();
    let env = std::env::var_os("H2_REPO_ROOT").filter(|p| !p.is_empty()).map(PathBuf::from);
    pick_repo(env, exe.as_deref(), cli_common::repo_root(), cwd.as_deref())
}

fn pick_repo(
    env: Option<PathBuf>,
    exe: Option<&std::path::Path>,
    built: PathBuf,
    cwd: Option<&std::path::Path>,
) -> Result<PathBuf> {
    if let Some(env) = env {
        return env
            .canonicalize()
            .with_context(|| format!("H2_REPO_ROOT {}: no such checkout", env.display()));
    }
    let candidates = [
        exe.and_then(checkout_of),
        Some(built.clone()).filter(|dir| dir.is_dir()),
        cwd.and_then(checkout_of),
    ];
    candidates
        .into_iter()
        .flatten()
        .find_map(|dir| dir.canonicalize().ok())
        .with_context(|| {
            format!(
                "no checkout found: {} (where the CLI was built) is gone and neither this h2-lab \
                 nor the current directory is in one; pass --repo <DIR>",
                built.display()
            )
        })
}

pub(super) fn host_config(args: &[String]) -> Result<host::HostConfig> {
    parse_host_config(args, None)
}

pub(super) fn install_config(args: &[String]) -> Result<host::HostConfig> {
    parse_host_config(
        args,
        Some(SocketAddr::from((Ipv4Addr::UNSPECIFIED, discovery::PORT))),
    )
}

fn parse_host_config(
    args: &[String],
    default_listener: Option<SocketAddr>,
) -> Result<host::HostConfig> {
    let mut root = None;
    let mut socket = None;
    let mut repo = None;
    let mut disc = None;
    let mut h2 = None;
    let mut out = None;
    let mut data = None;
    let mut cargo = None;
    let mut obj_cache_limit = build_cache::DEFAULT_OBJECT_LIMIT;
    let mut target_limit = build_cache::DEFAULT_TARGET_LIMIT;
    let mut disk_floor = build_cache::DEFAULT_DISK_FLOOR;
    let mut max_jobs = DEFAULT_MAX_JOBS;
    let mut listen = None;
    let mut name = None;
    let mut local_only = false;
    let mut takeover = takeover::Config::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || {
            it.next()
                .map(PathBuf::from)
                .with_context(|| format!("{a} needs a value"))
        };
        match a.as_str() {
            "--root" => root = Some(val()?),
            "--socket" => socket = Some(val()?),
            "--repo" => repo = Some(val()?),
            "--disc" => disc = Some(val()?),
            "--h2" => h2 = Some(val()?),
            "--out" => out = Some(val()?),
            "--data" => data = Some(val()?),
            "--cargo" => cargo = Some(val()?),
            "--obj-cache-limit" | "--target-limit" | "--disk-floor" => {
                let size = it.next().with_context(|| format!("{a} needs a size"))?;
                let bytes = mem_watch::parse_size(size).map_err(anyhow::Error::msg)?;
                match a.as_str() {
                    "--obj-cache-limit" => obj_cache_limit = bytes,
                    "--target-limit" => target_limit = bytes,
                    _ => disk_floor = bytes,
                }
            }
            "--max-jobs" => {
                max_jobs = it
                    .next()
                    .and_then(|s| s.parse::<usize>().ok())
                    .filter(|&n| n > 0)
                    .context("--max-jobs needs a positive integer")?;
                // One build or game at a time keeps runs measurable and the
                // one image and checkout consistent (docs/apps/cli/lab.md).
                ensure!(
                    max_jobs == DEFAULT_MAX_JOBS,
                    "--max-jobs {max_jobs}: the lab runs one job at a time; later jobs queue"
                );
            }
            "--listen" => {
                listen = Some(
                    it.next()
                        .context("--listen needs IP:PORT")?
                        .parse::<SocketAddr>()?,
                );
            }
            "--name" => {
                name = Some(
                    it.next()
                        .context("--name needs a Bonjour service name")?
                        .clone(),
                )
            }
            "--takeover-timeout" => {
                takeover.timeout_seconds = it
                    .next()
                    .context("--takeover-timeout needs seconds")?
                    .parse()?;
                ensure!(
                    (1..=MAX_TIMEOUT_SECONDS).contains(&takeover.timeout_seconds),
                    "--takeover-timeout must be from 1 to {MAX_TIMEOUT_SECONDS} seconds"
                );
            }
            "--takeover-cooldown" => {
                takeover.cooldown_seconds = it
                    .next()
                    .context("--takeover-cooldown needs seconds")?
                    .parse()?;
            }
            "--local-only" => local_only = true,
            _ => return Err(HELP_HOST.unknown(a)),
        }
    }
    ensure!(
        !local_only || (listen.is_none() && name.is_none() && default_listener.is_none()),
        "--local-only is exclusive with --listen, --name and host install"
    );
    let listen = listen.or(default_listener);
    ensure!(
        name.is_none() || listen.is_some(),
        "--name requires --listen"
    );

    let abs = |p: PathBuf| -> Result<PathBuf> {
        Ok(if p.is_absolute() {
            p
        } else {
            std::env::current_dir()?.join(p)
        })
    };
    let root = abs(root.unwrap_or_else(|| cache_dir().join("lab")))?;
    let repo = match repo {
        Some(repo) => repo
            .canonicalize()
            .with_context(|| format!("--repo {}: no such checkout", repo.display()))?,
        None => default_repo()?,
    };
    let disc = match disc.or_else(|| std::env::var_os("H2_DISC").map(PathBuf::from)) {
        Some(d) => d,
        None if repo.join("disc/halo2.iso").is_file() => repo.join("disc/halo2.iso"),
        None => cli_common::default_disc()?,
    };
    let explicit_h2 = h2.is_some();
    Ok(host::HostConfig {
        socket: abs(socket.unwrap_or_else(default_socket))?,
        data: abs(data.unwrap_or_else(|| root.join("data")))?,
        root,
        repo,
        disc: abs(disc)?,
        h2: abs(h2.map_or_else(h2_beside_lab, Ok)?)?,
        out: out.map(abs).transpose()?,
        cargo: cargo.unwrap_or_else(|| "cargo".into()),
        obj_cache_limit,
        target_limit,
        disk_floor,
        max_jobs,
        lan: listen.map(|addr| lan::Listen { addr, name }),
        explicit_h2,
        managed: false,
        grace: Duration::from_secs(5),
        takeover,
        agents: agent_proto::discover::dir(),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP_HOST, &[]);
    }

    use super::*;

    /// A host's arguments. `h2` is named: the one beside the tests is there
    /// only when something else built it.
    fn host_args() -> Vec<String> {
        ["--disc", "disc.iso", "--h2", "h2"].map(String::from).to_vec()
    }

    #[test]
    fn host_and_install_accept_only_a_job_cap_of_one() {
        let mut args = host_args();
        assert_eq!(host_config(&args).unwrap().max_jobs, 1);
        assert_eq!(install_config(&args).unwrap().max_jobs, 1);

        args.extend(["--max-jobs".into(), "1".into()]);
        assert_eq!(host_config(&args).unwrap().max_jobs, 1);
        assert_eq!(install_config(&args).unwrap().max_jobs, 1);

        *args.last_mut().unwrap() = "2".into();
        for refused in [host_config(&args), install_config(&args)] {
            assert!(
                refused
                    .unwrap_err()
                    .to_string()
                    .contains("one job at a time")
            );
        }

        for value in ["0", "-1", "many"] {
            *args.last_mut().unwrap() = value.into();
            assert_eq!(
                host_config(&args).unwrap_err().to_string(),
                "--max-jobs needs a positive integer"
            );
        }
    }

    #[test]
    fn a_renamed_checkout_still_resolves_and_a_missing_one_is_named() {
        let scratch = std::env::temp_dir().join(format!("h2lab-repo-{}", std::process::id()));
        let checkout = scratch.join("h2r");
        let exe = checkout.join("target/release/h2-lab");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::create_dir_all(checkout.join(".git")).unwrap();
        std::fs::write(checkout.join("Cargo.toml"), "").unwrap();
        std::fs::write(&exe, "").unwrap();
        let gone = scratch.join("h2recomp");
        let real = checkout.canonicalize().unwrap();

        // The CLI was built in h2recomp, since renamed h2r: the binary's own
        // checkout wins, and so does the current directory's.
        assert_eq!(pick_repo(None, Some(exe.as_path()), gone.clone(), None).unwrap(), real);
        assert_eq!(
            pick_repo(None, None, gone.clone(), Some(checkout.join("target").as_path())).unwrap(),
            real
        );
        let none = pick_repo(None, Some(std::path::Path::new("/usr/bin/h2-lab")), gone.clone(), None);
        let message = none.unwrap_err().to_string();
        assert!(message.contains(&*gone.to_string_lossy()) && message.contains("--repo"));
        let env = pick_repo(Some(gone.clone()), Some(exe.as_path()), gone.clone(), None);
        assert!(env.unwrap_err().to_string().contains("H2_REPO_ROOT"));
        std::fs::remove_dir_all(&scratch).unwrap();
    }

    #[test]
    fn only_install_defaults_to_a_lan_listener() {
        let mut args = host_args();
        assert!(host_config(&args).unwrap().lan.is_none());
        let installed = install_config(&args).unwrap().lan.unwrap();
        assert_eq!(
            installed.addr,
            "0.0.0.0:29422".parse::<SocketAddr>().unwrap()
        );

        args.extend(["--name".into(), "laptop".into()]);
        assert!(
            host_config(&args)
                .unwrap_err()
                .to_string()
                .contains("--listen")
        );
        assert_eq!(
            install_config(&args).unwrap().lan.unwrap().name.as_deref(),
            Some("laptop")
        );
        args.extend(["--listen".into(), "192.0.2.10:30000".into()]);
        let foreground = host_config(&args).unwrap().lan.unwrap();
        assert_eq!(
            foreground.addr,
            "192.0.2.10:30000".parse::<SocketAddr>().unwrap()
        );
        assert_eq!(foreground.name.as_deref(), Some("laptop"));
    }
}
