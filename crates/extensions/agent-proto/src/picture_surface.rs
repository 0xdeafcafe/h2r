//! `render.picture`'s shared GPU surface (docs/apps/studio/game-view.md,
//! "Frames"): the game copies each presented frame on the GPU into one of
//! a set of IOSurfaces ([`SURFACES`], three), or of shared Direct3D 12
//! textures on Windows, and a client on the same machine opens the same
//! surfaces as textures and draws them with no copy.
//!
//! The pixels never pass through this module. It holds the two sides'
//! agreement, a small memory-mapped file ([`SurfaceBlock`]) beside the
//! ring files:
//!
//! - **The pair** (the set of surfaces, kept under its old name). The
//!   surfaces' ids, their size and a generation, guarded by a
//!   sequence word. The game makes a new pair (a new generation) when the
//!   frame's size changes.
//! - **Why three.** The reader holds the slot it shows, and the slot it
//!   showed until its GPU is done with it. With two surfaces the game had
//!   one left, the newest unread frame: each frame overwrote the last
//!   unread one, and when the reader took the newest the game had nothing
//!   to write until the GPU released the old slot. A third surface is the
//!   game's free slot while the reader holds two.
//! - **A slot per surface.** Its sequence (odd while the game writes it),
//!   the frame number, the generation it was written in and the frame's
//!   stamp.
//! - **The newest frame** and its slot in one word, the reader's
//!   acknowledgement (the idle skip, as the ring's) and the closed flag.
//! - **A hold count per slot**, written by the reader: it holds a slot
//!   from the moment it takes the slot's frame until its GPU has finished
//!   sampling it. The game never starts writing a held slot.
//!
//! - **A camera per slot** after the slots: the camera the frame was
//!   drawn with ([`PictureCamera`]), and a word per slot saying whether it
//!   has one. A block written without them (320 bytes) still opens, and
//!   its frames read no camera.
//!
//! The writer marks the slot odd, then reads its hold count; the reader
//! adds its hold, then reads the slot's sequence (both sequentially
//! consistent). One of them sees the other: either the game backs off,
//! or the reader sees an odd sequence and keeps its previous frame. A
//! frame is published only after the game's GPU copy has completed, so a
//! held, even slot is a whole frame.
//!
//! The surfaces themselves are made and opened by the platform layer
//! (`gfx::surface::SharedSurface`, macOS and Windows): the game's side is a
//! [`SurfaceWriter`] attached at the hub ([`super::picture::Hub`]).

use std::io;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering, fence};

use crate::picture::{CAMERA_BYTES, CAMERA_WORDS, PictureCamera};

/// Surfaces in a pair.
pub const SURFACES: usize = 3;
const MAGIC: [u8; 8] = *b"H2SURF\0\x01";
const VERSION: u32 = 2;
/// `rgba8`: the surfaces are RGBA8 unorm, 4 bytes a pixel.
pub const FORMAT_RGBA8: u32 = 1;

// The block, all little-endian and 8-byte aligned.
const AT_MAGIC: usize = 0;
const AT_VERSION: usize = 8;
const AT_FORMAT: usize = 12;
/// The pair's sequence: odd while the game swaps in a new pair.
const AT_PAIR_SEQ: usize = 16;
const AT_GENERATION: usize = 24;
/// Surface 0's id in the low half, surface 1's in the high half.
const AT_IDS: usize = 32;
/// Surface 2's id in the low half.
const AT_IDS2: usize = 96;
/// Width in the low half, height in the high half.
const AT_SIZE: usize = 40;
/// `frame << 2 | slot` of the newest frame (0: none yet).
const AT_NEWEST: usize = 48;
/// The newest frame number the reader took: the reader writes it.
const AT_READ: usize = 56;
/// Non-zero once the game closed the picture.
const AT_CLOSED: usize = 64;
/// One hold count per slot, written by the reader.
const AT_HELD: usize = 72;
const AT_META: usize = 128;
const META_BYTES: usize = 64;
// Within a slot's meta.
const M_SEQ: usize = 0;
const M_FRAME: usize = 8;
const M_GENERATION: usize = 16;
const M_TICK: usize = 24;
const M_PRESENT: usize = 32;
const M_TIME_US: usize = 40;
const M_SIZE: usize = 48;
/// One word per slot: non-zero when the slot's frame has a camera.
const AT_CAMERA_SET: usize = 104;
/// The block's length without the cameras: a block written before them.
const HEAD_LEN: usize = 320;
/// Each slot's camera.
const AT_CAMERAS: usize = HEAD_LEN;
/// The block's length.
pub const BLOCK_LEN: usize = AT_CAMERAS + SURFACES * CAMERA_BYTES;
const NO_TICK: u64 = u64::MAX;

const _: () = assert!(AT_HELD + SURFACES * 8 <= AT_IDS2);
const _: () = assert!(AT_IDS2 + 8 <= AT_CAMERA_SET);
const _: () = assert!(AT_CAMERA_SET + SURFACES * 8 <= AT_META);
const _: () = assert!(SURFACES <= 3);
const _: () = assert!(AT_META + SURFACES * META_BYTES <= HEAD_LEN);

/// A frame in a slot, besides its pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SurfaceMeta {
    pub frame: u64,
    /// The pair it was written in ([`Pair::generation`]).
    pub generation: u64,
    pub tick: Option<u64>,
    pub present: u64,
    pub time_us: u64,
    pub width: u32,
    pub height: u32,
    /// The camera the frame was drawn with, when the source knows it.
    pub camera: Option<PictureCamera>,
}

/// The pair of surfaces the frames are written to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pair {
    /// Counts the pairs the game has made, from 1.
    pub generation: u64,
    /// The surfaces' ids, by slot.
    pub ids: [u32; SURFACES],
    pub size: (u32, u32),
}

/// A slot the game is writing ([`SurfaceBlock::begin_write`]).
#[derive(Debug, PartialEq, Eq)]
#[must_use = "publish or abort the write"]
pub struct Writing {
    pub slot: usize,
    seq: u64,
}

/// A slot the reader holds ([`SurfaceBlock::take_newest`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Taken {
    pub slot: usize,
    pub meta: SurfaceMeta,
}

/// The agreement's block, mapped. The game creates it
/// ([`SurfaceBlock::create`]), a client maps it ([`SurfaceBlock::open`]).
pub struct SurfaceBlock {
    _map: memmap2::MmapMut,
    ptr: *mut u8,
    /// The mapping's length: [`BLOCK_LEN`], or `HEAD_LEN` for a block
    /// written without cameras.
    len: usize,
}

// SAFETY: every shared field is an atomic word in the mapping, which
// lives as long as the block.
unsafe impl Send for SurfaceBlock {}
unsafe impl Sync for SurfaceBlock {}

impl SurfaceBlock {
    /// Creates a new block at `path` (refusing an existing file), mode 0600.
    pub fn create(path: &Path) -> io::Result<SurfaceBlock> {
        let mut options = std::fs::OpenOptions::new();
        options.read(true).write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options.open(path)?;
        file.set_len(BLOCK_LEN as u64)?;
        // SAFETY: a file we just created; nobody else has written it.
        let mut map = unsafe { memmap2::MmapMut::map_mut(&file) }?;
        map[AT_MAGIC..AT_MAGIC + 8].copy_from_slice(&MAGIC);
        map[AT_VERSION..AT_VERSION + 4].copy_from_slice(&VERSION.to_le_bytes());
        map[AT_FORMAT..AT_FORMAT + 4].copy_from_slice(&FORMAT_RGBA8.to_le_bytes());
        let ptr = map.as_mut_ptr();
        Ok(SurfaceBlock { _map: map, ptr, len: BLOCK_LEN })
    }

    /// Maps an existing block to read it.
    pub fn open(path: &Path) -> io::Result<SurfaceBlock> {
        let file = std::fs::OpenOptions::new().read(true).write(true).open(path)?;
        // SAFETY: the game sized the file before it answered with its
        // path; shared fields are atomics.
        let mut map = unsafe { memmap2::MmapMut::map_mut(&file) }?;
        let bad = |why: &str| io::Error::new(io::ErrorKind::InvalidData, format!("not a picture surface block: {why}"));
        if map.len() < HEAD_LEN || map[AT_MAGIC..AT_MAGIC + 8] != MAGIC {
            return Err(bad("no header"));
        }
        let u32_at = |at: usize| u32::from_le_bytes(map[at..at + 4].try_into().expect("4 bytes"));
        if u32_at(AT_VERSION) != VERSION || u32_at(AT_FORMAT) != FORMAT_RGBA8 {
            return Err(bad("version or format"));
        }
        let len = if map.len() >= BLOCK_LEN { BLOCK_LEN } else { HEAD_LEN };
        let ptr = map.as_mut_ptr();
        Ok(SurfaceBlock { _map: map, ptr, len })
    }

    fn word(&self, at: usize) -> &AtomicU64 {
        assert!(at.is_multiple_of(8) && at + 8 <= self.len);
        // SAFETY: in bounds, 8-aligned (the mapping is page aligned), and
        // only ever accessed atomically.
        unsafe { &*(self.ptr.add(at) as *const AtomicU64) }
    }

    fn meta(&self, slot: usize, field: usize) -> &AtomicU64 {
        assert!(slot < SURFACES);
        self.word(AT_META + slot * META_BYTES + field)
    }

    /// Whether the block has room for cameras.
    fn has_cameras(&self) -> bool {
        self.len >= BLOCK_LEN
    }

    fn camera_word(&self, slot: usize, i: usize) -> &AtomicU64 {
        assert!(slot < SURFACES && i < CAMERA_WORDS);
        self.word(AT_CAMERAS + slot * CAMERA_BYTES + i * 8)
    }

    fn held(&self, slot: usize) -> &AtomicU64 {
        assert!(slot < SURFACES);
        self.word(AT_HELD + slot * 8)
    }

    // ---- the game's side ----

    /// Says the pair the next frames go to. Call before publishing a
    /// frame written in it.
    pub fn set_pair(&self, pair: Pair) {
        let seq = self.word(AT_PAIR_SEQ);
        let s0 = seq.load(Ordering::Relaxed);
        seq.store(s0.wrapping_add(1), Ordering::Relaxed);
        fence(Ordering::Release);
        self.word(AT_GENERATION).store(pair.generation, Ordering::Relaxed);
        self.word(AT_IDS)
            .store(u64::from(pair.ids[0]) | u64::from(pair.ids[1]) << 32, Ordering::Relaxed);
        self.word(AT_IDS2).store(u64::from(pair.ids[2]), Ordering::Relaxed);
        self.word(AT_SIZE)
            .store(u64::from(pair.size.0) | u64::from(pair.size.1) << 32, Ordering::Relaxed);
        seq.store(s0.wrapping_add(2), Ordering::Release);
    }

    /// Claims a slot to write the next frame into: a slot the reader does
    /// not hold, one not holding the newest frame first (the newest is
    /// overwritten, unread, only when nothing else is free). `None` when
    /// the reader holds every other slot (the frame is skipped).
    pub fn begin_write(&self) -> Option<Writing> {
        let newest = self.word(AT_NEWEST).load(Ordering::Acquire);
        let newest_slot = (newest != 0).then_some((newest & 3) as usize);
        let others = (0..SURFACES).filter(|s| Some(*s) != newest_slot);
        for slot in others.chain(newest_slot) {
            let seq = self.meta(slot, M_SEQ);
            let s0 = seq.load(Ordering::Relaxed);
            seq.store(s0.wrapping_add(1), Ordering::SeqCst);
            fence(Ordering::SeqCst);
            if self.held(slot).load(Ordering::SeqCst) == 0 {
                return Some(Writing { slot, seq: s0 });
            }
            seq.store(s0, Ordering::SeqCst);
        }
        None
    }

    /// Gives a claimed slot back unwritten.
    pub fn abort(&self, writing: Writing) {
        self.meta(writing.slot, M_SEQ).store(writing.seq, Ordering::Release);
    }

    /// Publishes the frame the GPU has finished writing into the claimed
    /// slot.
    pub fn publish(&self, writing: Writing, meta: SurfaceMeta) {
        let slot = writing.slot;
        self.meta(slot, M_FRAME).store(meta.frame, Ordering::Relaxed);
        self.meta(slot, M_GENERATION).store(meta.generation, Ordering::Relaxed);
        self.meta(slot, M_TICK).store(meta.tick.unwrap_or(NO_TICK), Ordering::Relaxed);
        self.meta(slot, M_PRESENT).store(meta.present, Ordering::Relaxed);
        self.meta(slot, M_TIME_US).store(meta.time_us, Ordering::Relaxed);
        self.meta(slot, M_SIZE)
            .store(u64::from(meta.width) | u64::from(meta.height) << 32, Ordering::Relaxed);
        if self.has_cameras() {
            self.word(AT_CAMERA_SET + slot * 8)
                .store(u64::from(meta.camera.is_some()), Ordering::Relaxed);
            if let Some(camera) = meta.camera {
                for (i, w) in camera.to_words().into_iter().enumerate() {
                    self.camera_word(slot, i).store(w, Ordering::Relaxed);
                }
            }
        }
        self.meta(slot, M_SEQ).store(writing.seq.wrapping_add(2), Ordering::Release);
        self.word(AT_NEWEST).store(meta.frame << 2 | slot as u64, Ordering::Release);
    }

    /// The newest frame number the reader says it took.
    pub fn read_ack(&self) -> u64 {
        self.word(AT_READ).load(Ordering::Acquire)
    }

    /// The game closed the picture: a reader stops.
    pub fn mark_closed(&self) {
        self.word(AT_CLOSED).store(1, Ordering::Release);
    }

    // ---- the reader's side ----

    /// The pair the game writes to now; `None` before the first.
    pub fn pair(&self) -> Option<Pair> {
        let seq = self.word(AT_PAIR_SEQ);
        for _ in 0..64 {
            let s1 = seq.load(Ordering::Acquire);
            if !s1.is_multiple_of(2) {
                std::hint::spin_loop();
                continue;
            }
            let generation = self.word(AT_GENERATION).load(Ordering::Relaxed);
            let ids = self.word(AT_IDS).load(Ordering::Relaxed);
            let ids2 = self.word(AT_IDS2).load(Ordering::Relaxed);
            let size = self.word(AT_SIZE).load(Ordering::Relaxed);
            fence(Ordering::Acquire);
            if seq.load(Ordering::Relaxed) != s1 {
                continue;
            }
            return (generation != 0).then_some(Pair {
                generation,
                ids: [ids as u32, (ids >> 32) as u32, ids2 as u32],
                size: (size as u32, (size >> 32) as u32),
            });
        }
        None
    }

    /// The newest frame number published (0: none yet).
    pub fn newest(&self) -> u64 {
        self.word(AT_NEWEST).load(Ordering::Acquire) >> 2
    }

    /// Whether the game closed this picture.
    pub fn closed(&self) -> bool {
        self.word(AT_CLOSED).load(Ordering::Acquire) != 0
    }

    /// Takes and holds the newest whole frame newer than `after`, and
    /// tells the game it was taken. The reader keeps the hold until its
    /// GPU has finished sampling the slot, then [`release`](Self::release)s
    /// it. `None` when there is no newer frame, or the game is writing it
    /// (the reader keeps its previous frame).
    pub fn take_newest(&self, after: u64) -> Option<Taken> {
        let newest = self.word(AT_NEWEST).load(Ordering::Acquire);
        if newest >> 2 <= after {
            return None;
        }
        let slot = (newest & 3) as usize;
        let held = self.held(slot);
        held.fetch_add(1, Ordering::SeqCst);
        fence(Ordering::SeqCst);
        let seq = self.meta(slot, M_SEQ).load(Ordering::SeqCst);
        let frame = self.meta(slot, M_FRAME).load(Ordering::Relaxed);
        // An odd slot is being written; an older frame than asked was
        // there before the newest word moved (it cannot be: the newest
        // is published after its slot), kept as a guard.
        if !seq.is_multiple_of(2) || frame <= after {
            self.release(slot);
            return None;
        }
        let size = self.meta(slot, M_SIZE).load(Ordering::Relaxed);
        let tick = self.meta(slot, M_TICK).load(Ordering::Relaxed);
        let meta = SurfaceMeta {
            frame,
            generation: self.meta(slot, M_GENERATION).load(Ordering::Relaxed),
            tick: (tick != NO_TICK).then_some(tick),
            present: self.meta(slot, M_PRESENT).load(Ordering::Relaxed),
            time_us: self.meta(slot, M_TIME_US).load(Ordering::Relaxed),
            width: size as u32,
            height: (size >> 32) as u32,
            // Held and even: the game writes none of this until released.
            camera: (self.has_cameras() && self.word(AT_CAMERA_SET + slot * 8).load(Ordering::Relaxed) != 0).then(|| {
                PictureCamera::from_words(std::array::from_fn(|i| self.camera_word(slot, i).load(Ordering::Relaxed)))
            }),
        };
        self.word(AT_READ).fetch_max(frame, Ordering::AcqRel);
        Some(Taken { slot, meta })
    }

    /// Ends a hold taken by [`take_newest`](Self::take_newest).
    pub fn release(&self, slot: usize) {
        let held = self.held(slot);
        let _ = held.try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1));
    }

    /// The reader's hold count on `slot` (tests and status).
    pub fn holds(&self, slot: usize) -> u64 {
        self.held(slot).load(Ordering::Acquire)
    }
}

/// One frame copied into a surface ([`SurfaceWriter::write`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Written {
    /// The source's number of the frame (as [`super::picture::Grabbed::seq`]).
    pub seq: u64,
    /// The pair it went into; a new generation is set with
    /// [`SurfaceBlock::set_pair`] before the frame is published.
    pub pair: Pair,
    /// The camera the frame was drawn with, when the source knows it.
    pub camera: Option<PictureCamera>,
}

/// The game's GPU side of a surface picture: made by the platform layer
/// for each picture ([`super::picture::Hub::surface_writer`]).
pub trait SurfaceWriter: Send {
    /// Copies the newest presented frame, unless it is `after`, into
    /// surface `slot` of the pair (making a new pair when the frame's size
    /// changed) and returns once the GPU has written it. `None` when no
    /// newer frame was presented.
    fn write(&mut self, after: Option<u64>, slot: usize) -> Result<Option<Written>, String>;
}

/// Makes a writer for a new surface picture, or says why this game has
/// no shared surfaces (the client opens a ring instead).
pub type SurfaceMaker = Box<dyn Fn() -> Result<Box<dyn SurfaceWriter>, String> + Send + Sync>;

/// Why a game offers no surface: no maker attached.
pub const NO_SURFACE: &str = "this game shares no GPU surface (no frame source, or neither Metal with unified memory nor Direct3D 12): open a ring";

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("h2-picture-surface-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn meta(frame: u64, generation: u64) -> SurfaceMeta {
        SurfaceMeta { frame, generation, tick: Some(frame * 10), present: 100 + frame, time_us: frame * 16_000, width: 4, height: 2, camera: None }
    }

    fn pair(generation: u64) -> Pair {
        Pair { generation, ids: [10 + generation as u32, 20 + generation as u32, 30 + generation as u32], size: (4, 2) }
    }

    #[test]
    fn a_frame_round_trips_through_the_block() {
        let dir = scratch("roundtrip");
        let path = dir.join("p.surf");
        let game = SurfaceBlock::create(&path).unwrap();
        let reader = SurfaceBlock::open(&path).unwrap();
        assert_eq!(reader.pair(), None);
        assert_eq!(reader.take_newest(0), None);
        game.set_pair(pair(1));
        assert_eq!(reader.pair(), Some(pair(1)));
        let w = game.begin_write().unwrap();
        assert_eq!(w.slot, 0);
        game.publish(w, meta(1, 1));
        assert_eq!(reader.newest(), 1);
        let taken = reader.take_newest(0).unwrap();
        assert_eq!(taken, Taken { slot: 0, meta: meta(1, 1) });
        assert_eq!(game.read_ack(), 1);
        assert_eq!(reader.take_newest(1), None, "nothing newer");
        game.mark_closed();
        assert!(reader.closed());
        assert!(SurfaceBlock::create(&path).is_err(), "an existing file is refused");
        drop((game, reader));
        std::fs::remove_dir_all(dir).unwrap();
    }

    fn camera(x: f32) -> PictureCamera {
        PictureCamera { position: [x, 2.0, -3.0], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], fov: 1.25, near: 0.0625, far: 1024.0 }
    }

    #[test]
    fn a_slots_frame_carries_its_camera_or_none() {
        let dir = scratch("camera");
        let path = dir.join("p.surf");
        let game = SurfaceBlock::create(&path).unwrap();
        let reader = SurfaceBlock::open(&path).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), BLOCK_LEN as u64);
        game.set_pair(pair(1));
        let with = SurfaceMeta { camera: Some(camera(1.0)), ..meta(1, 1) };
        let w = game.begin_write().unwrap();
        game.publish(w, with);
        let taken = reader.take_newest(0).unwrap();
        assert_eq!(taken.meta, with);
        reader.release(taken.slot);
        // Frame 2 goes to slot 1, frame 3 back to slot 0: its None hides
        // the camera the slot held before.
        for frame in 2..=3 {
            let w = game.begin_write().unwrap();
            game.publish(w, meta(frame, 1));
        }
        let taken = reader.take_newest(1).unwrap();
        assert_eq!((taken.slot, taken.meta), (0, meta(3, 1)));
        drop((game, reader));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_block_written_without_cameras_still_opens_and_reads_none() {
        let dir = scratch("camera-old");
        let path = dir.join("p.surf");
        drop(SurfaceBlock::create(&path).unwrap());
        std::fs::OpenOptions::new().write(true).open(&path).unwrap().set_len(HEAD_LEN as u64).unwrap();
        let game = SurfaceBlock::open(&path).unwrap();
        let reader = SurfaceBlock::open(&path).unwrap();
        game.set_pair(pair(1));
        let w = game.begin_write().unwrap();
        game.publish(w, SurfaceMeta { camera: Some(camera(1.0)), ..meta(1, 1) });
        assert_eq!(reader.take_newest(0).unwrap().meta, meta(1, 1));
        drop((game, reader));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_game_never_writes_a_held_slot() {
        let dir = scratch("held");
        let path = dir.join("p.surf");
        let game = SurfaceBlock::create(&path).unwrap();
        let reader = SurfaceBlock::open(&path).unwrap();
        game.set_pair(pair(1));
        let w = game.begin_write().unwrap();
        game.publish(w, meta(1, 1));
        let first = reader.take_newest(0).unwrap();
        assert_eq!(first.slot, 0);
        // Frame 2 goes to a free slot, not the newest one.
        let w = game.begin_write().unwrap();
        assert_eq!(w.slot, 1);
        game.publish(w, meta(2, 1));
        let second = reader.take_newest(1).unwrap();
        assert_eq!(second.slot, 1);
        // The reader holds two (the GPU still samples slot 0): the third
        // slot is the game's, so frame 3 is not skipped.
        let w = game.begin_write().unwrap();
        assert_eq!(w.slot, 2);
        game.publish(w, meta(3, 1));
        let third = reader.take_newest(2).unwrap();
        assert_eq!(third.slot, 2);
        // All three held: frame 4 is skipped.
        assert_eq!(game.begin_write(), None);
        reader.release(first.slot);
        let w = game.begin_write().unwrap();
        assert_eq!(w.slot, 0, "the slot released");
        game.publish(w, meta(4, 1));
        assert_eq!(reader.holds(1), 1);
        reader.release(second.slot);
        reader.release(second.slot);
        assert_eq!(reader.holds(1), 0, "a release never goes below zero");
        drop((game, reader));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_unread_newest_is_overwritten_only_when_nothing_else_is_free() {
        let dir = scratch("unread");
        let path = dir.join("p.surf");
        let game = SurfaceBlock::create(&path).unwrap();
        let reader = SurfaceBlock::open(&path).unwrap();
        game.set_pair(pair(1));
        let w = game.begin_write().unwrap();
        game.publish(w, meta(1, 1));
        let shown = reader.take_newest(0).unwrap();
        assert_eq!(shown.slot, 0);
        // Slot 0 is shown (held), frame 2 is unread in slot 1: frame 3
        // goes to slot 2, not over frame 2.
        let w = game.begin_write().unwrap();
        game.publish(w, meta(2, 1));
        let w = game.begin_write().unwrap();
        assert_eq!(w.slot, 2, "a free slot, not the unread newest");
        game.publish(w, meta(3, 1));
        // Frame 4: slot 1 (frame 2, older unread) is free, the newest
        // (slot 2) is kept.
        let w = game.begin_write().unwrap();
        assert_eq!(w.slot, 1);
        game.abort(w);
        // With slot 1 held as well, only the unread newest is left.
        let held = reader.take_newest(1).unwrap();
        assert_eq!((held.slot, held.meta.frame), (2, 3));
        let w = game.begin_write().unwrap();
        assert_eq!(w.slot, 1);
        game.abort(w);
        drop((game, reader));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_slot_being_written_is_not_taken() {
        let dir = scratch("writing");
        let path = dir.join("p.surf");
        let game = SurfaceBlock::create(&path).unwrap();
        let reader = SurfaceBlock::open(&path).unwrap();
        game.set_pair(pair(1));
        let w = game.begin_write().unwrap();
        game.publish(w, meta(1, 1));
        let w = game.begin_write().unwrap();
        game.publish(w, meta(2, 1));
        // The game claims a slot that is not the newest for frame 3...
        let w = game.begin_write().unwrap();
        assert_ne!(w.slot, 1);
        // ...the reader takes frame 2 from slot 1, untouched.
        assert_eq!(reader.take_newest(0).unwrap().meta.frame, 2);
        game.abort(w);
        reader.release(1);
        assert_eq!(reader.take_newest(2), None, "no frame newer than 2");
        let held = reader.take_newest(0).unwrap();
        let other = game.begin_write().unwrap();
        assert_ne!(other.slot, held.slot);
        game.abort(other);
        drop((game, reader));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_new_pair_replaces_the_old() {
        let dir = scratch("pair");
        let path = dir.join("p.surf");
        let game = SurfaceBlock::create(&path).unwrap();
        let reader = SurfaceBlock::open(&path).unwrap();
        game.set_pair(pair(1));
        game.set_pair(Pair { generation: 2, ids: [7, 8, 9], size: (640, 360) });
        assert_eq!(reader.pair(), Some(Pair { generation: 2, ids: [7, 8, 9], size: (640, 360) }));
        let w = game.begin_write().unwrap();
        game.publish(w, meta(1, 2));
        assert_eq!(reader.take_newest(0).unwrap().meta.generation, 2);
        drop((game, reader));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_reader_racing_the_writer_only_takes_whole_frames() {
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;
        let dir = scratch("race");
        let path = dir.join("p.surf");
        let game = SurfaceBlock::create(&path).unwrap();
        // The "surfaces": one cell per slot, written frame-number-wise.
        let cells = Arc::new([AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)]);
        game.set_pair(pair(1));
        let stop = Arc::new(AtomicBool::new(false));
        let read = Arc::new(AtomicBool::new(false));
        let reader = {
            let (path, cells, stop, read) = (path.clone(), cells.clone(), stop.clone(), read.clone());
            std::thread::spawn(move || {
                let block = SurfaceBlock::open(&path).unwrap();
                let (mut last, mut taken) = (0, 0u64);
                while !stop.load(Ordering::Relaxed) {
                    let Some(t) = block.take_newest(last) else { continue };
                    // While held, the cell keeps the frame's value.
                    for _ in 0..50 {
                        assert_eq!(cells[t.slot].load(Ordering::SeqCst), t.meta.frame, "slot {} torn", t.slot);
                    }
                    last = t.meta.frame;
                    taken += 1;
                    block.release(t.slot);
                    read.store(true, Ordering::Relaxed);
                }
                taken
            })
        };
        let mut frame = 0;
        // On a busy machine the reader's thread may start after 20,000 frames.
        while frame < 20_000 || !(read.load(Ordering::Relaxed) || reader.is_finished()) {
            let Some(w) = game.begin_write() else { continue };
            frame += 1;
            cells[w.slot].store(frame, Ordering::SeqCst);
            game.publish(w, meta(frame, 1));
        }
        stop.store(true, Ordering::Relaxed);
        let taken = reader.join().expect("no torn frame");
        assert!(taken > 0);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
