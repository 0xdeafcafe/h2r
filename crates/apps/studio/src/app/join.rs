//! What goes between two things of the open map (docs/apps/studio/
//! whole-levels.md, "Join"): a rough area on each, and what a model or
//! nobody at all makes of it. The shapes are `join_pieces`'s.
//!
//! ```text
//!  a drag over each (pick.rs, work.rs)
//!      │
//!  two sides ─► read (sides.rs) ─► Join ─► straight across ─────────────┐
//!                                   │                                    ▼
//!                                   └─► four askings (four.rs) ─► In(Made) ─► stand_handmade
//!                                        a check each, one retry
//! ```

#[cfg(feature = "native")]
mod asking;
#[cfg(feature = "native")]
mod four;
pub(crate) mod pick;
mod sides;
#[cfg(feature = "native")]
pub(crate) mod small;
pub(crate) mod work;

use join_pieces::Made;
use starter_map::placed::HandFace;

#[cfg(feature = "native")]
pub(crate) use four::{Asked, Run};
pub(crate) use sides::{Looked, Side};

use super::App;
#[cfg(feature = "native")]
use crate::assistant::conversation::{Choice, Way};
#[cfg(feature = "native")]
use crate::assistant::once;

/// How one of the four stands.
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(not(feature = "native"), allow(dead_code, reason = "nobody is asked in the browser"))]
pub(crate) enum Turn {
    Waiting,
    Making,
    In(Box<Made>),
    /// Why there is none.
    Not(String),
    Stopped,
}

#[cfg(feature = "native")]
impl Turn {
    fn is_open(&self) -> bool {
        matches!(self, Turn::Waiting | Turn::Making)
    }
}

/// What the tool has in hand, the two sides that are looked at, and the last
/// four.
#[derive(Default)]
pub(crate) struct JoinDesk {
    pub(crate) work: work::Work,
    sides: sides::Sides,
    #[cfg(feature = "native")]
    choice: Option<Choice>,
    #[cfg(feature = "native")]
    run: Option<Run>,
    #[cfg(feature = "native")]
    runs: u64,
}

/// `made` as the map keeps what is made by hand.
fn hand_faces(looked: &Looked, made: &Made) -> Vec<HandFace> {
    let wears: Vec<_> = made.materials.iter().map(|path| looked.wear(path)).collect();
    let corner = |c: building_kit::Corner| {
        let ([x, y, z], [u, v]) = (c.position, c.uv);
        [x, y, z, u, v]
    };
    let face = |f: &building_kit::Face| HandFace {
        wear: wears[usize::from(f.material)].clone(),
        corners: f.corners.map(corner),
    };
    made.faces.iter().map(face).collect()
}

/// Why the row of the picture is off for `choice`, if it is.
#[cfg(feature = "native")]
pub(crate) fn picture_off(choice: Choice) -> Option<&'static str> {
    once::no_pictures(choice)
}

#[cfg(feature = "native")]
impl App {
    /// Takes what came since the last look: the sides that were read, and
    /// the answers. The window runs it every frame.
    pub(crate) fn poll_join(&mut self) {
        self.join.sides.take(false);
        if let Some(run) = &mut self.join.run {
            let was = run.is_working();
            run.poll();
            if was && !run.is_working() {
                self.assistant.links.usage.moved(run.choice);
            }
        }
    }

    /// The last four, under way or not.
    pub(crate) fn join_run(&self) -> Option<&Run> {
        self.join.run.as_ref()
    }

    /// Stops those that are not in. Those that are stay.
    pub(crate) fn join_stop(&mut self) {
        if let Some(run) = &mut self.join.run {
            run.stop();
        }
    }

    /// Who is sent what is asked of `choice`.
    pub(crate) fn join_receiver(&mut self, choice: Choice) -> &'static str {
        self.assistant_open();
        let settings = self.assistant.settings();
        let model = settings.models.get(choice.id());
        match (choice.way, choice.runs.id()) {
            // Ollama has models that run on its own servers.
            (Way::Ollama, _) if model.is_some_and(|m| m.ends_with("cloud")) => "Ollama",
            (Way::Ollama, _) => "This computer",
            (_, "codex") => "OpenAI",
            _ => "Anthropic",
        }
    }

    /// Stands answer `n` of the last four in the map.
    pub(crate) fn join_keep_turn(&mut self, n: usize) -> Result<u32, String> {
        let run = self.join.run.as_ref().ok_or("Nothing was made")?;
        let looked = run.looked.clone();
        let Some(Turn::In(made)) = run.turns.get(n) else { return Err("That one is not there to keep".into()) };
        let made = made.clone();
        self.join_keep(&looked, &made)
    }
}

impl App {
    /// Stands `made` in the map as one thing, one undo step. Its number.
    pub(crate) fn join_keep(&mut self, looked: &Looked, made: &Made) -> Result<u32, String> {
        self.stand_handmade(&made.answer.name, &hand_faces(looked, made))
    }
}

#[cfg(test)]
#[path = "join/tests.rs"]
pub(crate) mod tests;

#[cfg(all(test, feature = "native"))]
#[path = "join/hand_tests.rs"]
mod hand_tests;
