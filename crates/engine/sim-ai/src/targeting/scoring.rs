//! Target scoring (lane 23): `264b50`, `265680`, `265bb0`, `265cb0`, `2662f0` and `266540`. `267c50`, the
//! step of the actor update that follows them, is in `upkeep`.

use sim_world::Handle;

use crate::cx::AiCx;
use crate::entry::{Entry, Port};
use crate::l2::{self, NONE, rd8, rd16, rd32, rd_vec, tb, wr16, wr32, wr8};
use crate::perception::{self, Eye};
use crate::{fp, orders, top, x};

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x264b50, "targeting::scoring::prop_status_refresh"),
    (0x265680, "targeting::scoring::actor_perception_refresh_danger_zone"),
    (0x265bb0, "targeting::scoring::actor_perception_forget_recent_damage"),
    (0x265cb0, "targeting::scoring::actor_compute_prop_target_weight_all"),
    (0x2662f0, "targeting::scoring::actor_situation_combat_status_update"),
    (0x266540, "targeting::scoring::actor_target_update"),
];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];

/// `[0x45e0d8]`: 25.0, the nearness under which a look at a prop tells the clump (`268c60`).
const NEAR: f32 = f32::from_bits(0x41c8_0000);
/// `[0x43ff08]`: 1.5.
const ONE_AND_A_HALF: f32 = f32::from_bits(0x3fc0_0000);
/// `[0x45dbbc]`: 0.5.
const HALF: f32 = f32::from_bits(0x3f00_0000);
/// `[0x45dc0c]`: 2.0.
const TWO: f32 = f32::from_bits(0x4000_0000);
/// `[0x45e468]`: 0.04, the squared speed a kind 3 target must keep.
const SLOW: f32 = f32::from_bits(0x3d23_d70b);
/// `[0x45dc00]`: 10.0.
const TEN: f32 = f32::from_bits(0x4120_0000);
/// `[0x45dbf8]`: 15.0, the seconds a level of 2 or 3 is held before it falls to 1.
const FIFTEEN: f32 = f32::from_bits(0x4170_0000);
/// `[0x45dc18]`: 8.0.
const EIGHT: f32 = f32::from_bits(0x4100_0000);

/// `[0x44ae3c]`: the level an actor's alertness (`+0x328`, 0 to 12) holds it at.
const LEVELS: [i16; 13] = [1, 1, 2, 3, 4, 6, 7, 8, 8, 9, 9, 9, 9];
/// `[0x470fa4]`: the level a clump's class (`+0x26`) holds its actors at.
const CLUMP_LEVELS: [i16; 8] = [0, 0, 2, 3, 0, 0, 0, 0];
/// `[0x470fe0]`: the level a style's word `+0x20` holds an actor at.
const STYLE_LEVELS: [i16; 4] = [1, 2, 3, 0];

/// The eye position of a view (its first three words).
fn point(e: &Eye) -> [f32; 3] {
    [e[0], e[1], e[2]].map(f32::from_bits)
}

/// The observation block of a track in the state a reference with no other leaves it: the state (`+6`, `+0x8c`) 4, no
/// sight (`+2`, `+4`, `+0x8a`).
fn blind(cx: &mut AiCx, track: u32) {
    let b = tb(cx, track);
    wr16(b, 6, 4);
    wr16(b, 0x8c, 4);
    wr16(b, 4, 0);
    wr16(b, 2, 0);
    wr16(b, 0x8a, 0);
}

/// `264b50` (stack 0 an actor, stack 1 a prop reference, stack 2 the actor's eye, stack 3 the view of the
/// reference's object (`Eye`); `ret 0x10`): the actor looks at what the reference holds, once an update: the
/// reference's sight (`+0x26` how well it is seen, `+0x27` the sense it is seen by) and its track's block (`+2` and
/// `+4` the senses, `+6` the line of sight, `+0x8a` and `+0x8c` the look, `+0xc` and `+0x10` the ticks it was last
/// seen and placed, `+0x3c` its score and `+0x40` its weight, `+0x18` its place). An inactive actor does nothing.
///
/// An actor of state `0xf` driving a vehicle (the object `+0x26c`) copies what the vehicle's driver has seen of the
/// object (`25d810`, `25d740`), or nothing. Any other tests the line of sight (`1c8df0`, from the view to the eye, by
/// a grade of 2 for a hostile prop that asks, else 0; the object the actor's unit rides, or the object, noted by
/// `baf40`; the object in the way kept in the actor's `+0x348` when this is its target): the track's `+6` is the code,
/// and a code of 0 or 1 on a prop that asks and a reference nearer than 25 tells the clump (`268c60`). A prop that
/// is not asking (`+0x26`) and an actor that is not told to look at everything (its squad's bit 0 of `+2`, update level
/// 1, or `+0x228`) goes on to the sense (`25c9d0`, `25cb60`, `25cca0`) and, from state 3 with a track, the look (a second
/// line of sight and `263810`); the senses are kept in the track's `+2` and `+4`, the greater of the three in `+0x26`
/// (a 1 becomes 2 from state 1). A reference seen at 2 or more takes the tick at `+0xc` and one with sense above 0
/// takes its place (`26bfa0`) and the tick at `+0x10`; the track ends with the score (`265d30`) and weight (`296600`).
/// Last the reference's observation flags itself as made (`+0x68`).
///
/// The word `25c9d0` takes last is the address of a local byte in retail, which nothing reads back; it is 0 here.
pub async fn prop_status_refresh(cx: &mut AiCx<'_>, actor: Handle, reference: u32, eye: &Eye, view: &Eye) {
    if cx.actor(actor).active() == 0 {
        return;
    }
    let now = cx.tick.tick;
    let (prop, object, track) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.prop(), r.object(), r.track())
    };
    let track = (track != NONE).then_some(track);
    let (o23, o25) = {
        let p = l2::prop(cx.ai, prop);
        (p.o23(), p.o25())
    };
    let squad = cx.actor(actor).squad();
    let squad_asks = squad != NONE && l2::squad(cx.ai, squad).o2() & 1 != 0;
    let looks = squad_asks || cx.actor(actor).update_level() == 1 || cx.actor(actor).o228() != 0;
    let target = cx.actor(actor).o338() == reference;
    let o26c = cx.actor(actor).o26c();
    if cx.actor(actor).o4() == 0xf && o26c != NONE {
        // A driver: what the vehicle's other occupant has seen of the object.
        let unit = cx.actor(actor).unit();
        let vehicle = l2::body_u32(cx, o26c, 0x248);
        let mut other = NONE;
        if vehicle != NONE && vehicle != unit {
            let driver = l2::body_u32(cx, vehicle, 0x12c);
            if driver != NONE {
                other = perception::prop_ref_get_by_object_index(cx, object, Handle::from_raw(driver), false).await;
            }
        }
        if other == NONE {
            let r = l2::prop_ref_mut(cx.ai, reference);
            r.set_o27(0);
            r.set_o26(0);
            if let Some(t) = track {
                blind(cx, t);
            }
        } else {
            let (o26, o27) = {
                let r = l2::prop_ref(cx.ai, other);
                (r.o26(), r.o27())
            };
            let r = l2::prop_ref_mut(cx.ai, reference);
            r.set_o26(o26);
            r.set_o27(o27);
            if let Some(t) = track {
                match perception::f25d740(cx, other) {
                    Some(t2) => {
                        let b2 = l2::track_block(l2::track(cx.ai, t2));
                        let words = [6, 2, 4, 0x8a, 0x8c].map(|o| (o, rd16(b2, o)));
                        let b = tb(cx, t);
                        for (o, w) in words {
                            wr16(b, o, w);
                        }
                    }
                    None => blind(cx, t),
                }
            }
        }
        return tail(cx, actor, reference, track, now).await;
    }
    // The object a unit rides is the one the line of sight passes through.
    let carrier = if l2::body_u8(cx, object, 0xaa) == 0 { l2::body_u32(cx, object, 0x14) } else { NONE };
    let noted = l2::object_get_root_object(cx, if carrier != NONE { carrier } else { object });
    let grade: i16 = if o25 != 0 && o23 != 0 { 2 } else { 0 };
    let (here, there) = (point(view), point(eye));
    let held = cx.actor(actor).o26c() != NONE;
    let (view_cluster, eye_cluster) = (view[10] as i16, eye[10] as i16);
    let sight = top::ai_test_line_of_sight(cx, here, there, noted, (view_cluster, eye_cluster), grade, false, held, !target, target).await;
    if target {
        cx.actor_mut(actor).set_o348(sight.hit.unwrap_or(NONE));
    }
    let code = sight.code;
    let clump = cx.actor(actor).clump();
    let o28 = l2::prop_ref(cx.ai, reference).o28();
    if clump != NONE && l2::prop(cx.ai, prop).o25() != 0 && NEAR > o28 && matches!(code as i16, 0 | 1) {
        x::ai::clump_mark_relevance(cx, clump).await;
    }
    if let Some(t) = track {
        wr16(tb(cx, t), 6, code as u16);
    }
    if l2::prop(cx.ai, prop).o26() != 0 || looks {
        let r = l2::prop_ref_mut(cx.ai, reference);
        r.set_o27(0);
        r.set_o26(0);
        if let Some(t) = track {
            let b = tb(cx, t);
            wr16(b, 4, 0);
            wr16(b, 2, 0);
        }
        return tail(cx, actor, reference, track, now).await;
    }
    let flag = l2::prop(cx.ai, prop).o25() != 0;
    let seen = perception::prop_get_visibility(cx, reference, flag, actor, code, there, view, 0).await;
    if l2::prop_ref(cx.ai, reference).o24() >= 3 {
        if let Some(t) = track {
            let obs = perception::f25d690(cx, reference);
            if rd8(l2::track_block(l2::track(cx.ai, t)), 0x88) != 0 {
                wr16(tb(cx, t), 0x8a, 3);
                if target {
                    cx.actor_mut(actor).set_o348(NONE);
                }
            } else {
                let block = obs.bytes(cx.ai).to_vec();
                let cluster = rd16(&block, 0x2c) as i16;
                let grade: i16 = {
                    let p = l2::prop(cx.ai, prop);
                    if p.o25() != 0 && p.o23() != 0 { 2 } else { 0 }
                };
                let held = cx.actor(actor).o26c() != NONE;
                let second =
                    top::ai_test_line_of_sight(cx, rd_vec(&block, 0x30), there, noted, (cluster, eye_cluster), grade, false, held, !target, target).await;
                if target {
                    cx.actor_mut(actor).set_o348(second.hit.unwrap_or(NONE));
                }
                wr16(tb(cx, t), 0x8c, second.code as u16);
                let mut theirs: Eye = [0; 14];
                for (i, w) in theirs.iter_mut().enumerate() {
                    *w = rd32(&block, 0x30 + 4 * i);
                }
                let looked = x::ai::actor_visibility_at_point(cx, actor, there, &theirs, second.code, true, 0).await;
                wr16(tb(cx, t), 0x8a, looked as u16);
            }
        }
    }
    let (object, kind, o24) = {
        let r = l2::prop_ref(cx.ai, reference);
        (r.object(), r.o1c(), r.o24())
    };
    let location = x::coll::Location { leaf: view[9], cluster: view[10] as i16, bsp: (view[10] >> 16) as i16 };
    let by_look = perception::prop_get_audibility(cx, object, kind, actor, eye, [view[3], view[4], view[5]].map(f32::from_bits), location, code as i16).await;
    let by_kind = perception::prop_get_ineffability(cx, reference);
    let (look, kind) = (by_look as i16, by_kind as i16);
    l2::prop_ref_mut(cx.ai, reference).set_o27(seen as u8);
    if let Some(t) = track {
        let b = tb(cx, t);
        wr16(b, 2, look as u16);
        wr16(b, 4, kind as u16);
    }
    let most = if look <= kind { kind } else { look };
    let level = if seen as i16 > most {
        seen as u8
    } else if look > kind {
        look as u8
    } else {
        kind as u8
    };
    let r = l2::prop_ref_mut(cx.ai, reference);
    r.set_o26(level);
    if level == 1 && o24 >= 1 {
        r.set_o26(2);
    }
    tail(cx, actor, reference, track, now).await
}

/// `264b50` from `264fdc`: the stamps, the place, the score and the weight of a reference with a track, and the
/// observation's flag.
async fn tail(cx: &mut AiCx<'_>, actor: Handle, reference: u32, track: Option<u32>, now: u32) {
    if let Some(t) = track {
        let (o26, o27, object) = {
            let r = l2::prop_ref(cx.ai, reference);
            (r.o26() as i8, r.o27() as i8, r.object())
        };
        if o26 >= 2 {
            wr32(tb(cx, t), 0xc, now);
        }
        if o27 > 0 {
            // The word the callee also writes is none here: retail passes no pointer for it.
            let b = l2::track_block(l2::track(cx.ai, t));
            let place = [rd32(b, 0x18), rd32(b, 0x1c), rd32(b, 0x20), rd32(b, 0x24)];
            let (_, place) = x::ai::object_get_pathfinding_location(cx, object, place).await;
            let b = tb(cx, t);
            for (i, w) in place.iter().enumerate() {
                wr32(b, 0x18 + 4 * i, *w);
            }
            wr32(b, 0x10, now);
        }
        let score = super::f265d30_scored(cx, actor, reference).await;
        l2::wrf(tb(cx, t), 0x3c, score);
        let weight = x::ai::actor_look_compute_prop_interest(cx, reference, actor).await;
        l2::wrf(tb(cx, t), 0x40, weight);
    }
    let obs = perception::f25d690(cx, reference);
    wr8(obs.bytes_mut(cx.ai), 0x68, 1);
}

/// `265680` (stack 0 an actor): the actor's hold on its target, kept up once an update. It does nothing for a kind
/// (`+0x358`) of 0 or less; a target whose object is gone ends (the kind 0). The object's position (`b9dd0`) is
/// kept in `+0x370`, its velocity in `+0x37c`, where it will be in 1.5 velocities in `+0x388`, the point half way
/// to it in `+0x3a0`; the distance to the eye (`2641c0`) in `+0x394` and, to the half way point, the squared distance
/// to the old `+0x3a0` in `+0x398`, and the distance from the object to the new one plus `+0x36c` in `+0x39c`. The
/// target's reference (`+0x368`) must still be live or the target ends. Each kind then goes its way: kind 1 (an
/// object with an animation `10f5f0` names `0x0c000043`) keeps the ticks of the time `10f690` leaves in `+0x3ac` (none
/// without); kind 2 notes whether the object is carried by the actor's unit (and, if so and not yet noted, tells the
/// unit, `1fb7e0` `0xae`) and keeps the ticks of its fraction `(1 - +0x158) / +0x15c` in `+0x3ac`; kind 3 ends the
/// target for an object moving under 0.2 of a metre a second or farther than its definition's reach (`+4`) plus 10
/// from the eye and notes the state of the reference the actor holds to what carries it; kind 4 keeps what `2651e0`
/// finds. Then the look: a state-1-or-2 reference (`f11`) lets go; one the actor holds as a look (`f13`) with no
/// glance pending (`+0x684` zero or less) sets one (`+0x686` two seconds' ticks, `+0x688` 5); a reference in state or
/// a look, or the actor's flag byte `+0x35e`, makes the observation again (`25d020`, mode 0); `+0x35e` takes the
/// carried flag and, when set, two behaviours start on the actor's unit (`1a8220`, `0x19` and `0xc`).
pub async fn actor_perception_refresh_danger_zone(cx: &mut AiCx<'_>, actor: Handle) {
    let kind = cx.actor(actor).o358() as i16;
    if kind <= 0 {
        return;
    }
    let object = cx.actor(actor).o360();
    if !x::obj::object_try_and_get_and_verify_type(cx, Handle::from_raw(object), u32::MAX).await {
        cx.actor_mut(actor).set_o358(0);
        return;
    }
    let position = x::obj::object_get_origin(cx, object).await;
    cx.actor_mut(actor).set_o370(position);
    let velocity = [0x88, 0x8c, 0x90].map(|o| l2::body_f32(cx, object, o));
    cx.actor_mut(actor).set_o37c(velocity);
    let mut eye: Eye = [0; 14];
    if perception::actor_perception_find_sense_position(cx, actor, position, &mut eye).await {
        let at = point_at(&eye);
        let far = super::range(position, at);
        let a = cx.actor(actor).o3a0();
        let (dx, dy, dz) = (a[0] - at[0], a[1] - at[1], a[2] - at[2]);
        let a = cx.actor_mut(actor);
        a.set_o394(far);
        a.set_o398((dz * dz + dy * dy) + dx * dx);
    }
    let expected = [0, 1, 2].map(|i| velocity[i] * ONE_AND_A_HALF + position[i]);
    let middle = [0, 1, 2].map(|i| (position[i] + expected[i]) * HALF);
    {
        let a = cx.actor_mut(actor);
        a.set_o388(expected);
        a.set_o3a0(middle);
    }
    let run = {
        let x = fp::x87();
        let d = |i: usize| x.sub(fp::ld(&x, position[i]), fp::ld(&x, middle[i]));
        let (dx, dy, dz) = (d(0), d(1), d(2));
        let s = x.add(x.add(x.mul(dz, dz), x.mul(dy, dy)), x.mul(dx, dx));
        let root = x.sqrt(s);
        let total = x.add(root, fp::ld(&x, f32::from_bits(cx.actor(actor).o36c())));
        f32::from_bits(x.store32(total))
    };
    cx.actor_mut(actor).set_o39c(run);
    let held = cx.actor(actor).o368();
    let state = if held == NONE { None } else { cx.ai.prop_refs.get(Handle::from_raw(held)).map(|r| r.o24()) };
    let Some(state) = state else {
        cx.actor_mut(actor).set_o358(0);
        return;
    };
    let mut seen_state = (1..=2).contains(&state);
    let (mut carried, mut look) = (false, false);
    match kind {
        1 => {
            if x::unit::unit_animation_get_state(cx, object).await == 0x0c00_0043 {
                let (length, ran) = x::unit::unit_animation_get_animation_time(cx, object).await;
                let ticks = x::game::game_seconds_to_ticks_round(cx, length - ran);
                cx.actor_mut(actor).set_o3ac(ticks as u16);
            } else {
                cx.actor_mut(actor).set_o3ac(0xffff);
            }
        }
        2 => {
            let unit = cx.actor(actor).unit();
            carried = unit != NONE && l2::body_u32(cx, object, 0x14) == unit;
            let (a, b) = (l2::body_f32(cx, object, 0x158), l2::body_f32(cx, object, 0x15c));
            let ticks = if a > 0.0 && b > 0.0 {
                let x = fp::x87();
                x.fist32(fp::ld(&x, (1.0 - a) / b)) as u16
            } else {
                0xffff
            };
            cx.actor_mut(actor).set_o3ac(ticks);
            if carried && cx.actor(actor).o35e() == 0 {
                x::ai::actor_say(cx, 0xae, actor, None, object, NONE).await;
            }
        }
        3 => {
            let v = [0x88, 0x8c, 0x90].map(|o| l2::body_f32(cx, object, o));
            let speed = (v[0] * v[0] + v[1] * v[1]) + v[2] * v[2];
            let definition = l2::body_u32(cx, object, 0);
            let reach = cx.tags.unit_definition_words(definition).f4 + TEN;
            if SLOW > speed || cx.actor(actor).o394() > reach {
                cx.actor_mut(actor).set_o358(0);
            } else if !seen_state {
                let vehicle = l2::body_u32(cx, object, 0x248);
                let other = if vehicle == NONE { NONE } else { perception::prop_ref_get_acknowledged_by_object_index(cx, actor, vehicle).await };
                if other != NONE {
                    let state = l2::prop_ref(cx.ai, other).o24();
                    seen_state = (1..=2).contains(&state);
                    look = seen_state;
                }
            }
        }
        4 => {
            let mut word = 0xffffu16;
            if super::destroyed_vehicle_is_dangerous(cx, object, Some(&mut word)) {
                cx.actor_mut(actor).set_o3ac(word);
            } else {
                let a = cx.actor_mut(actor);
                a.set_o3ac(0xffff);
                a.set_o358(0);
            }
        }
        _ => {}
    }
    if !seen_state {
        if look && cx.actor(actor).o684() <= 0 {
            let ticks = l2::ticks(cx, TWO) as i16;
            let a = cx.actor_mut(actor);
            a.set_o686(ticks);
            a.set_o688(5);
            a.set_o684(0);
        }
        if cx.actor(actor).o35a() != 0 || carried {
            let (reference, object) = (cx.actor(actor).o368(), cx.actor(actor).o360());
            perception::prop_perceive(cx, actor, object, 0, reference, NONE).await;
        }
    }
    cx.actor_mut(actor).set_o35e(u8::from(carried));
    if carried {
        cx.actor_mut(actor).set_o35c(0);
        crate::behaviour::table::behavior_stimulus_register(cx, actor, [0x19, 1, 3, 1, NONE, 0]);
        crate::behaviour::table::behavior_stimulus_register(cx, actor, [0x0c, 1, 3, 1, NONE, 0]);
    }
}

/// The object position of a view (`+0xc`).
fn point_at(e: &Eye) -> [f32; 3] {
    [e[3], e[4], e[5]].map(f32::from_bits)
}

/// `265bb0` (`eax` an actor): the actor's references lose their sight of what they hold: each one's track block
/// takes its byte `+0x2a` 0 and its word `+0x28` all ones.
pub fn actor_perception_forget_recent_damage(cx: &mut AiCx, actor: Handle) {
    let mut reference = cx.actor(actor).prop_refs();
    while reference != NONE {
        let (next, track) = {
            let r = l2::prop_ref(cx.ai, reference);
            (r.next(), r.track())
        };
        if track != NONE {
            let t = l2::track_mut(cx.ai, track);
            t.set_o9a(0);
            t.set_o98(-1);
        }
        reference = next;
    }
}

/// `265cb0` (`ebx` an actor): each of the actor's references that has a track gets its score (`265d30`) at the
/// track block's `+0x3c`.
pub async fn actor_compute_prop_target_weight_all(cx: &mut AiCx<'_>, actor: Handle) {
    let mut reference = cx.actor(actor).prop_refs();
    while reference != NONE {
        let (next, track) = {
            let r = l2::prop_ref(cx.ai, reference);
            (r.next(), r.track())
        };
        if track != NONE {
            let score = super::f265d30_scored(cx, actor, reference).await;
            l2::track_mut(cx.ai, track).set_o_ac(score);
        }
        reference = next;
    }
}

/// The word `index` (sign-extended, `movsx`) names in the table at guest address `base`: the port's copy of the table
/// for an index inside it, else the word retail reads there, which is whatever data lies past the table (or before it).
fn row<const N: usize>(cx: &mut AiCx, table: &[i16; N], base: u32, index: i16) -> i16 {
    if let Some(&v) = usize::try_from(index).ok().and_then(|i| table.get(i)) {
        return v;
    }
    cx.mem_i16(base.wrapping_add((i32::from(index) * 2) as u32))
}

/// `2662f0` (stack 0 an actor): the level (`+0x86`) the actor is held at, once an update. A command script that holds
/// one (its word `+0x84` above zero) sets it to that less one. Otherwise the level it wants is the greatest of the
/// alertness's (`[0x44ae3c]` by `+0x328`, 0 when it has no target and the level is 0 and the table says 1), the clump's
/// (`[0x470fa4]` by its `+0x26`, 1 with none) and 2 when it holds a target (`+0x358` above zero); one under 3 is
/// raised to the scenario squad's level less one, or else to the style's (`[0x470fe0]` by its word `+0x20`) when the
/// actor's level has reached it. A level above 3 is brought down to 3 first (and its counter `+0x88` cleared). A
/// level wanted at or above the held one is set (the counter cleared); one below it lets the held one go only by
/// time: a 3 is let down to 2 and then to 1 and a 2 to 1 once the counter's ticks make 15 seconds. Setting the held
/// level again counts a tick; setting a new one clears the counter, starts the behaviour `1a8220` (7) on an actor
/// going to 3 or more from under 2, and a level of 7 or more sets the byte `+0x8c`.
pub async fn actor_situation_combat_status_update(cx: &mut AiCx<'_>, actor: Handle) {
    let script = cx.actor(actor).command_script();
    if script != NONE {
        let word = l2::command_script(cx.ai, script).o84();
        if word > 0 {
            return set_level(cx, actor, word.wrapping_sub(1), true).await;
        }
    }
    let (alert, clump, held_target, no_object, level) = {
        let a = cx.actor(actor);
        (a.o328(), a.clump(), a.o358() as i16 > 0, a.o26c() == NONE, a.level2())
    };
    let mut wanted = row(cx, &LEVELS, 0x0044_ae3c, alert);
    let by_clump = if clump == NONE {
        1
    } else {
        let class = l2::clump(cx.ai, clump).o26();
        row(cx, &CLUMP_LEVELS, 0x0047_0fa4, class)
    };
    if no_object && wanted == 1 && level == 0 {
        wanted = 0;
    }
    let by_target: i16 = if held_target { 2 } else { 0 };
    let most = if by_clump <= by_target { by_target } else { by_clump };
    if wanted <= most {
        wanted = most;
    }
    if wanted >= 3 {
        return set_level(cx, actor, wanted, true).await;
    }
    if level > 3 {
        let a = cx.actor_mut(actor);
        a.set_level2(3);
        a.set_o88(0);
    }
    let level = cx.actor(actor).level2();
    let mut raised = false;
    let squad = cx.actor(actor).squad();
    if squad != NONE {
        let scenario = l2::squad(cx.ai, squad).scenario_squad();
        if scenario != -1 {
            let held = cx.tags.squad_level(scenario);
            if i32::from(wanted) < i32::from(held) - 1 {
                wanted = held.wrapping_sub(1);
                raised = true;
            }
        }
    }
    if !raised {
        if let Some(style) = orders::style_of(cx, actor) {
            let by_style = row(cx, &STYLE_LEVELS, 0x0047_0fe0, style.word_20);
            if level >= by_style && wanted < by_style {
                wanted = by_style;
            }
        }
    }
    if wanted >= level {
        return set_level(cx, actor, wanted, true).await;
    }
    // Lower than the held level: it falls only as the counter's seconds say.
    let dt = cx.tick.dt;
    let seconds = f32::from(cx.actor(actor).o88() as i16) * dt;
    let mut next = level;
    match level {
        2 => {
            if seconds >= FIFTEEN {
                next = 1;
            }
        }
        3
            if seconds >= 0.0 => {
                next = if seconds >= FIFTEEN { 1 } else { 2 };
            }
        _ => {}
    }
    set_level(cx, actor, next, false).await
}

/// `2662f0` from `266343` (`reset`) or `266349`: the actor takes the level `wanted`.
async fn set_level(cx: &mut AiCx<'_>, actor: Handle, wanted: i16, reset: bool) {
    if reset {
        cx.actor_mut(actor).set_o88(0);
    }
    let level = cx.actor(actor).level2();
    if level == wanted {
        let a = cx.actor_mut(actor);
        let n = a.o88().wrapping_add(1);
        a.set_o88(n);
    } else {
        if wanted >= 3 && level < 2 {
            crate::behaviour::table::behavior_stimulus_register(cx, actor, [7, 2, 3, 1, 0x2a, 3]);
        }
        let a = cx.actor_mut(actor);
        a.set_o88(0);
        a.set_level2(wanted);
    }
    if cx.actor(actor).level2() >= 7 {
        cx.actor_mut(actor).set_o8c(1);
    }
}

/// `266540` (stack 0 an actor): the actor tells its unit (`1fb7e0`, `0xb7`) of the prop it targets, once. It needs a
/// target reference (`+0x338`), a unit, a level (the byte `+0x324`) of 2 or more, a prop that is hostile (`+0x23`)
/// and not yet told (`+0x35`) with its float `+0x2c` at 2 or more, a track below state 9 that was last seen (`+0x14`)
/// more than eight ticks' seconds ago, and the unit's measure `20e190` above zero; the prop is then marked told.
/// A target with no track stops by name (retail reads through a null).
pub async fn actor_target_update(cx: &mut AiCx<'_>, actor: Handle) {
    let (target, unit, level) = {
        let a = cx.actor(actor);
        (a.o338(), a.unit(), a.o324() as i8)
    };
    if target == NONE || unit == NONE || level < 2 {
        return;
    }
    let (prop, object) = {
        let r = l2::prop_ref(cx.ai, target);
        (r.prop(), r.object())
    };
    let (told, hostile, o2c) = {
        let p = l2::prop(cx.ai, prop);
        (p.o35(), p.o23(), p.o2c())
    };
    if told != 0 || hostile == 0 || !(o2c >= TWO) {
        return;
    }
    let track = perception::f25d740(cx, target).unwrap_or_else(|| {
        // `2665dc`: `25d740` answers a null block for a reference with no track, and the reads
        // through it are zero.
        crate::gap!(NONE, "266540: a target reference with no track reads its block through a null", 0x2665dcu32)
    });
    let block = l2::track_block_or_null(cx.ai, track);
    let (state, seen) = (rd16(block, 0) as i16, rd32(block, 0x14));
    if seen == NONE || state >= 9 {
        return;
    }
    let since = (cx.tick.tick.wrapping_sub(seen)) as i32 as f32;
    if !(since > cx.tick.dt * EIGHT) {
        return;
    }
    if !(x::ai::dialogue_player_weighting(cx, unit).await > 0.0) {
        return;
    }
    x::ai::actor_say(cx, 0xb7, actor, None, object, NONE).await;
    l2::prop_mut(cx.ai, prop).set_o35(1);
}

#[cfg(test)]
mod tests;
