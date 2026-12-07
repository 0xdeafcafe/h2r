//! Plain `h2 import`: its flags, the plain-text list, the non-interactive
//! import of everything stale and the choice between them and the
//! full-screen picker (docs/apps/cli/import.md, "Picker").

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

/// What the words after `import` mean.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Args {
    pub disc: Option<PathBuf>,
    /// Install everything new, no screen.
    pub yes: bool,
    /// Print the scan, no screen.
    pub list: bool,
    pub help: bool,
}

pub const USAGE: &str = "usage: h2 import [--disc DIR] [--list] [--yes]

Shows what the disc folder holds (default: the folder of H2_DISC, else disc/)
and imports what is picked. With a terminal: a full-screen picker (up/down
move, space toggles, a all, enter imports, q quits). --list prints what was
found and where each stands. --yes imports every supported source that is new
or stale, with no screen. Without a terminal, --list is implied unless --yes
is given. One source, with its own options: h2 import halo1|halo2|halo3.";

/// Reads the flags (the words after `import`).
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

/// `h2 import ...` with no source (the words after `import`). `default_disc` is the folder used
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
    if a.yes {
        let picks = yes_picks(&found, inst);
        if picks.is_empty() {
            println!("nothing to import in {}", dir.display());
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
/// the plain `h2 import`.
pub fn pick(dir: &std::path::Path, found: Scan, inst: &mut dyn Installer) -> Result<(), String> {
    ui::run_tui(dir, found, inst).map_err(|e| format!("screen: {e}"))
}
