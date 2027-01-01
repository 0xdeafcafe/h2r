//! The pictures on a mission's screens (docs/games/h3/missions.md,
//! "Screens").
//!
//! Both games have one texture camera: a second view from an object's
//! marker, which the screens show. Halo 3's stays on until a script turns it
//! off. Halo 2's is off again after every frame that is not in a cinematic,
//! so a script of ours aims it each tick while a global says at what.
//!
//! The camera mostly looks at a set built out of the player's sight. What
//! stands there would not move, so the camera is a place the game keeps
//! awake (`pvs_set_object`) while it is on.

use crate::halo2::Halo2;
use crate::script::{Definition, global_text, script_text};
use crate::text::Node;

pub const AIM: &str = "texture_camera_set_object_marker";
pub const OFF: &str = "texture_camera_off";
const AWAKE: &str = "pvs_set_object";
const ASLEEP: &str = "pvs_clear";
/// Which of [`Screens::aims`] is on, counted from one.
const SHOWN: &str = "h3_screen";
const KEEP: &str = "h3_screens";

#[derive(Clone, Debug, Default)]
pub struct Screens {
    /// The calls that aim the camera, each once.
    aims: Vec<Node>,
    is_asked: bool,
}

fn set(shown: usize) -> Node {
    Node::call("set", [Node::atom(SHOWN), Node::atom(shown.to_string())])
}

impl Screens {
    /// Before the scripts are gone over again.
    pub fn again(&mut self) {
        *self = Self::default();
    }

    /// The statement that turns the camera on at a marker of `object`, or
    /// takes it there. `None` when Halo 2's scripts do not name the call.
    pub fn show(&mut self, halo2: &Halo2, object: Node, marker: Node, angle: Node) -> Option<Node> {
        halo2.taking(AIM, 3)?;
        self.is_asked = true;
        let aim = Node::call(AIM, [object.clone(), marker, angle]);
        let known = self.aims.iter().position(|a| *a == aim);
        let shown = known.unwrap_or_else(|| {
            self.aims.push(aim.clone());
            self.aims.len() - 1
        });
        let awake = halo2.taking(AWAKE, 1).map_or(Node::Nothing, |_| Node::call(AWAKE, [object]));
        Some(Node::begin([set(shown + 1), awake, aim]))
    }

    /// The statement that turns it off. What a mission keeps awake itself
    /// stays so when no camera is on.
    pub fn off(&mut self, halo2: &Halo2) -> Option<Node> {
        halo2.taking(OFF, 0)?;
        self.is_asked = true;
        let asleep = halo2.taking(ASLEEP, 0).map_or(Node::Nothing, |_| Node::call(ASLEEP, []));
        let is_on = Node::call(">", [Node::atom(SHOWN), Node::atom("0")]);
        Some(Node::begin([Node::when(is_on, asleep), set(0), Node::call(OFF, [])]))
    }

    /// The global, and the script that keeps the camera on.
    pub fn definitions(&self) -> Vec<Definition> {
        if !self.is_asked {
            return Vec::new();
        }
        let mut out = vec![global_text("short", SHOWN, "0", "0")];
        let aims = self.aims.iter().enumerate().map(|(i, aim)| {
            let is_shown = Node::call("=", [Node::atom(SHOWN), Node::atom((i + 1).to_string())]);
            Node::when(is_shown, aim.clone())
        });
        let keep = Node::begin(aims);
        if !keep.is_nothing() {
            out.push(script_text("continuous", None, KEEP, &keep, &Node::Nothing));
        }
        out
    }
}
