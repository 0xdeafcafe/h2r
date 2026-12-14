//! Halo's control room. Validate the encounter as a unit before placing
//! either actor. The shield belongs to the carrier, not its passenger.
use super::*;
use crate::campaign::scripts::Program;

#[path = "squads_escape.rs"]
mod escape;

const ACTORS: [(usize, usize, &str); 2] = [
    (7, 260, "monitor_boss_squad"),
    (21, 259, "johnson_boss_squad"),
];

/// Bindings used by the control room and the post-activation handoff.
pub struct ControlRoom {
    /// The two scene actors, solo Arbiter and the mission dispatch count operand.
    pub actors: Allies,
    /// Both tag paths actually tested by the readied predicates.
    pub equipment: [String; 2],
    /// Source cutscene flags in player order, on entry and exit.
    pub flags: [[usize; 4]; 2],
}

fn row(e: &Expr, name: &str, index: usize) -> bool {
    e.named(name) && e.kind == Kind::Literal(((index as u32) << 16) | 0xffff)
}

fn number(e: &Expr, value: u32) -> bool {
    e.short()
        .map_or(e.kind == Kind::Literal(value), |i| i as u32 == value)
}

fn shield(e: &Expr) -> Result<bool> {
    let lt = e.arg(0)?;
    let get = lt.arg(0)?;
    Ok(e.builtin("sleep_until")
        && e.args.len() == 2
        && e.arg(1)?.short() == Some(1)
        && lt.builtin("<")
        && lt.arg(1)?.kind == Kind::Literal(0.2f32.to_bits())
        && get.builtin("object_get_shield")
        && row(get.arg(0)?, "monitor_boss_device", 1340))
}

fn past(e: &Expr) -> Result<bool> {
    Ok(e.builtin("volume_test_players") && row(e.arg(0)?, "tv_boss_past_johnson", 251))
}

impl ControlRoom {
    /// Resolve the handoffs and the actual damage and equipment predicates.
    pub fn read<R: Read + Seek>(map: &H3Map<R>, mission: &Mission, p: &Program) -> Result<Self> {
        let bad = || invalid("unexpected Halo control room flow");
        if map.header().name != "120_halo" {
            return Err(bad());
        }
        let dormant = |name: &str| p.script(name, "dormant");
        let room = &p.scripts[dormant("120_06_control_room")?].root;
        let entry = dormant("cin_halo_johnson")?;
        let exit = dormant("cin_halo_activation")?;
        let boss = p.script("boss", "static")?;
        let b = &p.scripts[boss].root;
        if !room.arg(5)?.builtin("sleep")
            || room.arg(5)?.arg(0)?.short() != Some(30)
            || !room.arg(8)?.wakes(entry)
            || !room.arg(9)?.builtin("sleep_until")
            || !room.arg(9)?.arg(0)?.builtin("script_finished")
            || !room.arg(9)?.arg(0)?.arg(0)?.named("cin_halo_johnson")
            || room.arg(24)?.kind != Kind::Call(boss)
            || !room.arg(27)?.wakes(exit)
        {
            return Err(bad());
        }
        for (i, name, op) in [
            (0, "obj_ziggurat_clear", "objectives_finish_up_to"),
            (1, "obj_halo_set", "objectives_show_up_to"),
        ] {
            let id = dormant(name)?;
            let r = &p.scripts[id].root;
            if !room.arg(11 + i)?.wakes(id)
                || !r.arg(0)?.builtin("sleep")
                || r.arg(0)?.arg(0)?.short() != Some(30)
                || !r.arg(3)?.builtin(op)
                || !number(r.arg(3)?.arg(0)?, i as u32)
            {
                return Err(bad());
            }
        }
        let flags = [[32, 31, 30, 29], [59, 60, 61, 62]];
        for ((script, prefix), players) in
            [(entry, "control_room_player"), (exit, "exit_run_player")]
                .into_iter()
                .zip(flags)
        {
            for (i, index) in players.into_iter().enumerate() {
                let t = p.scripts[script].root.arg(11 + i)?;
                if !t.builtin("object_teleport")
                    || t.arg(0)?.kind != Kind::Call(p.script(&format!("player{i}"), "static")?)
                    || !row(t.arg(1)?, &format!("{prefix}{i}"), index)
                {
                    return Err(bad());
                }
            }
        }
        let restore = p.scripts[exit].root.arg(15)?;
        if !restore.builtin("if")
            || !restore.arg(0)?.builtin("=")
            || !restore.arg(0)?.arg(0)?.builtin("game_insertion_point_get")
            || !number(restore.arg(0)?.arg(1)?, 0)
        {
            return Err(bad());
        }
        for i in 0..4 {
            let grant = restore.arg(1)?.arg(i)?;
            if !grant.builtin("unit_add_equipment")
                || !row(grant.arg(1)?, "post_spark_fight", 9)
                || grant.arg(0)?.kind != Kind::Call(p.script(&format!("player{i}"), "static")?)
            {
                return Err(bad());
            }
        }
        for (e, op, name, index) in [
            (
                p.scripts[entry].root.arg(9)?,
                "device_set_position_immediate",
                "120_halo_large_door03",
                1329,
            ),
            (
                b.arg(2)?,
                "device_set_position_immediate",
                "control_room_door",
                1319,
            ),
            (b.arg(5)?, "object_create_anew", "monitor_boss_device", 1340),
            (
                b.arg(6)?,
                "object_create_anew",
                "monitor_boss_idle_device",
                1342,
            ),
            (b.arg(134)?, "object_destroy", "monitor_boss_device", 1340),
        ] {
            if !e.builtin(op) || !row(e.arg(0)?, name, index) {
                return Err(bad());
            }
        }
        for (i, op, f) in [(41, ">", 0.2f32), (46, ">=", 0.55), (49, ">=", 0.6)] {
            let wait = b.arg(i)?;
            let cmp = wait.arg(0)?;
            if !wait.builtin("sleep_until")
                || wait.args.len() != 2
                || wait.arg(1)?.short() != Some(1)
                || !cmp.builtin(op)
                || !cmp.arg(0)?.builtin("device_get_position")
                || !row(cmp.arg(0)?.arg(0)?, "monitor_boss_device", 1340)
                || cmp.arg(1)?.kind != Kind::Literal(f.to_bits())
            {
                return Err(bad());
            }
        }
        let attach = b.arg(13)?;
        let rider = b.arg(14)?;
        let death = b.arg(78)?;
        if !attach.builtin("objects_attach")
            || !row(attach.arg(0)?, "monitor_boss_device", 1340)
            || !attach.arg(1)?.named("attach_marker")
            || !row(attach.arg(2)?, "monitor_boss_idle_device", 1342)
            || attach.arg(3)?.kind != Kind::Literal(0)
            || !rider.builtin("objects_attach")
            || !row(rider.arg(0)?, "monitor_boss_idle_device", 1342)
            || !rider.arg(1)?.named("attach_marker")
            || !rider.arg(2)?.builtin("ai_get_object")
            || rider.arg(2)?.arg(0)?.kind != Kind::Literal(0x2000_0104)
            || !rider.arg(3)?.named("body")
            || !death.builtin("damage_object_effect")
            || !death
                .arg(0)?
                .named(r"objects\weapons\damage_effects\johnson_dies_at_the_end")
            || !death.arg(1)?.builtin("ai_get_object")
            || death.arg(1)?.arg(0)?.kind != Kind::Literal(0x2000_0103)
        {
            return Err(bad());
        }
        for (i, position) in [(40, 0.8f32), (63, 0.9), (81, 1.)] {
            let set = b.arg(i)?;
            if !set.builtin("device_set_position")
                || !row(set.arg(0)?, "monitor_boss_device", 1340)
                || set.arg(1)?.kind != Kind::Literal(position.to_bits())
            {
                return Err(bad());
            }
        }
        for (i, ticks) in [
            (54, 100),
            (55, 35),
            (60, 85),
            (75, 15),
            (95, 20),
            (111, 20),
            (128, 90),
            (130, 30),
            (133, 1),
            (137, 180),
        ] {
            if !b.arg(i)?.builtin("sleep") || !number(b.arg(i)?.arg(0)?, ticks) {
                return Err(bad());
            }
        }
        for i in [88, 104, 121] {
            if !shield(b.arg(i)?)? {
                return Err(bad());
            }
        }
        for i in [97, 113] {
            let reset = b.arg(i)?;
            if !reset.builtin("object_set_shield")
                || !row(reset.arg(0)?, "monitor_boss_device", 1340)
                || reset.arg(1)?.kind != Kind::Literal(1f32.to_bits())
            {
                return Err(bad());
            }
        }
        let near = b.arg(68)?;
        if !near.builtin("sleep_until")
            || near.args.len() != 2
            || !near.arg(0)?.builtin("or")
            || !past(near.arg(0)?.arg(1)?)?
            || !near.arg(0)?.arg(0)?.builtin("and")
            || !b.arg(79)?.builtin("sleep_until")
            || !past(b.arg(79)?.arg(0)?)?
            || !number(b.arg(79)?.arg(2)?, 90)
        {
            return Err(bad());
        }
        for (j, op, f) in [(0, ">", 0f32), (1, "<", 2f32)] {
            let test = near.arg(0)?.arg(0)?.arg(j)?;
            if !test.builtin(op)
                || test.arg(1)?.kind != Kind::Literal(f.to_bits())
                || !test.arg(0)?.builtin("objects_distance_to_object")
                || !test.arg(0)?.arg(0)?.builtin("players")
                || !test.arg(0)?.arg(1)?.builtin("ai_get_object")
                || !test.arg(0)?.arg(1)?.arg(0)?.named("johnson_boss_ai")
            {
                return Err(bad());
            }
        }
        let mut equipment = [String::new(), String::new()];
        for i in [70, 80] {
            let wait = b.arg(i)?;
            let tests = wait.arg(0)?;
            if !wait.builtin("sleep_until")
                || wait.arg(1)?.short() != Some(1)
                || !number(wait.arg(2)?, 180)
                || !tests.builtin("or")
                || tests.args.len() != 9
                || !past(tests.arg(8)?)?
            {
                return Err(bad());
            }
            for (k, datum) in [0xf4df_1369, 0xf9c6_1850].into_iter().enumerate() {
                let path = map.tag_name(TagId(datum)).ok_or_else(bad)?;
                for j in 0..4 {
                    let test = tests.arg(4 * k + j)?;
                    if !test.builtin("unit_has_weapon_readied")
                        || !test.arg(0)?.builtin("unit")
                        || test.arg(0)?.arg(0)?.kind
                            != Kind::Call(p.script(&format!("player{j}"), "static")?)
                        || test.arg(1)?.kind != Kind::Literal(datum)
                        || !test.arg(1)?.named(&format!("{path}.weapon"))
                    {
                        return Err(bad());
                    }
                }
                equipment[k] = path.into();
            }
        }
        let mut calls = Vec::new();
        for (at, s, name) in ACTORS {
            let e = b.arg(at)?;
            if !e.builtin("ai_place")
                || e.args.len() != 1
                || !e.arg(0)?.named(name)
                || e.arg(0)?.kind != Kind::Literal(0x2000_0000 | s as u32)
            {
                return Err(bad());
            }
            calls.push((s, Condition::Always, e.id));
        }
        let mut actors = read_zone_calls(map, mission, &mission.zone_members(2)?, calls, false)?;
        for (s, (_, _, name)) in actors.squads.iter().zip(ACTORS) {
            let [team] = s.fireteams.as_slice() else {
                return Err(bad());
            };
            let [start] = team.starts.as_slice() else {
                return Err(bad());
            };
            if s.name != name
                || s.parent != -1
                || s.team != 0
                || s.zone != -1
                || s.objective != -1
                || start.bsp != 5
                || start.script != -1
            {
                return Err(bad());
            }
        }
        escape::append(map, mission, p, &mut actors)?;
        Ok(Self {
            actors,
            equipment,
            flags,
        })
    }
}

/// Source actors needed alongside the summit once the room is linked.
pub fn read_control_room<R: Read + Seek>(map: &H3Map<R>, mission: &Mission) -> Result<Allies> {
    Ok(ControlRoom::read(map, mission, &Program::read(&mission.scenario.root)?)?.actors)
}
