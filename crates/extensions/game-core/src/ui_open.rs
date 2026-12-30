//! `ui.open {screen}`: the screen of ours `screen` opened for player one,
//! so a Screen bench shows the game on the screen it edits
//! (docs/apps/studio/benches.md, "2. Screen", slice U4).
//!
//! The open is the agent's guest call `OPEN_SCREEN(mask, loader)` at the
//! next tick (`agent::sim::calls::Call::QueueGame`), the call a row that
//! opens a screen makes (`list_class::open`). It opens on the main menu's
//! stack, so it is refused in a game, and until player one is past the title
//! screen: with nobody signed in the game drops the screen and builds the
//! title again. A screen of the dialogs' window
//! (`ui_kit::dialog_tag`) opens over a screen beneath it and is refused
//! with the reason. A screen whose class is not built has no loader and is
//! refused by name. Three of the game's own that read nothing the press
//! before them left open too, by their numbers (`game:19`,
//! `ui_kit::data::game_links::SCREENS`). Edits to the screen's doc are
//! `ui.reload`; a screen already open keeps what it drew.

use agent::sim::calls::{self, Arg, Call, GameStep};
use agent::{Access, Agent, GameCtx};
use agent_proto::{RpcError, code, method};
use guest_layout::points;
use serde_json::{Value, json};

use crate::skulls;
use crate::ui_kit::data::game_links::SCREENS;

/// Ticks `ui.open` waits for the guest call (one tick makes it).
const CALL_TICKS: u64 = 30;

/// Player one's bit in the open's player mask.
const PLAYER_ONE: u32 = 1;

fn unavailable(msg: impl Into<String>) -> RpcError {
    RpcError::new(code::UNAVAILABLE, msg)
}

/// Whether player one is signed in.
fn player_there(m: &dyn guest_layout::GuestMemory) -> bool {
    m.u32(skulls::SLOTS).is_ok_and(|flags| flags & skulls::SLOT_SIGNED_IN != 0)
}

/// Reads `{screen}`.
fn screen_of(params: &Value) -> Result<&str, RpcError> {
    let invalid = |why: String| RpcError::new(code::INVALID_PARAMS, why);
    let Some(obj) = params.as_object() else {
        return Err(invalid("ui.open wants {screen: \"<name>\"}".into()));
    };
    if let Some(k) = obj.keys().find(|k| k.as_str() != "screen") {
        return Err(invalid(format!("ui.open takes screen only, not {k:?}")));
    }
    obj.get("screen")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| invalid("screen: wants the screen's name".into()))
}

/// The loader of `screen`: ours once its class is built, or one of the
/// game's that opens without the press before it.
fn loader_of(screen: &str) -> Option<u32> {
    let game = SCREENS.iter().find(|(name, _)| *name == screen).map(|&(_, loader)| loader);
    game.or_else(|| crate::list_class::loader_of(screen))
}

/// Where the game is, for what can open in it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum At {
    /// At the title screen, with nobody signed in.
    Title,
    Menu,
    Game,
}

/// The guest calls that open `screen`, given its `loader` (`None`: no class
/// built), whether it is a dialog, and where the game is.
pub fn steps(screen: &str, loader: Option<u32>, dialog: bool, at: At) -> Result<Vec<GameStep>, RpcError> {
    let Some(loader) = loader else {
        let why = if screen.starts_with("game:") {
            let open: Vec<&str> = SCREENS.iter().map(|(name, _)| *name).collect();
            format!("{screen} is set up by the press that opens it: of the game's own, {} open", open.join(", "))
        } else {
            format!("{screen} is not a screen of ours, or its class is not built")
        };
        return Err(RpcError::new(code::INVALID_PARAMS, why));
    };
    if at == At::Game {
        return Err(unavailable("a game is running: ui.open opens on the main menu's stack"));
    }
    if dialog {
        return Err(unavailable(format!("{screen} is a dialog: it opens over the screen beneath it")));
    }
    if at == At::Title {
        return Err(unavailable("the game is at its title screen: press Start there and pick a player first"));
    }
    Ok(vec![GameStep::Call {
        target: points::OPEN_SCREEN.base,
        args: vec![Arg::Value(PLAYER_ONE), Arg::Value(loader)],
        eax: None,
        esi: None,
        report: None,
    }])
}

/// Registers `ui.open` on `agent`. `calls` is the agent's guest-call queue;
/// without it the method answers unavailable.
pub fn install(agent: &Agent, calls: Option<calls::Shared>) {
    agent.add_game_method(method::UI_OPEN, Access::Act, move |params, ctx| {
        let screen = screen_of(&params)?.to_owned();
        let loader = loader_of(&screen);
        let dialog = loader.is_some_and(|l| crate::ui_kit::dialog_tag::by_loader(l).is_some());
        let mut at = At::Menu;
        let read = ctx.reader.with_guest(&mut |g| {
            at = match crate::list_class::ingame(&*g) {
                Ok(true) => At::Game,
                _ if player_there(&*g) => At::Menu,
                _ => At::Title,
            };
        });
        if !read {
            return Err(unavailable("guest memory unavailable"));
        }
        let steps = steps(&screen, loader, dialog, at)?;
        let q = calls.clone().ok_or_else(|| {
            unavailable("the game's own functions aren't reachable here: the agent-calls feature isn't installed")
        })?;
        let ticket = calls::submit(&q, Call::QueueGame { steps }).map_err(unavailable)?;
        ctx.defer(
            CALL_TICKS,
            Box::new(move |_: &mut GameCtx<'_>| {
                let out = ticket.outcome()?;
                Some(out.map(|_| json!({"screen": screen, "loader": loader, "queued": true})))
            }),
        );
        Ok(Value::Null)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_with_a_class_opens_by_one_guest_call_for_player_one() {
        let s = steps("video", Some(0xa0f0_5000), false, At::Menu).unwrap();
        assert_eq!(
            s,
            vec![GameStep::Call {
                target: points::OPEN_SCREEN.base,
                args: vec![Arg::Value(1), Arg::Value(0xa0f0_5000)],
                eax: None,
                esi: None,
                report: None,
            }]
        );
    }

    #[test]
    fn a_screen_that_cannot_open_is_refused_with_the_reason() {
        assert_eq!(steps("x", None, false, At::Menu).unwrap_err().code, code::INVALID_PARAMS);
        let e = steps("game:30", loader_of("game:30"), false, At::Menu).unwrap_err();
        assert!(e.message.contains("game:19, game:193, game:60"), "{}", e.message);
        assert!(steps("game:19", loader_of("game:19"), false, At::Menu).is_ok());
        let e = steps("x", Some(1), false, At::Game).unwrap_err();
        assert_eq!(e.code, code::UNAVAILABLE);
        assert!(e.message.contains("game is running"));
        let e = steps("x", Some(1), true, At::Menu).unwrap_err();
        assert!(e.message.contains("dialog"));
        let e = steps("x", Some(1), false, At::Title).unwrap_err();
        assert_eq!(e.code, code::UNAVAILABLE);
        assert!(e.message.contains("press Start"));
    }

    #[test]
    fn the_params_are_checked_by_name() {
        assert_eq!(screen_of(&json!({"screen": "video"})).unwrap(), "video");
        for p in [json!(null), json!({}), json!({"screen": ""}), json!({"screen": 3}), json!({"screen": "a", "x": 1})] {
            assert_eq!(screen_of(&p).unwrap_err().code, code::INVALID_PARAMS, "{p}");
        }
    }
}
