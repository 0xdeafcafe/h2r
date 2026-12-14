//! Common Halo 2 bytecode for independent opening and checkpoint threads.
use super::{BSP, BSPS, Block, FixupKind, Geometry, Result, Switch, fade, invalid, name32};
use crate::scenario::object_type;
use map::scenario_layout::{OBJECT_NAME_STRIDE, OBJECT_NAMES};

pub(super) fn table(root: &Block, offset: u32, stride: usize) -> Result<&[u8]> {
    if let Some(FixupKind::Block { count, child }) = root
        .fixups
        .iter()
        .find(|f| f.offset == offset)
        .map(|f| &f.kind)
        && child.bytes.len() == *count as usize * stride
    {
        return Ok(&child.bytes);
    }
    Err(invalid(format!("missing campaign block {offset:#x}")))
}

pub(super) fn word(row: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([row[at], row[at + 1]])
}

// slots::overlap has already matched every target member and tag to the
// descriptor. Every alternate commit must enter the first destination slot.
pub(super) fn entry_ready(
    root: &Block,
    expected: &Switch,
    steps: &[(&Switch, &Geometry)],
) -> Result<bool> {
    let Some(&(step, geometry)) = steps.first() else {
        return Ok(false);
    };
    let rows = table(root, 0x130, 14)?;
    if (step.from, step.to) != (expected.from, expected.to)
        || step.members != expected.members
        || !geometry
            .members
            .iter()
            .map(|m| &m.source)
            .eq(&expected.members)
        || step.prepare != expected.prepare
        || step.commit != expected.commit
        || table(root, BSPS, BSP)?.len() < 2 * BSP
        || !commits_installed(rows, expected.commit.iter().map(|entry| entry.volume))
    {
        return Err(invalid("missing or unlinked campaign entry switch"));
    }
    Ok(true)
}

pub(super) fn commits_installed(rows: &[u8], volumes: impl Iterator<Item = usize>) -> bool {
    let mut volumes = volumes.peekable();
    volumes.peek().is_some()
        && volumes.all(|volume| {
            rows.chunks_exact(14)
                .any(|r| usize::from(word(r, 0)) == volume && word(r, 2) == 0 && word(r, 4) == 1)
        })
}

pub(super) fn delay(nodes: &mut fade::Syntax, tail: usize, ticks: i16) -> usize {
    let (call, head) = nodes.typed_call(19, "sleep", 4);
    let arg = nodes.push(7, 7, 9, u32::MAX, ticks as u32);
    nodes.link(tail, call);
    nodes.link(head, arg);
    call
}

pub(super) fn save(nodes: &mut fade::Syntax, tail: usize) -> usize {
    let (call, _) = nodes.typed_call(588, "game_save", 4);
    nodes.link(tail, call);
    call
}

pub(super) fn zero_shorts(nodes: &mut fade::Syntax, globals: &mut Block, names: &[&str]) -> Result<()> {
    for &name in names {
        let at = globals.bytes.len();
        globals.bytes.resize(at + 0x28, 0);
        name32(globals, at, name)?;
        let init = nodes.push(7, 7, 9, u32::MAX, 0);
        globals
            .put_u16(at + 0x20, 7)
            .put_u32(at + 0x24, fade::datum(init));
    }
    Ok(())
}

pub(super) fn title_checkpoint(nodes: &mut fade::Syntax, mut tail: usize, waits: &[Vec<i16>; 2]) {
    for &ticks in &waits[0] {
        tail = delay(nodes, tail, ticks)
    }
    for (id, name, value) in [
        (474, "player_enable_input", 1),
        (475, "player_disable_movement", 0),
    ] {
        let (call, head) = nodes.typed_call(id, name, 4);
        let arg = nodes.push(5, 5, 9, u32::MAX, value);
        nodes.link(tail, call);
        nodes.link(head, arg);
        tail = call;
    }
    for &ticks in &waits[1] {
        tail = delay(nodes, tail, ticks)
    }
    save(nodes, tail);
}

pub(super) fn first_objective(nodes: &mut fade::Syntax, ticks: i16) -> usize {
    let (objective, head) = nodes.typed_call(0, "begin", 4);
    let ready = delay(nodes, head, ticks);
    let (reveal, args) = nodes.typed_call(751, "objectives_show_up_to", 4);
    let first = nodes.push(8, 8, 9, u32::MAX, 0);
    nodes.link(ready, reveal);
    nodes.link(args, first);
    objective
}

pub(super) fn resident(nodes: &mut fade::Syntax, tail: usize, interval: i16) -> usize {
    resident_section(nodes, tail, 1, interval)
}

pub(super) fn resident_section(nodes: &mut fade::Syntax, tail: usize, target: u32, interval: i16) -> usize {
    // A nearby player does not imply that the destination is already live.
    let (gate, head) = nodes.typed_call(21, "sleep_until", 4);
    let (test, args) = nodes.typed_call(13, "=", 5);
    let (current, _) = nodes.typed_call(510, "structure_bsp_index", 7);
    let section = nodes.push(7, 7, 9, u32::MAX, target);
    let poll = nodes.push(7, 7, 9, u32::MAX, interval as u32);
    nodes.link(tail, gate);
    nodes.link(head, test);
    nodes.link(args, current);
    nodes.link(current, section);
    nodes.link(test, poll);
    gate
}

pub(super) fn require_machine(root: &Block, index: usize, name: &str) -> Result<()> {
    require_object(root, index, name, object_type::MACHINE)
}

pub(super) fn require_object(root: &Block, index: usize, name: &str, expected: u8) -> Result<()> {
    let door = table(root, OBJECT_NAMES, OBJECT_NAME_STRIDE as usize)?
        .chunks_exact(OBJECT_NAME_STRIDE as usize)
        .nth(index)
        .ok_or_else(|| invalid("missing device name"))?;
    if name.len() >= 32
        || !door.starts_with(name.as_bytes())
        || door[name.len()] != 0
        || word(door, 0x20) != u16::from(expected)
        || word(door, 0x22) == u16::MAX
    {
        return Err(invalid(format!(
            "unbound campaign object {name} at {index}"
        )));
    }

    Ok(())
}

pub(super) fn call(n: &mut fade::Syntax, op: u16, name: &str, ty: u16, args: &[usize]) -> usize {
    let (id, mut head) = n.typed_call(op, name, ty);
    for &arg in args {
        n.link(head, arg);
        head = arg;
    }
    id
}
pub(super) fn action(n: &mut fade::Syntax, prev: usize, op: u16, name: &str, args: &[usize]) -> usize {
    let node = call(n, op, name, 4, args);
    n.link(prev, node);
    node
}

pub(super) fn append_scripts(
    scripts: &mut Block,
    definitions: Vec<(&str, u16, usize)>,
) -> Result<()> {
    for (name, kind, entry) in definitions {
        let at = scripts.bytes.len();
        scripts.bytes.resize(at + 0x28, 0);
        name32(scripts, at, name)?;
        scripts
            .put_u16(at + 0x20, kind)
            .put_u16(at + 0x22, 4)
            .put_u32(at + 0x24, fade::datum(entry));
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn entry_requires_all_alternative_commit_volumes_into_slot_one() {
    let mut rows = [0xff; 3 * 14];
    for (row, volume) in rows.chunks_exact_mut(14).zip([3, 1, 2]) {
        row[..6].copy_from_slice(&[volume, 0, 0, 0, 1, 0]);
    }
    assert!(commits_installed(&rows, 1..=3));
    assert!(commits_installed(&rows, std::iter::once(1)));
    assert!(!commits_installed(&rows, std::iter::empty()));
    assert!(!commits_installed(&rows[14..], 1..=3));
    rows[4] = 2;
    assert!(!commits_installed(&rows, 1..=3));
    rows[4] = 1;
    rows[2] = 2;
    assert!(!commits_installed(&rows, 1..=3));
}
