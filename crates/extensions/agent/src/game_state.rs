//! `memory.state` (docs/extensions/agent/agent-api-world.md, "`memory.state`"):
//! the fixed game-state block, how much of it is taken and how much is free,
//! so the room for larger AI arrays can be read from a running game
//! (docs/engine/sim-ai/ai-port-plan.md, "Fixed counts").
//!
//! `0x123b30` carves the block off the tag arena's high cursor (`0x214f10`:
//! `0x3be000 + 0x40000` bytes, base and size kept at `[0x5020dc]` and
//! `[0x5020e0]`), keeps its virtual base at `[0x4e6080]` and clears
//! `0x3fe000` bytes. Allocations bump the cursor `[0x4e6084]` up from the
//! base, inline in each system's initialiser or through the allocator
//! object it leaves at `[0x510c2c]` (vtable `0x453498`, whose `+0` is
//! `0x124700`: round up to 4, bump `[0x4e6084]`, feed the size to the CRC
//! `[0x4e608c]`). Neither checks the end. A few carves come down from the
//! top (`[0x4e6088]`, the decal stream's `0x14000`). `0x123c20` protects the
//! first `0x3be000` bytes read-write and the last `0x40000` write-combined.
//!
//! The block keeps no list of what it holds. With `arrays` the method scans
//! it for datum-array headers (signature `d@t@` at `+0x2c`) and lruv caches
//! (`eeew` at `+0x68`).
//!
//! `[0x510800]` is another arena: `0x11cc20`'s, which the sound system's
//! create allocates from (`sim_sound::lifecycle`). The AI arrays are not in
//! it: `0x1dfae0` and the other AI makers call through `[0x510c2c]`.

use agent_proto::{RpcError, code};
use guest_layout::GuestMemory;
use guest_layout::datum::{SIGNATURE, bitmap_bytes, layout};
use serde_json::{Value, json};

use crate::peaks::{self, Game, Peaks};
use crate::{Access, Agent};

/// `[0x4e6080]`: the block's virtual base.
pub(crate) const BASE: u32 = guest_layout::points::GAME_STATE_BASE.base;
/// `[0x4e6084]`: the bytes taken from the bottom.
const USED: u32 = 0x004e_6084;
/// `[0x4e6088]`: the bytes taken from the top.
const TOP: u32 = 0x004e_6088;
/// `[0x4e608c]`: the CRC-32 of every size handed out (`0x163ba0`).
const SIZE_CRC: u32 = 0x004e_608c;
/// `[0x4e6094]`: the `0x1288`-byte header `0x123b30` puts first.
const HEADER: u32 = 0x004e_6094;
/// `[0x510c2c]`: the allocator object the array makers are handed.
pub(crate) const ALLOCATOR: u32 = 0x0051_0c2c;
/// `[0x5020dc]`, `[0x5020e0]`: the arena carve `0x214f10` made and the bytes asked.
pub(crate) const BACKING: u32 = 0x0050_20dc;
pub(crate) const BACKING_SIZE: u32 = 0x0050_20e0;
/// The block's bytes (`0x123b63`: `0xff800` dwords cleared).
pub const SIZE: u32 = 0x003f_e000;
/// The top bytes `0x123c20` protects write-combined (`0x404`).
pub const WRITE_COMBINED: u32 = 0x0004_0000;
/// `0x11cc20`'s arena: base, bytes taken, size CRC.
const SIDE_BASE: u32 = 0x0051_0800;
const SIDE_USED: u32 = 0x0051_0804;
const SIDE_CRC: u32 = 0x0051_0808;
/// An lruv cache's signature at `+0x68` (`0x13d170`).
pub(crate) const LRUV_SIGNATURE: u32 = 0x7765_6565;
const LRUV_SIGNATURE_AT: u32 = 0x68;
/// The largest capacity a datum array can have: a handle's index is 16 bits.
const CAPACITY_MAX: i32 = 0xffff;
/// A sane element size bound for the scan.
const ELEMENT_MAX: i32 = 0x10_0000;

/// One datum-array header, checked: the signature, a NUL-terminated name,
/// and counts within the capacity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ArrayHead {
    pub header: u32,
    pub name: String,
    pub capacity: i32,
    pub element_size: i32,
    pub high_water: i32,
    pub live: i32,
    pub data: u32,
}

fn word(b: &[u8], at: u32) -> Option<u32> {
    let at = at as usize;
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// The name at `+0`: printable bytes up to a NUL within the 32.
fn name(b: &[u8]) -> Option<String> {
    let field = b.get(..0x20)?;
    let end = field.iter().position(|&c| c == 0)?;
    let s = &field[..end];
    (!s.is_empty() && s.iter().all(|c| (0x20..0x7f).contains(c))).then(|| String::from_utf8_lossy(s).into_owned())
}

impl ArrayHead {
    /// Decodes the `0x4c` header bytes at `header`; `None` unless they look
    /// like a datum array's.
    pub(crate) fn parse(header: u32, b: &[u8]) -> Option<Self> {
        if word(b, layout::SIGNATURE)? != SIGNATURE {
            return None;
        }
        let i = |at| word(b, at).map(|w| w as i32);
        let capacity = i(layout::MAXIMUM_COUNT)?;
        let element_size = i(layout::ELEMENT_SIZE)?;
        let high_water = i(layout::HIGH_WATER)?;
        let live = i(layout::ACTIVE_COUNT)?;
        if !(1..=CAPACITY_MAX).contains(&capacity)
            || !(1..=ELEMENT_MAX).contains(&element_size)
            || !(0..=capacity).contains(&high_water)
            || !(0..=capacity).contains(&live)
        {
            return None;
        }
        Some(Self { header, name: name(b)?, capacity, element_size, high_water, live, data: word(b, layout::DATA)? })
    }

    /// Reads and checks the header at `header`.
    pub(crate) fn read(m: &dyn GuestMemory, header: u32) -> Option<Self> {
        if header == 0 {
            return None;
        }
        Self::parse(header, &m.bytes(header, layout::HEADER_SIZE as usize).ok()?)
    }

    /// The header, the elements and the bitmap.
    pub(crate) fn bytes(&self) -> u64 {
        u64::from(layout::HEADER_SIZE)
            + self.capacity as u64 * self.element_size as u64
            + u64::from(bitmap_bytes(self.capacity))
    }
}

/// The block's words; a word that cannot be read is `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Block {
    pub base: Option<u32>,
    pub used: Option<u32>,
    pub top: Option<u32>,
}

impl Block {
    pub(crate) fn read(m: &dyn GuestMemory) -> Self {
        let w = |at| m.u32(at).ok();
        Self { base: w(BASE).filter(|b| *b != 0), used: w(USED), top: w(TOP) }
    }

    /// Bytes taken from both ends.
    pub(crate) fn taken(&self) -> Option<i64> {
        Some(i64::from(self.used?) + i64::from(self.top?))
    }
}

/// Notes the bytes taken; the mark, or `None` with no block.
pub(crate) fn note(m: &dyn GuestMemory, peaks: &mut Peaks, game: &Game) -> Option<i64> {
    let b = Block::read(m);
    Some(peaks.note(game, "taken", "game_state", b.base?, b.taken()?))
}

/// Every datum array and lruv cache whose header lies in `bytes`, the
/// block's contents read at `base`.
fn scan(base: u32, bytes: &[u8]) -> Vec<Value> {
    let mut rows = Vec::new();
    let mut at = 0u32;
    while (at as usize).saturating_add(layout::HEADER_SIZE as usize) <= bytes.len() {
        let rest = &bytes[at as usize..];
        let header = base.wrapping_add(at);
        if let Some(a) = ArrayHead::parse(header, rest) {
            rows.push(json!({
                "kind": "datum_array",
                "name": a.name,
                "offset": at,
                "header": header,
                "capacity": a.capacity,
                "element_size": a.element_size,
                "live": a.live,
                "high_water": a.high_water,
                "bytes": a.bytes(),
            }));
        } else if word(rest, LRUV_SIGNATURE_AT) == Some(LRUV_SIGNATURE)
            && let Some(n) = name(rest)
        {
            rows.push(json!({
                "kind": "lruv",
                "name": n,
                "offset": at,
                "header": header,
                "pages": word(rest, 0x30).map(|p| p as i32),
            }));
        }
        at += 4;
    }
    rows
}

/// `memory.state`'s answer. `peak` is the mark of the bytes taken.
pub fn state(m: &dyn GuestMemory, peak: Option<i64>, arrays: bool) -> Value {
    let w = |at: u32| m.u32(at).ok();
    let b = Block::read(m);
    let size = i64::from(SIZE);
    let free = b.taken().map(|t| size - t);
    let allocator = w(ALLOCATOR).filter(|a| *a != 0);
    let mut v = json!({
        "allocated": b.base.is_some(),
        "base": b.base,
        "size": SIZE,
        "used": b.used,
        "top": b.top,
        "free": free,
        "write_combined_from": SIZE - WRITE_COMBINED,
        "free_below_write_combined": b.used.map(|u| i64::from(SIZE - WRITE_COMBINED) - i64::from(u)),
        "peak_taken": peak,
        "least_free": peak.map(|p| size - p),
        "size_crc": w(SIZE_CRC),
        "header": w(HEADER),
        "allocator": allocator,
        "allocator_alloc": allocator.and_then(w).and_then(w),
        "backing": { "base": w(BACKING), "asked": w(BACKING_SIZE) },
        "side_arena": { "base": w(SIDE_BASE), "used": w(SIDE_USED), "size_crc": w(SIDE_CRC) },
    });
    if arrays {
        match b.base.map(|base| (base, m.bytes(base, SIZE as usize))) {
            Some((base, Ok(bytes))) => {
                let rows = scan(base, &bytes);
                let listed: u64 = rows.iter().filter_map(|r| r["bytes"].as_u64()).sum();
                v["arrays"] = json!(rows);
                v["listed_bytes"] = json!(listed);
            }
            Some((_, Err(e))) => {
                v["arrays"] = Value::Null;
                v["arrays_error"] = json!(format!("the block is unreadable at {:#x}", e.addr));
            }
            None => v["arrays"] = Value::Null,
        }
    }
    v
}

fn arrays_requested(p: &Value) -> Result<bool, RpcError> {
    if p.is_null() || p.as_object().is_some_and(|o| o.is_empty()) {
        return Ok(false);
    }
    if let Some(o) = p.as_object()
        && o.len() == 1
        && let Some(Value::Bool(v)) = o.get("arrays")
    {
        return Ok(*v);
    }
    Err(RpcError::new(code::INVALID_PARAMS, "memory.state accepts only an optional arrays boolean"))
}

/// Registers `memory.state` and the ticker that keeps its mark.
pub fn install(agent: &Agent) {
    agent.add_game_method("memory.state", Access::Read, |p, ctx| {
        let arrays = arrays_requested(&p)?;
        let game = Game::of(&ctx.at);
        let mut v = ctx.with_guest(|m| {
            let m: &dyn GuestMemory = m;
            let peak = peaks::with(|p| note(m, p, &game));
            Ok(state(m, peak, arrays))
        })?;
        v["at"] = json!(ctx.at);
        Ok(v)
    });
    agent.add_ticker("memory.state", |ctx| {
        let game = Game::of(&ctx.at);
        ctx.reader.with_guest(&mut |m| {
            let m: &dyn GuestMemory = m;
            peaks::with(|p| note(m, p, &game));
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use guest_layout::view::fake;

    const BLOCK: u32 = 0x8300_0000;

    /// A block at [`BLOCK`] with `used` bytes from the bottom and `top`
    /// from the top. Only the first pages are mapped; tests that scan map
    /// the whole block.
    fn block(used: u32, top: u32) -> FakeGuest {
        let mut m = FakeGuest::new();
        m.put_u32(BASE, BLOCK).put_u32(USED, used).put_u32(TOP, top).put_u32(SIZE_CRC, 0x1234_5678);
        m.put_u32(ALLOCATOR, BLOCK + 0x1288).put_u32(BLOCK + 0x1288, 0x0045_3498).put_u32(0x0045_3498, 0x0012_4700);
        m.put_u32(BACKING, BLOCK).put_u32(BACKING_SIZE, SIZE);
        m
    }

    #[test]
    fn a_game_with_no_block_reads_as_not_allocated() {
        let v = state(&FakeGuest::new(), None, false);
        assert_eq!(v["allocated"], false);
        assert!(v["free"].is_null() && v["used"].is_null());
        assert!(v.get("arrays").is_none());
    }

    #[test]
    fn free_is_the_block_less_both_ends() {
        let mut m = block(0x2f_0000, 0x1_4000);
        m.put_u32(SIDE_BASE, 0x8370_0000).put_u32(SIDE_USED, 0x4000).put_u32(SIDE_CRC, 0x9abc_def0);
        let v = state(&m, Some(0x31_0000), false);
        assert_eq!(v["allocated"], true);
        assert_eq!(v["base"], BLOCK);
        assert_eq!(v["size"], SIZE);
        assert_eq!(v["free"], i64::from(SIZE) - 0x2f_0000 - 0x1_4000);
        assert_eq!(v["free_below_write_combined"], 0x3b_e000 - 0x2f_0000);
        assert_eq!(v["least_free"], i64::from(SIZE) - 0x31_0000);
        assert_eq!(v["allocator"], BLOCK + 0x1288);
        assert_eq!(v["allocator_alloc"], 0x0012_4700);
        assert_eq!(v["backing"]["asked"], SIZE);
        assert_eq!(v["side_arena"], serde_json::json!({ "base": 0x8370_0000u32, "used": 0x4000, "size_crc": 0x9abc_def0u32 }));
    }

    #[test]
    fn an_overrun_reads_as_negative_room() {
        let v = state(&block(SIZE, 0x1_4000), None, false);
        assert_eq!(v["free"], -0x1_4000);
    }

    #[test]
    fn the_mark_keeps_the_most_taken() {
        let mut p = Peaks::new();
        let g = Game::default();
        let mut m = block(0x10_0000, 0);
        assert_eq!(note(&m, &mut p, &g), Some(0x10_0000));
        m.put_u32(USED, 0x20_0000);
        assert_eq!(note(&m, &mut p, &g), Some(0x20_0000));
        m.put_u32(USED, 0x18_0000);
        assert_eq!(note(&m, &mut p, &g), Some(0x20_0000));
        assert_eq!(note(&FakeGuest::new(), &mut p, &g), None);
    }

    #[test]
    fn the_scan_lists_the_datum_arrays_and_caches_in_the_block() {
        let mut m = block(0x9_0000, 0);
        m.map(BLOCK, SIZE);
        let actors = fake::datums::<guest_layout::actor::Actor>(&mut m, BLOCK + 0x2000, 4);
        fake::push(&mut m, &actors);
        // `fake::datums` names the array "fake".
        m.put(BLOCK + 0x8_0000, b"actor firing-position owners\0").put_u32(BLOCK + 0x8_0000 + 0x68, LRUV_SIGNATURE)
            .put_u32(BLOCK + 0x8_0000 + 0x30, 0x100);
        let v = state(&m, None, true);
        let rows = v["arrays"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert_eq!(rows[0]["kind"], "datum_array");
        assert_eq!(rows[0]["name"], "fake");
        assert_eq!(rows[0]["offset"], 0x2000);
        assert_eq!(rows[0]["capacity"], 4);
        assert_eq!(rows[0]["live"], 1);
        assert_eq!(rows[0]["element_size"], 0x888);
        assert_eq!(rows[0]["bytes"], 0x4c + 4 * 0x888 + 4);
        assert_eq!(rows[1]["kind"], "lruv");
        assert_eq!(rows[1]["pages"], 0x100);
        assert_eq!(v["listed_bytes"], 0x4c + 4 * 0x888 + 4);
    }

    #[test]
    fn an_unreadable_block_answers_an_error_field_not_a_fault() {
        let v = state(&block(0x1000, 0), None, true);
        assert!(v["arrays"].is_null());
        assert!(v["arrays_error"].as_str().unwrap().contains("unreadable"));
    }

    #[test]
    fn a_header_with_counts_past_its_capacity_is_not_an_array() {
        let mut b = vec![0u8; 0x4c];
        b[..5].copy_from_slice(b"actor");
        b[0x2c..0x30].copy_from_slice(&SIGNATURE.to_le_bytes());
        b[0x20..0x24].copy_from_slice(&256i32.to_le_bytes());
        b[0x24..0x28].copy_from_slice(&0x888i32.to_le_bytes());
        assert!(ArrayHead::parse(0, &b).is_some());
        b[0x3c..0x40].copy_from_slice(&257i32.to_le_bytes());
        assert!(ArrayHead::parse(0, &b).is_none());
        // A short buffer is not a fault either.
        assert!(ArrayHead::parse(0, &b[..0x30]).is_none());
    }

    #[test]
    fn only_an_arrays_boolean_is_accepted() {
        assert!(!arrays_requested(&Value::Null).unwrap());
        assert!(!arrays_requested(&json!({})).unwrap());
        assert!(arrays_requested(&json!({"arrays": true})).unwrap());
        assert!(arrays_requested(&json!({"arrays": 1})).is_err());
        assert!(arrays_requested(&json!({"arrays": true, "x": 1})).is_err());
    }
}
