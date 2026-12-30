//! The Join tool at each state of its drawing, between two invented floors
//! that stand in the open map. The answers are written here: nobody is asked
//! and nothing is sent.

use std::time::Duration;

use building_kit::MaterialKind;
use join_pieces::{Answer, Shape, What};
use scenario_edit::geometry::{Bounds, Camera, Vec3};
use serde::Deserialize;
use starter_map::placed::{HandFace, Wear};

use crate::App;
use crate::app::join::pick::Drag;
use crate::app::join::work::Way;
use crate::app::join::{Looked, Turn};
use crate::app::rush_session::Harness;
use crate::app::world_tool::WorldTool;
use crate::assistant::connect::Links;
use crate::assistant::conversation::{self, Choice};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum State {
    None,
    /// The tool is in hand, with nothing picked.
    Picking,
    /// The first side is picked.
    First,
    /// Both are, with words to send.
    Words,
    /// Two of four are in.
    Making,
    /// Four are in, and the second is shown.
    Options,
    /// One that stops short of the second side is shown.
    Short,
    /// One is kept, and Properties says what it is.
    Kept,
    /// Both sides are picked and nobody is connected.
    Nobody,
    /// What goes straight across is shown, and nobody is connected.
    Straight,
}

impl State {
    #[cfg(test)]
    pub(crate) const ALL: [Self; 9] =
        [Self::Picking, Self::First, Self::Words, Self::Making, Self::Options, Self::Short, Self::Kept, Self::Nobody, Self::Straight];

    /// Who is connected in it.
    pub(crate) fn links(self) -> Links {
        match self {
            Self::Nobody | Self::Straight => Links::posed(&[]),
            _ => Links::signed_in_stand_in(),
        }
    }
}

const NAMES: [&str; 2] = ["West landing", "East landing"];
const WORDS: &str = "A covered bridge with a window half way, wide enough for a Warthog";
const METAL: &str = r"scenarios\shaders\stand_in\metal_floor";
/// How high the floors stand, over any ground there is.
const HIGH: f32 = 4.0;
/// How long the four are said to have taken.
const TOOK: Duration = Duration::from_secs(72);

/// A floor of the stand-in from `x` on, 4 by 4.
fn floor(x: f32) -> Vec<HandFace> {
    let wear = Wear { shader: METAL.into(), kind: MaterialKind::of_name(METAL, false), picture: None, cut_out: false, own: false };
    let at = |x: f32, y: f32| [x, y, HIGH, x, y];
    let square = |(i, j): (u8, u8)| {
        let (x, y) = (x + f32::from(i), f32::from(j) - 2.0);
        let [a, b, c, d] = [at(x, y), at(x + 1.0, y), at(x + 1.0, y + 1.0), at(x, y + 1.0)];
        [[a, b, c], [a, c, d]]
    };
    let squares = (0..4).flat_map(|i| (0..4).map(move |j| (i, j)));
    squares.flat_map(square).map(|corners| HandFace { wear: wear.clone(), corners }).collect()
}

/// The two floors: those that stand there from another state, or new ones.
fn floors(app: &mut App) -> Result<[u32; 2], String> {
    let mut out = [0; 2];
    for ((name, x), id) in NAMES.into_iter().zip([-4.0, 8.0]).zip(&mut out) {
        let there = app.session.stood().iter().find(|s| s.name == name).map(|s| s.id);
        *id = match there {
            Some(id) => id,
            None => app.stand_handmade(name, &floor(x))?,
        };
    }
    app.shapes_are_read(&out)?;
    Ok(out)
}

fn over(min: [f32; 2], max: [f32; 2], pitch: f32) -> Camera {
    let mut camera = Camera::frame(&Bounds { min: [min[0], min[1], HIGH], max: [max[0], max[1], HIGH] });
    camera.pitch = pitch;
    camera
}

/// A rough drag over the end of one floor, from above it.
fn drag(n: usize) -> Drag {
    let x = [-1.5, 8.0][n];
    Drag::new(over([x, -1.5], [x + 1.5, 1.5], 1.4), 1.5, [[0.36, 0.34], [0.64, 0.66]])
}

fn shape(what: What, from: Vec3, to: Vec3, size: [f32; 2]) -> Shape {
    Shape { what, from, to, size, slope: 0.0, material: String::new() }
}

/// The four, from the plainest on. The last stops short.
fn answers() -> [Answer; 4] {
    let (a, b) = ([0.0; 3], [8.0, 0.0, 0.0]);
    let along = |y: f32, z: f32| ([0.0, y, z], [8.0, y, z]);
    let wall = |y: f32, high: f32| {
        let (from, to) = along(y, 0.0);
        shape(What::Wall, from, to, [0.2, high])
    };
    let (roof_from, roof_to) = along(0.0, 2.2);
    let top = [4.0, 0.0, 0.8];
    let answer = |name: &str, shapes| Answer { name: name.into(), shapes };
    [
        answer("Plain bridge", vec![shape(What::Floor, a, b, [3.0, 0.2]), wall(1.4, 0.4), wall(-1.4, 0.4)]),
        answer(
            "Covered bridge",
            vec![shape(What::Floor, a, b, [3.4, 0.2]), wall(1.6, 2.2), wall(-1.6, 2.2), shape(What::Roof, roof_from, roof_to, [3.4, 0.2])],
        ),
        answer("Humpback bridge", vec![shape(What::Ramp, a, top, [2.6, 0.2]), shape(What::Ramp, top, b, [2.6, 0.2])]),
        answer("Service walk", vec![shape(What::Floor, a, [7.1, 0.0, 0.0], [1.6, 0.2])]),
    ]
}

/// The four turns of `state`.
fn turns(state: State, looked: &Looked) -> Result<[Turn; 4], String> {
    let mut out: Vec<Turn> = Vec::new();
    for answer in answers() {
        out.push(Turn::In(Box::new(looked.join.make(answer, false)?)));
    }
    if state == State::Making {
        (out[2], out[3]) = (Turn::Making, Turn::Waiting);
    }
    <[Turn; 4]>::try_from(out).map_err(|_| "There are four".to_owned())
}

/// Puts the tool in `state`. Nothing of it is there after `State::None` but
/// the two floors, which go with the map.
pub(crate) fn set(app: &mut App, state: State) -> Result<(), String> {
    app.join = Default::default();
    if state == State::None {
        return Ok(());
    }
    floors(app)?;
    app.take_world_tool(WorldTool::Join)?;
    *app.session.camera_mut() = over([-4.0, -2.0], [12.0, 2.0], 0.6);
    // The tool lets go of what was picked in another map the first time.
    app.follow_join();
    app.join_choose(Choice::new(conversation::Way::Codex, Harness::Codex));
    let sides = match state {
        State::Picking => 0,
        State::First => 1,
        _ => 2,
    };
    for n in 0..sides {
        app.join_drag(&drag(n), Way::Fresh)?;
    }
    if sides < 2 {
        return Ok(());
    }
    app.join_read()?;
    match state {
        State::Nobody => return Ok(()),
        State::Straight => return app.join_straight(),
        _ => app.join.work.words = WORDS.to_owned(),
    }
    if state == State::Words {
        return Ok(());
    }
    let looked = app.join.work.looked().cloned().ok_or("The two sides did not read")?;
    app.join_pose(turns(state, &looked)?, TOOK)?;
    app.join_show(if state == State::Short { 3 } else { 1 });
    if state == State::Kept {
        app.join_keep_shown()?;
        app.take_world_tool(WorldTool::Select)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::join::tests::yard;
    use crate::app::join::work::Stage;

    #[test]
    fn each_state_of_the_drawing_can_be_stood_in_with_nobody_asked() {
        let (_t, mut app, _) = yard("join-stand-in");
        for state in State::ALL {
            app.assistant.links = state.links();
            set(&mut app, state).unwrap_or_else(|why| panic!("{state:?}: {why}"));
            let work = &app.join.work;
            let picked = [0, 1].iter().filter(|n| work.side(**n).is_some()).count();
            let expect = match state {
                State::None | State::Picking | State::Kept => (0, Stage::Asking),
                State::First => (1, Stage::Asking),
                State::Words | State::Nobody => (2, Stage::Asking),
                State::Straight => (2, Stage::Straight),
                State::Making | State::Options | State::Short => (2, Stage::Options),
            };
            assert_eq!((picked, work.stage()), expect, "{state:?}");
            assert_eq!(app.join_is_working(), state == State::Making, "{state:?}");
        }
        // Kept is one thing beside the four floors.
        assert_eq!(app.session.stood().len(), 5);
        set(&mut app, State::Short).unwrap();
        let (_, made) = app.join_shown().unwrap();
        assert!(!made.ends[1].is_met() && made.ends[0].is_met(), "{:?}", made.ends);
        set(&mut app, State::None).unwrap();
        assert!(app.join_shown().is_none());
    }
}
