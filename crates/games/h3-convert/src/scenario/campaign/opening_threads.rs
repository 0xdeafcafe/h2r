//! Common Halo 2 bytecode for independent opening and checkpoint threads.
use super::{BSP, BSPS, Block, FixupKind, Geometry, Result, Switch, fade, invalid, name32};
use crate::scenario::object_type;
use map::scenario_layout::{OBJECT_NAME_STRIDE, OBJECT_NAMES};

fn table(root: &Block, offset: u32, stride: usize) -> Result<&[u8]> {
    if let Some(FixupKind::Block { count, child }) =
        root.fixups.iter().find(|f| f.offset == offset).map(|f| &f.kind)
        && child.bytes.len() == *count as usize * stride
    {
        return Ok(&child.bytes);
    }
    Err(invalid(format!("missing campaign block {offset:#x}")))
}

fn word(row: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([row[at], row[at + 1]])
}

// slots::overlap has already matched every target member and tag to the
// descriptor. Require the exact authored commit and its installed row.
pub(super) fn entry_ready(root: &Block, expected: &Switch, steps: &[(&Switch, &Geometry)]) -> Result<bool> {
    let Some(&(step, geometry)) = steps.first() else {
        return Ok(false);
    };
    if (step.from, step.to) != (expected.from, expected.to)
        || step.members != expected.members
        || !geometry.members.iter().map(|m| &m.source).eq(&expected.members)
        || expected.commit.len() != 1
        || step.prepare != expected.prepare
        || step.commit != expected.commit
        || table(root, BSPS, BSP)?.len() < 2 * BSP
        || !table(root, 0x130, 14)?
            .chunks_exact(14)
            .any(|r| usize::from(word(r, 0)) == expected.commit[0].volume && word(r, 2) == 0 && word(r, 4) == 1)
    {
        return Err(invalid("missing or unlinked campaign entry switch"));
    }
    Ok(true)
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

pub(super) fn resident(nodes: &mut fade::Syntax, tail: usize, interval: i16) -> usize {
    // A nearby player does not imply that section 1 is already live.
    let (gate, head) = nodes.typed_call(21, "sleep_until", 4);
    let (test, args) = nodes.typed_call(13, "=", 5);
    let (current, _) = nodes.typed_call(510, "structure_bsp_index", 7);
    let section = nodes.push(7, 7, 9, u32::MAX, 1);
    let poll = nodes.push(7, 7, 9, u32::MAX, interval as u32);
    nodes.link(tail, gate);
    nodes.link(head, test);
    nodes.link(args, current);
    nodes.link(current, section);
    nodes.link(test, poll);
    gate
}

pub(super) fn require_machine(root: &Block, index: usize, name: &str) -> Result<()> {
    let door = table(root, OBJECT_NAMES, OBJECT_NAME_STRIDE as usize)?
        .chunks_exact(OBJECT_NAME_STRIDE as usize)
        .nth(index)
        .ok_or_else(|| invalid("missing device name"))?;
    if name.len() >= 32
        || !door.starts_with(name.as_bytes())
        || door[name.len()] != 0
        || word(door, 0x20) != u16::from(object_type::MACHINE)
        || word(door, 0x22) == u16::MAX
    {
        return Err(invalid(format!("unbound campaign device {name}")));
    }

    Ok(())
}

pub(super) fn append_scripts(scripts: &mut Block, definitions: Vec<(&str, u16, usize)>) -> Result<()> {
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
