//! The render's private random stream (docs/engine/native-render/post/high-resolution.md,
//! "Determinism"). The render front-end steps the shared random seed
//! (`[0x004e7408]+0`, object code `0x001032a0` reached from the render),
//! so what a frame draws would choose the simulation's next random
//! numbers. While a world frame renders, the seed holds a private stream
//! of its own, and the simulation's seed is put back when the frame ends:
//! the simulation's stream then advances only by the simulation's draws,
//! whatever the view draws.
//!
//! Two features enter it: Theater's camera, while it changes what a
//! replay draws (`theater/camera.rs`), and [`RenderRng`], every world frame
//! of every session that renders. Both use
//! the one process stream ([`shared`]); a second enter in the same frame
//! is a no-op, so the frame is entered once and left once.
//!
//! The same two hooks give a drawn world frame the tick driver's frame
//! counters ([`crate::render_counters`], slice 10).

use std::sync::{Arc, Mutex, OnceLock};

use guest_layout::GuestMemory;
use hooks::render_rows::At;
use hooks::{Builder, Feature, Manifest};

pub const ID: &str = "render-rng";
/// Theater's camera feature (`theater::camera::FEATURE`), which enters the
/// same stream: ordered after it, so the two hooks at `RENDER_FRAME` do not
/// clash.
const THEATER_CAMERA: &str = "theater-camera";

/// The shared seed's save and the private stream.
#[derive(Default)]
pub struct Seeds {
    restore: Option<(u32, [u8; 8])>,
    private: Option<[u8; 8]>,
}

impl Seeds {
    /// Put the private stream in the seed, keeping the simulation's for
    /// [`Seeds::leave`]. The first enter starts the private stream from
    /// the simulation's seed. Entered already: nothing.
    pub fn enter(&mut self, guest: &mut dyn GuestMemory) {
        if self.restore.is_some() {
            return;
        }
        let Ok(addr) = guest.u32(crate::sim_glue::RANDOM_SEED_PTR) else {
            return;
        };
        if addr == 0 {
            return;
        }
        let mut original = [0; 8];
        if guest.read(addr, &mut original).is_ok()
            && guest
                .write(addr, self.private.as_ref().unwrap_or(&original))
                .is_ok()
        {
            self.restore = Some((addr, original));
        }
    }

    /// Keep where the private stream got to and put the simulation's seed
    /// back. Not entered: nothing.
    pub fn leave(&mut self, guest: &mut dyn GuestMemory) {
        let Some((addr, original)) = self.restore.take() else {
            return;
        };
        let mut advanced = [0; 8];
        if guest.read(addr, &mut advanced).is_ok() {
            self.private = Some(advanced);
        }
        let _ = guest.write(addr, &original);
    }
}

/// The process's render stream, shared by every feature that enters it.
pub fn shared() -> Arc<Mutex<Seeds>> {
    static SHARED: OnceLock<Arc<Mutex<Seeds>>> = OnceLock::new();
    SHARED.get_or_init(Default::default).clone()
}

/// The players' globals and their bitmask of valid machines (`+0x2c`);
/// their sixteen machine identifiers of six bytes (`+0x30`;
/// docs/live/bots/bots.md, "Players globals").
const PLAYER_GLOBALS: u32 = 0x004e_8c20;
const VALID_MACHINES: u32 = 0x2c;
const MACHINE_IDS: u32 = 0x30;
const MACHINE_ID_BYTES: u32 = 6;
const MACHINES: u32 = 16;

/// A game of more than one machine (another console, or a bot's phantom
/// machine): its peers simulate the same world through their own retail
/// cameras, so it keeps the retail lens (the random stream does not
/// depend on it).
/// Unreadable globals count as networked; none yet (the menus) does not.
pub fn networked(mem: &dyn GuestMemory) -> bool {
    let Ok(globals) = mem.u32(PLAYER_GLOBALS) else { return true };
    if globals == 0 {
        return false;
    }
    match globals.checked_add(VALID_MACHINES).map(|at| mem.u32(at)) {
        Some(Ok(mask)) => mask.count_ones() > 1,
        _ => true,
    }
}

/// A game with a machine on another console: a valid machine that is
/// neither this console's (`engine::game_seam::results::LOCAL_ID`) nor a
/// phantom bot's (`bots::phantom::handle_of`). Those peers simulate the
/// same world through their own retail cameras, so the game keeps the
/// retail lens. A game whose other machines are all phantoms has the one
/// simulation, this process's, so for the lens it is an offline game
/// ([`networked`] counts its machines too).
/// Unreadable globals, a mask or an identifier that does not read, or a
/// machine past the identifiers count as another console; none yet (the
/// menus) does not.
pub fn other_consoles(mem: &dyn GuestMemory) -> bool {
    other_consoles_by(|at, out| mem.read(at, out).is_ok())
}

/// [`other_consoles`] over any reader (`read(at, out)` is true when the
/// bytes read), for callers holding a [`crate::layout_glue::Gm`].
pub fn other_consoles_by(read: impl Fn(u32, &mut [u8]) -> bool) -> bool {
    let id_at = |at: u32| {
        let mut id = [0u8; 6];
        read(at, &mut id).then_some(id)
    };
    let word = |at: u32| {
        let mut w = [0u8; 4];
        read(at, &mut w).then(|| u32::from_le_bytes(w))
    };
    let Some(globals) = word(PLAYER_GLOBALS) else { return true };
    if globals == 0 {
        return false;
    }
    let Some(mask) = globals.checked_add(VALID_MACHINES).and_then(word) else {
        return true;
    };
    if mask >> MACHINES != 0 {
        return true;
    }
    let Some(local) = id_at(engine::game_seam::results::LOCAL_ID) else { return true };
    for index in 0..MACHINES {
        if mask & (1 << index) == 0 {
            continue;
        }
        let Some(id) = MACHINE_ID_BYTES
            .checked_mul(index)
            .and_then(|offset| MACHINE_IDS.checked_add(offset))
            .and_then(|offset| globals.checked_add(offset))
            .and_then(id_at)
        else {
            return true;
        };
        if id != local && bots::phantom::handle_of(id).is_none() {
            return true;
        }
    }
    false
}

/// Whether a frame takes the private stream: every world frame, whatever
/// the number of machines. The stream is render-only, so peers that render
/// differently still draw the same simulation random numbers.
pub fn private_frame(mem: &dyn GuestMemory) -> bool {
    sim_bridge::sim_frame::frame_kind(&sim_bridge::sim_frame::Addrs::HALO2, mem)
        == sim_bridge::sim_frame::FrameKind::World
}

/// Every world frame renders on the private stream. Registered by boot for
/// every session that renders, lockstep and input tapes included
/// (docs/engine/sim-bridge/sim-render-split.md, slice 5); a headless host has no
/// render and registers nothing.
pub struct RenderRng;

impl Feature for RenderRng {
    fn manifest(&self) -> Manifest {
        Manifest::new(ID, "The render's private random stream").doc("docs/engine/native-render/post/high-resolution.md")
    }

    fn build(&self, b: &mut Builder) -> Result<(), hooks::BuildError> {
        // A snapshot is taken between frames, when the simulation's seed is
        // back in place; the private stream only ever reaches drawing.
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        let seeds = shared();
        let entering = seeds.clone();
        // The frame counters ride the same two hooks (render_counters.rs).
        let counters = Arc::new(crate::render_counters::Counters::default());
        let reading = counters.clone();
        let addrs = sim_bridge::sim_frame::Addrs::HALO2;
        // The frame step enters and leaves them (`At::FrameStart`,
        // `At::FrameEnd`), Theater's camera before this one.
        b.render_row(At::FrameStart, hooks::Kind::Before, "enter the render's random stream", move |rt, _| {
            let mut guest = rt.memory();
            reading.enter(&addrs, &*guest);
            if private_frame(&*guest) {
                entering.lock().unwrap_or_else(|e| e.into_inner()).enter(&mut *guest);
            }
        })
        .after_feature(THEATER_CAMERA);
        b.render_row(At::FrameEnd, hooks::Kind::After, "restore the simulation's random stream", move |rt, _| {
            let mut guest = rt.memory();
            seeds.lock().unwrap_or_else(|e| e.into_inner()).leave(&mut *guest);
            counters.leave(&addrs, &mut *guest);
        })
        .after_feature(THEATER_CAMERA);
        Ok(())
    }
}

pub fn install(registry: &mut hooks::Registry) -> anyhow::Result<()> {
    registry.add(&RenderRng).map_err(|e| anyhow::anyhow!("render rng: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const SEED: u32 = 0x0060_0000;

    fn guest(seed: [u8; 8]) -> FakeGuest {
        let mut mem = FakeGuest::new();
        mem.put_u32(crate::sim_glue::RANDOM_SEED_PTR, SEED).put(SEED, &seed);
        mem
    }

    fn seed(mem: &FakeGuest) -> [u8; 8] {
        let mut out = [0; 8];
        mem.read(SEED, &mut out).unwrap();
        out
    }

    #[test]
    fn a_frame_on_the_private_stream_leaves_the_simulations_seed_as_it_was() {
        let mut mem = guest([1; 8]);
        let mut seeds = Seeds::default();
        seeds.enter(&mut mem);
        assert_eq!(seed(&mem), [1; 8], "the first frame starts from the simulation's seed");
        mem.put(SEED, &[7; 8]); // the render steps it
        seeds.leave(&mut mem);
        assert_eq!(seed(&mem), [1; 8]);

        // The simulation moves on; the next frame continues the private stream.
        mem.put(SEED, &[2; 8]);
        seeds.enter(&mut mem);
        assert_eq!(seed(&mem), [7; 8]);
        seeds.leave(&mut mem);
        assert_eq!(seed(&mem), [2; 8]);
    }

    #[test]
    fn a_second_guest_continues_the_private_stream() {
        let mut first = guest([1; 8]);
        let mut seeds = Seeds::default();
        seeds.enter(&mut first);
        first.put(SEED, &[7; 8]);
        seeds.leave(&mut first);

        let mut second = guest([5; 8]);
        seeds.enter(&mut second);
        assert_eq!(seed(&second), [7; 8]);
        seeds.leave(&mut second);
        assert_eq!(seed(&second), [5; 8], "the second guest's simulation seed is back");
    }

    #[test]
    fn two_features_entering_one_frame_enter_and_leave_once() {
        let mut mem = guest([3; 8]);
        let mut seeds = Seeds::default();
        seeds.enter(&mut mem); // Theater's camera
        mem.put(SEED, &[9; 8]);
        seeds.enter(&mut mem); // the render stream: already entered
        assert_eq!(seed(&mem), [9; 8], "a second enter does not save the render's seed");
        seeds.leave(&mut mem);
        seeds.leave(&mut mem); // the second leave: nothing
        assert_eq!(seed(&mem), [3; 8]);
    }

    /// The render-blind rule for the seed: a frame that draws N times leaves
    /// the simulation's seed bytes as they were, and the next frame
    /// continues the render's own stream, not the simulation's.
    #[test]
    fn a_frame_that_draws_n_times_leaves_the_seed_bytes_as_they_were() {
        let mut mem = guest([5, 4, 3, 2, 1, 0, 9, 8]);
        let mut seeds = Seeds::default();
        for n in [0u8, 1, 7, 200] {
            let before = seed(&mem);
            seeds.enter(&mut mem);
            for i in 0..n {
                let s = seed(&mem);
                mem.put(SEED, &s.map(|b| b.wrapping_mul(33).wrapping_add(i)));
            }
            seeds.leave(&mut mem);
            assert_eq!(seed(&mem), before, "after {n} draws");
            // The simulation's own draw between frames.
            mem.put(SEED, &before.map(|b| b.wrapping_add(1)));
        }
    }

    #[test]
    fn a_game_of_several_machines_keeps_the_simulations_stream() {
        let mut mem = FakeGuest::new();
        mem.put_u32(PLAYER_GLOBALS, 0);
        assert!(!networked(&mem), "no players yet");
        mem.put_u32(PLAYER_GLOBALS, 0x1000).put_u32(0x1000 + VALID_MACHINES, 0b1);
        assert!(!networked(&mem), "one machine");
        mem.put_u32(0x1000 + VALID_MACHINES, 0b11);
        assert!(networked(&mem), "a peer or a bot's phantom machine");
        assert!(networked(&FakeGuest::new()), "unreadable");
    }

    /// The players' globals at `0x1000` with a local machine id and the
    /// given valid machines' identifiers.
    fn machines(local: [u8; 6], ids: &[(u32, [u8; 6])], mask: u32) -> FakeGuest {
        let mut mem = FakeGuest::new();
        mem.put_u32(PLAYER_GLOBALS, 0x1000).put_u32(0x1000 + VALID_MACHINES, mask);
        mem.put(engine::game_seam::results::LOCAL_ID, &local);
        for (index, id) in ids {
            let at = 0x1000 + MACHINE_IDS + MACHINE_ID_BYTES * index;
            mem.map(at, MACHINE_ID_BYTES).put(at, id);
        }
        mem
    }

    fn machine_id(low: u8) -> [u8; 6] {
        [0x00, 0x0d, 0xed, 0xba, 0x53, low]
    }

    #[test]
    fn only_phantom_machines_beyond_ours_leave_the_lens_fittable() {
        let ours = machine_id(1);
        let bot = bots::phantom::machine_id(bots::phantom::PhantomHandle(7));
        assert!(bots::phantom::handle_of(bot).is_some_and(|handle| bots::phantom::machine_id(handle) == bot));
        let mut none = FakeGuest::new();
        none.put_u32(PLAYER_GLOBALS, 0);
        assert!(!other_consoles(&none), "no players yet");
        assert!(other_consoles(&FakeGuest::new()), "unreadable counts as another console");
        assert!(!other_consoles(&machines(ours, &[(0, ours)], 0b1)), "this console alone");
        assert!(!other_consoles(&machines(ours, &[(0, ours), (1, bot)], 0b11)), "this console and a bot");
        assert!(networked(&machines(ours, &[(0, ours), (1, bot)], 0b11)), "which is still a game of several machines");
        let peer = machine_id(2);
        assert!(other_consoles(&machines(ours, &[(0, ours), (1, peer)], 0b11)), "another console");
        assert!(other_consoles(&machines(ours, &[(0, ours), (1, bot), (2, peer)], 0b111)), "a bot beside another console");
    }

    #[test]
    fn an_unreadable_machine_counts_as_another_console() {
        let ours = machine_id(1);
        let bot = bots::phantom::machine_id(bots::phantom::PhantomHandle(1));
        // A machine bit with no identifier behind it.
        assert!(other_consoles(&machines(ours, &[(0, ours)], 0b101)));
        // A bit past the sixteen identifiers.
        assert!(other_consoles(&machines(ours, &[(0, ours), (1, bot)], 0b1 << 16 | 0b11)));
        // The mask or the local machine's id unreadable.
        let mut mem = machines(ours, &[(0, ours)], 0b1);
        mem.put_u32(PLAYER_GLOBALS, 0x2000);
        assert!(other_consoles(&mem));
        assert!(other_consoles(&FakeGuest::new()), "no players block at all");
    }
}
