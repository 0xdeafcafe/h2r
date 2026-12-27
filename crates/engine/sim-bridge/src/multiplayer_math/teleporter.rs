//! The teleporters: whether an exit is blocked, which players stand at an
//! entrance, and one teleport's update.

use super::cpu::*;
use engine::objectives::NETGAME_FLAG_STRIDE;
use runtime::{CpuAbi, Guest};
use sim_tags::{generated::layout::Scnr, netpoint::NetpointPose};

const PLAYERS: u32 = 0x004e_8c24;
const OBJECTS: u32 = 0x004e_0300;
const GAME_GLOBALS: u32 = 0x004e_034c;
const SCENARIO: u32 = 0x004e_0350;
const TAGS: u32 = 0x004e_3b44;
const CLOCK: u32 = 0x0051_0c54;
const ORIGIN: u32 = 0x0046_87b0;
const HALF: u32 = 0x0045_dbbc;
const REACH: u32 = 0x0045_dc20;
const PLAYER_SIZE: u32 = 0x21c;

const CHKSTK: u32 = 0x0032_0560;
const LOCATE: u32 = 0x000d_f5f0;
const TEST_PILL: u32 = 0x0016_a440;
const TEST_EXIT: u32 = 0x0024_5ef0;
const DAMAGE: u32 = 0x000a_7840;
const NEXT_PLAYER: u32 = 0x0019_f300;
const UNIT_CENTER: u32 = 0x000b_9dd0;
const BLOCKED: u32 = 0x0019_cb90;
const POST_EVENT: u32 = 0x0019_eb90;
const FACE_CAMERA: u32 = 0x0003_0bf0;
const DETACH: u32 = 0x000b_9a50;
const MOVE_OBJECT: u32 = 0x000b_75a0;
const PLAYER_SOUND: u32 = 0x0018_74b0;
const BLOCKED_EVENT: u32 = 0x0019_ca10;
const KILL: u32 = 0x000a_8aa0;

/// The frame `blocked` allocates through `_chkstk`.
const FRAME: u32 = 0xb85c;

/// `movss xmm, [a]`.
fn load(c: &mut CpuAbi, g: &Guest, r: usize, addr: u32) -> Fault {
    load_ss(c, r, g.u32(addr)?);
    Ok(())
}

pub(super) fn blocked(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = FRAME;
    g.call(c, CHKSTK, 0x0019_cb9a)
}

fn locate_exit(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 0xb860))?;
    c.ecx = g.u32(PLAYERS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, PLAYER_SIZE);
    push(c, g, c.ebx)?;
    c.ebx = g.u32(at(c.ecx, 0x44))?;
    c.ecx = g.u32(SCENARIO)?;
    c.eax = add(c, c.eax, c.ebx);
    push(c, g, c.ebp)?;
    push(c, g, c.esi)?;
    c.esi = c.eax;
    c.eax = g.u32(at(c.edx, 4))?;
    c.edx = g.u32(Scnr::NETGAME_FLAGS.at(c.ecx))?;
    c.eax = shl(c, c.eax, 5);
    c.ebp = g.u32(at(c.eax, c.edx.wrapping_add(4)))?;
    c.ebx = g.u32(at(c.eax, c.edx.wrapping_add(8)))?;
    c.eax = add(c, c.eax, c.edx);
    push(c, g, c.edi)?;
    c.edi = g.u32(c.eax)?;
    c.edx = at(c.esp, 0x10);
    push(c, g, c.edx)?;
    c.eax = at(c.esp, 0x18);
    push(c, g, c.eax)?;
    c.eax = g.u32(at(c.esi, 0x2c))?;
    c.ecx = at(c.esp, 0x20);
    g.call(c, LOCATE, 0x0019_cbf1)
}

fn test_pill(c: &mut CpuAbi, g: &mut Guest) -> Step {
    load(c, g, 0, at(c.esp, 0x14))?;
    mulss(c, 0x0019_cbf7, 0, g.u32(HALF)?)?;
    addss(c, 0x0019_cbff, 0, g.u32(at(c.esp, 0x10))?)?;
    c.eax = g.u32(at(c.esp, 0x10))?;
    g.set_u32(at(c.esp, 0x2c), c.ebx)?;
    load(c, g, 1, at(c.esp, 0x2c))?;
    c.ecx = at(c.esp, 0x64);
    push(c, g, c.ecx)?;
    c.ecx = g.u32(at(c.esp, 0x18))?;
    push(c, g, u32::MAX)?;
    addss(c, 0x0019_cc1e, 1, low_ss(c, 0))?;
    g.set_u32(at(c.esp, 0x2c), c.edi)?;
    g.set_u32(at(c.esp, 0x30), c.ebp)?;
    store_ss(c, g, at(c.esp, 0x34), 1)?;
    c.edx = g.u32(at(c.esi, 0x2c))?;
    push(c, g, c.edx)?;
    push(c, g, c.eax)?;
    store_ss(c, g, at(c.esp, 0x40), 0)?;
    c.edx = g.u32(at(c.esp, 0x40))?;
    push(c, g, c.ecx)?;
    push(c, g, c.edx)?;
    c.eax = at(c.esp, 0x3c);
    push(c, g, c.eax)?;
    push(c, g, 0x50_0038)?;
    g.call(c, TEST_PILL, 0x0019_cc50)
}

fn test_exit(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = at(c.esp, 0x34);
    push(c, g, c.ecx)?;
    c.edx = at(c.esp, 0x1c);
    g.set_u32(at(c.esp, 0x24), c.ebx)?;
    load(c, g, 0, at(c.esp, 0x24))?;
    addss(c, 0x0019_cc6b, 0, g.u32(at(c.esp, 0x14))?)?;
    push(c, g, c.edx)?;
    c.eax = at(c.esp, 0x6c);
    push(c, g, c.eax)?;
    g.set_u32(at(c.esp, 0x24), c.edi)?;
    g.set_u32(at(c.esp, 0x28), c.ebp)?;
    store_ss(c, g, at(c.esp, 0x2c), 0)?;
    g.call(c, TEST_EXIT, 0x0019_cc8a)
}

/// Marks and hurts the biped found standing at the exit.
fn hurt_blocker(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 0x34))?;
    cmp(c, c.eax, u32::MAX);
    if equal(c) {
        return exit_blocked(c, g);
    }
    c.edx = g.u32(OBJECTS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.ecx = c.eax.wrapping_mul(3);
    c.eax = g.u32(at(c.edx, 0x44))?;
    c.edx = g.u32(at(c.eax, c.ecx.wrapping_mul(4).wrapping_add(8)))?;
    set_low8(&mut c.ecx, u32::from(read8(g, at(c.edx, 0xaa))?));
    c.eax = shl(c, 1, c.ecx);
    test8(c, c.eax as u8 & 3);
    if equal(c) {
        return exit_blocked(c, g);
    }
    c.eax = g.u32(at(c.edx, 0x13c))?;
    cmp(c, c.eax, u32::MAX);
    if equal(c) {
        return exit_blocked(c, g);
    }
    c.ecx = g.u32(PLAYERS)?;
    c.edi = g.u32(at(c.ecx, 0x44))?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = imul(c, c.eax, PLAYER_SIZE);
    let flags = at(c.eax, c.edi.wrapping_add(2));
    update_byte(c, g, flags, |v| v | 4)?;
    c.edx = sx16(u32::from(read16(g, at(c.edx, 0x13c))?));
    c.eax = add(c, c.eax, c.edi);
    push(c, g, 8)?;
    push(c, g, c.edx)?;
    g.call(c, DAMAGE, 0x0019_ccf2)
}

fn exit_blocked(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    set_low8(&mut c.eax, 1);
    c.ebx = pop(c, g)?;
    leave(c, g, FRAME, 4)
}

fn exit_clear(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    zero(c);
    set_low8(&mut c.eax, 0);
    c.ebx = pop(c, g)?;
    leave(c, g, FRAME, 4)
}

pub(super) fn blocked_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x0019_cb9a => locate_exit(c, g),
        0x0019_cbf1 => test_pill(c, g),
        0x0019_cc50 => {
            test8(c, c.eax as u8);
            if equal(c) {
                return exit_clear(c, g);
            }
            test_exit(c, g)
        }
        0x0019_cc8a => {
            test8(c, c.eax as u8);
            if equal(c) {
                return exit_clear(c, g);
            }
            hurt_blocker(c, g)
        }
        _ => exit_blocked(c, g),
    }
}

pub(super) fn mark_players(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.eax, 8))?;
    c.esp = sub(c, c.esp, 0x1c);
    test(c, c.ecx);
    if !equal(c) {
        return leave(c, g, 0x1c, 0);
    }
    c.eax = g.u32(c.eax)?;
    c.ecx = g.u32(SCENARIO)?;
    c.edx = g.u32(Scnr::NETGAME_FLAGS.at(c.ecx))?;
    c.eax = shl(c, c.eax, 5);
    c.ecx = g.u32(at(c.eax, c.edx.wrapping_add(4)))?;
    c.eax = add(c, c.eax, c.edx);
    c.edx = g.u32(c.eax)?;
    g.set_u32(c.esp, c.edx)?;
    c.edx = g.u32(at(c.eax, 8))?;
    c.eax = g.u32(PLAYERS)?;
    g.set_u32(at(c.esp, 0x10), c.eax)?;
    c.eax = or(c, c.eax, u32::MAX);
    push(c, g, c.esi)?;
    c.esi = at(c.esp, 0x10);
    g.set_u32(at(c.esp, 8), c.ecx)?;
    g.set_u32(at(c.esp, 0xc), c.edx)?;
    g.set_u32(at(c.esp, 0x1c), c.eax)?;
    g.set_u32(at(c.esp, 0x18), c.eax)?;
    g.call(c, NEXT_PLAYER, 0x0019_ce63)
}

fn entrance_done(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    leave(c, g, 0x1c, 0)
}

fn check_player(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebx = g.u32(at(c.esp, 0x1c))?;
    c.edi = g.u32(at(c.ebx, 0x2c))?;
    c.esi = at(c.esp, 0x10);
    c.eax = c.edi;
    g.call(c, UNIT_CENTER, 0x0019_cea2)
}

/// Flags the player within reach of the entrance, unless riding.
fn measure_player(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(at(c.ebp, 0x44))?;
    load(c, g, 0, at(c.esp, 0x10))?;
    load(c, g, 1, at(c.esp, 0x14))?;
    load(c, g, 2, at(c.esp, 0x18))?;
    c.edi = and(c, c.edi, 0xffff);
    c.ecx = c.edi.wrapping_mul(3);
    c.eax = g.u32(at(c.edx, c.ecx.wrapping_mul(4).wrapping_add(8)))?;
    let parent = g.u32(at(c.eax, 0x14))?;
    cmp(c, parent, u32::MAX);
    subss(c, 0x0019_cec8, 0, low_ss(c, 7))?;
    subss(c, 0x0019_cecc, 1, low_ss(c, 6))?;
    subss(c, 0x0019_ced0, 2, low_ss(c, 5))?;
    if equal(c) {
        movaps(c, 3, 2);
        mulss(c, 0x0019_ced9, 3, low_ss(c, 2))?;
        movaps(c, 2, 0);
        mulss(c, 0x0019_cee0, 2, low_ss(c, 0))?;
        movaps(c, 0, 1);
        mulss(c, 0x0019_cee7, 0, low_ss(c, 1))?;
        addss(c, 0x0019_ceeb, 3, low_ss(c, 2))?;
        addss(c, 0x0019_ceef, 3, low_ss(c, 0))?;
        load(c, g, 0, REACH)?;
        comiss(c, 0x0019_cefb, 0, low_ss(c, 3))?;
        if above(c) {
            let flags = at(c.ebx, 2);
            update_byte(c, g, flags, |v| v | 0x80)?;
        }
    }
    c.esi = at(c.esp, 0x1c);
    g.call(c, NEXT_PLAYER, 0x0019_cf0d)
}

pub(super) fn mark_players_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x0019_ce63 => {
            test8(c, c.eax as u8);
            if equal(c) {
                return entrance_done(c, g);
            }
            load(c, g, 5, at(c.esp, 0xc))?;
            load(c, g, 6, at(c.esp, 8))?;
            load(c, g, 7, at(c.esp, 4))?;
            push(c, g, c.ebx)?;
            push(c, g, c.ebp)?;
            c.ebp = g.u32(OBJECTS)?;
            push(c, g, c.edi)?;
            check_player(c, g)
        }
        0x0019_cea2 => measure_player(c, g),
        _ => {
            test8(c, c.eax as u8);
            if !equal(c) {
                return check_player(c, g);
            }
            c.edi = pop(c, g)?;
            c.ebp = pop(c, g)?;
            c.ebx = pop(c, g)?;
            entrance_done(c, g)
        }
    }
}

pub(super) fn update(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x44);
    push(c, g, c.ebp)?;
    c.ebp = g.u32(at(c.esp, 0x4c))?;
    c.eax = g.u32(at(c.ebp, 8))?;
    test(c, c.eax);
    if !equal(c) {
        c.eax = dec(c, c.eax);
        g.set_u32(at(c.ebp, 8), c.eax)?;
        c.ebp = pop(c, g)?;
        return leave(c, g, 0x44, 4);
    }
    c.eax = g.u32(c.ebp)?;
    c.ecx = g.u32(SCENARIO)?;
    c.edx = g.u32(Scnr::NETGAME_FLAGS.at(c.ecx))?;
    load(c, g, 0, REACH)?;
    c.eax = shl(c, c.eax, 5);
    c.eax = add(c, c.eax, c.edx);
    c.edx = c.eax;
    c.ecx = g.u32(c.edx)?;
    push(c, g, c.ebx)?;
    g.set_u32(at(c.esp, 0xc), c.ecx)?;
    c.ecx = g.u32(at(c.edx, 4))?;
    c.edx = g.u32(at(c.edx, 8))?;
    push(c, g, c.esi)?;
    store_ss(c, g, at(c.esp, 0x54), 0)?;
    load(c, g, 0, at(c.eax, 0xc))?;
    c.eax = g.u32(PLAYERS)?;
    c.ebx = or(c, c.ebx, u32::MAX);
    push(c, g, c.edi)?;
    c.esi = at(c.esp, 0x20);
    g.set_u32(at(c.esp, 0x18), c.ecx)?;
    g.set_u32(at(c.esp, 0x1c), c.edx)?;
    store_ss(c, g, at(c.esp, 0x10), 0)?;
    g.set_u32(at(c.esp, 0x24), c.eax)?;
    g.set_u32(at(c.esp, 0x2c), c.ebx)?;
    g.set_u32(at(c.esp, 0x28), c.ebx)?;
    g.call(c, NEXT_PLAYER, 0x0019_cf96)
}

fn candidate(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.esp, 0x20))?;
    c.edi = g.u32(at(c.ecx, 0x2c))?;
    c.esi = at(c.esp, 0x14);
    c.eax = c.edi;
    g.call(c, UNIT_CENTER, 0x0019_cfc2)
}

/// Keeps the nearest player on foot within reach.
fn measure_candidate(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(OBJECTS)?;
    c.ecx = g.u32(at(c.eax, 0x44))?;
    load(c, g, 2, at(c.esp, 0x18))?;
    load(c, g, 1, at(c.esp, 0x14))?;
    load(c, g, 0, at(c.esp, 0x1c))?;
    c.edi = and(c, c.edi, 0xffff);
    subss(c, 0x0019_cfe2, 2, low_ss(c, 6))?;
    c.edx = c.edi.wrapping_mul(3);
    c.edx = g.u32(at(c.ecx, c.edx.wrapping_mul(4).wrapping_add(8)))?;
    let parent = g.u32(at(c.edx, 0x14))?;
    cmp(c, parent, u32::MAX);
    movaps(c, 3, 2);
    subss(c, 0x0019_cff4, 0, low_ss(c, 5))?;
    mulss(c, 0x0019_cff8, 3, low_ss(c, 2))?;
    subss(c, 0x0019_cffc, 1, low_ss(c, 7))?;
    mulss(c, 0x0019_d000, 0, low_ss(c, 0))?;
    movaps(c, 2, 1);
    addss(c, 0x0019_d007, 0, low_ss(c, 3))?;
    mulss(c, 0x0019_d00b, 2, low_ss(c, 1))?;
    addss(c, 0x0019_d00f, 0, low_ss(c, 2))?;
    if equal(c) {
        load(c, g, 1, at(c.esp, 0x58))?;
        comiss(c, 0x0019_d01b, 1, low_ss(c, 0))?;
        if above(c) {
            c.ebx = g.u32(at(c.esp, 0x28))?;
            store_ss(c, g, at(c.esp, 0x58), 0)?;
        }
    }
    c.esi = at(c.esp, 0x20);
    g.call(c, NEXT_PLAYER, 0x0019_d033)
}

/// `pop edi/esi/ebx; [state+0xc] = 0; ...`.
fn idle(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    g.set_u32(at(c.ebp, 0xc), 0)?;
    c.ebp = pop(c, g)?;
    leave(c, g, 0x44, 4)
}

/// `pop edi/esi/ebx/ebp; add esp, 0x44; ret 4`.
fn done(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    c.ebp = pop(c, g)?;
    leave(c, g, 0x44, 4)
}

fn chosen(c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp(c, c.ebx, u32::MAX);
    if equal(c) {
        return idle(c, g);
    }
    c.eax = g.u32(PLAYERS)?;
    c.esi = g.u32(at(c.eax, 0x44))?;
    c.edi = c.ebx;
    c.edi = and(c, c.edi, 0xffff);
    c.edi = imul(c, c.edi, PLAYER_SIZE);
    c.esi = add(c, c.esi, c.edi);
    let flags = read8(g, at(c.esi, 3))?;
    test8(c, flags & 1);
    if !equal(c) {
        return idle(c, g);
    }
    push(c, g, c.ebx)?;
    c.edx = c.ebp;
    g.call(c, BLOCKED, 0x0019_d06e)
}

/// The exit is clear: places the unit there, facing out.
fn teleport(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esi, 0x2c))?;
    c.edx = g.u32(OBJECTS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.ecx = c.eax.wrapping_mul(3);
    c.eax = g.u32(at(c.edx, 0x44))?;
    c.eax = g.u32(at(c.eax, c.ecx.wrapping_mul(4).wrapping_add(8)))?;
    c.eax = add(c, c.eax, 0x70);
    c.ecx = g.u32(c.eax)?;
    c.edx = g.u32(at(c.eax, 4))?;
    c.eax = g.u32(at(c.eax, 8))?;
    g.set_u32(at(c.esp, 0x1c), c.eax)?;
    let exit_index = g.u32(at(c.ebp, 4))?;
    g.set_u32(at(c.esp, 0x14), c.ecx)?;
    g.set_u32(at(c.esp, 0x18), c.edx)?;

    let exit_position = at(c.esp, 0x20);
    let exit_facing = at(c.esp, 0x58);
    c.ecx = exit_position;
    c.edx = exit_facing;
    let scenario = g.u32(SCENARIO)?;
    let flags = g.u32(Scnr::NETGAME_FLAGS.at(scenario))?;
    let row = at(flags, exit_index.wrapping_mul(NETGAME_FLAG_STRIDE));
    let pose =
        NetpointPose::position_and_facing(|offset| g.u32(at(row, offset)).map(f32::from_bits))?;
    for (offset, coordinate) in NetpointPose::POSITION_OFFSETS
        .into_iter()
        .zip(pose.position)
    {
        g.set_u32(at(exit_position, offset), coordinate.to_bits())?;
    }
    g.set_u32(exit_facing, pose.facing.to_bits())?;
    announce(c, g)
}

fn announce(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let flags = at(c.esi, 3);
    update_byte(c, g, flags, |v| v | 1)?;
    c.eax = zero(c);
    c.edi = or(c, c.edi, u32::MAX);
    g.set_u32(at(c.esp, 0x30), c.eax)?;
    g.set_u32(at(c.esp, 0x4c), c.eax)?;
    c.eax = at(c.esp, 0x30);
    g.set_u32(at(c.esp, 0x34), 0x16)?;
    for offset in [0x40, 0x44, 0x48] {
        g.set_u32(at(c.esp, offset), c.edi)?;
    }
    set_u16(g, at(c.esp, 0x50), c.edi)?;
    g.set_u32(at(c.esp, 0x3c), c.ebx)?;
    g.set_u32(at(c.esp, 0x38), c.ebx)?;
    g.call(c, POST_EVENT, 0x0019_d0f0)
}

/// Turns the placed direction into the exit's, as forward and up.
fn face(c: &mut CpuAbi, g: &mut Guest) -> Step {
    for (pc, offset) in [(0x0019_d0f0, 0x18), (0x0019_d0f4, 0x14)] {
        fld32(c, g, (pc, 0xd944), at(c.esp, offset))?;
    }
    clear(c, 0);
    fpatan(c, (0x0019_d0fb, 0xd9f3))?;
    c.eax = at(c.esp, 0x14);
    store_ss(c, g, at(c.esp, 0x1c), 0)?;
    fadd32(c, g, (0x0019_d107, 0xd844), at(c.esp, 0x58))?;
    fsub32(c, g, (0x0019_d10b, 0xd864), at(c.esp, 0x10))?;
    fld_st(c, (0x0019_d10f, 0xd9c0), 0)?;
    fcos(c, (0x0019_d111, 0xd9ff))?;
    fstp32(c, g, (0x0019_d113, 0xd95c), at(c.esp, 0x14))?;
    fsin(c, (0x0019_d117, 0xd9fe))?;
    fstp32(c, g, (0x0019_d119, 0xd95c), at(c.esp, 0x18))?;
    g.call(c, FACE_CAMERA, 0x0019_d122)
}

fn move_unit(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.esi, 0x2c))?;
    c.edx = g.u32(ORIGIN)?;
    push(c, g, 0)?;
    push(c, g, 0)?;
    push(c, g, c.ecx)?;
    c.ecx = at(c.esp, 0x20);
    c.eax = at(c.esp, 0x2c);
    g.call(c, MOVE_OBJECT, 0x0019_d145)
}

/// Starts the exit's cooldown from the globals' teleporter time.
fn cool_down(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(GAME_GLOBALS)?;
    c.eax = g.u32(at(c.edx, 0x16c))?;
    c.ecx = g.u32(TAGS)?;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = shl(c, c.eax, 4);
    c.edx = g.u32(at(c.eax, c.ecx.wrapping_add(8)))?;
    c.eax = g.u32(at(c.edx, 0xc))?;
    c.ecx = g.u32(at(c.eax, 0x534))?;
    c.edx = g.u32(CLOCK)?;
    c.eax = sx16(u32::from(read16(g, at(c.edx, 2))?));
    cvtsi2ss(c, 0x0019_d18b, 0, c.eax)?;
    mulss(c, 0x0019_d18f, 0, g.u32(at(c.ecx, 4))?)?;
    store_ss(c, g, at(c.esp, 0x58), 0)?;
    fld32(c, g, (0x0019_d19a, 0xd944), at(c.esp, 0x58))?;
    fistp32(c, g, (0x0019_d19e, 0xdb5c), at(c.esp, 0x10))?;
    c.ecx = g.u32(at(c.esp, 0x10))?;
    g.set_u32(at(c.ebp, 8), c.ecx)?;
    idle(c, g)
}

/// The exit is blocked: waits, then tells the player and ejects them.
fn refuse(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(PLAYERS)?;
    c.esi = g.u32(at(c.edx, 0x44))?;
    c.eax = g.u32(at(c.ebp, 0xc))?;
    c.esi = add(c, c.esi, c.edi);
    test(c, c.eax);
    if !less_or_equal(c) {
        c.edi = pop(c, g)?;
        c.esi = pop(c, g)?;
        c.eax = dec(c, c.eax);
        c.ebx = pop(c, g)?;
        g.set_u32(at(c.ebp, 0xc), c.eax)?;
        c.ebp = pop(c, g)?;
        return leave(c, g, 0x44, 4);
    }
    c.eax = g.u32(CLOCK)?;
    c.ecx = sx16(u32::from(read16(g, at(c.eax, 2))?));
    c.ecx = shl(c, c.ecx, 2);
    g.set_u32(at(c.ebp, 0xc), c.ecx)?;
    let user = read16(g, at(c.esi, 0x28))?;
    cmp16(c, user, 0xffff);
    if !equal(c) {
        c.eax = c.ebx;
        return g.call(c, BLOCKED_EVENT, 0x0019_d1f7);
    }
    kill(c, g)
}

fn kill(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(at(c.esi, 0x2c))?;
    g.call(c, KILL, 0x0019_d1ff)
}

pub(super) fn update_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x0019_cf96 => {
            test8(c, c.eax as u8);
            if equal(c) {
                return idle(c, g);
            }
            load(c, g, 5, at(c.esp, 0x1c))?;
            load(c, g, 6, at(c.esp, 0x18))?;
            load(c, g, 7, at(c.esp, 0x14))?;
            candidate(c, g)
        }
        0x0019_cfc2 => measure_candidate(c, g),
        0x0019_d033 => {
            test8(c, c.eax as u8);
            if !equal(c) {
                return candidate(c, g);
            }
            chosen(c, g)
        }
        0x0019_d06e => {
            test8(c, c.eax as u8);
            if !equal(c) {
                return refuse(c, g);
            }
            teleport(c, g)
        }
        0x0019_d0f0 => face(c, g),
        0x0019_d122 => {
            c.eax = g.u32(at(c.esi, 0x2c))?;
            g.call(c, DETACH, 0x0019_d12a)
        }
        0x0019_d12a => move_unit(c, g),
        0x0019_d145 => {
            let user = read16(g, at(c.esi, 0x28))?;
            set_low16(&mut c.esi, u32::from(user));
            cmp16(c, user, c.edi as u16);
            if !equal(c) {
                c.ecx = sx16(u32::from(user));
                c.eax = at(c.esp, 0x14);
                return g.call(c, PLAYER_SOUND, 0x0019_d15a);
            }
            cool_down(c, g)
        }
        0x0019_d15a => cool_down(c, g),
        0x0019_d1f7 => kill(c, g),
        _ => done(c, g),
    }
}
