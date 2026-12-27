//! What Studio has the simulation do with no picture
//! (docs/apps/studio/playtest.md, "What runs with no picture"): the call
//! that starts each, or what this build lacks for it. `play::need` says
//! what needs a picture too.
//!
//! What is lacking of the game itself is the port session's side of
//! docs/engine/sim-bridge/sim-render-split.md. A kind whose seam lands
//! gets its call here and loses its [`Lack`].

use serde_json::{Value, json};
use studio_proto::method as m;

/// Why this build cannot do a kind of work yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lack {
    /// A campaign level comes up only with its whole game around it.
    LightStart,
    /// No picture's worth of state is made on demand, and none is counted.
    Snapshots,
    /// The pace is chosen when a match starts.
    Pace,
    /// The game can, and Studio sets none up away from the World.
    Setup,
}

impl Lack {
    pub const fn says(self) -> &'static str {
        match self {
            Self::LightStart => "This build can't do that yet: a campaign level starts only with its picture. Play it in the World",
            Self::Snapshots => "This build can't do that yet: a match still being played hands no picture out. Watch it once it has ended",
            Self::Pace => "This build can't do that yet: a match keeps the pace it started with, as fast as the machine lets it",
            Self::Setup => "This build can't do that yet: Studio sets it up only in the World, where the game draws too",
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

pub const ALL: [Work; 12] = [
    done("matches", "Matches of bots on the open level", m::PLAYTEST_RUN, r#"{"preset":"standard"}"#),
    done("walk", "Whether the level starts and its bots can walk it", m::PLAYTEST_RUN, r#"{"preset":"probe","seeds":1,"minutes":1}"#),
    done("script", "Matches of a rules script", m::PLAYTEST_RUN, r#"{"script":"open"}"#),
    done("scenarios", "A rules script's own scenarios", m::RULES_SCENARIOS_RUN, "{}"),
    done("superbounce", "Bots practising the level's superbounces", m::PLAYTEST_RUN, r#"{"game_types":["superbounce"]}"#),
    done("clankers", "Training a clanker", m::TRAIN_START, "{}"),
    lacks("campaign", "A campaign level", Lack::LightStart),
    lacks("squads", "An encounter's squads against each other", Lack::Setup),
    lacks("damage", "Shots at an object, and what they do to it", Lack::Setup),
    lacks("physics", "A vehicle or an object let go", Lack::Setup),
    lacks("snapshot", "A picture of a match still being played", Lack::Snapshots),
    lacks("pace", "Another pace for a match being played", Lack::Pace),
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
