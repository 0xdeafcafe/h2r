use serde_json::{Value, json};

use crate::{CheckResult, Game, Group, Kind, Level, MotionSample, Status};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FaultKind {
    Unavailable,
    Unsupported,
    Refused,
    Timeout,
    Disconnected,
    Stopped,
}

#[derive(Clone, Debug)]
pub struct Fault {
    pub kind: FaultKind,
    pub message: String,
}

impl Fault {
    pub fn new(kind: FaultKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub fn terminal(&self) -> bool {
        matches!(
            self.kind,
            FaultKind::Timeout | FaultKind::Disconnected | FaultKind::Stopped
        )
    }

    fn malformed(message: &str) -> Self {
        Self::new(FaultKind::Refused, message)
    }
}

/// A boundary-stamped game connection and its wall clock budgets.
pub trait Connection {
    /// Start a check's time box, within the remaining level time.
    fn begin(&mut self, group: Group);
    fn call(&mut self, method: &str, params: Value) -> Result<Value, Fault>;
    /// Read a bounded tail of the log written since selecting this level.
    fn log_cut(&mut self) -> Vec<String>;
    /// Keep a picture of the game now under `name`. `None` when this run
    /// draws none.
    fn picture(&mut self, _name: &str) -> Option<String> {
        None
    }
    /// Start the game again after it stopped. `false`: it can't.
    fn restart(&mut self) -> bool {
        false
    }
}

pub(crate) struct Checks<'a, E> {
    connection: &'a mut dyn Connection,
    write: &'a mut dyn FnMut(CheckResult) -> Result<(), E>,
    terminal: Option<Fault>,
    pub(crate) tick: Option<u64>,
    pub(crate) physics: Option<Game>,
}

impl<E> Checks<'_, E> {
    pub(crate) fn call(&mut self, method: &str, params: Value) -> Result<Value, Fault> {
        if let Some(fault) = &self.terminal {
            return Err(fault.clone());
        }
        let result = self.connection.call(method, params);
        match &result {
            Ok(reply) => {
                self.tick = reply["at"]["tick"].as_u64().or(self.tick);
            }
            Err(fault) if fault.terminal() => self.terminal = Some(fault.clone()),
            _ => {}
        }
        result
    }

    pub(crate) fn wait_ticks(&mut self, ticks: u64) -> Result<Value, Fault> {
        if ticks == 0 {
            return self.call("session.status", json!({}));
        }
        self.call(
            "session.wait",
            json!({"until":{"ticks":ticks},"timeout_ms":10000}),
        )
    }

    pub(crate) fn picture(&mut self, name: &str) -> Option<String> {
        self.terminal.is_none().then(|| self.connection.picture(name))?
    }

    /// Starts the game again after a fault that ended it.
    pub(crate) fn restart(&mut self) -> bool {
        let started = self.connection.restart();
        if started {
            self.terminal = None;
            self.tick = None;
            self.connection.begin(Group::Campaign);
        }
        started
    }

    pub(crate) fn emit(&mut self, mut result: CheckResult) -> Result<(), E> {
        result.tick = result.tick.or(self.tick);
        result.log = self.connection.log_cut();
        if let Some(game) = self.physics {
            result.requested_physics = Some(game);
            result.id = format!("physics.{}.{}", game.name(), result.id);
            if result.group == Group::Walk
                && result.status == Status::Passed
                && result.moved_by.is_none()
            {
                result.status = Status::Failed;
                result
                    .message
                    .push_str(" The game did not report which movement step ran for this biped.");
            }
            result.picture = result.status == Status::Failed && result.position.is_some();
        }
        self.connection.begin(result.group);
        (self.write)(result)
    }

    pub(crate) fn fail(&mut self, group: Group, id: &str, fault: &Fault) -> Result<(), E> {
        self.emit(fault_result(group, id, fault))
    }
}

pub(crate) fn fault_result(group: Group, id: &str, fault: &Fault) -> CheckResult {
    let status = match fault.kind {
        FaultKind::Unavailable | FaultKind::Unsupported | FaultKind::Stopped => Status::NotRun,
        _ => Status::Failed,
    };
    CheckResult::new(group, id, status, &fault.message)
}

pub fn check_level<E>(
    connection: &mut dyn Connection,
    level: &Level,
    only: Option<Group>,
    physics: &[Game],
    hints: bool,
    mut write: impl FnMut(CheckResult) -> Result<(), E>,
) -> Result<Option<Fault>, E> {
    let mut run = Checks {
        connection,
        write: &mut write,
        terminal: None,
        tick: None,
        physics: None,
    };
    if only == Some(Group::Campaign) {
        // It opens the level itself, to be there for the first cutscene.
        run.connection.begin(Group::Campaign);
        crate::campaign::check(&mut run, level, hints)?;
        return Ok(run.terminal);
    }
    let selected = |group| only.is_none_or(|only| group == only);
    let base = only.is_none_or(|only| !matches!(only, Group::Walk | Group::Vehicles));
    if base {
        phase(&mut run, level, None, |g| {
            selected(g) && !matches!(g, Group::Walk | Group::Vehicles | Group::Campaign)
        })?;
    }
    if selected(Group::Walk) || selected(Group::Vehicles) {
        for &game in physics {
            phase(&mut run, level, Some(game), |g| {
                selected(g) && matches!(g, Group::Walk | Group::Vehicles)
            })?;
        }
    }
    if selected(Group::Campaign) {
        // Last, as it plays the level from its start to its end.
        run.physics = None;
        run.connection.begin(Group::Campaign);
        if let Some(fault) = run.terminal.clone() {
            let text = format!("The level stopped before this check. {}", fault.message);
            run.emit(CheckResult::new(Group::Campaign, "campaign", Status::NotRun, text))?;
        } else {
            crate::campaign::check(&mut run, level, hints)?;
        }
    }
    Ok(run.terminal)
}

fn phase<E>(
    run: &mut Checks<'_, E>,
    level: &Level,
    physics: Option<Game>,
    selected: impl Fn(Group) -> bool,
) -> Result<(), E> {
    run.physics = physics;
    run.tick = None;
    run.connection.begin(Group::Opens);
    let abandoned = run.terminal.is_some();
    let load = choose_physics(run, physics).and_then(|_| open(run, level));
    let kind = match load {
        Ok(kind) => {
            run.emit(CheckResult::new(
                Group::Opens,
                "opens",
                Status::Passed,
                "The level entered gameplay.",
            ))?;
            Some(kind)
        }
        Err(fault) => {
            let status = if abandoned || fault.kind == FaultKind::Stopped {
                Status::NotRun
            } else {
                Status::Failed
            };
            run.emit(CheckResult::new(
                Group::Opens,
                "opens",
                status,
                &fault.message,
            ))?;
            None
        }
    };
    for group in Group::ALL.into_iter().skip(1).filter(|g| selected(*g)) {
        run.connection.begin(group);
        let id = group.name();
        if let Some(fault) = &run.terminal {
            let skip = CheckResult::new(
                group,
                id,
                Status::NotRun,
                format!("The level stopped before this check. {}", fault.message),
            );
            run.emit(skip)?;
            continue;
        }
        let Some(kind) = kind else {
            run.emit(CheckResult::new(
                group,
                id,
                Status::NotRun,
                "The level did not open.",
            ))?;
            continue;
        };
        match group {
            Group::Opens | Group::Campaign => unreachable!(),
            Group::Faults => faults(run)?,
            Group::Spawns => spawns(run, kind)?,
            Group::Walk => movement(run)?,
            Group::Vehicles => crate::vehicles::check(run)?,
            Group::Weapons | Group::Grenades if kind == Kind::Campaign => {
                run.emit(CheckResult::new(group, id, Status::NotRun, "The item trial is for multiplayer levels."))?;
            }
            Group::Weapons => crate::items::weapons(run)?,
            Group::Grenades => crate::items::grenades(run)?,
            Group::Performance => performance(run)?,
            other => run.emit(CheckResult::new(other, id, Status::NotRun, match other {

                Group::Devices => "Automatic activation and destination checks for teleporters, lifts and doors are unavailable.",
                Group::Powerups => "Automatic powerup pickup and effect checks are unavailable.",
                Group::Matches if kind == Kind::Campaign => "This is a campaign level.",
                Group::Matches => "Bot scoring and match completion across game types are unavailable in this run.",
                _ => unreachable!(),
            }))?,
        }
    }
    Ok(())
}

pub(crate) fn choose_physics<E>(run: &mut Checks<'_, E>, physics: Option<Game>) -> Result<(), Fault> {
    let choice = physics.map_or("native", Game::name);
    run.call("settings.set", json!({"key":"game.sandbox.physics","value":choice}))?;
    Ok(())
}

fn open<E>(run: &mut Checks<'_, E>, level: &Level) -> Result<Kind, Fault> {
    let start = run.call("session.status", json!({}))?;
    let queued = run.call("game.load", json!({"scenario": level.load_name}))?;
    if queued["queued"].as_bool() != Some(true) {
        return Err(Fault::malformed(
            "The game did not queue the requested level.",
        ));
    }
    let map = queued["name"]
        .as_str()
        .ok_or_else(|| Fault::malformed("The load reply did not name the level."))?;
    let now = run.call("session.status", json!({}))?;
    let mut until = json!({"map":map,"phase":"gameplay","map_ticks":30});
    if now["at"]["map"].as_str() == Some(map)
        && start["at"]["map"].as_str() == Some(map)
        && now["at"]["activation"] == start["at"]["activation"]
        && let Some(n) = now["at"]["activation"].as_u64()
    {
        until["activation"] = json!(n.saturating_add(1));
    }
    run.call("session.wait", json!({"until":until,"timeout_ms":59000}))?;
    match queued["kind"].as_str() {
        Some("campaign") => Ok(Kind::Campaign),
        Some("multiplayer") => Ok(Kind::Multiplayer),
        _ => Err(Fault::malformed(
            "The load reply did not identify the level type.",
        )),
    }
}

fn faults<E>(run: &mut Checks<'_, E>) -> Result<(), E> {
    let log = run.connection.log_cut();
    let errors: Vec<_> = log.iter().filter(|line| log_is_fault(line)).collect();
    let row = if errors.is_empty() {
        CheckResult::new(
            Group::Faults,
            "faults.log",
            Status::Passed,
            "No missing tags or faults appeared in the level's log cut.",
        )
    } else {
        CheckResult::new(
            Group::Faults,
            "faults.log",
            Status::Failed,
            format!(
                "The level logged {} missing-tag or fault lines. {}",
                errors.len(),
                errors[0]
            ),
        )
    };
    run.emit(
        row.number("log_lines_checked", log.len() as f64)
            .number("fault_lines", errors.len() as f64),
    )?;
    match run.call("hs.faults", json!({})) {
        Ok(result) => {
            let Some(faults) = result["faults"].as_array() else {
                return run.fail(
                    Group::Faults,
                    "faults.script",
                    &Fault::malformed("The script VM did not return a fault list."),
                );
            };
            let details = faults
                .first()
                .and_then(|v| v["error"].as_str())
                .unwrap_or("");
            let text = if faults.is_empty() {
                "The script VM recorded no faults.".into()
            } else {
                format!("The script VM recorded {} faults. {details}", faults.len())
            };
            run.emit(
                CheckResult::new(
                    Group::Faults,
                    "faults.script",
                    verdict(faults.is_empty()),
                    text,
                )
                .number("faults", faults.len() as f64),
            )
        }
        Err(fault) => run.fail(Group::Faults, "faults.script", &fault),
    }
}

pub fn log_is_fault(line: &str) -> bool {
    let line = line.to_ascii_lowercase();
    [
        "missing tag",
        "tag not found",
        "unresolved tag",
        "guest fault",
        "panicked at",
        "memory fault",
    ]
    .iter()
    .any(|pattern| line.contains(pattern))
}

fn spawns<E>(run: &mut Checks<'_, E>, kind: Kind) -> Result<(), E> {
    let mut spawns = Vec::new();
    let mut offset = 0;
    loop {
        let reply = match run.call("probe.spawns", json!({"offset":offset})) {
            Ok(reply) => reply,
            Err(fault) => return run.fail(Group::Spawns, "spawns", &fault),
        };
        let Some(page) = reply["spawns"].as_array() else {
            return run.fail(
                Group::Spawns,
                "spawns",
                &Fault::malformed("The spawn probe did not return the level's starts."),
            );
        };
        spawns.extend(page.iter().cloned().map(|spawn| (run.tick, spawn)));
        let Some(next) = reply["next"].as_u64() else {
            break;
        };
        if next <= offset {
            return run.fail(
                Group::Spawns,
                "spawns",
                &Fault::malformed("The spawn probe did not advance to the next page."),
            );
        }
        offset = next;
    }
    if spawns.is_empty() {
        let status = if kind == Kind::Multiplayer {
            Status::Failed
        } else {
            Status::NotRun
        };
        return run.emit(CheckResult::new(
            Group::Spawns,
            "spawns",
            status,
            "The loaded level reported no authored player starts.",
        ));
    }
    for (fallback, (tick, spawn)) in spawns.iter().enumerate() {
        let index = spawn["index"].as_u64().unwrap_or(fallback as u64);
        let place = point(&spawn["position"]);
        let thing = Some(format!("starting_locations:{index}"));
        let missing = spawn.get("floor").is_some_and(Value::is_null);
        let overlap = spawn["overlap"].as_bool();
        let reason = spawn["why"].as_str();
        let floor = point(&spawn["floor"]["position"]);
        let distance = place.zip(floor).map(|(p, q)| p[2] - q[2]);
        let (status, message) = if overlap == Some(true) {
            (
                Status::Failed,
                format!("Start {index} intersects collision."),
            )
        } else if let Some(why) = reason {
            (
                Status::NotRun,
                format!("Start {index} could not be measured. {why}"),
            )
        } else if missing {
            (
                Status::Failed,
                format!("Start {index} has no supporting floor in probe range."),
            )
        } else if let Some(drop) = distance.filter(|drop| *drop > 1.0) {
            (
                Status::Failed,
                format!(
                    "Start {index} is {drop:.3} world units above its floor. The limit is 1.0."
                ),
            )
        } else if let Some(z) = spawn["floor"]["normal"][2].as_f64().filter(|z| *z < 0.6) {
            (
                Status::Failed,
                format!("Start {index} has floor normal Z {z:.3}. The minimum is 0.60."),
            )
        } else if let Some(drop) = distance.filter(|_| overlap == Some(false)) {
            (
                Status::Passed,
                format!("Start {index} is clear, with floor {drop:.3} world units below."),
            )
        } else {
            (
                Status::NotRun,
                format!("The probe did not establish both floor and clearance at start {index}."),
            )
        };
        let row = CheckResult::new(Group::Spawns, format!("spawns.{index}"), status, message)
            .at(*tick, place, thing);
        run.emit(if let Some(drop) = distance {
            row.number("floor_drop", drop)
        } else {
            row
        })?;
    }
    Ok(())
}

pub(crate) fn point(v: &Value) -> Option<[f64; 3]> {
    Some([v[0].as_f64()?, v[1].as_f64()?, v[2].as_f64()?])
}

pub(crate) fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

pub(crate) fn player<E>(run: &mut Checks<'_, E>) -> Result<Value, Fault> {
    // The local controller index and datum-table slot need not agree.
    let response = run.call("world.query", json!({"kind":["player"],"limit":32}))?;
    response["objects"]
        .as_array()
        .and_then(|players| {
            players
                .iter()
                .find(|p| p["local_user"] == 0 && p["unit"].as_str().is_some())
        })
        .cloned()
        .ok_or_else(|| {
            Fault::new(
                FaultKind::Refused,
                "Player one has no living unit to drive.",
            )
        })
}

pub(crate) fn player_index(player: &Value) -> Option<u32> {
    player["id"].as_str()?.strip_prefix("player.")?.parse().ok()
}

fn movement<E>(run: &mut Checks<'_, E>) -> Result<(), E> {
    let player = match player(run) {
        Ok(player) => player,
        Err(fault) => return run.fail(Group::Walk, "walk.player", &fault),
    };
    let Some(index) = player_index(&player) else {
        return run.fail(
            Group::Walk,
            "walk.player",
            &Fault::malformed("Player one's index was missing."),
        );
    };
    if player["vehicle"].is_string() {
        return run.emit(CheckResult::new(Group::Walk, "walk.player", Status::NotRun,
            "The level starts the player in a vehicle, so walking was not checked."));
    }
    let pos = point(&player["pos"]);
    let stand = run.call(
        "probe.move",
        json!({"player":index,"ticks":15,"steps":[{"ticks":15}]}),
    );
    match stand {
        Ok(v) => run.emit(observed(standing(&v), &v, run.physics).at(last_tick(&v), pos, None))?,
        Err(fault) => run.fail(Group::Walk, "walk.stand", &fault)?,
    }
    let movement = run.call(
        "probe.move",
        json!({"player":index,"ticks":35,"steps":[{"ticks":35,"left":[0.0,1.0]}]}),
    );
    match movement {
        Ok(v) => run.emit(observed(walking(&v), &v, run.physics).at(
            last_tick(&v),
            point(&v["initial"]["position"]).or(pos),
            None,
        ))?,
        Err(fault) => run.fail(Group::Walk, "walk.forward", &fault)?,
    }
    // The walk can end in the air over a bump, where a press does nothing.
    let landed = run.call("probe.move", json!({"player":index,"ticks":15,"steps":[{"ticks":15}]}));
    let press = json!({"player":index,"ticks":45,"steps":[{"ticks":6,"buttons":["a"]},{"ticks":39}]});
    let jump = landed.and_then(|_| run.call("probe.move", press));
    match jump {
        Ok(v) => run.emit(observed(jumping(&v), &v, run.physics).at(
            last_tick(&v),
            point(&v["initial"]["position"]).or(pos),
            None,
        ))?,
        Err(fault) => run.fail(Group::Walk, "walk.jump", &fault)?,
    }
    let crouch = run
        .call(
            "input.pad",
            json!({"player":0,"steps":[{"ticks":30,"buttons":["ls"]}]}),
        )
        .and_then(|_| run.wait_ticks(16))
        .and_then(|_| run.call("world.object", json!({"id":player["id"]})));
    match crouch {
        Ok(v) => {
            let value = v["object"]["physics"]["crouch"].as_f64();
            let (status, message) = match value {
                Some(x) if x >= 0.8 => (
                    Status::Passed,
                    format!("Crouch reached {x:.2} of full crouch."),
                ),
                Some(x) => (
                    Status::Failed,
                    format!("Crouch reached {x:.2} of full crouch, below 0.80."),
                ),
                None => (
                    Status::NotRun,
                    "The game did not report a crouch fraction.".into(),
                ),
            };
            let mut row = CheckResult::new(Group::Walk, "walk.crouch", status, message).at(
                run.tick,
                point(&v["object"]["pos"]).or(pos),
                None,
            );
            let physics = &v["object"]["physics"];
            if moved_now(&physics["moved_tick"], &v["at"]["tick"]).is_some()
                && let Some(mover) = physics["moved_by"].as_str().and_then(Game::parse)
            {
                credit(&mut row, mover, run.physics);
            }
            run.emit(if let Some(x) = value {
                row.number("crouch", x)
            } else {
                row
            })?;
        }
        Err(fault) => run.fail(Group::Walk, "walk.crouch", &fault)?,
    }
    let _ = run.call("input.release", json!({"player":0}));
    run.emit(CheckResult::new(Group::Walk, "walk.reference", Status::NotRun,
        "Game-specific speed and jump-height reference values are unavailable. The movement rows measure whether the actions work."))?;
    crate::terrain::steps_and_fall(run, index, &player)
}

pub(crate) fn observed(
    mut row: CheckResult,
    capture: &Value,
    expected: Option<Game>,
) -> CheckResult {
    if let Some(model) = capture["model"].as_str() {
        row.message
            .push_str(&format!(" The game selected {model}."));
        if expected.is_some_and(|g| g.name() != model) {
            row.status = Status::Failed;
        }
    }
    if let Some(gap) = capture["gaps"]["unported"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|row| row["kind"] == "biped" && expected.is_some_and(|g| row["model"] == g.name()))
        && let Some(reason) = gap["reason"].as_str()
    {
        row.status = Status::Failed;
        row.message.push_str(&format!(
            " The game reported a biped movement gap. {reason}"
        ));
    }
    // The selected model and a lack of gaps do not say what moved this
    // biped: the stamps of the ticks it moved on do.
    let mut movers = capture["ticks"].as_array().into_iter().flatten().filter_map(stamped);
    if let Some(first) = movers.next() {
        credit(&mut row, movers.find(|game| *game != first).unwrap_or(first), expected);
    }
    row
}

/// The engine that moved the biped on this row's own tick.
fn stamped(row: &Value) -> Option<Game> {
    moved_now(&row["moved_tick"], &row["tick"])?;
    Game::parse(row["moved_by"].as_str()?)
}

/// The tick of a move, when it is the one an answer given at `tick` tells
/// of. The game counts its tick up after the objects moved, so an answer
/// given between two ticks reads one more than the move it shows.
pub(crate) fn moved_now(moved: &Value, tick: &Value) -> Option<u64> {
    let (moved, tick) = (moved.as_u64()?, tick.as_u64()?);
    (moved == tick || moved + 1 == tick).then_some(moved)
}

/// Names the engine that moved the biped, and fails a row another moved.
fn credit(row: &mut CheckResult, mover: Game, expected: Option<Game>) {
    row.moved_by = Some(mover);
    if expected.is_some_and(|game| game != mover) {
        row.status = Status::Failed;
        row.message.push_str(&format!(" The player was moved by {}.", mover.name()));
    }
}

fn last_tick(reply: &Value) -> Option<u64> {
    reply["ticks"].as_array()?.last()?["tick"].as_u64()
}

fn standing(reply: &Value) -> CheckResult {
    let samples = reply["ticks"].as_array();
    let (Some(first), Some(last)) = (
        point(&reply["initial"]["position"]),
        samples
            .and_then(|rows| rows.last())
            .and_then(|v| point(&v["position"])),
    ) else {
        return CheckResult::new(
            Group::Walk,
            "walk.stand",
            Status::NotRun,
            "The stand probe did not measure a trajectory.",
        );
    };
    let count = samples
        .into_iter()
        .flatten()
        .filter(|v| v["airborne"] == false && v["ground_normal"].is_array())
        .count();
    let drift = distance(first, last);
    let ok = count > 0 && drift <= 0.25;
    CheckResult::new(Group::Walk, "walk.stand", verdict(ok),
        format!("Player one had support on {count} ticks and drifted {drift:.3} world units. The drift allowance is 0.25."))
        .expecting("Remain supported and drift no more than 0.25 units.")
        .number("supported_ticks", count as f64).number("drift", drift)
        .with_motion(probe_motion(reply))
}

fn walking(reply: &Value) -> CheckResult {
    let rows = reply["ticks"].as_array();
    let initial = point(&reply["initial"]["position"]);
    let terminal = rows
        .and_then(|v| v.last())
        .and_then(|v| point(&v["position"]));
    let peak = rows
        .into_iter()
        .flatten()
        .filter_map(|v| v["speed"].as_f64())
        .max_by(f64::total_cmp);
    let (Some(a), Some(b), Some(speed)) = (initial, terminal, peak) else {
        return CheckResult::new(
            Group::Walk,
            "walk.forward",
            Status::NotRun,
            "The walking probe did not report positions and speed.",
        );
    };
    let walked = (a[0] - b[0]).hypot(a[1] - b[1]);
    CheckResult::new(Group::Walk, "walk.forward", verdict(walked >= 0.25 && speed >= 0.25),
        format!("Player one moved {walked:.3} world units at a peak {speed:.3} units per second. The minimum for each is 0.25."))
        .expecting("Walk at least 0.25 units and reach at least 0.25 units a second.")
        .number("distance", walked).number("peak_speed", speed)
        .with_motion(probe_motion(reply))
}

fn jumping(reply: &Value) -> CheckResult {
    let height = point(&reply["initial"]["position"]).map(|p| p[2]);
    let airborne = reply["ticks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["airborne"] == true || v["ground_normal"].is_null())
        .count();
    let peak = reply["ticks"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| point(&v["position"]).map(|p| p[2]))
        .max_by(f64::total_cmp);
    let Some((height, peak)) = height.zip(peak) else {
        return CheckResult::new(
            Group::Walk,
            "walk.jump",
            Status::NotRun,
            "The jump probe did not measure a trajectory.",
        );
    };
    let rise = (peak - height).max(0.0);
    CheckResult::new(Group::Walk, "walk.jump", verdict(rise >= 0.15 && airborne > 0),
        format!("Player one rose {rise:.3} world units and spent {airborne} ticks ({:.2} seconds) airborne. The minimum rise is 0.15.", airborne as f64 / 30.0))
        .expecting("Rise at least 0.15 units and leave the floor.")
        .number("height", rise).number("airborne_ticks", airborne as f64).number("airborne_seconds", airborne as f64 / 30.0)
        .with_motion(probe_motion(reply))
}

fn probe_motion(reply: &Value) -> impl Iterator<Item = MotionSample> + '_ {
    std::iter::once(&reply["initial"]).chain(reply["ticks"].as_array().into_iter().flatten())
        .filter_map(|row| Some(MotionSample {
            tick: row["tick"].as_u64()?,
            position: point(&row["position"])?,
            speed: row["speed"].as_f64(),
        }))
}

fn performance<E>(run: &mut Checks<'_, E>) -> Result<(), E> {
    match run.call("host.memory", json!({})) {
        Ok(v) => match v["footprint_bytes"].as_f64().filter(|n| *n > 0.0) {
            Some(bytes) => run.emit(
                CheckResult::new(
                    Group::Performance,
                    "performance.memory",
                    Status::Passed,
                    format!(
                        "The game uses {:.1} MiB of physical memory.",
                        bytes / 1048576.0
                    ),
                )
                .number("footprint_bytes", bytes),
            )?,
            None => run.emit(CheckResult::new(
                Group::Performance,
                "performance.memory",
                Status::NotRun,
                "The memory watchdog has no physical footprint sample yet.",
            ))?,
        },
        Err(fault) => run.fail(Group::Performance, "performance.memory", &fault)?,
    }
    match run.call("session.status", json!({})) {
        Ok(v) => match v["fps"].as_f64().filter(|n| *n > 0.0) {
            Some(fps) => {
                let ms = 1000.0 / fps;
                run.emit(CheckResult::new(Group::Performance, "performance.frame_time", Status::Passed,
                    format!("The measured frame interval is {ms:.2} ms at {fps:.1} frames per second.")).number("frame_ms", ms))?;
            }
            None => run.emit(CheckResult::new(
                Group::Performance,
                "performance.frame_time",
                Status::NotRun,
                "The headless game has no frame timing sample.",
            ))?,
        },
        Err(fault) => run.fail(Group::Performance, "performance.frame_time", &fault)?,
    }
    Ok(())
}

pub(crate) fn verdict(ok: bool) -> Status {
    if ok { Status::Passed } else { Status::Failed }
}
