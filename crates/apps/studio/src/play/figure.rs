//! The Spartan left in his pose (docs/apps/studio/editor-play.md, "Pause and
//! the Spartan"): Pause and Stop read the unit the player controlled from
//! the game (`sim.objects`: transform, animation channels, held weapon)
//! before the simulation is unmounted, and keep it as a [`Figure`]. The
//! figure stays until the next Play replaces it or it is removed; Studio's
//! own drawing puts the same object at rest where it stood, posed at its
//! recorded animation frame (`viewport::level`).

use agent_proto::sim::objects::{ObjectsReply, SimObject};
use serde_json::{Value, json};

use super::{Play, SIM_MOUNT, link::Purpose};
use crate::App;

/// The method that reads the unit.
pub const OBJECTS: &str = agent_proto::sim::method::OBJECTS;

/// What to do once the unit has been read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// Stop: unmount the simulation, the World is Studio's drawing.
    Stop,
    /// Pause: unmount it and fly the editor camera out of his head.
    Pause,
}

/// The animation a unit was in: the graph, the animation's index in it
/// and the frame it was at.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FigureAnimation {
    /// The `jmad` tag.
    pub graph: u32,
    pub index: u16,
    pub frame: f32,
}

/// A still Spartan: where he stood and how.
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    /// The game tick it was read at.
    pub tick: u64,
    /// The unit's handle in the game it came from.
    pub unit: String,
    /// The unit's definition tag (`bipd`).
    pub definition: u32,
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
    pub scale: f32,
    /// The base animation, when the unit was playing one.
    pub animation: Option<FigureAnimation>,
    /// The weapon in his hands: its definition tag (`weap`).
    pub weapon: Option<u32>,
}

impl Figure {
    /// The wire form `play.state` and `game.figure` answer.
    pub fn wire(&self) -> Value {
        json!({
            "tick": self.tick,
            "unit": self.unit,
            "definition": format!("0x{:08x}", self.definition),
            "position": self.position,
            "forward": self.forward,
            "up": self.up,
            "scale": self.scale,
            "animation": self.animation.map(|a| json!({
                "graph": format!("0x{:08x}", a.graph),
                "index": a.index,
                "frame": a.frame,
            })),
            "weapon": self.weapon.map(|w| format!("0x{w:08x}")),
        })
    }
}

/// A datum as `sim.objects` writes it (`0x` and eight hex digits).
fn datum(text: &str) -> Option<u32> {
    u32::from_str_radix(text.strip_prefix("0x")?, 16).ok()
}

/// The first channel that plays an animation: the base channel when it
/// does, else the next that does.
fn animation_of(object: &SimObject) -> Option<FigureAnimation> {
    let animation = object.animation.as_ref()?;
    animation.channels.iter().find_map(|c| {
        Some(FigureAnimation {
            graph: datum(c.graph.as_deref().or(animation.graph.as_deref())?)?,
            index: c.index?,
            frame: c.frame,
        })
    })
}

/// The Spartan in `reply`: the object named `unit`, else the first biped a
/// player controls; with the weapon in his hands and the animation he was
/// in. `tick` is the game tick the reply was read at.
pub fn pick(reply: &ObjectsReply, unit: Option<&str>, tick: u64) -> Option<Figure> {
    let object = reply.objects.iter().find(|o| match unit {
        Some(unit) => o.id == unit,
        None => o.kind.as_deref() == Some("bipd") && o.unit.as_ref().is_some_and(|u| u.player.is_some()),
    })?;
    let held = object.unit.as_ref()?.held.as_deref();
    let weapon = held
        .and_then(|held| reply.objects.iter().find(|o| o.id == held))
        .and_then(|o| datum(o.definition.as_deref()?));
    Some(Figure {
        tick,
        unit: object.id.clone(),
        definition: datum(object.definition.as_deref()?)?,
        position: object.position,
        forward: object.forward,
        up: object.up,
        scale: object.scale,
        animation: animation_of(object),
        weapon,
    })
}

impl Play {
    /// The unit the local player controls in the last streamed sample.
    fn local_unit(&self, app: &App) -> Option<String> {
        let sample = app.pairing.shown.as_ref()?;
        let player = sample.players.iter().find(|p| p.local_user.is_some()).or_else(|| sample.players.first())?;
        player.unit.map(agent_proto::sim::objects::handle)
    }

    /// Reads the Spartan from the game, then does `then` (the unmount).
    /// A game that cannot say (no `sim.objects`) goes straight to `then`
    /// with no figure.
    pub(super) fn keep_figure(&mut self, app: &mut App, then: Then) {
        if !self.has_method(OBJECTS) || !self.is_paired() {
            self.figure_done(app, then);
            return;
        }
        self.figure_wait = Some(then);
        self.figure_serial = self.figure_serial.wrapping_add(1);
        self.call(OBJECTS, json!({"kinds": ["bipd", "weap"]}), Purpose::Figure(self.figure_serial));
    }

    /// A mount goes out: a Stop (or Pause) still reading the Spartan is
    /// overtaken. A Play pressed before the read's answer is drained sends
    /// its mount first; [`Self::figure_answer`] then finds no wait and does
    /// not send its unmount under the player who just pressed Play.
    pub(super) fn overtake_figure_read(&mut self) {
        self.figure_wait = None;
    }

    /// The answer of [`Self::keep_figure`]: the figure kept, whatever
    /// the answer, then the unmount.
    pub(super) fn figure_answer(&mut self, app: &mut App, serial: u64, result: Result<Value, agent_proto::RpcError>) {
        if self.figure_serial != serial {
            return;
        }
        let Some(then) = self.figure_wait.take() else { return };
        let tick = app.pairing.shown.as_ref().map_or(0, |s| s.tick);
        match result.map_err(|e| e.message).and_then(|v| serde_json::from_value::<ObjectsReply>(v).map_err(|e| e.to_string())) {
            Ok(reply) => {
                let unit = self.local_unit(app);
                match pick(&reply, unit.as_deref(), tick).or_else(|| pick(&reply, None, tick)) {
                    Some(figure) => app.pairing.figure = Some(figure),
                    None => app.log_debug("no Spartan to keep: the player has no unit"),
                }
            }
            Err(why) => app.log_debug(format!("the Spartan could not be read: {why}")),
        }
        self.figure_done(app, then);
    }

    /// The unmount after the Spartan was kept.
    fn figure_done(&mut self, app: &mut App, then: Then) {
        match then {
            Then::Stop => {
                self.call(SIM_MOUNT, json!({"mounted": false}), Purpose::Control("mount"));
                self.apply_superbounce(false);
            }
            Then::Pause => self.finish_pause(app),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent_proto::sim::objects::{SimAnimation, SimChannel, SimSphere, SimUnit, SimVitality};

    fn object(id: &str, kind: &str, definition: &str) -> SimObject {
        SimObject {
            id: id.into(),
            kind: Some(kind.into()),
            definition: Some(definition.into()),
            flags: Vec::new(),
            parent: None,
            position: [1.0, 2.0, 3.0],
            forward: [0.0, 1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            scale: 1.0,
            velocity: [0.0; 3],
            sphere: SimSphere { center: [0.0; 3], radius: 1.0 },
            vitality: SimVitality { body: 1.0, shield: 1.0, depleted: false },
            nodes: 3,
            unit: None,
            animation: None,
            body_flags: None,
            store: None,
        }
    }

    fn reply() -> ObjectsReply {
        let mut bot = object("0xe3d00001", "bipd", "0xe3d10001");
        bot.unit = Some(SimUnit { player: None, actor: Some("0xe3d00099".into()), team: 1, seat: None, weapons: vec![], held: None });
        let mut spartan = object("0xe3d00002", "bipd", "0xe3d10002");
        spartan.position = [10.0, -4.0, 2.0];
        spartan.unit = Some(SimUnit {
            player: Some("0xe3d00010".into()),
            actor: None,
            team: 0,
            seat: None,
            weapons: vec![Some("0xe3d00003".into()), None, None, None],
            held: Some("0xe3d00003".into()),
        });
        spartan.animation = Some(SimAnimation {
            graph: Some("0xe3d20001".into()),
            channels: vec![
                SimChannel { graph: Some("0xe3d20001".into()), index: None, frame: 0.0 },
                SimChannel { graph: Some("0xe3d20001".into()), index: Some(14), frame: 7.5 },
            ],
        });
        let rifle = object("0xe3d00003", "weap", "0xe3d10003");
        ObjectsReply { objects: vec![bot, rifle, spartan], truncated: false }
    }

    /// The Spartan is the biped a player controls: his transform, the
    /// animation and frame he was at, and the definition of what he held.
    #[test]
    fn the_figure_is_the_players_unit_with_its_pose_and_weapon() {
        let f = pick(&reply(), None, 91).expect("a figure");
        assert_eq!(f.unit, "0xe3d00002");
        assert_eq!(f.definition, 0xe3d10002);
        assert_eq!((f.position, f.forward, f.up, f.scale), ([10.0, -4.0, 2.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], 1.0));
        assert_eq!(f.animation, Some(FigureAnimation { graph: 0xe3d20001, index: 14, frame: 7.5 }));
        assert_eq!(f.weapon, Some(0xe3d10003));
        assert_eq!(f.tick, 91);
        assert_eq!(f.wire()["animation"]["frame"], 7.5);
    }

    /// A named unit wins; one that is not there is no figure.
    #[test]
    fn a_named_unit_is_picked_and_a_missing_one_is_none() {
        let r = reply();
        assert_eq!(pick(&r, Some("0xe3d00001"), 0).unwrap().definition, 0xe3d10001);
        assert!(pick(&r, Some("0xe3d000ff"), 0).is_none());
        let none = ObjectsReply { objects: vec![object("0xe3d00005", "weap", "0xe3d10003")], truncated: false };
        assert!(pick(&none, None, 0).is_none());
    }
}
