//! Resolve automatic scenario switches separately from the scripts that
//! advance a mission. The two may overlap and do not share a program counter.
//! All indices are source indices until the scenario writer binds them.

use super::scripts::{
    Expr, Kind, MissionRoute, Objective, Program, Wait, ZoneAction, objectives, player_wait,
};
use super::{Error, FourCc, H3Map, Mission, Result, TagId, ZoneMember, fields};
use std::io::{Read, Seek};

#[path = "transition_citadel.rs"]
mod citadel;
pub use citadel::flight::{Hornets, read_hornets, AIRCRAFT, COMMANDS as HORNET_COMMANDS};
#[path = "transition_doors.rs"]
mod doors;
#[path = "transition_ending.rs"]
pub(in crate::campaign) mod ending;
#[path = "transition_factory.rs"]
mod factory;
#[path = "transition_floodship.rs"]
mod floodship;
pub use doors::{Door, LockPhase};
pub use factory::{Factory, LakebedA, SafeSave};
pub use floodship::Floodship;

fn invalid(message: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("campaign transition: {message}"))
}

/// One entry volume. Use the row index to bind the switch and the volume
/// index to bind the shape. Names are shared by alternate entry volumes.
#[derive(Debug, PartialEq, Eq)]
pub struct EntryVolume {
    /// Row in zone_set_switch_trigger_volumes.
    pub row: usize,
    /// Row in trigger_volumes.
    pub volume: usize,
    /// String ID used by zone_set_trigger_volume_enable.
    pub name_id: u32,
    /// Vehicles follow the switch when the source flag is set.
    pub teleport_vehicles: bool,
}

/// A directed, automatic transition between two sets of resident BSPs.
/// Neither preparing the second set nor a script wake releases the first.
#[derive(Debug, PartialEq, Eq)]
pub struct Switch {
    /// Currently active zone and its exact BSP mask.
    pub from: usize,
    /// Exact BSP mask of the currently active zone.
    pub from_mask: u32,
    /// Destination zone and its exact BSP mask.
    pub to: usize,
    /// Exact BSP mask of the destination zone.
    pub to_mask: u32,
    /// All target structures with their original lighting associations.
    pub members: Vec<ZoneMember>,
    /// Either list can contain multiple shapes for the same switch.
    pub prepare: Vec<EntryVolume>,
    /// Entry volumes committing activation of the destination set.
    pub commit: Vec<EntryVolume>,
}

impl Switch {
    /// Source structures that must survive activation of the next set.
    pub fn retained(&self) -> u32 {
        self.from_mask & self.to_mask
    }
    /// An in-place vehicle transfer needs one unambiguous, shared
    /// collision member. Mixed transfer modes cannot share one handoff.
    pub fn vehicle_member(&self) -> Result<Option<usize>> {
        if !self.commit.iter().any(|v| v.teleport_vehicles) {
            return Ok(None);
        }
        if self.retained().count_ones() != 1
            || self.prepare.is_empty()
            || !self
                .prepare
                .iter()
                .chain(&self.commit)
                .all(|v| v.teleport_vehicles)
        {
            return Err(invalid("ambiguous vehicle transfer"));
        }
        Ok(Some(self.retained().trailing_zeros() as usize))
    }
    /// Structures to load exactly once.
    pub fn added(&self) -> u32 {
        self.to_mask & !self.from_mask
    }
    /// Structures that can retire after activation.
    pub fn removed(&self) -> u32 {
        self.from_mask & !self.to_mask
    }
}

impl MissionRoute<'_> {
    /// Select rows by the target index. Switch rows have no from-zone
    /// field. The caller supplies the current zone from mission context.
    /// This does not infer a transition from consecutive zone indices.
    pub fn automatic_switch(&self, mission: &Mission, from: usize, to: usize) -> Result<Switch> {
        if from == to {
            return Err(invalid("transition names the current zone"));
        }
        let members = mission.zone_members(to)?;
        let from_mask = mission
            .zones
            .get(from)
            .ok_or_else(|| invalid("invalid source zone"))?
            .mask;
        super::check_mask(from_mask, mission.bsps.len())?;
        let mut switch = Switch {
            from,
            from_mask,
            to,
            to_mask: mission.zones[to].mask,
            members,
            prepare: Vec::new(),
            commit: Vec::new(),
        };
        for (row, t) in self.triggers.iter().enumerate() {
            let entry = || EntryVolume {
                row,
                volume: t.volume,
                name_id: t.name_id,
                teleport_vehicles: t.teleport_vehicles,
            };
            if t.begin == Some(to) {
                switch.prepare.push(entry());
            }
            if t.commit == Some(to) {
                switch.commit.push(entry());
            }
        }
        if switch.commit.is_empty() {
            return Err(invalid(format!("zone {to} has no automatic commit")));
        }
        Ok(switch)
    }
}

/// Automatic changes reachable from a supported insertion. A source
/// scenario lists destination boxes without their origin. Bind each one
/// to the preceding encounter using the named zones from the mission,
/// never by sorting the source zone indices. Script-only changes and
/// boxes that the startup disables need their own command bindings.
pub fn opening_switches<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    opening: &super::Opening,
) -> Result<Vec<Switch>> {
    let stem = map.header().name.as_str();
    let path: &[&str] = match stem {
        "100_citadel" => {
            let program = Program::read(&mission.scenario.root)?;
            return citadel::read(map, mission, opening, &program);
        }
        "010_jungle" => &[
            "set_chief_crater", "set_jungle_walk", "set_transition_a", "set_grunt_camp",
            "set_path_a", "set_substation", "set_path_b",
            // ins_brute_ambush selects set_path_c. The similarly named
            // set_brute_ambush has no commit box on the continuous route.
            "set_path_c", "set_dam",
        ],
        "020_base" => &[
            "020_06_00_cinematic",
            "020_00_01_encounter",
            "020_01_03_encounter",
        ],
        "030_outskirts" => &["ab", "bc", "cd", "de"],
        "040_voi" => &["intro", "intro_faa", "faa_lakea"],
        "070_waste" => &["070_000", "070_000_005"],
        "110_hc" => &super::scripts::cortana::ZONES,
        "120_halo" => &["120_00_01_02", "120_01_02_03", "120_03_05"],
        "050_floodvoi" => {
            let program = Program::read(&mission.scenario.root)?;
            let plan = workertown_to_warehouse(map, mission, &program)?;
            if plan.switch.from != opening.zone_index || plan.switch.from_mask != 1 {
                return Err(invalid("expected the Workertown insertion"));
            }
            return Ok(vec![
                plan.switch,
                plan.retirement,
                plan.lakebed.switch,
                plan.factory.switch,
                plan.lake_a.switch,
                plan.floodship.switch,
            ]);
        }
        _ => return Ok(Vec::new()),
    };
    let mut from = zone(mission, path[0])?;
    if from != opening.zone_index || mission.zone_members(from)? != opening.members {
        return Err(invalid(format!("unexpected {stem} insertion")));
    }
    let program = Program::read(&mission.scenario.root)?;
    let route = program.mission_route(map, mission)?;
    let mut steps = Vec::with_capacity(path.len() - 1);
    for &name in &path[1..] {
        let to = zone(mission, name)?;
        let step = route.automatic_switch(mission, from, to)?;
        if step.retained() == 0 || step.prepare.is_empty() {
            return Err(invalid(format!("unsupported transition to {name}")));
        }
        if stem == "030_outskirts" {
            // The insertion scripts select individual destinations. The
            // continuous drive uses the paired automatic boxes instead.
            // The object-management script disables bc only after cd is
            // active. Its old origin is already retired by that point.
            if step.vehicle_member()?.is_none()
                || step.removed().count_ones() != 1
                || step.added().count_ones() != 1
            {
                return Err(invalid(format!("unexpected highway overlap at {name}")));
            }
            for (entries, label) in [
                (&step.prepare, format!("begin_zone_set:{name}:*")),
                (&step.commit, format!("zone_set:{name}:*")),
            ] {
                for entry in entries {
                    let row = &fields(&mission.scenario.root)
                        .block("zone_set_switch_trigger_volumes")?[entry.row];
                    if map.string_id(entry.name_id) != Some(label.as_str())
                        || fields(row).int("flags")? != 1
                    {
                        return Err(invalid(format!("unexpected highway trigger for {name}")));
                    }
                }
            }
        } else if step.commit.iter().any(|v| v.teleport_vehicles) {
            return Err(invalid(format!("unsupported vehicle transition to {name}")));
        }
        steps.push(step);
        from = to;
    }
    Ok(steps)
}

/// Lakebed B is a separate encounter, woken by the mission thread.
/// Its entry save runs before the first objective gate.
#[derive(Debug)]
pub struct Lakebed {
    /// Automatic switch into Lakebed B.
    pub switch: Switch,
    /// Dormant encounter script index.
    pub encounter: usize,
    /// Player wait that wakes the encounter.
    pub dispatch: Wait,
    /// Index of the encounter progress global.
    pub control_global: usize,
    /// Source datum of the entry save request.
    pub entry_save: TagId,
    /// Player waits and progress assignments in script order.
    pub objectives: Vec<Objective>,
}

/// Continuous Workertown play through the Flood ship encounter.
/// The optional Warehouse insertion is a different start, with teleports.
/// Do not call it to advance these threads.
#[derive(Debug)]
pub struct Warehouse {
    /// Automatic loading of Warehouse. The old BSP stays active.
    pub switch: Switch,
    /// The following switch retires Workertown and disables both entry names.
    pub retirement: Switch,
    /// The mission startup and the dormant encounter it wakes.
    pub startup: usize,
    /// Dormant encounter script index.
    pub encounter: usize,
    /// The mission thread's independent player-volume wait for insertion one.
    pub dispatch: Wait,
    /// Last checkpoint request and last unsaved control change in Workertown.
    pub last_save: Objective,
    /// Final control change before retirement.
    pub last_gate: Objective,
    /// Warehouse control global and the path through either final exit.
    pub control_global: usize,
    /// Ordered Warehouse objectives including the two alternative exits.
    pub warehouse: Vec<Objective>,
    /// Transition A runs in the same encounter thread with its own global.
    pub transition_global: usize,
    /// Gates evaluated after Warehouse in the same thread.
    pub transition: Vec<Objective>,
    /// Independent encounter that continues beyond Transition A.
    pub lakebed: Lakebed,
    /// Factory Arm B, reached independently of the final Lakebed B objective.
    pub factory: Factory,
    /// Lakebed A and its two asynchronous checkpoint requests.
    pub lake_a: LakebedA,
    /// Continuous arrival at the Flood ship and its Cortana control.
    pub floodship: Floodship,
    /// Loading, retirement and activation operations in script order.
    pub locks: Vec<LockPhase>,
}

fn zone(mission: &Mission, name: &str) -> Result<usize> {
    let mut matches = mission
        .zones
        .iter()
        .enumerate()
        .filter(|(_, z)| z.name == name);
    match (matches.next(), matches.next()) {
        (Some((i, _)), None) => Ok(i),
        _ => Err(invalid(format!("expected one zone {name}"))),
    }
}

fn control(program: &Program, name: &str) -> Result<usize> {
    program
        .globals
        .iter()
        .position(|g| g.name == name && g.root.short() == Some(0))
        .ok_or_else(|| invalid(format!("missing zero initializer for {name}")))
}

// A static insertion index of one leaves precisely the player-volume
// disjunct for subsequent encounters. Check both sides of the wake guard, including
// its binding to the same global as the preceding encounter.
fn dispatch<'a>(
    body: &'a [Expr],
    insertion: usize,
    previous: usize,
    next: usize,
    threshold: i16,
) -> Result<(&'a Expr, &'a Expr)> {
    let mut stages = body
        .windows(3)
        .filter(|rows| rows[2].builtin("if") && rows[2].args.get(1).is_some_and(|e| e.wakes(next)));
    let (Some([first, gate, branch]), None) = (stages.next(), stages.next()) else {
        return Err(invalid("missing or ambiguous encounter dispatch"));
    };
    let compare = |e: &Expr, op: &str, index: i16| {
        e.builtin(op)
            && matches!(e.args.as_slice(), [lhs,rhs] if lhs.kind == Kind::Global(insertion) && rhs.short()==Some(index))
    };
    if first.builtin("if")
        && matches!(first.args.as_slice(),[test,wake] if compare(test,"<=",threshold - 1) && wake.wakes(previous))
        && gate.builtin("sleep_until")
        && gate.args.len() == 2
        && let [test, _] = gate.args.as_slice()
        && test.builtin("or")
        && let [volume, alternative] = test.args.as_slice()
        && compare(alternative, ">=", threshold)
        && branch.args.len() == 2
        && compare(&branch.args[0], "<=", threshold)
    {
        return Ok((gate, volume));
    }
    Err(invalid("unexpected continuous insertion guards"))
}

/// Bind the continuous path from the player start through the Flood ship,
/// using the same program that the converter is lowering.
pub fn workertown_to_warehouse<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    program: &Program,
) -> Result<Warehouse> {
    let scenario = fields(&mission.scenario.root);
    if map.header().name != "050_floodvoi"
        || scenario.int("map_id")? != 3050
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
    {
        return Err(invalid("expected Floodgate and its source scenario"));
    }
    let route = program.mission_route(map, mission)?;
    let wt = zone(mission, "set_workertown")?;
    let wh = zone(mission, "set_warehouse")?;
    let trans = zone(mission, "set_trans_a")?;
    let switch = route.automatic_switch(mission, wt, wh)?;
    let retirement = route.automatic_switch(mission, wh, trans)?;
    if switch.retained() != switch.from_mask
        || switch.added() == 0
        || retirement.removed() != switch.from_mask
        || retirement.added() != 0
        || switch.prepare.is_empty()
    {
        return Err(invalid("unexpected Workertown BSP overlap"));
    }
    let startup = program.script("mission_floodvoi", "startup")?;
    let insertion = program.script("ins_workertown", "static")?;
    let outgoing = program.script("enc_workertown", "dormant")?;
    let encounter = program.script("enc_warehouse", "dormant")?;
    let main = &program.scripts[startup].root.args;
    let [.., set, _] = program.scripts[insertion].root.args.as_slice() else {
        return Err(invalid("truncated Workertown insertion"));
    };
    let index = set.global_set("g_insertion_index")?;
    let (gate, condition) = dispatch(main, index, outgoing, encounter, 2)?;
    let volumes = scenario.block("trigger_volumes")?;
    let warehouse_dispatch = player_wait(map, volumes, gate, condition, "tv_enc_warehouse")?;

    let wt_body = &program.scripts[outgoing].root.args;
    let start = wt_body
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, e)| e.builtin("sleep_until"))
        .nth(1)
        .ok_or_else(|| invalid("missing last Workertown checkpoint"))?
        .0;
    let tail = &wt_body[start..];
    let [last_save, last_gate]: [Objective; 2] = objectives(
        map,
        volumes,
        tail,
        "wt",
        13..=14,
        control(program, "g_wt_obj_control")?,
    )?
    .try_into()
    .map_err(|_| invalid("expected the last two Workertown gates"))?;
    let control_global = control(program, "g_wh_obj_control")?;
    let wh_body = &program.scripts[encounter].root.args;
    // enc_warehouse continues into Transition A without a second wake.
    // Split only at its first gate and validate both full sequences.
    let transition_global = control(program, "g_ta_obj_control")?;
    let split = wh_body
        .iter()
        .enumerate()
        .filter(|(_, e)| e.builtin("sleep_until"))
        .nth(13)
        .ok_or_else(|| invalid("missing Transition A objectives"))?
        .0;
    let warehouse = objectives(
        map,
        volumes,
        &wh_body[..split],
        "wh",
        1..=13,
        control_global,
    )?;
    let transition = objectives(
        map,
        volumes,
        &wh_body[split..],
        "ta",
        1..=7,
        transition_global,
    )?;
    if !last_save.save
        || last_gate.save
        || warehouse
            .iter()
            .any(|step| step.alternative.is_some() != (step.value == 13))
        || transition
            .iter()
            .any(|step| step.alternative.is_some() || step.save)
        || !warehouse
            .iter()
            .filter(|s| s.save)
            .map(|s| s.value)
            .eq([1, 3, 5, 7, 9, 11, 12, 13])
        || wh_body
            .iter()
            .flat_map(Expr::walk)
            .filter(|e| e.checkpoint_call().is_some())
            .count()
            != 8
    {
        return Err(invalid("unexpected Warehouse checkpoint or exit order"));
    }
    let lakebed = {
        // The final Transition A gates overlap the dispatch volume. Never
        // serialize the mission wake behind g_ta_obj_control reaching 7.
        let switch = route.automatic_switch(mission, trans, zone(mission, "set_lakebed_b")?)?;
        if switch.retained() == 0
            || switch.added() == 0
            || switch.removed() == 0
            || switch.prepare.is_empty()
            || switch.commit.iter().any(|v| v.teleport_vehicles)
        {
            return Err(invalid("unexpected Lakebed B overlap"));
        }
        let next = program.script("enc_lakebed_b", "dormant")?;
        let (gate, condition) = dispatch(main, index, encounter, next, 3)?;
        let dispatch = player_wait(map, volumes, gate, condition, "tv_enc_lakebed_b")?;
        let control_global = control(program, "g_lb_obj_control")?;
        let body = &program.scripts[next].root.args;
        let first = body
            .iter()
            .position(|e| e.builtin("sleep_until"))
            .ok_or_else(|| invalid("missing Lakebed B wait"))?;
        let entry = body[..first]
            .last()
            .filter(|e| e.builtin("game_save") && e.args.is_empty())
            .ok_or_else(|| invalid("missing direct Lakebed B entry save"))?;
        let objectives = objectives(map, volumes, &body[first..], "lb", 1..=10, control_global)?;
        if objectives.iter().any(|s| s.alternative.is_some())
            || !objectives
                .iter()
                .filter(|s| s.save)
                .map(|s| s.value)
                .eq([1, 3, 5, 7, 9, 10])
            || body
                .iter()
                .flat_map(Expr::walk)
                .filter(|e| e.checkpoint_call().is_some())
                .count()
                != 7
        {
            return Err(invalid("unexpected Lakebed B checkpoint order"));
        }
        Lakebed {
            switch,
            encounter: next,
            dispatch,
            control_global,
            entry_save: entry.id,
            objectives,
        }
    };
    let (factory, lake_a) = factory::read(map, mission, program, &route, main, index, &lakebed)?;
    let switch_ship = factory::next_switch(&route, mission, &lake_a.switch, "set_flood_ship")?;
    let floodship = floodship::read(map, mission, program, main, index, &lake_a, switch_ship)?;
    let locks = doors::read(
        mission,
        program,
        &route,
        main,
        [
            &switch,
            &retirement,
            &lakebed.switch,
            &factory.switch,
            &lake_a.switch,
            &floodship.switch,
        ],
    )?;
    Ok(Warehouse {
        switch,
        retirement,
        startup,
        encounter,
        dispatch: warehouse_dispatch,
        last_save,
        last_gate,
        control_global,
        warehouse,
        transition_global,
        transition,
        lakebed,
        factory,
        lake_a,
        floodship,
        locks,
    })
}

#[cfg(test)]
#[path = "transition_tests.rs"]
mod tests;
