//! The per-view LOD byte and permutation history of each object, carried
//! across frames for the frame path ([`super::frame_models`]).
//!
//! Retail keeps both in the object's lighting record (`[0x00509434]`, one
//! `0x100`-byte record an object, made by `0x0003ddd0`):
//!
//! | Record | Holds | Read | Written |
//! |---|---|---|---|
//! | `+0xbc + view` | the view's LOD tier, `0xff` unset (`0x0003ddd0` sets all four) | the chooser's hysteresis `0x0004c5a6..0x0004c5e9`; the setup's palette reuse and prior-tier retry `0x0004b6ea..0x0004b72d` | `0x0004c640`, from the section pick `0x0004c190` (`0x0004c288` the tier it drew, `0x0004c298` `0xff` when no tier drew) |
//! | `+0xc0 + 0x10 * view` | the view's permutation per region (`0x0003ddd0` copies the body's) | `0x0003d430` gives the row; `0x0004c2b0` draws a region's last permutation while its current one is not resident | `0x0004c2b0` (`0x0004c3b1`), each region it draws |
//!
//! Views 0 to 3 (`[0x004ba050]`) have them; any other view has none.
//!
//! The frame path runs that setup on records of its own, made each walk
//! from what the sim published ([`super::cache_store`]) and dropped with
//! it, so every frame would choose as if the object's record were as the
//! sim left it. A [`Carry`] gives the walk's record the bytes the object's
//! last frame left (`seed`) and takes back what the setup leaves (`keep`),
//! here on the render side: nothing is written to the sim or the guest.
//!
//! The rows are keyed by the object's full handle (index and salt) and the
//! view, so a deleted object's handle, reused with a new salt, starts with
//! its published record's bytes, or a new record's, as in retail. A row is dropped
//! once its handle no longer names a live object, and all rows go with the
//! map (`native_map_work::generation`).
//!
//! One retail case is not carried: when the lighting cache is full,
//! `0x0003ddd0` takes over the oldest record, and its next owner starts
//! fresh. A row here lives as long as its object.

use std::cell::RefCell;
use std::collections::HashMap;
#[cfg(not(test))]
use std::sync::Mutex;

use super::staged::Staged;
use super::*;

/// The record's per-view LOD bytes.
pub(super) const VIEW_LOD: u32 = 0xbc;
/// The record's per-view permutation rows, [`HISTORY_LEN`] bytes each.
pub(super) const VIEW_HISTORY: u32 = 0xc0;
pub(super) const HISTORY_LEN: usize = 0x10;
/// Views with a LOD byte and permutation row (`[0x004ba050]` 0 to 3).
pub(super) const VIEWS: i32 = 4;

/// One object's state in one view, as its last setup left it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Row {
    pub lod: u8,
    pub history: [u8; HISTORY_LEN],
}

/// Every carried row, for one map.
#[derive(Default)]
pub(super) struct Store {
    generation: u64,
    /// The frame the rows were last pruned on.
    pruned: Option<u32>,
    rows: HashMap<(u32, u8), Row>,
}

impl Store {
    pub(super) fn row(&self, handle: u32, view: u8) -> Option<Row> {
        self.rows.get(&(handle, view)).copied()
    }

    /// Drops every row of another map.
    pub(super) fn enter_map(&mut self, generation: u64) {
        if self.generation != generation {
            self.generation = generation;
            self.pruned = None;
            self.rows.clear();
        }
    }

    /// Once a frame: drops the rows whose handle `live` no longer names.
    pub(super) fn prune(&mut self, frame: u32, live: impl Fn(u32) -> bool) {
        if self.pruned == Some(frame) {
            return;
        }
        self.pruned = Some(frame);
        self.rows.retain(|&(handle, _), _| live(handle));
    }

    pub(super) fn keep(&mut self, handle: u32, view: u8, row: Row) {
        self.rows.insert((handle, view), row);
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.rows.len()
    }
}

#[cfg(not(test))]
static STORE: Mutex<Option<Store>> = Mutex::new(None);

#[cfg(not(test))]
fn with_store<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    let mut store = STORE.lock().unwrap_or_else(|e| e.into_inner());
    f(store.get_or_insert_with(Store::default))
}

// Each test thread has its own rows: the fixtures share handles.
#[cfg(test)]
thread_local! {
    static STORE: RefCell<Store> = RefCell::new(Store::default());
}

#[cfg(test)]
fn with_store<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    STORE.with(|s| f(&mut s.borrow_mut()))
}

/// Forgets every row (tests: a walk with no history).
#[cfg(test)]
pub(super) fn forget() {
    with_store(|s| *s = Store::default());
}

/// The row carried for `handle` in `view` (tests).
#[cfg(test)]
pub(super) fn carried(handle: u32, view: u8) -> Option<Row> {
    with_store(|s| s.row(handle, view))
}

/// The bytes a record holds for `view` at `entry`.
fn read_row(m: &dyn GuestMemory, entry: u32, view: u8) -> Result<Row> {
    let lod = m.u8(at(entry, VIEW_LOD + u32::from(view))?)?;
    let bytes = m.bytes(at(entry, VIEW_HISTORY + HISTORY_LEN as u32 * u32::from(view))?, HISTORY_LEN)?;
    let mut history = [0; HISTORY_LEN];
    history.copy_from_slice(&bytes);
    Ok(Row { lod, history })
}

fn write_row(m: &mut Staged<'_>, entry: u32, view: u8, row: Row) -> Result<()> {
    m.set_u8(at(entry, VIEW_LOD + u32::from(view))?, row.lod)?;
    m.write(at(entry, VIEW_HISTORY + HISTORY_LEN as u32 * u32::from(view))?, &row.history)?;
    Ok(())
}

/// One frame path walk's carry: the records it seeded, read back when the
/// walk is done.
pub(super) struct Carry {
    seeded: RefCell<Vec<(u32, u8, u32)>>,
}

impl Carry {
    /// A carry over the process-wide rows, entering the loaded map's.
    pub(super) fn shared() -> Self {
        with_store(|s| s.enter_map(crate::native_map_work::generation()));
        Self { seeded: RefCell::new(Vec::new()) }
    }

    /// Gives `handle`'s record at `entry` the bytes its last frame in
    /// `view` left, before the setup reads them. A handle with no row keeps
    /// the record's own (a new object, or a new handle).
    pub(super) fn seed(&self, m: &mut Staged<'_>, handle: u32, view: i32, entry: u32) -> Result<()> {
        let Ok(view) = u8::try_from(view) else { return Ok(()) };
        if i32::from(view) >= VIEWS {
            return Ok(());
        }
        let mut seeded = self.seeded.borrow_mut();
        if seeded.iter().any(|&(h, v, _)| (h, v) == (handle, view)) {
            return Ok(());
        }
        seeded.push((handle, view, entry));
        if let Some(row) = with_store(|s| s.row(handle, view)) {
            write_row(m, entry, view, row)?;
        }
        Ok(())
    }

    /// Takes back what the setup left in each seeded record, and drops
    /// the rows of objects `objects` no longer holds (once a frame).
    pub(super) fn keep(&self, m: &dyn GuestMemory, objects: Pool, frame: u32) -> Result<()> {
        let rows = self
            .seeded
            .take()
            .into_iter()
            .map(|(handle, view, entry)| Ok((handle, view, read_row(m, entry, view)?)))
            .collect::<Result<Vec<_>>>()?;
        with_store(|s| {
            s.prune(frame, |handle| objects.slot(m, handle).is_ok());
            for (handle, view, row) in rows {
                s.keep(handle, view, row);
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(lod: u8) -> Row {
        Row { lod, history: [lod; HISTORY_LEN] }
    }

    #[test]
    fn rows_are_per_view_and_per_full_handle() {
        let mut s = Store::default();
        s.keep(0x0005_0003, 0, row(4));
        s.keep(0x0005_0003, 1, row(2));
        assert_eq!(s.row(0x0005_0003, 0), Some(row(4)));
        assert_eq!(s.row(0x0005_0003, 1), Some(row(2)));
        assert_eq!(s.row(0x0005_0003, 2), None);
        // The same index under a new salt is another object.
        assert_eq!(s.row(0x0006_0003, 0), None);
    }

    #[test]
    fn a_dead_handle_is_pruned_once_a_frame_and_a_map_change_drops_all() {
        let mut s = Store::default();
        s.enter_map(7);
        s.keep(0x0005_0003, 0, row(4));
        s.keep(0x0005_0004, 0, row(3));
        s.prune(10, |h| h == 0x0005_0004);
        assert_eq!(s.len(), 1);
        s.keep(0x0005_0003, 0, row(4));
        // Pruned already this frame.
        s.prune(10, |_| false);
        assert_eq!(s.len(), 2);
        s.prune(11, |h| h == 0x0005_0003);
        assert_eq!(s.row(0x0005_0003, 0), Some(row(4)));
        assert_eq!(s.len(), 1);
        s.enter_map(7);
        assert_eq!(s.len(), 1);
        s.enter_map(8);
        assert_eq!(s.len(), 0);
    }
}
