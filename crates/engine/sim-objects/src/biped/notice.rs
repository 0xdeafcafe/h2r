//! The animation notice `10f430` (docs/engine/sim-world/sim-world-design.md, slice
//! K3): the request the biped's timer, its state 3 move and others make of
//! the animation block, over the biped's record and the guest functions it
//! still needs ([`BipedHost::animation_start`], [`BipedHost::channels_reset`],
//! [`BipedHost::block_busy`], [`BipedHost::object_rate`],
//! [`BipedHost::channels_update`]).

use super::state::animation_block;
use super::{BipedHost, NONE, core};
use crate::anim_channels::block;
use guest_layout::Off;

/// The request word that names no animation (`7000101`).
pub const PROBE: u32 = 0x0700_0101;
/// `[468684 + 8k]` (k < 4): a name, and at `+4` the block name it stands for.
const NAME_TABLE: u32 = 0x0046_8684;
/// The split-screen byte that suppresses the second-player flag.
const SPLIT_FLAG: u32 = 0x0051_07f8;
/// `[4454e4]`, the floor of the speed (`1137b0`).
const K_BASE: u32 = 0x0044_54e4;
/// `[45dcd0]`, the speed of the slow names.
const K_SLOW: u32 = 0x0045_dcd0;
/// `[45dbd8]`, the speed that must be exceeded to change the object's rate.
const K_ZERO: u32 = 0x0045_dbd8;
/// The names whose speed is `[45dcd0]`.
const SLOW_NAMES: [u32; 3] = [0x0900_0020, 0x0900_001f, 0x0900_06b2];
/// The four action names that cut a speed to the base (`a000014`,
/// `9000015`, `9000016`, `a000017`).
const CUT_NAMES: [u32; 4] = [0x0a00_0014, 0x0900_0015, 0x0900_0016, 0x0a00_0017];
/// The name `400000c`, which joins them as a request.
const CUT_EXTRA: u32 = 0x0400_000c;
/// The notice's extra flag bits.
const FLAG_SAME: u32 = 0x20;
const FLAG_MAPPED: u32 = 0x40;
const FLAG_SECOND: u32 = 0x200;
/// The argument `1cd070` ends with.
const START_MASK: u32 = 0x3f;
/// The body offsets: the object's `+13c` (a link, none when absent) and the
/// unit's channels block (`[body+33e]`).
const LINK: Off<u32> = Off::new(0x13c);
const CHANNELS: Off<u16> = Off::new(0x33e);

/// `1137b0 (eax: name, ecx: block name, dl: flag; stack: 0, floor) ->
/// xmm0`; `ret 8`. The speed of the notice: `[4454e4]`, or `[45dcd0]` for
/// the three slow names, cut back to the base by a flag or by an action name
/// pair; at least `floor` (a compare that keeps `floor` unless the speed is
/// greater).
pub fn speed(host: &impl BipedHost, name: u32, block_name: u32, flag: u8, floor: f32) -> f32 {
    speed_of(f32::from_bits(host.read32(K_BASE)), f32::from_bits(host.read32(K_SLOW)), name, block_name, flag, floor)
}

/// [`speed`] over its two image words: `base` (`[4454e4]`) and `slow`
/// (`[45dcd0]`). The unit notice (`crate::unit_update::anim_notice`) runs
/// it too.
pub fn speed_of(base: f32, slow: f32, name: u32, block_name: u32, flag: u8, floor: f32) -> f32 {
    let mut speed = base;
    if SLOW_NAMES.contains(&name) {
        speed = slow;
    }
    if flag != 0 {
        speed = base;
    }
    if block_name == CUT_EXTRA {
        if CUT_NAMES.contains(&name) {
            speed = base;
        }
    } else if CUT_NAMES.contains(&block_name) && (CUT_NAMES.contains(&name) || name == CUT_EXTRA) {
        speed = base;
    }
    if speed > floor { speed } else { floor }
}

/// The body offset of `object`'s channels block.
fn channels(host: &impl BipedHost, object: u32) -> usize {
    usize::try_from(i16::from_ne_bytes(core(host, object, CHANNELS).to_ne_bytes()))
        .unwrap_or_else(|_| panic!("biped notice: the biped has no channels block"))
}

/// `10f430 (eax: flags; stack: object, a1..a6) -> al`; `ret 1c`.
///
/// `flags` is `eax`; its low byte is the answer unless a callee gives
/// another. The block name (`+7c`) sets bit `20` of the flags when it is the
/// request's name `a4` (or `a4` is [`PROBE`]), else bit `40` when the table
/// of four names maps `a4` to it; a link at body `+13c` outside split screen
/// sets `200`. A request that is [`PROBE`] twice over (`a1` and `a4`) answers
/// 1 at once; else `1cd070` starts the animation (`a1`, `a2`, `a3`, the
/// flags, `3f`) and a false answer ends the notice. The block's earlier name
/// (`+70`) is compared with `a1`: when it equals it or `a1` is [`PROBE`] the
/// notice changes the channels when the byte `a6` is set, else always; the
/// channels block's bit 1 then follows `1cc0a0` over the reset `113740`.
/// With neither a change nor a request that moves (`a4` the block's name or
/// [`PROBE`], and no `a6`) the notice ends. Last the speed ([`speed`], with
/// the change as the flag and `a5` as the floor): over `[45dbd8]` and
/// with the block's bit 4 (`+6c`) clear it is the object's rate (`ba350`),
/// then `113410`.
pub async fn notice<H: BipedHost>(host: &mut H, flags: u32, object: u32, a: [u32; 6]) -> u8 {
    let [a1, a2, a3, a4, a5, a6] = a;
    let at = animation_block(host, object);
    let guest_block = host.body_addr(object).wrapping_add(at as u32);
    let name = host.rec(object).body_u32(at + block::NAME_B);
    let before = host.rec(object).body_u32(at + block::NAME_A);
    let mut flags = flags;
    if name != NONE {
        if name == a4 || a4 == PROBE {
            flags |= FLAG_SAME;
        } else {
            let mapped =
                (0..4).find(|&k| host.read32(NAME_TABLE + 8 * k) == a4).map_or(NONE, |k| host.read32(NAME_TABLE + 8 * k + 4));
            if name == mapped {
                flags |= FLAG_MAPPED;
            }
        }
    }
    if core(host, object, LINK) != NONE && host.read8(SPLIT_FLAG) == 0 {
        flags |= FLAG_SECOND;
    }
    let answer: u8 = if a1 == PROBE && a4 == a1 {
        1
    } else {
        let answered = host.animation_start(guest_block, a4, [a1, a2, a3, flags, START_MASK]).await;
        if answered == 0 {
            return 0;
        }
        answered
    };
    let change = if before == a1 || a1 == PROBE { a6 as u8 != 0 } else { true };
    let moves = !((name == a4 || a4 == PROBE) && a6 as u8 == 0);
    if change {
        host.channels_reset(object).await;
        let busy = host.block_busy(guest_block).await;
        let at_channels = channels(host, object);
        let byte = host.rec(object).body_u8(at_channels);
        let byte = if busy { byte | 2 } else { byte & !2 };
        host.rec_mut(object).set_body_u8(at_channels, byte);
    } else if !moves {
        return answer;
    }
    // `dl` is the change byte retail writes over `a1` (`10f50d`, `10f51a`).
    let rate = speed(host, a4, name, u8::from(change), f32::from_bits(a5));
    if rate > f32::from_bits(host.read32(K_ZERO)) && (host.rec(object).body_u8(at + block::FLAGS) >> 4) & 1 == 0 {
        host.object_rate(object, rate.to_bits()).await;
    }
    host.channels_update(object).await;
    answer
}

#[cfg(test)]
mod tests {
    use super::super::fake::{Fake, block_on};
    use super::*;
    use crate::ObjectCore;

    const K: [(u32, f32); 3] = [(K_BASE, 1.0), (K_SLOW, 0.5), (K_ZERO, 0.0)];

    fn world(name: u32, before: u32) -> (Fake, u32) {
        let mut f = Fake::default();
        let o = f.biped();
        for (at, v) in K {
            f.put(at, v.to_bits());
        }
        super::super::set_core(&mut f, o, ObjectCore::ANIMATION_MANAGER, 0x200);
        super::super::set_core(&mut f, o, CHANNELS, 0x300);
        f.rec_mut(o).set_body_u32(0x200 + block::NAME_B, name);
        f.rec_mut(o).set_body_u32(0x200 + block::NAME_A, before);
        super::super::set_core(&mut f, o, LINK, NONE);
        (f, o)
    }

    #[test]
    fn a_probe_twice_over_answers_one_and_skips_the_start() {
        let (mut f, o) = world(7, 7);
        let al = block_on(notice(&mut f, 2, o, [PROBE, 0, 0, PROBE, 0, 1]));
        assert_eq!(al, 1);
        assert!(f.log.iter().all(|l| !l.starts_with("animation_start")));
    }

    #[test]
    fn a_refused_start_ends_the_notice() {
        let (mut f, o) = world(7, 7);
        f.answers.insert(0x1cd070, false);
        assert_eq!(block_on(notice(&mut f, 2, o, [1, 2, 3, 4, 0, 0])), 0);
        assert_eq!(f.log.len(), 1);
    }

    #[test]
    fn the_speed_is_the_base_cut_or_slow_and_never_under_the_floor() {
        let (f, _) = world(1, 1);
        assert_eq!(speed(&f, 0x0900_0020, 0, 0, 0.0), 0.5);
        assert_eq!(speed(&f, 0x0900_0020, 0, 1, 0.0), 1.0);
        assert_eq!(speed(&f, 0x0a00_0014, CUT_EXTRA, 0, 0.0), 1.0);
        assert_eq!(speed(&f, CUT_EXTRA, 0x0900_0015, 0, 0.0), 1.0);
        assert_eq!(speed(&f, 5, 0x0900_0015, 0, 0.0), 1.0);
        assert_eq!(speed(&f, 0x0900_0020, 0, 0, 2.0), 2.0);
        assert!(speed(&f, 1, 2, 0, f32::NAN).is_nan());
    }
}
