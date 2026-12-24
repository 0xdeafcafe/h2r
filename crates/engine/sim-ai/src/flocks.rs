//! Flocks (lane 1): the refs `291000` to `292000` and the flocks `292000` to `296000`.

use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::foreign;
use crate::fp;
use crate::x;

const NONE: u32 = u32::MAX;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x293830, "flocks::flocks_update"),
    (0x292130, "flocks::actor_move_initialize"),
    (0x293b30, "flocks::flock_update"),
    (0x2955b0, "flocks::flock_boid_iterator_next"),
    (0x295600, "flocks::perlin_state_update"),
    (0x295970, "flocks::gravemind_initialize_for_new_map"),
    (0x295bd0, "flocks::gravemind_handle_group_dialogue"),
    (0x2959c0, "flocks::gravemind_update"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];

/// The drifting target a swarm object and a flock keep: `0x1c` bytes, a period and
/// its counter, the target and the point it left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wander {
    /// `+0`: ticks in a period.
    pub period: i16,
    /// `+2`: ticks into it.
    pub counter: i16,
    /// `+4`: where it is heading.
    pub target: [f32; 3],
    /// `+0x10`: where it left from.
    pub prev: [f32; 3],
}

impl Wander {
    /// Bytes of the structure.
    pub const SIZE: usize = 0x1c;

    /// Decodes the structure from its bytes.
    pub fn from_bytes(b: &[u8; Self::SIZE]) -> Self {
        let f = |at: usize| f32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
        Wander {
            period: i16::from_le_bytes([b[0], b[1]]),
            counter: i16::from_le_bytes([b[2], b[3]]),
            target: [f(4), f(8), f(0xc)],
            prev: [f(0x10), f(0x14), f(0x18)],
        }
    }

    /// The structure's bytes.
    pub fn to_bytes(&self) -> [u8; Self::SIZE] {
        let mut b = [0u8; Self::SIZE];
        b[0..2].copy_from_slice(&self.period.to_le_bytes());
        b[2..4].copy_from_slice(&self.counter.to_le_bytes());
        for (i, v) in self.target.iter().enumerate() {
            b[4 + 4 * i..8 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        for (i, v) in self.prev.iter().enumerate() {
            b[0x10 + 4 * i..0x14 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        b
    }
}

/// `293830`: the sixth system: each flock of the array is stepped (`293b30`) in slot order,
/// for as long as the AI update stays enabled.
pub async fn flocks_update(cx: &mut AiCx<'_>) {
    let mut at: i32 = -1;
    while cx.ai.globals.enabled() != 0 {
        let from = at + 1;
        let high = cx.ai.flocks.high_water() as i32;
        let Some(i) = (from.max(0)..high).find(|&i| cx.ai.flocks.handle_at(i as u16).is_some()) else {
            return;
        };
        let h = cx.ai.flocks.handle_at(i as u16).expect("a slot just found is live");
        at = i;
        flock_update(cx, h).await;
    }
}

/// The two words `2955b0` walks a flock's objects with, on its caller's stack: the next object
/// to yield and the one it just yielded.
#[derive(Clone, Copy, Debug)]
pub struct FlockIter {
    /// `+0`: the next object, none at the end of the chain.
    pub next: u32,
    /// `+4`: the object the last call returned.
    pub current: u32,
}

/// `2955b0` (`edx` the iterator): the next object of a flock's chain. `current` becomes `next`; with
/// none there the call yields nothing. Otherwise the object is yielded, and `next` becomes the link
/// at `+8` of the swarm block in its body when the body holds one (its word at `+0x134` is 1, the block
/// at the signed offset `+0x13a`), none when it does not. Retail yields the body's address; this is
/// the object, which `current` also names. (A block at address zero would end the chain too; a body
/// never starts there.)
pub fn flock_boid_iterator_next(cx: &mut AiCx, it: &mut FlockIter) -> Option<Handle> {
    let at = it.next;
    it.current = at;
    if at == NONE {
        return None;
    }
    let body = cx.obj(at);
    if body.field(foreign::FLOCK_OBJECT_134) == 1 {
        let block = i32::from(body.field(foreign::FLOCK_OBJECT_13A)) as u32;
        it.next = body.field(foreign::block_word(block, 8));
    } else {
        it.next = NONE;
    }
    Some(Handle::from_raw(at))
}

/// The flock a handle names (the low word, no salt compare; a free slot as [`crate::slots`]).
#[track_caller]
fn flock_of<'a>(cx: &'a AiCx<'_>, flock: Handle) -> &'a crate::records::Flock {
    crate::slot!(cx.ai, flocks, flock.raw())
}

/// `293b30` (`ebx` a flock handle): one flock's step. A flock whose definition lies in the loaded
/// bsp runs `2938c0`, which marks its objects; if that says so, its spawn timer runs down and, when
/// the flock has room and spawns, `293130` makes an object and the timer is drawn between one and
/// one and a half times the ticks of `1 / rate` seconds. Then, while it holds any object, `293a20`
/// runs and each object's swarm block is stepped: a block flagged `+0xc` has its object released
/// (`b8540`), a block flagged `+0xe` is handed to `294380` and its counter cleared, any other
/// counts a tick in `+0x10` and is flagged `+0xc` once the count passes three seconds of ticks.
pub async fn flock_update(cx: &mut AiCx<'_>, flock: Handle) {
    let definition = flock_of(cx, flock).definition();
    if definition < 0 {
        return;
    }
    let Some(def) = cx.tags.scenario_flock(definition) else {
        return;
    };
    if def.bsp != cx.ai.word_4686c4 {
        crate::slot_mut!(cx.ai, flocks, flock.raw()).set_o0c(0);
        return;
    }
    if x::ai::flock_update_activation_status(cx, flock).await {
        {
            let f = crate::slot_mut!(cx.ai, flocks, flock.raw());
            let timer = f.spawn_timer();
            if timer > 0 {
                f.set_spawn_timer(timer - 1);
            }
        }
        let (room, timer, spawning, count) = {
            let f = flock_of(cx, flock);
            (f.o10(), f.spawn_timer(), f.spawning(), f.count())
        };
        if room > 0 && count < def.max_objects && !(timer > 0) && spawning != 0 {
            let mut rate = 1.0f32;
            if def.f1c > 0.0 {
                rate = def.f1c;
            }
            if x::ai::flock_create_creature(cx, flock).await != NONE {
                let ticks = x::game::game_seconds_to_ticks_round(cx, 1.0f32 / rate);
                let r = cx.rng.next_u32() >> 16;
                let whole = ticks.wrapping_mul(3);
                let one_and_half = (whole - (whole >> 31)) >> 1;
                let spread = i32::from(one_and_half as i16) - i32::from(ticks as i16);
                let scaled = (spread.wrapping_mul(r as i32) as u32) >> 16;
                let timer = scaled.wrapping_add(ticks as u32) as u16 as i16;
                crate::slot_mut!(cx.ai, flocks, flock.raw()).set_spawn_timer(timer);
            }
        }
    }
    if flock_of(cx, flock).count() <= 0 {
        return;
    }
    x::ai::flock_update_danger(cx, flock).await;
    let mut it = FlockIter { next: flock_of(cx, flock).first_object(), current: NONE };
    let x = fp::x87();
    while let Some(object) = flock_boid_iterator_next(cx, &mut it) {
        let body = cx.obj(object.raw());
        if body.field(foreign::FLOCK_OBJECT_134) != 1 {
            continue;
        }
        let block = i32::from(body.field(foreign::FLOCK_OBJECT_13A)) as u32;
        let (released, handed) = (
            body.field(foreign::block_at::<u8>(block, 0xc)),
            body.field(foreign::block_at::<u8>(block, 0xe)),
        );
        if released != 0 {
            x::obj::object_delete(cx, object).await;
        } else if handed != 0 {
            x::ai::boid_update(cx, flock, object).await;
            cx.obj_mut(object.raw()).set_field(foreign::block_at::<i16>(block, 0x10), 0);
        } else {
            let rate = f32::from(cx.tick.rate_hz as i16);
            let counter = {
                let b = cx.obj_mut(object.raw());
                let v = b.field(foreign::block_at::<i16>(block, 0x10)).wrapping_add(1);
                b.set_field(foreign::block_at::<i16>(block, 0x10), v);
                v
            };
            let limit = x.fist32(fp::ld(&x, rate * 3.0));
            if i32::from(counter) > limit {
                cx.obj_mut(object.raw()).set_field(foreign::block_at::<u8>(block, 0xc), 1);
            }
        }
    }
}

/// `295970`: the script globals' state is reset: mode, ticks and counts zero, no pick time, nobody picked.
pub fn gravemind_initialize_for_new_map(cx: &mut AiCx) {
    let g = &mut cx.ai.script_globals;
    g.set_mode(0);
    g.set_ticks(0);
    g.set_waited(0);
    g.set_o6(0);
    g.set_picked_at(NONE);
    g.set_countdown([0; 3]);
    g.set_picked([NONE; 3]);
}

/// The flock direction tables `292130` fills in (`0x5044d8` to `0x5047f4`, contiguous): static and
/// derived, so they are the store's and never saved.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FlockTables {
    /// `0x5044d8`: sixteen entries of seven floats, the entry for `(o, j)` at index `o + 2 j`:
    /// `[0.7, 0.0 * f, cos g * f, sin g * f, cos e, cos g * sin e, sin g * sin e]` with `e` the
    /// `o`th of two angles, `f` the `o`th of two scales and `g` the `j`th of eight angles.
    pub rings: [[f32; 7]; 16],
    /// `0x504698`: eight entries of three floats, `[0.0, cos g, sin g]`.
    pub circle: [[f32; 3]; 8],
    /// `0x5046f8`: nine entries of seven floats: `[1.0, 0.0, cos a * d * 0.7, sin a * d * 0.7,
    /// cos t, sin t * cos a, sin t * sin a]` with `t` the product of a base angle and the `i`th
    /// of nine factors.
    pub fans: [[f32; 7]; 9],
}

/// `[0x44af84]`: the nine angles `a` of the fans.
const FAN_ANGLES: [u32; 9] = [
    0x0000_0000, 0x0000_0000, 0x3fc9_0fdb, 0x4049_0fdb, 0x4096_cbe4, 0x0000_0000, 0x3fc9_0fdb, 0x4049_0fdb, 0x4096_cbe4,
];
/// `[0x44af60]`: the nine factors `c` of the fans' tilt `t`.
const FAN_TILT: [u32; 9] = [
    0x0000_0000, 0x3e99_999a, 0x3e99_999a, 0x3e99_999a, 0x3e99_999a, 0x3f80_0000, 0x3f80_0000, 0x3f80_0000, 0x3f80_0000,
];
/// `[0x44af3c]`: the nine factors `d` of the fans' spread.
const FAN_SPREAD: [u32; 9] = [
    0x0000_0000, 0x3f00_0000, 0x3f00_0000, 0x3f00_0000, 0x3f00_0000, 0x3f80_0000, 0x3f80_0000, 0x3f80_0000, 0x3f80_0000,
];
/// `[0x44afac]`: the eight angles `g` of the rings and the circle.
const RING_ANGLES: [u32; 8] = [
    0x0000_0000, 0x3f49_0fdb, 0x3fc9_0fdb, 0x4016_cbe4, 0x4049_0fdb, 0x407b_53d2, 0x4096_cbe4, 0x40af_ede0,
];
/// `[0x44afcc]`: the two scales `f` of the rings.
const RING_SCALE: [u32; 2] = [0x3f33_3333, 0x3f80_0000];
/// `[0x55e5b4]`, `[0x55e5b8]`: the two angles `e` of the rings, set before the AI runs by the
/// image's static initialisers (`0x3785f0`, from `[0x45dcd4]` and `[0x45e650]`).
const RING_TILT: [u32; 2] = [0x3f06_0a92, 0x3f75_be0b];
/// `[0x55e5b0]`: the fans' base angle, set the same way (`0x3785d0`, from `[0x45e64c]`).
const FAN_BASE: u32 = 0x3d56_7750;
/// `[0x45dd1c]`: 0.7.
const SEVEN_TENTHS: u32 = 0x3f33_3333;

/// `292130`: the flock direction tables at `0x5044d8..0x5047f4` (`Ai::flock_tables`), computed once
/// at init from the static angle tables with `fsin` and `fcos` on the x87, each result stored as an
/// `f32` and the products in the unit the instructions are in: the fans' in the x87, the rings' in SSE.
pub fn actor_move_initialize(cx: &mut AiCx) {
    let x = fp::x87();
    let ld = |bits: u32| x.load32(bits);
    let f = |bits: u32| f32::from_bits(bits);
    let tables = &mut cx.ai.flock_tables;
    for i in 0..9 {
        let sin_a = x.sin(ld(FAN_ANGLES[i]));
        let cos_a = x.cos(ld(FAN_ANGLES[i]));
        let tilt = x.mul(ld(FAN_BASE), ld(FAN_TILT[i]));
        let sin_t = f(x.store32(x.sin(tilt)));
        let spread_cos = x.mul(x.mul(cos_a, ld(FAN_SPREAD[i])), ld(SEVEN_TENTHS));
        let spread_sin = x.mul(x.mul(sin_a, ld(FAN_SPREAD[i])), ld(SEVEN_TENTHS));
        let cos_t = x.cos(tilt);
        tables.fans[i] = [
            1.0,
            0.0,
            f(x.store32(spread_cos)),
            f(x.store32(spread_sin)),
            f(x.store32(cos_t)),
            f(x.store32(x.mul(ld(sin_t.to_bits()), cos_a))),
            f(x.store32(x.mul(ld(sin_t.to_bits()), sin_a))),
        ];
    }
    for o in 0..2 {
        let scale = f(RING_SCALE[o]);
        let sin_e = f(x.store32(x.sin(ld(RING_TILT[o]))));
        let cos_e = f(x.store32(x.cos(ld(RING_TILT[o]))));
        for j in 0..8 {
            let cos_g = f(x.store32(x.cos(ld(RING_ANGLES[j]))));
            let sin_g = f(x.store32(x.sin(ld(RING_ANGLES[j]))));
            tables.circle[j] = [0.0, cos_g, sin_g];
            tables.rings[o + 2 * j] = [f(SEVEN_TENTHS), 0.0 * scale, cos_g * scale, sin_g * scale, cos_e, cos_g * sin_e, sin_g * sin_e];
        }
    }
}

/// `295600` (`eax` the wander, `edi` the output, `bl` `flat`; stack `amp`, `lo`, `hi`): one tick of a
/// drifting target. A new period (when the counter passes the period) leaves from the point it
/// had reached, draws a target within `+-amp` (its z zero when `flat`) and a period of `lo..hi` seconds
/// in ticks; the output is the blend of the two by half a cosine.
pub fn perlin_state_update(cx: &mut AiCx, w: &mut Wander, amp: f32, lo: f32, hi: f32, flat: bool) -> [f32; 3] {
    let x = fp::x87();
    w.counter = w.counter.wrapping_add(1);
    if w.counter > w.period {
        w.prev = w.target;
        let neg = 0.0f32 - amp;
        let draw = |cx: &mut AiCx, a: f32, b: f32| f32::from_bits(x.store32(fp::rand_range(&x, cx.rng, a, b)));
        w.target[0] = draw(cx, neg, amp);
        w.target[1] = draw(cx, neg, amp);
        w.target[2] = if flat { 0.0 } else { draw(cx, neg, amp) };
        let seconds = draw(cx, lo, hi);
        let rate = i64::from(cx.tick.rate_hz as i16);
        let scaled = f32::from_bits(x.store32(x.mul(x.int(rate), fp::ld(&x, seconds))));
        let n = x.fist32(fp::ld(&x, scaled));
        let ticks = if n < 1 {
            1
        } else {
            let again = rate as i32 as f32 * seconds;
            x.fist32(fp::ld(&x, again))
        };
        w.period = ticks as i16;
        w.counter = 0;
    }
    let s = if w.period > 0 {
        let t = x.div(x.int(i64::from(w.counter)), x.int(i64::from(w.period as i32)));
        let t = x.mul(t, x.load32(std::f32::consts::PI.to_bits()));
        let t = x.cos(t);
        let t = x.mul(t, x.load32(0.5f32.to_bits()));
        let t = x.add(t, x.load32(0.5f32.to_bits()));
        f32::from_bits(x.store32(t))
    } else {
        0.0
    };
    let k = 1.0f32 - s;
    let mut out = [0.0f32; 3];
    out[0] = (w.target[0] - w.prev[0]) * k + w.prev[0];
    out[1] = k * (w.target[1] - w.prev[1]) + w.prev[1];
    out[2] = if flat { 0.0 } else { (w.target[2] - w.prev[2]) * k + w.prev[2] };
    out
}

/// `295bd0` (`flag` on the stack): picks up to three actors for the command scripts' next
/// notice: each active actor whose character wants it, that has a unit, scored by how long its
/// prop has gone unseen; the three best are drawn a countdown of `0.2..1.5` seconds of ticks and
/// stored in the script globals.
pub fn gravemind_handle_group_dialogue(cx: &mut AiCx, flag: bool) {
    let x = fp::x87();
    const BEST_LOW: f32 = 25.0;
    const PENALTY: f32 = 24.0;
    let mut scores = [0.0f32; 3];
    let mut picked = [NONE; 3];
    let mut count: u16 = 0;
    let mut threshold = 0.0f32;
    let mut it = crate::actors::ActorIter::new(true);
    while let Some(h) = crate::actors::actor_iterator_next(cx, &mut it) {
        let (character, unit, prop_ref) = {
            let a = cx.actor(h);
            (a.character(), a.unit(), a.o338())
        };
        if character == NONE {
            continue;
        }
        let Some(flags) = cx.tags.character_block_34_flags(character) else {
            continue;
        };
        if flags >> 3 & 1 == 0 {
            continue;
        }
        if unit == NONE {
            continue;
        }
        let mut score = 0.0f32;
        if prop_ref != NONE {
            let r = crate::slot!(cx.ai, prop_refs, prop_ref);
            let (kind, unseen) = (r.o24(), r.o28());
            if BEST_LOW > unseen {
                let mut extra = 0.0f32;
                if flag && !(1..=2).contains(&kind) {
                    extra = PENALTY;
                }
                score = (BEST_LOW - unseen) + extra;
            }
        }
        if !(score > threshold) {
            continue;
        }
        // The slot this score takes: the next free one, or the first holding the lowest.
        let at = if count >= 3 {
            let Some(i) = (0..3).find(|&i| scores[i] == threshold) else {
                continue;
            };
            i
        } else {
            count as usize
        };
        picked[at] = h.raw();
        scores[at] = score;
        if count < 3 {
            count += 1;
        }
        if count >= 3 {
            // Retail copies the new score where the lowest should go: a bug the port keeps.
            threshold = f32::MAX;
            for s in scores {
                if threshold > s {
                    threshold = score;
                }
            }
        }
    }
    {
        let g = &mut cx.ai.script_globals;
        g.set_countdown([0; 3]);
        g.set_picked([NONE; 3]);
    }
    if (count as i16) <= 0 {
        return;
    }
    let rate = i64::from(cx.tick.rate_hz as i16);
    let mut countdown = [0i16; 3];
    let mut out = [NONE; 3];
    for i in 0..count as usize {
        let r = fp::rand_real(&x, cx.rng);
        let r = x.mul(r, x.load32(1.3f32.to_bits()));
        let r = x.add(r, x.load32(0.2f32.to_bits()));
        let r = x.mul(r, x.int(rate));
        let v = f32::from_bits(x.store32(r));
        countdown[i] = x.fist32(fp::ld(&x, v)) as i16;
        out[i] = picked[i];
    }
    let g = &mut cx.ai.script_globals;
    g.set_countdown(countdown);
    g.set_picked(out);
}

/// `2959c0`: the command scripts' notice state for the tick: the countdowns of the three picked
/// actors run down and send the actor's unit the notice when one ends; then the mode
/// (waiting or running) decides, from the scenario's three durations, whether to pick again.
pub async fn gravemind_update(cx: &mut AiCx<'_>) {
    let now = cx.tick.tick;
    let Some(block) = cx.tags.scenario_ai() else {
        return;
    };
    let rate = cx.tick.rate_hz as i16;
    {
        let g = &mut cx.ai.script_globals;
        let t = g.ticks().wrapping_add(1);
        g.set_ticks(if t > 0x1388 { 0x1388 } else { t });
    }
    if cx.ai.script_globals.picked_at() != NONE {
        let x = fp::x87();
        let scaled = f32::from(rate) * 10.0;
        let limit = x.fist32(fp::ld(&x, scaled));
        let since = now.wrapping_sub(cx.ai.script_globals.picked_at()) as i32;
        if since > limit {
            cx.ai.script_globals.set_picked_at(NONE);
            cx.ai.script_globals.set_waited(0);
        }
    }
    for i in 0..3usize {
        let mut countdown = cx.ai.script_globals.countdown();
        if countdown[i] > 0 {
            countdown[i] -= 1;
            cx.ai.script_globals.set_countdown(countdown);
            if countdown[i] == 0 {
                let picked = cx.ai.script_globals.picked()[i];
                let unit = cx.actor(Handle::from_raw(picked)).unit();
                if unit != NONE {
                    let code = if cx.ai.script_globals.mode() != 0 { 0x11 } else { 0x10 };
                    x::unit::unit_scream(cx, NONE, code, Handle::from_raw(unit), 0xe, 0).await;
                }
            }
        }
    }
    let x = fp::x87();
    let reset = |cx: &mut AiCx, mode: i16, flag: bool| {
        gravemind_handle_group_dialogue(cx, flag);
        let g = &mut cx.ai.script_globals;
        g.set_mode(mode);
        g.set_ticks(0);
        g.set_waited(0);
        g.set_held(0);
    };
    let scale = |seconds: f32| {
        let v = f32::from(rate) * seconds;
        x.fist32(fp::ld(&x, v))
    };
    match cx.ai.script_globals.mode() {
        0 => {
            if cx.ai.script_globals.waited() >= 3 {
                reset(cx, 1, false);
            }
        }
        1 => {
            let g = &cx.ai.script_globals;
            let (ticks, held, flag) = (g.ticks(), g.held(), g.flag_10());
            if i32::from(ticks) > scale(block.f8)
                || i32::from(held) > scale(block.f4)
                || (flag != 0 && i32::from(held) > scale(block.f0))
            {
                reset(cx, 0, true);
            }
        }
        _ => {}
    }
    if cx.ai.script_globals.flag_10() != 0 {
        cx.ai.script_globals.set_held(0);
        cx.ai.script_globals.set_flag_10(0);
    }
}
