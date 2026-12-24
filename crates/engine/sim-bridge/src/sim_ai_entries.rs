//! The AI's ported functions as hooks (docs/engine/sim-ai/ai-port-plan.md, "How `x::` is bound"): each
//! [`sim_ai::Entry`] the guest calls from outside the AI runs its typed port, with the AI, the
//! objects and the shared stream imported from the guest first and written back after.
//!
//! An entry builds the [`sim_ai::AiCx`] of one call: the AI's arrays read from the guest
//! ([`sim_ai::Ai::import`]), the object table the last entry left, read again for what the guest
//! wrote since ([`crate::object_writes`]), the players the last entry read while the guest
//! wrote none of their bytes ([`crate::player_reads`]), the engine's globals, the tag views, the stream's word, and a [`GuestHost`] whose
//! callouts scatter and import the stores around each guest call. The world is not read: an
//! entry may run inside a `World` row (a callout of the AI row, whose world is lent out), and
//! the guest is the truth for every store an entry reads until its writer is ported.
//!
//! Not installed: `1c83c0`, which the AI row owns ([`engine::ai_update::row`]), and `25c170`,
//! whose Rust body makes the Rust arrays only; the guest's prop arrays stay while a lifted
//! reader of them remains.

use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::points::{self, Point};
use hooks::Builder;
use sim_ai::entry::{Args, GameReads, Reg, RetKind, Sig, Thunk};
use sim_ai::{AiCx, Nav};
use sim_world::{Rng, Tick};

use crate::sim_ai_host::GuestHost;

/// The entries the AI row, a lifted allocation or a guest-side feature keeps: not hooked. `1c79e0`
/// stays the guest's because the Firefight feature hooks inside it (`0x1c79e9`,
/// `guest_layout::points::ai_gates`); its port is `sim_ai::lifecycle::ai_initialize_for_new_map`.
const NOT_INSTALLED: [u32; 3] = [0x001c_83c0, 0x0025_c170, 0x001c_79e0];

/// The point of each installed entry, by address.
const POINTS: [&Point; 53] = [
    &points::AI_UPDATE_BEHAVIORS,
    &points::AI_BEHAVIOUR_MARK_STACK,
    &points::AI_BEHAVIOUR_FIND,
    &points::AI_BEHAVIOUR_FLAGS,
    &points::AI_BEHAVIOUR_INSTALL,
    &points::AI_BEHAVIOUR_IMPULSE,
    &points::AI_BEHAVIOUR_ACTION,
    &points::AI_BEHAVIOUR_MOVEMENT,
    &points::AI_ACTOR_FOUND,
    &points::AI_SCRIPT_TIMER,
    &points::AI_TARGET_REPORT,
    &points::AI_PROP_REF_OF,
    &points::AI_CLUMP_PROP,
    &points::AI_TARGET_SCORE,
    &points::AI_PLAYER_NOTICE,
    &points::AI_PLAYER_NOTICE_ACTOR,
    &points::AI_ACTOR_RESET,
    &points::AI_ACTOR_CLEAR_REFS,
    &points::AI_ACTOR_DAMAGE_NOTE,
    &points::AI_CHARACTER_FLAGS,
    &points::AI_PROP_REF_TAKE,
    &points::AI_PROP_REFS_SWEEP,
    &points::AI_SWARM_OBJECT_DROP,
    &points::AI_SWARM_OBJECTS_CLEAR,
    &points::AI_SWARM_SPAWN,
    &points::AI_SWARM_SPAWNERS_RELEASE,
    &points::AI_MAP_DISPOSE,
    &points::AI_RECORDED_NEW_MAP,
    &points::AI_RECORDED_DISPOSE_MAP,
    &points::AI_PATH_REQUEST,
    &points::AI_PATH_SEARCH,
    &points::AI_PATH_SEARCH_LOOP,
    &points::AI_PATH_RECORD_COST,
    &points::AI_PATH_RECORD_WALK,
    &points::AI_PATH_RECORD_AT,
    &points::AI_PATH_OPEN_SIFT_DOWN,
    &points::AI_PATH_OPEN_PUSH,
    &points::AI_FRIENDLY_RAY,
    &points::AI_FRIENDLY_ARC,
    &points::AI_UNIT_OF_OTHER_TEAM,
    &points::AI_PROPS_REFRESH,
    &points::AI_TEAM_RELATION,
    &points::AI_INJURY_NOTICE,
    &points::AI_KILL_NOTICE,
    &points::AI_LEVEL_PLAYER_SLOTS,
    &points::AI_PLAYER_SLOT_ADD,
    &points::AI_PLAYER_SLOTS_EMPTY,
    &points::AI_PLAYER_SLOTS_FORGET_OBJECT,
    &points::AI_SEAT_HELD,
    &points::AI_PLAYER_SEAT_NOTICE,
    &points::AI_PLAYER_SLOT_INDEX,
    &points::AI_PLAYER_SLOT_OF,
    &points::AI_DIALOGUE_EVALUATE_PATTERN,
];

/// The points of the written senses' entries (lane 3), by address.
const SENSE_POINTS: [&Point; 23] = [
    &points::AI_SENSE_CLUSTERS_DEAF,
    &points::AI_SENSE_CLUSTERS_DISTANCE,
    &points::AI_SENSE_RECORD_DIRECTION,
    &points::AI_SENSE_SCRIPTS_RELEASE,
    &points::AI_SENSE_IMPULSES_AGE,
    &points::AI_SENSE_PROP_NOTICE,
    &points::AI_SENSE_STATE_ONE,
    &points::AI_SENSE_STATE_SIX,
    &points::AI_SENSE_OBJECT_NOTICE,
    &points::AI_SENSE_REFERENCE_NOTICE,
    &points::AI_SENSE_PAIR_TELL,
    &points::AI_SENSE_OBSERVATION_EMPTY,
    &points::AI_SENSE_TRACK_EMPTY,
    &points::AI_SENSE_LOOK,
    &points::AI_SENSE_OBJECT_POINT,
    &points::AI_SENSE_REFERENCE_LEVEL,
    &points::AI_SENSE_REFERENCE_TELL,
    &points::AI_SENSE_REFERENCE_COUNTS,
    &points::AI_SENSE_TRACK_CLEAR,
    &points::AI_SENSE_TRACK_BYTE,
    &points::AI_SENSE_POINT_NOTICE,
    &points::AI_SENSE_FIRING_SET_TAKE,
    &points::AI_SENSE_FIRING_POSITION_SET,
];

fn point_of(addr: u32) -> &'static Point {
    POINTS
        .iter()
        .chain(SENSE_POINTS.iter())
        .copied()
        .find(|p| p.base == addr)
        .unwrap_or_else(|| panic!("sim-ai entry {addr:#x} has no point in guest_layout::points (add one, or list it in NOT_INSTALLED)"))
}

/// The value of the register `r` at the entry.
fn reg(e: &guest_layout::entry::Regs, r: Reg) -> u32 {
    match r {
        Reg::Eax => e.eax,
        Reg::Ecx => e.ecx,
        Reg::Edx => e.edx,
        Reg::Ebx => e.ebx,
        Reg::Esi => e.esi,
        Reg::Edi => e.edi,
        Reg::Ebp => e.ebp,
    }
}

/// The counter of the entry at `addr`: `sim_ai_<addr>` in the capture's callouts
/// (docs/extensions/agent/agent-api-render.md, "The slowest callout"), its imports and write-backs included.
fn entry_counter(addr: u32) -> &'static engine::store_stats::Seam {
    engine::store_stats::callout_at("sim_ai_", addr)
}

/// Keeps the call of `counter` that began at `start` when it is the slowest since the last take,
/// described by the entry's address, its registers and its first stack arguments.
fn note_slowest(counter: &'static engine::store_stats::Seam, start: timeline::host_clock::Instant, addr: u32, e: &guest_layout::entry::Regs, args: &Args) {
    let ns = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
    if counter.is_slowest(ns) {
        const STACK: [&str; 4] = ["arg0", "arg1", "arg2", "arg3"];
        let mut v = vec![("target", addr), ("eax", e.eax), ("ecx", e.ecx), ("edx", e.edx), ("ebx", e.ebx), ("esi", e.esi), ("edi", e.edi)];
        v.extend(STACK.iter().zip(args.stack).map(|(n, w)| (*n, w)));
        counter.set_slowest(engine::store_stats::Slowest { ns, args: v });
    }
}

/// The counter of the entries' crossings in: `calls` the entries run, `ns` their time bringing the
/// stores up to the guest, `vouched` those whose object table needed no read.
fn crossings_seam() -> &'static engine::store_stats::Seam {
    engine::seam_static!("sim-ai entry crossings", "watched", "")
}

/// What a crossing in reads of the game for an entry ([`GameReads`]). `Full`: the engine's globals
/// and the live team pair tables (`1df560`, `1df5d0`, `20f040`), the engine object at
/// `[0x55e4d0 + 4 * [[0x4e9ae8]+0xc14]]` and its virtual table, the game time and the stream's word.
/// `Mode`: the engine mode word `[[0x4e6948] + 8]` alone, in an otherwise empty game. `None`: an empty
/// game. Tick 0 and a stream not written back for both. Each reads what retail's body reads: the
/// player slot walk `1c7fe0` reads none of the game and runs at a multiplayer map's load (`14b5ea`),
/// and `1c80f0` (a player added, `14bc68`; the players' swap, `14c4ed`, `14c532`) and `1c8010` read
/// the mode word first and nothing else of it. Neither reads the engine table, whose word for the
/// game's index is no engine object at that load, so the engine object's read there is a gap retail
/// never makes.
fn read_game(m: &dyn guest_layout::memory::GuestMemory, reads: GameReads) -> (Rng, Tick, sim_game::GameState) {
    match reads {
        GameReads::Full => {}
        GameReads::None => {
            let mut game = sim_game::GameState::default();
            game.inputs.cheats = sim_game::cheats::active();
            return (Rng::new(0), Tick::new(0, 0), game);
        }
        GameReads::Mode => {
            let globals = m.u32(engine::game_seam::engine::ENGINE).unwrap_or(0);
            let mode = m.u32(globals.wrapping_add(8)).unwrap_or(0);
            let mut game = sim_game::GameState::default();
            game.inputs.engine = Some(sim_game::engine::Env { mode, ..Default::default() });
            game.inputs.cheats = sim_game::cheats::active();
            return (Rng::new(0), Tick::new(0, 0), game);
        }
    }
    let game = engine::game_seam::ai_view(m)
        .unwrap_or_else(|e| panic!("sim-ai entry: the engine's globals and the pair tables: {e:?}"));
    let time = m.u32(points::GAME_TIME.base).unwrap_or_else(|e| panic!("sim-ai entry: the game time: {e:?}"));
    let now = m.u32(time.wrapping_add(engine::sim_tick::TIME_TICK)).unwrap_or(0);
    let rate = m.u16(time.wrapping_add(2)).unwrap_or(0) as i16;
    let rng = engine::players_seam::read_seed(m).unwrap_or_else(|e| panic!("sim-ai entry: the stream: {e:?}"));
    (rng, Tick::new(now, rate.max(0) as u32), game)
}

/// One call of an entry: the typed port over the guest's stores.
pub async fn run_entry(cx: Cx, addr: u32, sig: Sig, thunk: Thunk, needs_tags: bool, game_reads: GameReads) -> EntryResult {
    let counter = entry_counter(addr);
    let _timed = counter.time();
    let start = timeline::host_clock::Instant::now();
    let entry = cx.entry();
    let mut args = Args::none();
    for &r in sig.regs {
        args.regs[r as usize] = reg(&entry, r);
    }
    for i in 0..usize::from(sig.stack) {
        args.stack[i] = cx.arg(i as u32)?;
    }
    // The stores: the AI out of its static (a nested entry finds it empty and reads the guest's
    // copy, which the outer call scattered before it called out), the objects and the stream.
    let mut ai = std::mem::take(&mut *sim_ai::guest::lock(&sim_ai::guest::AI));
    // The AI's arrays stay in the guest: the headers and salts now, each record when the port
    // first touches it, through this entry's memory while `_reading` is held.
    let _reading = sim_ai::guest::reading(&cx);
    // The crossing in: one count of `sim-ai entry crossings` per entry, and whether the objects'
    // read found the table current (`vouched`), so the agent's `profile.stores` gives crossings
    // a tick and how many needed no object read.
    let crossing = crossings_seam();
    let _crossing = crossing.time();
    let skipped_before = crate::object_writes::skipped();
    let (rng, tick, mut objects, game, players) = cx.write(|m| {
        // The objects the last entry left, read again for what the guest
        // wrote since (`crate::object_writes`), not imported whole.
        let objects = crate::object_writes::take(&mut *m);
        // The players the last entry read, kept while the guest wrote none
        // of their bytes (`crate::player_reads`): the AI only reads them.
        let players = match crate::player_reads::take(&mut *m) {
            Ok(p) => p,
            Err(sim_players::ImportError::Fault(_)) => crate::player_reads::HeldPlayers::empty(),
            Err(e) => panic!("sim-ai entry: the guest's players array is corrupt: {e:?}"),
        };
        // The AI's pools the guest left alone since the last entry are kept (`crate::ai_reads`).
        crate::ai_reads::refresh(&mut *m, &mut ai).unwrap_or_else(|e| panic!("sim-ai entry: refresh the AI: {e:?}"));
        let (rng, tick, game) = read_game(&*m, game_reads);
        (rng, tick, objects, game, players)
    });
    crossing.watched(crate::object_writes::skipped() != skipped_before, 0);
    drop(_crossing);
    // The map lifecycle slots run at a map load and dispose, before (or without) the AI's tags:
    // a multiplayer map has none to read. They read no tag, so they get empty views.
    let tags = if needs_tags { cx.read(|m| sim_ai::guest::tags(m)) } else { std::sync::Arc::new(sim_ai::tags::AiTags::default()) };
    let nav = Nav::default();
    let mut rng: Rng = rng;
    let mut host = GuestHost::new(cx.clone());
    let ret = {
        let mut aicx = AiCx {
            ai: &mut ai,
            objects: &mut objects,
            players: &players.state,
            game: &game,
            rng: &mut rng,
            tick,
            tags: &tags,
            nav: &nav,
            host: &mut host,
        };
        thunk(&mut aicx, &args).await
    };
    // Back to the guest: the AI's dirty slots and blocks, the objects' dirty
    // slots, the stream. The objects stay held for the next entry.
    cx.write(|m| {
        ai.scatter(&mut *m).unwrap_or_else(|e| panic!("sim-ai entry: scatter the AI: {e:?}"));
        if objects.is_dirty() {
            objects
                .scatter_slots_at(&mut *m, &objects.dirty_slots(), "sim-ai entry")
                .unwrap_or_else(|e| panic!("sim-ai entry: scatter the objects: {e:?}"));
            objects.clear_dirty();
        }
        if game_reads == GameReads::Full {
            engine::players_seam::scatter_seed(&rng, m).unwrap_or_else(|e| panic!("sim-ai entry: scatter the stream: {e:?}"));
        }
    });
    crate::object_writes::put(objects);
    crate::player_reads::put(players);
    *sim_ai::guest::lock(&sim_ai::guest::AI) = ai;
    note_slowest(counter, start, addr, &entry, &args);
    let pop = u16::from(sig.stack) * 4;
    Ok(match sig.ret {
        RetKind::None => Ret::new(0, pop),
        RetKind::Al | RetKind::Eax => Ret::new(ret.eax, pop),
        RetKind::Float => Ret::new(0, pop).with_xmm0(ret.float),
    })
}

/// One call of an entry that reads the tags and its arguments only ([`sim_ai::entry::Entry::tags_only`]):
/// no store is imported or written back, as `run_entry` does around every other entry. The AI's
/// sound lookups are 200 calls a frame in a fight, and the stores cost 25 us a call.
async fn run_tags_only(cx: Cx, addr: u32, sig: Sig, body: sim_ai::entry::TagsThunk) -> EntryResult {
    let counter = entry_counter(addr);
    let _timed = counter.time();
    let start = timeline::host_clock::Instant::now();
    let entry = cx.entry();
    let mut args = Args::none();
    for &r in sig.regs {
        args.regs[r as usize] = reg(&entry, r);
    }
    for i in 0..usize::from(sig.stack) {
        args.stack[i] = cx.arg(i as u32)?;
    }
    let tags = cx.read(|m| sim_ai::guest::tags(m));
    let ret = body(&tags, &args);
    note_slowest(counter, start, addr, &entry, &args);
    let pop = u16::from(sig.stack) * 4;
    Ok(match sig.ret {
        RetKind::None => Ret::new(0, pop),
        RetKind::Al | RetKind::Eax => Ret::new(ret.eax, pop),
        RetKind::Float => Ret::new(0, pop).with_xmm0(ret.float),
    })
}

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[],
    // The functions the ports call that stay the guest's.
    calls: &[engine::ai_update::callees::ADDRESSES, sim_ai::lifecycle::GUEST_CALLS],
    install,
};

/// Installs every entry of `sim-ai` the guest calls from outside the AI, and the home of the player
/// slots past the guest's two with the players' delete and swap hooks that empty them
/// ([`install_player_slots`]).
pub(crate) fn install(b: &mut Builder) {
    install_player_slots(b);
    for (_, entries) in sim_ai::all_entries() {
        for e in entries {
            if NOT_INSTALLED.contains(&e.addr) {
                continue;
            }
            let (addr, sig, thunk, game_reads) = (e.addr, e.sig, e.call, e.game_reads());
            let needs_tags = e.reads_tags() && !sim_ai::lifecycle::PORTS.iter().any(|(at, _)| *at == e.addr);
            let label: &'static str = Box::leak(format!("sim-ai: {:#x}", e.addr).into_boxed_str());
            let hook = match e.tags_only() {
                Some(body) => {
                    b.raw().implement_async(point_of(e.addr), label, move |cx| -> EntryFuture { Box::pin(run_tags_only(cx, addr, sig, body)) })
                }
                None => b
                    .raw()
                    .implement_async(point_of(e.addr), label, move |cx| -> EntryFuture { Box::pin(run_entry(cx, addr, sig, thunk, needs_tags, game_reads)) }),
            };
            if e.is_replaces_guest() {
                hook.replaces_guest();
            }
        }
    }
}

/// The player slots past the guest's two (docs/engine/sim-ai/ai-port-plan.md, "Fixed counts"): their
/// home in guest memory, which every crossing mirrors ([`sim_ai::guest::set_more_player_slots_home`]),
/// so `1c8180` answers a guest address for any player's slot; and the AI part of the players' delete
/// `14c540` and swap `14c320` over that home. The lifted bodies empty slots 0 and 1 of a player that
/// goes; these hooks empty the rest at the same moment ([`sim_ai::guest::forget_player_at_home`]): the
/// delete at its entry (`eax` the player, `14c554`), each side of the swap at the engine's notice
/// `158000` it makes just before (`ebx` the old datum, `14c4ca`, `14c50f`). The rest of both stays
/// lifted: the players array, the datum and the engine's notices are not the AI's.
fn install_player_slots(b: &mut Builder) {
    match b.guest_alloc(sim_ai::guest::HOME_BYTES, runtime::guest::Permissions::RW) {
        Ok(home) => sim_ai::guest::set_more_player_slots_home(home),
        Err(e) => {
            logging::gap!((), "sim-ai gap: no guest home for the player slots past two ({e:?}); 1c8180 answers none for them");
            return;
        }
    }
    b.raw().before(&points::PLAYERS_DELETE, "sim-ai: 0x14c540 player slots", |c| {
        let player = c.cpu.eax;
        forget_at_home(c, player);
        Ok(hooks::Flow::Continue)
    });
    b.raw().before(&points::ENGINE_PLAYERS_SWAPPED, "sim-ai: 0x14c320 player slots", |c| {
        let old = c.cpu.ebx;
        forget_at_home(c, old);
        Ok(hooks::Flow::Continue)
    });
}

/// [`sim_ai::guest::forget_player_at_home`] over the call's memory.
fn forget_at_home(c: &hooks::Call<'_>, player: u32) {
    let rt = std::sync::Arc::clone(c.ctx.runtime());
    let mut mem = rt.memory();
    let m: &mut dyn guest_layout::memory::GuestMemory = &mut *mem;
    sim_ai::guest::forget_player_at_home(m, sim_ai::guest::more_player_slots_home(), player);
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;
    use guest_layout::{GuestMemory, MemFault};

    /// A memory that keeps the address of every read it serves.
    struct Reads<'a> {
        inner: &'a FakeGuest,
        at: std::cell::RefCell<Vec<u32>>,
    }

    impl GuestMemory for Reads<'_> {
        fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
            self.at.borrow_mut().push(addr);
            self.inner.read(addr, buf)
        }
        fn write(&mut self, addr: u32, _: &[u8]) -> Result<(), MemFault> {
            panic!("the crossing's game read wrote {addr:#x}")
        }
    }

    /// A multiplayer map's load as the Coagulation boot met it: the game's engine index names a
    /// table word that holds a float (1.618, `0x3fcf1bbd`), not an engine object, and the engine
    /// globals say multiplayer (`E+8` = 2).
    fn loading_guest() -> FakeGuest {
        use engine::game_seam::engine::{ENGINE, ENGINES, GAME};
        const G: u32 = 0x0064_0000;
        const E: u32 = 0x0064_2000;
        const T: u32 = 0x0064_4000;
        const SEED: u32 = 0x0064_4800;
        let mut g = FakeGuest::new();
        g.map(0x004e_6000, 0x4000).map(0x0051_0000, 0x1_0000).map(ENGINES & !0xfff, 0x1000);
        g.map(G, 0x2000).map(E, 0x2000).map(T, 0x1000);
        g.put_u32(GAME, G).put_u32(ENGINE, E).put_u32(points::GAME_TIME.base, T);
        g.put_u32(points::RANDOM_SEEDS.base, SEED).put_u32(SEED, 0x1234);
        g.put_u32(G + 0xc14, 6).put_u32(ENGINES + 4 * 6, 0x3fcf_1bbd).put_u32(E + 8, 2);
        g
    }

    #[test]
    fn the_player_slot_walks_read_no_game_as_retail_reads_none() {
        let guest = loading_guest();
        let walks = [0x1c7fe0, 0x1c8390, 0x1c8150, 0x1c8180];
        let entries: Vec<_> = sim_ai::all_entries().into_iter().flat_map(|(_, es)| es.iter()).collect();
        for addr in walks {
            let e = entries.iter().find(|e| e.addr == addr).unwrap_or_else(|| panic!("{addr:#x} is an entry"));
            let m = Reads { inner: &guest, at: Default::default() };
            let (_, tick, game) = read_game(&m, e.game_reads());
            assert_eq!(*m.at.borrow(), Vec::<u32>::new(), "{addr:#x} read the game");
            assert!(game.inputs.engine.is_none() && tick == Tick::new(0, 0), "{addr:#x}");
        }
        // A player added or swapped (`1c80f0`) and the level defaults (`1c8010`) read the mode word
        // alone, as retail's bodies do first: multiplayer here, and no engine table word.
        for addr in [0x1c8010, 0x1c80f0] {
            let e = entries.iter().find(|e| e.addr == addr).unwrap_or_else(|| panic!("{addr:#x} is an entry"));
            let m = Reads { inner: &guest, at: Default::default() };
            let (_, _, game) = read_game(&m, e.game_reads());
            let globals = guest.u32(engine::game_seam::engine::ENGINE).expect("mapped");
            assert_eq!(*m.at.borrow(), vec![engine::game_seam::engine::ENGINE, globals + 8], "{addr:#x}");
            assert_eq!(game.inputs.engine.map(|e| e.mode), Some(2), "{addr:#x}");
        }
        // An entry that reads the whole game reads the engine's virtual table through the table's
        // word: the read the boot logged at 0x3fcf1bbd.
        let m = Reads { inner: &guest, at: Default::default() };
        read_game(&m, GameReads::Full);
        assert!(m.at.borrow().contains(&0x3fcf_1bbd), "{:x?}", m.at.borrow());
    }

    #[test]
    fn every_crossing_carries_the_ticks_cheats_and_none_outside_one() {
        use sim_game::cheats::{Cheats, TickScope};
        let guest = loading_guest();
        let on = Cheats { medusa: true, bump_possession: true, ..Cheats::OFF };
        for reads in [GameReads::None, GameReads::Mode, GameReads::Full] {
            assert_eq!(read_game(&guest, reads).2.inputs.cheats, Cheats::OFF, "{reads:?} outside a tick");
            let scope = TickScope::enter(on);
            assert_eq!(read_game(&guest, reads).2.inputs.cheats, on, "{reads:?} in a cheating tick");
            drop(scope);
            assert_eq!(read_game(&guest, reads).2.inputs.cheats, Cheats::OFF, "{reads:?} after it");
        }
    }

    #[test]
    fn an_entrys_slowest_call_names_its_address_registers_and_arguments() {
        let counter = entry_counter(0x7f_0930);
        assert_eq!(counter.name, "sim_ai_7f0930");
        let e = guest_layout::entry::Regs { eax: 1, ecx: 2, edx: 3, ebx: 4, esi: 5, edi: 6, ..Default::default() };
        let mut args = Args::none();
        args.stack[0] = 0x10;
        args.stack[1] = 0x20;
        note_slowest(counter, timeline::host_clock::Instant::now(), 0x7f_0930, &e, &args);
        let taken = engine::store_stats::callout_take_slowest();
        let (_, w) = taken.iter().find(|(n, _)| *n == "sim_ai_7f0930").expect("the entry's slowest call is kept");
        let want = [
            ("target", 0x7f_0930),
            ("eax", 1),
            ("ecx", 2),
            ("edx", 3),
            ("ebx", 4),
            ("esi", 5),
            ("edi", 6),
            ("arg0", 0x10),
            ("arg1", 0x20),
            ("arg2", 0),
            ("arg3", 0),
        ];
        assert_eq!(w.args, want);
    }
}
