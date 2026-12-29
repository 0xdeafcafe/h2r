//! The ground a map was built with, taken out of the game that runs it once
//! the game has the ground as live patches (docs/apps/studio/ground.md, "In
//! the built map"). Both the reading of the map and the calls to the game go
//! on threads of their own, so the window draws on.

use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use agent_proto::Endpoint;
use blockout_build::Document;
use serde_json::Value;

use super::super::blockout_live::Socket;
use super::super::stage;
use crate::app::blockout_live::{Blocks, take_ground_out};

/// What the map is without its ground.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Rest {
    /// What else is solid.
    pub solid: Blocks,
    /// What the ground is drawn as, each its cluster and its place in it.
    pub parts: Vec<[usize; 2]>,
}

impl Rest {
    /// Reads it from package `name`; `brushes` are those it was built with,
    /// when they have changed since.
    pub fn read(data: &Path, name: &str, brushes: Option<Document>) -> Result<Rest, String> {
        let said = |e: starter_map::Error| e.to_string();
        let built = starter_map::package_map(data, name).map_err(said)?;
        let solid = starter_map::solid_besides_ground(data, name, brushes).map_err(said)?;
        let solid = Blocks::over(&solid, &level_mopp(&built)?)?;
        let parts = starter_map::ground::parts(built).map_err(said)?;
        Ok(Rest { solid, parts })
    }
}

/// The level MOPP of the built map `file`: it names the placed objects, which
/// are as solid with the ground gone as with it.
fn level_mopp(file: &[u8]) -> Result<Vec<u8>, String> {
    let mut map = map::Map::from_reader(std::io::Cursor::new(file)).map_err(|e| e.to_string())?;
    let structure = map.tags().iter().find(|t| t.group.0 == *b"sbsp").ok_or("the map has no structure")?.id;
    let read = geometry_edit::level_collision::read(&mut map, structure).map_err(|e| e.to_string())?;
    Ok(read.level.mopp)
}

/// What a thread answers with when it is done.
pub(super) type Answer<T> = Receiver<Result<T, String>>;

/// `work` on a thread of its own.
pub(super) fn aside<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Answer<T> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(work());
    });
    rx
}

/// Tells the game at `endpoint`, which runs `map`. With `solid` false its
/// collision is without the ground already.
pub(super) fn tell(endpoint: &Endpoint, map: &str, rest: &Rest, solid: bool) -> Result<(), String> {
    let mut game = Socket(stage::connect(endpoint)?);
    take_ground_out(&mut game, map, solid.then_some(&rest.solid), &rest.parts)
}

/// How far it is.
#[derive(Debug, Default)]
pub(super) enum Lift {
    /// There is nothing to take out, or it is out, or it cannot be.
    #[default]
    Over,
    Due,
    Reading(Answer<Rest>),
    /// It waits until the game has all of the ground as patches: until then
    /// the built ground is what holds the players up.
    Read(Box<Rest>),
    Telling(Answer<()>),
}

impl Lift {
    /// Goes on as far as it can without waiting. `sent`: the game has all of
    /// the patches. Answers how it came out, once, when it ends.
    pub fn step(
        &mut self,
        sent: bool,
        read: impl FnOnce() -> Result<Answer<Rest>, String>,
        tell: impl FnOnce(Rest) -> Result<Answer<()>, String>,
    ) -> Option<Result<(), String>> {
        let stopped = || "it stopped halfway".to_owned();
        let next = match std::mem::take(self) {
            Lift::Over => return None,
            Lift::Due => read().map(Lift::Reading),
            Lift::Reading(rx) => match rx.try_recv() {
                Ok(rest) => rest.map(|r| Lift::Read(Box::new(r))),
                Err(TryRecvError::Empty) => Ok(Lift::Reading(rx)),
                Err(TryRecvError::Disconnected) => Err(stopped()),
            },
            Lift::Read(rest) if sent => tell(*rest).map(Lift::Telling),
            waits @ Lift::Read(_) => Ok(waits),
            Lift::Telling(rx) => match rx.try_recv() {
                Ok(done) => return Some(done),
                Err(TryRecvError::Empty) => Ok(Lift::Telling(rx)),
                Err(TryRecvError::Disconnected) => Err(stopped()),
            },
        };
        match next {
            Ok(next) => {
                *self = next;
                None
            }
            Err(why) => Some(Err(why)),
        }
    }

    /// A thread is at it: the next frame looks whether it is done.
    pub fn works(&self) -> bool {
        matches!(self, Lift::Reading(_) | Lift::Telling(_))
    }

    /// The game is being told: nothing else may change its collision.
    pub fn telling(&self) -> bool {
        matches!(self, Lift::Telling(_))
    }
}

/// The parts of the built structure `listed` (`render.toggle`'s answer) says
/// are not drawn.
pub(super) fn hidden(listed: &Value) -> Vec<String> {
    let off = |t: &&Value| t["on"] == Value::Bool(false);
    let toggles = listed["toggles"].as_array().into_iter().flatten().filter(off);
    toggles
        .filter_map(|t| t["name"].as_str())
        .filter(|n| n.starts_with("structure.cluster"))
        .map(str::to_owned)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn rest() -> Rest {
        let solid = Blocks { bsp: Vec::new(), leaves: (0, Vec::new()), mopp: Vec::new() };
        Rest { solid, parts: vec![[0, 2]] }
    }

    fn answered<T>(answer: Result<T, String>) -> Answer<T> {
        let (tx, rx) = channel();
        tx.send(answer).unwrap();
        rx
    }

    #[test]
    fn the_built_ground_goes_when_the_game_has_the_live_one_and_not_before() {
        let mut lift = Lift::Due;
        let never = |_: Rest| -> Result<Answer<()>, String> { panic!("the patches are not all there") };
        let read = || -> Result<Answer<Rest>, String> { panic!("it is read once") };
        assert_eq!(lift.step(false, || Ok(answered(Ok(rest()))), never), None);
        assert_eq!(lift.step(false, read, never), None);
        assert_eq!(lift.step(false, read, never), None);
        assert!(matches!(lift, Lift::Read(_)) && !lift.telling());
        let tell = |r: Rest| {
            assert_eq!(r, rest());
            Ok(answered(Ok(())))
        };
        assert_eq!(lift.step(true, read, tell), None);
        assert!(lift.telling());
        assert_eq!(lift.step(true, read, never), Some(Ok(())));
        assert_eq!(lift.step(true, read, never), None, "and that is it");
    }

    #[test]
    fn what_stops_it_is_said_once() {
        let never = |_: Rest| -> Result<Answer<()>, String> { panic!("there is nothing to tell") };
        let mut lift = Lift::Due;
        assert_eq!(lift.step(true, || Err("no package".into()), never), Some(Err("no package".into())));
        assert_eq!(lift.step(true, || Err("no package".into()), never), None);
        let mut lift = Lift::Reading(answered(Err("no map".into())));
        assert_eq!(lift.step(true, || panic!("it is read"), never), Some(Err("no map".into())));
        let (tx, rx) = channel::<Result<Rest, String>>();
        drop(tx);
        let mut lift = Lift::Reading(rx);
        assert!(matches!(lift.step(true, || panic!("it is read"), never), Some(Err(_))));
    }

    #[test]
    fn only_parts_of_the_structure_that_are_off_are_shown_again() {
        let listed = json!({"toggles": [
            {"name": "structure.cluster0.part2", "on": false},
            {"name": "structure.cluster0.part3", "on": true},
            {"name": "structure.layer3", "on": false},
            {"name": "pass.glow", "on": false},
        ]});
        assert_eq!(hidden(&listed), ["structure.cluster0.part2"]);
        assert!(hidden(&Value::Null).is_empty());
    }
}
