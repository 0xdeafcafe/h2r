//! The last encounter dispatches a separate waiter. Entering the ship
//! requests a checkpoint. Only activating its switch can finish the level.
use super::*;

/// Final playable section of Floodgate and its retail, non-playtest exit.
#[derive(Debug)]
pub struct Floodship {
    /// Automatic change from Lakebed A into the ship.
    pub switch: Switch,
    /// Player volume and polling interval that wake the ship encounter.
    pub dispatch: Wait,
    /// Original device-group datum. The scenario preserves group order.
    pub group: u32,
    /// Object name of the control that writes the group.
    pub control: usize,
    /// Last objective completed on activation of the Cortana control.
    pub objective: u32,
    /// Sleeps in gs_disable_zone_volumes and the lead-in to fade_out.
    pub before_fade: [i16; 3],
    /// Duration of the fade to black in simulation ticks.
    pub fade_ticks: i16,
    /// Sleeps after fade_out, after camera setup, and around the outro.
    pub after_fade: [i16; 4],
}

use super::ending::{body, exit, sleep};

fn device<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    switch: &Switch,
    wait: &Expr,
) -> Result<(u32, usize)> {
    let bad = || invalid("expected the Floodship one-shot Cortana control");
    let [test] = wait.args.as_slice() else {
        return Err(bad());
    };
    let [get, zero] = test.args.as_slice() else {
        return Err(bad());
    };
    let [token] = get.args.as_slice() else {
        return Err(bad());
    };
    let Kind::Literal(group) = token.kind else {
        return Err(bad());
    };
    // The low word is a scenario index, unlike a trigger-volume operand.
    let index = group & 0xffff;
    if !wait.builtin("sleep_until")
        || !test.builtin(">")
        || !get.builtin("device_group_get")
        || get.ty != "real"
        || token.ty != "device_group"
        || !token.named("dg_cortana")
        || group >> 16 != (0xe564 + index) & 0xffff
        || zero.ty != "real"
        || zero.kind != Kind::Literal(0)
    {
        return Err(bad());
    }
    let root = fields(&mission.scenario.root);
    let row = root
        .block("device_groups")?
        .get(index as usize)
        .ok_or_else(bad)?;
    if row.text("name").as_deref() != Some("dg_cortana")
        || row.float("initial_value") != Some(0.0)
        || row.int("flags") != Some(1)
    {
        return Err(bad());
    }
    let mut names = root
        .block("object_names")?
        .iter()
        .enumerate()
        .filter(|(_, n)| n.text("name").as_deref() == Some("sw_cortana"));
    let (Some((control, name)), None) = (names.next(), names.next()) else {
        return Err(bad());
    };
    let at = usize::try_from(fields(name).int("placement_index")?).map_err(|_| bad())?;
    let c = fields(root.block("controls")?.get(at).ok_or_else(bad)?);
    let palette = usize::try_from(c.int("palette_index")?).map_err(|_| bad())?;
    let target = root
        .block("control_palette")?
        .get(palette)
        .ok_or_else(bad)?;
    let tag = crate::campaign::reference(map, target, "control", "ctrl")?;
    let bsp = u32::try_from(c.int("origin_bsp_index")?).map_err(|_| bad())?;
    let mask = 1u32.checked_shl(bsp).ok_or_else(bad)?;
    if name.enum_name("type") != Some("control")
        || c.int("name_index")? != control as i64
        || c.int("placement_flags")? != 0
        || c.int("power_group_index")? != -1
        || c.int("position_group_index")? != i64::from(index)
        || c.int("device_flags")? != 4
        || c.int("control_flags")? != 1
        || c.int("can_attach_to_bsp_flags")? != i64::from(mask)
        || switch.to_mask & mask == 0
        || map.tag_name(tag)
            != Some(
                r"objects\device_machines\controls\invisible_switch\050_floodvoi_invisible_switch",
            )
    {
        return Err(bad());
    }
    Ok((group, control))
}

pub(super) fn read<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    program: &Program,
    main: &[Expr],
    insertion: usize,
    lake: &LakebedA,
    switch: Switch,
) -> Result<Floodship> {
    let encounter = program.script("enc_floodship", "dormant")?;
    let won = program.script("050_floodvoi_mission_won", "dormant")?;
    let (gate, test) = dispatch(main, insertion, lake.encounter, encounter, 6)?;
    let dispatch = player_wait(
        map,
        fields(&mission.scenario.root).block("trigger_volumes")?,
        gate,
        test,
        "tv_enc_floodship",
    )?;
    let slot = control(program, "g_fs_obj_control")?;
    let set = |e: &Expr| {
        e.builtin("set")
            && matches!(e.args.as_slice(), [lhs, rhs] if lhs.kind == Kind::Global(slot) && rhs.short() == Some(1))
    };
    let bad = || invalid("unexpected Floodship encounter");
    let [wake, first, effects @ .., last, save] = program.scripts[encounter].root.args.as_slice()
    else {
        return Err(bad());
    };
    let names = [
        "chapter_booger",
        "fs_gravemind_01",
        "fs_gravemind_02",
        "sc_fs_music",
        "sc_fs_music02",
    ];
    if switch.from != lake.switch.to
        || !wake.wakes(won)
        || !set(first)
        || !set(last)
        || !save.builtin("game_save")
        || effects.len() != names.len()
    {
        return Err(bad());
    }
    for (e, name) in effects.iter().zip(names) {
        if !e.wakes(program.script(name, "dormant")?) {
            return Err(bad());
        }
    }
    let bad = || invalid("unexpected Floodship mission completion");
    let [
        wait,
        telemetry,
        finish,
        disable,
        fade,
        award,
        erase,
        zone,
        _,
        _,
        _,
        _,
        _,
        pause,
        outro,
        _,
        _,
        _,
        resume,
        end,
    ] = program.scripts[won].root.args.as_slice()
    else {
        return Err(bad());
    };
    let (group, control) = device(map, mission, &switch, wait)?;
    if !telemetry.builtin("data_mine_set_mission_segment")
        || !finish.builtin("objectives_finish_up_to")
        || !matches!(finish.args.as_slice(), [x] if x.ty == "long" && x.kind == Kind::Literal(1))
        || !award.builtin("game_award_level_complete_achievements")
        || !erase.builtin("ai_erase_all")
        || !zone.builtin("switch_zone_set")
        || !zone.arg(0)?.named("set_cin_outro")
        || !outro.builtin("if")
        || !outro.arg(0)?.named("g_play_cinematics")
    {
        return Err(bad());
    }
    let [disabled] = body(program, disable, "gs_disable_zone_volumes")? else {
        return Err(bad());
    };
    let [lead, pre, fade_ticks, settle] = super::ending::fade(program, fade)?;
    exit(program, end)?;
    Ok(Floodship {
        switch,
        dispatch,
        group,
        control,
        objective: 1,
        before_fade: [sleep(disabled)?, lead, pre],
        fade_ticks,
        after_fade: [fade_ticks, settle, sleep(pause)?, sleep(resume)?],
    })
}
