//! `sim.pools` (docs/extensions/agent/agent-api-world.md, "`sim.pools`"):
//! how full the object pool, the physics components and the Havok heap
//! run in play, so their limits are raised from measured use
//! (docs/engine/sim-objects/object-update.md, "Object limits").
//!
//! | Part | Read from |
//! |---|---|
//! | `sizes` | `pool_sizes::TABLE`, the sizes this game runs at, and the list of pools outside the game-state block (`pool_sizes::outside`) |
//! | `objects` | the objects array `[0x4e0300]`, the body heap's state `[0x4de2ec]` (`sim_objects::pool::field`), `sim_objects::limits::LIMITS`, the collector's counts (`sim_objects::object_callouts::collect_counts`) |
//! | `components` | the physics component array `[0x51e9b8]` (`0xa0` bytes an element, `0x1cec30`) |
//! | `havok` | the class pool `[0x479898]` (`sim_havok::layout`), its level and counts (`engine::havok_pressure`) |
//! | `cluster_lists` | the object cluster reference arrays `[0x4de2d4]`, `[0x4de2d8]`, `[0x4de2e0]`, `[0x4de2e4]` (`0x1cabc0`) |
//!
//! Every word that cannot be read answers `null`. The marks are
//! [`crate::peaks`]': kept for one game, across a checkpoint revert.

use agent_proto::{RpcError, code};
use guest_layout::GuestMemory;
use guest_layout::datum::bitmap_bytes;
use serde_json::{Value, json};
use sim_havok::layout as havok;
use sim_objects::limits::{LIMITS, ObjectLimits};
use sim_objects::object_callouts::{HEAP_STATE, collect_counts};
use sim_objects::pool::field;

use crate::game_state::{ArrayHead, Block};
use crate::peaks::{self, Game, Peaks};
use crate::{Access, Agent};

/// `[0x4e0300]`: the objects array's header.
const OBJECTS: u32 = guest_layout::global::OBJECTS.base;
/// `[0x51e9b8]`: the physics component array's header.
const COMPONENTS: u32 = guest_layout::global::PHYSICS_COMPONENTS.base;
/// The cluster reference arrays `0x1cabc0` makes (called from `b67c0` at
/// `0xb68a0` and `0xb68b1`): two pairs, `[0x4de2e0/e4]` and
/// `[0x4de2d4/d8]`. `e4` and `d8` are the lists the spatial visit `bb050`
/// walks (`sim_objects::object_callouts::LIST_COLLIDEABLE`, `LIST_OTHER`).
const CLUSTER_LISTS: [(&str, u32); 4] = [
    ("collideable_heads", 0x004d_e2e0),
    ("collideable", sim_objects::object_callouts::LIST_COLLIDEABLE),
    ("other_heads", 0x004d_e2d4),
    ("other", sim_objects::object_callouts::LIST_OTHER),
];
/// The pool size a raise is checked against.
const CANDIDATE: ObjectLimits = ObjectLimits::scaled(4096, 0x20_0000);
/// A block walk ends here: a chain longer than any pool's slots is broken.
const BLOCKS_MAX: u32 = 0x8000;

fn w(m: &dyn GuestMemory, at: u32) -> Option<u32> {
    m.u32(at).ok()
}

/// The body heap's words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Heap {
    state: Option<u32>,
    base: Option<u32>,
    size: Option<u32>,
    free: Option<u32>,
    highest: Option<u32>,
    /// The highest block's size, `[highest]`; 0 with no block.
    highest_size: Option<u32>,
}

impl Heap {
    fn read(m: &dyn GuestMemory) -> Self {
        let Some(state) = w(m, HEAP_STATE).filter(|s| *s != 0) else {
            return Self::default();
        };
        let at = |off: u32| w(m, state.wrapping_add(off));
        let highest = at(field::HIGHEST);
        let highest_size = highest.and_then(|h| if h == 0 { Some(0) } else { w(m, h) });
        Self { state: Some(state), base: at(field::BASE), size: at(field::SIZE), free: at(field::FREE), highest, highest_size }
    }

    /// Bytes from the base to the highest block's end: what `bf380` and
    /// `bf1c0` count as handed out.
    fn top(&self) -> Option<i64> {
        let h = self.highest?;
        if h == 0 {
            return Some(0);
        }
        Some(i64::from(self.highest_size?) + i64::from(h) - i64::from(self.base?))
    }

    /// The collector's free bytes: the size less [`Heap::top`].
    fn free_above(&self) -> Option<i64> {
        Some(i64::from(self.size?) - self.top()?)
    }

    /// Bytes in blocks: the size less the free count `+30`.
    fn used(&self) -> Option<i64> {
        Some(i64::from(self.size?) - i64::from(self.free?))
    }
}

/// The blocks and the largest run of free bytes between them (below the
/// lowest, between two, above the highest), walked from the lowest block
/// up (`+8`). `None` when a word cannot be read or the chain does not climb
/// within the region.
fn walk(m: &dyn GuestMemory, heap: &Heap) -> Option<(u32, i64)> {
    let (state, base, size) = (heap.state?, heap.base?, heap.size?);
    let end = i64::from(base) + i64::from(size);
    let stamp = if m.u8(state.wrapping_add(field::STAMPED)).ok()? != 0 { 0x10 } else { 0 };
    let mut free_from = i64::from(base);
    let mut largest = 0i64;
    let mut blocks = 0u32;
    let mut block = w(m, state.wrapping_add(field::LOWEST))?;
    while block != 0 {
        let start = i64::from(block) - stamp;
        let bytes = i64::from(w(m, block)?);
        if start < free_from || i64::from(block) + bytes > end || blocks >= BLOCKS_MAX {
            return None;
        }
        largest = largest.max(start - free_from);
        free_from = i64::from(block) + bytes;
        blocks += 1;
        block = w(m, block.wrapping_add(8))?;
    }
    Some((blocks, largest.max(end - free_from)))
}

/// The figures the marks follow, read without the block walk.
#[derive(Clone, Debug, Default)]
struct Figures {
    objects: Option<ArrayHead>,
    heap: Heap,
    components: Option<ArrayHead>,
    havok_pool: Option<u32>,
    havok_pages: Option<i32>,
    clusters: Vec<(&'static str, u32, Option<u32>, Option<ArrayHead>)>,
}

fn head(m: &dyn GuestMemory, global: u32) -> (Option<u32>, Option<ArrayHead>) {
    let header = w(m, global).filter(|h| *h != 0);
    (header, header.and_then(|h| ArrayHead::read(m, h)))
}

impl Figures {
    fn read(m: &dyn GuestMemory) -> Self {
        let havok_pool = w(m, havok::CLASS_POOL).filter(|p| *p != 0);
        Self {
            objects: head(m, OBJECTS).1,
            heap: Heap::read(m),
            components: head(m, COMPONENTS).1,
            havok_pool,
            havok_pages: havok_pool.and_then(|p| m.i32(p.wrapping_add(havok::CLASS_PAGE_COUNT)).ok()),
            clusters: CLUSTER_LISTS
                .into_iter()
                .map(|(name, global)| {
                    let (header, a) = head(m, global);
                    (name, global, header, a)
                })
                .collect(),
        }
    }
}

/// The marks of an array: `(peak_live, peak_high_water)`.
fn note_array(p: &mut Peaks, g: &Game, what: &'static str, a: &ArrayHead) -> (i64, i64) {
    (p.note(g, "live", what, a.header, a.live.into()), p.note(g, "high_water", what, a.header, a.high_water.into()))
}

/// The marks, kept: `{objects, heap_used, heap_top, components, havok_pages, clusters...}`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Marks {
    objects: Option<(i64, i64)>,
    heap_used: Option<i64>,
    heap_top: Option<i64>,
    components: Option<(i64, i64)>,
    havok_pages: Option<i64>,
    clusters: Vec<Option<(i64, i64)>>,
    game_state_taken: Option<i64>,
}

fn note(m: &dyn GuestMemory, f: &Figures, p: &mut Peaks, g: &Game) -> Marks {
    let heap = f.heap.state;
    Marks {
        objects: f.objects.as_ref().map(|a| note_array(p, g, "objects", a)),
        heap_used: heap.zip(f.heap.used()).map(|(s, v)| p.note(g, "used", "object_heap", s, v)),
        heap_top: heap.zip(f.heap.top()).map(|(s, v)| p.note(g, "top", "object_heap", s, v)),
        components: f.components.as_ref().map(|a| note_array(p, g, "components", a)),
        havok_pages: f.havok_pool.zip(f.havok_pages).map(|(at, v)| p.note(g, "pages", "havok", at, v.into())),
        clusters: f.clusters.iter().map(|&(name, _, _, ref a)| a.as_ref().map(|a| note_array(p, g, name, a))).collect(),
        game_state_taken: crate::game_state::note(m, p, g),
    }
}

fn array(a: Option<&ArrayHead>, marks: Option<(i64, i64)>) -> Value {
    json!({
        "header": a.map(|a| a.header),
        "name": a.map(|a| a.name.clone()),
        "capacity": a.map(|a| a.capacity),
        "element_size": a.map(|a| a.element_size),
        "live": a.map(|a| a.live),
        "high_water": a.map(|a| a.high_water),
        "peak_live": marks.map(|m| m.0),
        "peak_high_water": marks.map(|m| m.1),
    })
}

fn limits(l: &ObjectLimits) -> Value {
    json!({
        "slots": l.slots,
        "heap_bytes": l.heap_bytes,
        "collect_heap_free": l.collect_heap_free,
        "collect_slots_free": l.collect_slots_free,
        "pass_heap_free": l.pass_heap_free,
        "pass_slots_free": l.pass_slots_free,
        "gated_heap_free": l.gated_heap_free,
        "gated_slots_free": l.gated_slots_free,
    })
}

fn collector(c: collect_counts::Counts) -> Value {
    json!({
        "runs": { "0": c.mode_0, "1": c.mode_1, "2": c.mode_2, "3": c.mode_3_heap + c.mode_3_slots },
        "mode_3_by_heap": c.mode_3_heap,
        "mode_3_by_slots": c.mode_3_slots,
        "idle": c.idle,
        "gate_no": c.gate_no,
        "passes": c.passes,
    })
}

/// The extra game-state bytes a pool of `to` needs over the array and
/// heap read now: the elements and bitmap of the added slots, and the
/// added heap bytes. The cluster lists are not counted.
fn raise(objects: Option<&ArrayHead>, heap_size: Option<u32>, to: &ObjectLimits, free: Option<i64>, least_free: Option<i64>) -> Value {
    let extra = objects.zip(heap_size).map(|(a, size)| {
        let slots = i64::from(to.slots as i32 - a.capacity).max(0);
        slots * i64::from(a.element_size) + i64::from(bitmap_bytes(to.slots as i32)) - i64::from(bitmap_bytes(a.capacity))
            + (i64::from(to.heap_bytes) - i64::from(size)).max(0)
    });
    json!({
        "slots": to.slots,
        "heap_bytes": to.heap_bytes,
        "extra_bytes": extra,
        "fits_now": extra.zip(free).map(|(e, f)| f >= e),
        "fits_at_peak": extra.zip(least_free).map(|(e, f)| f >= e),
    })
}

fn havok_part(m: &dyn GuestMemory, f: &Figures, marks: &Marks) -> Value {
    let pool = f.havok_pool;
    let entries = |global: u32| w(m, global).filter(|p| *p != 0).and_then(|p| m.i32(p.wrapping_add(0x20)).ok());
    let t = engine::havok_pressure::thresholds(m).ok();
    let c = engine::havok_pressure::counts::read();
    // The class pool's limit the game runs with (`PhysicsLimits::heap_pages`).
    let page_limit = engine::havok_pressure::pages().max;
    json!({
        "pool": pool,
        "pages_used": f.havok_pages,
        "page_limit": page_limit,
        "page_bytes": havok::CLASS_PAGE_BYTES,
        "pages_free": f.havok_pages.map(|p| page_limit as i32 - p),
        "peak_pages": marks.havok_pages,
        "bytes_used": pool.and_then(|p| engine::havok_pressure::bytes_used(m, p).ok()),
        "level": engine::havok_pressure::level(m).ok(),
        "thresholds": t.map(|t| json!({
            "pages_scale": t.pages_scale,
            "pages_limit": t.pages_limit,
            "usage_scale": t.usage_scale,
            "usage_limits": t.usage_limits,
        })),
        "overflow_entries": entries(havok::OVERFLOW_POOL),
        "borrowed_entries": entries(havok::BORROWED_POOL),
        "pressure": {
            "checks": c.checks,
            "at_level_2": c.pressed,
            "evict_tries": c.evict_tries,
            "evictions": c.evictions,
            "teardowns": c.teardowns,
        },
    })
}

fn effect_pool(m: &dyn GuestMemory, pool: sim_effects::drops::Pool) -> Option<ArrayHead> {
    let header = m.u32(pool.global()).ok().filter(|h| *h != 0)?;
    ArrayHead::read(m, header)
}

/// Read the live header independently of the configured capacity. A missing
/// array must stay distinguishable from an empty one.
fn effects(m: &dyn GuestMemory, p: &mut Peaks, g: &Game) -> Value {
    let mut rows = json!({});
    for (pool, declined) in sim_effects::drops::all() {
        let head = effect_pool(m, pool);
        let marks = head.as_ref().map(|a| note_array(p, g, pool.name(), a));
        let mut row = array(head.as_ref(), marks);
        row["declined"] = json!(declined);
        row["retail_limit"] = json!(pool.retail());
        rows[pool.name()] = row;
    }
    rows
}

/// `sim.pools`' answer.
fn pools(m: &dyn GuestMemory, p: &mut Peaks, g: &Game) -> Value {
    let f = Figures::read(m);
    let marks = note(m, &f, p, g);
    let block = Block::read(m);
    let free = block.taken().map(|t| i64::from(crate::game_state::SIZE) - t);
    let least_free = marks.game_state_taken.map(|t| i64::from(crate::game_state::SIZE) - t);
    let walked = walk(m, &f.heap);
    let objects = f.objects.as_ref();
    let mut objects_v = array(objects, marks.objects);
    objects_v["global"] = json!(OBJECTS);
    objects_v["slots_free"] = json!(objects.map(|a| LIMITS.slots as i32 - a.live));
    objects_v["slots_above_high_water"] = json!(objects.map(|a| a.capacity - a.high_water));
    objects_v["heap"] = json!({
        "state": f.heap.state,
        "base": f.heap.base,
        "size": f.heap.size,
        "free": f.heap.free,
        "used": f.heap.used(),
        "top": f.heap.top(),
        "free_above_top": f.heap.free_above(),
        "blocks": walked.map(|w| w.0),
        "largest_free_block": walked.map(|w| w.1),
        "peak_used": marks.heap_used,
        "peak_top": marks.heap_top,
        "in_game_state": f.heap.base.zip(block.base).map(|(h, b)| h.wrapping_sub(b) < crate::game_state::SIZE),
    });
    objects_v["limits"] = limits(&LIMITS);
    objects_v["collector"] = collector(collect_counts::read());
    objects_v["game_state"] = json!({ "free": free, "least_free": least_free });
    objects_v["raise"] = raise(objects, f.heap.size, &CANDIDATE, free, least_free);
    let mut components = array(f.components.as_ref(), marks.components);
    components["global"] = json!(COMPONENTS);
    let clusters: Vec<Value> = f
        .clusters
        .iter()
        .zip(&marks.clusters)
        .map(|((name, global, header, a), marks)| {
            let mut v = array(a.as_ref(), *marks);
            v["list"] = json!(name);
            v["global"] = json!(global);
            v["header"] = json!(header);
            v["readable"] = json!(a.is_some());
            v
        })
        .collect();
    json!({
        "sizes": sizes(m),
        "objects": objects_v,
        "components": components,
        "havok": havok_part(m, &f, &marks),
        "cluster_lists": clusters,
        "effects": effects(m, p, g),
        "ai": crate::ai::pools(m, p, g),
        "path_search": crate::ai::path_search(sim_ai::stats::path_search()),
        "path_state": crate::ai::path_state(sim_ai::stats::path_state()),
    })
}

/// The table of sizes (`pool_sizes::TABLE`) as the game runs, and the pools
/// that live outside the game-state block.
fn sizes(m: &dyn GuestMemory) -> Value {
    use pool_sizes::outside::{self, Packed};
    let running = pool_sizes::sizes();
    let made = outside::entries(m);
    let rows: Vec<Value> = pool_sizes::TABLE
        .iter()
        .map(|r| {
            json!({
                "name": r.name,
                "what": r.what,
                "unit": match r.unit {
                    pool_sizes::Unit::Things => "things",
                    pool_sizes::Unit::Bytes => "bytes",
                    pool_sizes::Unit::Pages => "pages",
                },
                "original": r.original,
                "here": r.here,
                "running": running.of(r.pool),
                "drawn": r.drawn,
                "held": r.held,
                "outside": made.iter().find(|e| e.pool == r.pool).map(|e| json!({ "header": e.at, "bytes": e.len })),
            })
        })
        .collect();
    json!({
        "original_sizes": running == pool_sizes::Sizes::Original,
        "fingerprint": pool_sizes::fingerprint(),
        "rows": rows,
        // The last checkpoint, join or start point: what the outside pools
        // took packed, and the block's room for them.
        "last_copy": outside::last_pack().and_then(|p| match p {
            Packed::Nothing => None,
            Packed::In { bytes, room } => Some(json!({ "bytes": bytes, "room": room, "in_block": true })),
            Packed::KeptHere { bytes, room } => Some(json!({ "bytes": bytes, "room": room, "in_block": false })),
        }),
    })
}

fn no_params(p: &Value) -> Result<(), RpcError> {
    if p.is_null() || p.as_object().is_some_and(|o| o.is_empty()) {
        return Ok(());
    }
    Err(RpcError::new(code::INVALID_PARAMS, "sim.pools takes no parameters"))
}

/// Registers `sim.pools` and the ticker that keeps its marks.
pub fn install(agent: &Agent) {
    agent.add_game_method("sim.pools", Access::Read, |p, ctx| {
        no_params(&p)?;
        let game = Game::of(&ctx.at);
        let mut v = ctx.with_guest(|m| {
            let m: &dyn GuestMemory = m;
            Ok(peaks::with(|p| pools(m, p, &game)))
        })?;
        v["at"] = json!(ctx.at);
        Ok(v)
    });
    agent.add_ticker("sim.pools", |ctx| {
        let game = Game::of(&ctx.at);
        ctx.reader.with_guest(&mut |m| {
            let m: &dyn GuestMemory = m;
            let f = Figures::read(m);
            peaks::with(|p| {
                note(m, &f, p, &game);
                for pool in sim_effects::drops::Pool::ALL {
                    if let Some(head) = effect_pool(m, pool) {
                        note_array(p, &game, pool.name(), &head);
                    }
                }
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use guest_layout::view::fake;
    use guest_layout::view::objects::Header;

    const HEAP: u32 = 0x0070_0000;
    const REGION: u32 = 0x0080_0000;
    const BLOCK: u32 = 0x8300_0000;

    /// An objects array of `capacity` at `0x10040` with `live` objects, and
    /// a body heap of `0x1000` bytes at [`REGION`] holding `blocks`
    /// (`(offset, size)`, in address order).
    fn guest(capacity: i32, live: usize, blocks: &[(u32, u32)]) -> FakeGuest {
        let mut m = FakeGuest::new();
        let objects = fake::datums::<guest_layout::view::objects::Header>(&mut m, 0x10040, capacity);
        for _ in 0..live {
            fake::push(&mut m, &objects);
        }
        m.put_u32(OBJECTS, objects.array.addr);
        m.map(REGION, 0x1000);
        m.put_u32(HEAP_STATE, HEAP)
            .put_u32(HEAP + field::BASE, REGION)
            .put_u32(HEAP + field::SIZE, 0x1000)
            .put_u8(HEAP + field::STAMPED, 0);
        let mut free = 0x1000;
        let mut below = 0;
        for &(at, size) in blocks {
            let b = REGION + at;
            m.put_u32(b, size).put_u32(b + 8, 0).put_u32(b + 0xc, below);
            if below == 0 {
                m.put_u32(HEAP + field::LOWEST, b);
            } else {
                m.put_u32(below + 8, b);
            }
            below = b;
            free -= size;
        }
        m.put_u32(HEAP + field::HIGHEST, below).put_u32(HEAP + field::FREE, free);
        m
    }

    #[test]
    fn an_empty_guest_answers_nulls_not_a_fault() {
        let (mut p, g) = (Peaks::new(), Game::default());
        let v = pools(&FakeGuest::new(), &mut p, &g);
        assert_eq!(v["effects"].as_object().unwrap().len(), 7);
        let rows = v["sizes"]["rows"].as_array().unwrap();
        assert_eq!(rows.len(), pool_sizes::TABLE.len());
        assert_eq!((&rows[0]["name"], &rows[0]["original"], &rows[0]["here"]), (&json!("actors"), &json!(256), &json!(512)));
        assert!(rows[0]["outside"].is_null() && rows.iter().all(|r| r["held"].is_null() == (r["here"] != r["original"])));
        assert!(v["effects"]["particle"]["capacity"].is_null());
        assert!(v["effects"]["particle"]["declined"].is_u64());
        assert!(v["ai"].is_array() && v["path_search"]["full_nodes"].is_u64());
        assert!(v["objects"]["capacity"].is_null() && v["objects"]["heap"]["size"].is_null());
        assert!(v["objects"]["heap"]["largest_free_block"].is_null());
        assert!(v["objects"]["raise"]["extra_bytes"].is_null());
        assert_eq!(v["objects"]["limits"]["slots"], 0x800);
        assert_eq!(v["objects"]["limits"]["collect_heap_free"], 0xcccc);
        assert!(v["components"]["live"].is_null());
        assert!(v["havok"]["pages_used"].is_null() && v["havok"]["level"].is_null());
        assert_eq!(v["havok"]["page_limit"], 0x76);
        assert_eq!(v["cluster_lists"].as_array().unwrap().len(), 4);
        assert_eq!(v["cluster_lists"][1]["readable"], false);
        assert!(v["objects"]["collector"]["runs"]["3"].is_u64());
    }

    #[test]
    fn the_object_array_and_heap_read_with_their_marks() {
        let (mut p, g) = (Peaks::new(), Game::default());
        // Blocks at 0x100 (0x200 bytes) and 0x500 (0x300): gaps 0x100 below,
        // 0x200 between, 0x800 above.
        let mut m = guest(8, 3, &[(0x100, 0x200), (0x500, 0x300)]);
        let v = pools(&m, &mut p, &g);
        let o = &v["objects"];
        assert_eq!((o["capacity"].as_i64(), o["live"].as_i64(), o["high_water"].as_i64()), (Some(8), Some(3), Some(3)));
        assert_eq!(o["element_size"], 12);
        assert_eq!(o["slots_above_high_water"], 5);
        assert_eq!(o["peak_live"], 3);
        let h = &o["heap"];
        assert_eq!((h["size"].as_i64(), h["free"].as_i64(), h["used"].as_i64()), (Some(0x1000), Some(0xb00), Some(0x500)));
        assert_eq!(h["top"], 0x800);
        assert_eq!(h["free_above_top"], 0x800);
        assert_eq!(h["blocks"], 2);
        assert_eq!(h["largest_free_block"], 0x800);
        assert_eq!(h["peak_top"], 0x800);
        // The top block goes: the figures fall, the marks stay.
        m.put_u32(REGION + 0x100 + 8, 0).put_u32(HEAP + field::HIGHEST, REGION + 0x100).put_u32(HEAP + field::FREE, 0xe00);
        let h = &pools(&m, &mut p, &g)["objects"]["heap"];
        assert_eq!((h["top"].as_i64(), h["peak_top"].as_i64()), (Some(0x300), Some(0x800)));
        assert_eq!((h["used"].as_i64(), h["peak_used"].as_i64()), (Some(0x200), Some(0x500)));
        assert_eq!(h["largest_free_block"], 0xd00);
        // A chain that does not climb is no walk, and no fault.
        m.put_u32(REGION + 0x100 + 8, REGION + 0x100);
        let h = &pools(&m, &mut p, &g)["objects"]["heap"];
        assert!(h["largest_free_block"].is_null() && h["blocks"].is_null());
        assert_eq!(h["free_above_top"], 0xd00);
    }

    #[test]
    fn the_raise_counts_the_added_slots_bitmap_and_heap_against_the_block() {
        let mut m = guest(0x800, 0, &[]);
        m.put_u32(HEAP + field::SIZE, 0x10_0000);
        m.put_u32(guest_layout::points::GAME_STATE_BASE.base, BLOCK).put_u32(0x004e_6084, 0x30_0000).put_u32(0x004e_6088, 0x1_4000);
        let (mut p, g) = (Peaks::new(), Game::default());
        let v = pools(&m, &mut p, &g);
        let r = &v["objects"]["raise"];
        let extra = 0x800 * 12 + (bitmap_bytes(0x1000) - bitmap_bytes(0x800)) as i64 + 0x10_0000;
        assert_eq!(r["slots"], 4096);
        assert_eq!(r["extra_bytes"], extra);
        let free = i64::from(crate::game_state::SIZE) - 0x30_0000 - 0x1_4000;
        assert_eq!(v["objects"]["game_state"]["free"], free);
        assert_eq!(r["fits_now"], free >= extra);
        assert_eq!(r["fits_at_peak"], free >= extra);
    }

    #[test]
    fn components_and_cluster_lists_are_datum_arrays_with_marks() {
        let mut m = FakeGuest::new();
        let c = fake::datums::<Header>(&mut m, 0x20040, 0x200);
        let (first, _) = fake::push(&mut m, &c);
        fake::push(&mut m, &c);
        m.put_u32(COMPONENTS, c.array.addr);
        let list = fake::datums::<Header>(&mut m, 0x60040, 4);
        fake::push(&mut m, &list);
        m.put_u32(sim_objects::object_callouts::LIST_OTHER, list.array.addr);
        let (mut p, g) = (Peaks::new(), Game::default());
        let v = pools(&m, &mut p, &g);
        let k = &v["components"];
        assert_eq!((k["capacity"].as_i64(), k["live"].as_i64(), k["element_size"].as_i64()), (Some(0x200), Some(2), Some(12)));
        c.array.delete(&mut m, first).unwrap();
        let k = &pools(&m, &mut p, &g)["components"];
        assert_eq!((k["live"].as_i64(), k["peak_live"].as_i64()), (Some(1), Some(2)));
        let rows = v["cluster_lists"].as_array().unwrap();
        assert_eq!(rows[3]["list"], "other");
        assert_eq!(rows[3]["readable"], true);
        assert_eq!(rows[3]["capacity"], 4);
        assert_eq!(rows[0]["readable"], false);
    }

    #[test]
    fn the_havok_heap_reads_its_pages_bytes_and_level() {
        let mut m = FakeGuest::new();
        let pool = 0x0060_0000;
        m.map(pool, 0x10_0000);
        m.put_u32(havok::CLASS_POOL, pool).put_u32(pool + havok::CLASS_PAGE_COUNT, 0x40);
        // Class 16's slot: 3 blocks in use of 0x100 bytes (the usage walk of `0x22cb90`).
        m.put_u32(pool + 0xf0384, 3).put_u32(pool + 0xf0384 - 0xf02dc, 0x100);
        let (mut p, g) = (Peaks::new(), Game::default());
        let h = &pools(&m, &mut p, &g)["havok"];
        assert_eq!(h["pool"], pool);
        assert_eq!((h["pages_used"].as_i64(), h["pages_free"].as_i64()), (Some(0x40), Some(0x36)));
        assert_eq!(h["peak_pages"], 0x40);
        assert_eq!(h["bytes_used"], 0x300);
        // The thresholds sit in the image, unmapped here: the level and they are null.
        assert!(h["level"].is_null() && h["thresholds"].is_null());
        assert!(h["pressure"]["evictions"].is_u64());
        m.put_u32(pool + havok::CLASS_PAGE_COUNT, 0x20);
        let h = &pools(&m, &mut p, &g)["havok"];
        assert_eq!((h["pages_used"].as_i64(), h["peak_pages"].as_i64()), (Some(0x20), Some(0x40)));
    }

    #[test]
    fn the_ticker_notes_the_marks_the_method_reports() {
        let mut m = FakeGuest::new();
        let objects = fake::datums::<guest_layout::view::objects::Header>(&mut m, 0x10040, 8);
        let handles: Vec<_> = (0..5).map(|_| fake::push(&mut m, &objects).0).collect();
        m.put_u32(OBJECTS, objects.array.addr);
        let (mut p, g) = (Peaks::new(), Game::default());
        let f = Figures::read(&m);
        note(&m, &f, &mut p, &g);
        for h in handles {
            objects.array.delete(&mut m, h).unwrap();
        }
        let o = &pools(&m, &mut p, &g)["objects"];
        assert_eq!((o["live"].as_i64(), o["peak_live"].as_i64()), (Some(0), Some(5)));
    }

    #[test]
    fn only_no_parameters_are_accepted() {
        assert!(no_params(&Value::Null).is_ok());
        assert!(no_params(&json!({})).is_ok());
        assert!(no_params(&json!({"x": 1})).is_err());
    }

    #[test]
    fn the_method_is_listed() {
        use agent_proto::Object;
        let a = Agent::new();
        install(&a);
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        let conn = a.connect(tx);
        struct NoGuest;
        impl crate::Reader for NoGuest {
            fn status(&mut self) -> crate::GameStatus {
                crate::GameStatus::default()
            }
            fn objects(&mut self) -> Result<Vec<Object>, String> {
                Ok(Vec::new())
            }
        }
        a.submit(conn, r#"{"jsonrpc":"2.0","id":1,"method":"session.methods"}"#);
        a.between_slices(&mut NoGuest, 0);
        let line = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        assert!(line.contains("sim.pools"), "{line}");
    }
}
