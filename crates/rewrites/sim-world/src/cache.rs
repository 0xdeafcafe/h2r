//! The resource cache's tick state and its system (phase 24, `0x123430`;
//! docs/rewrites/sim-world/sim-world.md, "The phase stores"), as typed records the world
//! saves under `kind::CACHE`. Pure: retail's layout appears only at the
//! engine's import and scatter (`engine::frame_services::resource_cache`).
//!
//! The cache is on when [`Cache::on`] and [`Cache::live`]. Each tick its
//! frame counter steps (at [`AGE_MAX`] the entries' ages are renormalised
//! instead), its eight age bounds reset, and up to [`MAX_STARTED`]
//! pending requests are started: a request whose target already has an
//! entry is freed, one without is placed and read, then freed. Placing and
//! reading are the cache's own allocator and I/O, so they stay guest calls
//! (named in the engine's glue); this module decides which request is next
//! and what happens to it.

use std::any::Any;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};

use crate::pool::{Handle, Pool, Record, StaleHandle};
use crate::save::{Reader, RestoreError, Writer};
use crate::{Store, kind};

/// The section's layout version.
pub const VERSION: u16 = 1;
/// The largest age, and what the bounds reset to.
pub const AGE_MAX: u32 = 0x7fff_ffff;
/// The frame counter after a renormalise.
pub const FRAME_AFTER_WRAP: u32 = 0x101;
/// At most this many requests are started at once.
pub const MAX_STARTED: u32 = 8;
/// A queue deeper than this starts nothing.
pub const QUEUE_LIMIT: i32 = 0x19;
/// The age bounds the frame resets.
pub const BOUNDS: usize = 8;

/// One cached entry. Only its age is the tick's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Entry `+0x14`.
    pub age: u32,
}

impl Record for Entry {
    fn write(&self, w: &mut Writer) {
        w.u32(self.age);
    }
    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        Ok(Self { age: r.u32()? })
    }
}

/// One placed entry: a read in flight or done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    /// Byte `+4` is 0: the read has started and is not done.
    pub started: bool,
}

impl Record for Placed {
    fn write(&self, w: &mut Writer) {
        w.u8(u8::from(self.started));
    }
    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        Ok(Self {
            started: r.u8()? != 0,
        })
    }
}

/// One pending request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    /// Request `+4`.
    pub priority: u32,
    /// Request `+8`: the target resource's address (another subsystem's).
    /// Whether it has an entry already (`[target + 0xc]` is not -1) is that
    /// subsystem's: [`Cache::next_request`] asks for it when it needs it.
    pub target: u32,
}

impl Record for Request {
    fn write(&self, w: &mut Writer) {
        w.u32(self.priority);
        w.u32(self.target);
    }
    fn read(r: &mut Reader<'_>) -> Result<Self, RestoreError> {
        Ok(Self {
            priority: r.u32()?,
            target: r.u32()?,
        })
    }
}

/// What the next request does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    /// This pass is done.
    Stop,
    /// Skip the request at `at`.
    Skip { at: u32 },
    /// Free the request and count it.
    Free { at: u32, handle: Handle },
    /// Place `target` at `priority` (a guest call), read it, then free the
    /// request and count it. A refused place keeps the request.
    Place {
        at: u32,
        handle: Handle,
        priority: u32,
        target: u32,
    },
}

/// The resource cache's tick state.
pub struct Cache {
    /// `0x510c20`.
    pub on: bool,
    /// `0x510c21`.
    pub live: bool,
    /// The request array's `+0x29`: it takes requests.
    pub accepting: bool,
    /// `C+0x2c`, set to 0 each frame.
    pub starts: u32,
    /// `C+0x38`, the frame counter.
    pub frame: u32,
    /// `C+0x44..=C+0x60`, the eight age bounds.
    pub bounds: [u32; BOUNDS],
    /// `[0x55e720]`, the global tick.
    pub ticks: u32,
    /// The cached entries (`[C+0x64]`).
    pub entries: Pool<Entry>,
    /// The placed entries (`[0x4e3b48]`).
    pub placed: Pool<Placed>,
    /// The pending requests (`[0x4e3b4c]`).
    pub requests: Pool<Request>,
}

impl Default for Cache {
    fn default() -> Self {
        Self {
            on: false,
            live: false,
            accepting: false,
            starts: 0,
            frame: 0,
            bounds: [0; BOUNDS],
            ticks: 0,
            entries: Pool::new(0, 0),
            placed: Pool::new(0, 0),
            requests: Pool::new(0, 0),
        }
    }
}

impl std::fmt::Debug for Cache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cache")
            .field("on", &self.on)
            .field("live", &self.live)
            .field("frame", &self.frame)
            .field("ticks", &self.ticks)
            .field("entries", &self.entries.len())
            .field("placed", &self.placed.len())
            .field("requests", &self.requests.len())
            .finish()
    }
}

/// Equal when their saved bytes are.
impl PartialEq for Cache {
    fn eq(&self, other: &Self) -> bool {
        self.encode() == other.encode()
    }
}

fn pool_decode<T: Record>(body: &mut Reader<'_>) -> Result<Pool<T>, RestoreError> {
    let len = body.u32()? as usize;
    let bytes = body.take(len)?;
    let capacity = Reader::new(bytes).u32()?;
    Pool::decode(kind::CACHE, capacity, 0, 1, bytes)
}

fn pool_encode<T: Record>(w: &mut Writer, p: &Pool<T>) {
    let bytes = p.encode();
    w.u32(bytes.len() as u32);
    w.bytes(&bytes);
}

impl Cache {
    pub const VERSION: u16 = VERSION;

    /// The section's canonical bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.u8(u8::from(self.on));
        w.u8(u8::from(self.live));
        w.u8(u8::from(self.accepting));
        w.u32(self.starts);
        w.u32(self.frame);
        for b in self.bounds {
            w.u32(b);
        }
        w.u32(self.ticks);
        pool_encode(&mut w, &self.entries);
        pool_encode(&mut w, &self.placed);
        pool_encode(&mut w, &self.requests);
        w.finish()
    }

    /// A saved section, checked.
    pub fn decode(version: u16, body: &[u8]) -> Result<Self, RestoreError> {
        if version != VERSION {
            return Err(RestoreError::SectionVersion {
                kind: kind::CACHE,
                version,
            });
        }
        let mut r = Reader::new(body);
        let on = r.u8()? != 0;
        let live = r.u8()? != 0;
        let accepting = r.u8()? != 0;
        let starts = r.u32()?;
        let frame = r.u32()?;
        let mut bounds = [0; BOUNDS];
        for b in &mut bounds {
            *b = r.u32()?;
        }
        let ticks = r.u32()?;
        let entries = pool_decode(&mut r)?;
        let placed = pool_decode(&mut r)?;
        let requests = pool_decode(&mut r)?;
        r.end(kind::CACHE)?;
        Ok(Self {
            on,
            live,
            accepting,
            starts,
            frame,
            bounds,
            ticks,
            entries,
            placed,
            requests,
        })
    }

    /// Steps 1 to 3 of the phase: with the cache off, `false` and nothing
    /// changes. Otherwise the per-frame count clears, the frame counter
    /// steps (or the ages renormalise at [`AGE_MAX`]) and the bounds reset.
    pub fn begin_frame(&mut self) -> bool {
        if !self.on || !self.live {
            return false;
        }
        self.starts = 0;
        if self.frame == AGE_MAX {
            self.renormalise();
        } else {
            self.frame = self.frame.wrapping_add(1);
        }
        self.bounds = [AGE_MAX; BOUNDS];
        true
    }

    /// `0x13d230`: the frame restarts at [`FRAME_AFTER_WRAP`] and every
    /// entry's age becomes its distance below [`AGE_MAX`], capped at 0x100
    /// (0 when further).
    pub fn renormalise(&mut self) {
        self.frame = FRAME_AFTER_WRAP;
        for h in self.entries.handles() {
            if let Some(e) = self.entries.get_mut(h) {
                let span = AGE_MAX.wrapping_sub(e.age);
                e.age = if span > 0x100 { 0 } else { 0x100 - span };
            }
        }
    }

    /// `0x123970`: placed entries whose read has started.
    pub fn started(&self) -> u32 {
        self.placed.iter().filter(|(_, p)| p.started).count() as u32
    }

    /// `0x1239d0`'s first test: the request array takes requests and the
    /// I/O queue (`queue_depth`, `[0x4e28f0]`) is not deeper than
    /// [`QUEUE_LIMIT`].
    pub fn can_start(&self, queue_depth: i32) -> bool {
        self.accepting && queue_depth <= QUEUE_LIMIT
    }

    /// The next request of a pass from slot `from`, given `count` started
    /// so far. The first pass takes only priority-1 requests and places them
    /// at 1; the second takes every request at its own priority. `bound`
    /// answers whether a target has an entry; it is asked only for a request
    /// the pass takes.
    pub fn next_request<E>(
        &self,
        first: bool,
        from: u32,
        count: u32,
        mut bound: impl FnMut(u32) -> Result<bool, E>,
    ) -> Result<Next, E> {
        let mut at = from;
        while at < self.requests.high_water() {
            let Some(handle) = self.requests.handle_at(at as u16) else {
                at += 1;
                continue;
            };
            if count >= MAX_STARTED {
                return Ok(Next::Stop);
            }
            let Some(r) = self.requests.get(handle) else {
                at += 1;
                continue;
            };
            if (first && r.priority != 1) || !self.live {
                return Ok(Next::Skip { at });
            }
            return Ok(if bound(r.target)? {
                Next::Free { at, handle }
            } else {
                Next::Place {
                    at,
                    handle,
                    priority: if first { 1 } else { r.priority },
                    target: r.target,
                }
            });
        }
        Ok(Next::Stop)
    }

    /// `datum_delete` on a request.
    pub fn free_request(&mut self, h: Handle) -> Result<Request, StaleHandle> {
        self.requests.free(h)
    }

    /// The phase's last step: the global tick.
    pub fn end_frame(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
    }
}

/// The cache shared between the world (which saves it) and the tick.
pub type Shared = Arc<Mutex<Cache>>;

/// The process's resource cache state.
pub static CACHE: LazyLock<Shared> = LazyLock::new(Shared::default);

/// The cache, whatever a panicked holder left.
pub fn lock(c: &Mutex<Cache>) -> MutexGuard<'_, Cache> {
    c.lock().unwrap_or_else(|e| e.into_inner())
}

/// The world's cache store (`World::attach`).
pub struct CacheStore(pub Shared);

impl Store for CacheStore {
    fn kind(&self) -> u16 {
        kind::CACHE
    }
    fn version(&self) -> u16 {
        VERSION
    }
    fn encode(&self) -> Vec<u8> {
        lock(&self.0).encode()
    }
    fn decode(&self, version: u16, body: &[u8]) -> Result<Box<dyn Any + Send>, RestoreError> {
        Ok(Box::new(Cache::decode(version, body)?))
    }
    fn install(&mut self, state: Box<dyn Any + Send>) {
        if let Ok(c) = state.downcast::<Cache>() {
            *lock(&self.0) = *c;
        }
    }
}

#[cfg(test)]
mod tests;
