//! `AiCx`: everything a ported AI function reads and writes
//! (docs/engine/sim-ai/ai-port-plan.md, "The skeleton"), and `gap!`.

use sim_world::{Rng, Tick};

use crate::nav::Nav;
use crate::store::Ai;
use crate::tags::AiTags;
use crate::x;

/// The object store the AI calls into.
pub type Objects = sim_objects::ObjectTable;
/// The players store.
pub type Players = sim_players::PlayersState;
/// The game store.
pub type Game = sim_game::GameState;

/// The context of one AI call. A ported function takes `cx: &mut AiCx` first.
pub struct AiCx<'a> {
    pub ai: &'a mut Ai,
    pub objects: &'a mut Objects,
    pub players: &'a Players,
    pub game: &'a Game,
    /// The shared stream `[0x4e7408]`: one `rng.next_u32()` per retail draw, at the same place.
    pub rng: &'a mut Rng,
    pub tick: Tick,
    pub tags: &'a AiTags,
    pub nav: &'a Nav,
    /// How a call that leaves the AI's own functions is answered (`x`).
    pub host: &'a mut dyn x::Host,
}

impl AiCx<'_> {
    /// The object in the slot `raw` names, as retail indexes the object
    /// headers by the handle's low word without comparing the salt. A free
    /// slot is a gap at the caller and the header and body the guest still
    /// holds there (`ObjectTable::stale_at`, [`crate::slots`]).
    #[track_caller]
    pub fn obj(&self, raw: u32) -> &sim_objects::ObjectRecord {
        match self.objects.at_slot_of(raw) {
            Some((_, r)) => r,
            None => {
                crate::slots::free_read("object");
                let objects = &*self.objects;
                crate::slots::stale(&self.ai.stale.objects, raw as u16, || {
                    objects.stale_at(&crate::guest::ReaderMem::current(), raw)
                })
            }
        }
    }

    /// As [`AiCx::obj`], writable: a free slot's writes stay in the crossing's copy.
    #[track_caller]
    pub fn obj_mut(&mut self, raw: u32) -> &mut sim_objects::ObjectRecord {
        match self.objects.handle_at(raw as u16) {
            Some(h) => self.objects.get_mut(h).expect("a handle just read is live"),
            None => {
                crate::slots::free_read("object");
                let objects = &*self.objects;
                crate::slots::stale_mut(&mut self.ai.stale.objects, raw as u16, || {
                    objects.stale_at(&crate::guest::ReaderMem::current(), raw)
                })
            }
        }
    }

    /// The player in the slot `raw` names (the low word, no salt compare). A
    /// free slot is a gap at the caller and the player the guest still holds
    /// there (`PlayersState::stale_at`, [`crate::slots`]).
    #[track_caller]
    pub fn player(&self, raw: u32) -> &sim_players::Player {
        let slot = raw as u16;
        match self.players.players.handle_at(slot).and_then(|h| self.players.players.get(h)) {
            Some(p) => p,
            None => {
                crate::slots::free_read("player");
                let players = self.players;
                crate::slots::stale(&self.ai.stale.players, slot, || {
                    players.stale_at(&crate::guest::ReaderMem::current(), raw)
                })
            }
        }
    }

    /// The actor in the slot `h` names (the low word, no salt compare, as retail
    /// indexes the array). A free slot is a gap at the caller and the guest's stale
    /// element ([`crate::slots`]).
    #[track_caller]
    pub fn actor(&self, h: sim_world::Handle) -> &crate::records::Actor {
        crate::slot!(self.ai, actors, h.raw())
    }

    /// As [`AiCx::actor`], writable.
    #[track_caller]
    pub fn actor_mut(&mut self, h: sim_world::Handle) -> &mut crate::records::Actor {
        crate::slot_mut!(self.ai, actors, h.raw())
    }

    /// Reads the block at the guest pointer `addr` (a pointer argument), through the host.
    pub fn mem_read(&mut self, addr: u32, out: &mut [u8]) {
        self.host.read_mem(addr, out);
    }

    /// Writes `bytes` at the guest pointer `addr`, through the host.
    pub fn mem_write(&mut self, addr: u32, bytes: &[u8]) {
        self.host.write_mem(addr, bytes);
    }

    /// The word at the guest pointer `addr`.
    pub fn mem_u32(&mut self, addr: u32) -> u32 {
        let mut b = [0u8; 4];
        self.host.read_mem(addr, &mut b);
        u32::from_le_bytes(b)
    }

    /// The signed 16-bit word at the guest pointer `addr`: what retail reads of a table past the port's copy of it.
    pub fn mem_i16(&mut self, addr: u32) -> i16 {
        let mut b = [0u8; 2];
        self.host.read_mem(addr, &mut b);
        i16::from_le_bytes(b)
    }

    /// Stores the word `v` at the guest pointer `addr`.
    pub fn set_mem_u32(&mut self, addr: u32, v: u32) {
        self.host.write_mem(addr, &v.to_le_bytes());
    }

    /// `[0x4e6948]+8`: the game engine's mode word, which the AI compares with 1 and 2.
    pub fn engine_mode(&self) -> u32 {
        match self.game.inputs.engine {
            Some(e) => e.mode,
            None => panic!("sim-ai: the game store has no engine env"),
        }
    }

    /// The skull byte `index` of the array at `0x4f55dc` (docs/extensions/game/skulls.md): one byte a skull, set by
    /// `1df3e0`, which no store of the native sim holds yet, so it is read where the game keeps it.
    pub fn skull(&mut self, index: u32) -> bool {
        let mut b = [0u8; 1];
        self.host.read_mem(0x004f_55dc + index, &mut b);
        b[0] != 0
    }

    /// `E+0xc` is 4: this machine is a client, where no AI runs.
    pub fn is_client(&self) -> bool {
        match self.game.inputs.engine {
            Some(e) => e.client,
            None => panic!("sim-ai: the game store has no engine env"),
        }
    }
}

/// A case a port cannot do yet (docs/engine/sim-rewrite.md, "Named gaps"). The
/// only body an unported case may have: it logs `sim-ai gap: <name> (<addr>)`
/// once and evaluates to `$default`, the safest carry-on value (a skipped call,
/// none, zero); `H2_GAPS=panic` makes it a panic. Never a call to lifted code.
#[macro_export]
macro_rules! gap {
    ($default:expr, $name:expr, $addr:expr) => {
        ::logging::gap!($default, "sim-ai gap: {} ({:#x})", $name, $addr)
    };
}
