//! The step of the actor update that follows target scoring (lane 25): `267c50`.

use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::fx::Fx;
use crate::l2::{self, NONE, rd_vec, rd8, rd32};
use crate::{clumps, perception, props, x};

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[(0x267c50, "targeting::upkeep::actor_emotion_update")];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];

/// `[0x45dc20]`: 0.25, the share of the tick rate a rising threat is smoothed over, the character's floor for the
/// two thresholds, and the squared distance under which a prop is taken to be in the line of fire.
const QUARTER: f32 = f32::from_bits(0x3e80_0000);
/// `[0x45e274]`: -ln 2 (`0xbf317218`).
const NEG_LN2: f32 = f32::from_bits(0xbf31_7218);
/// `[0x45dbf4]`: 2.5, the seconds a noticed player keeps a prop looked at.
const NOTICED: f32 = f32::from_bits(0x4020_0000);
/// `[0x43ff08]`: 1.5, the seconds a held look keeps.
const HELD: f32 = f32::from_bits(0x3fc0_0000);
/// `[0x45dd30]`: 0.4, how far along the actor's look the second point lies.
const REACH: f32 = f32::from_bits(0x3ecc_cccd);
/// `[0x45dfd8]`: 0.866, the dot a look must beat when the prop is not within a quarter.
const ANGLE: f32 = f32::from_bits(0x3f5d_b3d7);

/// `267c50` (stack 0 an actor; `ret 4`): the actor's threat (`+0x3d4`, `+0x3d8`) and the looks it holds at its props
/// (`+0x3dc` to `+0x3e2`), once an update; the word `+0x84` ends it from the level (`+0x86`).
///
/// The threat is the float of the globals tag the actor's alertness (`+0x328`, 8 to 11) names, or, from 12, one of
/// four by its two floats `+0x2d8` and `+0x2dc` against the character's (`+0x60` and `+0x5c`, 0.25 without one); with
/// no globals block it is 0. `+0x3d8` follows it by `1 - 2^(-1 / n)` of the difference per update, `n` being the
/// tick rate (a quarter of it while the threat rises, rounded by `fist`), on the x87.
///
/// The actor looks at nothing (the looks and their counters are cleared) when it has no team, its team is one the
/// game engine's mode puts against team 1 (mode 1 the clear pair bit `team * 16 + 1`, mode 2 `15e020`, else a team
/// other than 1), it holds a target (`+0x26c`), is flagged (`+0x225`), holds a command script (`+0x858`) or runs the
/// behaviours `0x38`, `0x10` or `0x11`. Otherwise, with a level above 5, each prop reference of the actor that is not
/// hostile (`+0x23`), not noticed (`obs +0x5e`), not `+0x22` and either asking (`+0x25`) or with its `+0x3c` none is
/// tested: `267840` places it, `267a80` says how it lies to the actor's eye (`+0x238`), the body byte `+0x3de` is
/// set for a code of 1 or more and, for a prop asking, `+0x3dc`; a prop asking whose object's player was noticed
/// within 2.5 seconds, or whose observation says (`+0x63`), and that is that lies within a squared metre of the line, along the
/// actor's look (`+0x5ec`, when `+0x5d0`) at 0.4 beyond the eye, is taken as looked at (`+0x3dd`, and the stamp
/// `+0x3e2` is set from the position key `+0x418` with `262800` and `1f86a0`). When the actor's state (`2684f0`)
/// is above 6, the track's point (`+0x2c`) in the line sets `+0x3df` for a code of 2. The looks lose a tick each
/// update (`+0x3e2`, then `+0x3dd`; `+0x3e0`, then the four bytes) unless seen again.
///
/// Open question: `eax`'s high word in the mode 2 call of `15e020` is the tick block's pointer when the threat rises
/// and the sign of the tick rate (0) otherwise; both are 0 here.
pub async fn actor_emotion_update(cx: &mut AiCx<'_>, actor: Handle) {
    let alert = cx.actor(actor).o328();
    cx.actor_mut(actor).set_o3d4(0.0);
    if cx.tags.has_globals_floats() {
        let threat = if alert >= 12 {
            let (mut high, mut low) = (QUARTER, QUARTER);
            let character = cx.actor(actor).character();
            if let Some(b) = cx.tags.l2.chain_block(character, 0x3c, 0x1e4a10) {
                let e = b.element(0).expect("a counted block has its first element");
                let (a, b) = (l2::rdf(e, 0x60), l2::rdf(e, 0x5c));
                if a > 0.0 {
                    high = a;
                }
                if b > 0.0 {
                    low = b;
                }
            }
            let (m, n) = (cx.actor(actor).o2d8(), cx.actor(actor).o2dc());
            if m > high {
                cx.tags.globals_float(8)
            } else if m > 0.0 {
                cx.tags.globals_float(7)
            } else if n > low {
                cx.tags.globals_float(6)
            } else {
                cx.tags.globals_float(5)
            }
        } else if alert >= 11 {
            cx.tags.globals_float(4)
        } else if alert >= 10 {
            cx.tags.globals_float(3)
        } else if alert >= 9 {
            cx.tags.globals_float(2)
        } else if alert >= 8 {
            cx.tags.globals_float(1)
        } else {
            0.0
        };
        cx.actor_mut(actor).set_o3d4(threat);
    }
    // The threat follows toward the new one.
    let (target, held) = (cx.actor(actor).o3d4(), cx.actor(actor).o3d8());
    let rate = f32::from(cx.tick.rate_hz as i16);
    let n = {
        let product = if target > held { rate * QUARTER } else { rate };
        let x = crate::fp::x87();
        x.fist32(crate::fp::ld(&x, product))
    };
    let share = {
        let mut x = Fx::new();
        x.fild(n);
        x.fdivr(NEG_LN2);
        x.fldl2e();
        x.fmulp(1);
        x.fld_st(0);
        x.frndint();
        x.fxch(1);
        x.sub_st(1);
        x.f2xm1();
        x.fld1();
        x.faddp(1);
        x.fscale();
        x.fstp_st(1);
        x.fstp()
    };
    let share = 1.0 - share;
    cx.actor_mut(actor).set_o3d8((target - held) * share + held);
    let team = cx.actor(actor).team();
    if team != -1 && !stands_down(cx, actor, team).await {
        look(cx, actor).await;
    } else {
        clear(cx, actor);
    }
    let level = cx.actor(actor).level2();
    let step: i16 = if level >= 2 { 4 } else { i16::from(level >= 1) * 2 + 1 };
    cx.actor_mut(actor).set_update_level(step);
}

/// `267c50`'s team and holds tests: whether the actor looks at nothing.
async fn stands_down(cx: &mut AiCx<'_>, actor: Handle, team: i16) -> bool {
    let stop = match cx.engine_mode() {
        1 => !(0..16).contains(&team) || !x::game::fbfe60(cx, i32::from(team) * 16 + 1),
        2 => x::game::game_engine_team_is_enemy(cx, u32::from(team as u16), 1u32).await,
        _ => team != 1,
    };
    if stop {
        return true;
    }
    let a = cx.actor(actor);
    if a.o26c() != NONE || a.o225() != 0 || a.command_script() != NONE {
        return true;
    }
    for behaviour in [0x38, 0x10, 0x11] {
        if crate::behaviour::table::actor_executing_layer(cx, actor, behaviour) != 0xffff {
            return true;
        }
    }
    false
}

/// `267c50` from `268384`: the looks are cleared.
fn clear(cx: &mut AiCx, actor: Handle) {
    let a = cx.actor_mut(actor);
    a.set_o3de(0);
    a.set_o3dc(0);
    a.set_o3df(0);
    a.set_o3dd(0);
    a.set_o3e2(0);
    a.set_o3e0(0);
}

/// `267c50` at `267f24`: the track point (`+0x2c` of the block) of the actor's target reference (`+0x338`) for a state above 6.
/// With the track gone retail copies three words of its frame that it never set, which depend on what ran before; that
/// is a named gap, and the look that uses the point is not made (`None`).
fn held_point(cx: &mut AiCx, actor: Handle) -> Option<[f32; 3]> {
    let reference = cx.actor(actor).o338();
    match perception::prop_view_get(cx, reference) {
        Some(t) => Some(rd_vec(l2::track_block(l2::track(cx.ai, t)), 0x2c)),
        None => {
            crate::gap!((), "the target's track is gone for a state above 6", 0x267f24u32);
            None
        }
    }
}

/// `267c50` from `267efe`: the actor's props are looked at.
async fn look(cx: &mut AiCx<'_>, actor: Handle) {
    // The bytes `[esp+0x10]` to `[esp+0x13]`: a noticed prop in the line, a look asked, a look made, a state past 6.
    let (mut made, mut asked) = (false, false);
    let past = x::ai::target_get_prop_class(cx, actor) > 6;
    let held_point = if past { held_point(cx, actor) } else { None };
    if cx.actor(actor).level2() > 5 {
        let mut chain = clumps::queries::Chain::default();
        clumps::queries::actor_prop_ref_iterator_new(cx, actor.raw(), &mut chain);
        while let Some(reference) = clumps::queries::actor_prop_ref_iterator_next(cx, &mut chain) {
            let (prop, object) = {
                let r = l2::prop_ref(cx.ai, reference);
                (r.prop(), r.object())
            };
            let obs = perception::f25d690(cx, reference);
            let block = obs.bytes(cx.ai).to_vec();
            let (hostile, o22, asking) = {
                let p = l2::prop(cx.ai, prop);
                (p.o23(), p.o22(), p.o25())
            };
            if hostile != 0 || rd8(&block, 0x5e) != 0 || o22 != 0 || (asking == 0 && rd32(&block, 0x3c) != NONE) {
                continue;
            }
            let point = rd_vec(&block, 4);
            let eye = cx.actor(actor).o238();
            let (placed, place) = x::ai::actor_perception_friend_prop_is_attacking(cx, reference, actor).await;
            if placed {
                let (code, out) = x::ai::f267a80_out(cx, eye, point, place, Some([0.0; 3])).await;
                let code = code as u16 as i16;
                if code >= 1 {
                    cx.actor_mut(actor).set_o3de(1);
                    if asking != 0 {
                        cx.actor_mut(actor).set_o3dc(1);
                        asked = true;
                    }
                }
                let noticed = if rd8(&block, 0x63) != 0 {
                    true
                } else {
                    let player = l2::body_u32(cx, object, 0x13c);
                    match player {
                        NONE => false,
                        _ => match crate::notices::ai_player_state_get(cx, player) {
                            Some(i) => {
                                let at = cx.ai.player_slot(i).o0c();
                                (cx.tick.tick.wrapping_sub(at) as i32) < l2::ticks(cx, NOTICED)
                            }
                            None => false,
                        },
                    }
                };
                if asking != 0 && noticed {
                    let d2 = (out[2] * out[2] + out[1] * out[1]) + out[0] * out[0];
                    if ONE > d2 && cx.actor(actor).o5d0() != 0 {
                        let mut n = cx.actor(actor).o5ec();
                        let length = x::math::f30bf0(cx, &mut n);
                        if length > 0.0 {
                            let to = [0, 1, 2].map(|i| n[i] * REACH + eye[i]);
                            let (second, _) = x::ai::f267a80_out(cx, to, point, place, None).await;
                            let second = second as u16 as i16;
                            let best = if second <= code { code } else { second };
                            if best >= 1 {
                                let dot = (n[2] * out[2] + n[1] * out[1]) + n[0] * out[0];
                                let floor = if QUARTER > d2 { 0.0 } else { ANGLE };
                                if dot > floor {
                                    cx.actor_mut(actor).set_o3dd(1);
                                    made = true;
                                }
                            }
                        }
                    }
                }
            }
            if let Some(held_point) = held_point {
                let (code, _) = x::ai::f267a80_out(cx, point, eye, held_point, None).await;
                if code as u16 as i16 >= 2 {
                    cx.actor_mut(actor).set_o3df(1);
                }
            }
        }
    }
    if made {
        // The actor's position key `+0x418`, inside the key table `o402` covers.
        let key = rd32(&cx.actor(actor).bytes, 0x418);
        props::third::actor_discard_firing_position(cx, actor, 1, key);
        x::ai::actor_path_clear(cx, actor).await;
        let ticks = l2::ticks(cx, 1.0) as u16;
        cx.actor_mut(actor).set_o3e2(ticks);
    } else {
        let stamp = cx.actor(actor).o3e2();
        if stamp as i16 > 0 {
            cx.actor_mut(actor).set_o3e2(stamp.wrapping_sub(1));
        } else {
            cx.actor_mut(actor).set_o3dd(0);
        }
    }
    if asked || made {
        let ticks = l2::ticks(cx, HELD) as u16;
        cx.actor_mut(actor).set_o3e0(ticks);
    } else {
        let hold = cx.actor(actor).o3e0();
        if hold as i16 > 0 {
            cx.actor_mut(actor).set_o3e0(hold.wrapping_sub(1));
        } else {
            clear_looks(cx, actor);
        }
    }
}

/// `267c50` from `268334`: the four look bytes are cleared.
fn clear_looks(cx: &mut AiCx, actor: Handle) {
    let a = cx.actor_mut(actor);
    a.set_o3dc(0);
    a.set_o3dd(0);
    a.set_o3de(0);
    a.set_o3df(0);
}

/// `[0x45dbc0]`: 1.0, the squared distance under which a prop is in the line of fire.
const ONE: f32 = 1.0;

#[cfg(test)]
mod tests;
