//! `memory.tags` (docs/extensions/agent/agent-api-world.md, "`memory.tags`"):
//! where the loaded map's tag memory sits in the physical arena and how
//! much room lies after it, so the multiplayer tag-memory bound
//! (`map::writer::MULTIPLAYER_METADATA_BOUND`) can be set from a number.
//!
//! The loader `0x1228f0` takes the header's `+0x1c`, rounded up to a page,
//! from the arena's low cursor and keeps the base in `[0x5476fc]`; the game
//! carves from the high cursor down; `0x12c1e0` then hands the pages
//! between the cursors to one pool (docs/formats/map/map-format.md, "The tag
//! arena" and "Growing the metadata"). Cursors are physical addresses
//! (`map::arena::ALIAS + p` is the virtual one); each is an array indexed by
//! the arena's stack depth `[0x4e6420]`.
//!
//! After the load it also reports that pool (an lruv page cache: its pages,
//! what its entries hold, the requests it refused) and the carves above it
//! (the game-state block, the animation store), so the pool's floor can be
//! read when the arena grows (docs/formats/map/map-format.md, "The tag
//! arena"). The pool's marks are noted once a second ([`crate::peaks`]).

use guest_layout::GuestMemory;
use map::arena::{ALIAS, cursors};
use serde_json::{Value, json};

use crate::game_state::{ArrayHead, LRUV_SIGNATURE};
use crate::peaks::{self, Game, Peaks};
use crate::{Access, Agent};

/// The arena's stack depth.
const DEPTH: u32 = 0x004e_6420;
/// The base the loader placed the map at (virtual).
const LOADER_BASE: u32 = 0x0054_76fc;
/// The header copy the loader read; `+0x10` index, `+0x14` index size,
/// `+0x18` metadata size, `+0x1c` total.
const LOADER_HEADER: u32 = 0x0054_7700;
const PAGE: u32 = 0x1000;
/// Cursors per side (`cursors::HIGH - cursors::LOW` is five words).
const DEPTHS: u32 = 5;

/// `[0x4e6460]`: the pool's base (virtual); `[0x4e6464]`: its page cache.
/// `0x12c1e0` carves every whole page between the cursors off the high
/// cursor, stores the base, and resizes the cache to that many pages.
const POOL_BASE: u32 = 0x004e_6460;
const POOL_CACHE: u32 = 0x004e_6464;
/// `[0x4e3b50]`: the animation store's base; `[0x4e3b54]`: its page cache;
/// `[0x4e3b58]`: the mode store's bytes (`0x123230`,
/// docs/engine/sim-anim/animation-cache.md).
const ANIM_BASE: u32 = 0x004e_3b50;
const ANIM_CACHE: u32 = 0x004e_3b54;
const ANIM_MODE_BYTES: u32 = 0x004e_3b58;

/// An lruv page cache (`0x13d170`): `+0x30` its pages, `+0x34` a page's
/// log2, `+0x44 + 4p` the smallest request at priority `p` the allocator
/// `0x13d370` refused (`0x7fffffff` none; the fast refusal at `0x13d3d6`
/// turns away any request that large), `+0x64` its entry array (`0x18`
/// bytes an entry: `+4` pages, `+8` first page), `+0x68` the signature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Cache {
    pub addr: u32,
    pub name: String,
    pub pages: i32,
    pub shift: u32,
    pub entries: ArrayHead,
    /// Pages the live entries hold.
    pub resident: i64,
    /// One past the highest page a live entry holds.
    pub end: i64,
    /// `(priority, pages)` for each priority with a refusal.
    pub refused: Vec<(u32, i32)>,
}

const CACHE_PAGES: u32 = 0x30;
const CACHE_SHIFT: u32 = 0x34;
const CACHE_REFUSED: u32 = 0x44;
const CACHE_ENTRIES: u32 = 0x64;
const CACHE_SIGNATURE: u32 = 0x68;
const ENTRY_SIZE: i32 = 0x18;
/// The priorities `0x13d170` gives a refusal word (`+0x44..+0x64`).
const PRIORITIES: u32 = 8;
const NONE_REFUSED: i32 = i32::MAX;

impl Cache {
    /// The cache at `addr`; `None` unless its signature, page shift and
    /// entry array check out.
    pub(crate) fn read(m: &dyn GuestMemory, addr: u32) -> Option<Self> {
        let at = |off: u32| addr.wrapping_add(off);
        if addr == 0 || m.u32(at(CACHE_SIGNATURE)).ok()? != LRUV_SIGNATURE {
            return None;
        }
        let name = String::from_utf8_lossy(&m.cstr(addr, 0x1f).ok()?).into_owned();
        let pages = m.i32(at(CACHE_PAGES)).ok()?;
        let shift = m.u32(at(CACHE_SHIFT)).ok()?;
        if pages < 0 || shift > 24 {
            return None;
        }
        let entries = ArrayHead::read(m, m.u32(at(CACHE_ENTRIES)).ok()?)?;
        if entries.element_size != ENTRY_SIZE {
            return None;
        }
        let bytes = m.bytes(entries.data, entries.high_water as usize * ENTRY_SIZE as usize).ok()?;
        let (mut resident, mut end) = (0i64, 0i64);
        for e in bytes.chunks_exact(ENTRY_SIZE as usize) {
            let i = |off: usize| i64::from(i32::from_le_bytes([e[off], e[off + 1], e[off + 2], e[off + 3]]));
            if e[0] == 0 && e[1] == 0 {
                continue;
            }
            let (n, first) = (i(4), i(8));
            resident += n;
            end = end.max(first + n);
        }
        let mut refused = Vec::new();
        for p in 0..PRIORITIES {
            let v = m.i32(at(CACHE_REFUSED + 4 * p)).ok()?;
            if v != NONE_REFUSED {
                refused.push((p, v));
            }
        }
        Some(Self { addr, name, pages, shift, entries, resident, end, refused })
    }

    /// The cache's bytes: its pages times the page.
    pub(crate) fn bytes(&self) -> i64 {
        i64::from(self.pages) << self.shift
    }

    fn json(&self, peaks: &mut Peaks, game: &Game, what: &'static str) -> Value {
        json!({
            "address": self.addr,
            "name": self.name,
            "pages": self.pages,
            "page_bytes": 1u32 << self.shift,
            "bytes": self.bytes(),
            "entries": {
                "capacity": self.entries.capacity,
                "live": self.entries.live,
                "high_water": self.entries.high_water,
            },
            "resident_pages": self.resident,
            "resident_bytes": self.resident << self.shift,
            "free_pages": i64::from(self.pages) - self.resident,
            "end_page": self.end,
            "peak_resident_pages": peaks.note(game, "resident", what, self.addr, self.resident),
            "peak_end_page": peaks.note(game, "end", what, self.addr, self.end),
            "refused": self.refused.iter().map(|&(p, n)| json!({"priority": p, "pages": n})).collect::<Vec<_>>(),
        })
    }
}

/// Physical address of a virtual one in the contiguous window.
fn physical(v: u32) -> Option<u32> {
    v.checked_sub(ALIAS)
}

/// Notes the pool's marks, for the ticker.
fn note_pool(m: &dyn GuestMemory, peaks: &mut Peaks, game: &Game) {
    if let Some(c) = m.u32(POOL_CACHE).ok().and_then(|a| Cache::read(m, a)) {
        peaks.note(game, "resident", "pool", c.addr, c.resident);
        peaks.note(game, "end", "pool", c.addr, c.end);
    }
}

/// `memory.tags`' answer. A word that cannot be read is `null`, and so is
/// every figure that needs it.
pub(crate) fn tags(m: &dyn GuestMemory, peaks: &mut Peaks, game: &Game) -> Value {
    let word = |at: u32| m.u32(at).ok();
    let depth = word(DEPTH).filter(|d| *d < DEPTHS);
    let at_depth = |first: u32| depth.and_then(|d| word(first + 4 * d));
    let (low, high) = (at_depth(cursors::LOW), at_depth(cursors::HIGH));
    let base = word(LOADER_BASE).filter(|b| *b != 0);
    let asked = word(LOADER_HEADER + 0x1c);
    let taken = asked.and_then(|a| a.checked_add(PAGE - 1)).map(|a| a & !(PAGE - 1));
    let virt = |p: u32| ALIAS.checked_add(p);
    // The loader's end: the base plus the pages it took.
    let loader_end = base.zip(taken).and_then(|(b, t)| b.checked_add(t));
    let high_v = high.and_then(virt);
    let low_v = low.and_then(virt);
    // What lies between the cursors: the pages `0x12c1e0` gives the pool.
    let gap = low.zip(high).map(|(l, h)| i64::from(h) - i64::from(l));
    // The room after the loader's pages up to the next allocation, and the
    // largest header `+0x1c` that would have fit before it.
    let after_tags = loader_end.zip(high_v).map(|(e, h)| i64::from(h) - i64::from(e));
    let largest = base.zip(high_v).map(|(b, h)| i64::from(h) - i64::from(b));

    // The pool after the load, and the carves above it.
    let pool_base = word(POOL_BASE).filter(|b| *b != 0);
    let pool = word(POOL_CACHE).and_then(|a| Cache::read(m, a));
    let pool_json = pool.as_ref().map(|c| {
        let mut v = c.json(peaks, game, "pool");
        v["base"] = json!(pool_base);
        v
    });
    // Where the high side starts: the pool's end once it is carved, else
    // the high cursor.
    let pool_end = pool_base
        .and_then(physical)
        .zip(pool.as_ref())
        .map(|(b, c)| i64::from(b) + c.bytes());
    let high_bound = word(cursors::HIGH_BOUND);
    let from = pool_end.or(high.map(i64::from));
    let anim = word(ANIM_CACHE).and_then(|a| Cache::read(m, a));
    let state_asked = word(crate::game_state::BACKING_SIZE);
    let named = [
        (
            "game_state",
            word(crate::game_state::BACKING).filter(|b| *b != 0),
            state_asked.and_then(|a| a.checked_add(PAGE - 1)).map(|a| i64::from(a & !(PAGE - 1))),
        ),
        ("animation_cache", word(ANIM_BASE).filter(|b| *b != 0), anim.as_ref().map(Cache::bytes)),
    ];
    let mut named_high = 0i64;
    let mut carves: Vec<Value> = named
        .iter()
        .map(|&(name, base, bytes)| {
            let phys = base.and_then(physical);
            let high_side = phys.zip(from).zip(high_bound).map(|((p, f), hb)| i64::from(p) >= f && p < hb);
            if high_side == Some(true) {
                named_high += bytes.unwrap_or(0);
            }
            json!({ "name": name, "base": base, "physical": phys, "bytes": bytes, "high_side": high_side })
        })
        .collect();
    if let Some(c) = carves.iter_mut().find(|c| c["name"] == "animation_cache") {
        c["mode_bytes"] = json!(word(ANIM_MODE_BYTES));
        c["cache"] = json!(anim.as_ref().map(|a| a.json(peaks, game, "animation_cache")));
    }
    let high_side = from.zip(high_bound).map(|(f, hb)| {
        let bytes = i64::from(hb) - f;
        json!({ "from": f, "bytes": bytes, "named_bytes": named_high, "unnamed_bytes": bytes - named_high })
    });

    json!({
        "loaded": base.is_some(),
        "base": base,
        "header_total": asked,
        "header_index": word(LOADER_HEADER + 0x10),
        "header_index_size": word(LOADER_HEADER + 0x14),
        "header_metadata_size": word(LOADER_HEADER + 0x18),
        "pages_taken": taken,
        "loader_end": loader_end,
        "depth": depth,
        "low_bound": word(cursors::LOW_BOUND),
        "high_bound": high_bound,
        "low_cursor": low,
        "high_cursor": high,
        "low_cursor_virtual": low_v,
        "next_allocation": high_v,
        "gap_between_cursors": gap,
        "room_after_tags": after_tags,
        "largest_total_that_fits": largest,
        "pool": pool_json,
        "carves": carves,
        "high_side": high_side,
    })
}

/// Registers `memory.tags`, and the ticker that keeps the pool's marks
/// (once a second: the entry walk reads the whole entry array).
pub fn install(agent: &Agent) {
    agent.add_game_method("memory.tags", Access::Read, |_, ctx| {
        let game = Game::of(&ctx.at);
        let mut v = ctx.with_guest(|m| {
            let m: &dyn GuestMemory = m;
            Ok(peaks::with(|p| tags(m, p, &game)))
        })?;
        v["at"] = json!(ctx.at);
        Ok(v)
    });
    agent.add_ticker("memory.tags.pool", |ctx| {
        if ctx.at.ticks % 30 != 0 {
            return;
        }
        let game = Game::of(&ctx.at);
        ctx.reader.with_guest(&mut |m| {
            let m: &dyn GuestMemory = m;
            peaks::with(|p| note_pool(m, p, &game));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use guest_layout::view::fake;

    guest_layout::record! {
        struct Entry: 0x18 {
            pages @ 0x04: i32,
            first @ 0x08: i32,
        }
    }

    fn read(m: &FakeGuest) -> Value {
        tags(m, &mut Peaks::new(), &Game::default())
    }

    /// A retail-shaped state: a map of `total` bytes at the tag base, the
    /// low cursor after it, the high cursor `room` bytes above that.
    fn loaded(total: u32, room: u32) -> FakeGuest {
        let mut m = FakeGuest::new();
        let low = 0x61000 + total.next_multiple_of(PAGE);
        m.put_u32(DEPTH, 0)
            .put_u32(cursors::LOW_BOUND, 0x61000)
            .put_u32(cursors::HIGH_BOUND, 0x3945000)
            .put_u32(cursors::LOW, low)
            .put_u32(cursors::HIGH, low + room)
            .put_u32(LOADER_BASE, map::arena::TAG_CACHE_BASE)
            .put_u32(LOADER_HEADER + 0x1c, total);
        m
    }

    #[test]
    fn an_unloaded_game_reads_as_not_loaded_with_null_figures() {
        let v = read(&FakeGuest::new());
        assert_eq!(v["loaded"], false);
        assert!(v["base"].is_null() && v["room_after_tags"].is_null());
        assert!(v["largest_total_that_fits"].is_null());
    }

    #[test]
    fn the_room_is_the_gap_from_the_pages_the_loader_took_to_the_high_cursor() {
        let m = loaded(0xf2_d123, 0x20_0000);
        let v = read(&m);
        assert_eq!(v["loaded"], true);
        assert_eq!(v["base"], 0x8006_1000u32);
        assert_eq!(v["header_total"], 0xf2_d123u32);
        assert_eq!(v["pages_taken"], 0xf2_e000u32);
        assert_eq!(v["loader_end"], 0x8006_1000u32 + 0xf2_e000);
        assert_eq!(v["next_allocation"], 0x8006_1000u32 + 0xf2_e000 + 0x20_0000);
        assert_eq!(v["gap_between_cursors"], 0x20_0000);
        assert_eq!(v["room_after_tags"], 0x20_0000);
        assert_eq!(v["largest_total_that_fits"], 0xf2_e000 + 0x20_0000);
    }

    #[test]
    fn the_cursors_are_read_at_the_arena_depth() {
        let mut m = loaded(0x10_0000, 0x1000);
        m.put_u32(DEPTH, 2)
            .put_u32(cursors::LOW + 8, 0x200_0000)
            .put_u32(cursors::HIGH + 8, 0x300_0000);
        let v = read(&m);
        assert_eq!(v["depth"], 2);
        assert_eq!(v["low_cursor"], 0x200_0000u32);
        assert_eq!(v["next_allocation"], 0x8000_0000u32 + 0x300_0000);
        // A depth past the table is unreadable, not a wild read.
        m.put_u32(DEPTH, 9);
        assert!(read(&m)["high_cursor"].is_null());
    }

    #[test]
    fn a_high_cursor_below_the_loader_end_reads_as_negative_room() {
        assert_eq!(read(&loaded(0x40_0000, 0))["room_after_tags"], 0);
        let mut m = loaded(0x40_0000, 0);
        m.put_u32(cursors::HIGH, 0x61000 + 0x30_0000);
        assert_eq!(read(&m)["room_after_tags"], -0x10_0000);
    }

    const CACHE: u32 = 0x0007_0000;
    const ENTRIES: u32 = 0x0007_1000;

    /// An lruv cache at `addr` of `pages` pages of `1 << shift` bytes,
    /// entries at `entries`, and one entry per `(first, pages)`.
    fn cache(m: &mut FakeGuest, addr: u32, entries: u32, pages: i32, shift: u32, held: &[(i32, i32)]) {
        m.put(addr, b"texture cache\0")
            .put_u32(addr + CACHE_PAGES, pages as u32)
            .put_u32(addr + CACHE_SHIFT, shift)
            .put_u32(addr + CACHE_SIGNATURE, LRUV_SIGNATURE);
        for p in 0..PRIORITIES {
            m.put_u32(addr + CACHE_REFUSED + 4 * p, NONE_REFUSED as u32);
        }
        let array = fake::datums::<Entry>(m, entries, 16);
        m.put_u32(addr + CACHE_ENTRIES, array.array.addr);
        for &(first, n) in held {
            let (_, e) = fake::push(m, &array);
            e.set_first(m, first).unwrap();
            e.set_pages(m, n).unwrap();
        }
    }

    /// [`loaded`] after `0x12c1e0`: the pool holds the `room` bytes and the
    /// high cursor has come down to the low one.
    fn pooled(total: u32, room: u32, held: &[(i32, i32)]) -> FakeGuest {
        let mut m = loaded(total, room);
        let low = 0x61000 + total.next_multiple_of(PAGE);
        m.put_u32(cursors::HIGH, low).put_u32(POOL_BASE, ALIAS + low).put_u32(POOL_CACHE, CACHE);
        cache(&mut m, CACHE, ENTRIES, (room / PAGE) as i32, 12, held);
        m
    }

    #[test]
    fn the_pool_reports_its_pages_and_what_its_entries_hold() {
        let m = pooled(0x10_0000, 0x40_0000, &[(0, 0x10), (0x100, 0x20)]);
        let v = read(&m);
        let pool = &v["pool"];
        assert_eq!(pool["name"], "texture cache");
        assert_eq!(pool["base"], ALIAS + 0x61000 + 0x10_0000);
        assert_eq!(pool["pages"], 0x400);
        assert_eq!(pool["page_bytes"], 0x1000);
        assert_eq!(pool["bytes"], 0x40_0000);
        assert_eq!(pool["entries"]["live"], 2);
        assert_eq!(pool["resident_pages"], 0x30);
        assert_eq!(pool["free_pages"], 0x400 - 0x30);
        assert_eq!(pool["end_page"], 0x120);
        assert_eq!(pool["refused"], json!([]));
        // The high side starts where the pool ends: the old high cursor.
        assert_eq!(v["high_side"]["from"], 0x61000 + 0x10_0000 + 0x40_0000);
        assert_eq!(v["high_side"]["bytes"], 0x3945000 - (0x61000 + 0x10_0000 + 0x40_0000));
    }

    #[test]
    fn a_refusal_reads_per_priority() {
        let mut m = pooled(0x10_0000, 0x40_0000, &[]);
        m.put_u32(CACHE + CACHE_REFUSED + 4 * 3, 0x40);
        assert_eq!(read(&m)["pool"]["refused"], json!([{"priority": 3, "pages": 0x40}]));
    }

    #[test]
    fn the_pool_marks_keep_the_most_pages_held() {
        let mut m = pooled(0x10_0000, 0x40_0000, &[(0, 0x80)]);
        let (mut p, g) = (Peaks::new(), Game::default());
        note_pool(&m, &mut p, &g);
        // Every entry gone: the marks stay.
        let entries = m.u32(CACHE + CACHE_ENTRIES).unwrap();
        let data = m.u32(entries + 0x44).unwrap();
        m.put_u16(data, 0);
        let v = tags(&m, &mut p, &g);
        assert_eq!(v["pool"]["resident_pages"], 0);
        assert_eq!(v["pool"]["peak_resident_pages"], 0x80);
        assert_eq!(v["pool"]["peak_end_page"], 0x80);
    }

    #[test]
    fn the_carves_above_the_pool_are_named_and_the_rest_is_unnamed() {
        let mut m = pooled(0x10_0000, 0x40_0000, &[]);
        // The game state at the very top, the animation store below it.
        let state = 0x3945000 - 0x3fe000;
        m.put_u32(crate::game_state::BACKING, ALIAS + state).put_u32(crate::game_state::BACKING_SIZE, 0x3fe000);
        let anim = state - 0x40_0000;
        m.put_u32(ANIM_BASE, ALIAS + anim).put_u32(ANIM_CACHE, 0x7_8000).put_u32(ANIM_MODE_BYTES, 0x40_0000);
        cache(&mut m, 0x7_8000, 0x7_9000, 0x800, 11, &[]);
        let v = read(&m);
        let carves = v["carves"].as_array().unwrap();
        assert_eq!(carves[0]["name"], "game_state");
        assert_eq!(carves[0]["bytes"], 0x3fe000);
        assert_eq!(carves[0]["high_side"], true);
        assert_eq!(carves[1]["name"], "animation_cache");
        assert_eq!(carves[1]["bytes"], 0x40_0000);
        assert_eq!(carves[1]["mode_bytes"], 0x40_0000);
        assert_eq!(carves[1]["cache"]["page_bytes"], 0x800);
        let high = 0x3945000 - (0x61000 + 0x10_0000 + 0x40_0000);
        assert_eq!(v["high_side"]["named_bytes"], 0x3fe000 + 0x40_0000);
        assert_eq!(v["high_side"]["unnamed_bytes"], high - 0x3fe000 - 0x40_0000);
    }

    #[test]
    fn a_cache_without_its_signature_or_with_a_wild_entry_array_is_null() {
        let mut m = pooled(0x10_0000, 0x40_0000, &[(0, 1)]);
        m.put_u32(CACHE + CACHE_ENTRIES, 0xdead_0000);
        assert!(read(&m)["pool"].is_null());
        m.put_u32(CACHE + CACHE_SIGNATURE, 0);
        assert!(read(&m)["pool"].is_null());
        // Before the load there is no pool and the high side starts at the high cursor.
        let v = read(&loaded(0x10_0000, 0x1000));
        assert!(v["pool"].is_null());
        assert_eq!(v["high_side"]["from"], 0x61000 + 0x10_0000 + 0x1000);
    }
}
