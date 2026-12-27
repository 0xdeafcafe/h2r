//! What of the page's work is a long job, and how each one ended. A tab that
//! is hidden draws nothing, and what the page does itself waits with it: these
//! notices are for a window that is in view behind another.

use super::{End, Kind, Runs};
use crate::app::App;
use crate::app::every_map::Stage;
use crate::app::shell::LinkPage;

/// The kinds there are here, as the settings list them.
pub(crate) const KINDS: &[Kind] = &[Kind::Build, Kind::Read];

const MAPS: &str = "maps";
const BUILDING: &str = "building";

fn share(done: usize, of: usize) -> Option<f32> {
    (of > 0).then(|| done as f32 / of as f32)
}

impl App {
    pub(super) fn long_jobs(&self) -> Vec<Runs> {
        let mut out = Vec::new();
        if let Stage::Reading { done, of, .. } = &self.every_map.stage {
            out.push(Runs { key: MAPS.into(), kind: Kind::Read, share: share(*done, *of) });
        }
        if let Some(at) = self.building.progress() {
            out.push(Runs { key: BUILDING.into(), kind: Kind::Build, share: share(at.done, at.of) });
        }
        out
    }

    /// How the job `key` ended. None when it was stopped.
    pub(super) fn long_job_end(&self, key: &str) -> Option<End> {
        match (key, &self.every_map.stage) {
            (MAPS, Stage::Read) => Some(End::Done),
            (MAPS, Stage::Failed(_)) => Some(End::Failed),
            (BUILDING, _) if self.building.problem().is_some() => Some(End::Failed),
            (BUILDING, _) => Some(End::Done),
            _ => None,
        }
    }

    /// Goes to where an ended job shows itself.
    pub(super) fn show_long_job(&mut self, key: &str, _kind: Kind) {
        if key == MAPS {
            self.open_tool_page(LinkPage::Home);
        } else if let Err(why) = self.open_page("world") {
            self.error(why);
        }
    }

    /// The page's files are back from the last visit.
    pub(crate) fn notices_came_back(&mut self) {
        self.notices.read_again();
    }
}
