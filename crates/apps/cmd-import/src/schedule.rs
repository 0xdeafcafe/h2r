//! Order the base store before its consumers and run each part once.
//! Explicit picks always reach the converter. Automatic imports probe first.
use crate::{Event, Install, Kind};

/// One piece of an import: what stale means and what runs is per part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// The Halo 2 tag extract (the disc, and the Xbox Live maps beside it).
    Halo2,
    /// The Halo 2 Multiplayer Map Pack.
    MapPack,
    /// The Halo 2 Vista maps, converted over the Halo 2 store.
    Halo2Vista,
    Halo1,
    Halo3,
}

impl Part {
    /// What a line calls it.
    pub fn name(self) -> &'static str {
        match self {
            Part::Halo2 => "halo2",
            Part::MapPack => "halo2 map pack",
            Part::Halo2Vista => "halo2 vista",
            Part::Halo1 => "halo1",
            Part::Halo3 => "halo3",
        }
    }

    /// The part a scanned kind is imported by (none: not importable).
    pub fn of(kind: Kind) -> Option<Part> {
        match kind {
            Kind::Halo2Xbox | Kind::Halo2XboxDlc => Some(Part::Halo2),
            Kind::MapPack => Some(Part::MapPack),
            Kind::Halo1Xbox | Kind::Halo1Pc | Kind::Halo1Ce => Some(Part::Halo1),
            Kind::Halo3Xbox | Kind::Halo3XboxDlc => Some(Part::Halo3),
            Kind::Halo2Vista => Some(Part::Halo2Vista),
        }
    }
}

/// The parts of one source word of `h2 import <source>`: `halo2` is the
/// extract and its Map Pack.
pub fn parts_of(source: &str) -> Option<&'static [Part]> {
    Some(match source {
        "halo2" => &[Part::Halo2, Part::MapPack],
        "halo1" => &[Part::Halo1],
        "halo3" => &[Part::Halo3],
        _ => return None,
    })
}

/// What stale work to do and how: [`run_stale`] over this is the whole
/// import, so a test can stand a fake in for the disc readers.
pub trait Work {
    /// Where the part stands.
    fn state(&mut self, part: Part) -> Result<Install, String>;
    /// Imports the part; the closing lines, or why it failed.
    fn import(&mut self, part: Part, say: &mut dyn FnMut(String)) -> Result<Vec<String>, String>;
}

/// What [`run_stale`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub imported: Vec<Part>,
    pub current: Vec<Part>,
    pub failed: Vec<(Part, String)>,
    /// One line per part, then the lines an import closed with.
    pub lines: Vec<String>,
}

/// Imports each of `parts` that is not up to date, in order, and does
/// nothing for one that is. One line per part says which.
pub fn run_stale(parts: &[Part], work: &mut dyn Work, say: &mut dyn FnMut(String)) -> Report {
    let mut rep = Report::default();
    let mut parts = parts.to_vec();
    parts.sort();
    parts.dedup();
    for p in parts {
        let state = match work.state(p) {
            Ok(state) => state,
            Err(e) => {
                rep.lines.push(format!("{}: {e}", p.name()));
                rep.failed.push((p, e));
                continue;
            }
        };
        if state == Install::UpToDate {
            rep.current.push(p);
            rep.lines.push(format!("{}: up to date", p.name()));
            continue;
        }
        let why = if state == Install::New {
            "new"
        } else {
            "stale"
        };
        say(format!("{}: {why}; importing", p.name()));
        match work.import(p, say) {
            Ok(lines) => {
                rep.imported.push(p);
                rep.lines.push(format!("{}: imported", p.name()));
                rep.lines.extend(lines);
            }
            Err(e) => {
                rep.lines.push(format!("{}: {e}", p.name()));
                rep.failed.push((p, e));
            }
        }
    }
    rep
}

impl Report {
    /// Closing lines for an explicit install, or all the failures in run order.
    pub fn result(self) -> Result<Vec<String>, String> {
        if self.failed.is_empty() {
            Ok(self.lines)
        } else {
            Err(self
                .failed
                .into_iter()
                .map(|(p, e)| format!("{}: {e}", p.name()))
                .collect::<Vec<_>>()
                .join("; "))
        }
    }
}

/// Run each picked converter once, keeping progress paired for every selected kind.
pub fn run_picks(picks: &[Kind], work: &mut dyn Work, progress: &mut dyn FnMut(Event)) -> Report {
    let mut report = Report::default();
    let mut parts = std::collections::BTreeSet::new();
    for &kind in picks {
        if let Some(part) = Part::of(kind) {
            parts.insert(part);
        } else {
            progress(Event::Start(kind));
            report
                .lines
                .push(format!("{}: no install yet; left as it is", kind.label()));
            progress(Event::Done(kind));
        }
    }
    for part in parts {
        let kinds = picks
            .iter()
            .copied()
            .filter(|&kind| Part::of(kind) == Some(part));
        for kind in kinds.clone() {
            progress(Event::Start(kind));
        }
        match work.import(part, &mut |s| progress(Event::Log(s))) {
            Ok(lines) => {
                report.imported.push(part);
                report.lines.extend(lines);
            }
            Err(e) => report.failed.push((part, e)),
        }
        for kind in kinds {
            progress(Event::Done(kind));
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// A fake: each part has a state, and importing makes it current.
    struct Fake {
        state: BTreeMap<Part, Install>,
        ran: Vec<Part>,
        fail: Option<Part>,
    }

    impl Fake {
        fn new(states: &[(Part, Install)]) -> Fake {
            Fake {
                state: states.iter().copied().collect(),
                ran: Vec::new(),
                fail: None,
            }
        }
    }

    impl Work for Fake {
        fn state(&mut self, p: Part) -> Result<Install, String> {
            self.state
                .get(&p)
                .copied()
                .ok_or_else(|| "probe stopped".into())
        }

        fn import(&mut self, p: Part, _: &mut dyn FnMut(String)) -> Result<Vec<String>, String> {
            self.ran.push(p);
            if self.fail == Some(p) {
                return Err("invented".into());
            }
            self.state.insert(p, Install::UpToDate);
            Ok(Vec::new())
        }
    }

    const ALL: [Part; 5] = [Part::Halo2, Part::MapPack, Part::Halo2Vista, Part::Halo1, Part::Halo3];

    #[test]
    fn only_the_stale_source_runs_and_each_source_is_a_line() {
        // Halo 3's converter went up: it is stale, the rest are current.
        let mut w = Fake::new(&[
            (Part::Halo2, Install::UpToDate),
            (Part::MapPack, Install::UpToDate),
            (Part::Halo2Vista, Install::UpToDate),
            (Part::Halo1, Install::UpToDate),
            (Part::Halo3, Install::Stale),
        ]);
        let rep = run_stale(&ALL, &mut w, &mut |_| {});
        assert_eq!(w.ran, [Part::Halo3]);
        assert_eq!(rep.imported, [Part::Halo3]);
        assert_eq!(rep.current, [Part::Halo2, Part::MapPack, Part::Halo2Vista, Part::Halo1]);
        assert_eq!(rep.lines.len(), 5);
        assert!(rep.lines.contains(&"halo3: imported".to_owned()));
        // Again: everything is current, nothing runs.
        let rep = run_stale(&ALL, &mut w, &mut |_| {});
        assert_eq!(w.ran, [Part::Halo3]);
        assert!(rep.imported.is_empty() && rep.failed.is_empty());
        assert_eq!(rep.current.len(), 5);
    }

    #[test]
    fn nothing_stale_runs_nothing() {
        let mut w = Fake::new(&ALL.map(|p| (p, Install::UpToDate)));
        let rep = run_stale(&ALL, &mut w, &mut |_| {});
        assert!(w.ran.is_empty() && rep.imported.is_empty());
    }

    #[test]
    fn a_failure_is_a_line_and_the_other_sources_still_run() {
        let mut w = Fake::new(&ALL.map(|p| (p, Install::New)));
        w.fail = Some(Part::Halo1);
        let rep = run_stale(&ALL, &mut w, &mut |_| {});
        assert_eq!(w.ran, ALL.to_vec());
        assert_eq!(rep.failed.len(), 1);
        assert!(rep.lines.contains(&"halo1: invented".to_owned()));
    }

    #[test]
    fn halo2_runs_before_the_sources_that_need_its_store() {
        let mut w = Fake::new(&ALL.map(|p| (p, Install::New)));
        run_stale(
            &[Part::Halo3, Part::Halo1, Part::Halo2],
            &mut w,
            &mut |_| {},
        );
        assert_eq!(w.ran, [Part::Halo2, Part::Halo1, Part::Halo3]);
    }

    #[test]
    fn a_source_word_names_its_parts() {
        assert_eq!(parts_of("halo2"), Some(&[Part::Halo2, Part::MapPack][..]));
        assert_eq!(parts_of("halo1"), Some(&[Part::Halo1][..]));
        assert_eq!(parts_of("halo3"), Some(&[Part::Halo3][..]));
        assert_eq!(parts_of("ark"), None);
        assert_eq!(Part::of(Kind::Halo1Pc), Some(Part::Halo1));
        assert_eq!(Part::of(Kind::Halo2Vista), Some(Part::Halo2Vista));
    }

    #[test]
    fn explicit_picks_skip_probes_and_keep_per_kind_progress_after_failure() {
        use Kind::*;
        let mut w = Fake::new(&[]);
        w.fail = Some(Part::Halo1);
        let mut events = vec![];
        let picks = [Halo3Xbox, Halo1Ce, Halo2XboxDlc, Halo1Pc, Halo2Xbox];
        let report = run_picks(&picks, &mut w, &mut |e| events.push(e));
        assert_eq!(w.ran, [Part::Halo2, Part::Halo1, Part::Halo3]);
        assert_eq!(report.imported, [Part::Halo2, Part::Halo3]);
        assert_eq!(report.result(), Err("halo1: invented".into()));
        assert_eq!(
            events,
            [
                Event::Start(Halo2XboxDlc),
                Event::Start(Halo2Xbox),
                Event::Done(Halo2XboxDlc),
                Event::Done(Halo2Xbox),
                Event::Start(Halo1Ce),
                Event::Start(Halo1Pc),
                Event::Done(Halo1Ce),
                Event::Done(Halo1Pc),
                Event::Start(Halo3Xbox),
                Event::Done(Halo3Xbox),
            ]
        );
    }

    #[test]
    fn duplicate_parts_are_probed_once() {
        let mut w = Fake::new(&[(Part::Halo1, Install::New)]);
        let report = run_stale(&[Part::Halo1, Part::Halo1], &mut w, &mut |_| {});
        assert_eq!(report.imported, [Part::Halo1]);
        assert!(report.current.is_empty());
    }

    #[test]
    fn failed_probe_is_neither_current_nor_imported_and_does_not_stop_other_parts() {
        let mut w = Fake::new(&[(Part::Halo3, Install::New)]);
        let report = run_stale(&[Part::Halo1, Part::Halo3], &mut w, &mut |_| {});
        assert_eq!(report.failed, [(Part::Halo1, "probe stopped".into())]);
        assert!(report.current.is_empty());
        assert_eq!(w.ran, [Part::Halo3]);
    }
}
