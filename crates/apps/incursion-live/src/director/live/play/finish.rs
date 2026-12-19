//! The run's finish line. After destination 4's encounter is done or
//! skipped, the Director offers one Pelican pickup on the terminal court's
//! checked spot. Boarding it, or reaching its zone, ends the run with a
//! Merit summary.
use super::{GameLink, MAX_INDEX, Run, Sample, Shared, json};
use serde_json::Value;
use std::collections::BTreeMap;

const EXTRACTION: &str = "incursion.extraction";
const EXTRACTION_STATUS: &str = "incursion.extraction.status";
const SUMMARY: &str = "incursion.summary";
// Game ticks per second.
const TICKS: u64 = 30;
// Offers asked again before the zone alone ends the run.
const RETRIES: u32 = 3;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Leg {
    merit: i32,
    objective: bool,
}

/// What the summary reports, gathered from the host's own status replies.
#[derive(Debug, Default)]
pub(super) struct Ledger {
    start: Option<u64>,
    merit: i32,
    legs: BTreeMap<u32, Leg>,
    objectives: u32,
    deaths: u32,
    dead: bool,
    // Extraction offers the host refused so far.
    pub(super) refused: u32,
}

impl Ledger {
    pub(super) fn sample(&mut self, sample: &Sample) {
        self.start.get_or_insert(sample.tick);
        if sample.dead && !self.dead {
            self.deaths += 1;
        }
        self.dead = sample.dead;
    }

    /// A destination counts once it opens, even if the player skips it.
    pub(super) fn visit(&mut self, site: u32) {
        self.legs.entry(site).or_default();
    }

    /// Bank the host's Merit and completions against the physical site.
    /// The host's total carries across encounters and revisits.
    pub(super) fn encounter(&mut self, site: u32, previous: &Value, status: &Value) {
        let leg = self.legs.entry(site).or_default();
        if let Some(total) = status["merit"]["total"].as_i64().and_then(|t| i32::try_from(t).ok())
            && total > self.merit
        {
            leg.merit = leg.merit.saturating_add(total - self.merit);
            self.merit = total;
        }
        if status["objective_complete"] == true && previous["objective_complete"] != true {
            leg.objective = true;
            self.objectives += 1;
        }
    }

    pub(super) fn summary(&self, seed: Option<u32>, tick: u64) -> Value {
        let seconds = tick.saturating_sub(self.start.unwrap_or(tick)) / TICKS;
        let destinations: Vec<_> = self
            .legs
            .iter()
            .filter(|(site, _)| **site > 0)
            .map(|(site, leg)| json!({"index":site, "merit":leg.merit, "objective":leg.objective}))
            .collect();
        json!({"seed":seed, "merit":self.merit, "destinations":destinations,
            "objectives":self.objectives, "deaths":self.deaths, "seconds":seconds})
    }
}

#[derive(Debug)]
pub(super) struct Extraction {
    at: [f32; 3],
    zone: f32,
    // A host without the flight falls back to the checked zone alone.
    host: bool,
    pub(super) done: bool,
}

/// The skip, the bypass or the completion that opens the finish line.
pub(super) fn due(run: &Run, sample: &Sample) -> Option<&'static str> {
    if run.director.is_none() || run.index < MAX_INDEX || run.extraction.is_some() || sample.dead {
        return None;
    }
    if run.encounter["objective_complete"] == true {
        Some("objective_complete")
    } else if run.index > 0 && !run.live() {
        Some("bypass")
    } else if run.place.gate.is_empty() && sample.pos.is_some_and(|p| run.at_exit(p)) {
        Some("court")
    } else {
        None
    }
}

fn inside([x, y, z]: [f32; 3], [a, b, c]: [f32; 3], zone: f32) -> bool {
    (x - a).hypot(y - b) <= zone && (z - c).abs() <= 1.5
}

impl Run {
    /// True once the player has extracted and the summary is out.
    pub(super) fn finish(
        &mut self,
        link: &mut dyn GameLink,
        shared: &Shared,
        seed: Option<u32>,
        sample: &Sample,
    ) -> Result<bool, String> {
        self.ledger.sample(sample);
        if let Some(why) = due(self, sample) {
            self.offer(link, shared, seed, sample.tick, why)?;
            return Ok(false);
        }
        let Some(extraction) = &mut self.extraction else {
            return Ok(false);
        };
        if extraction.done {
            return Ok(true);
        }
        let reached = if extraction.host {
            let status = link.call(EXTRACTION_STATUS, json!({"epoch":self.epoch}))?;
            status["extracted"] == true
        } else {
            !sample.dead && sample.pos.is_some_and(|p| inside(p, extraction.at, extraction.zone))
        };
        if !reached {
            return Ok(false);
        }
        extraction.done = true;
        // The last crew stands down as the run ends, as every earlier one
        // did at the next join. A failed stop is its own trace row.
        if self.native_encounter.is_some() {
            let _ = self.retire(link, shared, None);
        }
        let summary = self.ledger.summary(seed, sample.tick);
        let mut request = summary.clone();
        request["epoch"] = json!(self.epoch);
        let shown = if link.has(SUMMARY) {
            link.call(SUMMARY, request).map_err(|e| json!({"error":e})).unwrap_or_else(|e| e)
        } else {
            json!({"error":"host has no summary screen"})
        };
        self.watch.event(sample.tick, "extracted");
        let mut state = shared.lock().unwrap();
        state.info["summary"] = summary.clone();
        state.record(json!({"kind":"summary","tick":sample.tick,"summary":summary,"shown":shown}));
        Ok(true)
    }

    fn offer(
        &mut self,
        link: &mut dyn GameLink,
        shared: &Shared,
        seed: Option<u32>,
        tick: u64,
        why: &str,
    ) -> Result<(), String> {
        let checked = &self.place.report["checks"]["extraction"];
        let at: [f32; 3] = serde::Deserialize::deserialize(&checked["pickup"])
            .map_err(|_| "the last place has no checked extraction spot")?;
        let zone = checked["zone"].as_f64().ok_or("missing extraction zone")? as f32;
        let dir = if seed.unwrap_or(0) & 8 == 0 { 1 } else { -1 };
        let reply = if link.has(EXTRACTION) {
            link.call(EXTRACTION, json!({"epoch":self.epoch, "at":at, "dir":dir}))
        } else {
            Err(format!("missing {EXTRACTION}"))
        };
        // A refused or lost offer (a pause, a busy tick) is asked again on
        // the next samples. Only then does the zone alone end the run.
        if link.has(EXTRACTION) && reply.is_err() && self.ledger.refused < RETRIES {
            self.ledger.refused += 1;
            shared.lock().unwrap().record(json!({"kind":"extraction_error","tick":tick,
                "error":reply.err(),"attempt":self.ledger.refused}));
            return Ok(());
        }
        let host = reply.as_ref().is_ok_and(|r| r["accepted"] == true);
        self.extraction = Some(Extraction { at, zone, host, done: false });
        self.watch.event(tick, "extraction_offered");
        let mut state = shared.lock().unwrap();
        state.info["extraction"] = json!({"at":at, "zone":zone, "host":host});
        state.record(json!({"kind":"extraction","tick":tick,"index":self.index,
            "site":self.place.report["index"],"why":why,"at":at,"zone":zone,"dir":dir,
            "reply":reply.as_ref().ok(),"error":reply.as_ref().err()}));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ledger_banks_merit_and_completions_per_site_and_counts_each_death_once() {
        let mut ledger = Ledger::default();
        let sample = |tick, dead| Sample { tick, pos: Some([0.; 3]), in_vehicle: false, dead };
        ledger.sample(&sample(100, false));
        for site in 1..=4 {
            ledger.visit(site);
        }
        let status = |total: i64, done: bool| json!({"merit":{"total":total},"objective_complete":done});
        ledger.encounter(1, &status(0, false), &status(0, false));
        ledger.encounter(1, &status(0, false), &status(300, true));
        // A repeated status pays nothing more.
        ledger.encounter(1, &status(300, true), &status(300, true));
        for (tick, dead) in [(200, true), (206, true), (212, false), (300, true), (330, false)] {
            ledger.sample(&sample(tick, dead));
        }
        // Destination 2 skipped. A revisit of 2 later earns on its own site.
        ledger.encounter(3, &status(300, false), &status(775, true));
        ledger.encounter(2, &status(775, false), &status(1075, true));
        let summary = ledger.summary(Some(42), 100 + 30 * 754);
        assert_eq!(
            summary,
            json!({"seed":42,"merit":1075,"objectives":3,"deaths":2,"seconds":754,"destinations":[
                {"index":1,"merit":300,"objective":true},
                {"index":2,"merit":300,"objective":true},
                {"index":3,"merit":475,"objective":true},
                {"index":4,"merit":0,"objective":false},
            ]})
        );
    }


    struct Host {
        calls: Vec<(String, Value)>,
        extracted: bool,
    }

    impl GameLink for Host {
        fn has(&self, _: &str) -> bool {
            true
        }
        fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
            self.calls.push((method.to_owned(), params.clone()));
            Ok(match method {
                EXTRACTION => json!({"accepted":true,"extracted":false}),
                EXTRACTION_STATUS => json!({"accepted":true,"extracted":self.extracted}),
                SUMMARY => json!({"shown":true}),
                _ => panic!("unexpected {method}"),
            })
        }
    }

    fn terminal_run() -> (Run, Shared, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let config = crate::director::live::Config {
            run_id: "finish".into(),
            dir: dir.path().to_owned(),
            neural_seed: Some(42),
            traversal: true,
            native: true,
            ..Default::default()
        };
        let shared = std::sync::Arc::new(std::sync::Mutex::new(
            crate::director::live::State::new(&config).unwrap(),
        ));
        let mut run = Run::new(9, &config).unwrap();
        run.index = MAX_INDEX;
        run.place = crate::director::live::place::build(MAX_INDEX, &Default::default()).unwrap();
        run.encounter = json!({"phase":"active","objective_complete":false});
        (run, shared, dir)
    }

    #[test]
    fn extraction_opens_only_after_destination_four_is_done_skipped_or_bypassed() {
        let (mut run, _shared, _dir) = terminal_run();
        let checked = run.place.report["checks"]["extraction"]["pickup"].clone();
        let at: [f32; 3] = serde::Deserialize::deserialize(&checked).unwrap();
        let entry = run.place.entry;
        let sample = |pos, dead| Sample { tick: 900, pos: Some(pos), in_vehicle: false, dead };
        // Fighting on the approach: not yet.
        assert_eq!(due(&run, &sample(entry, false)), None);
        // Reaching the court skips the encounter.
        assert_eq!(due(&run, &sample(at, false)), Some("court"));
        assert_eq!(due(&run, &sample(at, true)), None);
        run.encounter["phase"] = json!("bypass");
        assert_eq!(due(&run, &sample(entry, false)), Some("bypass"));
        run.encounter = json!({"phase":"active","objective_complete":true});
        assert_eq!(due(&run, &sample(entry, false)), Some("objective_complete"));
        // Destination 3 and a run without the Director never extract.
        run.index = MAX_INDEX - 1;
        assert_eq!(due(&run, &sample(at, false)), None);
        run.index = MAX_INDEX;
        run.director = None;
        assert_eq!(due(&run, &sample(at, false)), None);
    }

    #[test]
    fn boarding_ends_the_run_once_with_the_summary_and_no_more_revisits() {
        let (mut run, shared, _dir) = terminal_run();
        let at: [f32; 3] =
            serde::Deserialize::deserialize(&run.place.report["checks"]["extraction"]["pickup"]).unwrap();
        let mut host = Host { calls: vec![], extracted: false };
        let mut sample = Sample { tick: 300, pos: Some(run.place.entry), in_vehicle: false, dead: false };
        run.ledger.visit(4);
        assert!(!run.finish(&mut host, &shared, Some(42), &sample).unwrap());
        assert!(host.calls.is_empty());
        let done = json!({"phase":"active","objective_complete":true,"merit":{"total":300}});
        run.ledger.encounter(4, &run.encounter, &done);
        run.encounter = done;
        sample.tick = 600;
        assert!(!run.finish(&mut host, &shared, Some(42), &sample).unwrap());
        assert_eq!(host.calls[0], (EXTRACTION.to_owned(), json!({"epoch":9,"at":at,"dir":-1})));
        assert!(run.revisit(42, &sample).is_none());
        sample.tick = 606;
        assert!(!run.finish(&mut host, &shared, Some(42), &sample).unwrap());
        assert_eq!(host.calls.len(), 2);
        host.extracted = true;
        sample.tick = 300 + 30 * 61;
        assert!(run.finish(&mut host, &shared, Some(42), &sample).unwrap());
        let (method, summary) = host.calls.last().unwrap();
        assert_eq!(method, SUMMARY);
        assert_eq!(
            *summary,
            json!({"epoch":9,"seed":42,"merit":300,"objectives":1,"deaths":0,"seconds":61,
                "destinations":[{"index":4,"merit":300,"objective":true}]})
        );
        assert_eq!(shared.lock().unwrap().info["summary"]["merit"], 300);
        // Already finished: no second summary.
        let calls = host.calls.len();
        assert!(run.finish(&mut host, &shared, Some(42), &sample).unwrap());
        assert_eq!(host.calls.len(), calls);
    }

    #[test]
    fn a_host_without_the_flight_ends_the_run_in_the_checked_zone() {
        let (mut run, shared, _dir) = terminal_run();
        struct Old;
        impl GameLink for Old {
            fn has(&self, _: &str) -> bool {
                false
            }
            fn call(&mut self, method: &str, _: Value) -> Result<Value, String> {
                panic!("unexpected {method}")
            }
        }
        let at: [f32; 3] =
            serde::Deserialize::deserialize(&run.place.report["checks"]["extraction"]["pickup"]).unwrap();
        run.encounter["objective_complete"] = json!(true);
        let mut sample = Sample { tick: 60, pos: Some(run.place.entry), in_vehicle: false, dead: false };
        assert!(!run.finish(&mut Old, &shared, None, &sample).unwrap());
        assert!(!run.finish(&mut Old, &shared, None, &sample).unwrap());
        sample.pos = Some([at[0] + 2., at[1], at[2]]);
        assert!(run.finish(&mut Old, &shared, None, &sample).unwrap());
        assert_eq!(shared.lock().unwrap().info["extraction"]["host"], false);
    }
    #[test]
    fn the_fallback_zone_matches_the_host_reach() {
        let at = [1216., 0., 4.];
        assert!(inside([1220., 3., 5.], at, 6.));
        assert!(!inside([1223., 0., 4.], at, 6.));
        assert!(!inside([1216., 0., 6.], at, 6.));
    }
}
