//! A quick review of the open level before a match batch. The game stays
//! untouched. See docs/apps/studio/playtest.md, "Map Review".
mod geometry;
mod light;

use super::{App, bot_nav::BotNavState, playtest_static::Kind};
use scenario_edit::BlockKind;
use serde_json::{Value, json};
use std::thread::JoinHandle;

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub kind: &'static str,
    pub message: String,
    pub at: Option<[f32; 3]>,
    pub severity: &'static str,
}

impl Finding {
    fn warning(kind: &'static str, message: String, at: Option<[f32; 3]>) -> Self {
        Self {
            kind,
            message,
            at: at.filter(|p| p.iter().all(|v| v.is_finite())),
            severity: "warning",
        }
    }

    fn error(kind: &'static str, message: String, at: Option<[f32; 3]>) -> Self {
        Self {
            severity: "error",
            ..Self::warning(kind, message, at)
        }
    }
}

#[derive(Default)]
pub struct Report {
    pub findings: Vec<Finding>,
    pub skipped: Vec<String>,
    pub starts: usize,
}

impl Report {
    pub fn counts(&self) -> (usize, usize) {
        let errors = self.findings.iter().filter(|f| f.severity == "error").count();
        (errors, self.findings.len() - errors)
    }

    fn collect(&mut self, name: &str, result: Result<Vec<Finding>, String>) {
        match result {
            Ok(rows) => self.findings.extend(rows),
            Err(why) => self.skipped.push(format!("{name}: {why}")),
        }
    }
}

#[derive(PartialEq, Eq)]
struct Revision {
    world: u64,
    placements: u64,
    tags: u64,
    geometry: u64,
    collision: u64,
}

impl Revision {
    fn of(app: &App) -> Self {
        Self {
            world: app.session.world_rev(),
            placements: app.session.placement_rev(),
            tags: app.tags.rev(),
            geometry: app.modeling.session.rev(),
            collision: app.modeling.level_collision_rev,
        }
    }
}

#[derive(Default)]
pub struct Review {
    pub open: bool,
    pub report: Option<Report>,
    pub selected: Option<usize>,
    revision: Option<Revision>,
    job: Option<JoinHandle<Report>>,
}

impl Review {
    pub fn running(&self) -> bool {
        self.job.is_some()
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub fn review_stale(&self) -> bool {
        self.map_review
            .revision
            .as_ref()
            .is_some_and(|key| *key != Revision::of(self))
    }

    pub fn review_map(&mut self) -> Result<(), String> {
        if self.map_review.running() {
            return Err("A map review is already running".into());
        }
        let scenario = self.session.scenario().ok_or("Open a scenario to review it")?;
        let block = BlockKind::StartingLocations;
        let mut starts = Vec::new();
        let mut report = Report::default();
        for i in 0..scenario.block(block).len() {
            match scenario.get(block, i, "position").ok().and_then(|v| v.as_vec3()) {
                Some(at) => starts.push((i, at)),
                None => report.findings.push(Finding::error(
                    "spawn_unread",
                    format!("Cannot read start {i}"),
                    None,
                )),
            }
        }
        report.starts = starts.len();
        if starts.is_empty() {
            report.findings.push(Finding::warning(
                "no_starts",
                "No player starts to check".into(),
                None,
            ));
        }
        if let Some(why) = self.geometry_save_refusal() {
            report.findings.push(Finding::error("geometry_save", why, None));
        }
        if self.modeling.session.has_changes() || !self.modeling.session.collision_boxes().is_empty() {
            report
                .skipped
                .push("Unsaved geometry. Collision and light samples use the loaded BSP.".into());
        }
        let geometry = geometry::capture(&self.session);
        let source = self.session.source().cloned();
        self.want_bot_nav();
        let job = std::thread::Builder::new()
            .name("Map Review".into())
            .spawn(move || {
                report.collect("Geometry", geometry.map(|check| check(&starts)));
                let lighting = source
                    .as_ref()
                    .ok_or_else(|| "No map source".to_owned())
                    .and_then(|source| light::scan(source, &starts));
                report.collect("Lighting", lighting);
                report
            })
            .map_err(|e| e.to_string())?;
        self.map_review = Review {
            revision: Some(Revision::of(self)),
            job: Some(job),
            open: self.map_review.open,
            ..Default::default()
        };
        Ok(())
    }

    /// Wait only for an explicit agent request. A superseded scan cannot
    /// navigate a replacement level or mix rows from different revisions.
    pub fn poll_map_review(&mut self, wait: bool) -> Result<(), String> {
        let Some(job) = &self.map_review.job else {
            return Ok(());
        };
        if !wait && !job.is_finished() {
            return Ok(());
        }
        if self.review_stale() {
            self.map_review.job = None;
            return Ok(());
        }
        if !wait {
            self.poll_bot_nav();
            if self.bot_nav_state() == BotNavState::Loading {
                return Ok(());
            }
        }
        let job = self.map_review.job.take().expect("job checked above");
        let mut result = job
            .join()
            .map_err(|_| "The map review worker stopped. Run the review again.")?;
        match self.playtest_static(wait) {
            Some(Ok(nav)) => {
                for problem in nav.problems {
                    if problem.kind == Kind::NoMesh {
                        result.skipped.push(format!("Navigation: {}", problem.plain));
                    } else {
                        result.findings.push(Finding::warning(
                            problem.kind.name(),
                            problem.plain,
                            problem.at,
                        ));
                    }
                }
            }
            Some(Err(reason)) => result.skipped.push(format!("Navigation: {reason}")),
            None => result.skipped.push("Navigation requires a loaded level".into()),
        }
        result.findings.sort_by_key(|row| row.severity != "error");
        self.map_review.report = Some(result);
        Ok(())
    }

    pub fn review_go(&mut self, index: usize) -> Result<(), String> {
        if self.review_stale() {
            return Err("Run Map Review again after editing the level".into());
        }
        let at = self
            .map_review
            .report
            .as_ref()
            .and_then(|r| r.findings.get(index))
            .and_then(|f| f.at)
            .ok_or("This finding has no location")?;
        let camera = crate::camera::frame_sphere(self.session.camera(), at, 1.8);
        *self.session.camera_mut() = camera;
        self.map_review.selected = Some(index);
        Ok(())
    }

    pub fn map_review_json(&self) -> Value {
        let state = &self.map_review;
        let stale = self.review_stale();
        let mut result = json!({"map":self.session.map_name(),"busy":state.running(),"stale":stale,
            "selected":state.selected, "show":state.open, "source":"loaded BSP and current starting locations"});
        if let Some(report) = &state.report
            && !stale
        {
            let (errors, warnings) = report.counts();
            result["counts"] = json!({"errors":errors,"warnings":warnings,"starts":report.starts});
            result["skipped"] = json!(report.skipped);
            result["findings"] = Value::Array(
                report
                    .findings
                    .iter()
                    .map(|f| {
                        json!({
                            "kind":f.kind, "message":f.message, "at":f.at, "severity":f.severity
                        })
                    })
                    .collect(),
            );
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incomplete_and_unlocatable_findings_stay_distinct() {
        let mut r = Report::default();
        r.collect("Lighting", Err("No samples".into()));
        r.collect(
            "Geometry",
            Ok(vec![
                Finding::warning("wall", "wall".into(), Some([0.; 3])),
                Finding::error("start", "invalid".into(), Some([f32::NAN; 3])),
            ]),
        );
        assert_eq!(r.counts(), (1, 1));
        assert_eq!(r.skipped, ["Lighting: No samples"]);
        assert!(r.findings[1].at.is_none());
    }
}
