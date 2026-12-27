//! How extraction reads guest memory: implemented by the feature over the
//! runtime's memory, by a word map in tests ([`crate::testing::Mem`]).

/// Reads guest memory.
pub trait GuestRead {
    fn read_u32(&self, addr: u32) -> Option<u32>;

    fn read_f32(&self, addr: u32) -> Option<f32> {
        self.read_u32(addr).map(f32::from_bits)
    }

    /// `buf.len()` bytes from `addr`: each word under them read once. A
    /// memory with a bulk read answers it in one call (the object views
    /// read node matrices this way, 52 bytes a node).
    fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Option<()> {
        read_words(self, addr, buf)
    }

    /// Runs `f` over the simulation's object pool as `sim-state` reads it
    /// (`sim_objects::PoolMem`) and answers true; false, without running
    /// `f`, reads the pool out of this memory.
    #[cfg(feature = "simulation-readers")]
    fn with_sim_objects(&self, _f: &mut dyn FnMut(&dyn guest_layout::Mem)) -> bool {
        false
    }

    /// [`Self::with_sim_objects`] for the players, their globals and the
    /// first-person blocks (`sim_players::PlayersMem`).
    #[cfg(feature = "simulation-readers")]
    fn with_sim_players(&self, _f: &mut dyn FnMut(&dyn guest_layout::Mem)) -> bool {
        false
    }

    /// Runs `f` over the process's typed tag store and answers true; false,
    /// without running `f`, decodes each tag afresh ([`crate::tags::record`]).
    #[cfg(feature = "simulation-readers")]
    fn with_tag_store(&self, _f: &mut dyn FnMut(&mut sim_tags::TagStore)) -> bool {
        false
    }
}

/// [`GuestRead::read_bytes`] word by word: each word under `buf` read once
/// with [`GuestRead::read_u32`]. A memory whose bulk read faults falls
/// back to it, so a range answers as its words would.
pub fn read_words(mem: &(impl GuestRead + ?Sized), addr: u32, buf: &mut [u8]) -> Option<()> {
    let end = u64::from(addr) + buf.len() as u64;
    if end > 1 << 32 {
        return None;
    }
    let mut word = u64::from(addr) & !3;
    while word < end {
        let bytes = mem.read_u32(word as u32)?.to_le_bytes();
        for (k, b) in bytes.iter().enumerate() {
            let at = word + k as u64;
            if at >= u64::from(addr) && at < end {
                buf[(at - u64::from(addr)) as usize] = *b;
            }
        }
        word += 4;
    }
    Some(())
}

/// Any byte range of word-readable memory, as the `sim-state` views read
/// it: the pools out of the arena when the memory gives no sim state.
#[cfg(any(feature = "simulation-readers", test))]
pub struct WordMem<'a>(pub &'a dyn GuestRead);

#[cfg(any(feature = "simulation-readers", test))]
impl guest_layout::Mem for WordMem<'_> {
    fn read_bytes(&self, addr: u32, buf: &mut [u8]) -> Result<(), guest_layout::Fault> {
        self.0
            .read_bytes(addr, buf)
            .ok_or(guest_layout::Fault { addr, len: buf.len() as u32, write: false })
    }
}

/// Runs `f` over the sim's object pool, or over `mem` when it gives none.
#[cfg(feature = "simulation-readers")]
pub fn with_objects<R>(mem: &dyn GuestRead, f: impl FnOnce(&dyn guest_layout::Mem) -> R) -> R {
    let (mut f, mut out) = (Some(f), None);
    if !mem.with_sim_objects(&mut |pool| out = f.take().map(|f| f(pool))) {
        return f.take().map(|f| f(&WordMem(mem))).expect("f unused");
    }
    out.expect("f ran")
}

/// Runs `f` over the live object `handle` names, with the memory its view
/// reads: `None` for a stale or absent handle, an object with no body or a
/// fault, else what `f` answers.
#[cfg(feature = "simulation-readers")]
pub fn with_object<R>(
    mem: &dyn GuestRead,
    handle: u32,
    f: impl for<'a> FnOnce(&'a dyn guest_layout::Mem, sim_state::ObjectView<'a, dyn guest_layout::Mem + 'a>) -> Option<R>,
) -> Option<R> {
    with_objects(mem, |pool| {
        let view = sim_state::object(pool, sim_state::ObjectId(handle)).ok()??;
        (view.body().addr != 0).then_some(())?;
        f(pool, view)
    })
}

/// [`with_objects`] for the players.
#[cfg(feature = "frame-step")]
pub fn with_players<R>(mem: &dyn GuestRead, f: impl FnOnce(&dyn guest_layout::Mem) -> R) -> R {
    let (mut f, mut out) = (Some(f), None);
    if !mem.with_sim_players(&mut |players| out = f.take().map(|f| f(players))) {
        return f.take().map(|f| f(&WordMem(mem))).expect("f unused");
    }
    out.expect("f ran")
}

/// Writes guest memory (the skip's mask bits only, until slice 4
/// replaces the masks by whole calls).
pub trait GuestWrite: GuestRead {
    fn write_u32(&mut self, addr: u32, value: u32) -> Option<()>;
}

#[cfg(test)]
#[path = "guest_tests.rs"]
mod tests;
