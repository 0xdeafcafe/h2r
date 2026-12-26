//! A script's cinematics: `play_cinematic`
//! (docs/formats/rules/rules-engine-host.md, "Cinematics").
//!
//! A cinematic is a script of the map (`cine-edit` compiles a timeline to
//! one). Every machine has the map, so the authority sends the name and each
//! machine plays its own ([`play`]) in the map's script VM
//! (`engine::hs_runtime`):
//!
//! ```text
//! authority                          client
//!  play_cinematic("falls")
//!  cue: Cinematic(n)  ------------->  the n-th text of its own blob
//!  check, play "falls"                check, play "falls"
//!  round or script goes
//!  cue: Cinematic(none)  ---------->  stop "falls", play "falls_end"
//!  stop "falls", play "falls_end"
//! ```
//!
//! What one machine alone does to the world would leave the others behind,
//! so a cinematic that does more than show is refused ([`check`]), on each
//! machine for itself: a client takes no host's word for it.

use std::sync::Mutex;

use ::rules::caps::id;
use ::rules::ir::{Ir, Op};
use ::rules::show::{self, Cue};
use ::rules::vm::{Arg, Call as VmCall};

use crate::rules::runtime::Call;

/// What a machine does about a cinematic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Act {
    /// From its top, by its script's name. One that is on is ended first.
    Play(String),
    /// Ends the one that is on, if it still is.
    End,
}

/// The act of a `play_cinematic` call.
pub fn outgoing(call: &VmCall) -> Option<Act> {
    match (call.entry.id, call.args.first()) {
        (id::PLAY_CINEMATIC, Some(Arg::Text(name))) => Some(Act::Play(name.clone())),
        _ => None,
    }
}

/// Whether a script plays one.
pub fn plays(ir: &Ir) -> bool {
    let made = |op: &Op| matches!(op, Op::Call { entry, .. } if *entry == id::PLAY_CINEMATIC);
    ir.handlers.iter().any(|h| h.code.iter().any(made))
}

/// The cue that has the clients do `act`.
pub fn cue(ir: &Ir, act: &Act) -> Option<Cue> {
    match act {
        Act::Play(name) => {
            let n = ir.strings.iter().position(|t| t == name)?;
            u16::try_from(n).ok().map(|n| Cue::Cinematic(Some(n)))
        }
        Act::End => Some(Cue::Cinematic(None)),
    }
}

/// What a client does at a decoded cue, by its own blob's strings.
pub fn act_of(strings: &[String], cue: &Cue) -> Option<Act> {
    match cue {
        Cue::Cinematic(Some(n)) => strings.get(usize::from(*n)).cloned().map(Act::Play),
        Cue::Cinematic(None) => Some(Act::End),
        _ => None,
    }
}

/// The boundary's acts, on the authority: each is sent to the clients, and
/// comes back as the call that does it here. One no client could be told of
/// (asked for by a program a reload has replaced) is dropped here too.
pub fn publish(ir: &Ir, tick: u32, acts: Vec<Act>) -> Vec<Call> {
    let mut calls = Vec::new();
    for act in acts {
        if let Some(cue) = cue(ir, &act) {
            super::show::push(tick, cue);
            calls.push(Call::Cinematic(act));
        }
    }
    calls
}

/// The kind of a script that runs only when it is called
/// (`hs`: 0 startup, 1 dormant, 2 continuous).
const STATIC: u16 = 3;

/// What the loaded map says of one of its scripts.
#[derive(Clone, Debug, Default)]
struct Scripts {
    /// Every script's name and kind.
    all: Vec<(String, u16)>,
    /// The builtins the asked one and its end script reach.
    calls: Vec<String>,
}

/// The builtins a cinematic may reach: those that change what is seen and
/// heard, and the ones that only order them.
fn only_shows(builtin: &str) -> bool {
    const SHOWS: [&str; 7] = ["camera_", "cinematic_", "fade_", "sound_", "effect_", "time_of_day_", "sun_"];
    const ORDERS: [&str; 6] = ["begin", "if", "and", "or", "not", "sleep"];
    // This one makes a weapon in the world.
    builtin != "cinematic_clone_players_weapon"
        && (ORDERS.contains(&builtin) || SHOWS.iter().any(|s| builtin.starts_with(s)))
}

/// Whether `name` can be played in a match, or why not.
fn check(name: &str, map: &Scripts) -> Result<(), String> {
    if let Some(why) = show::cinematic_fault(name) {
        return Err(why);
    }
    let kind = |n: &str| map.all.iter().find(|(s, _)| s.eq_ignore_ascii_case(n)).map(|&(_, kind)| kind);
    let ends = |n: &str| kind(&show::cinematic_end(n)) == Some(STATIC);
    match kind(name) {
        None => {
            let has: Vec<&str> =
                map.all.iter().filter(|(n, k)| *k == STATIC && ends(n)).map(|(n, _)| n.as_str()).collect();
            let has = if has.is_empty() { "none".into() } else { has.join(", ") };
            return Err(format!("the map has no cinematic \"{name}\". It has: {has}"));
        }
        Some(STATIC) => {}
        Some(_) => return Err(format!("\"{name}\" starts by itself in this map, so an event cannot start it")),
    }
    if !ends(name) {
        return Err(format!(
            "\"{name}\" has no script \"{}\" to end it part of the way",
            show::cinematic_end(name)
        ));
    }
    let world: Vec<&str> = map.calls.iter().map(String::as_str).filter(|c| !only_shows(c)).collect();
    if !world.is_empty() {
        return Err(format!(
            "\"{name}\" changes the world and not only the picture, which each player's game would do on its own: {}",
            world.join(", ")
        ));
    }
    Ok(())
}

/// The map's script VM, as this file uses it.
trait Map {
    fn scripts(&self, name: &str) -> Result<Scripts, String>;
    fn play(&mut self, name: &str) -> Result<(), String>;
    /// Whether it was on.
    fn stop(&mut self, name: &str) -> bool;
}

/// The loaded map's.
struct Loaded;

impl Map for Loaded {
    fn scripts(&self, name: &str) -> Result<Scripts, String> {
        engine::hs_runtime::inspect(|vm| -> Result<Scripts, String> {
            let scenario = vm.scenario();
            let end = show::cinematic_end(name);
            let mut out = Scripts::default();
            let mut roots = Vec::new();
            for script in scenario.scripts() {
                let Ok(n) = script.name() else { continue };
                if n.eq_ignore_ascii_case(name) || n.eq_ignore_ascii_case(&end) {
                    roots.push(script.root());
                }
                out.all.push((n.to_string(), script.kind()));
            }
            let names = scenario.builtin_names().map_err(|e| e.to_string())?;
            let reached = scenario.reached_builtins(roots).map_err(|e| e.to_string())?;
            out.calls = reached
                .into_iter()
                .map(|b| names.get(&b).cloned().unwrap_or_else(|| format!("builtin {b}")))
                .collect();
            Ok(out)
        })
        .unwrap_or_else(|| Err("the map has no scripts loaded".into()))
    }

    fn play(&mut self, name: &str) -> Result<(), String> {
        engine::hs_runtime::play_script(name).map(|_| ())
    }

    fn stop(&mut self, name: &str) -> bool {
        // A map that is gone, or another one, has none of that name on.
        engine::hs_runtime::stop_scripts(Some(name)).is_ok_and(|stopped| !stopped.is_empty())
    }
}

/// The cinematic this machine plays for a rules script.
#[derive(Debug, Default)]
struct Stage {
    /// The last one started. It may have come to its own end since.
    on: Option<String>,
    /// The newest cue a client acted on, as (tick, sequence).
    seen: Option<(u32, u8)>,
}

impl Stage {
    fn act(&mut self, map: &mut dyn Map, act: &Act) -> Result<(), String> {
        match act {
            Act::Play(name) => {
                check(name, &map.scripts(name)?)?;
                // The end script gives the camera back, and is started first,
                // so the new one takes it after (threads run in the order
                // they are made).
                self.end(map)?;
                map.play(name)?;
                self.on = Some(name.clone());
                Ok(())
            }
            Act::End => self.end(map),
        }
    }

    fn end(&mut self, map: &mut dyn Map) -> Result<(), String> {
        match self.on.take() {
            Some(name) if map.stop(&name) => map.play(&show::cinematic_end(&name)),
            _ => Ok(()),
        }
    }

    /// A client's: a cue older than the last one it acted on came late, and
    /// changes nothing.
    fn hear(&mut self, map: &mut dyn Map, key: (u32, u8), act: &Act) -> Result<(), String> {
        if self.seen.is_some_and(|seen| key <= seen) {
            return Ok(());
        }
        self.seen = Some(key);
        self.act(map, act)
    }
}

static STAGE: Mutex<Stage> = Mutex::new(Stage { on: None, seen: None });

fn stage() -> std::sync::MutexGuard<'static, Stage> {
    STAGE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Does `act` on the authority.
pub fn apply(act: &Act) -> anyhow::Result<()> {
    stage().act(&mut Loaded, act).map_err(anyhow::Error::msg)
}

/// Does `act` on a client, at the host's cue `key`, a (tick, sequence).
pub fn hear(key: (u32, u8), act: &Act) -> Result<(), String> {
    stage().hear(&mut Loaded, key, act)
}

/// A new match, or a machine that left its session: the next host's ticks
/// are its own. One that is on plays to its end, which gives the camera
/// back.
pub fn forget_cues() {
    stage().seen = None;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A map's scripts, what they reach, and what was asked of its VM.
    #[derive(Default)]
    struct Fake {
        all: Vec<(String, u16)>,
        calls: Vec<String>,
        on: Vec<String>,
        log: Vec<String>,
    }

    impl Fake {
        fn with(names: &[(&str, u16)]) -> Fake {
            Fake {
                all: names.iter().map(|&(n, k)| (n.to_string(), k)).collect(),
                calls: ["cinematic_start", "camera_set", "sleep", "fade_in"].map(String::from).to_vec(),
                ..Fake::default()
            }
        }
    }

    impl Map for Fake {
        fn scripts(&self, _: &str) -> Result<Scripts, String> {
            Ok(Scripts { all: self.all.clone(), calls: self.calls.clone() })
        }
        fn play(&mut self, name: &str) -> Result<(), String> {
            self.log.push(format!("play {name}"));
            if !name.ends_with("_end") {
                self.on.push(name.into());
            }
            Ok(())
        }
        fn stop(&mut self, name: &str) -> bool {
            let was = self.on.len();
            self.on.retain(|n| n != name);
            self.on.len() < was
        }
    }

    const MAP: [(&str, u16); 4] = [("falls", 3), ("falls_end", 3), ("rises", 3), ("rises_end", 3)];

    fn play(name: &str) -> Act {
        Act::Play(name.into())
    }

    #[test]
    fn the_one_that_is_on_gives_the_camera_back_before_the_next_takes_it() {
        let (mut map, mut stage) = (Fake::with(&MAP), Stage::default());
        stage.act(&mut map, &play("falls")).unwrap();
        stage.act(&mut map, &play("rises")).unwrap();
        assert_eq!(map.log, ["play falls", "play falls_end", "play rises"]);
        stage.act(&mut map, &Act::End).unwrap();
        stage.act(&mut map, &Act::End).unwrap();
        assert_eq!(map.log[3..], ["play rises_end"], "ended once");
    }

    #[test]
    fn one_that_came_to_its_own_end_is_not_ended_again() {
        let (mut map, mut stage) = (Fake::with(&MAP), Stage::default());
        stage.act(&mut map, &play("falls")).unwrap();
        map.on.clear();
        stage.act(&mut map, &Act::End).unwrap();
        assert_eq!(map.log, ["play falls"]);
    }

    /// Each refusal says why, and leaves the one that is on alone.
    #[test]
    fn what_a_match_cannot_play_is_refused_and_the_one_that_is_on_plays_on() {
        let mut map = Fake::with(&MAP);
        map.all.extend([("lonely".to_string(), 3), ("dawn".to_string(), 0), ("dawn_end".to_string(), 3)]);
        let mut stage = Stage::default();
        stage.act(&mut map, &play("falls")).unwrap();
        for (name, why) in [
            ("nowhere", "It has: falls, rises"),
            ("lonely", "no script \"lonely_end\""),
            ("dawn", "starts by itself"),
            ("two words", "letters, digits"),
        ] {
            let said = stage.act(&mut map, &play(name)).unwrap_err();
            assert!(said.contains(why), "{name}: {said}");
        }
        map.calls.extend(["object_create", "cinematic_clone_players_weapon"].map(String::from));
        let said = stage.act(&mut map, &play("rises")).unwrap_err();
        assert!(said.contains("object_create, cinematic_clone_players_weapon"), "{said}");
        assert_eq!((map.log.len(), &map.on[..]), (1, &["falls".to_string()][..]));
    }

    #[test]
    fn a_client_ignores_a_cue_that_comes_late() {
        let (mut map, mut stage) = (Fake::with(&MAP), Stage::default());
        stage.hear(&mut map, (9, 1), &play("rises")).unwrap();
        stage.hear(&mut map, (9, 0), &Act::End).unwrap();
        stage.hear(&mut map, (9, 1), &play("rises")).unwrap();
        assert_eq!(map.log, ["play rises"]);
        stage.hear(&mut map, (12, 0), &Act::End).unwrap();
        assert_eq!(map.log[1..], ["play rises_end"]);
    }

    /// A client does what the host does, off the wire and its own blob.
    #[test]
    fn a_client_plays_and_ends_the_hosts_cinematic() {
        let ir = ::rules::compile(
            "rules \"M\" 1\ntype slayer\nrequires hud.message\non round_start { play_cinematic(\"falls\") }\n",
        )
        .unwrap();
        assert!(plays(&ir));
        for host in [play("falls"), Act::End] {
            let cue = cue(&ir, &host).unwrap();
            let heard = Cue::decode(cue.kind(), &cue.encode().unwrap(), &ir.strings).unwrap();
            assert_eq!(act_of(&ir.strings, &heard), Some(host));
        }
        assert_eq!(cue(&ir, &play("not in the blob")), None);
        let entry = ::rules::caps::entry(id::PLAY_CINEMATIC, ::rules::caps::API_VERSION).unwrap();
        let call = VmCall { entry, args: vec![Arg::Text("falls".into())] };
        assert_eq!(outgoing(&call), Some(play("falls")));
    }
}
