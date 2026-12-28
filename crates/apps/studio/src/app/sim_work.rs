//! What Studio has the simulation do with no picture
//! (docs/apps/studio/playtest.md, "What runs with no picture"): the call
//! that starts each, or what this build lacks for it. `play::need` says
//! what needs a picture too.
//!
//! What the game itself gives for it is the port session's side of
//! docs/engine/sim-bridge/sim-render-split.md. An `h2` or a game without
//! that is found out when it is asked (`play::apart`), and refused in the
//! words of [`Lack`].

use serde_json::{Value, json};
use studio_proto::method as m;

/// Why this build cannot do a kind of work yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lack {
    /// `h2 serve` has no `--campaign-light`.
    LightStart,
    /// The game has no `live.snapshot`.
    Snapshots,
    /// The game has no `match.pace`.
    Pace,
    /// The matches of a run open no socket to be asked over.
    Matches,
    /// The game has not the call that would set it up.
    Setup,
    /// A look says where things are, not what happened.
    Events,
}

impl Lack {
    pub const fn says(self) -> &'static str {
        match self {
            Self::LightStart => "This build can't do that yet: a campaign level starts only with its picture. Play it in the World",
            Self::Snapshots => "This build can't do that yet: the game does not say where everything is at one moment",
            Self::Pace => "This build can't do that yet: the game keeps the pace it started with",
            Self::Matches => "This build can't do that yet: a match can't be asked anything while it is played",
            Self::Setup => "This build can't do that yet: the game that runs has no call for it",
            Self::Events => "This build can't do that yet: a look has no shots, effects or sounds",
        }
    }
}

/// One kind of work.
#[derive(Clone, Copy, Debug)]
pub struct Work {
    pub id: &'static str,
    pub name: &'static str,
    /// The call that starts it, with its parameters.
    pub by: Result<(&'static str, &'static str), Lack>,
}

const fn done(id: &'static str, name: &'static str, method: &'static str, params: &'static str) -> Work {
    Work { id, name, by: Ok((method, params)) }
}

const fn lacks(id: &'static str, name: &'static str, lack: Lack) -> Work {
    Work { id, name, by: Err(lack) }
}

pub const ALL: [Work; 15] = [
    done("matches", "Matches of bots on the open level", m::PLAYTEST_RUN, r#"{"preset":"standard"}"#),
    done("walk", "Whether the level starts and its bots can walk it", m::PLAYTEST_RUN, r#"{"preset":"probe","seeds":1,"minutes":1}"#),
    done("script", "Matches of a rules script", m::PLAYTEST_RUN, r#"{"script":"open"}"#),
    done("scenarios", "A rules script's own scenarios", m::RULES_SCENARIOS_RUN, "{}"),
    done("superbounce", "Bots practising the level's superbounces", m::PLAYTEST_RUN, r#"{"game_types":["superbounce"]}"#),
    done("clankers", "Training a clanker", m::TRAIN_START, "{}"),
    done("campaign", "A campaign level", m::PLAYTEST_LEVEL, r#"{"action":"start"}"#),
    done("snapshot", "Where everything is in that level at one tick", m::PLAYTEST_LEVEL, r#"{"action":"look"}"#),
    done("pace", "Another pace for that level while it runs", m::PLAYTEST_LEVEL, r#"{"action":"pace","pace":"x4"}"#),
    done("squads", "Squads of that level against each other", m::PLAYTEST_LEVEL, r#"{"action":"place","squad":"0","count":4,"at":[0,0,0]}"#),
    done("damage", "A shot at a character or a vehicle of it, and what that does", m::PLAYTEST_LEVEL, r#"{"action":"shoot","projectile":"proj:weapons/assault rifle/bullet","target":0,"from":[0,0,1],"to":[1,0,1]}"#),
    done("physics", "A vehicle or an object let go in it", m::PLAYTEST_LEVEL, r#"{"action":"drop","tag":"vehi:objects/vehicles/warthog/warthog","at":[0,0,5]}"#),
    done("match_now", "A look at a match while it is played", m::PLAYTEST_WATCH, r#"{"match":"slayer-s1"}"#),
    done("match_pace", "Another pace for a match while it is played", m::PLAYTEST_WATCH, r#"{"pace":"x4"}"#),
    lacks("events", "The shots, effects and sounds of a moment", Lack::Events),
];

/// As `playtest.kinds` gives it.
pub fn json() -> Value {
    ALL.iter()
        .map(|w| {
            let (method, params) = w.by.ok().unzip();
            let params: Option<Value> = params.and_then(|p| serde_json::from_str(p).ok());
            json!({"id": w.id, "name": w.name, "method": method, "params": params, "lacks": w.by.err().map(Lack::says)})
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_has_the_call_that_starts_it_or_says_what_is_lacking() {
        let all = json();
        for (w, said) in ALL.iter().zip(all.as_array().unwrap()) {
            assert_eq!(ALL.iter().filter(|o| o.id == w.id).count(), 1, "{}", w.id);
            assert_eq!(said["method"].is_string(), said["lacks"].is_null(), "{said}");
            assert_eq!(said["params"].is_object(), said["method"].is_string(), "{said}");
            if let Err(lack) = w.by {
                assert!(lack.says().starts_with("This build can't do that yet: "), "{}", w.id);
            }
        }
    }
}
