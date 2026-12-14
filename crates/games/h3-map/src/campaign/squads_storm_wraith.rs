//! Bind the exclusive vehicle task for the anti-air Wraith. Counting
//! Brutes would trap dismounted survivors in the task.
use super::*;
use crate::tag::Value;

pub(super) fn read<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    program: &Program,
    lake: &[Expr],
    squad: &Squad,
) -> Result<i16> {
    let bad = || invalid("unexpected Storm Wraith task or platform checkpoint");
    let scenario = fields(&mission.scenario.root);
    let obj = scenario.block("ai_objectives")?.get(5).ok_or_else(bad)?;
    let gate = fields(obj).block("tasks")?.get(6).ok_or_else(bad)?;
    let groups = scenario.block("squad_groups")?;
    if map.string_id(fields(obj).u32("name")?) != Some("lakebed_a_covenant_obj")
        || map.string_id(fields(gate).u32("name")?) != Some("wraith_gate")
        || gate.int("flags") != Some(4)
        || gate.int("filter_flags") != Some(1)
        || gate.enum_name("filter") != Some("wraith")
        || gate.int("squad_group_filter_index") != Some(9)
        || gate.int("parent_index") != Some(-1)
        || gate.int("script_index") != Some(-1)
        || gate.int("inhibit_on_difficulty") != Some(0)
        || gate.int("inhibit_groups") != Some(0)
        || gate.int("lifetime_count") != Some(0)
        || gate.int("maximum_body_count") != Some(0)
        || gate.float("minimum_strength") != Some(0.0)
        || !matches!(gate.get("capacity"),Some(Value::Ints(row)) if row.as_slice()==[0,0])
        || !fields(gate).block("activation_script")?.is_empty()
        || groups.get(9).and_then(|g| g.text("name")).as_deref() != Some("lakebed_a_wraiths")
        || groups.iter().any(|g| g.int("parent_index") == Some(9))
    {
        return Err(bad());
    }
    // Squad 18 is a second, unused definition. Refuse to omit a crew
    // if another placement site or a new child group appears.
    let members = scenario
        .block("squads")?
        .iter()
        .enumerate()
        .filter(|(_, s)| s.int("parent_squad_group_index") == Some(9))
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    if members != [17, 18]
        || squad.index != 17
        || squad.objective != 5
        || squad.task != -1
        || squad.fireteams[0].count != 2
        || squad.fireteams[0].starts.len() != 2
        || !squad.fireteams[0]
            .starts
            .iter()
            .map(|s| (s.name.as_str(), s.seat))
            .eq([("driver01", 3), ("gunner01", 2)])
        || fields(&scenario.block("squads")?[18]).u32("flags")? & 16 != 0
    {
        return Err(bad());
    }
    let placed = program
        .scripts
        .iter()
        .flat_map(|s| s.root.walk())
        .filter(|e| {
            e.builtin("ai_place")
                && e.args
                    .first()
                    .is_some_and(|a| matches!(a.kind, Kind::Literal(0x2000_0011 | 0x2000_0012)))
        })
        .map(|e| e.id)
        .collect::<Vec<_>>();
    if placed != [squad.expression] {
        return Err(bad());
    }
    let Some([wait, _, _, _, finished, _, clear, close, delay, save, ..]) = lake.get(44..) else {
        return Err(bad());
    };
    let compare = wait.arg(0)?;
    let count = compare.arg(0)?;
    let not = clear.arg(0)?;
    let test = not.arg(0)?;
    let volume = scenario.block("trigger_volumes")?.get(67).ok_or_else(bad)?;
    if !builtin(wait, "sleep_until", "void", 1)
        || !compare.builtin("<=")
        || compare.arg(1)?.short() != Some(0)
        || !count.builtin("ai_task_count")
        || count.arg(0)?.kind != Kind::Literal(0xa0060005)
        || !finished.wakes(program.script("objective_1_clear", "dormant")?)
        || !builtin(clear, "sleep_until", "void", 1)
        || !not.builtin("not")
        || !test.builtin("volume_test_players")
        || test.arg(0)?.kind != Kind::Literal(0x0043_ffff)
        || map.string_id(fields(volume).u32("name")?) != Some("vol_lakebed_a_platform")
        || !close.builtin("device_set_position")
        || !close.arg(0)?.named("lakebed_a_entry_door")
        || close.arg(0)?.kind != Kind::Literal(0x0032_ffff)
        || close.arg(1)?.kind != Kind::Literal(0)
        || !builtin(delay, "sleep", "void", 1)
        || !builtin(save, "game_save", "void", 0)
    {
        return Err(bad());
    }
    delay
        .arg(0)?
        .short()
        .filter(|&ticks| ticks > 0)
        .ok_or_else(bad)
}
