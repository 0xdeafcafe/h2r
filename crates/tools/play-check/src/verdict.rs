//! How individual observations establish the playability of a level.

use crate::{CheckResult, Group, Kind, LevelReport, Status};

/// Passed, failed and unmeasured observations in a group.
pub fn tally<'a>(checks: impl Iterator<Item = &'a CheckResult>) -> (usize, usize, usize) {
    checks.fold((0, 0, 0), |(passed, failed, unmeasured), check| match check.status {
        Status::Passed => (passed + 1, failed, unmeasured),
        Status::Failed => (passed, failed + 1, unmeasured),
        Status::NotRun => (passed, failed, unmeasured + 1),
    })
}

impl LevelReport {
    pub fn playable(&self) -> Status {
        let native = |group| self.checks.iter().filter(move |check| {
            check.group == group && check.requested_physics.is_none_or(|game| game == self.level.game)
        });
        let (opened, failed, _) = tally(native(Group::Opens));
        if failed > 0 {
            return Status::Failed;
        }
        match self.level.kind {
            Some(Kind::Campaign) => {
                if native(Group::Campaign).any(|check| check.status == Status::Failed) {
                    return Status::Failed;
                }
                native(Group::Campaign).find(|check| check.id == "campaign.end").map_or(Status::NotRun, |check| check.status)
            }
            Some(Kind::Multiplayer) => {
                let coverage = [Group::Spawns, Group::Walk, Group::Matches].map(|group| tally(native(group)));
                if coverage.iter().any(|(_, failed, _)| *failed != 0) {
                    Status::Failed
                } else if opened > 0 && coverage.iter().all(|(passed, _, unmeasured)| *passed > 0 && *unmeasured == 0) {
                    Status::Passed
                } else {
                    Status::NotRun
                }
            }
            None => Status::NotRun,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Game, Level};

    fn room(kind: Kind) -> LevelReport {
        LevelReport::new(Level {
            game: Game::Halo1, name: "test".into(), load_name: "halo1/test".into(), kind: Some(kind),
        })
    }

    #[test]
    fn opening_alone_does_not_make_a_playable_level() {
        for kind in [Kind::Multiplayer, Kind::Campaign] {
            let mut report = room(kind);
            report.checks.push(CheckResult::new(Group::Opens, "opens", Status::Passed, ""));
            assert_eq!(report.playable(), Status::NotRun);
        }
    }

    #[test]
    fn the_multiplayer_verdict_uses_the_levels_own_mover() {
        let mut report = room(Kind::Multiplayer);
        for group in [Group::Opens, Group::Spawns, Group::Walk, Group::Matches] {
            report.checks.push(CheckResult::new(group, group.name(), Status::Passed, ""));
        }
        let mut other = CheckResult::new(Group::Walk, "physics.halo2.walk", Status::Failed, "");
        other.requested_physics = Some(Game::Halo2);
        report.checks.push(other);
        assert_eq!(report.playable(), Status::Passed);
        report.checks[3].status = Status::NotRun;
        assert_eq!(report.playable(), Status::NotRun);
    }

    #[test]
    fn campaign_needs_a_verdict_to_the_end() {
        let mut report = room(Kind::Campaign);
        report.checks.push(CheckResult::new(Group::Campaign, "campaign.end", Status::NotRun, ""));
        assert_eq!(report.playable(), Status::NotRun);
        report.checks[0].status = Status::Passed;
        assert_eq!(report.playable(), Status::Passed);
        report.checks.push(CheckResult::new(Group::Campaign, "campaign.scene.intro", Status::Failed, ""));
        assert_eq!(report.playable(), Status::Failed);
    }

    #[test]
    fn a_completed_campaign_retires_a_stopping_place_it_passed() {
        use crate::ChangeStatus;
        let mut latest = room(Kind::Campaign);
        let stuck = "campaign.stuck.bridge";
        latest.checks.push(CheckResult::new(Group::Campaign, stuck, Status::Failed, ""));
        let mut baseline = std::collections::BTreeMap::new();
        latest.remember(&mut baseline);
        let mut run = room(Kind::Campaign);
        run.settle(&mut latest, &baseline);
        assert_eq!(latest.playable(), Status::Failed);

        let end = CheckResult::new(Group::Campaign, "campaign.end", Status::Passed, "").number("finished", 1.0);
        run.record(end.clone(), &baseline);
        latest.record_latest(&end, None);
        run.settle(&mut latest, &baseline);
        run.remember(&mut baseline);

        assert_eq!(latest.playable(), Status::Passed);
        assert!(!baseline.contains_key(stuck));
        assert_eq!(latest.changes[0].status, ChangeStatus::NewlyMended);
        assert_eq!(latest.changes[0].id, stuck);
        assert_eq!(latest.changes, run.changes);
    }
}
