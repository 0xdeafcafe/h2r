//! CTF and Assault: the arming timer, the flag failure's event, the post an
//! armed bomb sits at, the flag's return and each team's arming zones.

use super::cpu::*;
use runtime::{CpuAbi, Guest};

const PLAYERS: u32 = 0x004e_8c24;
const OBJECTS: u32 = 0x004e_0300;
const GAME_GLOBALS: u32 = 0x004e_034c;
const SCENARIO: u32 = 0x004e_0350;
const TAGS: u32 = 0x004e_3b44;
const OPTIONS: u32 = 0x004e_6948;
const ENGINE: u32 = 0x004e_9ae8;
const ENGINES: u32 = 0x0055_e4d0;
const CLOCK: u32 = 0x0051_0c54;
const CTF: u32 = 0x0051_ec80;
const UP: u32 = 0x0046_87b0;
const DOWN: u32 = 0x0046_87bc;
const PLAYER_SIZE: u32 = 0x21c;

const UNIT_CENTER: u32 = 0x000b_9dd0;
const TEAM_IN_GAME: u32 = 0x0016_1e10;
const NETPOINT_OF_TEAM: u32 = 0x0015_8990;
const POST_EVENT: u32 = 0x0019_eb90;
const FIND_NETPOINTS: u32 = 0x0019_ec40;
const BOMB_POST_TEAM: u32 = 0x0024_2510;
const FIND_PLAYER: u32 = 0x0016_bae0;
const BOMB_RETURNED: u32 = 0x0024_2e00;
const DIRTY_STATE: u32 = 0x000a_7810;
const UNIT_VELOCITY: u32 = 0x000b_c190;
const CREATE_EFFECT: u32 = 0x0017_6b60;
const PLAY_EFFECT: u32 = 0x000a_8040;
const EFFECT_PLACE: u32 = 0x000d_6660;
const OBJECT_MARKER: u32 = 0x000b_a300;
const ATTACH_EFFECT: u32 = 0x000d_6c80;
const FLAG_NETPOINT: u32 = 0x0024_21d0;
const QUEUE_ENTITY: u32 = 0x000b_58c0;
const RESPAWN_AT: u32 = 0x0015_e360;

/// `movss xmm, [a]`.
fn load(c: &mut CpuAbi, g: &Guest, r: usize, addr: u32) -> Fault {
    load_ss(c, r, g.u32(addr)?);
    Ok(())
}

/// EAX the netpoint's address from its index.
fn netpoint(c: &mut CpuAbi, points: u32) {
    c.eax = shl(c, c.eax, 5);
    c.eax = add(c, c.eax, points);
}

/// The ticks left in the arming time (arg 0, the option at CLOCK+4 given in
/// seconds), counting the CTF countdown when the player still holds it.
pub(super) fn time_left(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 4))?;
    c.edx = g.u32(CLOCK)?;
    load(c, g, 0, 0x0045_dbf0)?;
    cvtsi2ss(c, 0x0024_1332, 1, c.eax)?;
    mulss(c, 0x0024_1336, 1, g.u32(at(c.edx, 4))?)?;
    comiss(c, 0x0024_133b, 0, low_ss(c, 1))?;
    if below(c) {
        return g.ret(c, 0xc);
    }
    set_low8(&mut c.ecx, u32::from(read8(g, at(c.esp, 8))?));
    test8(c, c.ecx as u8);
    c.ecx = g.u32(CTF)?;
    if !equal(c) {
        push(c, g, c.ebx)?;
        set_low8(&mut c.ebx, u32::from(read8(g, at(c.esp, 0x10))?));
        test8(c, c.ebx as u8);
        let mut counting = false;
        if !equal(c) {
            push(c, g, c.esi)?;
            c.esi = g.u32(OPTIONS)?;
            let option = read8(g, at(c.esi, 0x22c))?;
            test8(c, option & 2);
            c.esi = pop(c, g)?;
            counting = !equal(c);
        }
        if counting {
            set_low8(&mut c.ebx, u32::from(read8(g, at(c.ecx, 0x1fc))?));
            test8(c, c.ebx as u8);
            if equal(c) {
                dec_dword(c, g, at(c.ecx, 0x200))?;
            } else {
                c.edx = sx16(u32::from(read16(g, at(c.edx, 2))?));
                cvtsi2ss(c, 0x0024_1376, 1, c.edx)?;
                mulss(c, 0x0024_137a, 1, low_ss(c, 0))?;
                store_ss(c, g, at(c.esp, 0xc), 1)?;
                fld32(c, g, (0x0024_1384, 0xd944), at(c.esp, 0xc))?;
                fistp32(c, g, (0x0024_1388, 0xdb5c), at(c.esp, 0x10))?;
                c.edx = g.u32(at(c.esp, 0x10))?;
                g.set_u32(at(c.ecx, 0x200), c.edx)?;
            }
        } else {
            g.set_u32(at(c.ecx, 0x200), 0)?;
        }
        c.ebx = pop(c, g)?;
    }
    c.ecx = g.u32(at(c.ecx, 0x200))?;
    cmp(c, c.eax, c.ecx);
    if (c.eax as i32) <= c.ecx as i32 {
        c.eax = c.ecx;
    }
    g.ret(c, 0xc)
}

// The flag failure.

fn failure_done(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    leave(c, g, 0x2c, 0)
}

/// Posts the player's flag-failure event once per second.
pub(super) fn flag_failure(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x2c);
    push(c, g, c.esi)?;
    push(c, g, c.edi)?;
    c.edi = g.u32(OPTIONS)?;
    set_low8(&mut c.edx, u32::from(read8(g, at(c.edi, 0xc))?));
    c.esi = c.ecx;
    c.esi = and(c, c.esi, 0xffff);
    cmp8(c, c.edx as u8, 4);
    if equal(c) {
        return failure_done(c, g);
    }
    test(c, c.esi);
    if (c.esi as i32) < 0 {
        return failure_done(c, g);
    }
    cmp(c, c.esi, 0x10);
    if !less(c) {
        return failure_done(c, g);
    }
    c.edx = g.u32(CLOCK)?;
    c.edx = g.u32(at(c.edx, 8))?;
    push(c, g, c.ebx)?;
    c.ebx = g.u32(CTF)?;
    let next = g.u32(at(c.ebx, c.esi.wrapping_mul(4).wrapping_add(0x1b4)))?;
    cmp(c, c.edx, next);
    if less_or_equal(c) {
        c.ebx = pop(c, g)?;
        return failure_done(c, g);
    }
    c.ebx = g.u32(at(c.edi, 0x180))?;
    // `neg al; sbb eax, eax`: all ones when AL was set.
    let carried = c.eax as u8 != 0;
    let negated = u32::from((c.eax as u8).wrapping_neg());
    set_low8(&mut c.eax, negated);
    g.set_u32(at(c.esp, 0x20), c.ecx)?;
    c.ecx = g.u32(PLAYERS)?;
    g.set_u32(at(c.esp, 0x30), 0)?;
    c.eax = if carried { u32::MAX } else { 0 };
    c.eax = and(c, c.eax, 6);
    c.eax = add(c, c.eax, 7);
    c.edx = zero(c);
    g.set_u32(at(c.esp, 0x18), c.eax)?;
    cmp(c, c.ebx, 9);
    set_low8(&mut c.edx, u32::from(c.ebx != 9));
    c.eax = or(c, c.eax, u32::MAX);
    for offset in [0x24, 0x1c, 0x28, 0x2c] {
        g.set_u32(at(c.esp, offset), c.eax)?;
    }
    set_u16(g, at(c.esp, 0x34), c.eax)?;
    c.eax = c.esi;
    c.eax = imul(c, c.eax, PLAYER_SIZE);
    c.edx = dec(c, c.edx);
    c.edx = and(c, c.edx, 7);
    c.edx = add(c, c.edx, 3);
    g.set_u32(at(c.esp, 0x14), c.edx)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.eax = sx8(read8(g, at(c.eax, c.edx.wrapping_add(0xc0)))?);
    g.set_u32(at(c.esp, 0x24), c.eax)?;
    c.eax = at(c.esp, 0x14);
    g.call(c, POST_EVENT, 0x0024_315e)
}

pub(super) fn flag_failure_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    c.eax = g.u32(CLOCK)?;
    c.edx = sx16(u32::from(read16(g, at(c.eax, 2))?));
    c.ecx = g.u32(at(c.eax, 8))?;
    cvtsi2ss(c, 0x0024_316a, 0, c.edx)?;
    mulss(c, 0x0024_316e, 0, g.u32(0x0045_dc10)?)?;
    store_ss(c, g, at(c.esp, 0xc), 0)?;
    fld32(c, g, (0x0024_317c, 0xd944), at(c.esp, 0xc))?;
    fistp32(c, g, (0x0024_3180, 0xdb5c), at(c.esp, 0x10))?;
    c.eax = g.u32(at(c.esp, 0x10))?;
    c.eax = add(c, c.eax, c.ecx);
    c.ecx = g.u32(CTF)?;
    g.set_u32(at(c.ecx, c.esi.wrapping_mul(4).wrapping_add(0x1b4)), c.eax)?;
    c.ebx = pop(c, g)?;
    failure_done(c, g)
}

// The armed bomb's post.

/// The team whose post the armed bomb in EAX lies at, or -1.
pub(super) fn bomb_post_team(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x10);
    c.edx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.edx, 0x44))?;
    c.ecx = c.eax;
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = c.ecx.wrapping_mul(3);
    c.ecx = g.u32(at(c.edx, c.ecx.wrapping_mul(4).wrapping_add(8)))?;
    c.ecx = sx16(u32::from(read16(g, at(c.ecx, 0x17e))?));
    push(c, g, c.ebp)?;
    c.ebp = or(c, c.ebp, u32::MAX);
    cmp(c, c.ecx, u32::MAX);
    g.set_u32(at(c.esp, 4), c.ebp)?;
    if equal(c) {
        return post_done(c, g, false);
    }
    push(c, g, c.edi)?;
    c.edi = g.u32(CTF)?;
    let state = read8(g, at(c.edi, c.ecx.wrapping_add(0x170)))?;
    test8(c, state & 2);
    if equal(c) {
        return post_done(c, g, true);
    }
    push(c, g, c.ebx)?;
    push(c, g, c.esi)?;
    c.esi = at(c.esp, 0x14);
    g.call(c, UNIT_CENTER, 0x0024_2563)
}

fn post_done(c: &mut CpuAbi, g: &mut Guest, edi_saved: bool) -> Step {
    if edi_saved {
        c.edi = pop(c, g)?;
    }
    c.eax = c.ebp;
    c.ebp = pop(c, g)?;
    leave(c, g, 0x10, 0)
}

fn post_team(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = c.esi;
    g.call(c, TEAM_IN_GAME, 0x0024_258c)
}

fn next_post_team(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = inc(c, c.esi);
    cmp(c, c.esi, 8);
    if less(c) {
        return post_team(c, g);
    }
    c.esi = pop(c, g)?;
    c.ebx = pop(c, g)?;
    post_done(c, g, true)
}

pub(super) fn bomb_post_team_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x0024_2563 => {
            load(c, g, 3, at(c.esp, 0x1c))?;
            load(c, g, 4, at(c.esp, 0x18))?;
            load(c, g, 5, at(c.esp, 0x14))?;
            c.ebx = g.u32(SCENARIO)?;
            load(c, g, 6, 0x0045_df88)?;
            c.esi = zero(c);
            post_team(c, g)
        }
        0x0024_258c => {
            test8(c, c.eax as u8);
            if equal(c) {
                return next_post_team(c, g);
            }
            push(c, g, c.esi)?;
            g.call(c, NETPOINT_OF_TEAM, 0x0024_259a)
        }
        _ => {
            check_posts(c, g)?;
            next_post_team(c, g)
        }
    }
}

/// Whether either of the team's two posts is within reach of the bomb.
fn check_posts(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.ecx = sx16(c.eax);
    c.edx = zero(c);
    loop {
        cmp(c, c.ecx, u32::MAX);
        if !equal(c) {
            test(c, c.edx);
            let at_word = if equal(c) { 0x14 } else { 0x26 };
            let word = read16(g, at(c.edi, c.ecx.wrapping_mul(2).wrapping_add(at_word)))?;
            set_low16(&mut c.eax, u32::from(word));
            c.eax = sx16(c.eax);
            cmp(c, c.eax, u32::MAX);
            if !equal(c) && post_within(c, g)? {
                c.ebp = c.esi;
                g.set_u32(at(c.esp, 0x10), c.ebp)?;
                return Ok(());
            }
        }
        c.edx = inc(c, c.edx);
        cmp(c, c.edx, 2);
        if !less(c) {
            c.ebp = g.u32(at(c.esp, 0x10))?;
            return Ok(());
        }
    }
}

/// `comiss reach, distance²` for the netpoint in EAX.
fn post_within(c: &mut CpuAbi, g: &mut Guest) -> Fault<bool> {
    c.ebp = g.u32(at(c.ebx, 0x11c))?;
    netpoint(c, c.ebp);
    c.ebp = g.u32(c.eax)?;
    g.set_u32(at(c.esp, 0x14), c.ebp)?;
    c.ebp = g.u32(at(c.eax, 4))?;
    c.eax = g.u32(at(c.eax, 8))?;
    load(c, g, 0, at(c.esp, 0x14))?;
    g.set_u32(at(c.esp, 0x1c), c.eax)?;
    load(c, g, 2, at(c.esp, 0x1c))?;
    subss(c, 0x0024_25e4, 2, low_ss(c, 3))?;
    subss(c, 0x0024_25e8, 0, low_ss(c, 5))?;
    movaps(c, 7, 2);
    mulss(c, 0x0024_25ef, 7, low_ss(c, 2))?;
    movaps(c, 2, 0);
    g.set_u32(at(c.esp, 0x18), c.ebp)?;
    load(c, g, 1, at(c.esp, 0x18))?;
    mulss(c, 0x0024_2600, 2, low_ss(c, 0))?;
    subss(c, 0x0024_2604, 1, low_ss(c, 4))?;
    movaps(c, 0, 1);
    addss(c, 0x0024_260b, 7, low_ss(c, 2))?;
    mulss(c, 0x0024_260f, 0, low_ss(c, 1))?;
    addss(c, 0x0024_2613, 7, low_ss(c, 0))?;
    comiss(c, 0x0024_2617, 6, low_ss(c, 7))?;
    Ok(above(c))
}

// The arming zones.

/// Gathers each of team EDI's two posts' arming zone: the radius and the
/// height range over the zone's netpoints.
pub(super) fn arming_zones(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esp = sub(c, c.esp, 0x44);
    push(c, g, c.ebx)?;
    push(c, g, c.ebp)?;
    push(c, g, c.esi)?;
    c.ebx = zero(c);
    post_zone(c, g)
}

fn post_zone(c: &mut CpuAbi, g: &mut Guest) -> Step {
    loop {
        test(c, c.ebx);
        c.ebp = g.u32(CTF)?;
        let word = if equal(c) {
            read16(g, at(c.ebp, c.edi.wrapping_mul(2).wrapping_add(0x14)))?
        } else {
            c.eax = g.u32(CTF)?;
            read16(g, at(c.eax, c.edi.wrapping_mul(2).wrapping_add(0x26)))?
        };
        set_low16(&mut c.eax, u32::from(word));
        c.esi = sx16(c.eax);
        cmp(c, c.esi, u32::MAX);
        if !equal(c) {
            break;
        }
        c.ebx = inc(c, c.ebx);
        cmp(c, c.ebx, 2);
        if !less(c) {
            return zones_done(c, g);
        }
    }
    c.ecx = g.u32(OPTIONS)?;
    c.edx = g.u32(at(c.ecx, 0x180))?;
    clear(c, 4);
    c.eax = zero(c);
    cmp(c, c.edx, 9);
    let matched = equal(c);
    set_low8(&mut c.eax, u32::from(matched));
    c.edx = at(c.esp, 0x30);
    push(c, g, c.edx)?;
    push(c, g, 8)?;
    c.ecx = c.ebx.wrapping_add(1);
    push(c, g, c.ecx)?;
    push(c, g, c.edi)?;
    c.eax = c.eax.wrapping_mul(2).wrapping_add(1);
    for word in [c.eax, 0, 0] {
        push(c, g, word)?;
    }
    g.call(c, FIND_NETPOINTS, 0x0024_3c68)
}

fn zones_done(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    leave(c, g, 0x44, 0)
}

pub(super) fn arming_zones_resume(c: &mut CpuAbi, g: &mut Guest, _: u32) -> Step {
    start_zone(c, g)?;
    test(c, c.ebx);
    let (bottom, top) = if equal(c) { (0x40, 0x44) } else { (0xac, 0xb0) };
    let pcs = if equal(c) {
        [0x0024_3e65, 0x0024_3e77]
    } else {
        [0x0024_3e8e, 0x0024_3ea6]
    };
    for (offset, constant, pc) in [(bottom, 0x0045_dc68, pcs[0]), (top, 0x0045_dc84, pcs[1])] {
        load(c, g, 0, at(c.esi, offset))?;
        addss(c, pc, 0, g.u32(constant)?)?;
        store_ss(c, g, at(c.esi, offset), 0)?;
    }
    c.ebx = inc(c, c.ebx);
    cmp(c, c.ebx, 2);
    if less(c) {
        return post_zone(c, g);
    }
    zones_done(c, g)
}

/// Resets the zone, then folds every netpoint the call listed into it.
fn start_zone(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.edx = g.u32(SCENARIO)?;
    c.ecx = g.u32(at(c.edx, 0x11c))?;
    load(c, g, 0, 0x0045_dbbc)?;
    c.esi = shl(c, c.esi, 5);
    c.edx = g.u32(at(c.esi, c.ecx.wrapping_add(4)))?;
    c.esi = add(c, c.esi, c.ecx);
    test(c, c.ebx);
    c.ecx = g.u32(c.esi)?;
    g.set_u32(at(c.esp, 0x24), c.ecx)?;
    c.ecx = g.u32(at(c.esi, 8))?;
    g.set_u32(at(c.esp, 0x2c), c.ecx)?;
    c.ecx = c.edi.wrapping_mul(3);
    g.set_u32(at(c.esp, 0x14), c.eax)?;
    g.set_u32(at(c.esp, 0x28), c.edx)?;
    c.esi = at(c.ebp, c.ecx.wrapping_mul(4));
    if equal(c) {
        c.edx = c.edi.wrapping_mul(3).wrapping_add(0xf);
        store_ss(c, g, at(c.ebp, c.edx.wrapping_mul(4)), 0)?;
        movaps(c, 0, 4);
        store_ss(c, g, at(c.esi, 0x40), 0)?;
        store_ss(c, g, at(c.esi, 0x44), 0)?;
    } else {
        c.edx = c.edi.wrapping_mul(3).wrapping_add(0x2a);
        store_ss(c, g, at(c.ebp, c.edx.wrapping_mul(4)), 0)?;
        clear(c, 0);
        store_ss(c, g, at(c.esi, 0xac), 0)?;
        store_ss(c, g, at(c.esi, 0xb0), 0)?;
    }
    c.ecx = zero(c);
    test(c, c.eax);
    g.set_u32(at(c.esp, 0x10), c.ecx)?;
    if less_or_equal(c) {
        return Ok(());
    }
    load(c, g, 2, at(c.esp, 0x2c))?;
    loop {
        fold_netpoint(c, g)?;
        c.ecx = g.u32(at(c.esp, 0x10))?;
        c.eax = g.u32(at(c.esp, 0x14))?;
        c.ecx = inc(c, c.ecx);
        cmp(c, c.ecx, c.eax);
        g.set_u32(at(c.esp, 0x10), c.ecx)?;
        if !less(c) {
            return Ok(());
        }
    }
}

/// Folds the netpoint in the ECX-th slot into the zone when its flags suit
/// the game.
fn fold_netpoint(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    c.edx = g.u32(at(c.esp, c.ecx.wrapping_mul(4).wrapping_add(0x30)))?;
    c.eax = g.u32(SCENARIO)?;
    c.ecx = g.u32(at(c.eax, 0x11c))?;
    c.edx = shl(c, c.edx, 5);
    c.ecx = add(c, c.ecx, c.edx);
    let flags = read16(g, at(c.ecx, 0x16))?;
    set_low16(&mut c.edx, u32::from(flags));
    test8(c, c.edx as u8 & 1);
    let mut rejected = false;
    if !equal(c) {
        c.eax = g.u32(OPTIONS)?;
        c.ebp = g.u32(at(c.eax, 0x240))?;
        cmp(c, c.ebp, 1);
        let mut listed = equal(c);
        if !listed {
            cmp(c, c.ebp, 2);
            listed = equal(c);
        }
        c.ebp = g.u32(CTF)?;
        rejected = !listed;
    }
    if !rejected {
        let mut wanted = false;
        test8(c, c.edx as u8 & 2);
        if !equal(c) {
            c.eax = g.u32(OPTIONS)?;
            let option = g.u32(at(c.eax, 0x240))?;
            cmp(c, option, 1);
            wanted = equal(c);
        }
        if !wanted {
            test8(c, c.edx as u8 & 4);
            if equal(c) {
                return Ok(());
            }
            c.edx = g.u32(OPTIONS)?;
            let option = g.u32(at(c.edx, 0x240))?;
            cmp(c, option, 2);
            if !equal(c) {
                return Ok(());
            }
        }
    }
    widen_zone(c, g)
}

/// Widens the post's radius and height range to the netpoint at ECX.
fn widen_zone(c: &mut CpuAbi, g: &mut Guest) -> Fault {
    test(c, c.ebx);
    fld32(c, g, (0x0024_3d61, 0xd944), at(c.esp, 0x24))?;
    c.eax = g.u32(c.ecx)?;
    c.edx = g.u32(at(c.ecx, 4))?;
    g.set_u32(at(c.esp, 0x18), c.eax)?;
    fsub32(c, g, (0x0024_3d6e, 0xd864), at(c.esp, 0x18))?;
    fld32(c, g, (0x0024_3d72, 0xd944), at(c.esp, 0x28))?;
    g.set_u32(at(c.esp, 0x1c), c.edx)?;
    fsub32(c, g, (0x0024_3d7a, 0xd864), at(c.esp, 0x1c))?;
    c.eax = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.esp, 0x20), c.eax)?;
    hypot(c, 0x0024_3d85)?;
    fstp32(c, g, (0x0024_3d95, 0xd95c), at(c.esp, 0xc))?;
    load(c, g, 0, at(c.esp, 0xc))?;
    let pcs = if equal(c) {
        [
            0x0024_3da5,
            0x0024_3dc6,
            0x0024_3dca,
            0x0024_3ddc,
            0x0024_3de0,
        ]
    } else {
        [
            0x0024_3df3,
            0x0024_3e17,
            0x0024_3e1b,
            0x0024_3e33,
            0x0024_3e37,
        ]
    };
    let (radius, low, high) = if equal(c) {
        c.ecx = c.edi.wrapping_mul(3).wrapping_add(0xf);
        (at(c.ebp, c.ecx.wrapping_mul(4)), 0x40, 0x44)
    } else {
        c.edx = c.edi.wrapping_mul(3).wrapping_add(0x2a);
        (at(c.ebp, c.edx.wrapping_mul(4)), 0xac, 0xb0)
    };
    comiss(c, pcs[0], 0, g.u32(radius)?)?;
    c.ecx = radius;
    if !above(c) {
        load(c, g, 0, c.ecx)?;
    }
    load(c, g, 1, at(c.esp, 0x20))?;
    load(c, g, 3, at(c.esi, low))?;
    store_ss(c, g, c.ecx, 0)?;
    movaps(c, 0, 2);
    subss(c, pcs[1], 0, low_ss(c, 1))?;
    comiss(c, pcs[2], 3, low_ss(c, 0))?;
    if above(c) {
        movaps(c, 0, 3);
    }
    store_ss(c, g, at(c.esi, low), 0)?;
    load(c, g, 0, at(c.esi, high))?;
    subss(c, pcs[3], 1, low_ss(c, 2))?;
    comiss(c, pcs[4], 0, low_ss(c, 1))?;
    if above(c) {
        movaps(c, 1, 0);
    }
    store_ss(c, g, at(c.esi, high), 1)
}

// The flag's return.

/// Returns the flag object in EAX to its post; `forced` (arg 0) skips the
/// armed bomb's scoring.
pub(super) fn reset_flag(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(OBJECTS)?;
    c.edx = g.u32(at(c.ecx, 0x44))?;
    c.esp = sub(c, c.esp, 0xbc);
    for word in [c.ebx, c.ebp, c.esi, c.edi] {
        push(c, g, word)?;
    }
    c.edi = c.eax;
    c.eax = and(c, c.eax, 0xffff);
    c.eax = c.eax.wrapping_mul(3);
    c.ebp = g.u32(at(c.edx, c.eax.wrapping_mul(4).wrapping_add(8)))?;
    c.eax = g.u32(OPTIONS)?;
    let game = g.u32(at(c.eax, 0x180))?;
    cmp(c, game, 9);
    if !equal(c) {
        return reload_ctf(c, g);
    }
    set_low8(&mut c.ecx, u32::from(read8(g, at(c.eax, 0x1128))?));
    test8(c, c.ecx as u8);
    if !equal(c) {
        return reload_ctf(c, g);
    }
    c.eax = g.u32(GAME_GLOBALS)?;
    c.ecx = g.u32(at(c.eax, 0x16c))?;
    c.edx = g.u32(TAGS)?;
    c.esi = sx16(u32::from(read16(g, at(c.ebp, 0x17e))?));
    c.ecx = and(c, c.ecx, 0xffff);
    c.ecx = shl(c, c.ecx, 4);
    cmp(c, c.esi, u32::MAX);
    c.eax = g.u32(at(c.ecx, c.edx.wrapping_add(8)))?;
    c.ecx = g.u32(at(c.eax, 0xc))?;
    c.eax = g.u32(at(c.ecx, 0x534))?;
    g.set_u32(at(c.esp, 0x14), c.eax)?;
    g.set_u32(at(c.esp, 0x10), u32::MAX)?;
    if equal(c) {
        return reload_ctf(c, g);
    }
    set_low8(&mut c.ecx, u32::from(read8(g, at(c.esp, 0xd0))?));
    test8(c, c.ecx as u8);
    c.ebx = g.u32(CTF)?;
    if !equal(c) {
        return forced_effect(c, g);
    }
    let state = read8(g, at(c.ebx, c.esi.wrapping_add(0x170)))?;
    test8(c, state & 2);
    if equal(c) {
        return forced_effect(c, g);
    }
    c.eax = c.edi;
    g.call(c, BOMB_POST_TEAM, 0x0024_270e)
}

fn forced_effect(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.eax, 0xf0))?;
    g.set_u32(at(c.esp, 0x14), c.eax)?;
    g.set_u32(at(c.esp, 0x18), 1)?;
    effects(c, g)
}

fn timed_effect(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.eax = g.u32(at(c.esp, 0x14))?;
    c.ecx = g.u32(at(c.eax, 0xe0))?;
    c.edx = g.u32(at(c.eax, 0xe8))?;
    g.set_u32(at(c.esp, 0x14), c.ecx)?;
    g.set_u32(at(c.esp, 0x10), c.edx)?;
    g.set_u32(at(c.esp, 0x18), 0)?;
    effects(c, g)
}

/// The return's effect, when the globals name one.
fn effects(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let effect = g.u32(at(c.esp, 0x14))?;
    cmp(c, effect, u32::MAX);
    if equal(c) {
        return sounds(c, g);
    }
    c.ebx = g.u32(UP)?;
    c.ecx = c.ebx;
    c.edx = g.u32(c.ecx)?;
    c.eax = g.u32(at(c.ecx, 4))?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    g.set_u32(at(c.esp, 0x2c), c.eax)?;
    c.esi = at(c.esp, 0x1c);
    c.eax = c.edi;
    g.set_u32(at(c.esp, 0x28), c.edx)?;
    g.set_u32(at(c.esp, 0x30), c.ecx)?;
    g.call(c, UNIT_CENTER, 0x0024_27ce)
}

/// Builds the effect's five named locations (the flag's place, velocity and
/// the two up and down directions) and creates it.
fn create_effect(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(at(c.esp, 0x24))?;
    c.eax = g.u32(at(c.esp, 0x1c))?;
    c.ecx = g.u32(at(c.esp, 0x20))?;
    for offset in [0xac, 0x90, 0x74, 0x58, 0x3c] {
        g.set_u32(at(c.esp, offset), c.edx)?;
    }
    for offset in [0xa4, 0x88, 0x6c, 0x50, 0x34] {
        g.set_u32(at(c.esp, offset), c.eax)?;
        g.set_u32(at(c.esp, offset + 4), c.ecx)?;
    }
    clear(c, 0);
    c.edx = c.ebx;
    c.eax = g.u32(c.edx)?;
    g.set_u32(at(c.esp, 0x40), c.eax)?;
    c.ecx = g.u32(at(c.edx, 4))?;
    c.eax = g.u32(DOWN)?;
    g.set_u32(at(c.esp, 0x44), c.ecx)?;
    c.edx = g.u32(at(c.edx, 8))?;
    g.set_u32(at(c.esp, 0x48), c.edx)?;
    c.ecx = g.u32(c.eax)?;
    g.set_u32(at(c.esp, 0x5c), c.ecx)?;
    c.edx = g.u32(at(c.eax, 4))?;
    g.set_u32(at(c.esp, 0x60), c.edx)?;
    c.eax = g.u32(at(c.eax, 8))?;
    g.set_u32(at(c.esp, 0x64), c.eax)?;
    c.ecx = c.ebx;
    c.edx = g.u32(c.ecx)?;
    g.set_u32(at(c.esp, 0x78), c.edx)?;
    c.eax = g.u32(at(c.ecx, 4))?;
    c.edx = g.u32(c.ebx)?;
    g.set_u32(at(c.esp, 0x7c), c.eax)?;
    c.ecx = g.u32(at(c.ecx, 8))?;
    c.eax = g.u32(at(c.ebx, 4))?;
    g.set_u32(at(c.esp, 0x80), c.ecx)?;
    c.ecx = g.u32(at(c.ebx, 8))?;
    movaps(c, 1, 0);
    subss(c, 0x0024_288c, 1, g.u32(at(c.esp, 0x28))?)?;
    g.set_u32(at(c.esp, 0xb0), c.edx)?;
    c.edx = g.u32(at(c.esp, 0x14))?;
    store_ss(c, g, at(c.esp, 0x94), 1)?;
    movaps(c, 1, 0);
    subss(c, 0x0024_28a9, 1, g.u32(at(c.esp, 0x2c))?)?;
    subss(c, 0x0024_28af, 0, g.u32(at(c.esp, 0x30))?)?;
    g.set_u32(at(c.esp, 0xb4), c.eax)?;
    g.set_u32(at(c.esp, 0xb8), c.ecx)?;
    push(c, g, c.edx)?;
    c.eax = 1;
    c.ecx = at(c.esp, 0x38);
    c.edx = 5;
    c.esi = at(c.esp, 0xc4);
    store_ss(c, g, at(c.esp, 0x9c), 1)?;
    store_ss(c, g, at(c.esp, 0xa0), 0)?;
    for (offset, name) in [
        (0x50, 0x0700_054c),
        (0x6c, 0x0700_00c0),
        (0x88, 0x0200_00ca),
        (0xa4, 0x0800_0550),
        (0xc0, 0x0400_054f),
    ] {
        g.set_u32(at(c.esp, offset), name)?;
    }
    g.call(c, CREATE_EFFECT, 0x0024_2921)
}

/// Fills the looping sound's place and attaches it to the flag.
fn attach_sound(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edx = g.u32(at(c.esp, 0x24))?;
    c.eax = g.u32(at(c.esp, 0x1c))?;
    c.ecx = g.u32(at(c.esp, 0x20))?;
    g.set_u32(at(c.esp, 0x6c), c.edx)?;
    g.set_u32(at(c.esp, 0x60), c.edx)?;
    c.edx = g.u32(UP)?;
    for (offset, word) in [(0x64, c.eax), (0x58, c.eax), (0x68, c.ecx), (0x5c, c.ecx)] {
        g.set_u32(at(c.esp, offset), word)?;
    }
    c.eax = g.u32(c.edx)?;
    g.set_u32(at(c.esp, 0x70), c.eax)?;
    c.ecx = g.u32(at(c.edx, 4))?;
    g.set_u32(at(c.esp, 0x74), c.ecx)?;
    c.edx = g.u32(at(c.edx, 8))?;
    push(c, g, u32::MAX)?;
    c.eax = at(c.esp, 0x38);
    push(c, g, c.eax)?;
    g.set_u32(at(c.esp, 0x80), c.edx)?;
    g.write(at(c.esp, 0xc0), [0x19])?;
    g.call(c, ATTACH_EFFECT, 0x0024_29e1)
}

fn sounds(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let sound = g.u32(at(c.esp, 0x10))?;
    c.ecx = sound;
    c.eax = or(c, c.eax, u32::MAX);
    cmp(c, c.ecx, c.eax);
    if equal(c) {
        return clear_flag(c, g);
    }
    set_u16(g, at(c.esp, 0xb0), c.eax)?;
    c.esi = at(c.esp, 0x1c);
    c.eax = c.edi;
    g.call(c, UNIT_CENTER, 0x0024_2957)
}

fn reload_ctf(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ebx = g.u32(CTF)?;
    clear_flag(c, g)
}

/// Clears the team's flag state and puts the flag back.
fn clear_flag(c: &mut CpuAbi, g: &mut Guest) -> Step {
    let word = read16(g, at(c.ebp, 0x17e))?;
    set_low16(&mut c.eax, u32::from(word));
    cmp16(c, word, 0xffff);
    if equal(c) {
        return reset_done(c, g);
    }
    c.eax = sx16(c.eax);
    g.call(c, FLAG_NETPOINT, 0x0024_2a00)
}

fn team(c: &mut CpuAbi, g: &Guest) -> Fault<u32> {
    Ok(sx16(u32::from(read16(g, at(c.ebp, 0x17e))?)))
}

/// Queues the entity update `bits` when the running engine has a flag
/// entity, resuming at `resume`.
fn queue(c: &mut CpuAbi, g: &mut Guest, bits: u32, resume: u32) -> Fault<Option<Step>> {
    c.edx = g.u32(at(c.eax, 0xc14))?;
    c.ecx = g.u32(at(ENGINES, c.edx.wrapping_mul(4)))?;
    test(c, c.ecx);
    if equal(c) {
        return Ok(None);
    }
    c.ecx = g.u32(at(c.eax, 0x24))?;
    cmp(c, c.ecx, u32::MAX);
    if equal(c) {
        return Ok(None);
    }
    push(c, g, bits)?;
    push(c, g, c.ecx)?;
    Ok(Some(g.call(c, QUEUE_ENTITY, resume)))
}

fn assault_slot(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.ecx = g.u32(OPTIONS)?;
    let game = g.u32(at(c.ecx, 0x180))?;
    cmp(c, game, 9);
    if !equal(c) {
        return clear_bits(c, g);
    }
    c.edx = team(c, g)?;
    set_u16(
        g,
        at(c.ebx, c.edx.wrapping_mul(2).wrapping_add(0x1a0)),
        0xffff,
    )?;
    c.ecx = g.u32(at(c.eax, 0xc14))?;
    c.edx = g.u32(at(ENGINES, c.ecx.wrapping_mul(4)))?;
    test(c, c.edx);
    if equal(c) {
        return clear_bits(c, g);
    }
    c.ecx = g.u32(at(c.eax, 0x24))?;
    cmp(c, c.ecx, u32::MAX);
    if equal(c) {
        return clear_bits(c, g);
    }
    push(c, g, 0x100)?;
    push(c, g, c.ecx)?;
    g.call(c, QUEUE_ENTITY, 0x0024_2a9d)
}

fn clear_bits(c: &mut CpuAbi, g: &mut Guest) -> Step {
    cmp(c, c.esi, u32::MAX);
    if equal(c) {
        return reset_done(c, g);
    }
    c.edx = team(c, g)?;
    c.ecx = at(c.edx, c.ebx.wrapping_add(0x170));
    update_byte(c, g, c.ecx, |v| v & 0xfe)?;
    c.ecx = team(c, g)?;
    let value = read8(g, at(c.ecx, c.ebx.wrapping_add(0x170)))?;
    set_low8(&mut c.edx, u32::from(value));
    c.ecx = at(c.ecx, c.ebx.wrapping_add(0x170));
    let value = value & 0xfd;
    test8(c, value);
    set_low8(&mut c.edx, u32::from(value));
    g.write(c.ecx, [value])?;
    c.edx = team(c, g)?;
    c.ecx = at(c.edx, c.ebx.wrapping_add(0x170));
    update_byte(c, g, c.ecx, |v| v & 0xf7)?;
    c.ecx = g.u32(at(c.eax, 0xc14))?;
    c.edx = g.u32(at(ENGINES, c.ecx.wrapping_mul(4)))?;
    test(c, c.edx);
    if !equal(c) {
        c.eax = g.u32(at(c.eax, 0x24))?;
        cmp(c, c.eax, u32::MAX);
        if !equal(c) {
            push(c, g, 0x200)?;
            push(c, g, c.eax)?;
            return g.call(c, QUEUE_ENTITY, 0x0024_2b0b);
        }
    }
    respawn(c, g)
}

/// Puts the flag back at its netpoint in ESI.
fn respawn(c: &mut CpuAbi, g: &mut Guest) -> Step {
    update_byte(c, g, at(c.ebx, 0x204), |v| v | 1)?;
    c.edx = g.u32(SCENARIO)?;
    c.ebx = g.u32(at(c.edx, 0x11c))?;
    c.esi = shl(c, c.esi, 5);
    c.eax = g.u32(at(c.esi, c.ebx))?;
    c.ecx = g.u32(at(c.esi, c.ebx.wrapping_add(4)))?;
    c.edx = g.u32(at(c.esi, c.ebx.wrapping_add(8)))?;
    c.esi = add(c, c.esi, c.ebx);
    g.set_u32(at(c.esp, 0x1c), c.eax)?;
    c.eax = at(c.esp, 0x1c);
    push(c, g, c.eax)?;
    c.esi = c.edi;
    g.set_u32(at(c.esp, 0x24), c.ecx)?;
    g.set_u32(at(c.esp, 0x28), c.edx)?;
    g.call(c, RESPAWN_AT, 0x0024_2b46)
}

fn reset_done(c: &mut CpuAbi, g: &mut Guest) -> Step {
    c.edi = pop(c, g)?;
    c.esi = pop(c, g)?;
    c.ebp = pop(c, g)?;
    c.ebx = pop(c, g)?;
    leave(c, g, 0xbc, 4)
}

pub(super) fn reset_flag_resume(c: &mut CpuAbi, g: &mut Guest, pc: u32) -> Step {
    match pc {
        0x0024_270e => {
            cmp(c, c.eax, u32::MAX);
            c.esi = g.u32(at(c.ebx, c.esi.wrapping_mul(4).wrapping_add(0x17c)))?;
            g.set_u32(at(c.esp, 0x18), c.eax)?;
            g.set_u32(at(c.esp, 0x10), c.esi)?;
            if equal(c) {
                return timed_effect(c, g);
            }
            cmp(c, c.esi, u32::MAX);
            if equal(c) {
                return timed_effect(c, g);
            }
            c.eax = c.esi;
            c.esi = g.u32(PLAYERS)?;
            g.call(c, FIND_PLAYER, 0x0024_2734)
        }
        0x0024_2734 => {
            test(c, c.eax);
            if equal(c) {
                return timed_effect(c, g);
            }
            c.edx = g.u32(at(c.esp, 0x18))?;
            c.eax = g.u32(at(c.esp, 0x10))?;
            push(c, g, c.edx)?;
            g.call(c, BOMB_RETURNED, 0x0024_2746)
        }
        0x0024_2746 => {
            c.eax = team(c, g)?;
            c.ebx = g.u32(CTF)?;
            push(c, g, 0x400)?;
            g.set_u32(
                at(c.ebx, c.eax.wrapping_mul(4).wrapping_add(0x17c)),
                u32::MAX,
            )?;
            g.call(c, DIRTY_STATE, 0x0024_2768)
        }
        0x0024_27ce => {
            c.ecx = at(c.esp, 0xc0);
            c.eax = c.edi;
            g.call(c, UNIT_VELOCITY, 0x0024_27dc)
        }
        0x0024_27dc => create_effect(c, g),
        0x0024_2921 => {
            c.eax = g.u32(at(c.esp, 0x18))?;
            push(c, g, c.eax)?;
            c.esi = at(c.esp, 0x20);
            g.call(c, PLAY_EFFECT, 0x0024_292f)
        }
        0x0024_292f => {
            c.ebx = g.u32(CTF)?;
            sounds(c, g)
        }
        0x0024_2768 => timed_effect(c, g),
        0x0024_2957 => {
            c.ecx = g.u32(at(c.esp, 0x10))?;
            push(c, g, c.ecx)?;
            c.edx = at(c.esp, 0x38);
            g.call(c, EFFECT_PLACE, 0x0024_2965)
        }
        0x0024_2965 => {
            c.ecx = at(c.esp, 0x3c);
            c.eax = c.edi;
            g.call(c, UNIT_VELOCITY, 0x0024_2970)
        }
        0x0024_2970 => {
            load(c, g, 0, 0x0045_dbc0)?;
            c.eax = at(c.esp, 0x50);
            c.ecx = c.edi;
            store_ss(c, g, at(c.esp, 0x88), 0)?;
            g.call(c, OBJECT_MARKER, 0x0024_298c)
        }
        0x0024_298c => attach_sound(c, g),
        0x0024_29e1 => reload_ctf(c, g),
        0x0024_2a00 => {
            c.ecx = team(c, g)?;
            set_u16(
                g,
                at(c.ebx, c.ecx.wrapping_mul(2).wrapping_add(0x114)),
                0xffff,
            )?;
            c.edx = team(c, g)?;
            c.esi = c.eax;
            c.eax = g.u32(CLOCK)?;
            let rate = read16(g, at(c.eax, 2))?;
            set_low16(&mut c.ecx, u32::from(rate));
            c.eax = g.u32(ENGINE)?;
            set_u16(
                g,
                at(c.ebx, c.edx.wrapping_mul(2).wrapping_add(0x126)),
                c.ecx,
            )?;
            match queue(c, g, 0x80, 0x0024_2a54)? {
                Some(step) => step,
                None => assault_slot(c, g),
            }
        }
        0x0024_2a54 => {
            c.eax = g.u32(ENGINE)?;
            assault_slot(c, g)
        }
        0x0024_2a9d => {
            c.eax = g.u32(ENGINE)?;
            clear_bits(c, g)
        }
        0x0024_2b0b => respawn(c, g),
        _ => {
            c.eax = g.u32(CTF)?;
            update_byte(c, g, at(c.eax, 0x204), |v| v & 0xfe)?;
            reset_done(c, g)
        }
    }
}
