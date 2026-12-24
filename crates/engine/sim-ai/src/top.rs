//! The top of the AI, first half (lane 6 of docs/engine/sim-ai/ai-boundary.md, `1c79c0` to
//! `1c9f30`): the functions of the frame's code that `store`, `update`, `notices`, `friendly` and
//! `lifecycle` do not hold.
//!
//! | Group | Functions |
//! |---|---|
//! | The sight cache | `1c79c0` (dispose), `1c7f80` (its two function words) |
//! | Maps | `1c7bb0` (the structure bsp changed: each squad is kept or let go, its actors handed over), `1c7f60` (the flocks' tick), `1c9f30` (an object is deleted) |
//! | Players | `1c7e70` (a player's unit tells its actors), `1c7fe0` (the player slots are emptied), `1c8390` (an object is forgotten) |
//! | Damage | `1c8440` (the actor's damage scale) |
//! | The sweep of retired actors | `1c8700` (the list), `1c86d0` (its order), `1c88c0` (one step), `1c84a0` (one squad's, or every, actor), `1c8560` (the swarms that are left) |
//! | Sight | `1c8df0` (a line between two points, and the width of it) |
//! | Notices | `1c9830` (a pair of teams' props), `1c9b50` (the clusters actors stand in), `1c9c00` (a unit and its carrier tell each other's actors), `1c9e10` (an object's actor) |
//! | Numbers | `1c9e50` (a float of the globals tag), `1c9ee0` (a per-second fraction as a per-tick one) |
//!
//! The numbers retail fixes are [`Limits`] values (docs/engine/sim-rewrite.md, section 1
//! "Headroom"): the list `1c8700` makes holds `tidy_items` (retail 256) elements.

use sim_world::{Handle, Pool};

use crate::actors::{ActorIter, actor_iterator_next};
use crate::cx::AiCx;
use crate::limits::Limits;
use crate::entry::{Args, Entry, Port, Reg, Ret, RetKind, Sig};
use crate::foreign;
use crate::fp;
use crate::records::{AiGlobals, SightCache, Track};
use crate::x;

const NONE: u32 = u32::MAX;

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[
    (0x1c79c0, "top::ai_dispose"),
    (0x1c7bb0, "top::ai_initialize_for_new_structure_bsp"),
    (0x1c7e70, "top::ai_handle_player_bsp_teleport"),
    (0x1c7f60, "top::ai_dispose_from_old_structure_bsp"),
    (0x1c7f80, "top::ai_initialize_for_saved_game"),
    (0x1c7fe0, "top::ai_players_reset"),
    (0x1c8390, "top::ai_player_state_handle_deleted_object"),
    (0x1c8440, "top::ai_adjust_damage"),
    (0x1c84a0, "top::ai_erase"),
    (0x1c8560, "top::ai_release_inactive_swarms"),
    (0x1c86d0, "top::compare_releasable_inactive_squads"),
    (0x1c8700, "top::ai_find_inactive_squads"),
    (0x1c88c0, "top::ai_release_inactive_squads"),
    (0x1c8df0, "top::ai_test_line_of_sight"),
    (0x1c9830, "top::ai_handle_allegiance_status_changed"),
    (0x1c9b50, "top::ai_get_active_clusters"),
    (0x1c9c00, "top::ai_handle_bump"),
    (0x1c9e10, "top::ai_handle_stun"),
    (0x1c9e50, "top::ai_danger_level"),
    (0x1c9ee0, "top::ai_chance_this_tick"),
    (0x1c9f30, "top::ai_handle_deleted_object"),
];

/// Functions of this module called from outside the AI: the two that walk the player slots for the
/// players' lifted functions (`14b5ea`, `14b612`) and the lifted object deletion (`1c9f30`, at `1ca11f`), so the slots past the
/// guest's two are emptied and forget a deleted object as the guest's are. The other hooks are another lane's.
pub const ENTRIES: &[Entry] = &[
    Entry::new(0x1c7fe0, Sig::new(&[], 0, RetKind::None), thunk_ai_players_reset).replaces_guest().reads_no_tags().reads_no_game(),
    Entry::new(0x1c8390, Sig::new(&[Reg::Edi], 0, RetKind::None), thunk_ai_player_state_handle_deleted_object).replaces_guest().reads_no_tags().reads_no_game(),
];

type Fut<'a> = std::pin::Pin<Box<dyn std::future::Future<Output = Ret> + Send + 'a>>;

/// `1c7fe0`.
fn thunk_ai_players_reset<'a>(cx: &'a mut AiCx<'_>, _: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        ai_players_reset(cx);
        Ret::none()
    })
}

/// `1c8390`.
fn thunk_ai_player_state_handle_deleted_object<'a>(cx: &'a mut AiCx<'_>, args: &'a Args) -> Fut<'a> {
    Box::pin(async move {
        ai_player_state_handle_deleted_object(cx, args.edi());
        Ret::none()
    })
}

/// `data_next_index` (`16bc00`) over a pool: the first live slot at or after `from`, below the
/// array's high water mark; none for a negative `from` too.
fn next_used<T>(pool: &Pool<T>, from: i32) -> Option<u16> {
    let high = pool.high_water() as i32;
    if from < 0 || from >= high {
        return None;
    }
    (from..high).find(|&i| pool.handle_at(i as u16).is_some()).map(|i| i as u16)
}

fn enabled(cx: &AiCx) -> bool {
    cx.ai.globals.enabled() != 0
}

/// `1c79c0`: the sight cache is disposed: retail frees its block through the block's own free function and
/// clears `[0x557c6c]`; here the cache is the store's, and is emptied.
pub fn ai_dispose(cx: &mut AiCx) {
    cx.ai.sight_cache = SightCache::default();
}

/// `1c7bb0`: the structure bsp changed (`[0x4686c4]`). Each squad is asked whether it stays (`204390`): one
/// that does is marked with the bsp and its actors are reset for the new place (`1e1500`), those that
/// cannot be are taken out of the squad (`203ed0`) and put on the detached list at the globals' `+0x14`
/// (stamped with the tick and told, `1e22d0`); one that does not is marked with none. A squad whose flag
/// bit 7 is set has it cleared again (`203cc0`). Then each detached actor whose object is still there
/// (`1e13f0`) and that can be reset, and whose old squad is marked with this bsp, goes back into that
/// squad (`203fb0`, `203d70`); each one still active is made inactive, with the tick. The flocks are
/// made for the bsp (`295e60`, `210280`, `292f10`). Retail's other branch of the first walk (a squad
/// of none, through `[globals + 0x14]`) is never taken: the index is never none.
pub async fn ai_initialize_for_new_structure_bsp(cx: &mut AiCx<'_>) {
    if !enabled(cx) {
        return;
    }
    let bsp = cx.ai.word_4686c4;
    let mut index: i32 = -1;
    loop {
        if !enabled(cx) {
            break;
        }
        let Some(i) = next_used(&cx.ai.squads, index + 1) else { break };
        index = i32::from(i);
        let squad = u32::from(i);
        let kept = x::ai::squad_runtime_within_structure_bsp(cx, squad).await;
        if !kept {
            crate::slot_mut!(cx.ai, squads, squad).set_o7e(-1);
        } else {
            crate::slot_mut!(cx.ai, squads, squad).set_o7e(bsp);
            if enabled(cx) {
                let mut actor = crate::slot!(cx.ai, squads, squad).first_actor();
                'actors: loop {
                    if !enabled(cx) || actor == NONE {
                        break;
                    }
                    let a = Handle::from_raw(actor);
                    let next = cx.actor(a).next_in_squad();
                    if !crate::actors::actor_switch_bsp(cx, a).await {
                        let squad_word = cx.actor(a).squad();
                        cx.actor_mut(a).set_squad_kept(squad_word);
                        x::ai::squad_detach_actor(cx, a, 0u32).await;
                        if !enabled(cx) {
                            break 'actors;
                        }
                        let head = cx.ai.globals.o14();
                        let tick = cx.tick.tick;
                        let now = cx.actor_mut(a);
                        now.set_next_in_squad(head);
                        now.set_oa(1);
                        now.set_detached_at(tick);
                        cx.ai.globals.set_o14(actor);
                        crate::actors::actor_flush_position_indices(cx, false, a).await;
                    }
                    actor = next;
                }
            }
        }
        let flags = crate::slot!(cx.ai, squads, squad).o2();
        if flags & 0x80 != 0 {
            crate::slot_mut!(cx.ai, squads, squad).set_o28(0);
            x::ai::squad_deactivate(cx, squad).await;
        }
    }
    let mut cursor = cx.ai.globals.o14();
    while cursor != NONE {
        let a = Handle::from_raw(cursor);
        let (next, kept) = {
            let actor = cx.actor(a);
            (actor.next_in_squad(), actor.squad_kept())
        };
        if crate::actors::actor_runtime_within_structure_bsp(cx, a).await && crate::actors::actor_switch_bsp(cx, a).await && kept != NONE {
            if crate::slot!(cx.ai, squads, kept).o7e() == bsp {
                x::ai::squadless_detach_actor(cx, a).await;
                x::ai::squad_attach_actor(cx, a, u32::from(kept as u16), 1).await;
            }
        }
        let tick = cx.tick.tick;
        if cx.actor(a).active() != 0 {
            let actor = cx.actor_mut(a);
            actor.set_active(0);
            actor.set_inactive_since(tick);
            let n = cx.ai.globals.active_actors();
            cx.ai.globals.set_active_actors(n.wrapping_sub(1));
        }
        cursor = next;
    }
    x::ai::environment_objects_fix_runtime_references(cx, i32::from(bsp)).await;
    x::ai::ai_refresh_reference_frames(cx).await;
    x::ai::flocks_initialize_for_new_structure_bsp(cx).await;
}

/// `1c7e70` (`eax` a player, `edi` the structure bsp word): when the player's unit sits in a seat and its
/// root object is a biped or a vehicle, every object the root carries (`d0620`, `d0690`) whose actor
/// was not placed in this bsp (the actor's word `+0x3e`) is given the biped action `0x1e` (`e68c0`).
pub async fn ai_handle_player_bsp_teleport(cx: &mut AiCx<'_>, player: u32, bsp: i16) {
    let unit = cx.player(player).unit();
    if unit == NONE {
        return;
    }
    if cx.obj(unit).field(foreign::OBJECT_1FC) == -1 {
        return;
    }
    let root = x::obj::object_get_ultimate_parent(cx, Handle::from_raw(unit)).await;
    if root == NONE {
        return;
    }
    // `shl ebx, cl` takes the count modulo 32.
    if (1u32 << (cx.obj(root).field(foreign::OBJECT_AA) & 31)) & 3 == 0 {
        return;
    }
    let mut walk = x::unit::fd0620(cx, root).await;
    if !x::unit::fd0690(cx, &mut walk).await {
        return;
    }
    loop {
        let object = walk[4];
        let actor = cx.obj(object).field(foreign::BODY_12C_WORD);
        if actor != NONE && cx.actor(Handle::from_raw(actor)).o3e() != bsp {
            x::unit::unit_action_submit(cx, 0x1e, object).await;
        }
        if !x::unit::fd0690(cx, &mut walk).await {
            break;
        }
    }
}

/// `1c7f60`: the flocks' tick (`292f60`) when the AI is enabled.
pub async fn ai_dispose_from_old_structure_bsp(cx: &mut AiCx<'_>) {
    if enabled(cx) {
        x::ai::flocks_dispose_from_old_structure_bsp(cx).await;
    }
}

/// `1c7f80` (a stack word nobody reads): the sight cache's hash (`25dd20`) and compare (`25dd30`) function
/// words are set.
pub fn ai_initialize_for_saved_game(cx: &mut AiCx, _unused: u32) {
    cx.ai.sight_cache.set_hash(0x25dd20);
    cx.ai.sight_cache.set_compare(0x25dd30);
}

/// `1c7fe0`: every player slot holds no player, no near object and no timer. Retail empties its block's two
/// (`mov ecx, 2`); here every slot of the store.
pub fn ai_players_reset(cx: &mut AiCx) {
    for i in 0..cx.ai.player_slot_count() {
        let mut s = cx.ai.player_slot(i);
        s.set_player(NONE);
        s.set_near_object(NONE);
        s.set_near_timer(0);
        cx.ai.set_player_slot(i, &s);
    }
}

/// `1c8390` (`edi` an object): each player slot whose near object is this one forgets it. Retail looks at
/// its block's two (`mov ecx, 2`); here every slot of the store.
pub fn ai_player_state_handle_deleted_object(cx: &mut AiCx, object: u32) {
    for i in 0..cx.ai.player_slot_count() {
        let mut s = cx.ai.player_slot(i);
        if s.near_object() == object {
            s.set_near_object(NONE);
            s.set_near_word(-1);
            s.set_near_timer(0);
            cx.ai.set_player_slot(i, &s);
        }
    }
}

/// `1c8440` (`AI_DAMAGE_MODIFIER`; `ecx` an actor, `edx` a pointer to the damage, stack 0 a pointer to the
/// damage's record, whose byte `+4` is `flags`): a damage that has bit 3 and an actor whose scale (`+0x7c0`)
/// is above zero is multiplied by the scale. Whether it was.
pub fn ai_adjust_damage(cx: &mut AiCx, actor: u32, amount: &mut f32, flags: u8) -> bool {
    if actor == NONE {
        return false;
    }
    if flags & 8 == 0 {
        return false;
    }
    // `[0x45dbd8]` is 0.0; `comiss; jbe` takes an unordered pair.
    let scale = cx.actor(Handle::from_raw(actor)).o7c0();
    if !(scale > 0.0) {
        return false;
    }
    *amount *= scale;
    true
}

/// `1c84a0` (`eax` a squad or none, stack 0 a flag): each actor of the squad, or every actor for none, is
/// let go (`1e2990`, with the flag). The squad's actors are walked from `204d30`'s first and each one's
/// next is read before the call.
pub async fn ai_erase(cx: &mut AiCx<'_>, squad: u32, flag: u32) {
    if !enabled(cx) {
        return;
    }
    if squad != NONE {
        let mut actor = x::ai::squad_actor_iterator_new(cx, squad).await;
        while enabled(cx) && actor != NONE {
            let next = cx.actor(Handle::from_raw(actor)).next_in_squad();
            x::ai::actor_erase(cx, actor, flag).await;
            actor = next;
        }
    } else {
        let mut it = ActorIter::new(false);
        while let Some(h) = actor_iterator_next(cx, &mut it) {
            x::ai::actor_erase(cx, h.raw(), flag).await;
        }
    }
}

/// `1c8560` (stack 3 a pointer to a byte, written 0: nothing is left): every swarm whose actor is inactive
/// and stamped, and every swarm that has no actor, is counted (its objects, `+0x14`) and let go: a swarm with no
/// actor is freed (`28e200`); an actor's swarm has the actor's weapon upkeep run (`1e2a90`), then its unit
/// deleted and freed (`b83b0`, `b8460`, with 1) or, with no unit, the actor's other swarm freed. Returns the
/// count.
pub async fn ai_release_inactive_swarms(cx: &mut AiCx<'_>) -> i32 {
    let mut sum: i32 = 0;
    let mut index: i32 = -1;
    loop {
        if !enabled(cx) {
            break;
        }
        let Some(i) = next_used(&cx.ai.swarms, index + 1) else { break };
        index = i32::from(i);
        let swarm = cx.ai.swarms.handle_at(i).expect("live");
        let (actor, objects) = {
            let s = cx.ai.swarms.get(swarm).expect("live");
            (s.actor(), s.objects())
        };
        if actor != NONE {
            let a = cx.actor(Handle::from_raw(actor));
            if a.active() != 0 || a.inactive_since() == NONE {
                continue;
            }
        }
        sum = sum.wrapping_add(i32::from(objects));
        if actor == NONE {
            crate::swarms::swarm_delete(cx, swarm).await;
            continue;
        }
        let (other, unit) = {
            let a = cx.actor(Handle::from_raw(actor));
            (a.other(), a.unit())
        };
        crate::actors::actor_died(cx, Handle::from_raw(actor)).await;
        if unit != NONE {
            x::obj::object_pre_delete_recursive(cx, unit, 1).await;
            x::obj::object_delete_recursive(cx, unit, 1).await;
        } else if other != NONE {
            crate::swarms::swarm_delete(cx, Handle::from_raw(other)).await;
        }
    }
    sum
}

/// One element of the list `1c8700` makes: 12 bytes in retail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TidyItem {
    /// `+0`: 1 for an actor, 0 for a squad.
    pub kind: u8,
    /// `+4`: the actor's handle, or the squad's index.
    pub handle: u32,
    /// `+8`: when the actor went inactive, or the squad's key (`+0x78`).
    pub key: i32,
}

/// The list `1c8700` makes (`+0` the count, `+2` the cursor `1c88c0` steps, the elements from `+4`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TidyList {
    pub cursor: i16,
    pub items: Vec<TidyItem>,
}

/// `1c86d0` (stack 0 and 1 two elements): whether `a` sorts after `b`: the element with the greater key is
/// first, and of equal keys the one with the lesser kind byte is after.
pub fn compare_releasable_inactive_squads(a: &TidyItem, b: &TidyItem) -> bool {
    if b.key < a.key {
        true
    } else if b.key > a.key {
        false
    } else {
        a.kind < b.kind
    }
}

/// `1c8700` (stack 1 a pointer to the list, written): the list of what the sweep has to let go of, in order: the
/// detached actors (from the globals' `+0x14`, along `next_in_squad`) that are inactive and stamped, then the
/// squads (by slot) whose flag bit 7 is clear, that hold actors and have a key, up to `limits.tidy_items`
/// elements; the engine's quicksort (`13da70`, with `1c86d0`) puts them in order.
pub fn ai_find_inactive_squads(cx: &mut AiCx, limits: &Limits) -> TidyList {
    let mut list = TidyList::default();
    let full = |list: &TidyList| list.items.len() >= limits.tidy_items;
    if enabled(cx) {
        let mut cursor = cx.ai.globals.o14();
        while enabled(cx) && cursor != NONE {
            let (next, active, since) = {
                let a = cx.actor(Handle::from_raw(cursor));
                (a.next_in_squad(), a.active(), a.inactive_since())
            };
            let this = cursor;
            if full(&list) {
                break;
            }
            cursor = next;
            if active != 0 || since == NONE {
                continue;
            }
            list.items.push(TidyItem { kind: 1, handle: this, key: since as i32 });
        }
        let mut index: i32 = -1;
        while enabled(cx) {
            let Some(i) = next_used(&cx.ai.squads, index + 1) else { break };
            index = i32::from(i);
            if full(&list) {
                break;
            }
            let s = crate::slot!(cx.ai, squads, u32::from(i));
            if s.o2() & 0x80 != 0 || s.o0a() <= 0 || s.o78() == NONE {
                continue;
            }
            list.items.push(TidyItem { kind: 0, handle: u32::from(i), key: s.o78() as i32 });
        }
    }
    x::math::qsort_elements(&mut list.items, &|a, b| compare_releasable_inactive_squads(&a, &b));
    list
}

/// `1c88c0` (stack 1 the list, stack 3 a pointer to a byte, written: whether there are more; `eax` the result):
/// one step of the sweep: the element at the cursor is let go (an actor, `1e2990` with 1, and the result 1; a squad,
/// `1c84a0` with 1, and the result its actor count, read first) and the cursor moves on. Returns the result and
/// whether the cursor is still below the count.
pub async fn ai_release_inactive_squads(cx: &mut AiCx<'_>, list: &mut TidyList) -> (i32, bool) {
    let mut result = 0;
    if (list.cursor as usize) < list.items.len() || (list.cursor < 0 && !list.items.is_empty()) {
        let at = match usize::try_from(list.cursor) {
            Ok(at) => at,
            Err(_) => panic!("sim-ai: the sweep's cursor {} is below the list (retail reads before it)", list.cursor),
        };
        let item = list.items[at];
        if item.kind != 0 {
            result = 1;
            x::ai::actor_erase(cx, item.handle, 1).await;
        } else {
            let squad = item.handle;
            result = i32::from(crate::slot!(cx.ai, squads, squad).o0a());
            ai_erase(cx, squad, 1).await;
        }
        list.cursor += 1;
    }
    (result, i32::from(list.cursor) < list.items.len() as i32)
}

/// What `1c8df0` answers: the code, and the value of its out word when the caller gave one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sight {
    /// 0: nothing is in the way; 1: only the sides of the line are; 2, 3: the line is blocked near and mid-way;
    /// 4: the line is blocked, or the clusters do not see each other.
    pub code: u32,
    /// The out word: none (all ones) or the object in the way, when the caller has one.
    pub hit: Option<u32>,
}

/// `[0x45dbc0]`.
const ONE: f32 = 1.0;
/// `[0x45dc10]`.
const FOUR: f32 = 4.0;
/// `[0x45dc20]`: the half-width of the line a mode 1 test makes.
const WIDTH: f32 = 0.25;
/// `[0x45dc68]`: how far from `a` the mode 2 test's points lie.
const REACH: f32 = 0.1;
/// The test flags `1c8df0` starts from (level and objects), with `0x10000000` added when its fourth flag is set.
const SIGHT_FLAGS: u32 = 0x0580_8c2f;

/// The tail of `1c8df0` (`1c921a`): a code of 1 or more, with no fourth flag, and the length of `a - b` times what
/// is left of the line (`1 - fraction`) under 4.0, give the out word the object in the way.
fn sight_tail(code: u32, fraction: f32, object: u32, a: [f32; 3], b: [f32; 3], no_out: bool, hit: &mut Option<u32>) -> Sight {
    if hit.is_some() && !no_out && (code as i16) >= 1 {
        let x = fp::x87();
        let length = sight_length(&x, a, b);
        let left = x.sub(fp::ld(&x, ONE), fp::ld(&x, fraction));
        let product = x.mul(length, left);
        if fp::above(&x, fp::ld(&x, FOUR), product) {
            *hit = Some(object);
        }
    }
    Sight { code, hit: *hit }
}

/// `|a - b|` on the x87 as `1c918f` makes it: `dx`, `dy`, `dz` as `fld`/`fsub`, then `dz*dz + dy*dy + dx*dx`
/// (z first), `fsqrt`.
fn sight_length(x: &fp::X87, a: [f32; 3], b: [f32; 3]) -> fp::St {
    let dx = x.sub(fp::ld(x, a[0]), fp::ld(x, b[0]));
    let dy = x.sub(fp::ld(x, a[1]), fp::ld(x, b[1]));
    let dz = x.sub(fp::ld(x, a[2]), fp::ld(x, b[2]));
    let zz = x.mul(dz, dz);
    let yy = x.mul(dy, dy);
    let sum = x.add(zz, yy);
    let xx = x.mul(dx, dx);
    x.sqrt(x.add(sum, xx))
}

/// `1c8df0` (`esi` the point `a`, stack 0 the point `b`, `ebx` an object to pass through, `cx` and `dx` two clusters, stack 1
/// `mode`, stack 2 to 4 three flags, stack 5 a pointer to the out word, or none: `wants_hit`): how well
/// the line from `b` to `a` is seen. With both clusters set and the matrix of the structure bsp (`11c010`) not
/// having the pair, the answer is 4 at once. Otherwise the line is tested (`1697c0`, from `b` along `a - b`) with the flags
/// `0x05808c2f`, plus `0x10000000` for the fourth flag, `0x08000000` for the second, less bit 5 for the third.
/// With `mode` 0 a clear line is 0. With another mode a perpendicular (`b.y - a.y`, `a.x - b.x`, 0, normalised,
/// the forward vector when it has no length) gives side lines, with `0x10000000` added to the flags: mode 1 tests
/// from `b` plus and minus a quarter of it to `a` (a clear line then answers 1 when either side is blocked, a blocked
/// one answers 1 when either is clear); any other mode, for a clear line, tests from `a` plus and minus a tenth of
/// it, and a tenth below `a` (the down vector), to `b`, and answers 1 when any is blocked. What is left (a blocked line,
/// or a clear one with no side blocked) answers 0 for a clear line and, for a blocked one, by its length `len`
/// and the fraction `f` it was blocked at: 4 when `len < 1`, 2 when `len * f < 1`, 4 with the fourth flag, 3 when
/// `len * (1 - f) < 4`, else 4. The out word is the object in the way when the fourth flag is clear, the code 1 or more and
/// `len * (1 - f) < 4`.
#[allow(clippy::too_many_arguments)]
pub async fn ai_test_line_of_sight(
    cx: &mut AiCx<'_>,
    a: [f32; 3],
    b: [f32; 3],
    pass: u32,
    clusters: (i16, i16),
    mode: i16,
    flag_2: bool,
    flag_3: bool,
    flag_4: bool,
    wants_hit: bool,
) -> Sight {
    let (cluster_cx, cluster_dx) = clusters;
    let mut hit = wants_hit.then_some(NONE);
    let mut object = NONE;
    let mut fraction = 0.0f32;
    if cluster_dx != -1 && cluster_cx != -1 && !x::coll::scenario_test_pvs(cx, cluster_cx, cluster_dx).await {
        return sight_tail(4, 0.0, NONE, a, b, flag_4, &mut hit);
    }
    let mut flags = SIGHT_FLAGS + if flag_4 { 0x1000_0000 } else { 0 };
    if flag_2 {
        flags |= 0x0800_0000;
    }
    if flag_3 {
        flags &= !0x20;
    }
    let to_a = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let first = x::coll::f1697c0_hit(cx, flags, b, to_a, pass).await;
    let clear = first.is_none();
    if let Some(h) = first {
        fraction = h.fraction;
        object = h.object;
    }
    if mode != 0 {
        let mut d = [b[1] - a[1], a[0] - b[0], 0.0];
        if fp::normalise3(&mut d) == 0.0 {
            d = fp::FORWARD;
        }
        flags |= 0x1000_0000;
        if mode == 1 {
            let off = [d[0] * WIDTH, d[1] * WIDTH, d[2] * WIDTH];
            let plus = [off[0] + b[0], off[1] + b[1], b[2] + off[2]];
            let minus = [b[0] - off[0], b[1] - off[1], b[2] - off[2]];
            if clear {
                for start in [plus, minus] {
                    if let Some(h) = x::coll::collision_test_line(cx, start, a, flags, pass).await {
                        return sight_tail(1, h.fraction, h.object, a, b, flag_4, &mut hit);
                    }
                }
                return sight_tail(0, fraction, object, a, b, flag_4, &mut hit);
            }
            for start in [plus, minus] {
                if x::coll::collision_test_line(cx, start, a, flags, pass).await.is_none() {
                    return sight_tail(1, fraction, object, a, b, flag_4, &mut hit);
                }
            }
        } else if clear {
            let off = [d[0] * REACH, d[1] * REACH, d[2] * REACH];
            let plus = [off[0] + a[0], a[1] + off[1], a[2] + off[2]];
            let minus = [a[0] - off[0], a[1] - off[1], a[2] - off[2]];
            let below = [fp::DOWN[0] * REACH + a[0], fp::DOWN[1] * REACH + a[1], fp::DOWN[2] * REACH + a[2]];
            for start in [plus, minus, below] {
                if let Some(h) = x::coll::collision_test_line(cx, start, b, flags, pass).await {
                    return sight_tail(1, h.fraction, h.object, a, b, flag_4, &mut hit);
                }
            }
            return sight_tail(0, fraction, object, a, b, flag_4, &mut hit);
        }
    } else if clear {
        return sight_tail(0, fraction, object, a, b, flag_4, &mut hit);
    }
    if clear {
        return sight_tail(0, fraction, object, a, b, flag_4, &mut hit);
    }
    let x = fp::x87();
    let length = sight_length(&x, a, b);
    let length32 = f32::from_bits(x.store32(length));
    let code = if fp::above(&x, fp::ld(&x, ONE), length) {
        4
    } else if ONE > length32 * fraction {
        2
    } else if flag_4 {
        4
    } else if FOUR > (ONE - fraction) * length32 {
        3
    } else {
        4
    };
    sight_tail(code, fraction, object, a, b, flag_4, &mut hit)
}

/// `1c9830` (stack 0 and 1 two team words, stack 2 `noticed`, stack 3 `quiet`): for each clump whose team is one of the two,
/// every prop of it whose team is the other (if that is not none) is marked: its `+0x24` set unless `quiet`, its `+0x23`
/// (hostile) set to `noticed`, its `+0x3c` set, and, with neither flag, a notice `0xc4` queued for its object
/// (`20ba60`); and when `noticed` is set, each reference to the prop that holds a track has the track's score
/// (`265d30`, for the reference's actor) stored.
pub async fn ai_handle_allegiance_status_changed(cx: &mut AiCx<'_>, first: i16, second: i16, noticed: u8, quiet: bool) {
    if !enabled(cx) {
        return;
    }
    let mut index: i32 = -1;
    loop {
        if !enabled(cx) {
            break;
        }
        let Some(i) = next_used(&cx.ai.clumps, index + 1) else { break };
        index = i32::from(i);
        let clump = cx.ai.clumps.handle_at(i).expect("live");
        let (team, head) = {
            let c = cx.ai.clumps.get(clump).expect("live");
            (c.team(), c.first_prop())
        };
        let other = if team == first {
            second
        } else if team == second {
            first
        } else {
            continue;
        };
        if other == -1 {
            continue;
        }
        let mut prop = head;
        while prop != NONE {
            let this = prop;
            let (next, team, object) = {
                let p = crate::slot!(cx.ai, props, this);
                (p.next(), p.team(), p.object())
            };
            prop = next;
            if team != other {
                continue;
            }
            {
                let p = crate::slot_mut!(cx.ai, props, this);
                if !quiet {
                    p.set_o24(1);
                }
                p.set_o23(noticed);
                p.set_o3c(1);
            }
            if noticed == 0 && !quiet {
                x::ai::ai_dialogue_event(cx, 0xc4u32, object, NONE, NONE, NONE, None).await;
            }
            let mut reference = crate::slot!(cx.ai, props, this).first_ref();
            while reference != NONE {
                let this_ref = reference;
                let (track, actor, next_ref) = {
                    let r = crate::slot!(cx.ai, prop_refs, this_ref);
                    (r.track(), r.actor(), r.next_of_prop())
                };
                reference = next_ref;
                if track == NONE {
                    continue;
                }
                if crate::slot!(cx.ai, props, this).o23() == 0 {
                    continue;
                }
                let score = x::ai::actor_compute_prop_target_weight(cx, Handle::from_raw(actor), Handle::from_raw(this_ref)).await;
                crate::slot_mut!(cx.ai, tracks, track).set_o_ac(score);
            }
        }
    }
}

/// `1c9b50` (`ebx` the set, written; stack 0 the number of bits): the set is cleared (`(bits + 31) >> 5` words) and the bit of
/// each active actor's cluster word (`+0x254`) is set when it is below the number of bits. Always true.
pub fn ai_get_active_clusters(cx: &mut AiCx, bits: i16, set: &mut [u32]) -> bool {
    let words = match usize::try_from((i32::from(bits) + 0x1f) >> 5) {
        Ok(w) => w,
        Err(_) => panic!("sim-ai: cluster set of {bits} bits (retail clears four gigabytes)"),
    };
    match set.get_mut(..words) {
        Some(head) => head.fill(0),
        None => panic!("sim-ai: cluster set of {bits} bits does not fit the caller's {} words", set.len()),
    }
    if enabled(cx) {
        let mut it = ActorIter::new(true);
        while let Some(h) = actor_iterator_next(cx, &mut it) {
            let c = cx.actor(h).o254();
            if c >= 0 && c < bits {
                set[(c >> 5) as usize] |= 1 << (c & 31);
            }
        }
    }
    true
}

/// `1c9c00` (`eax` an object, `edi` another): when the first is a biped or a vehicle (`badc0`, 3), the one that carries
/// it (a vehicle's carrier, else itself) and the other tell each other's actors of themselves (`1fc210`): the other's
/// actor learns of the carrier, then the carrier's actor (read after) of the other.
pub async fn ai_handle_bump(cx: &mut AiCx<'_>, object: u32, other: u32) {
    if !enabled(cx) || object == NONE {
        return;
    }
    if !x::obj::object_try_and_get_and_verify_type(cx, Handle::from_raw(object), 3u32).await {
        return;
    }
    let carrier = match cx.obj(object).field(foreign::VEHICLE_CARRIER) {
        NONE => object,
        c => c,
    };
    let other_actor = cx.obj(other).field(foreign::BODY_12C_WORD);
    if other_actor != NONE {
        x::ai::actor_handle_bump(cx, carrier, other_actor).await;
    }
    let carrier_actor = cx.obj(carrier).field(foreign::BODY_12C_WORD);
    if carrier_actor != NONE {
        x::ai::actor_handle_bump(cx, other, carrier_actor).await;
    }
}

/// `1c9e10` (`eax` an object, `edi` a pointer to a direction of three floats, `xmm0` an amount): when the AI is enabled
/// and the object has an actor (`+0x12c`), that actor's stun (`1e28b0`, `actor_helpers::actor_handle_stun_at`) with the
/// same `edi` and `xmm0`. Retail jumps there, so the direction is read only if the stun gets that far: nothing is read
/// when the AI is off or the object has no actor, whatever `edi` holds.
pub fn ai_handle_stun(cx: &mut AiCx, object: u32, direction_at: u32, amount: f32) {
    if !enabled(cx) {
        return;
    }
    let actor = cx.obj(object).field(foreign::BODY_12C_WORD);
    if actor != NONE {
        crate::actor_helpers::actor_handle_stun_at(cx, Handle::from_raw(actor), direction_at, amount);
    }
}

/// `1c9e50` (stack 0 an index, `xmm0` the result): one of the first block element's floats in the globals tag
/// (`[0x4e034c]`): index 1 to 8 name them (at [`crate::tags::GLOBALS_FLOAT_OFFSETS`]); any other index, or an
/// empty block, gives 0.0.
pub fn ai_danger_level(cx: &AiCx, index: i16) -> f32 {
    cx.tags.globals_float(index)
}

/// `1c9ee0` (stack 0 a float, the result in `st0`, stored by every caller as an `f32`): `1 - (1 - x)^dt`, with `x` held
/// to 0 to 1 and `dt` the seconds a tick is (`[[0x510c54] + 4]`): the share a per-second fraction takes in one tick.
/// The power is the CRT's `pow` (`372d48`, [`crate::fx::Fx::pow`]): `fld1; fsub x; fld dt; call; fsubr 1.0`.
pub fn ai_chance_this_tick(cx: &AiCx, x: f32) -> f32 {
    // `[0x45dbd8]` is 0.0 and `[0x45dbc0]` is 1.0: `comiss; ja` then `comiss; jbe`, so a NaN passes through.
    let clamped = if 0.0 > x {
        0.0
    } else if x > 1.0 {
        1.0
    } else {
        x
    };
    tick_share(clamped, cx.tick.dt)
}

/// `1c9ee0` from its `fld1` on: `1 - (1 - x)^dt` on the x87 stack, stored as an `f32`.
fn tick_share(clamped: f32, dt: f32) -> f32 {
    let mut s = crate::fx::Fx::new();
    s.fld1();
    s.fsub(clamped);
    s.fld(dt);
    s.pow();
    s.fsubr(1.0);
    s.fstp()
}

/// `1c9f30` helper: every track that follows the object lets go of it (`+0x40` none, bytes `+0x6a` and `+0x69` clear).
fn let_go_of(tracks: &mut Pool<Track>, object: u32) {
    let live: Vec<Handle> = tracks.iter().map(|(h, _)| h).collect();
    for h in live {
        let t = tracks.get_mut(h).expect("live");
        if t.object() == object {
            t.set_object(NONE);
            t.set_o6a(0);
            t.set_o69(0);
        }
    }
}

/// `1c9f30` helper: the object is taken out of the globals' handle list: the last element moves into its place, and the walk
/// goes on past the place (so the moved element is not looked at again, as retail does).
fn take_out_of_list(g: &mut AiGlobals, object: u32) {
    let mut i: i16 = 0;
    while g.list_count() > i {
        let at = i as usize;
        let mut list = g.list();
        if list[at] == object {
            let count = g.list_count() - 1;
            g.set_list_count(count);
            if count > 0 {
                list[at] = list[count as usize];
                g.set_list(list);
            }
        }
        i += 1;
    }
}

/// `1c9f30` (stack 0 an object): an object is being deleted. An object of kind 0, 1 or 12, or with bit 1 of its byte `+0xb2`,
/// is let go of (`26ae30`); a biped or a vehicle then lets go of what its `+0x130` names (`a7bc0`), has its actor reset
/// (`1e1a00`), a vehicle its `+0x3a0` (`201a50`), the tracks forget it, the globals' list drops it and the squads let go (`205320`);
/// any other kind of the three has its state thunk run (`211640`, kind 12 only); each then drops its dialogue entries (`210020`).
/// Kinds 0, 1, 6, 7 and 11 leave the vocalisations (`2103d0`) and the firing sets (`26e370`). Unless it is a kind 5 with bit 1 clear,
/// every actor lets go of it (`1e17d0`) and the swarm spawners do (`290b90`). Last, the player slots forget it (`1c8390`).
pub async fn ai_handle_deleted_object(cx: &mut AiCx<'_>, object: u32) {
    if !enabled(cx) {
        return;
    }
    let (kind, b2) = {
        let body = cx.obj(object);
        (body.field(foreign::OBJECT_AA), body.field(foreign::OBJECT_B2))
    };
    // `shl ebx, cl` takes the count modulo 32; the compares with 12 and 5 are of the sign-extended byte.
    let mask = 1u32 << (kind & 31);
    let kind = i16::from(kind as i8);
    if mask & 0x1003 != 0 || b2 & 2 != 0 {
        x::ai::clump_handle_deleted_object(cx, Handle::from_raw(object)).await;
        if mask & 3 == 0 {
            if kind == 0xc {
                x::obj::ai_handle_creature_delete(cx, object).await;
            }
        } else {
            let word = cx.obj(object).field(foreign::OBJECT_130);
            if word != NONE {
                x::obj::simulation_action_actor_died(cx, word, object).await;
            }
            let actor = cx.obj(object).field(foreign::BODY_12C_WORD);
            if actor != NONE {
                crate::actors::actor_delete(cx, Handle::from_raw(actor), 0).await;
            }
            if cx.obj(object).field(foreign::OBJECT_AA) == 1 {
                let passenger = cx.obj(object).field(foreign::VEHICLE_3A0);
                if passenger != NONE {
                    x::ai::squad_remove_vehicle(cx, passenger, object).await;
                }
            }
            let_go_of(&mut cx.ai.tracks, object);
            take_out_of_list(&mut cx.ai.globals, object);
            x::ai::squads_handle_deleted_unit(cx, object).await;
        }
        x::ai::ai_dialogue_queue_handle_object_deleted(cx, object).await;
    }
    if mask & 0x8c3 != 0 {
        x::ai::ai_reference_frame_handle_deleted_object(cx, object).await;
        crate::firing_positions::sets::dynamic_firing_set_handle_deleted_object(cx, object);
    }
    if !(kind == 5 && cx.obj(object).field(foreign::OBJECT_B2) & 2 == 0) {
        let mut it = ActorIter::new(false);
        while let Some(h) = actor_iterator_next(cx, &mut it) {
            x::ai::actor_handle_deleted_object(cx, h.raw(), object).await;
        }
        x::ai::swarm_spawners_handle_deleted_object(cx, object).await;
    }
    ai_player_state_handle_deleted_object(cx, object);
}

#[cfg(test)]
mod tests {
    use std::task::{Context, Poll, Waker};

    use sim_game::GameState;
    use sim_players::PlayersState;
    use sim_world::Tick;

    use super::*;
    use crate::case::Fixture;

    /// `1c9ee0`'s `pow` (`372d48`): 1 - (1 - x)^dt at a thirtieth of a second, to the `f32` retail stores.
    #[test]
    fn tick_share_is_the_crt_power() {
        let dt = 1.0f32 / 30.0;
        for x in [0.25f32, 0.5, 0.9, 0.001] {
            let want = (1.0 - (1.0 - f64::from(x)).powf(f64::from(dt))) as f32;
            assert_eq!(tick_share(x, dt), want, "x = {x}");
        }
        // Nothing taken (base 1) is 0; everything taken (base 0, the zero-base path of the CRT) is 1.
        assert_eq!(tick_share(0.0, dt), 0.0);
        assert_eq!(tick_share(1.0, dt), 1.0);
        // The pinned value: 1 - 0.5^(1/30), as the x87 gives it.
        assert_eq!(tick_share(0.5, dt).to_bits(), 0x3cbb_1b05);
    }
    use crate::entry::Ret;
    use crate::tags::AiTags;
    use crate::x::{Host, HostFuture, Stores};
    use crate::{Ai, Nav};

    /// Answers every call with zero and records the addresses called.
    #[derive(Default)]
    struct Recorder {
        calls: Vec<u32>,
    }

    impl Host for Recorder {
        fn callout<'a>(&'a mut self, addr: u32, _args: &'a mut crate::entry::Args, _st: Stores<'a>) -> HostFuture<'a> {
            self.calls.push(addr);
            Box::pin(async { Ret::default() })
        }

        /// Guest memory is all zeros.
        fn read_mem(&mut self, _addr: u32, out: &mut [u8]) {
            out.fill(0);
        }

        fn write_mem(&mut self, _addr: u32, _bytes: &[u8]) {}
    }

    fn drive<T>(f: impl std::future::Future<Output = T>) -> T {
        let mut f = std::pin::pin!(f);
        let mut cx = Context::from_waker(Waker::noop());
        loop {
            if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
                return v;
            }
        }
    }

    /// Runs `body` over a fixture the closure `seed` has filled; returns the body's value, the addresses called and the fixture.
    fn with_cx<T>(
        seed: impl FnOnce(&mut Fixture),
        tags: Option<AiTags>,
        body: impl FnOnce(&mut AiCx<'_>) -> T,
    ) -> (T, Vec<u32>, Fixture) {
        let mut f = Fixture::new();
        seed(&mut f);
        if let Some(t) = tags {
            f.tags = t;
        }
        let players = PlayersState::default();
        let mut game = GameState::default();
        game.inputs.engine = Some(sim_game::engine::Env { mode: f.engine_mode, ..Default::default() });
        let nav = Nav::default();
        let mut host = Recorder::default();
        let out = {
            let mut cx = AiCx {
                ai: &mut f.ai,
                objects: &mut f.objects,
                players: &players,
                game: &game,
                rng: &mut f.rng,
                tick: Tick::new(7, 30),
                tags: &f.tags,
                nav: &nav,
                host: &mut host,
            };
            body(&mut cx)
        };
        (out, host.calls, f)
    }

    fn on(f: &mut Fixture) {
        f.ai.globals.set_on(1);
        f.ai.globals.set_enabled(1);
    }

    fn actor(f: &mut Fixture, active: u8, since: u32) -> Handle {
        let h = f.ai.actors.alloc(crate::records::Actor::default()).expect("room");
        let a = f.ai.actors.get_mut(h).expect("live");
        a.set_active(active);
        a.set_inactive_since(since);
        a.set_next_in_squad(NONE);
        h
    }

    #[test]
    fn the_sight_cache_is_disposed_and_its_words_set() {
        let (_, _, f) = with_cx(on, None, |cx| {
            ai_initialize_for_saved_game(cx, 0);
            assert_eq!((cx.ai.sight_cache.hash(), cx.ai.sight_cache.compare()), (0x25dd20, 0x25dd30));
            ai_dispose(cx);
        });
        assert_eq!(f.ai.sight_cache.hash(), 0);
    }

    #[test]
    fn the_player_slots_empty_and_forget_an_object() {
        let (_, _, f) = with_cx(on, None, |cx| {
            ai_players_reset(cx);
            let mut s = cx.ai.player_slot(0);
            assert_eq!((s.player(), s.near_object(), s.near_timer()), (NONE, NONE, 0));
            s.set_near_object(0x1234);
            s.set_near_timer(9);
            cx.ai.set_player_slot(0, &s);
            ai_player_state_handle_deleted_object(cx, 0x4321);
            assert_eq!(cx.ai.player_slot(0).near_object(), 0x1234);
            ai_player_state_handle_deleted_object(cx, 0x1234);
            let s = cx.ai.player_slot(0);
            assert_eq!((s.near_object(), s.near_word(), s.near_timer()), (NONE, -1, 0));
        });
        drop(f);
    }

    #[test]
    fn the_damage_scale_applies_only_with_the_bit_and_a_positive_scale() {
        let ((a, b, c, d, amount), _, _) = with_cx(
            |f| {
                on(f);
                let h = actor(f, 1, NONE);
                f.ai.actors.get_mut(h).expect("live").set_o7c0(0.5);
            },
            None,
            |cx| {
                let h = cx.ai.actors.handle_at(0).expect("live").raw();
                let mut x = 8.0f32;
                let a = ai_adjust_damage(cx, NONE, &mut x, 8);
                let b = ai_adjust_damage(cx, h, &mut x, 0);
                let c = ai_adjust_damage(cx, h, &mut x, 8);
                cx.actor_mut(Handle::from_raw(h)).set_o7c0(0.0);
                let d = ai_adjust_damage(cx, h, &mut x, 8);
                (a, b, c, d, x)
            },
        );
        assert_eq!((a, b, c, d, amount), (false, false, true, false, 4.0));
    }

    #[test]
    fn the_order_puts_the_greater_key_first_and_the_lesser_kind_after() {
        let a = TidyItem { kind: 0, handle: 0, key: 5 };
        let b = TidyItem { kind: 1, handle: 0, key: 9 };
        assert!(compare_releasable_inactive_squads(&b, &a) && !compare_releasable_inactive_squads(&a, &b));
        let c = TidyItem { kind: 1, handle: 0, key: 5 };
        assert!(compare_releasable_inactive_squads(&a, &c) && !compare_releasable_inactive_squads(&c, &a));
    }

    #[test]
    fn the_tidy_list_holds_detached_actors_and_squads_in_order_up_to_the_limit() {
        let (list, _, _) = with_cx(
            |f| {
                on(f);
                let stamped = actor(f, 0, 3);
                let active = actor(f, 1, 4);
                let unstamped = actor(f, 0, NONE);
                f.ai.actors.get_mut(stamped).unwrap().set_next_in_squad(active.raw());
                f.ai.actors.get_mut(active).unwrap().set_next_in_squad(unstamped.raw());
                f.ai.globals.set_o14(stamped.raw());
                for key in [8u32, 1] {
                    let s = f.ai.squads.alloc(crate::records::Squad::default()).expect("room");
                    let q = f.ai.squads.get_mut(s).unwrap();
                    q.set_o0a(2);
                    q.set_o78(key);
                }
                let skipped = f.ai.squads.alloc(crate::records::Squad::default()).expect("room");
                f.ai.squads.get_mut(skipped).unwrap().set_o0a(0);
            },
            None,
            |cx| (ai_find_inactive_squads(cx, &Limits::RETAIL), ai_find_inactive_squads(cx, &Limits { tidy_items: 2, ..Limits::RETAIL })),
        );
        let (full, short) = list;
        let keys: Vec<(u8, i32)> = full.items.iter().map(|i| (i.kind, i.key)).collect();
        assert_eq!(keys, vec![(0, 1), (1, 3), (0, 8)]);
        assert_eq!(short.items.len(), 2);
        assert_eq!(full.cursor, 0);
    }

    fn retired_actor(f: &mut Fixture, unit: u32) -> Handle {
        let h = actor(f, 0, 3);
        let a = f.ai.actors.get_mut(h).unwrap();
        a.set_unit(unit);
        a.set_other(NONE);
        a.set_character(NONE);
        a.set_clump(NONE);
        a.set_oa(1);
        a.set_stack_top(-1);
        a.set_joint_refs([0xff; 0x30]);
        a.set_prop_refs(NONE);
        a.set_o3f4(NONE);
        a.bytes[0x418..0x41c].copy_from_slice(&NONE.to_le_bytes());
        h
    }

    #[test]
    fn the_sweep_lets_go_one_element_per_step() {
        let (r, calls, _) = with_cx(
            |f| {
                on(f);
                retired_actor(f, NONE);
                retired_actor(f, NONE);
            },
            None,
            |cx| {
                let first = cx.ai.actors.handle_at(0).unwrap();
                let second = cx.ai.actors.handle_at(1).unwrap();
                let mut list = TidyList { cursor: 0, items: vec![
                    TidyItem { kind: 1, handle: first.raw(), key: 3 },
                    TidyItem { kind: 1, handle: second.raw(), key: 2 },
                ] };
                let a = drive(ai_release_inactive_squads(cx, &mut list));
                assert!(cx.ai.actors.get(first).is_none() && cx.ai.actors.get(second).is_some());
                let b = drive(ai_release_inactive_squads(cx, &mut list));
                assert_eq!(cx.ai.actors.len(), 0);
                let c = drive(ai_release_inactive_squads(cx, &mut list));
                (a, b, c, list.cursor)
            },
        );
        assert_eq!(r, ((1, true), (1, false), (0, false), 2));
        assert_eq!(calls, [0x258600, 0x203fb0, 0x258600, 0x203fb0]);
    }

    #[test]
    fn erase_uses_only_the_low_byte_after_releasing_the_actor() {
        for (flag, deletes) in [(0x100, &[0xb8540u32][..]), (0x101, &[0xb83b0, 0xb8460][..])] {
            let (_, calls, f) = with_cx(
                |f| {
                    on(f);
                    let mut body = vec![0; 0x400];
                    body[0x212..0x214].fill(0xff);
                    let unit = f.objects.alloc(sim_objects::ObjectRecord { body, body_size: 0x400, ..Default::default() }).unwrap();
                    let h = retired_actor(f, unit.raw());
                    f.objects.get_mut(unit).unwrap().set_field(foreign::BODY_12C_WORD, h.raw());
                },
                None,
                |cx| drive(ai_erase(cx, NONE, flag)),
            );
            assert_eq!(f.ai.actors.len(), 0);
            assert_eq!(f.objects.at_slot_of(0).unwrap().1.field(foreign::BODY_12C_WORD), NONE);
            assert_eq!(calls, [&[0x258600, 0x203fb0, 0xcbf60][..], deletes].concat());
        }
    }

    #[test]
    fn a_deleted_weapon_clears_the_actors_matching_reference_without_a_callout() {
        let (_, calls, f) = with_cx(
            |f| {
                on(f);
                let mut body = vec![0; 0x400];
                body[0xaa] = 2;
                let weapon = f.objects.alloc(sim_objects::ObjectRecord { body, body_size: 0x400, kind: 2, ..Default::default() }).unwrap();
                let h = retired_actor(f, NONE);
                let a = f.ai.actors.get_mut(h).unwrap();
                a.set_command_script(NONE);
                a.set_o26c(weapon.raw());
                a.set_o266(1);
                a.set_o274(42);
            },
            None,
            |cx| {
                let weapon = cx.objects.handle_at(0).unwrap();
                drive(ai_handle_deleted_object(cx, weapon.raw()));
            },
        );
        let a = f.ai.actors.get(f.ai.actors.handle_at(0).unwrap()).unwrap();
        assert_eq!((a.o26c(), a.o266(), a.o274()), (NONE, 0, 42));
        assert!(calls.is_empty());
    }

    #[test]
    fn the_cluster_set_marks_active_actors() {
        let ((words, ret), _, _) = with_cx(
            |f| {
                on(f);
                let h = actor(f, 1, NONE);
                f.ai.actors.get_mut(h).unwrap().set_o254(33);
                let h = actor(f, 1, NONE);
                f.ai.actors.get_mut(h).unwrap().set_o254(70);
                let h = actor(f, 0, NONE);
                f.ai.actors.get_mut(h).unwrap().set_o254(2);
            },
            None,
            |cx| {
                let mut set = [u32::MAX; 3];
                let r = ai_get_active_clusters(cx, 64, &mut set);
                (set, r)
            },
        );
        assert!(ret);
        assert_eq!(words, [0, 2, u32::MAX]);
    }

    #[test]
    fn a_disabled_ai_does_nothing_in_the_hooks() {
        let (_, calls, _) = with_cx(
            |f| f.ai.globals.set_enabled(0),
            None,
            |cx| {
                drive(ai_initialize_for_new_structure_bsp(cx));
                drive(ai_dispose_from_old_structure_bsp(cx));
                drive(ai_erase(cx, NONE, 1));
                ai_handle_stun(cx, 0, 0x7000, 2.0);
                drive(ai_handle_deleted_object(cx, 0));
            },
        );
        assert!(calls.is_empty());
    }

    #[test]
    fn a_map_change_with_nothing_to_do_still_makes_the_flocks() {
        let (_, calls, _) = with_cx(
            |f| {
                on(f);
                f.ai.globals.set_o14(NONE);
            },
            None,
            |cx| drive(ai_initialize_for_new_structure_bsp(cx)),
        );
        assert_eq!(calls, vec![0x295e60, 0x2960e0, 0x292f10]);
    }

    #[test]
    fn the_globals_floats_come_by_index() {
        let tags = AiTags::default().with_globals_floats(Some([1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0]));
        let (v, _, _) = with_cx(on, Some(tags), |cx| [ai_danger_level(cx, 0), ai_danger_level(cx, 1), ai_danger_level(cx, 8), ai_danger_level(cx, 9)]);
        assert_eq!(v, [0.0, 1.0, 8.0, 0.0]);
        let (v, _, _) = with_cx(on, None, |cx| ai_danger_level(cx, 3));
        assert_eq!(v, 0.0);
    }

    #[test]
    fn a_dying_unit_leaves_the_list_as_retail_walks_it() {
        let mut g = AiGlobals::default();
        g.set_list_count(4);
        g.set_list([10, 20, 30, 40, 0, 0, 0, 0]);
        take_out_of_list(&mut g, 20);
        assert_eq!((g.list_count(), g.list()[..3].to_vec()), (3, vec![10, 40, 30]));
        take_out_of_list(&mut g, 30);
        assert_eq!(g.list_count(), 2);
        let mut one = AiGlobals::default();
        one.set_list_count(1);
        one.set_list([5, 0, 0, 0, 0, 0, 0, 0]);
        take_out_of_list(&mut one, 5);
        assert_eq!(one.list_count(), 0);
    }

    #[test]
    fn the_tracks_of_a_dying_unit_let_go_of_it() {
        let mut ai = Ai::new();
        let h = ai.tracks.alloc(Track::default()).expect("room");
        let o = ai.tracks.alloc(Track::default()).expect("room");
        for (h, obj) in [(h, 7u32), (o, 8)] {
            let t = ai.tracks.get_mut(h).unwrap();
            t.set_object(obj);
            t.set_o69(1);
            t.set_o6a(1);
        }
        let_go_of(&mut ai.tracks, 7);
        let t = ai.tracks.get(h).unwrap();
        assert_eq!((t.object(), t.o69(), t.o6a()), (NONE, 0, 0));
        assert_eq!(ai.tracks.get(o).unwrap().object(), 8);
    }

    #[test]
    fn two_clusters_that_do_not_see_each_other_are_a_four() {
        let (s, calls, _) = with_cx(
            on,
            None,
            |cx| drive(ai_test_line_of_sight(cx, [0.0; 3], [1.0, 0.0, 0.0], NONE, (0, 1), 0, false, false, false, true)),
        );
        // The recorder answers 0 to `11c010`: the pair is not in the matrix.
        assert_eq!(calls, vec![0x11c010]);
        assert_eq!(s.code, 4);
        assert_eq!(s.hit, Some(NONE));
    }

    #[test]
    fn a_swarm_sweep_with_no_swarms_counts_nothing() {
        let (n, calls, _) = with_cx(on, None, |cx| drive(ai_release_inactive_swarms(cx)));
        assert_eq!(n, 0);
        assert!(calls.is_empty());
    }
}
