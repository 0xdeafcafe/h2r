//! The live host of row 15's kernels: the effect's fields in the World's
//! effects store, the object's placement from the objects store, and each
//! guest function the kernels call as one counted callout
//! (`Callouts::call`) with the registers retail holds at the call (the
//! callee-saved ones included, so a callee that reads its caller's `ebx`,
//! `esi` or `edi` sees retail's).
//!
//! | Callee | Registers in | Out |
//! |---|---|---|
//! | `badc0` | `eax` object, stack -1; `edi` handle, `ebx` data, `esi` object | `eax` |
//! | `baf80` | `ecx` object | `eax` the object's handle |
//! | `1794a0` | stack: object | `al` |
//! | `bab40` | stack: object, function, the effect's value | `al` |
//! | `3ddd0` | stack: the object's handle | `eax` the record index or -1 |
//!
//! Each call is made below the phase's frame and the body's saved
//! registers ([`super::RESERVE`]).

use guest_layout::entry::{GuestCall, Regs};
use guest_layout::memory::{GuestMemory, MemFault};
use ::sim_effects::bodies::{self, AliveHost, CullHost, DeleteHost, NONE, RestartHost, RetireHost};
use ::sim_effects::lifecycle::{self, Seeds};
use ::sim_effects::rows as effects;
use ::sim_effects::attachment;
use ::sim_effects::table::{Effect, EffectTable, flag};
use ::sim_effects::event;
use ::sim_effects::systems;
use ::sim_effects::tree;
use ::sim_effects::visibility;
use ::sim_objects::ObjectCore;
use sim_world::{Access, Handle, Rng, StoreId};

use super::RESERVE;
use super::rows;
use crate::sim_tick::{Callee, Callouts};

/// The tag table's pointer (`[4e3b44]`): 16-byte records whose `+8` is the
/// tag's data.
const TAGS: u32 = 0x004e_3b44;
/// The split-screen record's pointer (`[510c50]`): its byte `+5` hides
/// effects.
const SPLIT: u32 = 0x0051_0c50;
/// The default marker word and the default colour's pointer.
const MARKER: u32 = 0x0046_86c4;
const COLOUR: u32 = 0x0046_8710;
/// The render-state cache's pointer (`[509434]`): `0x100`-byte records
/// whose byte `+2` is a flag and `+28`, `+2c` the words an effect takes.
const RENDER_STATES: u32 = 0x0050_9434;
const RENDER_STATE_SHIFT: u32 = 8;

/// Publish the authoritative view before an effect. A previous publication
/// only permits a comparison. Prove equality under the same guest borrow
/// as the write, using page-local plain reads so traps or unreadable spans
/// fall back to the original store without an observable extra guest read.
/// Returns the bytes actually written.
pub(super) fn publish_view(
    m: &mut dyn GuestMemory,
    players: &sim_players::PlayersState,
    may_reuse: bool,
) -> Result<usize, MemFault> {
    let block = &players.first_person;
    if block.addr == 0 {
        return Ok(0);
    }
    if may_reuse && view_matches(m, block.addr, &block.bytes) {
        return Ok(0);
    }
    players.scatter_first_person(m)?;
    Ok(block.bytes.len())
}

fn view_matches(m: &dyn GuestMemory, mut addr: u32, mut bytes: &[u8]) -> bool {
    let mut page = [0u8; 4096];
    while !bytes.is_empty() {
        let n = bytes.len().min(page.len() - (addr as usize & 4095));
        if !m.read_plain(addr, &mut page[..n]) || page[..n] != bytes[..n] {
            return false;
        }
        bytes = &bytes[n..];
        addr = addr.wrapping_add(n as u32);
    }
    true
}

/// One effect of the walk: the World, the callouts and the handle.
pub struct Host<'h, 'w, 'c> {
    a: &'h mut Access<'w>,
    c: &'h Callouts<'c>,
    handle: u32,
}

impl<'h, 'w, 'c> Host<'h, 'w, 'c> {
    pub fn new(a: &'h mut Access<'w>, c: &'h Callouts<'c>, handle: u32) -> Self {
        Host { a, c, handle }
    }

    /// The effect, read. A handle the pool no longer holds is a bug in the
    /// walk or a callee that deleted what it should not have: it panics by
    /// name.
    fn effect<R>(&self, f: impl FnOnce(&Effect) -> R) -> R {
        let handle = self.handle;
        effects::read(&*self.a, |t| match t.get(Handle::from_raw(handle)) {
            Some(e) => f(e),
            None => panic!("effects row: effect {handle:#x} is not live"),
        })
    }

    /// The effect, written.
    fn edit<R>(&mut self, f: impl FnOnce(&mut Effect) -> R) -> R {
        let handle = self.handle;
        effects::with(&mut *self.a, |t| match t.get_mut(Handle::from_raw(handle)) {
            Some(e) => f(e),
            None => panic!("effects row: effect {handle:#x} is not live"),
        })
    }

    fn table<R>(&self, f: impl FnOnce(&EffectTable) -> R) -> R {
        effects::read(&*self.a, f)
    }

    /// Slot `index`'s effect, read; panics by name when it is not live.
    fn slot<R>(&self, index: u32, what: &str, f: impl FnOnce(&Effect) -> R) -> R {
        self.table(|t| match t.handle_at(index as u16).and_then(|h| t.get(h)) {
            Some(e) => f(e),
            None => panic!("effects row: {what} of slot {index}, which is not live"),
        })
    }

    /// The effect's element in the guest's array.
    fn datum(&self) -> u32 {
        let slot = self.handle & 0xffff;
        self.table(|t| t.datum_addr(slot))
    }

    /// Guest memory the World does not hold (`Callouts::guest_read`).
    fn peek<R>(&self, what: &str, f: impl FnOnce(&dyn GuestMemory) -> Result<R, MemFault>) -> R {
        self.c.guest_read(f).unwrap_or_else(|e| panic!("effects row: {what}: {e:?}"))
    }

    /// The effect's definition: the tag's data pointer.
    fn definition_ptr(&self) -> u32 {
        let index = self.effect(|e| e.definition()) & 0xffff;
        self.peek("definition", |m| m.u32(m.u32(TAGS)?.wrapping_add(index << 4).wrapping_add(8)))
    }

    /// The definition's flags dword `+0`.
    fn definition_word(&self) -> u32 {
        let at = self.definition_ptr();
        self.peek("definition flags", |m| m.u32(at))
    }

    /// The future holds the callouts alone, not the host (whose `Access`
    /// is not `Sync`), so the row's future stays `Send`.
    fn call<'f>(&self, callee: &'f Callee, call: GuestCall) -> impl std::future::Future<Output = Regs> + Send + 'f
    where
        'h: 'f,
        'c: 'f,
    {
        let c: &'h Callouts<'c> = self.c;
        async move {
            match c.call_shared(callee, call).await {
                Ok(regs) => regs,
                Err(e) => panic!("effects row: {}: the guest call failed: {e}", callee.name),
            }
        }
    }

    /// A call below the body's frame, `local` bytes down.
    fn frame(&self, callee: &Callee, local: u32) -> GuestCall {
        self.c.guest_call(callee).reserve(RESERVE + local)
    }

    /// The alive test's registers: `edi` the handle, `ebx` the data, `esi`
    /// the object (-1 before it is read).
    fn alive_frame(&self, callee: &Callee) -> GuestCall {
        let data = self.table(|t| t.datum_addr(0));
        self.frame(callee, 0x14).edi(self.handle).ebx(data).esi(self.effect(|e| e.object()))
    }

    /// Step 3 of the walk: delete instead of update.
    pub fn retires(&self) -> bool {
        let handle = self.handle;
        self.table(|t| ::sim_effects::walk::retires(t, handle))
    }

    /// Step 4 of the walk: `1792b0(handle, dt)` with `ebx` the handle.
    ///
    /// The update places the births of a first-person weapon's effects
    /// from the first-person block (`[4e9bc8]`, `+0x2060`), which is the
    /// Players store's. Check it again after each nested guest call.
    pub async fn update(&mut self, dt: u32, may_reuse: bool) -> Result<(), guest_layout::entry::EntryError> {
        {
            let site = crate::seam_static!("effect first person", "write", "bytes");
            let _time = site.time();
            let players = self.a.read(StoreId::Players).get::<sim_players::PlayersState>();
            let written = self.c.write(|m| publish_view(m, players, may_reuse))?;
            if players.first_person.addr != 0 {
                site.items(written as u64, (players.first_person.bytes.len() - written) as u64);
            }
        }
        let call = self.c.guest_call(&rows::UPDATE).reserve(RESERVE).ebx(self.handle).args([self.handle, dt]);
        self.c.call_shared(&rows::UPDATE, call).await?;
        Ok(())
    }
}

impl CullHost for Host<'_, '_, '_> {
    fn flags(&self) -> u16 {
        self.effect(|e| e.flags())
    }

    fn set_flags_low(&mut self, v: u8) {
        self.edit(|e| e.set_flags((e.flags() & 0xff00) | u16::from(v)));
    }

    fn cluster(&self) -> u16 {
        self.effect(|e| e.cluster())
    }

    fn object(&self) -> u32 {
        self.effect(|e| e.object())
    }

    fn definition(&self) -> u32 {
        self.definition_word()
    }

    fn split_hidden(&self) -> bool {
        let split = self.peek("split screen", |m| m.u32(SPLIT));
        split != 0 && self.peek("split screen byte", |m| m.u8(split.wrapping_add(5))) != 0
    }

    /// `3eb20`, in Rust (`sim_effects::visibility`).
    async fn cluster_test(&mut self, cluster: u16) -> bool {
        self.peek("cluster test", |m| visibility::cluster_visible(m, cluster))
    }

    /// `11c080` or `11c050`, in Rust: the effect's own cluster word is the
    /// one they read at `datum + 0x20`.
    async fn seen_test(&mut self, second: bool) -> bool {
        let cluster = self.effect(|e| e.cluster());
        self.peek("seen test", |m| visibility::cluster_seen(m, cluster, second))
    }

    /// `177610`, in Rust ([`bodies::retire`]).
    async fn retire(&mut self) -> bool {
        let handle = self.handle;
        bodies::retire(self, handle).await
    }
}

impl DeleteHost for Host<'_, '_, '_> {
    fn count(&self) -> i32 {
        self.table(|t| t.high_water()) as i32
    }

    fn salt(&self, index: u32) -> u16 {
        self.table(|t| t.handle_at(index as u16).map_or(0, |h| h.salt()))
    }

    fn attachment(&self, index: u32) -> u32 {
        self.table(|t| match t.handle_at(index as u16).and_then(|h| t.get(h)) {
            Some(e) => e.attachment(),
            None => panic!("effects row: attachment of slot {index}, which is not live"),
        })
    }

    fn detach(&mut self, index: u32, attachment: u32) {
        effects::with(&mut *self.a, |t| t.detach(index as u16, attachment));
    }

    /// `177590`, in Rust (`sim_effects::attachment`): the effect's object
    /// forgets it.
    async fn salt_check(&mut self, handle: u32, _salt: u16) {
        crate::effect_seen::record_change(crate::effect_seen::Change::Ended { effect: handle, unlink: false, caller: 0 });
        let object = effects::read(&*self.a, |t| t.get(Handle::from_raw(handle)).map(|e| e.object()));
        if let Some(object) = object.filter(|&o| o != NONE) {
            effects::with_objects_mut(&mut *self.a, |o| attachment::forget_effect(o, object, handle));
        }
    }

    /// `1771a0`, in Rust (`sim_effects::lifecycle::release`): the effect's
    /// looping sounds are silenced; the loops are the sound side's array,
    /// not a store.
    async fn release(&mut self, index: u32) {
        let (tag, object) = self.slot(index, "release", |e| (e.definition(), e.object()));
        self.c
            .write(|m| lifecycle::release(m, tag, object))
            .unwrap_or_else(|e| panic!("effects row: releasing the effect's sounds: {e:?}"));
    }

    /// `1773a0`, in Rust ([`bodies::unlink`]): the definition's count of
    /// chains (`+c`) from the tag data.
    fn location_count(&self, index: u32) -> i32 {
        let tag = self.slot(index, "definition", |e| e.definition()) & 0xffff;
        self.peek("definition locations", |m| {
            let definition = m.u32(m.u32(TAGS)?.wrapping_add(tag << 4).wrapping_add(8))?;
            Ok(m.u32(definition.wrapping_add(0xc))? as i32)
        })
    }

    fn location(&self, index: u32, slot: i32) -> u32 {
        self.slot(index, "location chains", |e| e.location_head(slot as usize))
    }

    /// The locations are the guest's array, not a store: the chain is freed
    /// in guest memory ([`event::free_locations`]).
    fn free_locations(&mut self, head: u32) {
        self.c
            .write(|m| {
                crate::effect_seen::note_chain_freed(&*m, head, crate::effect_seen::UNLINK);
                event::free_locations(m, head)
            })
            .unwrap_or_else(|e| panic!("effects row: freeing the locations: {e:?}"));
    }

    fn clear_location(&mut self, index: u32, slot: i32) {
        effects::with(&mut *self.a, |t| {
            let Some(h) = t.handle_at(index as u16) else {
                panic!("effects row: location chains of slot {index}, which is not live");
            };
            t.get_mut(h).expect("a live handle").set_location_head(slot as usize, NONE);
        });
    }

    /// `177460`, in Rust ([`systems::clear`]): the effect's words are the
    /// store's record, the particle arrays guest memory.
    async fn clear(&mut self, index: u32) {
        let c = self.c;
        effects::with(&mut *self.a, |t| c.write(|m| systems::clear(t, m, index as u16)))
            .unwrap_or_else(|e| panic!("effects row: clearing the effect's particle systems: {e:?}"));
    }

    /// `16ba40`: the pool's `delete`. A handle the pool refuses is a bug in
    /// the kernel's checks: it panics by name.
    async fn free(&mut self, handle: u32) -> u32 {
        effects::with(&mut *self.a, |t| {
            if t.delete(Handle::from_raw(handle)).is_err() {
                panic!("effects row: the pool refuses the free of {handle:#x}, which the delete's checks passed");
            }
        });
        handle
    }
}

impl RetireHost for Host<'_, '_, '_> {
    fn lifetime(&self, index: u32) -> u32 {
        self.slot(index, "lifetime", |e| e.lifetime())
    }

    fn systems(&self, index: u32) -> u32 {
        self.slot(index, "systems", |e| e.systems())
    }

    /// The systems are the render side's array, not a store: the chain is
    /// walked in guest memory ([`event::stop_systems`]).
    fn stop_systems(&mut self, first: u32) {
        self.c
            .write(|m| event::stop_systems(m, first))
            .unwrap_or_else(|e| panic!("effects row: stopping the systems: {e:?}"));
    }

    fn mark_stopped(&mut self, index: u32) {
        effects::with(&mut *self.a, |t| {
            let Some(h) = t.handle_at(index as u16) else {
                panic!("effects row: mark of slot {index}, which is not live");
            };
            let e = t.get_mut(h).expect("a live handle");
            e.set_flags(e.flags() | flag::STOPPED | flag::RETIRES);
        });
    }
}

impl RestartHost for Host<'_, '_, '_> {
    fn looping(&self, index: u32) -> bool {
        self.slot(index, "flags", |e| e.flags() & flag::KEEP_A != 0)
    }

    fn mark_restart(&mut self, index: u32, ending: bool) {
        effects::with(&mut *self.a, |t| {
            let Some(h) = t.handle_at(index as u16) else {
                panic!("effects row: restart mark of slot {index}, which is not live");
            };
            let e = t.get_mut(h).expect("a live handle");
            let ended = if ending { e.flags() | flag::ENDING } else { e.flags() & !flag::ENDING };
            e.set_flags(ended | flag::STOPPED);
        });
    }
}

impl AliveHost for Host<'_, '_, '_> {
    fn object(&self) -> u32 {
        self.effect(|e| e.object())
    }

    fn flags(&self) -> u16 {
        self.effect(|e| e.flags())
    }

    fn definition_flags(&self) -> u32 {
        self.definition_word()
    }

    fn function_a(&self) -> u32 {
        self.effect(|e| e.function_a())
    }

    fn function_b(&self) -> u32 {
        self.effect(|e| e.function_b())
    }

    fn colour_function(&self) -> u16 {
        self.effect(|e| e.colour_function())
    }

    /// `badc0`, in Rust (`sim_effects::tree::valid`), over the objects store.
    async fn object_valid(&mut self, object: u32) -> bool {
        effects::with_objects(&*self.a, |o| tree::valid(o, object))
    }

    /// `baf80`, in Rust (`sim_effects::tree::root`).
    async fn object_datum(&mut self, object: u32) -> u32 {
        effects::with_objects(&*self.a, |o| tree::root(o, object))
    }

    /// The object's slot is the low half of `baf80`'s answer; its body is
    /// in the objects store.
    fn follow(&mut self, datum: u32) {
        let slot = datum as u16;
        let marker = self.peek("default marker", |m| m.u16(MARKER));
        let (flags, velocity, location) = effects::with_objects(&*self.a, |o| {
            let Some(rec) = o.handle_at(slot).and_then(|h| o.get(h)) else {
                panic!("effects row: the alive test's object {datum:#x} (slot {slot}) is not in the objects store");
            };
            (rec.field(ObjectCore::BODY_FLAGS), rec.field(ObjectCore::VELOCITY), rec.field(ObjectCore::LOCATION))
        });
        self.edit(|e| {
            if (flags >> 8) & 1 != 0 {
                e.set_offset(velocity);
                e.set_location(u32::from_le_bytes([location[0], location[1], location[2], location[3]]));
                e.set_cluster(u16::from_le_bytes([location[4], location[5]]));
                e.set_marker(u16::from_le_bytes([location[6], location[7]]));
            } else {
                e.set_location(NONE);
                e.set_cluster(0xffff);
                e.set_marker(marker);
            }
        });
    }

    /// `1794a0`, in Rust (`sim_effects::tree::has_function_values`).
    async fn active(&mut self) -> bool {
        let object = self.effect(|e| e.object());
        // `1794a0` reads the header of `eax`, the root `baf80` answered for
        // the object, and walks the owner test from the object itself.
        effects::with_objects(&*self.a, |o| tree::has_function_values(o, tree::root(o, object), object))
    }

    async fn function_value(&mut self, second: bool) -> bool {
        let (function, out) =
            if second { (self.function_b(), 0x70) } else { (self.function_a(), 0x6c) };
        let object = self.effect(|e| e.object());
        let at = self.datum().wrapping_add(out);
        let call = self.alive_frame(&rows::FUNCTION_VALUE).args([object, function, at]);
        self.call(&rows::FUNCTION_VALUE, call).await.eax as u8 != 0
    }

    /// `bad50`, in Rust (`sim_effects::tree::change_colour`): the object's
    /// colour for the function, into the effect's, when the table has one.
    async fn change_colour(&mut self) {
        let (object, function) = self.effect(|e| (e.object(), e.colour_function()));
        let words = effects::with_objects(&*self.a, |o| tree::change_colour(o, object, i32::from(function as i16)));
        if let Some(words) = words {
            self.edit(|e| e.set_colour(words.map(f32::from_bits)));
        }
    }

    fn no_values(&mut self) {
        let wants_colour = self.effect(|e| e.colour_function() != 0);
        let colour = wants_colour.then(|| {
            self.peek("default colour", |m| {
                let at = m.u32(COLOUR)?;
                Ok([m.u32(at)?, m.u32(at.wrapping_add(4))?, m.u32(at.wrapping_add(8))?])
            })
        });
        self.edit(|e| {
            e.set_value_a(0);
            e.set_value_b(0);
            if let Some(words) = colour {
                e.set_colour(words.map(f32::from_bits));
            }
        });
    }

    /// `177260(0)`, in Rust ([`bodies::restart`]).
    async fn restart(&mut self) {
        let handle = self.handle;
        bodies::restart(self, handle, false).await;
    }

    /// `177310`, in Rust (`sim_effects::lifecycle::stop`). Its event draws
    /// from the shared stream: word 0 is the world's, word 4 the guest's.
    async fn stop(&mut self) {
        let handle = self.handle;
        let mut word0 = self.a.write(StoreId::Rng).rng.state();
        let c = self.c;
        let done = c.write(|m| {
            effects::with(&mut *self.a, |t| {
                let Some(h) = t.handle_at(handle as u16) else {
                    panic!("effects row: stop of effect {handle:#x}, which is not live");
                };
                let e = t.get_mut(h).expect("a live handle");
                lifecycle::stop(e, handle, m, &mut Seeds { word0: &mut word0 })
            })
        });
        done.unwrap_or_else(|e| panic!("effects row: stopping the effect: {e:?}"));
        self.a.write(StoreId::Rng).rng = Rng::new(word0);
    }

    /// `177610`, in Rust ([`bodies::retire`]).
    async fn retire(&mut self) -> bool {
        let handle = self.handle;
        bodies::retire(self, handle).await
    }

    /// `3ddd0` names the object's render-state record; from it (when the
    /// record's byte `+2` is set) the effect takes two words. The cache is
    /// the guest's and render-private, so it is read as `peek`s.
    async fn light(&mut self, datum: u32) {
        let call = self.alive_frame(&rows::RENDER_STATE).args([datum]);
        let index = self.call(&rows::RENDER_STATE, call).await.eax;
        if index == NONE {
            return;
        }
        let words = self.peek("render state", |m| {
            let cache = m.u32(RENDER_STATES)?;
            let record = m.u32(cache.wrapping_add(0x44))?.wrapping_add((index & 0xffff) << RENDER_STATE_SHIFT);
            if m.u8(record.wrapping_add(2))? == 0 {
                return Ok(None);
            }
            Ok(Some((m.u32(record.wrapping_add(0x2c))?, m.u32(record.wrapping_add(0x28))?)))
        });
        if let Some((a, b)) = words {
            self.edit(|e| {
                e.set_light_a(a);
                e.set_light_b(b);
            });
        }
    }

    async fn delete(&mut self) {
        let handle = self.handle;
        bodies::delete(self, handle).await;
    }
}
