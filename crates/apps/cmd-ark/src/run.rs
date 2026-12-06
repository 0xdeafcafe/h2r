//! The `h2 ark` command: its flags, the plain-text list, the non-interactive
//! installs and the choice between them and the full-screen picker
//! (docs/apps/cli/ark.md, "Command").

use std::io::IsTerminal;
use std::path::PathBuf;

use crate::{Kind, Scan, Status, scan, ui};

/// Where an installed source stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Install {
    /// Nothing of it is installed.
    New,
    /// Installed from an older source or converter; it converts again.
    Stale,
    /// Installed and nothing changed.
    UpToDate,
}

/// What an install reports while it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// An item began.
    Start(Kind),
    /// An item is `done` of `total` through (the gauge).
    Progress(Kind, u64, u64),
    /// A line for the log pane.
    Log(String),
    /// An item finished.
    Done(Kind),
}

/// The installs, supplied by the `h2` crate (which links the disc readers).
pub trait Installer {
    /// Where `kind`'s install stands, for the status column.
    fn state(&self, kind: Kind) -> Install;
    /// Installs `picks`, reporting through `progress`. Returns the closing
    /// lines, or why the run failed.
    fn install(
        &mut self,
        picks: &[Kind],
        progress: &mut dyn FnMut(Event),
    ) -> Result<Vec<String>, String>;
}

/// What the words after `ark` mean.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Args {
    pub disc: Option<PathBuf>,
    /// Install everything new, no screen.
    pub yes: bool,
    /// Install only these, no screen.
    pub only: Option<Vec<Kind>>,
    /// Print the scan, no screen.
    pub list: bool,
    pub help: bool,
}

pub const USAGE: &str = "usage: h2 ark [--disc DIR] [--list] [--yes] [--only halo1,halo3]

Installs what the disc folder holds (default: the folder of H2_DISC, else disc/).
With a terminal: a full-screen picker (up/down move, space toggles, a all,
enter installs, q quits). --list prints what was found. --yes installs every
supported source that is new or stale. --only installs the named groups:
halo1 (xbox, pc, ce), halo1-xbox, halo1-pc, ce, halo2 (disc, map pack, dlc),
mappack, dlc, halo3. Without a terminal, --list is implied unless --yes or
--only is given.";

/// The kinds a `--only` word names.
fn group(word: &str) -> Option<&'static [Kind]> {
    Some(match word {
        "halo1" => &[Kind::Halo1Xbox, Kind::Halo1Pc, Kind::Halo1Ce],
        "halo1-xbox" => &[Kind::Halo1Xbox],
        "halo1-pc" | "pc" => &[Kind::Halo1Pc],
        "ce" | "halo1-ce" => &[Kind::Halo1Ce],
        "halo2" => &[Kind::Halo2Xbox, Kind::MapPack, Kind::Halo2XboxDlc],
        "mappack" | "map-pack" => &[Kind::MapPack],
        "dlc" => &[Kind::Halo2XboxDlc],
        "halo3" => &[Kind::Halo3Xbox],
        _ => return None,
    })
}

/// Reads the flags (the words after `ark`).
pub fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut out = Args::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => out.help = true,
            "--yes" | "-y" => out.yes = true,
            "--list" => out.list = true,
            "--disc" => {
                let v = it.next().filter(|v| !v.starts_with("--"));
                out.disc = Some(v.ok_or("--disc needs a folder")?.into());
            }
            "--only" => {
                let v = it
                    .next()
                    .filter(|v| !v.starts_with("--"))
                    .ok_or("--only needs a list, e.g. halo1,halo3")?;
                let mut kinds = Vec::new();
                for w in v.split(',').map(str::trim).filter(|w| !w.is_empty()) {
                    let g = group(&w.to_ascii_lowercase())
                        .ok_or_else(|| format!("--only: unknown group {w}"))?;
                    for k in g {
                        if !kinds.contains(k) {
                            kinds.push(*k);
                        }
                    }
                }
                if kinds.is_empty() {
                    return Err("--only needs a list, e.g. halo1,halo3".into());
                }
                out.only = Some(kinds);
            }
            other => return Err(format!("unexpected argument {other}")),
        }
    }
    Ok(out)
}

/// The lines `--list` prints.
pub fn list_lines(scan: &Scan, inst: &dyn Installer) -> Vec<String> {
    let mut v = Vec::new();
    if scan.sources.is_empty() && scan.unknown.is_empty() {
        v.push("nothing found".to_owned());
    }
    for s in &scan.sources {
        let state = match (s.kind.status(), inst.state(s.kind)) {
            (Status::Unsupported, _) => "not supported yet",
            (_, Install::New) => "new",
            (_, Install::Stale) => "stale",
            (_, Install::UpToDate) => "up to date",
        };
        let maps = match s.maps.len() {
            0 => String::new(),
            1 => ", 1 map".to_owned(),
            n => format!(", {n} maps"),
        };
        v.push(format!(
            "{}: {} ({}{maps}) {state}",
            s.kind.label(),
            s.path.display(),
            ui::size(s.bytes)
        ));
    }
    for u in &scan.unknown {
        v.push(format!("unknown: {} ({})", u.path.display(), u.reason));
    }
    v
}

/// What `--yes` installs: every supported source not up to date.
pub fn yes_picks(scan: &Scan, inst: &dyn Installer) -> Vec<Kind> {
    let mut v: Vec<Kind> = Vec::new();
    for s in &scan.sources {
        if s.kind.status() == Status::Supported
            && inst.state(s.kind) != Install::UpToDate
            && !v.contains(&s.kind)
        {
            v.push(s.kind);
        }
    }
    v
}

/// What `--only` installs: the named kinds the folder holds.
pub fn only_picks(scan: &Scan, only: &[Kind]) -> Vec<Kind> {
    let mut v: Vec<Kind> = Vec::new();
    for s in &scan.sources {
        if only.contains(&s.kind) && s.kind.status() == Status::Supported && !v.contains(&s.kind) {
            v.push(s.kind);
        }
    }
    v
}

/// `h2 ark ...` (the words after `ark`). `default_disc` is the folder used
/// without `--disc`.
pub fn run(
    args: Vec<String>,
    default_disc: PathBuf,
    inst: &mut dyn Installer,
) -> Result<(), String> {
    let a = parse_args(&args).map_err(|e| format!("{e}\n\n{USAGE}"))?;
    if a.help {
        println!("{USAGE}");
        return Ok(());
    }
    let dir = a.disc.clone().unwrap_or(default_disc);
    let found = scan(&dir);
    let tty = std::io::stdout().is_terminal();
    let picks = if a.yes && a.only.is_none() {
        Some(yes_picks(&found, inst))
    } else {
        a.only.as_deref().map(|o| only_picks(&found, o))
    };
    if let Some(picks) = picks {
        if picks.is_empty() {
            println!("nothing to install in {}", dir.display());
            return Ok(());
        }
        let lines = inst.install(&picks, &mut |e| match e {
            Event::Log(l) => println!("{l}"),
            Event::Start(k) => println!("{}: installing", k.label()),
            Event::Done(k) => println!("{}: done", k.label()),
            Event::Progress(..) => {}
        })?;
        for l in lines {
            println!("{l}");
        }
        return Ok(());
    }
    if a.list || !tty {
        println!("{}", dir.display());
        for l in list_lines(&found, inst) {
            println!("{l}");
        }
        return Ok(());
    }
    pick(&dir, found, inst)
}

/// Opens the picker on `found` (new and stale add-ons start ticked), for
/// the launch prompt's yes.
pub fn pick(dir: &std::path::Path, found: Scan, inst: &mut dyn Installer) -> Result<(), String> {
    ui::run_tui(dir, found, inst).map_err(|e| format!("screen: {e}"))
}
