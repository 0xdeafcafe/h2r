//! A private stand-in for the isolated tour and native proof walks.

use play_check::{Change, ChangeStatus, CheckResult, Game, Group, Kind, Level, LevelReport, MotionSample, RunReport, RunState, Status};

use super::{App, Spec};

pub(super) struct Fixture {
    _dir: tempfile::TempDir,
    pub(super) levels: Vec<LevelReport>,
}

impl Fixture {
    pub(super) fn start(&self, spec: &Spec) -> Result<RunReport, String> {
        let levels: Vec<_> = self.levels.iter().map(|row| &row.level).filter(|level| {
            spec.game.as_deref().is_none_or(|game| level.game.name() == game)
                && spec.level.as_deref().is_none_or(|name| level.name.eq_ignore_ascii_case(name))
                && (spec.levels.is_empty() || spec.levels.contains(&level.load_name))
        }).collect();
        let Some(first) = levels.first() else {
            return Err("The stand-in report has no levels in this selection.".into());
        };
        let mut run = RunReport::new(levels.len());
        run.current_level = Some((*first).clone());
        Ok(run)
    }
}

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn play_check_stand_in(&mut self, on: bool) -> Result<(), String> {
        if self.play_check.fixture.is_none() && self.play_check.running() {
            return Err("Stop the real play check first.".into());
        }
        if !on {
            if self.play_check.fixture.take().is_some() {
                let out = self.play_check_dir();
                self.play_check.set_out(out);
            }
            return Ok(());
        }
        let dir = tempfile::tempdir().map_err(|why| why.to_string())?;
        let root = dir.path();
        let levels = sample();
        // A small colour card exercises the picture path without using disc
        // imagery or looking like a real cutscene frame.
        let file = std::fs::File::create(root.join("opening-shot.png")).map_err(|why| why.to_string())?;
        let mut encoder = png::Encoder::new(file, 3, 1);
        encoder.set_color(png::ColorType::Rgb);
        let mut png = encoder.write_header().map_err(|why| why.to_string())?;
        png.write_image_data(&[28, 54, 74, 67, 96, 116, 113, 141, 159]).map_err(|why| why.to_string())?;
        drop(png);
        for row in &levels {
            let at = root.join("levels").join(row.level.game.name()).join(format!("{}.json", row.level.name));
            let bytes = serde_json::to_vec(row).map_err(|why| why.to_string())?;
            content::store::write_atomic(&at, &bytes).map_err(|why| why.to_string())?;
        }
        self.play_check.set_out(root.to_owned());
        let mut report = RunReport::new(levels.len());
        report.state = RunState::Done;
        report.levels = levels.clone();
        self.play_check.report = Some(report);
        self.play_check.fixture = Some(Fixture { _dir: dir, levels });
        self.poll_play_check_catalogue();
        Ok(())
    }
}

fn sample() -> Vec<LevelReport> {
    let level = |game: Game, name: &str, kind| LevelReport::new(Level {
        game, name: name.into(), load_name: format!("{}/{name}", game.name()), kind: Some(kind),
    });
    let row = |group, id: &str, status, message: &str| CheckResult::new(group, id, status, message);
    let opens = || row(Group::Opens, "opens", Status::Passed, "The level entered gameplay.");
    let mut gulch = level(Game::Halo1, "bloodgulch", Kind::Multiplayer);
    gulch.checks.push(opens());
    gulch.checks.push(row(Group::Spawns, "spawns.0", Status::Passed, "Spawned on the level."));
    gulch.checks.push(row(Group::Matches, "matches.slayer", Status::Passed, "Slayer started."));
    for game in Game::ALL {
        let mut walk = row(Group::Walk, &format!("physics.{}.walk.forward", game.name()), Status::Passed, "The player moved forward.");
        walk.requested_physics = Some(game);
        walk.moved_by = Some(game);
        walk.numbers.insert("distance".into(), 5.2);
        walk.motion = (0..15).map(|tick| MotionSample {
            tick,
            position: [tick as f64 * 0.35, 2.0, 3.0],
            speed: Some(tick as f64 * 0.15),
        }).collect();
        gulch.checks.push(walk);
        let mut drive = row(Group::Vehicles, &format!("physics.{}.vehicles.vehicles:0.drive.turn", game.name()),
            Status::Failed, "The Warthog turned less than the trial requires.");
        drive.thing = Some("vehicles:0".into());
        drive.subject = Some("Warthog".into());
        drive.requested_physics = Some(game);
        drive.moved_by = Some(game);
        drive.position = Some([12.0, -6.0, 3.0]);
        drive.expected = Some("Turn at least 4 degrees.".into());
        drive.numbers.insert("turn_degrees".into(), if game == Game::Halo1 { 3.5 } else { 2.75 });
        gulch.checks.push(drive);
    }

    let mut chill = level(Game::Halo1, "chillout", Kind::Multiplayer);
    chill.checks.push(opens());
    let mut spawn = row(Group::Spawns, "spawns.2", Status::Failed, "A player start is in a wall.");
    spawn.position = Some([1.0, 4.0, 9.0]);
    spawn.expected = Some("A start with room for the player.".into());
    chill.changes.push(Change { id: spawn.id.clone(), status: ChangeStatus::NewlyBroken });
    chill.checks.push(spawn);

    let mut mission = level(Game::Halo1, "a30", Kind::Campaign);
    let mut route = row(Group::Campaign, "campaign.route", Status::Failed, "Reached one of three script triggers.");
    route.numbers.insert("reached".into(), 1.0);
    route.numbers.insert("triggers".into(), 3.0);
    mission.checks.push(opens());
    mission.checks.push(row(Group::Campaign, "campaign.control", Status::Passed, "Reached gameplay."));
    for (n, name, status) in [
        (0, "Crash site", Status::Passed), (1, "Rubble", Status::Failed),
        (2, "Pick-up", Status::NotRun),
    ] {
        let mut trigger = row(Group::Campaign, &format!("campaign.trigger.{n}"), status, &format!(
            "{} {name}, used by mission_route.", if n == 0 { "Reached" } else { "Stopped at" },
        ));
        if n == 2 { trigger.message = "Pick-up was not reached.".into(); }
        trigger.position = Some([0.0, (n * 25) as f64, 4.0]);
        mission.checks.push(trigger);
    }
    mission.checks.push(route);
    let mut opening = row(Group::Campaign, "campaign.cutscene.opening", Status::Passed, "The opening ended.");
    opening.pictures.push("opening-shot.png".into());
    mission.checks.push(opening);

    let mut valhalla = level(Game::Halo3, "riverworld", Kind::Multiplayer);
    valhalla.checks.push(opens());
    let mut lockout = level(Game::Halo2, "lockout", Kind::Multiplayer);
    lockout.checks.push(opens());
    vec![gulch, chill, mission, valhalla, lockout]
}
