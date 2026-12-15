//! Plain `h2 import`: its flags, the plain-text list, the non-interactive
//! import of everything stale and the choice between them and the
//! full-screen picker (docs/apps/cli/import.md, "Picker").

use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use ratatui::crossterm::terminal;

use cli_help::Help;

use crate::{Kind, Scan, Status, log, ui};

/// Where an installed source stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Install {
    /// Nothing of it is installed.
    New,
    /// Installed from an older source or converter; it converts again.
    Stale,
    /// Installed and nothing changed.
    UpToDate,
    /// The probe could not establish freshness.
    Failed,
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
    /// A current store may still need an interrupted finishing step.
    fn finish_pending(&self, _progress: &mut dyn FnMut(Event)) -> Vec<String> {
        Vec::new()
    }
    /// Where the full log of a run goes (`<data>/logs`); none: no file.
    fn log_dir(&self) -> Option<PathBuf> {
        None
    }
}

/// The log line an event makes, if any: the same on the screen, in a
/// plain terminal and in the full log.
pub fn event_line(e: &Event) -> Option<String> {
    match e {
        Event::Log(l) => Some(l.clone()),
        Event::Start(k) => Some(format!("{}: installing", k.label())),
        Event::Done(k) => Some(format!("{}: done", k.label())),
        Event::Progress(..) => None,
    }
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

pub static HELP: Help = Help {
    name: "h2 import",
    usage: &[
        "h2 import [--disc DIR] [--list] [--yes]",
        "h2 import halo1|halo2|halo3 [OPTIONS]",
        "h2 import campaign-evolved [e10] [--data DIR] [--container FILE --definitions DIR]",
    ],
    summary: "Show what the disc folder holds and import what is picked.",
    commands: &[
        ("halo1|halo2|halo3", "import one source, with its own options (h2 import halo1 --help)"),
        ("campaign-evolved", "install the Campaign Evolved E10 level"),
    ],
    options: &[
        ("--disc <DIR>", "the folder to look in (default: the folder of $H2_DISC, else disc/)"),
        ("--list", "print what was found and where each stands; no screen"),
        ("-y, --yes", "import every supported source that is new or stale; no screen"),
    ],
    sections: &[
        (
            "PICKER KEYS",
            &[
                ("up, down", "move"),
                ("space", "toggle the source"),
                ("a", "toggle all"),
                ("enter", "import what is ticked"),
                ("q", "quit"),
            ],
        ),
        ("WITHOUT A TERMINAL", &[("--list", "is implied unless --yes is given")]),
    ],
    examples: &["h2 import", "h2 import --disc ~/discs --list", "h2 import --yes"],
    see: &["docs/apps/cli/import.md"],
};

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
                out.disc = Some(v.ok_or_else(|| HELP.error("--disc needs a folder").to_string())?.into());
            }
            other => return Err(HELP.unknown(other).to_string()),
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
            (_, Install::Failed) => "probe failed",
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

/// What `--yes` installs after a successful freshness check.
pub fn yes_picks(scan: &Scan, inst: &dyn Installer) -> Vec<Kind> {
    let mut v: Vec<Kind> = Vec::new();
    for s in &scan.sources {
        if s.kind.status() == Status::Supported
            && matches!(inst.state(s.kind), Install::New | Install::Stale)
            && !v.contains(&s.kind)
        {
            v.push(s.kind);
        }
    }
    v
}

/// Run plain `h2 import` over the same snapshot the installer uses.
pub fn run(a: Args, dir: &Path, found: Scan, inst: &mut dyn Installer) -> Result<(), String> {
    if a.help {
        HELP.exit();
    }
    let tty = std::io::stdout().is_terminal();
    if a.yes {
        let picks = yes_picks(&found, inst);
        let failures = found.sources.iter()
            .filter(|s| s.kind.status() == Status::Supported && inst.state(s.kind) == Install::Failed)
            .map(|s| format!("{}: probe failed", s.path.display()))
            .collect::<Vec<_>>();
        let result = || if failures.is_empty() { Ok(()) } else { Err(failures.join("; ")) };
        if picks.is_empty() {
            result()?;
            let lines = inst.finish_pending(&mut |event| {
                if let Some(line) = event_line(&event) {
                    println!("{line}");
                }
            });
            if lines.is_empty() {
                println!("nothing to import in {}", dir.display());
            }
            for line in lines {
                println!("{line}");
            }
            return Ok(());
        }
        // The same rows as the screen's log, wrapped to the terminal when
        // there is one; the full log keeps every line whole.
        let width = tty.then(|| terminal::size().ok()).flatten().map(|(w, _)| w as usize);
        let mut full = inst.log_dir().and_then(|d| log::Full::open(&d).ok());
        let mut say = |l: &str| {
            if let Some((_, f)) = full.as_mut() {
                f.line(l);
            }
            for row in log::plain(l, width) {
                println!("{row}");
            }
        };
        let r = inst.install(&picks, &mut |e| {
            if let Some(l) = event_line(&e) {
                say(&l);
            }
        });
        match &r {
            Ok(lines) => lines.iter().for_each(|l| say(l.as_str())),
            // The error is the command's to print; the file keeps it too.
            Err(e) => {
                if let Some((_, f)) = full.as_mut() {
                    f.line(&format!("failed: {e}"));
                }
            }
        }
        if let Some((path, _)) = &full {
            println!("full log: {}", path.display());
        }
        return match (r, result()) {
            (Err(import), Err(probe)) => Err(format!("{probe}; {import}")),
            (Err(import), _) => Err(import),
            (Ok(_), probes) => probes,
        };
    }
    if a.list || !tty {
        println!("{}", dir.display());
        for l in list_lines(&found, inst) {
            println!("{l}");
        }
        return Ok(());
    }
    pick(dir, found, inst)
}

/// Opens the picker on `found` (new and stale add-ons start ticked), for
/// the plain `h2 import`.
pub fn pick(dir: &std::path::Path, found: Scan, inst: &mut dyn Installer) -> Result<(), String> {
    ui::run_tui(dir, found, inst).map_err(|e| format!("screen: {e}"))
}

#[cfg(test)]
mod help_tests {
    #[test]
    fn help_documents_every_flag() {
        cli_help::assert_help_documented!(super::HELP, &[]);
    }
}
