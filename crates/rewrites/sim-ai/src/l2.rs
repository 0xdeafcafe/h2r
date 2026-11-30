//! Lane 2's shared helpers: the records of the arrays lane 2 walks, taken as retail takes them,
//! by the handle's low word with no salt compare. A free slot is where retail reads whatever
//! the array holds: a named crash.

use std::any::TypeId;
use std::sync::Mutex;

use sim_world::{Handle, Pool};

use crate::records::{Clump, CommandScript, FiringSet, Joint, Prop, PropRef, Track};
use crate::store::Ai;

/// The all-ones word retail uses for none.
pub const NONE: u32 = u32::MAX;

/// A free slot, or an index beyond the pool, is a named gap logged once per array (`what`): retail
/// reads whatever the array holds there. A pool keeps no record of a freed slot, so the answer is
/// the record's zeroed default, as a never-used slot reads.
fn free_slot<T>(pool: &Pool<T>, raw: u32, what: &str) {
    static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.iter().any(|w| w == what) && !logging::gap::panics() {
        return;
    }
    seen.push(what.to_string());
    drop(seen);
    let index = raw & 0xffff;
    let why = if index >= pool.capacity() { "beyond the pool's capacity" } else { "free" };
    logging::gap!(
        (),
        "sim-ai gap: {what} slot {index:#x} is {why} (capacity {:#x}, handle {raw:#x}); reading a zeroed record",
        pool.capacity()
    );
}

/// The leaked record of type `T`, reset to its default: what a free slot reads.
fn scratch<T: Default + Send + 'static>() -> *mut T {
    static MAP: Mutex<Vec<(TypeId, usize)>> = Mutex::new(Vec::new());
    let mut map = MAP.lock().unwrap_or_else(|e| e.into_inner());
    let id = TypeId::of::<T>();
    let p = match map.iter().find(|(t, _)| *t == id) {
        Some(&(_, p)) => p as *mut T,
        None => {
            let p = Box::into_raw(Box::new(T::default()));
            map.push((id, p as usize));
            p
        }
    };
    // SAFETY: `p` is a live leaked `T`; the game thread is the only caller and holds no
    // reference to the previous free-slot answer across a call.
    unsafe { *p = T::default() };
    p
}

fn slot<'a, T: Default + Send + 'static>(pool: &'a Pool<T>, raw: u32, what: &str) -> &'a T {
    match pool.handle_at(raw as u16).and_then(|h| pool.get(h)) {
        Some(r) => r,
        None => {
            free_slot(pool, raw, what);
            // SAFETY: the leaked default is never freed.
            unsafe { &*scratch::<T>() }
        }
    }
}

fn slot_mut<'a, T: Default + Send + 'static>(pool: &'a mut Pool<T>, raw: u32, what: &str) -> &'a mut T {
    let Some(h) = pool.handle_at(raw as u16) else {
        free_slot(pool, raw, what);
        // SAFETY: a throwaway record the caller's writes land in; the next free-slot read resets
        // it, and the game thread holds one such answer at a time.
        return unsafe { &mut *scratch::<T>() };
    };
    pool.get_mut(h).expect("a handle just read is live")
}

/// The handle of the slot `raw` names (the low word), for a call that takes a handle. A free slot
/// is a named gap and answers none, which every call that takes it refuses as stale.
pub fn handle<T>(pool: &Pool<T>, raw: u32, what: &str) -> Handle {
    match pool.handle_at(raw as u16) {
        Some(h) => h,
        None => {
            free_slot(pool, raw, what);
            Handle::NONE
        }
    }
}

pub fn prop(ai: &Ai, raw: u32) -> &Prop {
    slot(&ai.props, raw, "prop")
}
pub fn prop_mut(ai: &mut Ai, raw: u32) -> &mut Prop {
    slot_mut(&mut ai.props, raw, "prop")
}
pub fn prop_ref(ai: &Ai, raw: u32) -> &PropRef {
    slot(&ai.prop_refs, raw, "prop reference")
}
pub fn prop_ref_mut(ai: &mut Ai, raw: u32) -> &mut PropRef {
    slot_mut(&mut ai.prop_refs, raw, "prop reference")
}
pub fn track(ai: &Ai, raw: u32) -> &Track {
    slot(&ai.tracks, raw, "track")
}
pub fn track_mut(ai: &mut Ai, raw: u32) -> &mut Track {
    slot_mut(&mut ai.tracks, raw, "track")
}
pub fn clump(ai: &Ai, raw: u32) -> &Clump {
    slot(&ai.clumps, raw, "clump")
}
pub fn clump_mut(ai: &mut Ai, raw: u32) -> &mut Clump {
    slot_mut(&mut ai.clumps, raw, "clump")
}
pub fn command_script(ai: &Ai, raw: u32) -> &CommandScript {
    slot(&ai.command_scripts, raw, "command script")
}
pub fn command_script_mut(ai: &mut Ai, raw: u32) -> &mut CommandScript {
    slot_mut(&mut ai.command_scripts, raw, "command script")
}
pub fn firing_set(ai: &Ai, raw: u32) -> &FiringSet {
    slot(&ai.firing_sets, raw, "firing set")
}
pub fn firing_set_mut(ai: &mut Ai, raw: u32) -> &mut FiringSet {
    slot_mut(&mut ai.firing_sets, raw, "firing set")
}
pub fn squad(ai: &Ai, raw: u32) -> &crate::records::Squad {
    slot(&ai.squads, raw, "squad")
}
pub fn squad_mut(ai: &mut Ai, raw: u32) -> &mut crate::records::Squad {
    slot_mut(&mut ai.squads, raw, "squad")
}
pub fn joint(ai: &Ai, raw: u32) -> &Joint {
    slot(&ai.joints, raw, "joint")
}
pub fn joint_mut(ai: &mut Ai, raw: u32) -> &mut Joint {
    slot_mut(&mut ai.joints, raw, "joint")
}

/// `cvtsi2ss` of the tick rate times `scale` stored as an `f32` and rounded by `fistp` under the
/// game thread's control word (`[0x510c54]+2` is the rate): the whole ticks a duration in
/// seconds-worth lasts, as `perception` and `targeting` convert them.
pub fn ticks(cx: &crate::cx::AiCx, scale: f32) -> i32 {
    let product = f32::from(cx.tick.rate_hz as i16) * scale;
    let x = crate::fp::x87();
    x.fist32(crate::fp::ld(&x, product))
}

/// Byte reads and writes at an offset of a record or block, in retail layout.
pub fn rd8(b: &[u8], o: usize) -> u8 {
    b[o]
}
pub fn rd16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
pub fn rd32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}
pub fn rdf(b: &[u8], o: usize) -> f32 {
    f32::from_bits(rd32(b, o))
}
pub fn wr8(b: &mut [u8], o: usize, v: u8) {
    b[o] = v;
}
pub fn wr16(b: &mut [u8], o: usize, v: u16) {
    b[o..o + 2].copy_from_slice(&v.to_le_bytes());
}
pub fn wr32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_le_bytes());
}
pub fn wrf(b: &mut [u8], o: usize, v: f32) {
    wr32(b, o, v.to_bits());
}
/// Three floats at `o`.
pub fn rd_vec(b: &[u8], o: usize) -> [f32; 3] {
    [rdf(b, o), rdf(b, o + 4), rdf(b, o + 8)]
}
pub fn wr_vec(b: &mut [u8], o: usize, v: [f32; 3]) {
    wrf(b, o, v[0]);
    wrf(b, o + 4, v[1]);
    wrf(b, o + 8, v[2]);
}

/// The rows of the perception-kind table (`0x470f10`, 16 bytes a row, 9 rows): the words at `+6`
/// and `+8` are the ones the AI reads. An index outside the table is a named gap: it answers zeros.
const KIND_ROWS: [(i16, i16); 9] = [(-1, -1), (2, 2), (1, 0), (1, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0)];

/// `(word +6, word +8)` of the kind's row of the table at `0x470f10`.
pub fn kind_row(kind: i16, addr: u32) -> (i16, i16) {
    match usize::try_from(kind).ok().and_then(|k| KIND_ROWS.get(k)) {
        Some(&r) => r,
        None => logging::gap!((0, 0), "sim-ai gap: the perception-kind table beyond its nine rows: kind {kind} ({addr:#x})"),
    }
}

/// The word at `+4` of each kind's row of the table at `0x470f10`.
const KIND_ROWS4: [i16; 9] = [-1, 2, 2, 2, 1, 1, 1, 1, 1];

/// The word at `+4` of the kind's row: 1 for the kinds whose prop's observation is made when an actor
/// first notices it (`25c230`). An index outside the table is a named gap: it answers zeros.
pub fn kind_row4(kind: i16, addr: u32) -> i16 {
    match usize::try_from(kind).ok().and_then(|k| KIND_ROWS4.get(k)) {
        Some(&r) => r,
        None => logging::gap!(0, "sim-ai gap: the perception-kind table beyond its nine rows: kind {kind} ({addr:#x})"),
    }
}

/// The bytes of an observation block: `0x6a`, inside a prop at `+0x58` or a track at `+4`.
pub const OBS_LEN: usize = 0x6a;

/// Where an observation block lives (`25d690`): in a prop's bytes at `+0x58` or a track's at `+4`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obs {
    /// The prop in the slot the word names.
    Prop(u32),
    /// The track in the slot the word names.
    Track(u32),
}

impl Obs {
    /// The block's bytes.
    pub fn bytes<'a>(&self, ai: &'a Ai) -> &'a [u8] {
        match *self {
            Obs::Prop(p) => &prop(ai, p).bytes[0x58..0x58 + OBS_LEN],
            Obs::Track(t) => &track(ai, t).bytes[4..4 + OBS_LEN],
        }
    }

    /// The block's bytes, writable.
    pub fn bytes_mut<'a>(&self, ai: &'a mut Ai) -> &'a mut [u8] {
        match *self {
            Obs::Prop(p) => &mut prop_mut(ai, p).bytes[0x58..0x58 + OBS_LEN],
            Obs::Track(t) => &mut track_mut(ai, t).bytes[4..4 + OBS_LEN],
        }
    }
}

/// The block of a track at `+0x70` (`0xb4` bytes), as `25d700` returns it.
pub fn track_block(t: &Track) -> &[u8] {
    &t.bytes[0x70..0x70 + 0xb4]
}

/// As [`track_block`], writable.
pub fn track_block_mut(t: &mut Track) -> &mut [u8] {
    &mut t.bytes[0x70..0x70 + 0xb4]
}

/// The block of the track in the slot `raw` names, writable: `track_block_mut` of `track_mut`.
pub fn tb<'a>(cx: &'a mut crate::cx::AiCx<'_>, raw: u32) -> &'a mut [u8] {
    track_block_mut(track_mut(&mut cx.ai, raw))
}

/// A byte of an object's body.
pub fn body_u8(cx: &crate::cx::AiCx, object: u32, off: u32) -> u8 {
    cx.obj(object).field(guest_layout::Off::<u8>::new(off))
}

/// A word of an object's body.
pub fn body_u16(cx: &crate::cx::AiCx, object: u32, off: u32) -> u16 {
    cx.obj(object).field(guest_layout::Off::<u16>::new(off))
}

/// A dword of an object's body.
pub fn body_u32(cx: &crate::cx::AiCx, object: u32, off: u32) -> u32 {
    cx.obj(object).field(guest_layout::Off::<u32>::new(off))
}

/// A float of an object's body.
pub fn body_f32(cx: &crate::cx::AiCx, object: u32, off: u32) -> f32 {
    cx.obj(object).field(guest_layout::Off::<f32>::new(off))
}

#[cfg(test)]
mod free_slot_tests {
    use super::*;

    fn reads(pool: &mut Pool<PropRef>) {
        assert_eq!(*slot(pool, 0, "test prop reference"), PropRef::default());
        assert_eq!(*slot(pool, 0x18b0, "test prop reference"), PropRef::default());
        slot_mut(pool, 0x18b0, "test prop reference").bytes[8] = 7;
        assert_eq!(*slot(pool, 0x18b0, "test prop reference"), PropRef::default());
        assert_eq!(handle(pool, 0x18b0, "test prop reference"), Handle::NONE);
    }

    /// A free slot and an index beyond the capacity read a zeroed record (logged once); under
    /// `H2_GAPS=panic` (every xtask run) the same read panics.
    #[test]
    fn a_free_slot_reads_a_zeroed_record_or_panics_under_gaps_panic() {
        let mut pool: Pool<PropRef> = Pool::new(16, 0x1234);
        let h = pool.alloc(PropRef::default()).unwrap();
        pool.free(h).unwrap();
        if logging::gap::panics() {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| reads(&mut pool)));
            assert!(r.is_err());
        } else {
            reads(&mut pool);
        }
    }
}
