//! Unattended level checks over a game agent connection.
//! The caller owns the game process, wall clock budgets and report storage.

mod campaign;
mod checks;
mod items;
mod page;
mod terrain;
mod vehicles;

pub use page::page;
pub use checks::{Connection, Fault, FaultKind, check_level, log_is_fault};

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Game {
    Halo1,
    #[default]
    Halo2,
    Halo3,
}

impl Game {
    pub const ALL: [Self; 3] = [Self::Halo1, Self::Halo2, Self::Halo3];

    pub fn name(self) -> &'static str {
        match self {
            Self::Halo1 => "halo1",
            Self::Halo2 => "halo2",
            Self::Halo3 => "halo3",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|g| g.name().eq_ignore_ascii_case(name))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Campaign,
    Multiplayer,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Level {
    pub game: Game,
    pub name: String,
    /// Qualified name for the game resolver, independent of shared stems.
    pub load_name: String,
    pub kind: Option<Kind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Opens,
    Faults,
    Spawns,
    Walk,
    Vehicles,
    Weapons,
    Grenades,
    Devices,
    Powerups,
    Matches,
    Campaign,
    Performance,
}

impl Group {
    pub const ALL: [Self; 12] = [
        Self::Opens,
        Self::Faults,
        Self::Spawns,
        Self::Walk,
        Self::Vehicles,
        Self::Weapons,
        Self::Grenades,
        Self::Devices,
        Self::Powerups,
        Self::Matches,
        Self::Performance,
        Self::Campaign,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Opens => "opens",
            Self::Faults => "faults",
            Self::Spawns => "spawns",
            Self::Walk => "walk",
            Self::Vehicles => "vehicles",
            Self::Weapons => "weapons",
            Self::Grenades => "grenades",
            Self::Devices => "devices",
            Self::Powerups => "powerups",
            Self::Matches => "matches",
            Self::Campaign => "campaign",
            Self::Performance => "performance",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|g| g.name() == name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Passed,
    Failed,
    NotRun,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckResult {
    pub id: String,
    pub group: Group,
    pub status: Status,
    pub message: String,
    pub position: Option<[f64; 3]>,
    pub thing: Option<String>,
    pub tick: Option<u64>,
    pub log: Vec<String>,
    pub picture: bool,
    /// Pictures kept with the report, by their path in its folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_physics: Option<Game>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_by: Option<Game>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_tick: Option<u64>,
    pub numbers: BTreeMap<String, f64>,
}

impl CheckResult {
    pub fn new(
        group: Group,
        id: impl Into<String>,
        status: Status,
        message: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            group,
            status,
            message: message.into(),
            position: None,
            thing: None,
            tick: None,
            log: Vec::new(),
            picture: false,
            pictures: Vec::new(),
            requested_physics: None,
            moved_by: None,
            moved_tick: None,
            numbers: BTreeMap::new(),
        }
    }

    pub(crate) fn at(
        mut self,
        tick: Option<u64>,
        position: Option<[f64; 3]>,
        thing: Option<String>,
    ) -> Self {
        self.tick = tick;
        self.position = position;
        self.thing = thing;
        self.picture = self.status == Status::Failed && self.position.is_some();
        self
    }

    pub(crate) fn number(mut self, key: &str, value: f64) -> Self {
        self.numbers.insert(key.to_owned(), value);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeStatus {
    NewlyBroken,
    NewlyMended,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub id: String,
    pub status: ChangeStatus,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LevelReport {
    pub level: Level,
    pub checks: Vec<CheckResult>,
    pub changes: Vec<Change>,
}

/// A row that only shows when something is wrong there.
fn is_place(id: &str) -> bool {
    ["campaign.stuck.", "campaign.crash.", "campaign.script_fault."].iter().any(|p| id.starts_with(p))
}

impl LevelReport {
    pub fn new(level: Level) -> Self {
        Self {
            level,
            checks: Vec::new(),
            changes: Vec::new(),
        }
    }

    /// Compare only checks with a verdict on both runs. A filtered or
    /// interrupted run leaves the last observed verdict alone.
    pub fn record(&mut self, check: CheckResult, previous: &BTreeMap<String, Status>) {
        use ChangeStatus::*;
        use Status::*;
        let changed = match (previous.get(&check.id), check.status) {
            (Some(Passed), Failed) => Some(NewlyBroken),
            (Some(Failed), Passed) => Some(NewlyMended),
            // A place it was never stuck at before, on a level played before.
            (None, Failed) if is_place(&check.id) && !previous.is_empty() => Some(NewlyBroken),
            _ => None,
        };
        if let Some(status) = changed {
            self.changes.push(Change {
                id: check.id.clone(),
                status,
            });
        }
        self.checks.push(check);
    }

    /// The places that failed last time and didn't this time, once the
    /// level was played to its end: they have no row to say so.
    pub fn settle(&mut self, previous: &BTreeMap<String, Status>) {
        let finished = self
            .checks
            .iter()
            .any(|c| c.id == "campaign.end" && c.numbers.get("finished") == Some(&1.0));
        if !finished {
            return;
        }
        for (id, status) in previous {
            if *status == Status::Failed && is_place(id) && self.checks.iter().all(|c| c.id != *id) {
                self.changes.push(Change { id: id.clone(), status: ChangeStatus::NewlyMended });
            }
        }
    }

    pub fn remember(&self, previous: &mut BTreeMap<String, Status>) {
        for change in &self.changes {
            if change.status == ChangeStatus::NewlyMended && is_place(&change.id) {
                previous.remove(&change.id);
            }
        }
        for check in &self.checks {
            if check.status != Status::NotRun {
                previous.insert(check.id.clone(), check.status);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Running,
    Done,
    Stopped,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RunReport {
    #[serde(default)]
    pub runner_pid: Option<u32>,
    pub state: RunState,
    pub total_levels: usize,
    pub current_level: Option<Level>,
    pub levels: Vec<LevelReport>,
    pub error: Option<String>,
}

impl RunReport {
    pub fn new(total_levels: usize) -> Self {
        Self {
            runner_pid: None,
            state: RunState::Running,
            total_levels,
            current_level: None,
            levels: Vec::new(),
            error: None,
        }
    }

    pub fn failures(&self) -> usize {
        self.levels
            .iter()
            .flat_map(|level| &level.checks)
            .filter(|check| check.status == Status::Failed)
            .count()
    }
}

#[cfg(test)]
mod tests;
