//! Friendlies in the way (lane 1, `1c8940` to `1c9290`): the units an actor must not hit when it
//! throws or fires, and the two checks that use them.
//!
//! `1c89b0` lists, from the actor's clump, its prop references and (in a game where the actor's
//! team stands with team 1) the players, the friendly bipeds near the line, as 40-byte elements
//! ([`Candidate`], `1c8940`). `1c8d20` tests a ray against them; `1c9290` walks a thrown arc
//! (the position moves by velocity and a gravity term) in 0.2-second steps against the level
//! (`1697c0`) and against the same list.

use sim_world::Handle;

use crate::actors::{position_record, record_bytes};
use crate::cx::AiCx;
use crate::entry::{Args, Entry, Port, Reg, Ret, RetKind, Sig};
use crate::foreign;
use crate::x;

const NONE: u32 = u32::MAX;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x1c8940, "friendly::ai_generate_line_of_fire_pill"),
    (0x1c89b0, "friendly::ai_find_line_of_fire_friend_pills"),
    (0x1c8d20, "friendly::ai_test_line_of_fire"),
    (0x1c9290, "friendly::ai_test_ballistic_line_of_fire"),
];

/// Functions of this module called from outside the AI: the fire behaviours' retail callers.
pub const ENTRIES: &[Entry] = &[
    Entry::new(0x1c8d20, Sig::new(&[Reg::Eax, Reg::Ecx], 3, RetKind::Al), thunk_ai_test_line_of_fire).replaces_guest(),
    Entry::new(0x1c9290, Sig::new(&[Reg::Eax, Reg::Ecx, Reg::Edx], 4, RetKind::Al), thunk_ai_test_ballistic_line_of_fire).replaces_guest(),
];

type Fut<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>>;

/// The three floats at the guest pointer `at`.
fn mem_vec3(cx: &mut AiCx, at: u32) -> [f32; 3] {
    let mut b = [0u8; 12];
    cx.mem_read(at, &mut b);
    std::array::from_fn(|i| f32::from_bits(u32::from_le_bytes([b[i * 4], b[i * 4 + 1], b[i * 4 + 2], b[i * 4 + 3]])))
}

/// Stack 2 is the out word's pointer: written with the friendly's prop reference (none on a miss)
/// unless it is null, as the guest does.
/// `1c8d20`.
fn thunk_ai_test_line_of_fire<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        let direction = mem_vec3(cx, args.eax());
        let origin = mem_vec3(cx, args.stack(1));
        let (clear, tag) = ai_test_line_of_fire(cx, direction, Handle::from_raw(args.ecx()), args.stack(0), origin).await;
        if args.stack(2) != 0 {
            cx.set_mem_u32(args.stack(2), tag);
        }
        Ret::al(clear)
    })
}

/// `1c9290`.
fn thunk_ai_test_ballistic_line_of_fire<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        let velocity = mem_vec3(cx, args.eax());
        let start = mem_vec3(cx, args.edx());
        let clear = ai_test_ballistic_line_of_fire(cx, velocity, Handle::from_raw(args.ecx()), start, args.stack_f32(0), args.stack_f32(1), args.stack(2), args.stack(3) as u8 != 0).await;
        Ret::al(clear)
    })
}

/// The elements the caller's stack array holds: `1c8d20` and `1c9290` pass 32.
pub const CANDIDATES: usize = 32;

/// `[0x4407b8]`: what a candidate's radius is widened by.
const RADIUS_MARGIN: f32 = f32::from_bits(0x3e19_999a);
/// `[0x45dc84]`: the share of its time an arc is walked.
const ARC_SHARE: f32 = f32::from_bits(0x3f66_6666);
/// `[0x45dc5c]`: the arc's step, in seconds.
const ARC_STEP: f32 = f32::from_bits(0x3e4c_cccd);
/// `[0x45dbbc]`: a half.
const HALF: f32 = f32::from_bits(0x3f00_0000);
/// The test flags `1c9290` hands `1697c0`: level and objects, with the bit `1c9290`'s flag clears.
const ARC_FLAGS: u32 = 0x1580_8c2f;
/// The same without bit 5 of the low byte, when the flag is set.
const ARC_FLAGS_FLAGGED: u32 = 0x1580_8c0f;
/// The position record's byte `+0x5e` and word `+0x3c`, which `1c89b0` tests (`25d690`'s record).
const RECORD_5E: usize = 0x5e;
const RECORD_3C: usize = 0x3c;

/// One element of the list `1c89b0` fills (40 bytes in retail).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Candidate {
    /// `+0`: the height is zero, so the candidate is a sphere, not a vertical segment.
    pub round: bool,
    /// `+4`: the point `df5f0` gives for the object.
    pub point: [f32; 3],
    /// `+0x10`: the segment from `point`, straight up by the height.
    pub vector: [f32; 3],
    /// `+0x1c`: the prop reference the candidate came from, none for a clump mate or a player.
    pub tag: u32,
    /// `+0x20`: the object.
    pub object: u32,
    /// `+0x24`: the radius `df5f0` gives, widened.
    pub radius: f32,
}

/// `1c8940` (`esi` the element, written; `edi` an object; stack 0 a prop reference or none): the
/// element for the object: `df5f0`'s point, height and radius.
pub async fn ai_generate_line_of_fire_pill(cx: &mut AiCx<'_>, object: u32, tag: u32) -> Candidate {
    let (point, height, radius) = x::obj::biped_get_physics_pill_from_definition(cx, object).await;
    Candidate {
        round: height == 0.0,
        point,
        vector: [0.0, 0.0, height],
        tag,
        object,
        radius: radius + RADIUS_MARGIN,
    }
}

/// Retail's candidate array is the caller's stack buffer: a third loop that never tests the limit can
/// run past it, a named crash here.
fn put(out: &mut [Candidate], at: i16, c: Candidate) {
    match out.get_mut(at as usize) {
        Some(slot) => *slot = c,
        None => panic!("sim-ai: friendly candidate {at} is past the caller's {} elements", out.len()),
    }
}

/// `1c89b0` (stdcall: `actor`, `max`, `out`): the friendlies near `actor`'s aim, up to `max` for the
/// first two sources: the actor's clump mates that drive a biped and hold no target; the objects
/// of its prop references that are non-hostile, in view of the actor, level 1 and bipeds; and, when
/// its team stands with team 1, every player's biped that is neither riding the actor's target
/// nor in a vehicle it rides. Returns how many it put in `out`.
pub async fn ai_find_line_of_fire_friend_pills(cx: &mut AiCx<'_>, actor: Handle, max: i16, out: &mut [Candidate]) -> i16 {
    let mut count: i16 = 0;
    let clump = cx.actor(actor).clump();
    if clump != NONE {
        let mut cursor = crate::slot!(cx.ai, clumps, clump).first_actor();
        while cursor != NONE {
            let at = cursor;
            let (next, unit, target) = {
                let a = cx.actor(Handle::from_raw(at));
                (a.next_in_clump(), a.unit(), a.o26c())
            };
            cursor = next;
            if at == actor.raw() || count >= max || unit == NONE || target != NONE {
                continue;
            }
            if cx.obj(unit).kind != 0 {
                continue;
            }
            put(out, count, ai_generate_line_of_fire_pill(cx, unit, NONE).await);
            count += 1;
        }
    }
    let mut pr = cx.actor(actor).prop_refs();
    while pr != NONE {
        let handle = pr;
        let (next, prop, level, object) = {
            let r = crate::slot!(cx.ai, prop_refs, pr);
            (r.next(), r.prop(), r.o24(), r.object())
        };
        let at = position_record(cx, pr);
        pr = next;
        if crate::notices::prop_at(cx, prop).o23() != 0 {
            continue;
        }
        let (flag, word) = {
            let (bytes, base) = record_bytes(cx, at);
            let w = base + RECORD_3C;
            (bytes[base + RECORD_5E], u32::from_le_bytes([bytes[w], bytes[w + 1], bytes[w + 2], bytes[w + 3]]))
        };
        if flag != 0 || level != 1 || word != NONE {
            continue;
        }
        // `shl edx, cl` masks the count to five bits: only a body kind of 0 (mod 32) passes.
        if cx.obj(object).field(foreign::OBJECT_AA) & 0x1f != 0 {
            continue;
        }
        if count >= max {
            continue;
        }
        put(out, count, ai_generate_line_of_fire_pill(cx, object, handle).await);
        count += 1;
    }
    let team = cx.actor(actor).team();
    if x::game::game_team_is_enemy(cx, team, 1).await {
        return count;
    }
    // The players' array, in slot order; the third loop never tests `max`.
    let high_water = cx.players.players.high_water() as i32;
    let mut index: i32 = -1;
    loop {
        let from = index + 1;
        if from < 0 || from >= high_water {
            break;
        }
        let Some(i) = (from..high_water).find(|&i| cx.players.players.handle_at(i as u16).is_some()) else {
            break;
        };
        index = i;
        let player = cx.players.players.handle_at(i as u16).expect("a slot just found is live");
        let unit = cx.players.players.get(player).expect("live").unit();
        if unit == NONE {
            continue;
        }
        if cx.obj(unit).kind != 0 {
            continue;
        }
        let parent = cx.obj(unit).field(foreign::OBJECT_14);
        if parent != NONE {
            let ridden = crate::top_tail::ai_get_root_vehicle(cx, parent);
            if ridden == cx.actor(actor).o26c() {
                continue;
            }
        }
        let tag = x::ai::prop_ref_get_by_object_index(cx, unit, actor, 0).await;
        put(out, count, ai_generate_line_of_fire_pill(cx, unit, tag).await);
        count += 1;
    }
    count
}

/// `1c8d20` (`eax` the ray's direction, `ecx` an actor, stack 0 an object to leave out, stack 1 the
/// ray's origin, stack 2 a pointer for the prop reference of the friendly hit): whether the ray
/// from the origin along the direction misses every friendly `1c89b0` lists but the object, and
/// the prop reference of the one it hits (none when it hits none, or the friendly came from no
/// prop reference). A candidate with no height is a sphere (`11e5e0`), any other a vertical
/// segment (`11ea30`).
pub async fn ai_test_line_of_fire(cx: &mut AiCx<'_>, direction: [f32; 3], actor: Handle, leave_out: u32, origin: [f32; 3]) -> (bool, u32) {
    let mut list = [Candidate::default(); CANDIDATES];
    let count = ai_find_line_of_fire_friend_pills(cx, actor, CANDIDATES as i16, &mut list).await;
    let mut i: i16 = 0;
    if count > 0 {
        loop {
            let c = list[i as usize];
            if c.object != leave_out {
                let hit = if c.round {
                    x::coll::fast_vector_intersects_sphere(cx, c.point, origin, direction, c.radius).await
                } else {
                    x::coll::vector_intersects_pill3d(cx, c.point, c.vector, origin, direction, c.radius).await
                };
                if hit {
                    return (false, c.tag);
                }
            }
            i += 1;
            if i >= count {
                break;
            }
        }
    }
    (true, NONE)
}

/// `1c9290` (`eax` the velocity, `ecx` an actor, `edx` the start; stack 0 the time, stack 1 the
/// gravity term, stack 2 an object to pass through, stack 3 a flag): whether an arc thrown from
/// `start` with `velocity`, for 0.9 of `time` seconds, reaches the end clear of the level and the
/// objects (`1697c0`, passing `pass`) and of every friendly `1c89b0` lists (`11ea30`). The arc is
/// walked in 0.2-second steps; each step's position is `p + v dt + g dt^2 / 2` and the velocity's z
/// gains `g dt`. The flag clears one of the test flags.
#[allow(clippy::too_many_arguments)]
pub async fn ai_test_ballistic_line_of_fire(
    cx: &mut AiCx<'_>,
    velocity: [f32; 3],
    actor: Handle,
    start: [f32; 3],
    time: f32,
    gravity: f32,
    pass: u32,
    flagged: bool,
) -> bool {
    let mut list = [Candidate::default(); CANDIDATES];
    let count = ai_find_line_of_fire_friend_pills(cx, actor, CANDIDATES as i16, &mut list).await;
    let flags = if flagged { ARC_FLAGS_FLAGGED } else { ARC_FLAGS };
    let end = time * ARC_SHARE;
    let mut v = velocity;
    let mut p = start;
    // The step: at most 0.2 of the time left (an unordered compare takes 0.2).
    let mut step = if ARC_STEP > end { end } else { ARC_STEP };
    let mut previous = 0.0f32;
    loop {
        let dt = step - previous;
        let half_dt2_g = dt * dt * gravity * HALF;
        let n = [v[0] * dt + p[0], v[1] * dt + p[1], half_dt2_g + (dt * v[2] + p[2])];
        let delta = [n[0] - p[0], n[1] - p[1], n[2] - p[2]];
        if x::coll::collision_test_vector(cx, flags, p, delta, pass).await {
            return false;
        }
        for c in list.iter().take(count.max(0) as usize) {
            if x::coll::vector_intersects_pill3d(cx, c.point, c.vector, p, delta, c.radius).await {
                return false;
            }
        }
        v[2] += dt * gravity;
        let used = step;
        p = n;
        let next = used + ARC_STEP;
        step = if next > end { end } else { next };
        previous = used;
        if !(end > used) {
            break;
        }
    }
    true
}
