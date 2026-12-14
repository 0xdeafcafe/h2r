//! A run's state, the commands that change it, and the app's [`Handle`]
//! (idle until the loop slice runs one).

use serde::{Deserialize, Serialize};

use super::actions::{Action, Source};
use super::trace::Feel;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Idle,
    Watching,
    Running,
    Stopping,
}

/// What `director.status` reports of the run itself.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub state: State,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
}

/// What the API asks of a run.
#[derive(Clone, Debug, PartialEq)]
pub enum Cmd {
    Start {
        source: Source,
        plan: Option<String>,
        usd_cap: f32,
        cadence_s: u16,
        dry_run: bool,
    },
    Stop,
    Act {
        actions: Vec<Action>,
        why: Option<String>,
    },
    Rate {
        run: Option<String>,
        good: bool,
        feel: Option<Feel>,
        note: Option<String>,
    },
}

/// The app's hold on the Director: idle until a run starts.
#[derive(Debug, Default)]
pub struct Handle {
    snapshot: Snapshot,
}

impl Handle {
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
}
