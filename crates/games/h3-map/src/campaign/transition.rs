//! Resolve automatic scenario switches separately from the scripts that
//! advance a mission. The two may overlap and do not share a program counter.
//! All indices are source indices until the scenario writer binds them.

use super::scripts::{
    Expr, Kind, MissionRoute, Objective, Program, Wait, ZoneAction, objectives, player_wait, wait,
};
use super::{Error, FourCc, H3Map, Mission, Result, TagId, ZoneMember, fields};
use std::io::{Read, Seek};

#[path = "transition_doors.rs"]
mod doors;
pub use doors::Door;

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
#[derive(Debug)]
pub struct Switch {
    /// Currently active zone and its exact BSP mask.
    pub from: usize,
    pub from_mask: u32,
    /// Destination zone and its exact BSP mask.
    pub to: usize,
    pub to_mask: u32,
    /// All target structures with their original lighting associations.
    pub members: Vec<ZoneMember>,
    /// Either list can contain multiple shapes for the same switch.
    pub prepare: Vec<EntryVolume>,
    pub commit: Vec<EntryVolume>,
}

impl Switch {
    /// Source structures that must survive activation of the next set.
    pub fn retained(&self) -> u32 {
        self.from_mask & self.to_mask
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

/// Continuous Workertown play through the first Warehouse save and resume.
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
    pub encounter: usize,
    /// The mission thread's independent player-volume wait for insertion one.
    pub dispatch: Wait,
    /// Last checkpoint request and last unsaved control change in Workertown.
    pub last_save: Objective,
    pub last_gate: Objective,
    /// Warehouse control global and first checkpoint request.
    pub control_global: usize,
    pub first_save: Objective,
    /// First wait after the Warehouse save and its AI objective transfers.
    pub resume: Wait,
    /// Door commands at loading and activation, in script order.
    pub doors: Vec<Door>,
    /// Source folder indices explicitly destroyed when set_trans_a begins loading.
    pub retiring_folders: Vec<usize>,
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
// disjunct for Warehouse. Check both sides of the wake guard, including
// its binding to the same global as the preceding encounter.
fn dispatch<'a>(
    body: &'a [Expr],
    insertion: usize,
    previous: usize,
    next: usize,
) -> Result<(&'a Expr, &'a Expr)> {
    let mut stages = body
        .windows(3)
        .filter(|rows| rows[2].builtin("if") && rows[2].args.get(1).is_some_and(|e| e.wakes(next)));
    let (Some([first, gate, branch]), None) = (stages.next(), stages.next()) else {
        return Err(invalid("missing or ambiguous Warehouse dispatch"));
    };
    let compare = |e: &Expr, op: &str, index: i16| {
        e.builtin(op)
            && matches!(e.args.as_slice(), [lhs,rhs] if lhs.kind == Kind::Global(insertion) && rhs.short()==Some(index))
    };
    if first.builtin("if")
        && matches!(first.args.as_slice(),[test,wake] if compare(test,"<=",1) && wake.wakes(previous))
        && gate.builtin("sleep_until")
        && gate.args.len() == 2
        && let [test, _] = gate.args.as_slice()
        && test.builtin("or")
        && let [volume, alternative] = test.args.as_slice()
        && compare(alternative, ">=", 2)
        && branch.args.len() == 2
        && compare(&branch.args[0], "<=", 2)
    {
        return Ok((gate, volume));
    }
    Err(invalid(
        "unexpected Workertown to Warehouse insertion guards",
    ))
}

/// Bind the continuous path from the player start through the Warehouse
/// entry, using the same program that the converter is lowering.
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
    let (gate, condition) = dispatch(main, index, outgoing, encounter)?;
    let volumes = scenario.block("trigger_volumes")?;
    let dispatch = player_wait(map, volumes, gate, condition, "tv_enc_warehouse")?;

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
    let mut waits = wh_body
        .iter()
        .enumerate()
        .filter(|(_, e)| e.builtin("sleep_until"));
    let (Some(_), Some((next, second))) = (waits.next(), waits.next()) else {
        return Err(invalid("missing Warehouse continuation"));
    };
    let [first_save]: [Objective; 1] =
        objectives(map, volumes, &wh_body[..next], "wh", 1..=1, control_global)?
            .try_into()
            .map_err(|_| invalid("expected first Warehouse gate"))?;
    let resume = wait(map, volumes, second, "tv_wh_02")?;
    if !last_save.save || last_gate.save || !first_save.save {
        return Err(invalid("unexpected Warehouse checkpoint order"));
    }
    let (doors, retiring_folders) =
        doors::read(mission, program, &route, main, &switch, &retirement)?;
    Ok(Warehouse {
        switch,
        retirement,
        startup,
        encounter,
        dispatch,
        last_save,
        last_gate,
        control_global,
        first_save,
        resume,
        doors,
        retiring_folders,
    })
}

#[cfg(test)]
#[path = "transition_tests.rs"]
mod tests;
