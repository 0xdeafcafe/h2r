//! `e7900`, the grenade's release (docs/games/h3/weapon-sim.md, "Grenade
//! slots"; docs/games/h1/physics.md, "Grenade throw"), typed: the grenade
//! the throw start made leaves the hand and flies. Its arguments are the
//! unit, whether the throw was cut short (the drop), and an optional
//! position and direction the caller throws from (`e7fb0` passes its own).
//!
//! | Step | Halo 2 |
//! |---|---|
//! | the hand | the throw state's object and key are cleared, the grenade detached (`b9a90`, its `+0x4` bit 17 kept across) |
//! | the seat | a unit in a seat whose flags have bit 11 attaches the grenade to the seat's marker instead (`b8d30`, `fd560`) |
//! | a remote unit | `a76b0` (a player on another machine): the throw goes over the network (`a91c0`) and the grenade is deleted |
//! | blocked | the throw state's `+0xd`: the grenade is deleted |
//! | an actor | the AI's velocity at the grenade (`b9dd0`, `1ff360`) |
//! | a player | the grenade placed from the eye along the aim, the side and the up by the globals' player information `+0x60..+0x68` (`b75a0`), the drop cleared |
//! | the velocity | the unit definition's `+0x1b0` along the direction; a drop at state `+0xe` of `+0xf` blends in the aim times a draw of 0.6 to 1.4 (`259d0`); the support velocity is added (`109e00`) |
//! | applied | the change from the grenade's velocity (`fa820`); a grenade the eye cannot see (`bc1d0`) is deleted, else enrolled (`a7870`) |
//!
//! A thrower whose definition a registered
//! [`sim_objects::grenade_steps::LaunchStep`] claims (Halo 1's, by format)
//! takes the actor, player and velocity rows from the step: its position
//! (placed with `b75a0`) and velocity stand in for Halo 2's, the drop and
//! support rows included; the rest is Halo 2's. An actor's release stays
//! Halo 2's (the live AI aims it).
//!
//! | Callee | Registers in (all others dead) | Out |
//! |---|---|---|
//! | `b9a90` | `ebx` the grenade | none |
//! | `a76b0` | `edx` 1, stack: unit | `al` |
//! | `a91c0` | `ebx` `&position`, `edi` `&aim`; stack: unit, key | none |
//! | `cafc0` | `eax` out, `ecx` unit, `ebx/esi/edi` per release path | the eye |
//! | `b8540` | stack: object | none |
//! | `d0e60` | `eax` unit; stack: 0, 0 | `eax` |
//! | `b9dd0` | `eax` object, `esi` out | the world position |
//! | `1ff360` | `eax` actor, `ecx` out, `edx` `&position`; stack: `&position`, out | the AI's velocity |
//! | `30bf0` | `eax` the vector | `xmm0` its length |
//! | `b75a0` | `eax` `&position`, `ecx` 0, `edx` 0; stack: object, 0, 0 | none |
//! | `259d0` | `ecx` the seed; stack: low, high | `st(0)` |
//! | `109e00` | stack: unit, out, 1 | `al`, the support velocity |
//! | `fa820` | `ebx` object, `esi` `&v` | none |
//! | `bc1d0` | `ecx` `&eye`, `ebx` and `edi` the grenade, `esi` unit; stack: unit | `al` |
//! | `a7870` | stack: object | none |
//! | `b8d30` | `ecx` 0, `ebx` the block; stack: parent, marker, 1 | `ax` |
//! | `fd560` | `eax` object; stack: parent, node, `&position`, 0 | none |

use guest_layout::entry::{Cx, EntryResult, GuestCall, Ret};
use sim_objects::grenade_steps::{self, DropShare, Launch, Throwing};

use super::{
    AIM, BODY_POSITION, FLOAT_ONE, GLOBALS, MARKER_GET, Mem, NORMALISE, OBJECT_DELETE, OWNER_DWORD, PARENT_KIND,
    STATE_BLOCKS_COUNT, STATE_KEY, STATE_OBJECT, STATE_OFFSET, STATE_PHASE, StepHost, f32_at,
};
use crate::callouts::{Scratch, call};
use crate::sim_projectile::step::f80_to_f64;

pub(super) const DETACH: u32 = 0x000b_9a90;
pub(super) const REMOTE: u32 = 0x000a_76b0;
pub(super) const NET_THROW: u32 = 0x000a_91c0;
pub(super) const EYE: u32 = 0x000c_afc0;
pub(super) const HOLDER_NOTICE: u32 = 0x000d_0e60;
pub(super) const WORLD_POSITION: u32 = 0x000b_9dd0;
pub(super) const AI_VELOCITY: u32 = 0x001f_f360;
pub(super) const SET_POSITION: u32 = 0x000b_75a0;
pub(super) const RANDOM_RANGE: u32 = 0x0002_59d0;
pub(super) const SUPPORT_VELOCITY: u32 = 0x0010_9e00;
pub(super) const IMPULSE: u32 = 0x000f_a820;
pub(super) const CLEAR_PATH: u32 = 0x000b_c1d0;
pub(super) const ENROLL: u32 = 0x000a_7870;
pub(super) const SEAT_ATTACH: u32 = 0x000f_d560;

/// The callees this body adds to the module's guest calls.
pub(super) const CALLS: [u32; 14] = [
    DETACH,
    REMOTE,
    NET_THROW,
    EYE,
    HOLDER_NOTICE,
    WORLD_POSITION,
    AI_VELOCITY,
    SET_POSITION,
    RANDOM_RANGE,
    SUPPORT_VELOCITY,
    IMPULSE,
    CLEAR_PATH,
    ENROLL,
    SEAT_ATTACH,
];

/// The throw state's drop bytes: the frame and the frames (`i8`).
const STATE_FRAME: u32 = 0xe;
const STATE_FRAMES: u32 = 0xf;
/// The grenade body's flags (bit 17 kept across the detach), its byte
/// `+0xc0` (bit 1 cleared), its velocity and its `+0x12c` (bit 10 set when
/// it rides a seat).
const GRENADE_FLAGS: u32 = 0x4;
const GRENADE_KEPT_BIT: u32 = 0x2_0000;
const GRENADE_BYTE_C0: u32 = 0xc0;
const GRENADE_VELOCITY: u32 = 0x88;
const GRENADE_SEATED: u32 = 0x12c;
/// The unit's parent and seat, and its crouch (`guest_layout::unit`).
const PARENT: u32 = 0x14;
const SEAT: u32 = 0x1fc;
const CROUCH: u32 = 0x2c4;
/// The unit definition's seats block address, row size, the seat flag bit
/// and the seat's marker; the definition's grenade velocity.
const DEF_SEATS: u32 = 0x1cc;
const SEAT_ROW: u32 = 0xb0;
const SEAT_GRENADE_BIT: u32 = 1 << 11;
const SEAT_MARKER: u32 = 0x10;
const DEF_GRENADE_VELOCITY: u32 = 0x1b0;
/// The globals' player information block address, and its grenade origin.
const PLAYER_INFORMATION: u32 = 0x134;
const GRENADE_ORIGIN: u32 = 0x60;
/// A pointer to the world's up vector, the float `0.0`, the random seed's
/// pointer, and the drop's draw bounds (0.6, 1.4).
const UP_PTR: u32 = 0x0046_87b0;
const FLOAT_ZERO: u32 = 0x0045_dbd8;
const RANDOM_SEED: u32 = 0x004e_7408;
const DRAW_LOW: u32 = 0x3f19_999a;
const DRAW_HIGH: u32 = 0x3fb3_3333;

/// The guest frame: `sub esp, 0xcc` and four pushes. Its offsets are the
/// body's own (`esp` after the fourth push), so the pointers handed to the
/// callees are the original's.
const FRAME: u32 = 0xdc;
const AT_SIDE: u32 = 0x14;
const AT_VELOCITY: u32 = 0x14;
const AT_SECOND: u32 = 0x24;
const AT_PLACED: u32 = 0x38;
const AT_POSITION: u32 = 0x54;
const AT_MARKER: u32 = 0x6c;
const MARKER_POSITION: u32 = 0x60;

/// What the release was handed.
#[derive(Clone, Copy, Debug)]
struct Args {
    unit: u32,
    dropped: bool,
    position: u32,
    vector: u32,
}

fn get3(m: &Mem, a: u32) -> [f32; 3] {
    [f32_at(m, a), f32_at(m, a + 4), f32_at(m, a + 8)]
}

fn put3(m: &Mem, a: u32, v: [f32; 3]) {
    for (i, c) in v.iter().enumerate() {
        m.set_u32(a + 4 * i as u32, c.to_bits());
    }
}

/// `e7900 (unit: stack 0, dropped: stack 1, position: stack 2, vector:
/// stack 3)`; `ret 16`.
pub(super) async fn release_entry(cx: Cx) -> EntryResult {
    let args = Args {
        unit: cx.arg(0)?,
        dropped: cx.arg(1)? as u8 != 0,
        position: cx.arg(2)?,
        vector: cx.arg(3)?,
    };
    let eax = release(&cx, args).await;
    Ok(Ret::new(eax, 16))
}

/// The release; the `eax` it leaves.
async fn release(cx: &Cx, a: Args) -> u32 {
    let m = Mem::new(cx);
    let frame = cx.entry().esp.wrapping_sub(FRAME);
    let at = |o: u32| frame.wrapping_add(o);
    let reserve = Scratch::new(cx, FRAME);
    let body = m.body(a.unit);
    let state = body.wrapping_add(m.u16(body + STATE_OFFSET) as i16 as i32 as u32);
    let definition = m.tag(m.u32(body));
    let grenade = m.u32(state + STATE_OBJECT);
    if grenade == u32::MAX {
        m.set_u8(state + STATE_PHASE, 3);
        return 0;
    }

    // The hand.
    let key = m.u16(state + STATE_KEY);
    let gbody = m.body(grenade);
    m.set_u32(state + STATE_OBJECT, u32::MAX);
    m.set_u16(state + STATE_KEY, 0xffff);
    let flags = m.u32(gbody + GRENADE_FLAGS);
    let kept = flags & GRENADE_KEPT_BIT;
    m.set_u32(gbody + GRENADE_FLAGS, flags & !GRENADE_KEPT_BIT);
    m.set_u8(gbody + GRENADE_BYTE_C0, m.u8(gbody + GRENADE_BYTE_C0) & !2);
    call(cx, "grenade release detach b9a90", reserve.below(GuestCall::new(DETACH).ebx(grenade))).await;
    let flags = m.u32(gbody + GRENADE_FLAGS);
    m.set_u32(gbody + GRENADE_FLAGS, (flags & !GRENADE_KEPT_BIT) | kept);

    // The seat.
    let mut seat_marker = None;
    let parent = m.u32(body + PARENT);
    let seat = m.u16(body + SEAT);
    if parent != u32::MAX && seat != 0xffff {
        let pdef = m.tag(m.u32(m.body(parent)));
        let row = m.u32(pdef + DEF_SEATS).wrapping_add((seat as i16 as i32 as u32).wrapping_mul(SEAT_ROW));
        if m.u32(row) & SEAT_GRENADE_BIT != 0 {
            seat_marker = Some(m.u32(row + SEAT_MARKER));
        }
    }

    let remote =
        call(cx, "grenade release remote a76b0", reserve.below(GuestCall::new(REMOTE).edx(1).args([a.unit]))).await.eax as u8;
    if remote != 0 {
        // e7a49, remote. The two bodies are still the ones from the hand.
        let eye = GuestCall::new(EYE).eax(at(AT_POSITION)).ecx(a.unit).ebx(a.unit).esi(body).edi(gbody);
        call(cx, "grenade release eye cafc0", reserve.below(eye)).await;
        put3(&m, at(AT_SECOND), get3(&m, body + AIM));
        let throw = GuestCall::new(NET_THROW).ebx(at(AT_POSITION)).edi(at(AT_SECOND)).args([a.unit, u32::from(key)]);
        call(cx, "grenade release network a91c0", reserve.below(throw)).await;
        return delete_and_finish(cx, &reserve, a.unit, grenade, state).await;
    }
    if m.u8(state + STATE_BLOCKS_COUNT) != 0 {
        return delete_and_finish(cx, &reserve, a.unit, grenade, state).await;
    }

    if seat_marker.is_none() {
        let launched = match launch(cx, &reserve, &a, body, definition, gbody, state).await {
            Some(l) => {
                if let Some(p) = l.position {
                    put3(&m, at(AT_PLACED), p);
                    place(cx, &reserve, grenade, at(AT_PLACED)).await;
                }
                Some(l.velocity)
            }
            None => None,
        };
        let v = match launched {
            Some(v) => v,
            None => velocity(cx, &reserve, &a, body, definition, grenade, state, frame).await,
        };
        let held = get3(&m, gbody + GRENADE_VELOCITY);
        let d = [v[0] - held[0], v[1] - held[1], v[2] - held[2]];
        put3(&m, at(AT_VELOCITY), d);
        call(cx, "grenade release impulse fa820", reserve.below(GuestCall::new(IMPULSE).ebx(grenade).esi(at(AT_VELOCITY))))
            .await;
        // e7f19, after the impulse. The path test keeps the same handles.
        let eye = GuestCall::new(EYE).eax(at(AT_SECOND)).ecx(a.unit).ebx(grenade).esi(a.unit).edi(grenade);
        call(cx, "grenade release eye cafc0", reserve.below(eye)).await;
        let path = GuestCall::new(CLEAR_PATH).ecx(at(AT_SECOND)).ebx(grenade).esi(a.unit).edi(grenade).args([a.unit]);
        if call(cx, "grenade release path bc1d0", reserve.below(path)).await.eax as u8 == 0 {
            return delete_and_finish(cx, &reserve, a.unit, grenade, state).await;
        }
    }

    call(cx, "grenade release enroll a7870", reserve.below(GuestCall::new(ENROLL).args([grenade]))).await;
    if let Some(marker) = seat_marker {
        let block = at(AT_MARKER);
        let parent = m.u32(body + PARENT);
        call(cx, "grenade release marker b8d30", reserve.below(GuestCall::new(MARKER_GET).ecx(0).ebx(block).args([parent, marker, 1])))
            .await;
        let gbody = m.body(grenade);
        m.set_u32(gbody + GRENADE_SEATED, m.u32(gbody + GRENADE_SEATED) | 0x400);
        let node = m.u32(block);
        let attach = GuestCall::new(SEAT_ATTACH).eax(grenade).args([parent, node, block + MARKER_POSITION, 0]);
        call(cx, "grenade release seat fd560", reserve.below(attach)).await;
    }
    finish(cx, &reserve, a.unit, state).await
}

/// `e7a7b`: the grenade is deleted, then [`finish`].
async fn delete_and_finish(cx: &Cx, reserve: &Scratch, unit: u32, grenade: u32, state: u32) -> u32 {
    call(cx, "grenade release delete b8540", reserve.below(GuestCall::new(OBJECT_DELETE).args([grenade]))).await;
    finish(cx, reserve, unit, state).await
}

/// `e7a85`: the holder is told (`d0e60`) and the throw state is 3.
async fn finish(cx: &Cx, reserve: &Scratch, unit: u32, state: u32) -> u32 {
    let eax =
        call(cx, "grenade release notice d0e60", reserve.below(GuestCall::new(HOLDER_NOTICE).eax(unit).args([0, 0]))).await.eax;
    Mem::new(cx).set_u8(state + STATE_PHASE, 3);
    eax
}

/// `b75a0` with the position at `position` and no orientation.
async fn place(cx: &Cx, reserve: &Scratch, grenade: u32, position: u32) {
    let g = GuestCall::new(SET_POSITION).eax(position).ecx(0).edx(0).args([grenade, 0, 0]);
    call(cx, "grenade release place b75a0", reserve.below(g)).await;
}

/// `259d0` between the two bits patterns `low` and `high`, stored as a
/// float.
async fn draw(cx: &Cx, reserve: &Scratch, low: u32, high: u32) -> f32 {
    let m = Mem::new(cx);
    let r = call(cx, "grenade release random 259d0", reserve.below(GuestCall::new(RANDOM_RANGE).ecx(m.u32(RANDOM_SEED)).args([low, high])))
        .await;
    f80_to_f64(r.st0.expect("grenade release: 259d0 left no st(0)")) as f32
}

/// The drop's share, state `+0xe` over `+0xf`, when the release was cut
/// short and the frames are positive.
fn share(m: &Mem, dropped: bool, state: u32) -> Option<f32> {
    let frames = m.u8(state + STATE_FRAMES) as i8;
    (dropped && frames > 0).then(|| f32::from(m.u8(state + STATE_FRAME) as i8) / f32::from(frames))
}

/// A registered launch step's answer for the thrower, `None` when none
/// claims it (or it keeps Halo 2's).
async fn launch(cx: &Cx, reserve: &Scratch, a: &Args, body: u32, definition: u32, gbody: u32, state: u32) -> Option<Launch> {
    let m = Mem::new(cx);
    if m.u32(body + PARENT_KIND) != u32::MAX {
        // An actor: the live AI aims its grenade.
        return None;
    }
    if !grenade_steps::has_launches() {
        return None;
    }
    let data = sim_objects::bridge::home(sim_tags::TagBytes::format_at(&crate::tag_store::CxTags(cx.clone()), definition));
    let model = sim_objects::movement::resolve();
    let step = grenade_steps::launch_for(model, data, m.u32(body))?;
    let dropped = match share(&m, a.dropped, state) {
        Some(share) if share < 1.0 => Some(DropShare { share, draw: draw(cx, reserve, 0, 1.0f32.to_bits()).await }),
        _ => None,
    };
    let throwing = Throwing {
        unit: a.unit,
        definition: m.u32(body),
        origin: get3(&m, body + BODY_POSITION),
        aim: get3(&m, body + AIM),
        crouch: f32_at(&m, body + CROUCH),
        player: m.u32(body + OWNER_DWORD) != u32::MAX,
        actor: false,
        standing: m.u32(body + PARENT) == u32::MAX,
        held_velocity: get3(&m, gbody + GRENADE_VELOCITY),
        dropped,
    };
    let mut host = StepHost::new(cx);
    grenade_steps::ran(step.launch(&throwing, &mut host), model).flatten()
}

/// Halo 2's velocity (`e7ab9` to `e7ed3`): the actor's or the direction's,
/// a player's grenade placed first, then the drop and the support.
#[allow(clippy::too_many_arguments)]
async fn velocity(cx: &Cx, reserve: &Scratch, a: &Args, body: u32, definition: u32, grenade: u32, state: u32, frame: u32) -> [f32; 3] {
    let m = Mem::new(cx);
    let at = |o: u32| frame.wrapping_add(o);
    let mut dropped = a.dropped;
    let actor = m.u32(body + PARENT_KIND);
    let mut v = if actor != u32::MAX {
        let g = GuestCall::new(WORLD_POSITION).eax(grenade).esi(at(AT_SECOND));
        call(cx, "grenade release position b9dd0", reserve.below(g)).await;
        let ai = GuestCall::new(AI_VELOCITY).eax(actor).ecx(at(AT_VELOCITY)).edx(at(AT_SECOND)).args([at(AT_SECOND), at(AT_VELOCITY)]);
        call(cx, "grenade release actor 1ff360", reserve.below(ai)).await;
        get3(&m, at(AT_VELOCITY))
    } else {
        let (p, d) = if a.position != 0 && a.vector != 0 {
            (get3(&m, a.position), get3(&m, a.vector))
        } else {
            // e7b37, no explicit origin. EBX holds the absent actor from e7ab9.
            let eye = GuestCall::new(EYE).eax(at(AT_POSITION)).ecx(a.unit).ebx(actor).esi(body).edi(m.body(grenade));
            call(cx, "grenade release eye cafc0", reserve.below(eye)).await;
            (get3(&m, at(AT_POSITION)), get3(&m, body + AIM))
        };
        put3(&m, at(AT_POSITION), p);
        if m.u32(body + OWNER_DWORD) != u32::MAX {
            let k = get3(&m, m.u32(m.u32(GLOBALS) + PLAYER_INFORMATION) + GRENADE_ORIGIN);
            let placed = player_position(cx, reserve, frame, p, d, k).await;
            put3(&m, at(AT_PLACED), placed);
            place(cx, reserve, grenade, at(AT_PLACED)).await;
            // The player's release clears the drop argument (`e7d4f`).
            m.set_u8(cx.entry().esp + 8, 0);
            dropped = false;
        }
        let g = f32_at(&m, definition + DEF_GRENADE_VELOCITY);
        [g * d[0], d[1] * g, d[2] * g]
    };
    put3(&m, at(AT_VELOCITY), v);

    // The drop.
    if let Some(f) = share(&m, dropped, state) {
        if f32_at(&m, FLOAT_ONE) > f {
            let r = draw(cx, reserve, DRAW_LOW, DRAW_HIGH).await;
            let aim = get3(&m, body + AIM);
            let g = f32_at(&m, FLOAT_ONE) - f;
            v = std::array::from_fn(|i| aim[i] * r * g + v[i] * f);
        }
    }

    // The support.
    let out = at(AT_SECOND);
    let support = GuestCall::new(SUPPORT_VELOCITY).args([a.unit, out, 1]);
    if call(cx, "grenade release support 109e00", reserve.below(support)).await.eax as u8 != 0 {
        let s = get3(&m, out);
        v = [s[0] + v[0], s[1] + v[1], s[2] + v[2]];
    }
    v
}

/// `e7b65` to `e7d44`: a player's grenade from `p` along the direction `d`,
/// the side `UP x d` (`UP` when its length is 0) and the up `d x side`,
/// each normalized by `30bf0`, by the player information's `k`.
async fn player_position(cx: &Cx, reserve: &Scratch, frame: u32, p: [f32; 3], d: [f32; 3], k: [f32; 3]) -> [f32; 3] {
    let m = Mem::new(cx);
    let (side_at, up_at) = (frame + AT_SIDE, frame + AT_SECOND);
    let u = get3(&m, m.u32(UP_PTR));
    put3(&m, side_at, [u[1] * d[2] - u[2] * d[1], u[2] * d[0] - u[0] * d[2], u[0] * d[1] - u[1] * d[0]]);
    let len = call(cx, "grenade release normalise 30bf0", reserve.below(GuestCall::new(NORMALISE).eax(side_at))).await.xmm0 as u32;
    if f32::from_bits(len) == f32_at(&m, FLOAT_ZERO) {
        put3(&m, side_at, u);
    }
    let s = get3(&m, side_at);
    put3(&m, up_at, [s[2] * d[1] - s[1] * d[2], d[2] * s[0] - s[2] * d[0], s[1] * d[0] - d[1] * s[0]]);
    call(cx, "grenade release normalise 30bf0", reserve.below(GuestCall::new(NORMALISE).eax(up_at))).await;
    let w = get3(&m, up_at);
    std::array::from_fn(|i| w[i] * k[2] + (s[i] * k[1] + (d[i] * k[0] + p[i])))
}
