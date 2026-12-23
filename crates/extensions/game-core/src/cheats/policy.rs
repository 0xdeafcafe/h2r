//! Who may cheat, and which cheats a session allows.
//!
//! 1. Not on Xbox Live (offline, split screen, System Link): allowed,
//!    subject to 3.
//! 2. On Live (a local player signed in to our Live service, which every
//!    Live session needs): only when every signed-in Live gamertag is on
//!    [`LIVE_ALLOWED`] (case-insensitive, trimmed).
//! 3. Whoever you are, refused where a cheat would break the run:
//!    - a lockstep run (`H2_LOCKSTEP`, input record or replay) compares
//!      deterministic runs: every cheat;
//!    - a synchronous co-op session (simulation world modes 2 and 3): every
//!      machine runs the same simulation, so only this one would change
//!      and the players would desync: every cheat that changes the
//!      simulation ([`Reach::Simulation`], [`Reach::Clock`]);
//!    - a networked (distributed) game's guest (world mode 5): the host's
//!      simulation decides; ours would be overruled: the same;
//!    - a networked game's host (world mode 4): the host's simulation is the
//!      game, so [`Reach::Simulation`] cheats work there (on the host's
//!      own players); [`Reach::Clock`] (game speed) does not, since the
//!      guests' clocks would not follow.
//!
//!    The modes are the simulation world's (`[0x4cf77c]+8`), not the game's:
//!    its 4 is the distributed server and its 5 the client (the setup's jump
//!    table at `0x68da8`; 2 and 3 are the synchronous pair in both).
//!
//!    [`Reach::Command`] cheats (a one-shot that makes, gives or moves
//!    objects on this machine) are refused wherever [`Reach::Simulation`]
//!    ones are, and also on a networked game's host (world mode 4): nothing
//!    here replicates what they do to the guests, so the guests' simulations
//!    would not follow the host's.
//!
//!    [`Reach::Local`] cheats (what this machine draws) are refused only
//!    by 1, 2 and lockstep.

/// The Live gamertags allowed to cheat on Live.
pub const LIVE_ALLOWED: &[&str] = &["afr"];

/// What a cheat changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The simulation: units, weapons, damage.
    Simulation,
    /// Game time itself.
    Clock,
    /// A one-shot that makes, gives or moves objects on this machine, which
    /// nothing here replicates to a networked game's guests.
    Command,
    /// Only what this machine draws.
    Local,
}

impl Reach {
    /// The reach as `cheat.list` names it.
    pub fn name(self) -> &'static str {
        match self {
            Reach::Simulation => "simulation",
            Reach::Clock => "clock",
            Reach::Command => "command",
            Reach::Local => "local",
        }
    }
}

/// Live as the cheats see it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Live {
    /// Not signed in to Live (or no Live at all).
    #[default]
    Off,
    /// Signed in: each local Live user's gamertag, empty when unknown.
    SignedIn(Vec<String>),
}

/// Whether `tag` is on [`LIVE_ALLOWED`].
pub fn allowed_on_live(tag: &str) -> bool {
    let t = tag.trim();
    !t.is_empty() && LIVE_ALLOWED.iter().any(|a| a.eq_ignore_ascii_case(t))
}

/// What the session is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    /// The simulation's mode (`coop_probe::read_sim`), when readable.
    pub sim_mode: Option<u32>,
    pub lockstep: bool,
    pub live: Live,
}

/// Why cheats are refused, by reach.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refusals {
    /// Every cheat.
    pub all: Option<String>,
    pub simulation: Option<String>,
    pub clock: Option<String>,
    pub command: Option<String>,
}

impl Refusals {
    /// Every cheat refused for `why`.
    pub fn every(why: impl Into<String>) -> Self {
        let why = why.into();
        Refusals {
            all: Some(why.clone()),
            simulation: Some(why.clone()),
            clock: Some(why.clone()),
            command: Some(why),
        }
    }

    /// Why a cheat of `reach` is refused, if it is.
    pub fn of(&self, reach: Reach) -> Option<&str> {
        match reach {
            Reach::Local => self.all.as_deref(),
            Reach::Simulation => self.simulation.as_deref(),
            Reach::Clock => self.clock.as_deref(),
            Reach::Command => self.command.as_deref(),
        }
    }

    /// None refused.
    pub fn none(&self) -> bool {
        self.all.is_none()
            && self.simulation.is_none()
            && self.clock.is_none()
            && self.command.is_none()
    }
}

pub const LOCKSTEP: &str =
    "a lockstep run (H2_LOCKSTEP or input record/replay) compares deterministic runs";
pub const CO_OP: &str =
    "a co-op session: only this machine would cheat, and the players would desync";
pub const HOST_COMMAND: &str =
    "a networked game: nothing here replicates this command to the guests";
pub const GUEST: &str = "a guest in a networked game: the host's simulation decides";
pub const HOST_CLOCK: &str =
    "a networked game: the guests' clocks would not follow the host's speed";

/// What `s` refuses.
pub fn refusals(s: &Session) -> Refusals {
    if s.lockstep {
        return Refusals::every(LOCKSTEP);
    }
    if let Live::SignedIn(tags) = &s.live
        && (tags.is_empty() || !tags.iter().all(|t| allowed_on_live(t)))
    {
        return Refusals::every(format!(
            "cheats are off on Xbox Live (only for {})",
            LIVE_ALLOWED.join(", ")
        ));
    }
    match s.sim_mode {
        Some(2 | 3) => Refusals {
            all: None,
            simulation: Some(CO_OP.into()),
            clock: Some(CO_OP.into()),
            command: Some(CO_OP.into()),
        },
        Some(5) => Refusals {
            all: None,
            simulation: Some(GUEST.into()),
            clock: Some(GUEST.into()),
            command: Some(GUEST.into()),
        },
        Some(4) => Refusals {
            all: None,
            simulation: None,
            clock: Some(HOST_CLOCK.into()),
            command: Some(HOST_COMMAND.into()),
        },
        _ => Refusals::default(),
    }
}

/// Live's state from the Live client: the signed-in users' xuids (0 for
/// none) and the gamertag of a xuid, when this machine's accounts know it.
pub fn live_from(users: &[u64], gamertag: impl Fn(u64) -> Option<String>) -> Live {
    let signed: Vec<u64> = users.iter().copied().filter(|x| *x != 0).collect();
    if signed.is_empty() {
        return Live::Off;
    }
    Live::SignedIn(
        signed
            .into_iter()
            .map(|x| gamertag(x).unwrap_or_default())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(tags: &[&str]) -> Session {
        Session {
            sim_mode: Some(1),
            lockstep: false,
            live: Live::SignedIn(tags.iter().map(|t| t.to_string()).collect()),
        }
    }

    #[test]
    fn offline_allows_everything() {
        for mode in [None, Some(0), Some(1)] {
            let s = Session {
                sim_mode: mode,
                ..Session::default()
            };
            assert!(refusals(&s).none(), "{mode:?}");
        }
    }

    #[test]
    fn live_allows_only_the_listed_gamertags() {
        let oks: [&[&str]; 4] = [&["afr"], &["AFR"], &[" Afr "], &["afr", "aFr"]];
        for ok in oks {
            assert!(refusals(&live(ok)).none(), "{ok:?}");
        }
        let nos: [&[&str]; 6] = [
            &["Chief"][..],
            &["afr", "Chief"],
            &[""],
            &[],
            &["afr2"],
            &["a fr"],
        ];
        for no in nos {
            let r = refusals(&live(no));
            assert!(
                r.all
                    .as_deref()
                    .is_some_and(|w| w.starts_with("cheats are off on Xbox Live")),
                "{no:?}: {r:?}"
            );
            for reach in [Reach::Local, Reach::Simulation, Reach::Clock] {
                assert!(r.of(reach).is_some());
            }
        }
    }

    #[test]
    fn live_state_comes_from_the_signed_in_users() {
        let tag = |x: u64| (x == 7).then(|| "afr".to_string());
        assert_eq!(live_from(&[0, 0, 0, 0], tag), Live::Off);
        assert_eq!(
            live_from(&[7, 0, 0, 0], tag),
            Live::SignedIn(vec!["afr".into()])
        );
        // A user this machine has no account for: unknown, so refused.
        let s = Session {
            live: live_from(&[7, 9, 0, 0], tag),
            ..Session::default()
        };
        assert_eq!(s.live, Live::SignedIn(vec!["afr".into(), String::new()]));
        assert!(refusals(&s).all.is_some());
    }

    #[test]
    fn lockstep_refuses_even_afr() {
        let mut s = live(&["afr"]);
        s.lockstep = true;
        assert_eq!(refusals(&s), Refusals::every(LOCKSTEP));
        s.live = Live::Off;
        assert_eq!(refusals(&s), Refusals::every(LOCKSTEP));
    }

    #[test]
    fn co_op_and_guests_refuse_the_simulation_but_not_what_is_drawn() {
        for (mode, why) in [(2, CO_OP), (3, CO_OP), (5, GUEST)] {
            for l in [Live::Off, Live::SignedIn(vec!["afr".into()])] {
                let r = refusals(&Session {
                    sim_mode: Some(mode),
                    lockstep: false,
                    live: l,
                });
                assert_eq!(r.of(Reach::Simulation), Some(why), "{mode}");
                assert_eq!(r.of(Reach::Clock), Some(why), "{mode}");
                assert_eq!(r.of(Reach::Local), None, "{mode}");
            }
        }
    }

    #[test]
    fn a_command_is_refused_wherever_a_simulation_cheat_is() {
        for mode in [None, Some(0), Some(1), Some(2), Some(3), Some(4), Some(5)] {
            let r = refusals(&Session { sim_mode: mode, ..Session::default() });
            if r.of(Reach::Simulation).is_some() {
                assert!(r.of(Reach::Command).is_some(), "{mode:?}");
            }
        }
        assert!(refusals(&live(&["Chief"])).of(Reach::Command).is_some());
        let off = refusals(&Session { sim_mode: Some(1), ..Session::default() });
        assert_eq!(off.of(Reach::Command), None);
        assert!(Refusals::every("x").of(Reach::Command).is_some());
    }

    #[test]
    fn a_networked_host_keeps_the_simulation_cheats_not_the_clock() {
        for l in [Live::Off, Live::SignedIn(vec!["afr".into()])] {
            let r = refusals(&Session {
                sim_mode: Some(4),
                lockstep: false,
                live: l,
            });
            assert_eq!(r.of(Reach::Simulation), None);
            assert_eq!(r.of(Reach::Local), None);
            assert_eq!(r.of(Reach::Clock), Some(HOST_CLOCK));
            // A command's effect is not replicated to the guests.
            assert_eq!(r.of(Reach::Command), Some(HOST_COMMAND));
        }
        // Not afr on Live: refused as a host too.
        let mut s = live(&["Chief"]);
        s.sim_mode = Some(4);
        assert!(refusals(&s).of(Reach::Simulation).is_some());
    }
}
