//! `faa60`'s last region (`fb756`..`fbd00`): the effects of the hit and its
//! end.
//!
//! The effect descriptor is `0x60` bytes at `s + 60` that `175fa0` spawns
//! from: `+0` its flags (bit 0 the object hit is named, bit 2 the effect is
//! the surface's), `+4` the effect, `+8` the object hit (`+18` its node,
//! at `+78`), `+c`, `+10` and `+14` the body's marker, `+1c` the chain
//! point record (`1763a0`) and `+40` the intensity. The effect arrays at `s +
//! f4` (spawned) and `s + e8` (sounds) are `fd7d0`'s.
//!
//! | Step | Does |
//! |---|---|
//! | [`effects`] | the frame's flags, the direction made unit (`1201a0`) and its chain point (`1763a0`), the intensity and lift clamped to `0..=1`, the descriptor cleared and filled |
//! | spawns | when the dot is over `[0x45dc20]`: each effect of the array at `+f4`, the definition's `+144` when the surface is known, each sound of the array at `+e8` (`188dd0`, `189fe0`); then the notice (`a85c0`) |
//! | at rest | the definition's `+ec` effect when the body's flags (bit 5 clear; bit 4, or the word 3) say so |
//! | [`end`] | the second jump table: the body's state raised to 1 or 2, or `fd560`, or nothing |

use guest_layout::entry::GuestCall;

use super::{Hit, NONE, TABLE_B, addr, body, clamp, def, rec, slot};
use crate::callout::{Callout, bit};
use crate::damage::guest::ONE;

/// The frame's flags, the direction and the intensity, then the effects.
pub async fn effects<H: Callout>(h: &mut H, c: &Hit) {
    let l = |x: u32| c.l(x);
    // The direction copied (`+4c`: x, `+50`: y, `+54`: z).
    let (x, y, z) = (h.read_u32(l(slot::DIRECTION)), h.read_u32(l(slot::DIRECTION + 4)), h.read_u32(l(slot::DIRECTION + 8)));
    h.write_u32(l(slot::COPY), x);
    h.write_u32(l(slot::COPY + 8), z);
    h.write_u32(l(slot::COPY + 4), y);

    let active = h.mode() == 4 && h.read_u32(c.me + body::LINK_D4) != NONE;
    let word = h.read_u32(l(slot::SELECTOR)) as u16;
    h.write_u8(l(0x33), u8::from(!active));
    h.write_u8(l(0x1b), u8::from(word == 0));
    h.write_u8(l(0x1a), u8::from(word == 3));
    let flags = h.read_u32(c.me + body::FLAGS);
    h.write_u8(l(0x20), u8::from(!bit(flags, 5) && (bit(flags, 4) || word == 3)));

    // `fb7dd`: `ecx` is the fallback vector `1201a0` copies when the direction is too short.
    let fallback = h.read_u32(addr::DOWN_VECTOR);
    h.call("projectile face 1201a0", GuestCall::new(addr::FACE).eax(l(slot::COPY)).ecx(fallback)).await;
    h.call(
        "projectile chain point 1763a0",
        GuestCall::new(addr::CHAIN_POINT).eax(l(0x180)).ecx(c.r(rec::POSITION)).edx(l(slot::COPY)).args([c.r(rec::NORMAL)]),
    )
    .await;
    for at in [slot::INTENSITY, slot::LIFT] {
        let v = h.f32_at(l(at));
        h.put_f32(l(at), clamp(v, 0.0, 1.0));
    }

    // The descriptor.
    for i in 0..0x18 {
        h.write_u32(l(slot::PACKET + 4 * i), 0);
    }
    for at in [0x64, 0x68, 0x70, 0x6c] {
        h.write_u32(l(at), NONE);
    }
    h.write_u16(l(0x78), 0xffff);
    h.write_u16(l(0x74), 0xffff);
    h.write_u32(l(0xb4), 0xff80_8080);
    h.write_u32(l(0xb8), 0xff80_8080);
    h.write_u32(l(0x94), 0);
    h.write_u32(l(0x98), 0);
    h.write_u16(l(0x9c), 0);
    h.write_u32(l(0x90), 0);
    h.write_u32(l(0x7c), l(0x180));
    let (intensity, lift) = (h.read_u32(l(slot::INTENSITY)), h.read_u32(l(slot::LIFT)));
    h.write_u32(l(0xa0), intensity);
    h.write_u32(l(0xa4), lift);
    h.write_u32(l(0x80), 6);
    h.write_u32(l(0xbc), c.record);

    // In mode 4, a body with a link at `+d4`, hit with the word 0 or 3,
    // spawns nothing here.
    let quiet = h.mode() == 4 && h.read_u8(l(0x33)) == 0 && (h.read_u8(l(0x1b)) != 0 || h.read_u8(l(0x1a)) != 0);
    if !quiet {
        // At fbc1c ebx is either the body from faa8d or the final
        // sound-loop index from fbb26, depending on the branch at fb90f.
        let mut notice_ebx = c.me;
        if h.f32_at(l(slot::DOT)) > h.f32_at(addr::DOT_LIMIT) {
            let mut spawned = spawns(h, c).await;
            spawned |= sounds(h, c).await;
            notice_ebx = 3;
            let at_rest = h.read_u8(l(0x20)) != 0;
            if (at_rest || spawned) && h.mode() != 4 && h.read_u32(c.me + body::LINK_D4) != NONE {
                let (a, b) = (h.read_u8(l(0x1b)) != 0, h.read_u8(l(0x1a)) != 0);
                if a || b {
                    let (ang, lft, int) = (h.read_u32(l(slot::ANGLE)), h.read_u32(l(slot::INTENSITY)), h.read_u32(l(slot::LIFT)));
                    h.call(
                        "projectile notice a85c0",
                        GuestCall::new(addr::NOTICE).eax(c.object).edx(c.record).esi(l(slot::COPY)).args([ang, lft, int]),
                    )
                    .await;
                }
            }
        }
        let flags = h.read_u32(c.me + body::FLAGS);
        if !bit(flags, 5) && (bit(flags, 4) || h.read_u32(l(slot::SELECTOR)) as u16 == 3) {
            let notice = h.read_u32(c.def + def::NOTICE_EFFECT);
            emit(h, c, notice, notice_ebx, |f| f | 4).await;
        }
    }
    end(h, c).await;
}

/// One descriptor spawned (`175fa0`): the effect, the body's marker and, for
/// an object hit, the object and its node; `flags` makes the descriptor's
/// flags from what they were.
async fn emit<H: Callout>(h: &mut H, c: &Hit, effect: u32, ebx: u32, flags: impl Fn(u32) -> u32) {
    let l = |x: u32| c.l(x);
    let marker_x = h.read_u32(c.me + body::MARKER_X);
    let marker_y = h.read_u32(c.me + body::MARKER_Y);
    let marker_w = h.read_u16(c.me + body::MARKER_W);
    h.write_u32(l(0x64), effect);
    h.write_u32(l(0x70), marker_y);
    let before = h.read_u32(l(slot::PACKET));
    h.write_u16(l(0x74), marker_w);
    let mut f = flags(before);
    h.write_u32(l(0x6c), marker_x);
    h.write_u32(l(slot::PACKET), f);
    if h.read_u32(c.r(rec::KIND)) == 4 {
        f |= 1;
        let (node, who) = (h.read_u16(c.r(rec::NODE)), h.read_u32(c.r(rec::HANDLE)));
        h.write_u32(l(slot::PACKET), f);
        h.write_u32(l(0x68), who);
        h.write_u16(l(0x78), node);
    }
    h.call("projectile spawn 175fa0", GuestCall::new(addr::SPAWN).ebx(ebx).args([l(slot::PACKET)])).await;
}

/// `fb902`..`fba20`: each effect of the array at `+f4`, then the
/// definition's surface effect (`+144`) when the surface is not "none".
async fn spawns<H: Callout>(h: &mut H, c: &Hit) -> bool {
    let l = |x: u32| c.l(x);
    let mut spawned = false;
    for i in 0..3 {
        let id = h.read_u32(l(slot::EFFECTS_B + 4 * i));
        if id != NONE {
            emit(h, c, id, 1, |f| f & !4).await;
            spawned = true;
        }
    }
    let surface_effect = h.read_u32(c.def + def::SURFACE_EFFECT);
    let surface = h.read_u16(l(slot::SURFACE));
    if surface_effect != NONE && surface != h.read_u16(addr::NO_SURFACE) {
        emit(h, c, surface_effect, 1, |f| f | 4).await;
        spawned = true;
    }
    spawned
}

/// `fba20`..`fbb2f`: each sound of the array at `+e8`.
async fn sounds<H: Callout>(h: &mut H, c: &Hit) -> bool {
    let l = |x: u32| c.l(x);
    let mut played = false;
    for j in 0..3 {
        let slot_id = h.read_u32(l(slot::EFFECTS_A + 4 * j));
        if slot_id == NONE {
            continue;
        }
        for i in 0..3 {
            let v = h.read_u32(c.r(rec::POSITION + 4 * i));
            h.write_u32(l(0x100 + 4 * i), v);
        }
        let scale = h.call("projectile sound scale 188dd0", GuestCall::new(addr::SOUND_SCALE).eax(l(slot::DIRECTION))).await.eax;
        let one = h.read_u32(ONE);
        h.write_u32(l(0x10c), scale);
        let vector = h.read_u32(addr::SOUND_VECTOR);
        for i in 0..3 {
            let v = h.read_u32(vector.wrapping_add(4 * i));
            h.write_u32(l(0x110 + 4 * i), v);
        }
        let (w20, w1c) = (h.read_u32(c.r(rec::WORD_20)), h.read_u32(c.r(rec::WORD_1C)));
        h.write_u32(l(0x120), w20);
        h.write_u32(l(0x11c), w1c);
        h.write_u8(l(0x12a), 0);
        h.write_u16(l(0x128), 0);
        for k in 0..9 {
            let w = h.read_u32(l(0x100 + 4 * k));
            h.write_u32(l(0x134 + 4 * k), w);
        }
        h.write_u32(l(0x130), 0);
        h.write_u32(l(0x178), 0);
        h.write_u32(l(0x174), 0);
        h.write_u32(l(0x17c), 0);
        // After `push edx` the stores are `s - 4` based: `+12c` is the one,
        // `+12b` the type byte.
        h.write_u32(l(0x12c), one);
        h.write_u8(l(0x12b), 0x11);
        h.write_u32(l(0x170), NONE);
        h.write_u32(l(0x16c), NONE);
        h.call("projectile sound play 189fe0", GuestCall::new(addr::SOUND_PLAY).eax(l(0x128)).args([slot_id])).await;
        played = true;
    }
    played
}

/// `fbc21`..`fbd00`: the second jump table, by the response word.
///
/// | Target | Does |
/// |---|---|
/// | `fbc6c` | the body's state is at least 1 |
/// | `fbc36` | the body's state is at least 2 |
/// | `fbc9e` | outside mode 4, or with no link at `+d4`, `fd560` closes the hit (the object hit, or none, the node, the point and the record's `+1c`) |
/// | `fbcf6` | nothing |
async fn end<H: Callout>(h: &mut H, c: &Hit) {
    let l = |x: u32| c.l(x);
    let index = i32::from(h.read_u32(l(slot::SELECTOR)) as u16 as i16);
    if index as u32 > 6 {
        return;
    }
    let at_least = |h: &mut H, n: u16| {
        if (h.read_u16(c.me + body::STATE) as i16) < n as i16 {
            h.write_u16(c.me + body::STATE, n);
        }
    };
    match TABLE_B[index as usize] {
        0x000f_bc6c => at_least(h, 1),
        0x000f_bc36 => at_least(h, 2),
        0x000f_bcf6 => {}
        0x000f_bc9e => {
            if h.mode() == 4 && h.read_u32(c.me + body::LINK_D4) != NONE {
                return;
            }
            let who = if h.read_u32(c.r(rec::KIND)) == 4 { h.read_u32(c.r(rec::HANDLE)) } else { NONE };
            let node = u32::from(h.read_u16(c.r(rec::NODE)));
            h.call("projectile close fd560", GuestCall::new(addr::CLOSE).eax(c.object).args([who, node, c.position, c.r(rec::WORD_1C)])).await;
        }
        t => panic!("projectile hit: the second jump table sends {index} to {t:#x}, which is no arm"),
    }
}
