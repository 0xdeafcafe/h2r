//! Mission dispatch, Factory Arm B and Lakebed A run on separate threads.
//! The two Lakebed save threads also poll independently of the objectives.
use super::*;
use h3_map::campaign::transition::SafeSave;

pub(super) const FB_CONTROL: &str = "g_fb_obj_control";
pub(super) const LA_CONTROL: &str = "g_la_obj_control";

pub(super) fn dormant(scripts: &mut Block, name: &str, begin: usize) -> Result<u32> {
    let at = scripts.bytes.len();
    scripts.bytes.resize(at + 0x28, 0);
    name32(scripts, at, name)?;
    scripts
        .put_u16(at + 0x20, 1)
        .put_u16(at + 0x22, 4)
        .put_u32(at + 0x24, fade::datum(begin));
    Ok((at / 0x28) as u32)
}

fn safe_save(
    nodes: &mut fade::Syntax,
    scripts: &mut Block,
    previous: usize,
    request: &SafeSave,
) -> Result<usize> {
    let (begin, head) = nodes.typed_call(0, "begin", 4);
    let (wait, args) = nodes.typed_call(21, "sleep_until", 4);
    // Xbox H2 descriptor 585 is the boolean safety predicate, with no arguments.
    let (test, _) = nodes.typed_call(585, "game_safe_to_save", 5);
    let ticks = nodes.push(7, 7, 9, u32::MAX, request.interval as u32);
    let (save, _) = nodes.typed_call(588, "game_save", 4);
    nodes.link(head, wait);
    nodes.link(args, test);
    nodes.link(test, ticks);
    nodes.link(wait, save);
    let index = dormant(scripts, &request.name, begin)?;
    Ok(fade::wake(nodes, previous, &request.name, index))
}

// Each group is one sleep_until with an OR, including the three-way
// approach to tv_la_01. All source volume ordinals survive conversion.
fn any_entrance<const N: usize>(
    nodes: &mut fade::Syntax,
    previous: usize,
    names: &[&str],
    arms: [&str; N],
    source: &[Wait; N],
) -> Result<usize> {
    let (sleep, head) = nodes.typed_call(21, "sleep_until", 4);
    let (either, mut tail) = nodes.typed_call(6, "or", 5);
    let first = &source[0];
    for (name, wait) in arms.into_iter().zip(source) {
        if names.get(wait.volume).copied() != Some(name)
            || (wait.expression, wait.interval) != (first.expression, first.interval)
        {
            return Err(invalid(format!("inconsistent Lakebed A entrance {name}")));
        }
        let volume =
            i16::try_from(wait.volume).map_err(|_| invalid("Lakebed A trigger overflow"))?;
        let test = checkpoint::volume_test(nodes, (name, volume as u16));
        nodes.link(tail, test);
        tail = test;
    }
    let ticks = nodes.push(7, 7, 9, u32::MAX, first.interval as u32);
    nodes.link(head, either);
    nodes.link(either, ticks);
    nodes.link(previous, sleep);
    Ok(sleep)
}

pub(super) fn append(
    nodes: &mut fade::Syntax,
    scripts: &mut Block,
    names: &[&str],
    previous: usize,
    plan: &Warehouse,
    slot: u32,
    lake_a: bool,
    room: Option<&actors::Room<'_>>,
) -> Result<Option<usize>> {
    let entrance = checkpoint::volume_wait(
        nodes,
        previous,
        names,
        "tv_enc_factory_arm_b",
        &plan.factory.dispatch,
    )?;
    let (begin, head) = nodes.typed_call(0, "begin", 4);
    let head = actors::wave(nodes, scripts, head, room, FloodWave::Factory, slot - 3)?;
    // The final Factory assignment wakes Lakebed A's Flood before saving.
    let (last, earlier) = plan.factory.objectives.split_last()
        .ok_or_else(|| invalid("missing Factory objectives"))?;
    if last.value != 7 || !last.save {
        return Err(invalid("expected a checkpoint at Factory objective seven"));
    }
    let tail = checkpoint::objectives(
        nodes,
        head,
        earlier,
        FB_CONTROL,
        slot,
        names,
        None,
    )?;
    let tail = checkpoint::volume_wait(nodes, tail, names, &last.name, &last.gate)?;
    let tail = checkpoint::objective(nodes, tail, FB_CONTROL, slot, last.value, false);
    let tail = actors::wave(nodes, scripts, tail, room, FloodWave::LakeA, slot - 3)?;
    let (save, _) = nodes.typed_call(588, "game_save", 4);
    nodes.link(tail, save);
    let index = dormant(scripts, "enc_factory_arm_b", begin)?;
    let wake = fade::wake(nodes, entrance, "enc_factory_arm_b", index);
    if !lake_a {
        return Ok(None);
    }
    let lake = &plan.lake_a;
    let entrance = any_entrance(
        nodes,
        wake,
        names,
        ["tv_enc_lakebed_a_01", "tv_enc_lakebed_a_02"],
        &lake.dispatch,
    )?;
    let (begin, head) = nodes.typed_call(0, "begin", 4);
    let head = if let Some(combat) = room.and_then(|r| r.combat.as_ref()) {
        combat.lakebed(nodes, scripts, head, slot + 1)?
    } else { head };
    let index = dormant(scripts, "enc_lakebed_a", begin)?;
    let lake_a_wake = fade::wake(nodes, entrance, "enc_lakebed_a", index);
    let gate = any_entrance(
        nodes,
        head,
        names,
        ["tv_la_01a", "tv_la_01b", "tv_la_01c"],
        &lake.first,
    )?;
    let mut tail = checkpoint::objective(nodes, gate, LA_CONTROL, slot + 1, 1, false);
    for step in &lake.rest {
        tail = checkpoint::objectives(
            nodes,
            tail,
            std::slice::from_ref(step),
            LA_CONTROL,
            slot + 1,
            names,
            None,
        )?;
        if let Some(save) = lake.saves.iter().find(|s| s.after == step.value) {
            tail = safe_save(nodes, scripts, tail, save)?;
        }
    }
    Ok(Some(lake_a_wake))
}
