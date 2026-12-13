//! The Storm's opening placement sites, with their exact player-count
//! branches and the separate four-squad checkpoint.
use super::*;
#[path = "squads_storm_wraith.rs"]
mod wraith;
use crate::campaign::scripts::{
    Program,
    storm::{FACTORY, INTRO, lake::LAKE},
};

/// The squad palette is shared across all three resident sets.
pub struct Storm {
    /// Scripted boarding, seat map and route data.
    pub convoy: convoy::Plan,
    /// Convoy, tank room and lake actors in script order.
    pub actors: Allies,
    /// Source count overrides for one through four players.
    pub marines: [i16; 4],
    /// Ticks between the first three vehicle spawns and the lake save.
    pub pauses: [i16; 3],
    /// Salted group operand used by the lake door closer.
    pub middle_group: u32,
    /// Post-platform clearance delay before the next checkpoint.
    pub settle: i16,
}

const CONVOY: [&str; 5] = [
    "intro_hog",
    "intro_troop_hogs",
    "intro_troop_hogs02",
    "init_allies_brass",
    "init_allies",
];
const FACTORY_A: [&str; 4] = [
    "factory_a_init_grunts01",
    "factory_a_init_grunts02",
    "factory_a_jackals01",
    "factory_a_jackals02",
];
const LAKE_A: [&str; 4] = [
    "lakebed_a_wraith_01",
    "lakebed_a_init_chopper01",
    "lakebed_a_init_chopper02",
    "lake_a_cov_center02",
];

fn squad(e: &Expr, name: &str) -> Result<usize> {
    if e.ty == "ai"
        && e.named(name)
        && let Kind::Literal(raw) = e.kind
        && raw >> 16 == 0x2000
    {
        return Ok((raw & 0xffff) as usize);
    }
    Err(invalid(format!("missing Storm squad operand {name}")))
}

fn placement(e: &Expr, name: &str, count: bool) -> Result<(usize, Condition, TagId)> {
    if !builtin(e, "ai_place", "void", if count { 2 } else { 1 }) {
        return Err(invalid(format!("unexpected Storm placement {name}")));
    }
    Ok((squad(e.arg(0)?, name)?, Condition::Always, e.id))
}

fn start_convoy(p: &Program) -> Result<([i16; 4], Vec<(usize, Condition, TagId)>)> {
    let bad = || invalid("unexpected Storm convoy placement branch");
    let mut counts = [0; 4];
    let mut calls = Vec::new();
    let intro = &p.scripts[p.script(INTRO, "dormant")?].root.args;
    for (i, branch) in intro.get(6..10).ok_or_else(bad)?.iter().rev().enumerate() {
        let test = branch.arg(0)?;
        let condition = if i == 0 {
            test.arg(0)?.builtin("game_is_cooperative")
                && matches!(test.arg(1)?.kind,Kind::Literal(x) if x>>24==0)
        } else {
            test.arg(0)?.builtin("game_coop_player_count")
                && test.arg(1)?.kind == Kind::Literal((i + 1) as u32)
        };
        let body = branch.arg(1)?;
        if !builtin(branch, "if", "void", 2)
            || !test.builtin("=")
            || !condition
            || !body.builtin("begin")
        {
            return Err(bad());
        }
        let start = usize::from(i != 0);
        let sites = body.args.get(start..start + 5).ok_or_else(bad)?;
        for (j, (e, name)) in sites.iter().zip(CONVOY).enumerate() {
            let call = placement(e, name, j == 4)?;
            if i == 0 {
                calls.push(call);
            } else if call.0 != calls[j].0 {
                return Err(bad());
            }
        }
        counts[i] = sites[4]
            .arg(1)?
            .short()
            .filter(|&n| n > 0)
            .ok_or_else(bad)?;
    }
    Ok((counts, calls))
}

fn checkpoint(p: &Program, calls: &[(usize, Condition, TagId)]) -> Result<()> {
    let bad = || invalid("different Factory A checkpoint predicate");
    let script = p.script("faa_saves", "dormant")?;
    let [wait, save] = p.scripts[script].root.args.as_slice() else {
        return Err(bad());
    };
    let and = wait.arg(0)?;
    if !builtin(wait, "sleep_until", "void", 1)
        || !builtin(and, "and", "boolean", 4)
        || !builtin(save, "game_save", "void", 0)
    {
        return Err(bad());
    }
    for ((test, name), call) in and.args.iter().zip(FACTORY_A).zip(calls) {
        let living = test.arg(0)?;
        if !test.builtin("<=")
            || test.arg(1)?.short() != Some(0)
            || !builtin(living, "ai_living_count", "short", 1)
            || squad(living.arg(0)?, name)? != call.0
        {
            return Err(bad());
        }
    }
    Ok(())
}

fn closer<R: Read + Seek>(map: &H3Map<R>, m: &Mission, p: &Program, wake: &Expr) -> Result<u32> {
    let bad = || invalid("different Lake A door closer");
    let script = p.script("lake_a_big_door_closer", "dormant")?;
    let [wait, latch, close] = p.scripts[script].root.args.as_slice() else {
        return Err(bad());
    };
    let test = wait.arg(0)?;
    let v = test.arg(0)?;
    let group = latch.arg(0)?;
    let door = close.arg(0)?;
    let Kind::Literal(raw) = group.kind else {
        return Err(bad());
    };
    let volume = fields(&m.scenario.root)
        .block("trigger_volumes")?
        .get(51)
        .ok_or_else(bad)?;
    if !wake.wakes(script)
        || !builtin(wait, "sleep_until", "void", 1)
        || !builtin(test, "volume_test_players", "boolean", 1)
        || !v.named("vol_lake_a_doorcheck")
        || v.kind != Kind::Literal(0x33ffff)
        || map.string_id(fields(volume).u32("name")?) != Some("vol_lake_a_doorcheck")
        || !latch.builtin("device_group_change_only_once_more_set")
        || !group.named("factory_a_middle_buttons")
        || raw as u16 != 8
        || !matches!(latch.arg(1)?.kind,Kind::Literal(x) if x>>24==0)
        || !close.builtin("device_set_position")
        || !door.named("factory_a_middle02")
        || door.kind != Kind::Literal(0x4cffff)
        || close.arg(1)?.kind != Kind::Literal(0)
    {
        return Err(bad());
    }
    Ok(raw)
}

/// Read only placed actors. No placement site after the Wraith objective
/// is reachable just because this reader found the next structure.
pub fn read_storm<R: Read + Seek>(map: &H3Map<R>, mission: &Mission, p: &Program) -> Result<Storm> {
    let bad = || invalid("unexpected Storm placement schedule");
    if map.header().name != "040_voi"
        || map.singleton(crate::FourCc::new("scnr").unwrap())? != mission.scenario.id
    {
        return Err(bad());
    }
    let (marines, mut calls) = start_convoy(p)?;
    let f = &p.scripts[p.script(FACTORY, "dormant")?].root.args;
    for (e, name) in f.get(11..15).ok_or_else(bad)?.iter().zip(FACTORY_A) {
        calls.push(placement(e, name, false)?);
    }
    checkpoint(p, &calls[5..])?;
    let lake = &p.scripts[p.script(LAKE, "dormant")?].root.args;
    let at = |i: usize| lake.get(i).ok_or_else(bad);
    if !at(16)?.builtin("prepare_to_switch_to_zone_set")
        || !at(16)?.arg(0)?.named("faa_lakea_fab")
        || !at(27)?.builtin("game_save")
        || !at(44)?.builtin("sleep_until")
        || !at(44)?
            .arg(0)?
            .arg(0)?
            .arg(0)?
            .named("lakebed_a_covenant_obj/wraith_gate")
    {
        return Err(bad());
    }
    let mut pauses = [0; 3];
    for (i, j) in [20, 22, 24].into_iter().enumerate() {
        let e = at(j)?;
        if !builtin(e, "sleep", "void", 1) {
            return Err(bad());
        }
        pauses[i] = e.arg(0)?.short().filter(|&n| n > 0).ok_or_else(bad)?;
    }
    for (i, name) in [17, 21, 23, 35].into_iter().zip(LAKE_A) {
        calls.push(placement(at(i)?, name, false)?);
    }
    let middle_group = closer(map, mission, p, at(32)?)?;
    let mut members = mission.zone_members(0)?;
    members.extend(mission.zone_members(2)?);
    let actors = read_zone_calls(map, mission, &members, calls, false)?;
    for (i, (s, name)) in actors
        .squads
        .iter()
        .zip(CONVOY.into_iter().chain(FACTORY_A).chain(LAKE_A))
        .enumerate()
    {
        let bsp = match i {
            0..=4 => 0,
            5..=8 => 1,
            _ => 2,
        };
        let vehicle = match i {
            0..=2 => Some("warthog"),
            9 => Some("wraith"),
            10 | 11 => Some("ghost"),
            _ => None,
        };
        let variant = match i {
            1 | 2 => "troop",
            9 => "anti_air",
            _ => "",
        };
        if s.name != name || s.trigger != -1 || s.fireteams.len() != if i == 12 { 2 } else { 1 } {
            return Err(bad());
        }
        for team in &s.fireteams {
            if team
                .loadout
                .vehicle
                .as_ref()
                .map(|v| v.path.rsplit('\\').next().unwrap())
                != vehicle
                || team.loadout.vehicle_variant != variant
                || team.starts.iter().any(|a| {
                    a.bsp != bsp
                        || a.loadout.vehicle.is_some()
                        || !a.loadout.vehicle_variant.is_empty()
                })
            {
                return Err(invalid(format!("different Storm roster for {name}")));
            }
        }
    }
    if marines
        .iter()
        .any(|&n| n as usize > actors.squads[4].fireteams[0].starts.len())
    {
        return Err(bad());
    }
    let settle = wraith::read(map, mission, p, lake, &actors.squads[9])?;
    let convoy = convoy::read(map, mission, p, &actors)?;
    Ok(Storm {
        convoy,
        settle,
        actors,
        marines,
        pauses,
        middle_group,
    })
}
