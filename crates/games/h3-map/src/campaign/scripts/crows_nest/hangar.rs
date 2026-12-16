//! The Hangar A position thread ends at three. Four and the return
//! switch belong to the separate Phantom attack and its living counts.
use super::*;
use crate::campaign::{Struct, fields};

/// Dormant Hangar A encounter script name.
pub const HANGAR: &str = "020_04_hangar_a";
/// Mission dispatch trigger volume for Hangar A.
pub const HANGAR_START: &str = "hangar_a_start_trig";
/// Hangar entrance trigger used by the regroup wait.
pub const ENTRANCE: &str = "hangar_a_entrance_trig";
/// Cutscene flag used to regroup players inside the hangar.
pub const REGROUP: &str = "hangar_a_coop_flag";
/// Hall door object name closed after entry.
pub const HALL_DOOR: &str = "020_03_d2";
/// Global tracking the player's Hangar A progression.
pub const POSITION: &str = "var_hangar_a_pos";
/// Trigger volumes advancing the three Hangar A positions.
pub const POSITION_VOLUMES: [&str; 3] = ["hangar_a_door_entrance_trig", "hangar_a_var02", "hangar_a_var03"];

/// Hangar A activation, regroup and player progression bindings.
#[derive(Debug)]
pub struct Hangar {
    /// Automatic zone transition into Hangar A.
    pub switch: Switch,
    /// Mission wait dispatching the hangar encounter.
    pub start: Wait,
    /// Active-zone polling interval, in ticks.
    pub section_poll: i16,
    /// Mission control value assigned by the encounter.
    pub control: i16,
    /// Pause before the encounter setup continues, in ticks.
    pub setup_delay: i16,
    /// Wait for a player at the hangar entrance.
    pub entrance: Wait,
    /// Regroup cutscene flag index.
    pub flag: usize,
    /// Hall door's index in the scenario object names.
    pub door: usize,
    /// Waits advancing the three player position values.
    pub positions: [Wait; 3],
    /// Disabled return crossing and the checkpoint beyond the battle.
    pub return_path: ReturnPath,
}

pub(super) fn read<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    p: &Program,
    volumes: &[Struct],
    global: usize,
    start: Wait,
    body: &[Expr],
) -> Result<Hangar> {
    let bad = || invalid("unexpected Crow's Nest Hangar A gate");
    let route = p.mission_route(map, mission)?;
    let switch = route.automatic_switch(mission, 1, 2)?;
    if mission.zones[2].name != "020_01_03_encounter"
        || (switch.from_mask, switch.to_mask) != (0x103, 0x106)
        || !switch.prepare.iter().map(|v| v.volume).eq([156])
        || !switch.commit.iter().map(|v| v.volume).eq([155, 207])
        || switch.prepare.iter().chain(&switch.commit).any(|v| v.teleport_vehicles)
    {
        return Err(invalid("unexpected Crow's Nest Hangar A switch"));
    }
    // On insertion zero the mission has already consumed the start box.
    // The dormant encounter polls the active zone separately, even if
    // the player leaves that box before activation completes.
    if body.len() != 48
        || !body[0].builtin("data_mine_set_mission_segment")
        || !body
            .iter()
            .enumerate()
            .filter(|(_, e)| e.builtin("sleep_until"))
            .map(|(i, _)| i)
            .eq([5, 31, 39, 44, 46])
        || !body
            .iter()
            .enumerate()
            .filter(|(_, e)| e.builtin("game_save"))
            .map(|(i, _)| i)
            .eq([32])
        || !body[5].builtin("sleep_until")
        || !matches!(body[5].args.as_slice(), [test, poll] if test.builtin("=") && poll.short() == Some(5)
            && matches!(test.args.as_slice(), [zone, n] if zone.builtin("current_zone_set_fully_active")
                && zone.args.is_empty() && n.ty == "long" && n.kind == Kind::Literal(switch.to as u32)))
        || !save(&body[32])
    {
        return Err(bad());
    }
    let control = control(&body[9], global)?;
    let setup_delay = sleep(&body[13])?;
    if control != 40 || setup_delay != 1 {
        return Err(bad());
    }
    let gate = |index: usize, name| {
        let w = wait(map, volumes, &body[index], name)?;
        if w.interval != 5 {
            return Err(bad());
        }
        Ok(w)
    };
    let entrance = gate(31, ENTRANCE)?;
    let scenario = fields(&mission.scenario.root);
    let [volume, flag] = body[33].args.as_slice() else {
        return Err(bad());
    };
    let Kind::Literal(raw) = flag.kind else {
        return Err(bad());
    };
    let index = (raw >> 16) as usize;
    let row = scenario.block("cutscene_flags")?.get(index).ok_or_else(bad)?;
    if !body[33].builtin("volume_teleport_players_not_inside")
        || !volume.named(ENTRANCE)
        || volume.ty != "trigger_volume"
        || volume.kind != body[31].arg(0)?.arg(0)?.kind
        || flag.ty != "cutscene_flag"
        || !flag.named(REGROUP)
        || map.string_id(fields(row).u32("name")?) != Some(REGROUP)
    {
        return Err(invalid("invalid Hangar A regroup flag or entrance"));
    }
    let door = close(&body[36], HALL_DOOR)?;
    let name = scenario.block("object_names")?.get(door).ok_or_else(bad)?;
    let slot = fields(name).int("placement_index")? as usize;
    let machine = fields(scenario.block("machines")?.get(slot).ok_or_else(bad)?);
    if name.text("name").as_deref() != Some(HALL_DOOR)
        || name.enum_name("type") != Some("machine")
        || machine.int("name_index")? != door as i64
        || machine.int("placement_flags")? & 0x41 != 0
        || machine.int("bsp_policy")? != 0
        || machine.int("can_attach_to_bsp_flags")? as u32 & switch.retained() == 0
    {
        return Err(invalid("invalid Hangar A hallway door"));
    }
    let pos = body[43].global_set(POSITION)?;
    if p.globals.get(pos).and_then(|v| v.root.short()) != Some(0) {
        return Err(invalid("expected initial Hangar A position zero"));
    }
    for (i, value) in [(43, 1), (45, 2), (47, 3)] {
        if !body[i].builtin("set")
            || !matches!(body[i].args.as_slice(), [var, n] if var.kind == Kind::Global(pos)
                && var.named(POSITION) && var.ty == "short" && n.short() == Some(value))
        {
            return Err(invalid("unexpected Hangar A position sequence"));
        }
    }
    Ok(Hangar {
        switch,
        start,
        section_poll: 5,
        control,
        setup_delay,
        entrance,
        flag: index,
        door,
        return_path: return_path::read(map, mission, p, &route, volumes, global, door)?,
        positions: [
            gate(39, POSITION_VOLUMES[0])?,
            gate(44, POSITION_VOLUMES[1])?,
            gate(46, POSITION_VOLUMES[2])?,
        ],
    })
}
