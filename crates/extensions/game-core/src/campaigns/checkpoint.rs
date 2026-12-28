//! An opt-in pair of a native campaign checkpoint and its extension records.
//! The caller owns storage and chooses *when* to request a capture. It must
//! also match the map build, player roster and run settings before loading.
//! See docs/runtime/checkpoints.md, "Extension records on a full restore".

use std::sync::{Arc, Mutex, OnceLock, Weak};

use content_hash::{Hasher, Sha256};
use guest_layout::{GuestMemory, global, points};
use hooks::Flow;
use sim_bridge::sim_ext;
use sim_world::ext::{self, HS, SimExt};

#[cfg(test)]
mod tests;

/// The writer at 0x2151f0 takes these two words as its source and size.
const SOURCE: u32 = 0x0050_20dc;
const SIZE: u32 = 0x0050_20e0;
const ARENA: usize = 0x003f_e000;
const HEADER: &[u8] = b"H2SX\x01";
const DIGEST: usize = 32;

/// The image handed to the native writer, independent of subsequent disk
/// I/O. Keep both byte arrays together. The slot identifies the write only.
pub struct Captured {
    pub slot: u16,
    pub arena: Vec<u8>,
    pub records: Vec<u8>,
}

type Reply<T> = OnceLock<Result<T, String>>;

/// Dropping this ticket cancels an unclaimed request.
#[must_use]
pub struct Ticket<T>(Arc<Reply<T>>);

impl<T> Ticket<T> {
    /// None until the requested save or restore runs.
    pub fn result(&self) -> Option<Result<&T, &str>> {
        self.0.get().map(|r| r.as_ref().map_err(String::as_str))
    }
}

#[derive(Debug)]
struct Prepared {
    arena: Sha256,
    ext: SimExt,
}

#[derive(Debug)]
enum Pending {
    Capture(Weak<Reply<Captured>>),
    Restore(Weak<Reply<()>>, Box<Prepared>),
}

impl Pending {
    fn live(&self) -> bool {
        match self {
            Self::Capture(reply) => reply.strong_count() != 0,
            Self::Restore(reply, _) => reply.strong_count() != 0,
        }
    }
}

/// One request on the campaign that owns these hooks, never a process-wide
/// "next save" flag. An ordinary save or restore does no hashing or copying.
#[derive(Debug, Default)]
pub struct Checkpoints(Mutex<Option<Pending>>);

impl Checkpoints {
    pub(super) fn pending(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(Pending::live)
    }

    fn arm<T>(&self, request: impl FnOnce(Weak<Reply<T>>) -> Pending) -> Result<Ticket<T>, String> {
        let mut pending = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if pending.as_ref().is_some_and(Pending::live) {
            return Err("another campaign checkpoint request is pending".into());
        }
        let reply = Arc::new(OnceLock::new());
        *pending = Some(request(Arc::downgrade(&reply)));
        Ok(Ticket(reply))
    }

    /// Capture the next native checkpoint write. This does not ask the
    /// game to save or bypass its safety checks.
    pub fn capture_next(&self) -> Result<Ticket<Captured>, String> {
        self.arm(Pending::Capture)
    }

    /// Validate the pair before launching the native full restore. The
    /// actual arena must match again after the guest's complete read.
    pub fn supply_full_restore(&self, arena: &[u8], records: &[u8]) -> Result<Ticket<()>, String> {
        let prepared = Prepared::read(arena, records)?;
        self.arm(|reply| Pending::Restore(reply, Box::new(prepared)))
    }

    fn write(&self, capture: impl FnOnce() -> Result<Captured, String>) {
        let mut pending = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let Some(Pending::Capture(reply)) = pending.as_ref() else {
            return;
        };
        let ticket = reply.upgrade();
        *pending = None;
        drop(pending);
        if let Some(ticket) = ticket {
            let _ = ticket.set(capture());
        }
    }

    fn finish(&self, apply: impl FnOnce(Prepared) -> Result<(), String>) {
        let request = self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
        match request {
            Some(Pending::Restore(reply, prepared)) => {
                if let Some(ticket) = reply.upgrade() {
                    let result = apply(*prepared);
                    if let Err(why) = &result {
                        logging::warn!(target: "campaigns", "campaign checkpoint restore: {why}");
                    }
                    let _ = ticket.set(result);
                }
            }
            Some(Pending::Capture(reply)) => {
                if let Some(ticket) = reply.upgrade() {
                    let _ =
                        ticket.set(Err("full restore interrupted the checkpoint capture".into()));
                }
            }
            None => {}
        }
    }
}

fn arena_at(mem: &dyn GuestMemory, base: u32) -> Result<Vec<u8>, String> {
    if base == 0 || base.checked_add(ARENA as u32 - 1).is_none() {
        return Err("invalid checkpoint address".into());
    }
    let mut arena = vec![0; ARENA];
    mem.read(base, &mut arena)
        .map_err(|e| format!("reading checkpoint: {e:?}"))?;
    Ok(arena)
}

fn digest(arena: Sha256, records: &[u8]) -> Sha256 {
    let mut hash = Hasher::default();
    hash.update(HEADER);
    hash.update(&arena.0);
    hash.update(records);
    hash.finish()
}

fn capture(
    mem: &dyn GuestMemory,
    slot: u16,
    state: &ext::State,
    script: &[u8],
) -> Result<Captured, String> {
    if sim_ext::last_slot(mem) != Some(slot) || mem.u32(SIZE).ok() != Some(ARENA as u32) {
        return Err("unexpected checkpoint slot or size".into());
    }
    let base = mem
        .u32(SOURCE)
        .map_err(|e| format!("checkpoint source: {e:?}"))?;
    let raw = state
        .slot(slot)
        .ok_or("no extension data for this checkpoint slot")?;
    let mut saved = SimExt::new();
    saved.restore(raw).map_err(|e| e.to_string())?;
    // A failed VM publication (for instance an oversized record) must
    // never pair the preceding tick's script with the new arena.
    if script.is_empty() || saved.get(&HS) != Some(script) {
        return Err("checkpoint has no matching HaloScript state".into());
    }
    let arena = arena_at(mem, base)?;
    let hash = digest(Sha256::of(&arena), raw);
    let records = [HEADER, &hash.0, raw].concat();
    Ok(Captured {
        slot,
        arena,
        records,
    })
}

impl Prepared {
    fn read(arena: &[u8], records: &[u8]) -> Result<Self, String> {
        if arena.len() != ARENA || records.len() > HEADER.len() + DIGEST + ext::MAX_BYTES {
            return Err("invalid campaign checkpoint size".into());
        }
        let (expected, raw) = records
            .strip_prefix(HEADER)
            .and_then(|bytes| bytes.split_at_checked(DIGEST))
            .ok_or("invalid campaign checkpoint header or version")?;
        let arena = Sha256::of(arena);
        if expected != digest(arena, raw).0 {
            return Err("checkpoint arena and records do not match".into());
        }
        let mut ext = SimExt::new();
        ext.restore(raw).map_err(|e| e.to_string())?;
        let script = ext.get(&HS).ok_or("checkpoint has no HaloScript state")?;
        hs::vm::VmState::decode(script).map_err(|e| e.to_string())?;
        Ok(Self { arena, ext })
    }

    fn apply(
        self,
        mem: &dyn GuestMemory,
        restore: impl FnOnce(&dyn GuestMemory, &[u8]) -> Result<(), String>,
    ) -> Result<SimExt, String> {
        let base = mem
            .u32(global::GAME_STATE_BASE.base)
            .map_err(|e| format!("restored arena: {e:?}"))?;
        if self.arena != Sha256::of(&arena_at(mem, base)?) {
            return Err("the loaded arena differs from the supplied checkpoint".into());
        }
        restore(mem, self.ext.get(&HS).expect("validated HaloScript state"))?;
        Ok(self.ext)
    }
}

pub(crate) fn hooks(b: &mut hooks::Builder, state: &Arc<super::State>) {
    let s = Arc::clone(state);
    b.raw()
        .before(
            &points::GAME_STATE_WRITE_SLOT,
            "capture paired checkpoint",
            move |c| {
                let guest = c.ctx.runtime().memory();
                let (slot, from) = (c.cpu.eax as u16, guest.u32(c.cpu.esp).ok());
                s.selection.checkpoints.write(|| {
                    // Only GAME_STATE_SAVE has just selected a slot and copied
                    // this tick's records. Refuse an unrelated writer invocation.
                    if from != Some(0x0012_3e81) {
                        return Err("unexpected checkpoint writer caller".into());
                    }
                    let script = engine::hs_runtime::save();
                    capture(&*guest, slot, &ext::global(), &script)
                });
                Ok(Flow::Continue)
            },
        )
        // The block is hashed as it is copied: with the larger pools in it.
        .after_feature(crate::larger_pools::FEATURE)
        .optional();
    let s = Arc::clone(state);
    b.raw()
        .observe_before(
            &points::GAME_STATE_FINISH_CALLBACKS,
            "restore paired checkpoint",
            move |o| {
                if sim_ext::loaded_arena(&*o.guest(), o.cpu.esp, o.cpu.eax) {
                    s.selection.checkpoints.finish(|prepared| {
                        // SimExt has cleared both old slot copies. Import the VM
                        // outside the extension lock and publish only on success.
                        let loaded = prepared.apply(&*o.guest(), engine::hs_runtime::restore)?;
                        ext::global().ext = loaded;
                        Ok(())
                    });
                }
            },
        )
        .after_feature(sim_ext::ID)
        .optional();
    let s = Arc::clone(state);
    b.raw()
        .observe_after(
            &points::GAME_STATE_RESTORE,
            "finish paired checkpoint request",
            move |_| {
                // Header failures never reach the callbacks. A short bulk read
                // reaches them without the success byte. Neither may arm a retry.
                s.selection
                    .checkpoints
                    .finish(|_| Err("native checkpoint read failed".into()));
            },
        )
        .optional();
}
