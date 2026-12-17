//! The projectile's detonation `fc330` and the two functions it runs,
//! `fcbc0` and `fcea0`, as typed kernels
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Projectile detonation and hit"),
//! transcribed from `h2 disasm` by basic-block region. Every guest callee
//! stays one [`Callout`] with the registers and stack arguments retail
//! sets; the frames are retail's, so a callee that is handed a pointer into
//! one reads what retail wrote there.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `fc330` | stack: object, flag byte, time left; `ret 0c` | none |
//! | `fcbc0` | `eax` position, `ecx` forward, `edx` tag, `esi` vector or 0; stack: flag, flag; `ret 8` | none |
//! | `fcea0` | `eax` tag; stack: position, forward, vector or 0, marker, extra; `ret 14` | none |
//!
//! `fc330` is the end of a projectile's life. In order:
//!
//! | Region | Does |
//! |---|---|
//! | [`gather`] | a parent that has more of this definition attached than the definition's `+e6` keeps: the surplus children are scaled by two random draws (`259a0`), the rest are detached with their positions summed into a velocity (`b9dd0`); then the object leaves its parent (`b9a90`, `b75a0`, `bc1d0`) |
//! | [`detonate`] | the object's own transform (`b9dd0`, `b9fc0`), its start sound (`1895f0`), the attachment's update (`fd410`, `17bbd0`), the damage packet of the attachment's effect (`d6660`, `d7b80`), a short ground sweep (`1697c0`) that picks the surface, the effect spawns (`fcea0`, `fcbc0`), the area damage (`d6c80`) and the end (`d4900`, `1ca690`) |
//!
//! The frame of `fc330` is `0x184` bytes of locals and four saved registers
//! at `ESP - 0x194`; `s` below is that base, and a retail `[esp + x]` with
//! the four registers pushed is `s + x`. Each pushed argument moves a later
//! `[esp + x]` by four bytes; the notes say where.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use crate::callout::{Callout, bit, f64_from_f80};
use crate::damage::guest::{GuestMem, MODE_RECORD, ONE, ZERO};

const NONE: u32 = u32::MAX;

/// Bytes of `fc330`'s frame below the entry's `ESP`: `0x184` of locals and
/// four saved registers.
pub const FRAME_BYTES: u32 = 0x194;
/// Bytes of `fcbc0`'s frame below its return address: `0xd0` of locals and
/// two saved registers.
pub const SPAWN_FRAME_BYTES: u32 = 0xd8;
/// Bytes of `fcea0`'s frame below its aligned base: `0x154` of locals and
/// three saved registers.
pub const SOUNDS_FRAME_BYTES: u32 = 0x160;

/// The guest functions and tables.
pub mod addr {
    pub const RANDOM: u32 = 0x0002_59a0;
    pub const WORLD_POSITION: u32 = 0x000b_9dd0;
    pub const WORLD_BASIS: u32 = 0x000b_9fc0;
    pub const DETACH: u32 = 0x000b_9a90;
    pub const PLACE: u32 = 0x000b_75a0;
    pub const RELATIVE: u32 = 0x000b_c1d0;
    pub const MARKER_TRIPLE: u32 = 0x000b_c190;
    pub const SOUND_SCALE: u32 = 0x0018_8dd0;
    pub const SOUND_START: u32 = 0x0018_95f0;
    pub const ATTACHMENT: u32 = 0x000f_d410;
    pub const ATTACHMENT_UPDATE: u32 = 0x0017_bbd0;
    pub const DAMAGE_INIT: u32 = 0x000d_6660;
    pub const DAMAGE_INSTANCE: u32 = 0x000d_7b80;
    pub const DAMAGE_AREA: u32 = 0x000d_6c80;
    pub const SWEEP: u32 = 0x0016_97c0;
    pub const NOTICE: u32 = 0x000a_84e0;
    pub const ROOT_POSITION: u32 = 0x000b_a300;
    pub const END: u32 = 0x000d_4900;
    pub const END_EFFECT: u32 = 0x001c_a690;
    pub const LOCATION: u32 = 0x0011_bed0;
    pub const SOUND_SLOTS: u32 = 0x000f_d740;
    pub const CHAIN_POINT: u32 = 0x0017_63a0;
    pub const SPAWN: u32 = 0x0017_5fa0;
    pub const SOUND_PLAY: u32 = 0x0018_9fe0;

    /// The pointers to the image's vectors.
    pub const ZERO_VECTOR: u32 = 0x0046_8788;
    pub const SOUND_VECTOR: u32 = 0x0046_87a4;
    pub const UP_VECTOR: u32 = 0x0046_87b0;
    pub const SPAWN_VECTOR: u32 = 0x0046_87bc;
    /// The random generator's pointer.
    pub const RANDOM_STATE: u32 = 0x004e_7408;
    /// The clock record's pointer; its `+4` is the rate.
    pub const CLOCK: u32 = 0x0051_0c54;
    /// The word that marks "no surface" for the sweep's record.
    pub const NO_SURFACE: u32 = 0x0047_d8e0;
    /// Three `f32` of the ground sweep; the loop reads `[at - 8]`,
    /// `[at - 4]`, `[at]` for `at` from `SWEEP_TABLE`, a row of twelve
    /// bytes at a time.
    pub const SWEEP_TABLE: u32 = 0x0045_3274;
}
use addr::*;

/// The object's body's fields.
pub mod body {
    pub const TAG: u32 = 0x00;
    pub const PARENT: u32 = 0x14;
    pub const FIRST_CHILD: u32 = 0x10;
    pub const NEXT: u32 = 0x0c;
    pub const POSITION: u32 = 0x64;
    pub const SOUND_A: u32 = 0x28;
    pub const SOUND_B: u32 = 0x2c;
    pub const LATCH: u32 = 0xc1;
    pub const MARKER_X: u32 = 0xc4;
    pub const MARKER_Y: u32 = 0xc8;
    pub const MARKER_W: u32 = 0xc2;
    pub const FLAGS: u32 = 0x12c;
    pub const SURFACE: u32 = 0x132;
    pub const EXTRA: u32 = 0x134;
    pub const BORN: u32 = 0x188;
    pub const SCALE_A: u32 = 0x158;
    pub const SCALE_B: u32 = 0x160;
    pub const TYPE_WORD: u32 = 0x1a8;
    /// The parent's fields.
    pub const PARENT_FLAGS_BYTE: u32 = 0x10a;
    pub const PARENT_NO_CHAIN: u32 = 0xaa;
    pub const PARENT_LINK: u32 = 0x13c;
}

/// The definition's fields.
pub mod def {
    pub const GATHER_FLAGS: u32 = 0xbc;
    pub const KEEP: u32 = 0xe6;
    pub const END_WORD: u32 = 0xe4;
    pub const SPAWN_FLAT: u32 = 0xf4;
    pub const SPAWN_AIR: u32 = 0xfc;
    pub const DAMAGE_AIR: u32 = 0x104;
    pub const DAMAGE_ATTACHED: u32 = 0x10c;
    pub const SPAWN_ATTACHED: u32 = 0x114;
    pub const AREA_ATTACHED: u32 = 0x11c;
    pub const SOUND: u32 = 0x124;
    pub const PACKET_BYTE: u32 = 0x128;
    pub const DAMAGE_WORLD_ATTACHED: u32 = 0x130;
    pub const SWEEP_LENGTH: u32 = 0x134;
    pub const AREA_FLAGGED: u32 = 0x158;
    pub const DAMAGE_FLAGGED: u32 = 0x160;
}

fn copy3<H: GuestMem + ?Sized>(h: &mut H, from: u32, to: u32) {
    for i in 0..3 {
        let v = h.read_u32(from.wrapping_add(4 * i));
        h.write_u32(to.wrapping_add(4 * i), v);
    }
}

fn put3<H: GuestMem + ?Sized>(h: &mut H, at: u32, v: [f32; 3]) {
    for (i, c) in v.into_iter().enumerate() {
        h.put_f32(at.wrapping_add(4 * i as u32), c);
    }
}

fn get3<H: GuestMem + ?Sized>(h: &H, at: u32) -> [f32; 3] {
    [h.f32_at(at), h.f32_at(at.wrapping_add(4)), h.f32_at(at.wrapping_add(8))]
}

/// `fc330 (stack: object, flag byte, time left)`; `ret 0c`. `entry` is the
/// entry's `ESP`.
pub async fn detonate<H: Callout>(h: &mut H, entry: u32, object: u32, flag: u32, time_left: u32) {
    let s = entry.wrapping_sub(FRAME_BYTES);
    h.enter(s);
    let l = move |o: u32| s.wrapping_add(o);

    let me = h.body(Datum(object));
    let flags = h.read_u32(me + body::FLAGS);
    if bit(flags, 12) {
        return;
    }
    let tag = h.read_u32(me + body::TAG);
    let d = h.definition(tag);
    let born = h.read_u32(me + body::BORN);
    h.write_u32(me + body::FLAGS, flags | 0x1000);
    h.write_u32(l(0x28), d);
    h.write_u8(l(0x18), 0);
    h.write_u32(l(0x14), NONE);
    h.write_u8(l(0x2c), 1);
    h.write_u32(l(0x4c), born);

    let parent = h.read_u32(me + body::PARENT);
    if bit(h.read_u32(d + def::GATHER_FLAGS), 3) && !bit(flags | 0x1000, 6) && parent != NONE {
        gather(h, s, object, me, d, tag, parent).await;
    }

    // `fc62f`: the object's transform.
    h.call("projectile world position b9dd0", GuestCall::new(WORLD_POSITION).eax(object).esi(l(0x3c))).await;
    h.call("projectile world basis b9fc0", GuestCall::new(WORLD_BASIS).eax(object).esi(l(0x1c)).edi(l(0x54))).await;

    // The start sound.
    let sound = h.read_u32(d + def::SOUND);
    if sound != NONE {
        let (x, y, z) = (h.read_u32(l(0x3c)), h.read_u32(l(0x40)), h.read_u32(l(0x44)));
        h.write_u32(l(0x68), z);
        h.write_u32(l(0x60), x);
        h.write_u32(l(0x64), y);
        let scale = h.call("projectile sound scale 188dd0", GuestCall::new(SOUND_SCALE).eax(l(0x1c))).await.eax;
        h.write_u32(l(0x6c), scale);
        let v = h.read_u32(SOUND_VECTOR);
        copy3(h, v, l(0x70));
        let (a, b) = (h.read_u32(me + body::SOUND_A), h.read_u32(me + body::SOUND_B));
        h.write_u32(l(0x7c), a);
        h.write_u32(l(0x80), b);
        let one = u128::from(h.read_u32(ONE));
        h.call("projectile sound start 1895f0", GuestCall::new(SOUND_START).edx(l(0x60)).xmm0(one).args([sound])).await;
    }

    // The attachment's update.
    if flag as u8 != 0 {
        let effect = h.call("projectile attachment fd410", GuestCall::new(ATTACHMENT).eax(object)).await.eax;
        if effect != NONE {
            let clock = h.read_u32(CLOCK);
            let elapsed = h.f32_at(clock.wrapping_add(4)) - f32::from_bits(time_left);
            h.call("projectile attachment update 17bbd0", GuestCall::new(ATTACHMENT_UPDATE).esi(effect).args([0, elapsed.to_bits()])).await;
        }
    }

    // The damage packet of the attachment's effect: not in mode 4.
    if h.mode() != 4 {
        let detached = h.read_u8(l(0x18)) != 0;
        let flagged = bit(h.read_u32(me + body::FLAGS), 10);
        let effect = if flagged {
            h.read_u32(d + def::DAMAGE_FLAGGED)
        } else if detached {
            h.read_u32(d + def::DAMAGE_WORLD_ATTACHED)
        } else {
            h.read_u32(d + def::DAMAGE_ATTACHED)
        };
        let who = if detached { h.read_u32(l(0x14)) } else { h.read_u32(me + body::PARENT) };
        if who != NONE && effect != NONE {
            h.write_u16(l(0x188), 0xffff);
            h.call("projectile damage init d6660", GuestCall::new(DAMAGE_INIT).edx(l(0x10c)).args([effect])).await;
            let byte = h.read_u8(d + def::PACKET_BYTE);
            // The packet's flags are its second dword: `d6660` writes the
            // effect at `+0` and clears the rest.
            let first = h.read_u32(l(0x110));
            let born = h.read_u32(l(0x4c));
            h.write_u8(l(0x190), (byte & 0x3f) | 0x80);
            h.write_u32(l(0x160), born);
            h.write_u32(l(0x110), first | 0x1008);
            h.call("projectile world basis b9fc0", GuestCall::new(WORLD_BASIS).eax(object).esi(l(0x148)).edi(0)).await;
            h.call("projectile world position b9dd0", GuestCall::new(WORLD_POSITION).eax(object).esi(l(0x130))).await;
            let (x, y, z) = (h.read_u32(l(0x130)), h.read_u32(l(0x134)), h.read_u32(l(0x138)));
            h.write_u32(l(0x13c), x);
            let word = h.read_u16(me + body::TYPE_WORD);
            h.write_u32(l(0x144), z);
            h.write_u16(l(0x18a), word);
            h.write_u32(l(0x140), y);
            let marker = h.call("projectile marker triple bc190", GuestCall::new(MARKER_TRIPLE).eax(object).ecx(l(0x114))).await;
            // fc809..fc81a retains the marker results and the world-position pointer.
            let damage = GuestCall::new(DAMAGE_INSTANCE)
                .eax(marker.eax).ecx(marker.ecx).esi(l(0x130))
                .args([l(0x10c), who, NONE, NONE, NONE, 0]);
            h.call("projectile damage instance d7b80", damage).await;
        }
    }

    // `fc823`: the surface under the object, and the spawns.
    let surface = h.read_u16(me + body::SURFACE);
    let length = h.read_u32(d + def::SWEEP_LENGTH);
    h.write_u16(l(0x14), surface);
    h.write_u32(l(0x50), length);
    h.write_u32(l(0x10), 0);
    let moving = f32::from_bits(length) != h.f32_at(ZERO);
    let sweeps = moving && h.read_u32(me + body::PARENT) == NONE && !bit(u32::from(h.read_u8(me + body::LATCH)), 0);
    if sweeps {
        let none = h.read_u16(NO_SURFACE);
        h.write_u16(l(0x14), none);
        let mut row = 0u32;
        let mut at = SWEEP_TABLE;
        loop {
            let x = h.f32_at(l(0x50));
            let v = [h.f32_at(at.wrapping_sub(8)) * x, h.f32_at(at.wrapping_sub(4)) * x, h.f32_at(at) * x];
            put3(h, l(0x54), v);
            h.write_u16(l(0xa8), 0xffff);
            let hit = h
                .call("projectile ground sweep 1697c0", GuestCall::new(SWEEP).args([0x2480_000f, l(0x3c), l(0x54), object, NONE, l(0x84)]))
                .await
                .eax
                & 0xff
                != 0;
            if hit {
                let w = h.read_u16(l(0xa8));
                h.write_u16(l(0x14), w);
                h.write_u8(l(0x2c), 0);
                break;
            }
            row += 0xc;
            at = at.wrapping_add(0xc);
            if row >= 0xc {
                break;
            }
        }
    } else {
        h.write_u8(l(0x2c), 0);
    }

    let detached = h.read_u8(l(0x18)) != 0;
    let spawn = if detached {
        h.read_u32(d + def::SPAWN_ATTACHED)
    } else if h.read_u8(l(0x2c)) != 0 {
        h.read_u32(d + def::SPAWN_FLAT)
    } else {
        h.read_u32(d + def::SPAWN_AIR)
    };
    let mb = h.body(Datum(object));
    let (c8, c4, c2) = (h.read_u32(mb + body::MARKER_Y), h.read_u32(mb + body::MARKER_X), h.read_u16(mb + body::MARKER_W));
    h.write_u32(l(0x34), c8);
    h.write_u32(l(0x30), c4);
    h.write_u16(l(0x38), c2);
    let marker = h.read_u16(l(0x14));
    if marker != 0xffff && !bit(h.read_u32(me + body::FLAGS), 9) {
        let f = h.read_u32(me + body::FLAGS);
        let word = h.read_u32(l(0x14));
        h.write_u32(me + body::FLAGS, f | 0x200);
        h.write_u32(l(0x10), 4);
        let t = h.read_u32(me + body::TAG);
        // Five pushed arguments and the return address.
        sounds(h, l(0).wrapping_sub(24), t, l(0x3c), l(0x1c), l(0x30), word, me + body::EXTRA).await;
    }
    if spawn != NONE {
        let acc = h.read_u32(l(0x10)) | if detached { 2 } else { 1 };
        h.write_u32(l(0x10), acc);
        let (a, b) = (h.read_u32(l(0x18)), h.read_u32(l(0x2c)));
        let t = h.read_u32(me + body::TAG);
        // Two pushed arguments and the return address.
        spawn_effect(h, l(0).wrapping_sub(12), l(0x3c), l(0x1c), t, d, l(0x30), a, b).await;
    }
    let mut acc = h.read_u32(l(0x10));
    if h.read_u32(d + def::SOUND) != NONE {
        acc |= 8;
    }
    let mode = h.mode() as i8;
    if mode != 2 && mode != 4 && acc != 0 {
        h.call("projectile notice a84e0", GuestCall::new(NOTICE).ebx(acc).args([object, l(0x14), me + body::EXTRA])).await;
    }

    // The area damage of the attachment's effect.
    if h.mode() != 4 {
        let detached = h.read_u8(l(0x18)) != 0;
        let effect = if detached {
            h.read_u32(d + def::AREA_ATTACHED)
        } else if bit(h.read_u32(me + body::FLAGS), 10) {
            h.read_u32(d + def::AREA_FLAGGED)
        } else {
            h.read_u32(d + def::DAMAGE_AIR)
        };
        if effect != NONE {
            h.write_u16(l(0x100), 0xffff);
            h.call("projectile damage init d6660", GuestCall::new(DAMAGE_INIT).edx(l(0x84)).args([effect])).await;
            let byte = h.read_u8(d + def::PACKET_BYTE);
            h.write_u8(l(0x108), byte & 0x3f);
            let mb = h.body(Datum(object));
            let (c8, c4, c2) = (h.read_u32(mb + body::MARKER_Y), h.read_u32(mb + body::MARKER_X), h.read_u16(mb + body::MARKER_W));
            h.write_u32(l(0x90), c8);
            h.write_u32(l(0x8c), c4);
            h.write_u16(l(0x94), c2);
            let born = h.read_u32(l(0x4c));
            h.write_u32(l(0xd8), born);
            h.call("projectile root position ba300", GuestCall::new(ROOT_POSITION).eax(l(0xa0)).ecx(object)).await;
            let (px, py, pz) = (h.read_u32(l(0x3c)), h.read_u32(l(0x40)), h.read_u32(l(0x44)));
            h.write_u32(l(0xbc), pz);
            h.write_u32(l(0xb0), pz);
            let fy = h.read_u32(l(0x20));
            h.write_u32(l(0xb8), py);
            h.write_u32(l(0xac), py);
            let fx = h.read_u32(l(0x1c));
            h.write_u32(l(0xc4), fy);
            h.write_u32(l(0xb4), px);
            h.write_u32(l(0xa8), px);
            let fz = h.read_u32(l(0x24));
            h.write_u32(l(0xc0), fx);
            let word = h.read_u16(me + body::TYPE_WORD);
            h.write_u32(l(0xc8), fz);
            h.write_u16(l(0x102), word);
            h.call("projectile damage area d6c80", GuestCall::new(DAMAGE_AREA).args([l(0x84), NONE])).await;
        }
    }

    // The end.
    h.call("projectile end d4900", GuestCall::new(END).args([object])).await;
    let word = u32::from(h.read_u16(d + def::END_WORD));
    h.call("projectile end effect 1ca690", GuestCall::new(END_EFFECT).args([object, l(0x3c), 3, word, 1])).await;
}

/// `fc3d8..fc62f`: the parent's surplus children are scaled by random
/// draws, the rest are detached into a velocity, and the object leaves the
/// parent. `me` is the object's body, `d` its definition.
async fn gather<H: Callout>(h: &mut H, s: u32, object: u32, me: u32, d: u32, tag: u32, parent: u32) {
    let l = move |o: u32| s.wrapping_add(o);
    let pb = h.body(Datum(parent));
    h.write_u32(l(0x10), 0);
    let mut count = 0u32;
    if !bit(u32::from(h.read_u8(pb + body::PARENT_FLAGS_BYTE)), 2) {
        let mut c = h.read_u32(pb + body::FIRST_CHILD);
        if c != NONE {
            loop {
                let cb = h.body(Datum(c));
                if h.read_u32(cb + body::TAG) == tag && !bit(h.read_u32(cb + body::FLAGS), 6) {
                    count = count.wrapping_add(1);
                }
                c = h.read_u32(cb + body::NEXT);
                if c == NONE {
                    break;
                }
            }
        }
    }
    h.write_u32(l(0x10), count);
    if h.read_u8(pb + body::PARENT_NO_CHAIN) != 0 {
        return;
    }
    let keep = h.read_u16(d + def::KEEP) as i16;
    if keep == 0 {
        return;
    }
    if (count as u16 as i16) <= keep {
        return;
    }
    if h.read_u32(pb + body::PARENT_LINK) != NONE {
        let mode = h.read_u32(MODE_RECORD);
        if h.read_u32(mode.wrapping_add(8)) == 1 {
            return;
        }
    }

    // The children: the surplus scaled, the rest summed and detached.
    let mut esi = pb;
    let zero = h.read_u32(ZERO_VECTOR);
    copy3(h, zero, l(0x1c));
    let mut c = h.read_u32(pb + body::FIRST_CHILD);
    while c != NONE {
        let cb = h.body(Datum(c));
        if h.read_u32(cb + body::TAG) == h.read_u32(me + body::TAG) && !bit(h.read_u32(cb + body::FLAGS), 6) {
            if (count as u16 as i16) > keep {
                let state = h.read_u32(RANDOM_STATE);
                esi = state; // fc558
                for at in [body::SCALE_A, body::SCALE_B] {
                    let r = h.call("projectile random 259a0", GuestCall::new(RANDOM).ecx(state)).await;
                    let r = f64_from_f80(r.st0.unwrap_or_else(|| panic!("projectile detonate: 259a0 left nothing in st(0)")));
                    let v = f64::from(h.f32_at(cb + at));
                    h.put_f32(cb + at, (r * v) as f32);
                }
            } else {
                let f = h.read_u32(cb + body::FLAGS) | 0x40;
                h.write_u32(cb + body::FLAGS, f);
                h.write_u32(cb + body::FLAGS, f | 0x1000);
                h.write_u32(cb + body::SCALE_A, 0);
                h.write_u32(cb + body::SCALE_B, 0);
                esi = l(0x30); // fc507
                h.call("projectile world position b9dd0", GuestCall::new(WORLD_POSITION).eax(c).esi(esi)).await;
                let (a, p) = (get3(h, l(0x1c)), get3(h, l(0x30)));
                put3(h, l(0x1c), [a[0] + p[0], a[1] + p[1], a[2] + p[2]]);
            }
            count = count.wrapping_sub(1);
            h.write_u32(l(0x10), count);
        }
        c = h.read_u32(cb + body::NEXT);
    }

    // The summed velocity is averaged over the keep count; the object
    // leaves its parent and is placed.
    let n = i32::from(h.read_u16(d + def::KEEP) as i16);
    let inv = h.f32_at(ONE) / n as f32;
    let a = get3(h, l(0x1c));
    put3(h, l(0x1c), [a[0] * inv, a[1] * inv, a[2] * inv]);
    let was = h.read_u32(me + body::PARENT);
    h.write_u32(l(0x14), was);
    h.call("projectile detach b9a90", GuestCall::new(DETACH).ebx(object)).await;
    copy3(h, me + body::POSITION, l(0x30));
    h.call("projectile place b75a0", GuestCall::new(PLACE).eax(l(0x1c)).ecx(0).edx(0).args([object, 0, 0])).await;
    let now = h.read_u32(me + body::PARENT);
    h.call("projectile relative bc1d0", GuestCall::new(RELATIVE).ecx(l(0x30)).ebx(object).esi(esi).edi(object).args([now])).await;
    h.write_u8(l(0x18), 1);
}

/// `fcbc0 (eax: position, ecx: forward, edx: tag, esi: vector or 0; stack:
/// flag, flag)`; `ret 8`: spawns the object's effect, `entry` being the
/// callee's `ESP` at its first instruction.
#[allow(clippy::too_many_arguments)]
pub async fn spawn_effect<H: Callout>(h: &mut H, entry: u32, position: u32, forward: u32, tag: u32, saved_ebx: u32, vector: u32, flag_a: u32, flag_b: u32) {
    let t = entry.wrapping_sub(SPAWN_FRAME_BYTES);
    h.enter(t);
    let l = move |o: u32| t.wrapping_add(o);
    let d = h.definition(tag);

    let p = get3(h, position);
    for at in [0x5c, 0x40, 0x24, 0x08] {
        put3(h, l(at), p);
    }
    let f = get3(h, forward);
    put3(h, l(0x14), f);
    let v = h.read_u32(SPAWN_VECTOR);
    copy3(h, v, l(0x30));
    let up = h.read_u32(addr::UP_VECTOR);
    copy3(h, up, l(0x4c));
    put3(h, l(0x68), [0.0f32 - f[0], 0.0f32 - f[1], 0.0f32 - f[2]]);
    h.write_u32(l(0x20), 0x0700_054c);
    h.write_u32(l(0x3c), 0x0700_00c0);
    h.write_u32(l(0x58), 0x0200_00ca);
    h.write_u32(l(0x74), 0x0800_0550);

    let effect = if flag_a as u8 != 0 {
        h.read_u32(d + def::SPAWN_ATTACHED)
    } else if flag_b as u8 != 0 {
        h.read_u32(d + def::SPAWN_FLAT)
    } else {
        h.read_u32(d + def::SPAWN_AIR)
    };
    for i in 0..24 {
        h.write_u32(l(0x78 + 4 * i), 0);
    }
    h.write_u16(l(0x90), 0xffff);
    h.write_u32(l(0x80), NONE);
    h.write_u32(l(0x88), NONE);
    h.write_u32(l(0x84), NONE);
    h.write_u16(l(0x8c), 0xffff);
    h.write_u32(l(0xcc), 0xff80_8080);
    h.write_u32(l(0xd0), 0xff80_8080);
    h.write_u32(l(0xac), 0);
    h.write_u32(l(0xb0), 0);
    h.write_u16(l(0xb4), 0);
    h.write_u32(l(0xa8), 0);
    h.write_u32(l(0xd4), 0);
    let one = h.read_u32(ONE);
    h.write_u32(l(0xb8), one);
    h.write_u32(l(0xbc), one);
    h.write_u32(l(0x7c), effect);
    h.write_u32(l(0x98), 4);
    h.write_u32(l(0x94), l(0x08));
    h.write_u32(l(0x78), 4);
    if vector != 0 {
        copy3(h, vector, l(0x84));
    }
    // fcd96 restores the caller's ebx before the call at fcdb8.
    h.call("projectile spawn 175fa0", GuestCall::new(SPAWN).ebx(saved_ebx).args([l(0x78)])).await;
}

/// `fcea0 (eax: tag; stack: position, forward, vector or 0, marker, extra)`;
/// `ret 14`: the sounds and the chain points the effect's definition names,
/// `entry` being the callee's `ESP` at its first instruction.
#[allow(clippy::too_many_arguments)]
pub async fn sounds<H: Callout>(h: &mut H, entry: u32, tag: u32, position: u32, forward: u32, vector: u32, marker: u32, extra: u32) {
    // `push ebp; mov ebp, esp; and esp, -8; sub esp, 154h`, then three
    // saved registers.
    let base = entry.wrapping_sub(4) & !7;
    let t = base.wrapping_sub(SOUNDS_FRAME_BYTES);
    h.enter(t);
    let l = move |o: u32| t.wrapping_add(o);
    let d = h.definition(tag);

    h.call("projectile location 11bed0", GuestCall::new(LOCATION).edx(position).esi(l(0x10))).await;
    h.call(
        "projectile sound slots fd740",
        GuestCall::new(SOUND_SLOTS).ecx(l(0x8c)).edx(l(0x90)).esi(l(0x7c)).edi(l(0x80)).args([position, d, 0x0f, marker, l(0x88), l(0x84)]),
    )
    .await;

    // The three chain points.
    for i in 0..3u32 {
        let slot = h.read_u32(l(0x88 + 4 * i));
        if slot == NONE {
            continue;
        }
        h.call("projectile chain point 1763a0", GuestCall::new(CHAIN_POINT).eax(l(0xb8)).ecx(position).edx(forward).args([extra])).await;
        let one = h.read_u32(ONE);
        for k in 0..24 {
            h.write_u32(l(0x18 + 4 * k), 0);
        }
        h.write_u16(l(0x30), 0xffff);
        h.write_u32(l(0x20), NONE);
        h.write_u32(l(0x28), NONE);
        h.write_u32(l(0x24), NONE);
        h.write_u16(l(0x2c), 0xffff);
        h.write_u32(l(0x6c), 0xff80_8080);
        h.write_u32(l(0x70), 0xff80_8080);
        h.write_u32(l(0x34), l(0xb8));
        h.write_u32(l(0x4c), 0);
        h.write_u32(l(0x50), 0);
        h.write_u32(l(0x58), one);
        h.write_u32(l(0x5c), one);
        h.write_u16(l(0x54), 0);
        h.write_u32(l(0x48), 0);
        h.write_u32(l(0x74), 0);
        h.write_u32(l(0x1c), slot);
        h.write_u32(l(0x38), 6);
        h.write_u32(l(0x18), 4);
        if vector != 0 {
            copy3(h, vector, l(0x24));
        }
        h.call("projectile spawn 175fa0", GuestCall::new(SPAWN).ebx(0).args([l(0x18)])).await;
    }

    // The three sounds.
    for i in 0..3u32 {
        let slot = h.read_u32(l(0x7c + 4 * i));
        if slot == NONE {
            continue;
        }
        let p = h.read_u32(position);
        h.write_u32(l(0x94), p);
        let py = h.read_u32(position.wrapping_add(4));
        let pz = h.read_u32(position.wrapping_add(8));
        h.write_u32(l(0x9c), pz);
        h.write_u32(l(0x98), py);
        let scale = h.call("projectile sound scale 188dd0", GuestCall::new(SOUND_SCALE).eax(forward)).await.eax;
        let one = h.read_u32(ONE);
        h.write_u32(l(0xa0), scale);
        let v = h.read_u32(SOUND_VECTOR);
        copy3(h, v, l(0xa4));
        let (loc_a, loc_b) = (h.read_u32(l(0x10)), h.read_u32(l(0x14)));
        h.write_u32(l(0xb0), loc_a);
        h.write_u32(l(0xb4), loc_b);
        h.write_u8(l(0x1a), 0);
        h.write_u16(l(0x18), 0);
        for k in 0..9 {
            let w = h.read_u32(l(0x94 + 4 * k));
            h.write_u32(l(0x24 + 4 * k), w);
        }
        h.write_u32(l(0x60), NONE);
        h.write_u32(l(0x5c), NONE);
        h.write_u32(l(0x1c), one);
        h.write_u8(l(0x1b), 0x11);
        h.write_u32(l(0x20), 0);
        h.write_u32(l(0x68), 0);
        h.write_u32(l(0x64), 0);
        h.write_u32(l(0x6c), 0);
        h.call("projectile sound play 189fe0", GuestCall::new(SOUND_PLAY).eax(l(0x18)).args([slot])).await;
    }
}
