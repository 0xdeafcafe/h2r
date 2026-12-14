//! Pinned golden state series (docs/live/sim-bench/sim.md, "Golden series").
//!
//! A golden is the small, committed record of what one fixed match (a
//! fixture and its seed) does tick by tick: every tick's gameplay and arena
//! digests from `state_hashes_v1`, and the per-component series behind
//! them from `state_components_v1` with each value reduced to 32 bits. It
//! holds no report: no players, kills or wall times.
//!
//! [`check`] holds a fresh report against it and stops at the first
//! differing tick, naming the components that differ there. A report that
//! cannot be compared completely (a tick missing, a truncated component
//! series, another fixture or seed) is [`Verdict::Incomplete`], never a
//! pass. Pure: nothing here reads the game.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use crate::diff::{ABSENT, ComponentTick, Difference};
use crate::metrics::{Report, TickHash};

/// The golden file's `format`.
pub const FORMAT: &str = "sim-golden-v1";

/// The pinned series. Rows are strings so a file is one line per tick and a
/// re-pin reads as a plain text diff.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Golden {
    pub format: String,
    /// The fixture's name (`tune-bots-match`).
    pub fixture: String,
    /// The match as the report resolved it: `map`, `seed`, `game_type`,
    /// `max_ticks` and `bots` (a digest of the roster).
    pub r#match: BTreeMap<String, String>,
    /// What else the owner of the pin states: image commit, content, nav,
    /// config. Informational; a check prints them when it fails.
    #[serde(default)]
    pub pins: BTreeMap<String, String>,
    /// The report's `end` (`tick_limit`).
    pub end: String,
    /// The report's tick count.
    pub ticks: u64,
    /// `<tick> <gameplay> [<arena>]`.
    pub hashes: Vec<String>,
    /// `<tick> <name>=<8 hex> ...`, only what changed; `<name>=-` is gone.
    /// Empty when pinned without components.
    #[serde(default)]
    pub components: Vec<String>,
}

/// What a check found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Every pinned tick and component agrees.
    Match { ticks: usize, components: bool },
    /// The first difference.
    Differs {
        tick: u32,
        /// `gameplay`, `arena` or `components`.
        field: &'static str,
        golden: String,
        got: String,
        /// The components that differ at that tick (golden's value is `a`,
        /// the report's `b`, both digests), sorted by name; empty when the
        /// golden holds no components.
        components: Vec<Difference>,
    },
    /// The report cannot be compared completely.
    Incomplete(String),
}

impl Verdict {
    pub fn passed(&self) -> bool {
        matches!(self, Verdict::Match { .. })
    }

    pub fn render(&self, golden: &Golden) -> String {
        let mut out = String::new();
        match self {
            Verdict::Match { ticks, components } => {
                let _ = writeln!(
                    out,
                    "golden {}: match over {ticks} ticks{}",
                    golden.fixture,
                    if *components { " and every component" } else { " (hashes only)" }
                );
            }
            Verdict::Differs { tick, field, golden: want, got, components } => {
                let _ = writeln!(
                    out,
                    "golden {}: first difference at tick {tick}: {field} {got} against the golden's {want}",
                    golden.fixture
                );
                for d in components.iter().take(24) {
                    let _ = writeln!(
                        out,
                        "  {}: golden {}, got {}",
                        d.component,
                        d.a.as_deref().unwrap_or(ABSENT),
                        d.b.as_deref().unwrap_or(ABSENT)
                    );
                }
                if components.len() > 24 {
                    let _ = writeln!(out, "  ... and {} more", components.len() - 24);
                }
                for (k, v) in &golden.pins {
                    let _ = writeln!(out, "  pinned {k} = {v}");
                }
            }
            Verdict::Incomplete(why) => {
                let _ = writeln!(out, "golden {}: not compared: {why}", golden.fixture);
            }
        }
        out
    }
}

/// FNV-1a over `text`, the component value's digest (low 32 bits, 8 hex).
fn digest(text: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{:08x}", h as u32)
}

/// The match's identity from a report's `match` object.
fn identity(report: &Report) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    for key in ["map", "seed", "game_type", "max_ticks"] {
        if let Some(v) = report.match_.get(key) {
            m.insert(key.to_owned(), v.to_string());
        }
    }
    if let Some(bots) = report.match_.get("bot") {
        m.insert("bots".to_owned(), digest(&bots.to_string()));
    }
    m
}

fn end_name(report: &Report) -> String {
    serde_json::to_value(report.result.end)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn hash_row(h: &TickHash) -> String {
    match &h.arena {
        Some(a) => format!("{} {} {a}", h.tick, h.gameplay),
        None => format!("{} {}", h.tick, h.gameplay),
    }
}

fn parse_hash(row: &str) -> Result<TickHash, String> {
    let mut it = row.split(' ');
    let tick = it.next().and_then(|t| t.parse().ok()).ok_or_else(|| format!("bad hash row {row:?}"))?;
    let gameplay = it.next().ok_or_else(|| format!("bad hash row {row:?}"))?.to_owned();
    Ok(TickHash { tick, gameplay, arena: it.next().map(str::to_owned) })
}

/// A component row's values, digested.
fn digested(tick: &ComponentTick) -> Result<Vec<(String, String)>, String> {
    tick.changed
        .iter()
        .map(|(name, value)| {
            if name.is_empty() || name.contains(|c: char| c.is_whitespace() || c == '=') {
                return Err(format!("component name {name:?} cannot be pinned"));
            }
            Ok((name.clone(), if value == ABSENT { ABSENT.to_owned() } else { digest(value) }))
        })
        .collect()
}

fn component_row(tick: u32, values: &[(String, String)]) -> String {
    let mut row = tick.to_string();
    for (n, v) in values {
        let _ = write!(row, " {n}={v}");
    }
    row
}

fn parse_component(row: &str) -> Result<(u32, Vec<(String, String)>), String> {
    let mut it = row.split(' ');
    let tick = it.next().and_then(|t| t.parse().ok()).ok_or_else(|| format!("bad component row {row:?}"))?;
    let values = it
        .map(|kv| kv.split_once('=').map(|(n, v)| (n.to_owned(), v.to_owned())).ok_or_else(|| format!("bad component {kv:?}")))
        .collect::<Result<_, _>>()?;
    Ok((tick, values))
}

/// Pins `report` as the golden of `fixture`. Refuses a report that would
/// make a weak golden: no hashes, a repeated tick, a truncated component
/// series, or (unless `components` is false) no components.
pub fn pin(report: &Report, fixture: &str, pins: BTreeMap<String, String>, components: bool) -> Result<Golden, String> {
    if report.state_hashes_v1.is_empty() {
        return Err("the report has no state_hashes_v1".into());
    }
    let mut last = None;
    for h in &report.state_hashes_v1 {
        if last.is_some_and(|l| h.tick <= l) {
            return Err(format!("state_hashes_v1 is not in strict tick order at tick {}", h.tick));
        }
        last = Some(h.tick);
    }
    let mut rows = Vec::new();
    if components {
        let series = report.state_components_v1.as_ref().ok_or("the report has no state_components_v1 (run with component detail, or pin hashes only)")?;
        if let Some(t) = series.truncated_after {
            return Err(format!("state_components_v1 stops after tick {t}"));
        }
        for tick in &series.ticks {
            rows.push(component_row(tick.tick, &digested(tick)?));
        }
    }
    Ok(Golden {
        format: FORMAT.into(),
        fixture: fixture.into(),
        r#match: identity(report),
        pins,
        end: end_name(report),
        ticks: report.ticks,
        hashes: report.state_hashes_v1.iter().map(hash_row).collect(),
        components: rows,
    })
}

/// Holds `report` against `golden`.
pub fn check(golden: &Golden, report: &Report) -> Verdict {
    match check_inner(golden, report) {
        Ok(v) => v,
        Err(why) => Verdict::Incomplete(why),
    }
}

fn check_inner(golden: &Golden, report: &Report) -> Result<Verdict, String> {
    if golden.format != FORMAT {
        return Err(format!("golden format {:?}, expected {FORMAT}", golden.format));
    }
    let got_match = identity(report);
    for (k, want) in &golden.r#match {
        match got_match.get(k) {
            Some(got) if got == want => {}
            Some(got) => return Err(format!("not the pinned match: {k} is {got}, the golden has {want}")),
            None => return Err(format!("not the pinned match: the report has no {k}")),
        }
    }
    if report.ticks != golden.ticks {
        return Err(format!("the report ran {} ticks, the golden {}", report.ticks, golden.ticks));
    }
    let end = end_name(report);
    if end != golden.end {
        return Err(format!("the report ended with {end}, the golden with {}", golden.end));
    }
    let want_rows: Vec<TickHash> = golden.hashes.iter().map(|r| parse_hash(r)).collect::<Result<_, _>>()?;
    let got_rows: BTreeMap<u32, &TickHash> = report.state_hashes_v1.iter().map(|h| (h.tick, h)).collect();
    if got_rows.len() != report.state_hashes_v1.len() {
        return Err("state_hashes_v1 repeats a tick".into());
    }
    if let Some(extra) = got_rows.keys().find(|t| !want_rows.iter().any(|w| w.tick == **t)) {
        return Err(format!("the report has tick {extra}, the golden does not"));
    }
    let with_components = !golden.components.is_empty();
    let want_components: Vec<(u32, Vec<(String, String)>)> =
        golden.components.iter().map(|r| parse_component(r)).collect::<Result<_, _>>()?;
    let got_components: Vec<(u32, Vec<(String, String)>)> = if with_components {
        let series = report.state_components_v1.as_ref().ok_or("the golden holds components, the report has no state_components_v1")?;
        if let Some(t) = series.truncated_after {
            return Err(format!("state_components_v1 stops after tick {t}"));
        }
        series.ticks.iter().map(|t| Ok((t.tick, digested(t)?))).collect::<Result<_, String>>()?
    } else {
        Vec::new()
    };

    // Replay both component series beside the hashes; `bad` is the set of
    // components whose digests differ now.
    let mut want_now: BTreeMap<String, String> = BTreeMap::new();
    let mut got_now: BTreeMap<String, String> = BTreeMap::new();
    let mut bad: BTreeSet<String> = BTreeSet::new();
    let (mut wi, mut gi) = (0, 0);
    let advance = |series: &[(u32, Vec<(String, String)>)],
                   i: &mut usize,
                   tick: u32,
                   now: &mut BTreeMap<String, String>,
                   touched: &mut Vec<String>| {
        while *i < series.len() && series[*i].0 <= tick {
            for (n, v) in &series[*i].1 {
                if v == ABSENT {
                    now.remove(n);
                } else {
                    now.insert(n.clone(), v.clone());
                }
                touched.push(n.clone());
            }
            *i += 1;
        }
    };
    for want in &want_rows {
        let Some(got) = got_rows.get(&want.tick) else {
            return Err(format!("the report has no tick {}", want.tick));
        };
        if want.arena.is_some() && got.arena.is_none() {
            return Err(format!("no arena hash at tick {} (run with impl.sim.arena-hash)", want.tick));
        }
        if with_components {
            let mut touched = Vec::new();
            advance(&want_components, &mut wi, want.tick, &mut want_now, &mut touched);
            advance(&got_components, &mut gi, want.tick, &mut got_now, &mut touched);
            for n in touched {
                if want_now.get(&n) == got_now.get(&n) {
                    bad.remove(&n);
                } else {
                    bad.insert(n);
                }
            }
        }
        let field = if got.gameplay != want.gameplay {
            Some(("gameplay", want.gameplay.clone(), got.gameplay.clone()))
        } else if want.arena.is_some() && got.arena != want.arena {
            Some(("arena", want.arena.clone().unwrap_or_default(), got.arena.clone().unwrap_or_default()))
        } else if !bad.is_empty() {
            Some(("components", format!("{} differing", bad.len()), String::new()))
        } else {
            None
        };
        if let Some((field, w, g)) = field {
            let components = bad
                .iter()
                .map(|n| Difference { component: n.clone(), a: want_now.get(n).cloned(), b: got_now.get(n).cloned() })
                .collect();
            return Ok(Verdict::Differs { tick: want.tick, field, golden: w, got: g, components });
        }
    }
    Ok(Verdict::Match { ticks: want_rows.len(), components: with_components })
}

/// The file's text: one row per line.
pub fn to_text(golden: &Golden) -> Result<String, String> {
    serde_json::to_string_pretty(golden).map(|mut s| {
        s.push('\n');
        s
    }).map_err(|e| e.to_string())
}

pub fn from_text(text: &str) -> Result<Golden, String> {
    serde_json::from_str(text).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::StateComponents;
    use crate::metrics::{End, Finish, Tally};

    fn report(hashes: &[(u32, &str)], comps: &[(u32, &[(&str, &str)])]) -> Report {
        let mut r = Tally::new().report(Finish::bare(End::TickLimit));
        r.ticks = hashes.len() as u64;
        r.match_ = serde_json::json!({"map": "midship", "seed": 3});
        r.state_hashes_v1 = hashes
            .iter()
            .map(|(t, g)| TickHash { tick: *t, gameplay: (*g).into(), arena: Some(format!("a{g}")) })
            .collect();
        r.state_components_v1 = Some(StateComponents {
            ticks: comps
                .iter()
                .map(|(t, c)| ComponentTick { tick: *t, changed: c.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() })
                .collect(),
            ..Default::default()
        });
        r
    }

    fn base() -> Report {
        report(
            &[(1, "g1"), (2, "g2"), (3, "g3")],
            &[(1, &[("p0.pos", "1,2"), ("rng", "x")]), (2, &[("p0.pos", "1,3")]), (3, &[("rng", "y")])],
        )
    }

    #[test]
    fn identical_report_matches_and_text_round_trips() {
        let g = pin(&base(), "fx", BTreeMap::new(), true).unwrap();
        let g = from_text(&to_text(&g).unwrap()).unwrap();
        assert_eq!(check(&g, &base()), Verdict::Match { ticks: 3, components: true });
    }

    #[test]
    fn names_first_tick_and_component() {
        let g = pin(&base(), "fx", BTreeMap::new(), true).unwrap();
        let mut r = report(
            &[(1, "g1"), (2, "g2"), (3, "gX")],
            &[(1, &[("p0.pos", "1,2"), ("rng", "x")]), (2, &[("p0.pos", "1,3")]), (3, &[("rng", "z")])],
        );
        let Verdict::Differs { tick, field, components, .. } = check(&g, &r) else { panic!() };
        assert_eq!((tick, field), (3, "gameplay"));
        assert_eq!(components.len(), 1);
        assert_eq!(components[0].component, "rng");
        // a component change under equal hashes still fails
        r.state_hashes_v1[2].gameplay = "g3".into();
        r.state_hashes_v1[2].arena = Some("ag3".into());
        let Verdict::Differs { tick, field, .. } = check(&g, &r) else { panic!() };
        assert_eq!((tick, field), (3, "components"));
    }

    #[test]
    fn arena_difference_is_named() {
        let g = pin(&base(), "fx", BTreeMap::new(), true).unwrap();
        let mut r = base();
        r.state_hashes_v1[1].arena = Some("zz".into());
        let Verdict::Differs { tick, field, .. } = check(&g, &r) else { panic!() };
        assert_eq!((tick, field), (2, "arena"));
    }

    #[test]
    fn incomplete_is_never_a_pass() {
        let g = pin(&base(), "fx", BTreeMap::new(), true).unwrap();
        let mut short = base();
        short.state_hashes_v1.pop();
        short.ticks = 2;
        assert!(matches!(check(&g, &short), Verdict::Incomplete(_)));
        let mut other = base();
        other.match_ = serde_json::json!({"map": "lockout", "seed": 3});
        assert!(matches!(check(&g, &other), Verdict::Incomplete(_)));
        let mut cut = base();
        cut.state_components_v1.as_mut().unwrap().truncated_after = Some(2);
        assert!(matches!(check(&g, &cut), Verdict::Incomplete(_)));
        let mut none = base();
        none.state_components_v1 = None;
        assert!(matches!(check(&g, &none), Verdict::Incomplete(_)));
        let mut noarena = base();
        noarena.state_hashes_v1[0].arena = None;
        assert!(matches!(check(&g, &noarena), Verdict::Incomplete(_)));
    }

    #[test]
    fn pin_refuses_weak_reports() {
        let mut none = base();
        none.state_components_v1 = None;
        assert!(pin(&none, "fx", BTreeMap::new(), true).is_err());
        assert!(pin(&none, "fx", BTreeMap::new(), false).is_ok());
        let mut cut = base();
        cut.state_components_v1.as_mut().unwrap().truncated_after = Some(2);
        assert!(pin(&cut, "fx", BTreeMap::new(), true).is_err());
        let mut empty = base();
        empty.state_hashes_v1.clear();
        assert!(pin(&empty, "fx", BTreeMap::new(), false).is_err());
    }
}
