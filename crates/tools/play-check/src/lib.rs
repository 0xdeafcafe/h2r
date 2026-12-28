//! Unattended level checks over a game agent connection.
//! The caller owns the game process, wall clock budgets and report storage.

mod campaign;
mod checks;
mod items;
mod terrain;
mod vehicles;
mod verdict;

pub use verdict::tally;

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

/// One recorded position in a movement probe. Tick gaps stay gaps in a
/// comparison and a vehicle that only records endpoints supplies two dots.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionSample {
    pub tick: u64,
    pub position: [f64; 3],
    pub speed: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CheckResult {
    pub id: String,
    pub group: Group,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<Status>,
    pub message: String,
    pub position: Option<[f64; 3]>,
    pub thing: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    pub tick: Option<u64>,
    #[serde(default)]
    pub log: Vec<String>,
    #[serde(default)]
    pub picture: bool,
    /// Pictures kept with the report, by their path in its folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pictures: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_physics: Option<Game>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_by: Option<Game>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_tick: Option<u64>,
    #[serde(default)]
    pub numbers: BTreeMap<String, f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub motion: Vec<MotionSample>,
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
            previous: None,
            message: message.into(),
            position: None,
            thing: None,
            subject: None,
            tick: None,
            log: Vec::new(),
            picture: false,
            pictures: Vec::new(),
            expected: None,
            requested_physics: None,
            moved_by: None,
            moved_tick: None,
            numbers: BTreeMap::new(),
            motion: Vec::new(),
        }
    }

    /// A saved route point or stopping place that can be shown on the level.
    pub fn is_campaign_place(&self) -> bool {
        self.group == Group::Campaign && ["campaign.trigger.", "campaign.stuck.", "campaign.crash."]
            .iter().any(|prefix| self.id.starts_with(prefix))
    }

    pub fn is_cutscene(&self) -> bool {
        self.group == Group::Campaign && ["campaign.scene.", "campaign.cutscene.", "campaign.cinematic."]
            .iter().any(|prefix| self.id.starts_with(prefix))
    }

    pub(crate) fn expecting(mut self, description: impl Into<String>) -> Self {
        self.expected = Some(description.into());
        self
    }

    pub(crate) fn with_motion(mut self, samples: impl IntoIterator<Item = MotionSample>) -> Self {
        self.motion = samples.into_iter().collect();
        self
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
    #[serde(default)]
    pub checks: Vec<CheckResult>,
    #[serde(default)]
    pub changes: Vec<Change>,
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
    pub fn record(&mut self, mut check: CheckResult, previous: &BTreeMap<String, Status>) {
        use ChangeStatus::*;
        use Status::*;
        check.previous = previous.get(&check.id).copied();
        let changed = match (check.previous.as_ref(), check.status) {
            (Some(Passed), Failed) => Some(NewlyBroken),
            (Some(Failed), Passed) => Some(NewlyMended),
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

    /// Save the last reported observation for each check. A narrow or
    /// interrupted run leaves checks it did not report available.
    pub fn record_latest(&mut self, check: &CheckResult, change: Option<&Change>) {
        if let Some(old) = self.checks.iter_mut().find(|old| old.id == check.id) {
            *old = check.clone();
        } else {
            self.checks.push(check.clone());
        }
        self.changes.retain(|old| old.id != check.id);
        self.changes.extend(change.cloned());
    }

    pub fn remember(&self, previous: &mut BTreeMap<String, Status>) {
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
    pub current_level: Option<Level>,
    #[serde(default)]
    pub levels: Vec<LevelReport>,
    pub error: Option<String>,
}

impl RunReport {
    pub fn new(total_levels: usize) -> Self {
        Self {
            runner_pid: None,
            state: RunState::Running,
            total_levels,
            finished_at_ms: None,
            elapsed_ms: None,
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
