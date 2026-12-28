//! `hs.swap`: a changed level script put into the running level without
//! loading it (docs/extensions/agent/agent-api-input.md, "`hs.swap`";
//! docs/formats/hs/script-swap.md).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The method's name.
pub const SWAP: &str = "hs.swap";

/// What becomes of a thread that is inside a changed script.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwapThreads {
    /// It starts the new text from its top.
    #[default]
    StartAgain,
    /// It finishes the old text, and the new one runs from the next time.
    Finish,
}

/// What a name of the level is worth to a script: an object, a volume, a
/// squad and the like, as the editor's level has it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Named {
    /// The script type it was asked as (`object_name`, `trigger_volume`).
    #[serde(rename = "type")]
    pub ty: String,
    pub name: String,
    pub value: u32,
}

/// `hs.swap`'s params.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwapParams {
    /// The scripts and globals, as source: the changed ones, or every one.
    pub source: String,
    #[serde(default)]
    pub threads: SwapThreads,
    /// Start a changed script that had run to its end once more.
    #[serde(default)]
    pub run_finished: bool,
    /// Say what it would do, and change nothing.
    #[serde(default)]
    pub check: bool,
    /// Names the level's own scripts do not use yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub names: Vec<Named>,
    /// Builtins' names by index, for those the level's scripts do not call.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub builtins: BTreeMap<u16, String>,
    /// The map epoch the caller knows (`edit.map`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epoch: Option<u64>,
    /// The peer count, to change the scripts of a game with guests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confirm_peers: Option<u64>,
}

/// How a changed script stands after the swap.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stands {
    /// Nothing runs it now: it is called, or something starts it.
    WhenCalled,
    /// It runs the new text from its top.
    StartsAgain,
    /// It is still inside the old text.
    Finishing,
    /// It sleeps until something wakes it.
    Asleep,
    /// It had run to its end, and does not run again.
    Finished,
    /// The level did not have it: it starts now.
    Starts,
}

/// One script the swap changed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Swapped {
    pub name: String,
    pub added: bool,
    pub stands: Stands,
    /// Other scripts that are inside a call of its old text, which they
    /// finish.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inside: Vec<String>,
}

/// `hs.swap`'s result.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SwapResult {
    /// False for a check, and when the level has every definition already.
    pub applied: bool,
    pub tick: u64,
    pub scripts: Vec<Swapped>,
    /// Globals whose first value changed; the running ones keep theirs.
    #[serde(default)]
    pub globals: Vec<String>,
    /// Definitions that were as the level has them.
    #[serde(default)]
    pub unchanged: Vec<String>,
    /// Node slots the new text took, and those left.
    pub nodes: usize,
    pub free_nodes: usize,
    /// Tables that outgrew their place and moved to the edit arena.
    #[serde(default)]
    pub moved: Vec<String>,
}

impl SwapResult {
    /// One line a person reads: what it did.
    pub fn line(&self) -> String {
        if self.scripts.is_empty() && self.globals.is_empty() {
            return "The running level has these scripts already".to_owned();
        }
        let mut said: Vec<String> = Vec::new();
        for (stands, words) in [
            (Stands::StartsAgain, "started again"),
            (Stands::Starts, "started"),
            (Stands::Finishing, "finishes its old text first"),
            (Stands::Asleep, "waits to be woken"),
            (Stands::Finished, "had already run, and runs its new text when the level loads again"),
            (Stands::WhenCalled, "runs its new text from the next call"),
        ] {
            let names: Vec<&str> = self.scripts.iter().filter(|s| s.stands == stands).map(|s| s.name.as_str()).collect();
            if !names.is_empty() {
                said.push(format!("{} {words}", names.join(", ")));
            }
        }
        if !self.globals.is_empty() {
            said.push(format!("{} keeps the value it has", self.globals.join(", ")));
        }
        format!("Swapped in place at tick {}: {}", self.tick, said.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn params_need_only_the_source_and_refuse_a_misspelt_one() {
        let p: SwapParams = serde_json::from_value(json!({"source": "(script static void a (begin))"})).unwrap();
        assert_eq!((p.threads, p.run_finished, p.check), (SwapThreads::StartAgain, false, false));
        let p: SwapParams = serde_json::from_value(json!({"source": "", "threads": "finish", "builtins": {"7": "say"}})).unwrap();
        assert_eq!((p.threads, p.builtins[&7].as_str()), (SwapThreads::Finish, "say"));
        assert!(serde_json::from_value::<SwapParams>(json!({"source": "", "thread": "finish"})).is_err());
    }

    #[test]
    fn the_line_says_what_became_of_each_script() {
        let script = |name: &str, stands| Swapped { name: name.into(), added: false, stands, inside: vec![] };
        let r = SwapResult {
            applied: true,
            tick: 90,
            scripts: vec![script("intro", Stands::StartsAgain), script("alarm", Stands::Asleep), script("outro", Stands::StartsAgain)],
            globals: vec!["wave".into()],
            ..SwapResult::default()
        };
        assert_eq!(r.line(), "Swapped in place at tick 90: intro, outro started again; alarm waits to be woken; wave keeps the value it has");
        assert_eq!(SwapResult::default().line(), "The running level has these scripts already");
    }
}
