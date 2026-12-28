//! What of h2studio's work is a long job, and how each one ended.

use super::{End, Kind, Runs};
use crate::app::App;
use crate::app::activity::{Amount, ON_DEVICE, Task};
use crate::app::jobs::{BAKE_LIGHTMAPS, INSTALL_CONTENT};
use crate::app::rebuild;
use crate::device_build;

/// The kinds there are here, as the settings list them.
pub(crate) const KINDS: &[Kind] = &Kind::ALL;

/// The kind of job `key` of the Jobs catalogue. None for one that says what it
/// found and makes nothing.
pub(super) fn job_kind(key: &str) -> Option<Kind> {
    Some(match key {
        BAKE_LIGHTMAPS => Kind::Bake,
        INSTALL_CONTENT | "import-bitmap" | "import-model" | "import-sound" | "import-tags" | "open-geometry" | "convert-halo1" => Kind::Import,
        "build-level" | "build-project" | "build-package" | "build-image" => Kind::Build,
        "extract-disc" => Kind::Export,
        _ => return None,
    })
}

/// The kind of the piece of work `key` of [`App::activity`].
fn task_kind(app: &App, key: &str) -> Option<Kind> {
    if let Some(id) = job(key) {
        return app.jobs.key_of(id).and_then(job_kind);
    }
    if key.starts_with("import:") {
        return Some(Kind::Import);
    }
    if key.starts_with(ON_DEVICE) {
        return Some(Kind::Build);
    }
    Some(match key {
        "building" | "rebuild" | "device" => Kind::Build,
        "extract" => Kind::Export,
        "share" => Kind::Share,
        "disc" | "index" | "palettes" => Kind::Read,
        _ => return None,
    })
}

fn job(key: &str) -> Option<u64> {
    key.strip_prefix("job:")?.parse().ok()
}

fn voice(key: &str) -> Option<u64> {
    key.strip_prefix("voice:")?.parse().ok()
}

const LINES: &str = "voice-lines";

fn ended(well: bool) -> Option<End> {
    Some(if well { End::Done } else { End::Failed })
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(super) fn long_jobs(&self) -> Vec<Runs> {
        let mut out: Vec<Runs> = Vec::new();
        for task in self.activity() {
            if let Some(kind) = task_kind(self, &task.key) {
                out.push(Runs { share: task.amount.share(), key: task.key, kind });
            }
        }
        if let Some((id, share)) = self.voices.long_job() {
            out.push(Runs { key: format!("voice:{id}"), kind: Kind::Voice, share });
        }
        if self.voices.batch.active() {
            out.push(Runs { key: LINES.into(), kind: Kind::Voice, share: None });
        }
        out
    }

    /// How the job `key` ended. None when it was stopped, or nothing says.
    pub(super) fn long_job_end(&self, key: &str) -> Option<End> {
        if let Some(id) = job(key) {
            return ended(self.jobs.went(id)?);
        }
        if let Some(id) = voice(key) {
            return ended(self.voices.went(id)?);
        }
        if let Some(id) = key.strip_prefix("import:") {
            let last = self.campaign_evolved_import_latest().filter(|j| j["id"].as_u64().is_some_and(|n| n.to_string() == id))?;
            return ended(last["status"] == "done");
        }
        if let Some(id) = key.strip_prefix(ON_DEVICE) {
            let board = &self.devices.board;
            let failed = board.run(id).is_some_and(|r| r.failed());
            return (failed || board.live(id).is_some()).then_some(if failed { End::Failed } else { End::Done });
        }
        match key {
            LINES => ended(self.voices.batch.counts().failed == 0),
            "building" => ended(self.building.problem().is_none()),
            "share" => ended(self.shared_well()?),
            "extract" => ended(self.extract.last.iter().all(|row| row.error.is_none())),
            "disc" => ended(self.workspace.extracted_well()?),
            "index" => match self.index_status()["state"].as_str()? {
                "ready" => Some(End::Done),
                "failed" => Some(End::Failed),
                _ => None,
            },
            "palettes" => ended(self.palettes.read_well()),
            "rebuild" => match self.rebuild.last()?.end {
                rebuild::End::Done => Some(End::Done),
                rebuild::End::BuildFailed | rebuild::End::StartFailed => Some(End::Failed),
                rebuild::End::Cancelled => None,
            },
            "device" => match self.device_build.state {
                device_build::State::Succeeded => Some(End::Done),
                device_build::State::Failed => Some(End::Failed),
                _ => None,
            },
            _ => None,
        }
    }

    /// Goes to where an ended job shows itself.
    pub(super) fn show_long_job(&mut self, key: &str, kind: Kind) {
        if kind == Kind::Voice {
            let whose = voice(key).and_then(|id| self.voices.job_of(id)).or_else(|| self.voices.doc.clone());
            let page = whose.map_or_else(|| "voice".to_owned(), |v| format!("voice:{v}"));
            if let Err(why) = self.open_page(&page) {
                self.error(why);
            }
            return;
        }
        let task = Task { key: key.to_owned(), name: String::new(), step: String::new(), amount: Amount::Unknown, job: job(key), cancel: None };
        self.show_work(&task);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::jobs::CATALOG;

    #[test]
    fn every_job_that_makes_something_is_of_a_kind() {
        let none: Vec<&str> = CATALOG.iter().map(|j| j.key).filter(|key| job_kind(key).is_none()).collect();
        let quick = ["collision-from-render", "split-lighting", "read-strings", "check-package", "check-level", "h2-help"];
        for key in none {
            assert!(quick.contains(&key), "{key}: give it a kind, or list it with the ones nobody waits for");
        }
    }

    #[test]
    fn a_job_that_failed_says_so_and_one_nobody_knows_says_nothing() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(root.path().join("data"));
        app.jobs.set_program(root.path().join("absent-h2"));
        let id = app.start_job("build-image", &serde_json::json!({"source": "disc.iso"})).unwrap();
        let key = format!("job:{id}");
        assert_eq!(task_kind(&app, &key), Some(Kind::Build));
        assert_eq!(app.long_job_end(&key), Some(End::Failed));
        for key in ["job:99", "share", "open", "voice:7"] {
            assert_eq!(app.long_job_end(key), None, "{key}");
        }
    }
}
