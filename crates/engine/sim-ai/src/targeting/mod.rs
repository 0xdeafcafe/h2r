//! Targeting (lane 2): `25e000` to `268000`.

pub mod refresh;
pub mod scoring;
pub mod upkeep;

use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Args, Entry, Port, Ret, RetKind, Sig};
use crate::fp;
use crate::l2::{self, NONE, tb, rd_vec, rd8, rd16, rd32, rdf, wr32, wrf};
use crate::{orders, perception, x};

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x264260, "targeting::facing_category"),
    (0x264940, "targeting::actor_perception_player_state_refresh"),
    (0x2651e0, "targeting::destroyed_vehicle_is_dangerous"),
    (0x265050, "targeting::actor_perception_assess_projectile_danger"),
    (0x265290, "targeting::actor_perception_assess_vehicle_danger"),
    (0x265550, "targeting::actor_perception_assess_suicide_danger"),
    (0x265c30, "targeting::actor_perception_unreachable"),
    (0x265d30, "targeting::actor_compute_prop_target_weight"),
    (0x264330, "targeting::actor_prop_state_refresh"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] =
    &[Entry::new(0x265d30, Sig::new(&[], 2, RetKind::Float), thunk_actor_compute_prop_target_weight).replaces_guest()];

type Fut<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>>;

/// `265d30`.
fn thunk_actor_compute_prop_target_weight<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move { Ret::float(actor_compute_prop_target_weight(cx, Handle::from_raw(args.stack(0)), args.stack(1)).await) })
}

/// `265d30` as a Rust caller sees it: the port's score with the `after` hooks of `AI_TARGET_SCORE`
/// run over it (the host's `target_score_after`), as they are over a guest caller's call. The entry
/// (`thunk_actor_compute_prop_target_weight`) does not run them: the guest's hook chain does, after it.
pub async fn f265d30_scored(cx: &mut AiCx<'_>, actor: Handle, reference: u32) -> f32 {
    let score = actor_compute_prop_target_weight(cx, actor, reference).await;
    cx.host.target_score_after(actor.raw(), reference, score)
}

/// A guest vector of three floats.
fn vec3(cx: &mut AiCx, at: u32) -> [f32; 3] {
    [0, 4, 8].map(|o| f32::from_bits(cx.mem_u32(at.wrapping_add(o))))
}

/// `264260` (`eax` a pointer to a vector, `ecx` a pointer to another, stack 0 a float `scale`): how the second
/// faces the first. With `c = -(b . a)` (summed z, y, x): `c <= 0` has a spread of the float maximum;
/// `c >= 1` has none; else `sqrt(1 - c * c)` in the x87, times `scale`, stored as a float. Then 0 when `c`
/// is above 0.9925 or the spread under 0.5; 1 when `c` is above 0.9063 or the spread under 1.5; else 2 when
/// `c` is above 0.5, 3 when above 0, and 4.
pub fn facing_category(cx: &mut AiCx, a: u32, b: u32, scale: f32) -> u32 {
    let (a, b) = (vec3(cx, a), vec3(cx, b));
    facing(a, b, scale)
}

/// `264260` over two vectors held in locals (the callers that build theirs on the stack).
pub fn facing(a: [f32; 3], b: [f32; 3], scale: f32) -> u32 {
    let dot = b[2] * a[2] + b[1] * a[1] + b[0] * a[0];
    let c = 0.0f32 - dot;
    let spread = if !(0.0f32 < c) {
        f32::MAX
    } else if c >= 1.0 {
        0.0
    } else {
        let x = fp::x87();
        let t = fp::ld(&x, c);
        let sq = x.mul(t, t);
        let r = x.sqrt(x.sub(fp::ld(&x, 1.0), sq));
        f32::from_bits(x.store32(x.mul(r, fp::ld(&x, scale))))
    };
    if c > f32::from_bits(0x3f7e_147b) || 0.5 > spread {
        0
    } else if c > f32::from_bits(0x3f68_0347) || 1.5 > spread {
        1
    } else if c > 0.5 {
        2
    } else if c > 0.0 {
        3
    } else {
        4
    }
}

/// A float of the guest block at `weapon + at` (a character weapon element `1e5240` found).
fn weapon_f32(cx: &mut AiCx, weapon: u32, at: u32) -> f32 {
    f32::from_bits(cx.mem_u32(weapon.wrapping_add(at)))
}

/// `265d30` (stack 0 an actor, stack 1 a prop reference; `AI_TARGET_SCORE`): how strongly the actor
/// prefers the reference, a float in `xmm0`; 0 for a reference it ignores. The sum, in instruction
/// order, of `a + b` and `c` as integers made floats, then `s24`, `f`, `s14` and `s28`:
///
/// - `a` ranks what the actor knows of it: 0 for an actor with `+7` set or a track that has an
///   object (`25d9b0`); for an actor holding a target (`+0x269`) 10 when the observation's `+0x3c` is
///   that target, else 0; otherwise by the unit's weapon (`1e2030`): 10, 7, 5, 3 or 0 from the
///   reference's `+0x28` against the character's block at `+0x7c` (`1e4f90`) or its weapon element
///   (`1e5240`, read at `+0x18`, `+0x28`, `+0x30` by the style's stance from `272a00`, then `+0xc`);
/// - `b` (`si`) grades the reference 0 to 6 from the observation (`+0x5e`, `+0x63`), the track (`+6`,
///   `+0x2a`, `+0x39`, `+0x88`) and the reference's `+0x24`;
/// - `c` is 10 when the observation's `+0x67` is set;
/// - `s28` is 0.2 or 2.0 (by the actor's `+0x354`) for the actor's own target (`+0x338`) once its
///   level `+0x86` is 5 or more;
/// - `s14` is the track's float `+0x60` times 0.3 (a double, in the x87 at 53 bits, compared with zero
///   before it rounds to a float), held to 0 to 3;
/// - `s24` needs an actor that holds a target reference (`+0x26c`) with a team hostile to team 1 (the
///   engine's mode 1 pair table `bfe60`, mode 2 `15e020`, any other mode the team being 1): the dot of
///   the three floats at `+0x150` of the biped `1b9190` finds in the target with the vector from the
///   actor to the observed point (the track's `+0x2c`, or the observation's `+4` less the actor's
///   `+0x238`), times 6, floored at 0;
/// - `f` is `5 / (reference's +0x28 * 0.1 + 1)`.
///
/// The retail code reuses the actor's stack slot for the handle `1b9190` writes and the reference's
/// for `f`; neither is read as the argument again. `eax` carries the reference's salt in its high
/// word into the `15e020` team argument: the call is made with that whole word.
pub async fn actor_compute_prop_target_weight(cx: &mut AiCx<'_>, actor: Handle, reference: u32) -> f32 {
    let (prop, o24, o28, o18, ref_object, ref_track) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.prop(), r.o24(), r.o28(), r.o18(), r.object(), r.track())
    };
    let obs = perception::f25d690(cx, reference);
    let track = (ref_track != NONE).then_some(ref_track);
    let (p26, p23) = {
        let p = l2::prop(cx.ai, prop);
        (p.o26(), p.o23())
    };
    if p26 != 0 || p23 == 0 || o24 <= 0 {
        return 0.0;
    }
    let b5e = |cx: &AiCx| rd8(obs.bytes(cx.ai), 0x5e);
    if b5e(cx) != 0 {
        let ticks = i32::from(rd16(obs.bytes(cx.ai), 0x5c) as i16) as f32 * cx.tick.dt;
        if ticks >= f32::from_bits(0x40a0_0000) {
            return 0.0;
        }
    }
    if l2::body_u8(cx, ref_object, 0xaa) == 0x0f || (o18 != 1 && o18 != 6) {
        return 0.0;
    }
    // A byte of the track's block, for a reference that has a track.
    let tb8 = |cx: &AiCx, at: usize| rd8(l2::track_block(l2::track(cx.ai, track.expect("a track"))), at);
    let one = f32::from_bits(0x3f80_0000);
    let mut s10: i32 = 0;
    if cx.actor(actor).o7() != 0 || perception::pref_unreachable(cx, reference) {
        s10 = 0;
    } else if cx.actor(actor).o269() != 0 {
        let held = cx.actor(actor).o26c();
        s10 = if held == rd32(obs.bytes(cx.ai), 0x3c) { 10 } else { 0 };
    } else if !x::ai::actor_has_ranged_weapon(cx, actor).await {
        let mut xmm1 = 0.0f32;
        let p = x::ai::character_definition_charge_multi_properties_get(cx, actor).await;
        if p != 0 {
            xmm1 = weapon_f32(cx, p, 4);
        }
        let held_ok = o24 == 3 && track.is_some() && tb8(cx, 0x88) != 0;
        if one > o28 && !held_ok {
            s10 = 10;
        } else if rd32(obs.bytes(cx.ai), 0x3c) != NONE {
            s10 = 0;
        } else if rd8(obs.bytes(cx.ai), 0x69) != cx.actor(actor).o265() || xmm1 > o28 {
            s10 = 10;
        }
    } else {
        let weapon = x::ai::actor_weapon_properties_get(cx, actor).await;
        let held_ok = o24 == 3 && track.is_some() && tb8(cx, 0x88) != 0;
        if one > o28 && !held_ok {
            s10 = 7;
        } else if weapon != 0 {
            let mut xmm1 = weapon_f32(cx, weapon, 0x18);
            if let Some(style) = orders::style_of(cx, actor) {
                // `272ad0`: the byte `+0x31` less one when it is above zero, else the word `+0x24`.
                let stance =
                    if (style.byte_31 as i8) > 0 { i16::from(style.byte_31 as i8) - 1 } else { style.word_24 as i16 };
                if stance == 1 {
                    xmm1 = weapon_f32(cx, weapon, 0x28);
                } else if stance == 2 {
                    xmm1 = weapon_f32(cx, weapon, 0x30);
                }
            }
            if xmm1 > o28 {
                s10 = 5;
            } else if weapon_f32(cx, weapon, 0xc) > o28 {
                s10 = 3;
            }
        }
    }
    let a_o7 = cx.actor(actor).o7();
    // `26604f`: the state by the reference's `+0x24` and the track.
    let by_state = |cx: &AiCx| -> i32 {
        if o24 < 3 {
            3
        } else if track.is_none() || tb8(cx, 0x88) != 0 {
            1
        } else {
            2
        }
    };
    let si: i32 = if b5e(cx) != 0 {
        1
    } else if track.is_some() && a_o7 == 0 && tb8(cx, 0x2a) != 0 {
        6
    } else if o24 < 1 {
        0
    } else if a_o7 != 0 {
        2
    } else if let Some(t) = track {
        let w6 = rd16(l2::track_block(l2::track(cx.ai, t)), 6) as i16;
        if w6 == 0 || w6 == 1 {
            if rd8(obs.bytes(cx.ai), 0x63) != 0 && !((tb8(cx, 0x39) as i8) > 1) { 5 } else { 4 }
        } else {
            by_state(cx)
        }
    } else {
        by_state(cx)
    };
    let mut s28 = 0.0f32;
    {
        let a = cx.actor(actor);
        if reference == a.o338() && a.level2() >= 5 && b5e(cx) == 0 {
            s28 = if a.o354() != 0 { f32::from_bits(0x3e4c_cccd) } else { f32::from_bits(0x4000_0000) };
        }
    }
    let s2c: i32 = if rd8(obs.bytes(cx.ai), 0x67) != 0 { 10 } else { 0 };
    let mut s14 = 0.0f32;
    if let Some(t) = track {
        let v = f64::from(rdf(l2::track_block(l2::track(cx.ai, t)), 0x60)) * f64::from_bits(0x3fd3_3333_3333_3333);
        if !(0.0 > v) {
            s14 = v as f32;
            if s14 > f32::from_bits(0x4040_0000) {
                s14 = f32::from_bits(0x4040_0000);
            }
        }
    }
    let f = f32::from_bits(0x40a0_0000) / (o28 * f32::from_bits(0x3dcc_cccd) + one);
    let mut s24 = 0.0f32;
    let (target, team) = {
        let a = cx.actor(actor);
        (a.o26c(), a.team())
    };
    'bonus: {
        if target == NONE || team == -1 {
            break 'bonus;
        }
        match cx.engine_mode() {
            1 => {
                if !(0..16).contains(&team) || !x::game::fbfe60(cx, i32::from(team) * 16 + 1) {
                    break 'bonus;
                }
            }
            2 => {
                if x::game::game_engine_team_is_enemy(cx, (reference & 0xffff_0000) | u32::from(team as u16), 1u32).await {
                    break 'bonus;
                }
            }
            _ => {
                if team != 1 {
                    break 'bonus;
                }
            }
        }
        let biped = x::obj::vehicle_player_occupant(cx, target).await;
        if biped == NONE {
            break 'bonus;
        }
        let v = match track {
            Some(t) => rd_vec(l2::track_block(l2::track(cx.ai, t)), 0x2c),
            None => {
                let p = rd_vec(obs.bytes(cx.ai), 4);
                let at = cx.actor(actor).o238();
                [p[0] - at[0], p[1] - at[1], p[2] - at[2]]
            }
        };
        let b = [l2::body_f32(cx, biped, 0x150), l2::body_f32(cx, biped, 0x154), l2::body_f32(cx, biped, 0x158)];
        let dot = (b[2] * v[2] + b[1] * v[1]) + b[0] * v[0];
        let scaled = dot * f32::from_bits(0x40c0_0000);
        s24 = if 0.0 > scaled { 0.0 } else { scaled };
    }
    let first = (s10 + si) as f32 + s2c as f32;
    first + s24 + f + s14 + s28
}

/// `265050` (stack 0 an actor, stack 1 a prop reference): the actor's target kind 2 report on the
/// reference's object, when the object's definition (`+0xd0`, plus 10) is above the reference's float
/// `+0x28`. A kind below 2 at the actor's `+0x358` is replaced; kind 2 only when the object is not the
/// held one (`+0x360`) and the actor's float `+0x394` is above `+0x28`; any other kind is kept.
/// Replacing clears the actor's 88 bytes from `+0x358`, then sets the kind 2, the object (`+0x360`),
/// the definition's float's bits (`+0x36c`) and the reference (`+0x368`). The object's own `+0xc8`
/// object, when live and a biped or vehicle (kind byte `+0xaa` 0 or 1), is the actor's `+0x364` and
/// the state `+0x35a`: 2 when it is the actor's unit, 1 when its team (`+0x138`) is not apart from
/// the actor's (`1df560`), else 0; with none the `+0x364` is none. Then `25b910` takes the reference.
pub async fn actor_perception_assess_projectile_danger(cx: &mut AiCx<'_>, actor: Handle, reference: u32) {
    let (object, o28) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.object(), r.o28())
    };
    let definition = l2::body_u32(cx, object, 0);
    let fd0 = cx.tags.object_definition_fd0(definition);
    if !(fd0 + f32::from_bits(0x4120_0000) > o28) {
        return;
    }
    let kind = cx.actor(actor).o358() as i16;
    if kind >= 2 {
        if kind != 2 || cx.actor(actor).o360() == object || !(cx.actor(actor).o394() > o28) {
            return;
        }
    }
    {
        let a = cx.actor_mut(actor);
        a.bytes[0x358..0x358 + 0x58].fill(0);
        a.set_o358(2);
        a.set_o360(object);
        a.set_o36c(fd0.to_bits());
        a.set_o35a(0);
        a.set_o368(reference);
    }
    let held = l2::body_u32(cx, object, 0xc8);
    let mut edi = NONE;
    if held != NONE {
        if let Some(rec) = cx.objects.get(Handle::from_raw(held)) {
            let kind = rec.field(guest_layout::Off::<u8>::new(0xaa));
            if (1u32 << (kind & 31)) as u8 & 3 != 0 {
                edi = held;
                let (unit, team) = {
                    let a = cx.actor(actor);
                    (a.unit(), a.team())
                };
                if unit != NONE && held == unit {
                    cx.actor_mut(actor).set_o35a(2);
                } else {
                    let theirs = l2::body_u16(cx, held, 0x138) as i16;
                    if !x::game::game_team_is_enemy(cx, team, theirs).await {
                        cx.actor_mut(actor).set_o35a(1);
                    }
                }
            }
        }
    }
    cx.actor_mut(actor).set_o364(edi);
    perception::actor_stimulus_switched_danger_zone(cx, actor, reference).await;
}

/// `265c30` (`ecx` a prop reference, stack 0 an actor, stack 1 a flag byte): the reference's track
/// block takes the time at `+0x50` when the flag is set (none when it is clear), then its `+0x3c` the
/// reference's score for the actor (`265d30`, which reads the `+0x50` it has just set). Nothing for a
/// reference with no track.
pub async fn actor_perception_unreachable(cx: &mut AiCx<'_>, reference: u32, actor: Handle, flag: bool) {
    let track = l2::prop_ref(cx.ai, reference).track();
    if track == NONE {
        return;
    }
    let stamp = if flag { cx.tick.tick } else { NONE };
    wr32(l2::track_block_mut(l2::track_mut(cx.ai, track)), 0x50, stamp);
    let score = f265d30_scored(cx, actor, reference).await;
    wrf(l2::track_block_mut(l2::track_mut(cx.ai, track)), 0x3c, score);
}

/// `265550` (stack 0 an actor, stack 1 a prop reference): as `265050`'s report with the kind 1: true
/// when the actor takes the reference as its target kind 1. The float is the nearest character tag's
/// block at `+0x3c` first element's `+0x64` (`1e4a10`; 0 when it has none); the reference needs the float
/// above 0, its `+0x24` at 1 or more and the float plus 10 above its `+0x28`. A kind at `+0x358` of 1 or
/// more blocks it unless the kind is 1 on another object and the actor's `+0x394` is above the `+0x28`.
/// Taking it clears the actor's 88 bytes from `+0x358`, then sets the kind 1, the object (`+0x360`), the
/// float's bits (`+0x36c`) and the state `+0x35a` (1 when the prop is not hostile), and `25b910` takes
/// the reference.
pub async fn actor_perception_assess_suicide_danger(cx: &mut AiCx<'_>, actor: Handle, reference: u32) -> bool {
    let character = cx.actor(actor).character();
    let float = match cx.tags.l2.chain_block(character, 0x3c, 0x1e4a10) {
        Some(b) => rdf(b.element(0).expect("a counted block has its first element"), 0x64),
        None => 0.0,
    };
    let (prop, object, o24, o28) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.prop(), r.object(), r.o24(), r.o28())
    };
    if !(float > 0.0) || o24 < 1 || !(float + f32::from_bits(0x4120_0000) > o28) {
        return false;
    }
    let kind = cx.actor(actor).o358() as i16;
    if kind >= 1 {
        if kind != 1 || cx.actor(actor).o360() == object || !(cx.actor(actor).o394() > o28) {
            return false;
        }
    }
    let hostile = l2::prop(cx.ai, prop).o23();
    {
        let a = cx.actor_mut(actor);
        a.bytes[0x358..0x358 + 0x58].fill(0);
        a.set_o358(1);
        a.set_o360(object);
        a.set_o36c(float.to_bits());
        a.set_o35a(u16::from(hostile == 0));
    }
    perception::actor_stimulus_switched_danger_zone(cx, actor, reference).await;
    true
}

/// `264940` (`eax` a prop reference, stack 0 an actor): the actor looks at a prop that is not hostile,
/// and near enough (the reference's `+0x28` under 3, its byte `+0x27` 3 or more). The vector from the
/// actor (`+0x238`) to the prop's object is made a unit vector (the forward vector when it has no
/// length), and `264260` grades how the object's own vector (`+0x168`) faces it. Until the prop's byte
/// `+0x31` is set a grade of 2 or less tells the unit (`1fb7e0`, 0xa3) and sets it, clearing the actor's
/// word `+0x30e`; once it is set, an object with a driver (`+0x13c`) either clears the actor's flag
/// `+0x30c` and sets its `+0x310` to none when it is faced at all (the word `+0x30e` cleared too), or sets
/// the flag and the player's slot index. Whatever the first part did, an actor in a clump whose
/// reference has a track at state 4 or more with the `+0x28` under 25 has the clump told (`268c60`).
pub async fn actor_perception_player_state_refresh(cx: &mut AiCx<'_>, reference: u32, actor: Handle) {
    let (prop, object, o27, o28, track) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.prop(), r.object(), r.o27(), r.o28(), r.track())
    };
    cx.actor_mut(actor).set_o30c(0);
    if l2::prop(cx.ai, prop).o23() == 0 && f32::from_bits(0x4040_0000) > o28 && (o27 as i8) >= 3 {
        let at = x::obj::object_get_origin(cx, object).await;
        let a238 = cx.actor(actor).o238();
        let mut dir = [at[0] - a238[0], at[1] - a238[1], at[2] - a238[2]];
        let velocity = [0x168, 0x16c, 0x170].map(|o| f32::from_bits(l2::body_u32(cx, object, o)));
        if crate::x::math::f30bf0(cx, &mut dir) == 0.0 {
            dir = fp::FORWARD;
        }
        let face = facing(velocity, dir, o28) as i16;
        if l2::prop(cx.ai, prop).o31() == 0 {
            if face <= 2 {
                x::ai::actor_say(cx, 0xa3, actor, None, object, NONE).await;
                l2::prop_mut(cx.ai, prop).set_o31(1);
                cx.actor_mut(actor).set_o30e(0);
            }
        } else {
            let driver = l2::body_u32(cx, object, 0x13c);
            if driver != NONE {
                if face > 0 {
                    let a = cx.actor_mut(actor);
                    a.set_o30c(0);
                    a.set_o310(0xffff);
                    a.set_o30e(0);
                } else {
                    cx.actor_mut(actor).set_o30c(1);
                    let slot = crate::notices::ai_player_index_get(cx, driver);
                    cx.actor_mut(actor).set_o310(slot as u16);
                }
            }
        }
    }
    let clump = cx.actor(actor).clump();
    if clump != NONE && track != NONE {
        let state = rd16(l2::track_block(l2::track(cx.ai, track)), 0) as i16;
        if state >= 4 && f32::from_bits(0x41c8_0000) > o28 {
            x::ai::clump_mark_relevance(cx, clump).await;
        }
    }
}

/// `2651e0` (`eax` an object, stack 0 a pointer to a word or null): for an object whose flag byte
/// `+0x10a` has bit 2, the first element of its block (the word count `+0x120` shifted right by 3, the
/// block at the offset `+0x122`, eight bytes each) whose word `+4` has any of the bits above the low
/// three; true when its value (the word shifted right by 3) is below `0x7fff`, and the word the pointer
/// names gets that value, or `0xffff` when it is false. A block that holds no such element is false
/// (`ebx` is `0x7fff` then, but the word gets `0xffff`).
pub fn destroyed_vehicle_is_dangerous(cx: &mut AiCx, object: u32, out: Option<&mut u16>) -> bool {
    use guest_layout::Off;
    let body = cx.obj(object);
    let mut found = false;
    let mut value: u16 = 0xffff;
    if (body.field(Off::<u8>::new(0x10a)) >> 2) & 1 != 0 {
        let count = (i32::from(body.field(Off::<i16>::new(0x120))) as u32 >> 3) as i32;
        let base = i32::from(body.field(Off::<i16>::new(0x122)));
        let mut di: i32 = 0;
        let mut index: i32 = 0;
        if count > 0 {
            loop {
                let at = (base + index * 8 + 4) as u32;
                let word = body.field(Off::<u16>::new(at));
                if word & 0xfff8 != 0 {
                    if word >> 3 < 0x7fff {
                        found = true;
                        value = word >> 3;
                    }
                    break;
                }
                di = di.wrapping_add(1);
                index = i32::from(di as i16);
                if index >= count {
                    break;
                }
            }
        }
    }
    if let Some(out) = out {
        *out = if found { value } else { 0xffff };
    }
    found
}

/// `265290` (stack 0 an actor, stack 1 a prop reference): true when the actor takes the reference as
/// its target kind 4 or 3, and `25b910` has been given it. An object with no carrier (`+0x248`) and a
/// reference `+0x28` under 13.5 is kind 4 when the actor is below kind 4, or at 4 on another object
/// with its `+0x394` above the `+0x28`, and `2651e0` holds for the object: the actor's 88 bytes from
/// `+0x358` are cleared, then the kind, the object (`+0x360`), the float 3.5 (`+0x36c`), the state
/// `+0x35a` 0, the reference (`+0x368`) and the held `+0x364` none are set. Otherwise kind 3: a held
/// target (`+0x26c`) must have a definition rank `+0x244` below the object's, the object's definition
/// flag bit 7 (`+0x1ec`) must be set, its velocity (`+0x88`) longer than one, the definition's float
/// `+4` plus 10 above the `+0x28`, and the actor below kind 3 or at 3 on another object with `+0x394`
/// above the `+0x28`; then the kind 3, with the carrier as the held one, the definition's `+4` as the
/// float, and the state 1 when the carrier is not apart from the actor's team (`1df560`).
pub async fn actor_perception_assess_vehicle_danger(cx: &mut AiCx<'_>, actor: Handle, reference: u32) -> bool {
    let (object, o28) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.object(), r.o28())
    };
    let definition = l2::body_u32(cx, object, 0);
    let words = cx.tags.unit_definition_words(definition);
    if l2::body_u32(cx, object, 0x248) == NONE && f32::from_bits(0x4158_0000) > o28 {
        let kind = cx.actor(actor).o358() as i16;
        let fits = kind < 4 || (kind == 4 && cx.actor(actor).o360() != object && cx.actor(actor).o394() > o28);
        if fits && destroyed_vehicle_is_dangerous(cx, object, None) {
            {
                let a = cx.actor_mut(actor);
                a.bytes[0x358..0x358 + 0x58].fill(0);
                a.set_o358(4);
                a.set_o360(object);
                a.set_o36c(0x4060_0000);
                a.set_o35a(0);
                a.set_o368(reference);
                a.set_o364(NONE);
            }
            perception::actor_stimulus_switched_danger_zone(cx, actor, reference).await;
            return true;
        }
    }
    let held = cx.actor(actor).o26c();
    if held != NONE {
        let held_rank = cx.tags.unit_definition_words(l2::body_u32(cx, held, 0)).w244;
        if !(held_rank < words.w244) {
            return false;
        }
    }
    if (words.d1ec >> 7) & 1 == 0 {
        return false;
    }
    let v = [l2::body_f32(cx, object, 0x88), l2::body_f32(cx, object, 0x8c), l2::body_f32(cx, object, 0x90)];
    let squared = (v[0] * v[0] + v[1] * v[1]) + v[2] * v[2];
    if !(squared > f32::from_bits(0x3f80_0000)) || !(words.f4 + f32::from_bits(0x4120_0000) > o28) {
        return false;
    }
    let kind = cx.actor(actor).o358() as i16;
    if kind >= 3 && (kind != 3 || cx.actor(actor).o360() == object || !(cx.actor(actor).o394() > o28)) {
        return false;
    }
    let carrier = l2::body_u32(cx, object, 0x248);
    {
        let a = cx.actor_mut(actor);
        a.bytes[0x358..0x358 + 0x58].fill(0);
        a.set_o358(3);
        a.set_o360(object);
        a.set_o364(carrier);
        a.set_o36c(words.f4.to_bits());
        a.set_o35a(0);
        a.set_o368(reference);
    }
    if carrier != NONE {
        let team = cx.actor(actor).team();
        let theirs = l2::body_u16(cx, carrier, 0x138) as i16;
        if !x::game::game_team_is_enemy(cx, team, theirs).await {
            cx.actor_mut(actor).set_o35a(1);
        }
    }
    perception::actor_stimulus_switched_danger_zone(cx, actor, reference).await;
    true
}

/// `sqrt((dz * dz + dy * dy) + dx * dx)` of `a - b` on the x87, as `264330` sums it: each difference
/// and square rounded to the control word's 53 bits, the root stored as an `f32`.
fn range(a: [f32; 3], b: [f32; 3]) -> f32 {
    let x = fp::x87();
    let d = |i: usize| x.sub(fp::ld(&x, a[i]), fp::ld(&x, b[i]));
    let (dx, dy, dz) = (d(0), d(1), d(2));
    let s = x.add(x.add(x.mul(dz, dz), x.mul(dy, dy)), x.mul(dx, dx));
    f32::from_bits(x.store32(x.sqrt(s)))
}

/// `264330` (stack 0 an actor, stack 1 a prop reference, stack 2 the actor's eye (`Eye`: its position
/// at `+0xc`), stack 3 a second view or none, stack 4 a flag byte): the actor looks at what the
/// reference holds, once an update. An inactive actor does nothing. The reference takes the prop's kind
/// (word `+2` into `+0x18`) when it is at state 1 or 2; otherwise a prop that has come to kind 6 on a
/// unit that has not been seen for five seconds makes it 6. At state 1 or 2, with the flag, or at
/// state 3 or more with a positive byte `+0x26`, the observation is made again (`25ccd0`; a reference
/// with a track and a prop that is flagged takes the swarm's nearest object first, `28fb50`).
///
/// A reference with a track gets, in the track's block: the direction from the eye to the observation
/// (`+0x2c`, a unit vector, the forward vector when it has no length) and its length (the reference's
/// `+0x28`); the stamp at `+0x50` (`265c30`) every five seconds; when the flag is set the object's
/// forward vector's measures (`+0x3a`, `+0x3b`, the timer `+0x64` and `+0x66` for a long aim, `+0x38`
/// from the length and `+0x39` from `264260`). One without a track takes the length alone. The
/// observation's flag `+0x66` then has the actor note the object it names (`25d810`, its range
/// and `265290`); otherwise a unit with the observation's `+0x5f` set (or whose `10f8f0` is
/// `0x500000a`) takes `265550`, and any other unit and a kind-3 reference `265050`, kind 4 `265290`.
/// Last a prop with `+0x25` set gets `264940`, and a track the score `265d30` at `+0x3c`.
pub async fn actor_prop_state_refresh(
    cx: &mut AiCx<'_>,
    actor: Handle,
    reference: u32,
    eye: &perception::Eye,
    view: Option<&perception::Eye>,
    flag: bool,
) {
    if cx.actor(actor).active() == 0 {
        return;
    }
    let now = cx.tick.tick;
    let (prop, object, state, o26, track) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.prop(), r.object(), r.o24(), r.o26() as i8, r.track())
    };
    let unit = 1u32.wrapping_shl(u32::from(l2::body_u8(cx, object, 0xaa))) & 3 != 0;
    let observe = (1..=2).contains(&state) || flag || (state >= 1 && o26 > 0);
    let kind = l2::prop(cx.ai, prop).o2();
    if (1..=2).contains(&state) {
        l2::prop_ref_mut(cx.ai, reference).set_o18(kind);
    } else if l2::prop_ref(cx.ai, reference).o18() != kind && unit && kind == 6 {
        let since = l2::body_u32(cx, object, 0x2e0);
        let waited = now.wrapping_sub(since) as i32 as f32 * cx.tick.dt;
        if waited > 5.0 {
            l2::prop_ref_mut(cx.ai, reference).set_o18(6);
        }
    }
    // Where the observation is made again, if it is.
    let refresh = if track != NONE {
        Some(l2::Obs::Track(track))
    } else if l2::kind_row(kind, 0x264330).0 == 1 && now as i32 > rd32(l2::Obs::Prop(prop).bytes(cx.ai), 0) as i32 {
        Some(l2::Obs::Prop(prop))
    } else {
        None
    };
    if let Some(obs) = refresh.filter(|_| observe) {
        let (o22, owner) = {
            let p = l2::prop(cx.ai, prop);
            (p.o22(), p.actor())
        };
        if track != NONE && o22 != 0 && owner != NONE {
            let swarm = cx.actor(Handle::from_raw(owner)).other();
            let point = [eye[3], eye[4], eye[5]].map(f32::from_bits);
            let found = crate::swarms::nearest(cx, swarm, point, object);
            if found != l2::prop_ref(cx.ai, reference).object() {
                l2::prop_ref_mut(cx.ai, reference).set_object(found);
            }
        }
        let (held, mode) = {
            let r = l2::prop_ref(cx.ai, reference);
            (r.object(), r.o1c())
        };
        let mut block = obs.bytes(cx.ai).to_vec();
        perception::prop_state_refresh(cx, view, &mut block, held, mode).await;
        obs.bytes_mut(cx.ai).copy_from_slice(&block);
    }
    let obs = perception::f25d690(cx, reference);
    let from = [eye[3], eye[4], eye[5]].map(f32::from_bits);
    let seen = {
        let b = obs.bytes(cx.ai);
        [rdf(b, 4), rdf(b, 8), rdf(b, 12)]
    };
    if track != NONE {
        let d = [seen[0] - from[0], seen[1] - from[1], seen[2] - from[2]];
        l2::wr_vec(tb(cx, track), 0x2c, d);
        let mut v = d;
        let length = x::math::f30bf0(cx, &mut v);
        l2::wr_vec(tb(cx, track), 0x2c, v);
        l2::prop_ref_mut(cx.ai, reference).set_o28(length);
        if length == 0.0 {
            l2::wr_vec(tb(cx, track), 0x2c, fp::FORWARD);
        }
        let stamp = rd32(l2::track_block(l2::track(cx.ai, track)), 0x50);
        if stamp != NONE {
            let ticks = l2::ticks(cx, 5.0);
            if (stamp as i32).wrapping_add(ticks) < now as i32 {
                actor_perception_unreachable(cx, reference, actor, false).await;
            }
        }
        if observe {
            let held = l2::prop_ref(cx.ai, reference).object();
            let v = x::obj::object_get_velocities(cx, held).await;
            let x87 = fp::x87();
            let (v0, v1, v2) = (fp::ld(&x87, v[0]), fp::ld(&x87, v[1]), fp::ld(&x87, v[2]));
            let s = x87.add(x87.add(x87.mul(v2, v2), x87.mul(v1, v1)), x87.mul(v0, v0));
            let root = x87.sqrt(s);
            let l = f32::from_bits(x87.store32(root));
            let reach = if fp::above(&x87, fp::ld(&x87, f32::from_bits(0x3dcc_cccd)), root) {
                0
            } else if f32::from_bits(0x3f00_0000) > l {
                1
            } else if f32::from_bits(0x3f80_0000) > l {
                2
            } else {
                3
            };
            l2::wr8(tb(cx, track), 0x3a, reach);
            let b = rd_vec(l2::track_block(l2::track(cx.ai, track)), 0x2c);
            let dot = (b[2] * v[2] + b[1] * v[1]) + b[0] * v[0];
            let d = 0.0f32 - dot;
            let steps = [0xbf80_0000u32, 0xbf00_0000, 0xbdcc_cccd, 0x3dcc_cccd, 0x3f00_0000, 0x3f80_0000];
            let sector = steps.iter().position(|&s| f32::from_bits(s) > d).unwrap_or(6) as u8;
            l2::wr8(tb(cx, track), 0x3b, sector);
            if sector < 4 {
                l2::wr8(tb(cx, track), 0x64, 0);
                l2::wr16(tb(cx, track), 0x66, 0);
            } else {
                let w = rd16(l2::track_block(l2::track(cx.ai, track)), 0x66).wrapping_add(1);
                l2::wr16(tb(cx, track), 0x66, w);
                let limit = l2::ticks(cx, f32::from_bits(0x3e4c_cccd));
                if i32::from(w as i16) >= limit {
                    let rate = cx.tick.rate_hz as u16;
                    l2::wr16(tb(cx, track), 0x66, rate);
                    l2::wr8(tb(cx, track), 0x64, 1);
                }
            }
            let o28 = l2::prop_ref(cx.ai, reference).o28();
            let band = [0x3f80_0000u32, 0x40c0_0000, 0x4120_0000, 0x41f0_0000]
                .iter()
                .position(|&s| f32::from_bits(s) > o28)
                .unwrap_or(4) as u8;
            l2::wr8(tb(cx, track), 0x38, band);
            let held = l2::prop_ref(cx.ai, reference).object();
            let a = if unit {
                [0x168, 0x16c, 0x170].map(|o| l2::body_f32(cx, held, o))
            } else {
                [0x70, 0x74, 0x78].map(|o| l2::body_f32(cx, object, o))
            };
            let b = rd_vec(l2::track_block(l2::track(cx.ai, track)), 0x2c);
            let facing = facing(a, b, o28);
            l2::wr8(tb(cx, track), 0x39, facing as u8);
        }
    } else {
        let length = range(seen, from);
        l2::prop_ref_mut(cx.ai, reference).set_o28(length);
    }
    let (noted, o5f) = {
        let b = obs.bytes(cx.ai);
        (rd8(b, 0x66) != 0, rd8(b, 0x5f))
    };
    if noted {
        let other = rd32(obs.bytes(cx.ai), 0x3c);
        let made = perception::prop_ref_get_by_object_index(cx, other, actor, false).await;
        if made != NONE {
            let held = l2::prop_ref(cx.ai, made).object();
            let at = x::obj::object_get_origin(cx, held).await;
            let length = range(at, from);
            l2::prop_ref_mut(cx.ai, made).set_o28(length);
            actor_perception_assess_vehicle_danger(cx, actor, made).await;
        }
    } else {
        let held = l2::prop_ref(cx.ai, reference).object();
        if unit && (o5f != 0 || x::unit::unit_animation_get_action_name(cx, held) == 0x0500_000a) {
            actor_perception_assess_suicide_danger(cx, actor, reference).await;
        } else {
            match l2::prop_ref(cx.ai, reference).o18() {
                3 => actor_perception_assess_projectile_danger(cx, actor, reference).await,
                4 => {
                    actor_perception_assess_vehicle_danger(cx, actor, reference).await;
                }
                _ => {}
            }
        }
    }
    if l2::prop(cx.ai, prop).o25() != 0 {
        actor_perception_player_state_refresh(cx, reference, actor).await;
    }
    if track != NONE {
        let score = f265d30_scored(cx, actor, reference).await;
        wrf(tb(cx, track), 0x3c, score);
    }
}

pub mod selection;
