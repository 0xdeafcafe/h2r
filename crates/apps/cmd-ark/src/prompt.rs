//! The ask before `h2 play`, `run` and `serve` boot: the disc folder holds
//! something not installed, and the folder changed since the last answer
//! (docs/apps/cli/ark.md, "On launch"). Everything here is a pure function
//! or a read or write of `<data>/ark.toml`; the caller scans, asks and
//! installs.

use std::path::{Path, PathBuf};

use crate::ui::Role;
use crate::{Install, Installer, Kind, Scan, Source};

/// What the launch does about the folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Say nothing.
    Silent,
    /// Ask on the terminal, then record the answer.
    Ask,
    /// One line per source; nothing recorded.
    Log,
}

/// Whether the switches allow the prompt: `--no-ark-prompt` and
/// `H2_ARK_PROMPT=0` turn it off.
pub fn enabled(flag_off: bool, env: Option<&str>) -> bool {
    !flag_off && env.map(str::trim) != Some("0")
}

/// The sources the prompt offers: add-on rows (Halo 1, Halo 3) that are new
/// or stale. The Halo 2 disc, Map Pack and DLC install with the game.
pub fn pending<'a>(scan: &'a Scan, inst: &dyn Installer) -> Vec<&'a Source> {
    scan.sources
        .iter()
        .filter(|s| Role::of(s.kind) == Role::Addon && inst.state(s.kind) != Install::UpToDate)
        .collect()
}

/// What to do: `has_pending` sources, the folder's `fingerprint`, the one
/// `stored` from the last answer, and whether stdin and stderr are `tty`.
pub fn decide(tty: bool, has_pending: bool, fingerprint: u64, stored: Option<u64>) -> Decision {
    if !has_pending || stored == Some(fingerprint) {
        Decision::Silent
    } else if tty {
        Decision::Ask
    } else {
        Decision::Log
    }
}

/// `<data>/ark.toml`.
pub fn store_path(data: &Path) -> PathBuf {
    data.join("ark.toml")
}

/// The fingerprint last answered, if the file holds one.
pub fn load(data: &Path) -> Option<u64> {
    parse(&std::fs::read_to_string(store_path(data)).ok()?)
}

/// Records `fingerprint` as answered.
pub fn store(data: &Path, fingerprint: u64) -> std::io::Result<()> {
    std::fs::create_dir_all(data)?;
    std::fs::write(store_path(data), render(fingerprint))
}

fn render(fingerprint: u64) -> String {
    format!("fingerprint = \"{fingerprint:016x}\"\n")
}

fn parse(text: &str) -> Option<u64> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        if k.trim() != "fingerprint" {
            return None;
        }
        u64::from_str_radix(v.trim().trim_matches('"'), 16).ok()
    })
}

/// The question: the first source by name, a count of the rest, and what
/// the boot found out of date (`notes`).
pub fn question(found: &[&Source], notes: &[String]) -> String {
    let name = |s: &Source| {
        let file = s
            .path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        format!("{} ({file})", short(s.kind))
    };
    let extra = if notes.is_empty() { String::new() } else { format!("; {}", notes.join(", ")) };
    match found {
        [] => format!("{}. Set up now? [y/N] ", notes.join(", ")),
        [one] => format!("Found {}, not installed{extra}. Set up now? [y/N] ", name(one)),
        [first, rest @ ..] => format!(
            "Found {} and {} more, not installed{extra}. Set up now? [y/N] ",
            name(first),
            rest.len()
        ),
    }
}

/// The one line for what the boot found out of date, without a terminal.
pub fn notes_line(notes: &[String]) -> String {
    format!("{}; run `h2 ark` (the game starts with what is there)", notes.join(", "))
}

/// The line logged for one source without a terminal.
pub fn log_line(s: &Source) -> String {
    format!("found {} ({}): not installed; run `h2 ark`", short(s.kind), s.path.display())
}

/// Whether an answer says yes.
pub fn is_yes(answer: &str) -> bool {
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

fn short(kind: Kind) -> &'static str {
    match kind {
        Kind::Halo1Xbox => "Halo: Combat Evolved",
        Kind::Halo1Pc => "Halo PC levels",
        Kind::Halo1Ce => "Halo Custom Edition maps",
        Kind::Halo3Xbox => "Halo 3",
        other => other.label(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(kind: Kind, path: &str) -> Source {
        Source { kind, path: path.into(), maps: Vec::new(), bytes: 1, mtime: 2 }
    }

    struct Fixed(Install);
    impl Installer for Fixed {
        fn state(&self, _: Kind) -> Install {
            self.0
        }
        fn install(
            &mut self,
            _: &[Kind],
            _: &mut dyn FnMut(crate::Event),
        ) -> Result<Vec<String>, String> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn decision_table() {
        assert_eq!(decide(true, true, 7, None), Decision::Ask);
        assert_eq!(decide(true, true, 7, Some(6)), Decision::Ask);
        assert_eq!(decide(true, true, 7, Some(7)), Decision::Silent);
        assert_eq!(decide(true, false, 7, None), Decision::Silent);
        assert_eq!(decide(false, true, 7, None), Decision::Log);
        assert_eq!(decide(false, true, 7, Some(6)), Decision::Log);
        assert_eq!(decide(false, true, 7, Some(7)), Decision::Silent);
        assert_eq!(decide(false, false, 7, None), Decision::Silent);
    }

    #[test]
    fn store_round_trips_and_ignores_junk() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load(dir.path()), None);
        store(dir.path(), 0xdead_beef_0000_0001).unwrap();
        assert_eq!(load(dir.path()), Some(0xdead_beef_0000_0001));
        store(dir.path(), 5).unwrap();
        assert_eq!(load(dir.path()), Some(5));
        std::fs::write(store_path(dir.path()), "fingerprint = \"nope\"\n").unwrap();
        assert_eq!(load(dir.path()), None);
    }

    #[test]
    fn fingerprint_changes_with_the_folder() {
        let mut scan = Scan::default();
        let empty = scan.fingerprint();
        scan.sources.push(src(Kind::Halo3Xbox, "d/halo3.iso"));
        let one = scan.fingerprint();
        assert_ne!(empty, one);
        scan.sources.push(src(Kind::Halo1Ce, "d/ce"));
        assert_ne!(one, scan.fingerprint());
    }

    #[test]
    fn pending_is_add_ons_not_up_to_date() {
        let scan = Scan {
            sources: vec![
                src(Kind::Halo2Xbox, "d/halo2.iso"),
                src(Kind::Halo3Xbox, "d/halo3.iso"),
                src(Kind::Halo2Pc, "d/vista"),
            ],
            unknown: Vec::new(),
        };
        let p = pending(&scan, &Fixed(Install::New));
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].kind, Kind::Halo3Xbox);
        assert!(pending(&scan, &Fixed(Install::UpToDate)).is_empty());
        assert_eq!(pending(&scan, &Fixed(Install::Stale)).len(), 1);
    }

    #[test]
    fn switches_and_answers() {
        assert!(enabled(false, None));
        assert!(enabled(false, Some("1")));
        assert!(!enabled(true, None));
        assert!(!enabled(false, Some("0")));
        assert!(is_yes("y\n") && is_yes(" YES ") && !is_yes("") && !is_yes("n"));
        let s = src(Kind::Halo3Xbox, "d/halo3.iso");
        assert_eq!(question(&[&s], &[]), "Found Halo 3 (halo3.iso), not installed. Set up now? [y/N] ");
        let n = vec!["Halo 2 store out of date".to_owned(), "11 maps not converted".to_owned()];
        assert_eq!(
            notes_line(&n),
            "Halo 2 store out of date, 11 maps not converted; run `h2 ark` (the game starts with what is there)"
        );
        assert_eq!(question(&[], &n), "Halo 2 store out of date, 11 maps not converted. Set up now? [y/N] ");
        assert_eq!(log_line(&s), "found Halo 3 (d/halo3.iso): not installed; run `h2 ark`");
    }
}
