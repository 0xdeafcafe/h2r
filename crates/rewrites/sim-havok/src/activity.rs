//! The physics activity pool (tick phase 14, `0x2268e0`;
//! docs/rewrites/sim-world/sim-world.md, "The phase stores"): each entry stands for a
//! physics component, and the phase counts idle time on the entries whose
//! component is asleep, releases those idle long enough, keeps each
//! entry's squared distance to the nearest player, and ranks the live
//! entries by it, nearest first.
//!
//! The pool is a `Pool<Entry>` (retail's datum array, salts and allocation
//! state kept), the rank list is a vector of handles. An [`Entry`] holds
//! the fields this phase reads and writes; the rest of retail's `0xa0`-byte
//! entry belongs to the guest functions that still build, update and
//! release entries (`0x226ce0`, `0x228770`, `0x2266a0`, `0x226f80`) and is
//! not state here. The engine's `tick_phases::physics_activity` imports the
//! pool after each of those calls and scatters the owned fields back.
//!
//! Floats are `f32` bits: the arithmetic is the SSE `simd` crate's under
//! the game thread's masked MXCSR, so a NaN or a sticky flag is the
//! original's.

use std::any::Any;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use sim_core::fpu::fistp_f32;
use sim_world::{Handle, Pool, Reader, Record, RestoreError, Store, Writer, kind};

/// The section's layout version.
pub const VERSION: u16 = 1;
/// The most idle ticks an entry counts.
pub const IDLE_MAX: i32 = 0x7e;
/// Kinds `0x22a560` has a jump-table entry for are `0..=3`.
pub const KINDS: u32 = 4;
/// The masked MXCSR the game thread runs at.
const MXCSR: u32 = 0x1f80;

/// One activity entry's owned fields.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// `+3`: the rank among the live entries, nearest first.
    pub rank: u8,
    /// `+4`: the squared distance to the nearest player, `f32` bits.
    pub distance: u32,
    /// `+8`: set while the entry is held.
    pub held: u16,
    /// `+0xa`: ticks idle, at most [`IDLE_MAX`].
    pub idle: i8,
    /// `+0xc`: the distance kind.
    pub kind: i8,
    /// `+0x24`: the component; its low 16 bits index the components.
    pub component: u32,
    /// `+0x30..+0x3c`: links, each `u32::MAX` when unset.
    pub links: [u32; 4],
    /// `+0x68`: the point the distance is measured from, `f32` bits.
    pub point: [u32; 3],
    /// `+0x94`: the tick the entry was last seen, `u32::MAX` for never.
    pub since: u32,
}

impl Entry {
    /// Any link set.
    pub fn linked(&self) -> bool {
        self.links.iter().any(|&l| l != u32::MAX)
    }
    /// The component's index.
    pub fn component_index(&self) -> u32 {
        self.component & 0xffff
    }
}

impl Record for Entry {
    fn write(&self, w: &mut Writer) {
        w.u8(self.rank);
        w.u32(self.distance);
        w.u16(self.held);
        w.u8(self.idle as u8);
        w.u8(self.kind as u8);
        w.u32(self.component);
        for l in self.links {
            w.u32(l);
        }
        for p in self.point {
            w.u32(p);
        }
        w.u32(self.since);
    }
    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        Ok(Self {
            rank: r.u8()?,
            distance: r.u32()?,
            held: r.u16()?,
            idle: r.u8()? as i8,
            kind: r.u8()? as i8,
            component: r.u32()?,
            links: [r.u32()?, r.u32()?, r.u32()?, r.u32()?],
            point: [r.u32()?, r.u32()?, r.u32()?],
            since: r.u32()?,
        })
    }
}

/// The game clock the phase reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Clock {
    /// Ticks a second (`i16`).
    pub rate: i16,
    /// The tick length in seconds, `f32` bits.
    pub length: u32,
    /// The tick count.
    pub tick: u32,
}

/// The constants and clock the systems read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Env {
    pub clock: Clock,
    /// Seconds idle before an entry is released, `f32` bits.
    pub idle: u32,
    /// The distance's start, `f32` bits.
    pub far: u32,
    /// The distance's scale for a linked entry, `f32` bits.
    pub linked_scale: u32,
}

/// A player's view position, `f32` bits.
pub type Position = [u32; 3];

/// What step 2 decides for one entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The entry is held and awake: its idle count is cleared; the guest
    /// updates it, then [`Activity::distance`].
    Update { index: u16, handle: Handle },
    /// The entry waits: [`Activity::distance`].
    Distance { index: u16 },
    /// The guest releases the entry.
    Release { index: u16, handle: Handle },
}

/// The pool and the rank list.
pub struct Activity {
    pub pool: Pool<Entry>,
    /// The live handles, nearest first (`0x50213c`); its length less one
    /// is the last index (`0x502138`).
    pub order: Vec<u32>,
}

impl Default for Activity {
    fn default() -> Self {
        Self {
            pool: Pool::new(0, 0),
            order: Vec::new(),
        }
    }
}

impl PartialEq for Activity {
    fn eq(&self, other: &Self) -> bool {
        self.encode() == other.encode()
    }
}

impl std::fmt::Debug for Activity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Activity")
            .field("live", &self.pool.len())
            .field("high_water", &self.pool.high_water())
            .field("order", &self.order)
            .finish()
    }
}

fn ss(op: fn(&mut u32, u128, u32) -> Result<u128, simd::Xm>, a: u32, b: u32) -> u32 {
    let mut m = MXCSR;
    op(&mut m, u128::from(a), b).expect("masked SSE") as u32
}
fn add(a: u32, b: u32) -> u32 {
    ss(simd::addss, a, b)
}
fn sub(a: u32, b: u32) -> u32 {
    ss(simd::subss, a, b)
}
fn mul(a: u32, b: u32) -> u32 {
    ss(simd::mulss, a, b)
}
fn int_to_float(i: i32) -> u32 {
    let mut m = MXCSR;
    simd::cvtsi2ss(&mut m, 0, i as u32).expect("masked SSE") as u32
}
/// `comiss a, b` then `ja`: ordered and greater.
pub fn above(a: u32, b: u32) -> bool {
    let mut m = MXCSR;
    simd::comiss(&mut m, a, b).expect("masked SSE") & 0x41 == 0
}
/// `comiss a, b` then `jb`: less, or unordered.
fn below(a: u32, b: u32) -> bool {
    let mut m = MXCSR;
    simd::comiss(&mut m, a, b).expect("masked SSE") & 1 != 0
}

/// `0x22a560(kind)`: the least squared distance from `point` to a player
/// position, from `far`. A kind past the four-entry jump table is a named
/// panic.
pub fn nearest(point: [u32; 3], kind: u32, far: u32, players: &[Position]) -> u32 {
    if kind >= KINDS {
        panic!(
            "tick phase 14 (0x2268e0): 0x22a560 kind {kind:#x} is past its four-entry jump table"
        );
    }
    let mut least = far;
    for p in players {
        let dx = sub(p[0], point[0]);
        let dy = sub(p[1], point[1]);
        let dz = sub(p[2], point[2]);
        let xx = mul(dx, dx);
        let d = add(mul(dz, dz), xx);
        let d = add(d, mul(dy, dy));
        if !above(d, least) {
            least = d;
        }
    }
    least
}

/// `0x13e0e0`: the selection sort `0x13de30` uses for eight or fewer.
fn short_sort(a: &mut [u32], lo: usize, mut hi: usize, gt: &mut dyn FnMut(u32, u32) -> bool) {
    while hi > lo {
        let mut max = lo;
        for p in lo + 1..=hi {
            if gt(a[p], a[max]) {
                max = p;
            }
        }
        a.swap(max, hi);
        hi -= 1;
    }
}

/// `0x13de30`: the engine's quicksort (the CRT's, over a "greater"
/// predicate), its median the middle element, its stack explicit.
pub fn sort(a: &mut [u32], gt: &mut dyn FnMut(u32, u32) -> bool) {
    if a.len() < 2 {
        return;
    }
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let (mut lo, mut hi) = (0usize, a.len() - 1);
    loop {
        let size = hi - lo + 1;
        let mut next = None;
        if size <= 8 {
            short_sort(a, lo, hi, gt);
        } else {
            a.swap(lo + size / 2, lo);
            let mut up = lo;
            let mut down = hi + 1;
            loop {
                loop {
                    up += 1;
                    if up > hi || gt(a[up], a[lo]) {
                        break;
                    }
                }
                loop {
                    down -= 1;
                    if down <= lo || gt(a[lo], a[down]) {
                        break;
                    }
                }
                if down < up {
                    break;
                }
                a.swap(up, down);
            }
            a.swap(lo, down);
            let left = down as isize - 1 - lo as isize;
            let right = hi as isize - up as isize;
            if left >= right {
                if lo + 1 < down {
                    stack.push((lo, down - 1));
                }
                if up < hi {
                    next = Some((up, hi));
                }
            } else {
                if up < hi {
                    stack.push((up, hi));
                }
                if lo + 1 < down {
                    next = Some((lo, down - 1));
                }
            }
        }
        match next.or_else(|| stack.pop()) {
            Some((l, h)) => (lo, hi) = (l, h),
            None => return,
        }
    }
}

impl Activity {
    pub const VERSION: u16 = VERSION;

    /// The next live index after `from` (`-1` to start), with its entry.
    pub fn next_live(&self, from: i32) -> Option<(u16, &Entry)> {
        let start = from.checked_add(1)?;
        if start < 0 {
            return None;
        }
        for i in start as u32..self.pool.high_water() {
            let index = i as u16;
            if let Some(h) = self.pool.handle_at(index) {
                return self.pool.get(h).map(|e| (index, e));
            }
        }
        None
    }

    /// Step 2 for the live entry at `index`. `awake` is whether its
    /// component has an awake body; it matters only to a held entry, so the
    /// caller reads it for one.
    pub fn step(&mut self, index: u16, env: &Env, awake: bool) -> Step {
        let handle = self.pool.handle_at(index).expect("step on a live index");
        let e = self
            .pool
            .get_mut(handle)
            .expect("a live handle has a record");
        if e.held != 0 && awake {
            e.idle = 0;
            return Step::Update { index, handle };
        }
        e.idle = (i32::from(e.idle) + 1).min(IDLE_MAX) as i8;
        let release = Step::Release { index, handle };
        if !e.linked() {
            if e.since == u32::MAX {
                return release;
            }
            let limit = fistp_f32(f32::from_bits(mul(
                int_to_float(i32::from(env.clock.rate)),
                env.idle,
            )));
            if (env.clock.tick.wrapping_sub(e.since) as i32) > limit {
                return release;
            }
        }
        let seconds = mul(int_to_float(i32::from(e.idle)), env.clock.length);
        if below(seconds, env.idle) {
            Step::Distance { index }
        } else {
            release
        }
    }

    /// Step 2e: the entry's distance to the nearest of `players`.
    pub fn distance(&mut self, index: u16, env: &Env, players: &[Position]) {
        let Some(h) = self.pool.handle_at(index) else {
            return;
        };
        let Some(e) = self.pool.get_mut(h) else {
            return;
        };
        let d = nearest(e.point, e.kind as i32 as u32, env.far, players);
        e.distance = if e.linked() {
            mul(d, env.linked_scale)
        } else {
            d
        };
    }

    /// Step 4: the live handles nearest first, each entry's rank its place.
    pub fn rank(&mut self) {
        let mut order: Vec<u32> = self.pool.iter().map(|(h, _)| h.raw()).collect();
        if order.len() > 1 {
            let pool = &self.pool;
            let distance = |h: u32| {
                pool.handle_at((h & 0xffff) as u16)
                    .and_then(|h| pool.get(h))
                    .map_or(0, |e| e.distance)
            };
            sort(&mut order, &mut |a, b| above(distance(a), distance(b)));
        }
        for (k, h) in order.iter().enumerate() {
            if let Some(e) = self
                .pool
                .handle_at((h & 0xffff) as u16)
                .and_then(|h| self.pool.get_mut(h))
            {
                e.rank = k as u8;
            }
        }
        self.order = order;
    }

    /// The last index of the rank list, `u32::MAX` when empty
    /// (`0x502138`).
    pub fn last(&self) -> u32 {
        (self.order.len() as u32).wrapping_sub(1)
    }

    /// The section's canonical bytes: the pool, then the rank list.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        let pool = self.pool.encode();
        w.u32(pool.len() as u32);
        w.bytes(&pool);
        w.u32(self.order.len() as u32);
        for h in &self.order {
            w.u32(*h);
        }
        w.finish()
    }

    /// A saved section, checked.
    pub fn decode(version: u16, body: &[u8]) -> Result<Self, RestoreError> {
        let bad = |what| RestoreError::Corrupt {
            kind: kind::ACTIVITY,
            what,
        };
        if version != VERSION {
            return Err(RestoreError::SectionVersion {
                kind: kind::ACTIVITY,
                version,
            });
        }
        let mut r = Reader::new(body);
        let len = r.u32()? as usize;
        let pool_bytes = r.take(len)?;
        let capacity = Reader::new(pool_bytes).u32()?;
        let pool = Pool::<Entry>::decode(kind::ACTIVITY, capacity, 0, 1, pool_bytes)?;
        let n = r.u32()?;
        if n > pool.len() {
            return Err(bad("rank list longer than the pool"));
        }
        let mut order = Vec::with_capacity(n as usize);
        for _ in 0..n {
            order.push(r.u32()?);
        }
        r.end(kind::ACTIVITY)?;
        Ok(Self { pool, order })
    }
}

/// The activity state shared between the world (which saves it) and the
/// tick (which steps it).
pub type Shared = Arc<Mutex<Activity>>;

/// The process's activity pool.
pub static ACTIVITY: LazyLock<Shared> = LazyLock::new(Shared::default);

/// The state, whatever a panicked holder left.
pub fn lock(a: &Mutex<Activity>) -> MutexGuard<'_, Activity> {
    a.lock().unwrap_or_else(|e| e.into_inner())
}

/// The world's activity store (`World::attach`).
pub struct ActivityStore(pub Shared);

impl Store for ActivityStore {
    fn kind(&self) -> u16 {
        kind::ACTIVITY
    }
    fn version(&self) -> u16 {
        VERSION
    }
    fn encode(&self) -> Vec<u8> {
        lock(&self.0).encode()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(Activity::decode(version, body)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(s) = state.downcast::<Activity>() {
            *lock(&self.0) = *s;
        }
    }
}

#[cfg(test)]
mod tests;
