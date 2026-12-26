//! The engine's shared steps (docs/engine/sim-bridge/lifted-to-rust-map.md, "Game
//! engine and modes"): the lifted engine update `0x15c150` and the
//! functions it calls, as Rust over guest memory. Row 6 (`game_engine`) is a
//! `Port` row whose body is [`update`]: the rules host runs the game's rules
//! and this is the rest of retail's per-tick engine step. The retail
//! engines' own rule bodies are not here: a game plays on the script index
//! ([`SCRIPT_INDEX`]), whose engine object holds only shared empty bodies in
//! the rule slots, and an engine index that is a retail engine is a gap,
//! named by [`update`].
//!
//! `G` is the game globals `[0x4e9ae8]`, `E` the engine globals
//! `[0x4e6948]`, `T` the game time `[0x510c54]` (`+2` ticks a second as an
//! `i16`, `+4` the tick length, `+8` the tick), `P` a player in the players
//! array (`0x21c` bytes from `[[0x4e8c24] + 0x44]`) and `O` an object.
//!
//! | Module | Retail functions |
//! |---|---|
//! | [`players`] | the players iterator `0x19f240`, `0x19f300`; the tests `0x158a50`, `0x15db30`, `0x15b2f0`, `0x15eb20`, `0x161e10`; the datum lookups `0x16bae0`, `0x187450`; the slot clamp `0x1520a0` and its flag `0x152240` |
//! | [`timers`] | the time limit `0x15be20`, `0x162470`; the replicated marks `0xa7810`, `0xa7840`; the per-player countdowns `0x162a30`, `0x161f30`, `0x15c000`, `0x15ece0` |
//! | [`player_step`] | the per-player update `0x15bb20` with `0x162c50` and the time announcer `0x1967d0`; the team announcement `0x15ba90` |
//! | [`update`] | `0x15c150` itself |
//! | [`netgame`] | the netgame equipment state: the globals' allocation `0x157450`, the set-up `0x15ace0`, the round reset `0x15ad30`, the rebind `0x15adb0`, the release `0x15b220` |
//!
//! The virtuals of the engine object (`+0x3c`, `+0x48`, `+0x4c`, `+0x64`,
//! `+0x8c`, `+0x90`, `+0x98`) are guest calls through the object's vtable
//! ([`vcall`]): on the script index they are Slayer's shared bodies, and a
//! host extension may hook one. The guest functions this slice does not own
//! are declared in [`GUEST_CALLS`] and called by name.

use guest_layout::Off;
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

pub mod netgame;
pub mod players;
pub mod player_step;
pub mod timers;
pub mod update;
pub mod voice;

pub use update::{run, update};

/// Row 6's guest entry.
pub const ENTRY: u32 = 0x0015_c150;
/// The engine index every multiplayer game plays on.
pub const SCRIPT_INDEX: u32 = crate::game_seam::engine::SCRIPT_INDEX;

/// The game globals pointer.
pub const GAME: u32 = 0x004e_9ae8;
/// The engine globals pointer.
pub const ENGINE: u32 = 0x004e_6948;
/// The players array pointer.
pub const PLAYERS: u32 = 0x004e_8c24;
/// The players' globals; `+0xc` the four local users' players.
pub const USERS: u32 = 0x004e_8c20;
/// The objects pool pointer.
pub const OBJECTS: u32 = 0x004e_0300;
/// The game time pointer.
pub const TIME: u32 = guest_layout::points::GAME_TIME.base;
/// The engine table, by `G+0xc14`.
pub const ENGINES: u32 = 0x0055_e4d0;

/// `G+0xc14`: the engine index.
pub const INDEX: u32 = 0xc14;
/// `G+0xc04`: the round state the machine has reached.
pub const STATE: u32 = 0xc04;
/// `G+0x6c`: the round state.
pub const ROUND_STATE: u32 = 0x6c;
/// `G+0x70`: the tick the round began.
pub const BEGAN: u32 = 0x70;
/// `G+0x2c`: each player's replicated entity.
pub const ENTITIES: u32 = 0x2c;
/// `G+0x24`: the game's replicated entity.
pub const GAME_ENTITY: u32 = 0x24;
/// A player's size.
pub const PLAYER: u32 = 0x21c;

/// The clamp's `[0x45dbc0]`: one.
pub const ONE: u32 = 0x0045_dbc0;

/// Each local user's fade counter, indexed by the signed user slot.
pub const FADE_TICKS: Off<u8> = Off::new(0x004e_9af0);

fn engine_object(mem: &dyn GuestMemory) -> Result<u32, MemFault> {
    let game = mem.u32(GAME)?;
    let index = mem.u32(game.wrapping_add(INDEX))?;
    mem.u32(ENGINES.wrapping_add(index.wrapping_mul(4)))
}

/// Whether the current game has an engine object.
pub fn engine_loaded(mem: &dyn GuestMemory) -> Result<bool, MemFault> {
    Ok(engine_object(mem)? != 0)
}

/// The fade counter for a local user.
pub fn fade_ticks(mem: &dyn GuestMemory, local_user: i32) -> Result<u8, MemFault> {
    FADE_TICKS.read(mem, local_user as u32)
}

/// The guest functions the shared steps call that no module here owns:
/// the event post, the entity update flags (Rust in [`crate::game_seam::leaves`],
/// reached directly), the sound, the network's voice and the guest steps a
/// later slice of this port takes over.
pub const EVENT_POST: u32 = 0x0019_eb90;
/// `0x19eb30`, the event show (`edi` the event).
pub const EVENT_SHOW: u32 = 0x0019_eb30;
/// `0xa7c50`, the event send (`edx` the event).
pub const EVENT_SEND: u32 = 0x000a_7c50;

/// Every guest function the update calls by name.
pub const GUEST_CALLS: &[u32] = &[
    EVENT_POST,
    EVENT_SHOW,
    EVENT_SEND,
    timers::ANNOUNCER_SOUND,
    timers::VOICE_TALKING,
    timers::LEADER,
    timers::ROUND_RESOLVE,
    update::PENDING_WEAPON_TIMERS,
    update::PENDING_NETGAME,
    update::PENDING_PLAYER_FLAGS,
    update::PENDING_LAST_PLAYER,
    update::PENDING_STANDINGS,
    update::PENDING_LOCAL_ANNOUNCE,
    update::PENDING_STATE_FLAGS,
];

pub(crate) type R<T> = Result<T, EntryError>;

/// Guest memory from the entry's context, typed by width: each access is
/// one read or write, in the order retail made them.
#[derive(Clone, Copy)]
pub struct Mem<'a>(pub &'a Cx);

impl Mem<'_> {
    pub fn u8(&self, a: u32) -> R<u8> {
        Ok(self.0.read(|m| m.u8(a))?)
    }
    pub fn u16(&self, a: u32) -> R<u16> {
        Ok(self.0.read(|m| m.u16(a))?)
    }
    pub fn i16(&self, a: u32) -> R<i32> {
        Ok(i32::from(self.u16(a)? as i16))
    }
    pub fn u32(&self, a: u32) -> R<u32> {
        Ok(self.0.read(|m| m.u32(a))?)
    }
    pub fn i32(&self, a: u32) -> R<i32> {
        Ok(self.u32(a)? as i32)
    }
    pub fn f32(&self, a: u32) -> R<f32> {
        Ok(f32::from_bits(self.u32(a)?))
    }
    pub fn set_u8(&self, a: u32, v: u8) -> R<()> {
        Ok(self.0.write(|m| m.set_u8(a, v))?)
    }
    pub fn set_u16(&self, a: u32, v: u16) -> R<()> {
        Ok(self.0.write(|m| m.set_u16(a, v))?)
    }
    pub fn set_u32(&self, a: u32, v: u32) -> R<()> {
        Ok(self.0.write(|m| m.set_u32(a, v))?)
    }
    pub fn set_f32(&self, a: u32, v: f32) -> R<()> {
        self.set_u32(a, v.to_bits())
    }
    /// `G`.
    pub fn game(&self) -> R<u32> {
        self.u32(GAME)
    }
    /// `E`.
    pub fn engine_globals(&self) -> R<u32> {
        self.u32(ENGINE)
    }
    /// `T`.
    pub fn time(&self) -> R<u32> {
        self.u32(TIME)
    }
    /// `(i16) T+2`: ticks a second.
    pub fn rate(&self) -> R<i32> {
        let t = self.time()?;
        self.i16(t.wrapping_add(2))
    }
    /// `T+8`: the tick.
    pub fn tick(&self) -> R<u32> {
        let t = self.time()?;
        self.u32(t.wrapping_add(8))
    }
    /// `(i8) E+0xc`: the machine's mode; 4 is a client.
    pub fn mode(&self) -> R<i32> {
        let e = self.engine_globals()?;
        Ok(i32::from(self.u8(e.wrapping_add(0xc))? as i8))
    }
    /// The engine object in the table at `G+0xc14`; 0 for none.
    pub fn engine_object(&self) -> R<u32> {
        Ok(self.0.read(engine_object)?)
    }
    /// Player `handle`'s record: `[[0x4e8c24] + 0x44] + (handle & 0xffff) * 0x21c`.
    pub fn player(&self, handle: u32) -> R<u32> {
        let array = self.u32(PLAYERS)?;
        let data = self.u32(array.wrapping_add(0x44))?;
        Ok((handle & 0xffff).wrapping_mul(PLAYER).wrapping_add(data))
    }
    /// The object `handle` names, unchecked as retail reads it inline:
    /// `[[[0x4e0300] + 0x44] + (handle & 0xffff) * 12 + 8]`.
    pub fn object(&self, handle: u32) -> R<u32> {
        let pool = self.u32(OBJECTS)?;
        let rows = self.u32(pool.wrapping_add(0x44))?;
        self.u32(rows.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(8))
    }
    /// `G+0x2c+4*slot`: the replicated entity of player `slot` (the low half
    /// sign-extended, as retail's `movsx`).
    pub fn entity_of(&self, slot: u32) -> R<u32> {
        let g = self.game()?;
        self.u32(g.wrapping_add(ENTITIES).wrapping_add(((slot as u16 as i16 as i32) as u32).wrapping_mul(4)))
    }
}

/// `cvttss2si`: truncates toward zero; out of range and NaN are the integer
/// indefinite, `0x80000000`.
pub fn cvtt(v: f32) -> i32 {
    let t = v.trunc();
    if (-2_147_483_648.0..2_147_483_648.0).contains(&t) { t as i32 } else { i32::MIN }
}

/// `fld dword; fistp dword`: rounds to nearest even ([`sim_core::fpu::fistp_f32`]).
pub use sim_core::fpu::fistp_f32 as fistp;

/// The context of a body: the entry's [`Cx`] and the stack the driver keeps
/// below its entry `esp`. The scratch blocks (events, out-parameters) lie
/// under that, and each guest call's frame under the blocks.
#[derive(Clone, Copy)]
pub struct Rt<'a> {
    pub cx: &'a Cx,
    pub reserve: u32,
}

/// The bytes the scratch blocks take under the driver's reserve.
pub const BLOCK: u32 = 0x200;
/// The stack kept clear of a call's frame under the blocks.
pub const FRAME: u32 = 0x400;

impl<'a> Rt<'a> {
    pub fn mem(self) -> Mem<'a> {
        Mem(self.cx)
    }
    /// The address of scratch block `n` (`0x40` bytes each).
    pub fn scratch(self, n: u32) -> u32 {
        self.cx.entry().esp.wrapping_sub(self.reserve).wrapping_sub(BLOCK).wrapping_add(0x40 * n)
    }
    /// A call to `target`, its frame clear of the blocks.
    pub fn call(self, target: u32) -> GuestCall {
        GuestCall::new(target).reserve(self.reserve.wrapping_add(FRAME))
    }
    /// A call into the engine object's virtual at `slot` (`ecx` the object,
    /// `args` on the stack, the first at `[esp+4]`); the target is read from
    /// the object's vtable as retail's `call [vtable + slot]`.
    pub async fn vcall(self, slot: u32, args: &[u32]) -> R<guest_layout::entry::Regs> {
        let m = self.mem();
        let engine = m.engine_object()?;
        let vtable = m.u32(engine)?;
        let target = m.u32(vtable.wrapping_add(slot))?;
        self.cx.call(self.call(target).ecx(engine).args(args.iter().copied())).await
    }
    /// `0x19eb90 (event: eax)`, the event post, for an event of `kind`.
    pub async fn post_event(self, kind: u32) -> R<()> {
        let at = self.scratch(0);
        self.cx.write(|m| write_event(m, at, &event_words(kind)))?;
        self.cx.call(self.call(EVENT_POST).eax(at)).await?;
        Ok(())
    }
}

/// The nine-word event the engine posts: the kind in word 1, nobody for the
/// players (`-1`), word 7 zero and the last a halfword of `0xffff`.
pub fn event_words(kind: u32) -> [u32; 9] {
    [0, kind, u32::MAX, u32::MAX, u32::MAX, u32::MAX, u32::MAX, 0, 0xffff]
}

/// Writes an event ([`event_words`]) to the scratch block `n` and returns its
/// address; the last word is written as a halfword, as retail's `mov [esp+..],ax`.
pub fn write_event(m: &mut dyn GuestMemory, at: u32, words: &[u32; 9]) -> Result<(), MemFault> {
    for (i, w) in words.iter().take(8).enumerate() {
        m.set_u32(at.wrapping_add(4 * i as u32), *w)?;
    }
    m.set_u16(at.wrapping_add(0x20), words[8] as u16)
}
