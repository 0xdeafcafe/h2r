//! The classic cheats a game runs one tick with (docs/extensions/debug-menu/debug-menu.md).
//!
//! The cheats' owner (`game-core`'s cheats) decides them before each game tick, under its access
//! policy, and enters a [`TickScope`] for the tick's guest call; the ports that carry a cheat's
//! branch read [`active`] (or the copy a crossing takes into its game, [`crate::inputs::Inputs`])
//! while the tick runs. Outside a scope every cheat is off, so a port run by anything but a
//! cheating tick, a replay or a test behaves as retail does.
//!
//! The scope is the calling thread's, held by a guard: the tick's guest call and the native entries
//! it reaches run on the thread that polls the cheats' tick, and the guard puts the previous value
//! back when the tick ends, fails or is dropped. Nothing outlives the tick, so a map change or a
//! refused cheat leaves no flag behind.

use std::cell::Cell;

/// The classic cheats, each the switch the original debug menu's global of the same name was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Cheats {
    /// A player's biped that keeps pushing a unit with no player takes it over.
    pub bump_possession: bool,
    /// A player's biped flies on a held button pair and sinks slowly with crouch held.
    pub jetpack: bool,
    /// An actor that acknowledges an enemy player dies.
    pub medusa: bool,
    /// Damage to a unit with no player plays the damage effect on the first local player.
    pub reflexive_damage_effects: bool,
    pub super_jump: bool,
    pub valhalla: bool,
    pub chevy: bool,
    pub omnipotent: bool,
}

impl Cheats {
    /// Every cheat off: retail.
    pub const OFF: Cheats = Cheats {
        bump_possession: false,
        jetpack: false,
        medusa: false,
        reflexive_damage_effects: false,
        super_jump: false,
        valhalla: false,
        chevy: false,
        omnipotent: false,
    };

    /// Whether any cheat is on.
    pub fn any(self) -> bool {
        self != Cheats::OFF
    }
}

thread_local! {
    static TICK: Cell<Cheats> = const { Cell::new(Cheats::OFF) };
}

/// The cheats of the tick running on this thread; [`Cheats::OFF`] outside a [`TickScope`].
pub fn active() -> Cheats {
    TICK.with(Cell::get)
}

/// The cheats in force for one tick on this thread: entered before the tick's guest call, and
/// left (the previous value put back) when dropped, on success, error or cancellation alike.
#[must_use = "the cheats hold only while the scope lives"]
#[derive(Debug)]
pub struct TickScope {
    previous: Cheats,
}

impl TickScope {
    pub fn enter(cheats: Cheats) -> TickScope {
        TickScope { previous: TICK.with(|t| t.replace(cheats)) }
    }
}

impl Drop for TickScope {
    fn drop(&mut self) {
        TICK.with(|t| t.set(self.previous));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scope_holds_its_cheats_and_puts_the_previous_back() {
        assert_eq!(active(), Cheats::OFF);
        let outer = TickScope::enter(Cheats { medusa: true, ..Cheats::OFF });
        assert!(active().medusa);
        {
            let _inner = TickScope::enter(Cheats { jetpack: true, ..Cheats::OFF });
            assert_eq!(active(), Cheats { jetpack: true, ..Cheats::OFF });
        }
        assert_eq!(active(), Cheats { medusa: true, ..Cheats::OFF });
        drop(outer);
        assert_eq!(active(), Cheats::OFF);
        assert!(!active().any());
    }

    #[test]
    fn another_thread_sees_no_cheats() {
        let _scope = TickScope::enter(Cheats { omnipotent: true, ..Cheats::OFF });
        assert_eq!(std::thread::spawn(active).join().expect("joins"), Cheats::OFF);
    }

    #[test]
    fn a_tick_that_panics_leaves_no_cheats() {
        let r = std::panic::catch_unwind(|| {
            let _scope = TickScope::enter(Cheats { bump_possession: true, ..Cheats::OFF });
            assert!(active().bump_possession);
            panic!("the tick failed");
        });
        assert!(r.is_err());
        assert_eq!(active(), Cheats::OFF);
    }

    #[test]
    fn a_tick_dropped_while_it_waits_leaves_no_cheats() {
        use std::future::Future;
        use std::task::{Context, Poll, Waker};
        // A tick held across an await, as the cheats' tick holds its scope across the guest call,
        // and cancelled there.
        let mut tick = Box::pin(async {
            let _scope = TickScope::enter(Cheats { medusa: true, ..Cheats::OFF });
            std::future::pending::<()>().await;
        });
        assert_eq!(tick.as_mut().poll(&mut Context::from_waker(Waker::noop())), Poll::Pending);
        assert!(active().medusa, "the scope holds while the tick waits");
        drop(tick);
        assert_eq!(active(), Cheats::OFF);
    }

    #[test]
    fn each_cheat_alone_counts_as_any() {
        let each: [fn(&mut Cheats) -> &mut bool; 8] = [
            |c| &mut c.bump_possession,
            |c| &mut c.jetpack,
            |c| &mut c.medusa,
            |c| &mut c.reflexive_damage_effects,
            |c| &mut c.super_jump,
            |c| &mut c.valhalla,
            |c| &mut c.chevy,
            |c| &mut c.omnipotent,
        ];
        assert!(!Cheats::OFF.any());
        assert_eq!(Cheats::default(), Cheats::OFF);
        for (i, field) in each.iter().enumerate() {
            let mut c = Cheats::OFF;
            *field(&mut c) = true;
            assert!(c.any(), "field {i}");
        }
    }
}
