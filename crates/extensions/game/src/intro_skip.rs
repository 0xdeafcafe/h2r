//! The intro movie plays over the loading screen and skips only once the
//! load shows 100% (docs/audio/bink-hle.md, "Intro skip").
//!
//! The game starts the Bungie intro (`d:\bink\intro_60.bik`) from its
//! loading loop `0x163890` (start flags `0x3c6`) and from the boot intro
//! `0x12bf90` (`0x1c6`), both skippable by button, and the movie's overlay
//! draws over the loading frames while the load runs underneath. Retail
//! lets any button end it at once. This feature answers the wrapper's
//! skip-button poll ([`MOVIE_SKIP_POLL`]) "no button" for those two starts
//! until the loading screen's share through the load
//! (`render_bridge::native_hud::loading::share`, the value behind
//! "LOADING nn%") reaches 1. From then on the poll is the game's own, so
//! A, Start, Esc or a click (whatever the game's pad reads) skips as
//! before, and the movie's end moves on as before. `H2_FEATURES=-intro-skip`
//! leaves the game's poll alone (skip at any time).

use guest_layout::entry::{Cx, EntryFuture, EntryResult, GuestCall, Ret};
use guest_layout::points::MOVIE_SKIP_POLL;
use hooks::{BuildError, Builder, Flow, Manifest};

pub const FEATURE: &str = "intro-skip";

pub const GUEST_CALLS: &[u32] = &[MOVIE_SKIP_POLL.base];

/// The wrapper's start flags (`0x4e9190`), and a movie's id by them: the
/// boot intro and the loading loop's intro.
const FLAGS: u32 = 0x004e_9190;
const WRAPPER_ACTIVE: u32 = 0x004e_9188;
const INTRO_FLAGS: [u32; 2] = [0x1c6, 0x3c6];

/// Where the movie is, by what the loading screen reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The intro is up and the load is short of 100%: no skip.
    Playing,
    /// The intro is up and the load is at 100%: a button skips it.
    Skippable,
    /// No intro is up (not started, ended or skipped).
    Done,
}

/// The phase for the wrapper's state: whether it is initialised, the start
/// flags of the movie it holds (0 for none) and the load's share.
pub fn phase(active: bool, flags: u32, share: f32) -> Phase {
    if !active || !INTRO_FLAGS.contains(&flags) {
        Phase::Done
    } else if share >= 1.0 {
        Phase::Skippable
    } else {
        Phase::Playing
    }
}

/// What the skip poll reports: the game's answer (`button`), except while
/// the intro is up and the load is not at 100%.
pub fn poll(phase: Phase, button: bool) -> bool {
    match phase {
        Phase::Playing => false,
        Phase::Skippable | Phase::Done => button,
    }
}

/// The body of the poll: the game's own poll, called only when a button
/// may skip.
pub async fn gated(cx: Cx, share: impl Fn(&dyn guest_layout::memory::GuestMemory) -> f32) -> EntryResult {
    let (active, flags, share) = cx.read(|m| {
        Ok::<_, guest_layout::memory::MemFault>((
            m.u8(WRAPPER_ACTIVE)? != 0,
            m.u32(FLAGS)?,
            share(m),
        ))
    })?;
    if phase(active, flags, share) == Phase::Playing {
        return Ok(Ret::new(0, 0));
    }
    let eax = cx.call(GuestCall::new(MOVIE_SKIP_POLL.base)).await?.eax;
    Ok(Ret::new(eax & 0xff, 0))
}

fn loading_share(m: &dyn guest_layout::memory::GuestMemory) -> f32 {
    render_bridge::native_hud::loading::share(m).unwrap_or(0.0)
}

pub struct IntroSkip;

impl hooks::Feature for IntroSkip {
    fn manifest(&self) -> Manifest {
        Manifest::new(
            FEATURE,
            "The intro movie skips only once the load shows 100%",
        )
        .doc("docs/audio/bink-hle.md")
    }
    fn build(&self, b: &mut Builder) -> Result<(), BuildError> {
        b.calls_guest_slice(GUEST_CALLS);
        b.raw().before(&MOVIE_SKIP_POLL, "skip only at 100%", |c| {
            // The poll's own call (from the body below) returns to the
            // body, not to the wrapper: let it run the game's poll.
            let mem = c.ctx.runtime().memory();
            let ret = mem.u32(c.cpu.esp)?;
            drop(mem);
            if is_own_call(ret) {
                return Ok(Flow::Continue);
            }
            c.answer_async(move |cx| -> EntryFuture { Box::pin(gated(cx, loading_share)) })
        });
        // No state of its own: the movie and the load are guest memory.
        b.snapshot(hooks::SnapshotPolicy::Stateless);
        Ok(())
    }
}

/// The poll's callers are the wrapper's service `0x155f80` and its
/// neighbours, all in `0x155f00..0x156100`. A call from anywhere else (the
/// body's own, returning to host code) runs the game's poll.
fn is_own_call(ret: u32) -> bool {
    !(0x0015_5f00..0x0015_6100).contains(&ret)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::entry::{EntryError, Regs, testing};
    use guest_layout::testing::FakeGuest;

    #[test]
    fn the_intro_is_playing_until_the_load_is_at_100() {
        for share in [0.0, 0.5, 0.999] {
            assert_eq!(phase(true, 0x3c6, share), Phase::Playing);
            assert_eq!(phase(true, 0x1c6, share), Phase::Playing);
        }
        assert_eq!(phase(true, 0x3c6, 1.0), Phase::Skippable);
        assert_eq!(phase(true, 0x1c6, 1.0), Phase::Skippable);
    }

    #[test]
    fn other_movies_and_no_movie_are_never_held() {
        // Attract (0xe) and credits (0x40c), wherever the load is.
        assert_eq!(phase(true, 0xe, 0.0), Phase::Done);
        assert_eq!(phase(true, 0x40c, 0.0), Phase::Done);
        // The wrapper not initialised, or its flags cleared by the stop.
        assert_eq!(phase(false, 0x3c6, 0.0), Phase::Done);
        assert_eq!(phase(true, 0, 0.0), Phase::Done);
    }

    #[test]
    fn input_counts_only_when_skippable_or_not_the_intro() {
        assert!(!poll(Phase::Playing, true));
        assert!(!poll(Phase::Playing, false));
        assert!(poll(Phase::Skippable, true));
        assert!(!poll(Phase::Skippable, false));
        assert!(poll(Phase::Done, true));
    }

    fn guest(flags: u32) -> FakeGuest {
        let mut g = FakeGuest::new();
        g.put_u8(WRAPPER_ACTIVE, 1).put_u32(FLAGS, flags);
        g
    }

    fn run_gated(flags: u32, share: f32, button: u32) -> (Result<Ret, EntryError>, Vec<GuestCall>) {
        let run = testing::run(
            &move |cx| -> EntryFuture { Box::pin(gated(cx, move |_| share)) },
            guest(flags),
            Regs::default(),
            move |_, _| Regs { eax: button, ..Default::default() },
        );
        (run.result, run.calls)
    }

    #[test]
    fn a_held_intro_never_asks_the_pad() {
        let (out, calls) = run_gated(0x3c6, 0.4, 1);
        assert_eq!(out, Ok(Ret::new(0, 0)));
        assert!(calls.is_empty(), "the pad is not read");
    }

    #[test]
    fn at_100_the_game_reads_its_own_pad() {
        let (out, calls) = run_gated(0x3c6, 1.0, 1);
        assert_eq!(out, Ok(Ret::new(1, 0)));
        assert_eq!(calls, [GuestCall::new(MOVIE_SKIP_POLL.base)]);
        let (out, _) = run_gated(0x3c6, 1.0, 0);
        assert_eq!(out, Ok(Ret::new(0, 0)), "no button, no skip");
    }

    #[test]
    fn the_attract_movie_keeps_the_games_poll() {
        let (out, calls) = run_gated(0xe, 0.0, 1);
        assert_eq!(out, Ok(Ret::new(1, 0)));
        assert_eq!(calls.len(), 1);
    }

    #[test]
    fn the_feature_hooks_the_poll_and_switches_off() {
        let mut r = hooks::Registry::new(hooks::Switches::defaults());
        r.add(&IntroSkip).unwrap();
        let plan = r.build(&hooks::Base).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(plan.text().contains("MOVIE_SKIP_POLL"), "{}", plan.text());
        let mut r = hooks::Registry::new(hooks::Switches::parse("-intro-skip").unwrap());
        r.add(&IntroSkip).unwrap();
        let plan = r.build(&hooks::Base).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(!plan.text().contains("MOVIE_SKIP_POLL"), "{}", plan.text());
    }
}
