//! The steps of an asset, and what is wrong in each.

use crate::doc::{Asset, Hurt, Kind, Role, Way};
use crate::marks::{Drive, Sits, What};

/// What the game takes in one model, drawn close.
pub const TRIANGLES: usize = 8_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StepId {
    Concept,
    Model,
    Materials,
    Physics,
    Damage,
    Effects,
    Sounds,
    TryIt,
}

impl StepId {
    pub const VEHICLE: [StepId; 8] = [
        StepId::Concept,
        StepId::Model,
        StepId::Materials,
        StepId::Physics,
        StepId::Damage,
        StepId::Effects,
        StepId::Sounds,
        StepId::TryIt,
    ];

    pub fn words(self) -> &'static str {
        match self {
            StepId::Concept => "Concept",
            StepId::Model => "Model",
            StepId::Materials => "Materials",
            StepId::Physics => "Physics and seats",
            StepId::Damage => "Damage states",
            StepId::Effects => "Effects",
            StepId::Sounds => "Sounds",
            StepId::TryIt => "Try it",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Done,
    /// The game does not take it without this.
    Missing,
    CanWait,
    /// The game's own thing does for it, by its address.
    Borrowed(String),
}

/// What puts a fault right with one press.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fix {
    /// Fewer triangles, down to this many.
    Cut(usize),
    /// Make the wheel or the turret a part of its own.
    Split(String),
    /// Paint this material.
    Paint(String),
    /// Put marks where the model says they are.
    Guess,
    /// Put a way in beside this seat.
    WayIn(String),
    /// Goes to the step.
    Go(StepId),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    pub words: String,
    pub why: String,
    pub fix: Option<Fix>,
    /// Whether it keeps the asset out of a level.
    pub stops: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
    pub id: StepId,
    pub state: State,
    /// Its parts in the tree: a name, and what it is.
    pub rows: Vec<(String, State)>,
    pub faults: Vec<Fault>,
}

/// What was measured of the model's file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub triangles: usize,
    /// The names of its materials.
    pub materials: Vec<String>,
    /// Wheels and turrets that are still joined to another part.
    pub joined: Vec<String>,
    /// How far its lowest point is from the ground.
    pub off_ground: f32,
    pub holes: usize,
}

fn fault(words: impl Into<String>, why: impl Into<String>, fix: Option<Fix>, stops: bool) -> Fault {
    Fault { words: words.into(), why: why.into(), fix, stops }
}

fn state(have: bool, needed: bool) -> State {
    match (have, needed) {
        (true, _) => State::Done,
        (false, true) => State::Missing,
        (false, false) => State::CanWait,
    }
}

/// Every step of `asset`, with the model's `facts` when it has one.
pub fn steps(asset: &Asset, facts: Option<&Facts>) -> Vec<Step> {
    let all: &[StepId] = match asset.kind {
        Kind::Vehicle | Kind::Weapon => &StepId::VEHICLE,
        Kind::Skybox => &[StepId::Concept, StepId::Materials, StepId::Effects, StepId::TryIt],
    };
    let mut out: Vec<Step> = all.iter().map(|id| step(asset, facts, *id)).collect();
    // Trying it is done when nothing stops it.
    let stops = out.iter().any(|s| s.id != StepId::TryIt && (s.state == State::Missing || s.faults.iter().any(|f| f.stops)));
    if let Some(last) = out.last_mut() {
        last.state = if stops { State::Missing } else { State::Done };
    }
    out
}

fn step(asset: &Asset, facts: Option<&Facts>, id: StepId) -> Step {
    let (mut rows, mut faults) = (Vec::new(), Vec::new());
    let made = match id {
        StepId::Concept => {
            let sheet = asset.concept.sheet.is_some();
            rows.push(("Main picture".into(), state(asset.picture().is_some(), true)));
            rows.push(("Front, side, back and top".into(), state(sheet, asset.model.way == Way::Ai)));
            if let Some(s) = &asset.concept.sheet {
                rows.push(("Its real size".into(), state(s.scale > 0.0, asset.model.way == Way::Ai)));
            }
            // A model from anywhere else needs no picture.
            asset.picture().is_some() || asset.model.file.is_some()
        }
        StepId::Model => {
            let joined = facts.map(|f| f.joined.as_slice()).unwrap_or_default();
            rows.extend(asset.model.parts.iter().map(|p| (p.name.clone(), state(!joined.contains(&p.name), true))));
            if let Some(f) = facts {
                if f.triangles > TRIANGLES {
                    faults.push(fault("Too many triangles", format!("It has {}. The game wants {TRIANGLES} or fewer", f.triangles), Some(Fix::Cut(TRIANGLES)), true));
                }
                for part in joined {
                    faults.push(fault(format!("{part} is stuck to the body"), "It can't spin or steer until it is a part of its own", Some(Fix::Split(part.clone())), true));
                }
                if f.holes > 0 {
                    faults.push(fault("It has holes", format!("{} open edges let light and shots through", f.holes), None, false));
                }
            }
            asset.model.file.is_some()
        }
        StepId::Materials => {
            for name in facts.map(|f| f.materials.as_slice()).unwrap_or_default() {
                let have = asset.materials.get(name).is_some_and(|m| m.colour.is_some() || m.shader.is_some());
                rows.push((name.clone(), state(have, true)));
                if !have {
                    faults.push(fault(format!("{name} has no material"), "It shows up plain white", Some(Fix::Paint(name.clone())), true));
                }
            }
            !rows.is_empty() && faults.is_empty() || asset.kind == Kind::Skybox && !asset.materials.is_empty()
        }
        StepId::Physics => physics(asset, &mut rows, &mut faults),
        StepId::Damage => {
            rows.extend(Hurt::ALL.map(|h| (format!("{h:?}"), state(asset.damage.shown.contains_key(&h) || asset.damage.loses.contains_key(&h), false))));
            rows.iter().any(|r| r.1 == State::Done)
        }
        StepId::Effects | StepId::Sounds => {
            let list = if id == StepId::Effects { &asset.effects } else { &asset.sounds };
            rows.extend(list.iter().map(|a| (a.when.clone(), State::Done)));
            !list.is_empty()
        }
        StepId::TryIt => false,
    };
    let lends = |prefix: &'static str| asset.borrowed.iter().filter(move |(slot, _)| slot.ends_with(prefix)).map(move |(slot, from)| (slot.clone(), State::Borrowed(from.clone())));
    match id {
        StepId::Physics => rows.extend(lends("_animations")),
        StepId::Effects => rows.extend(lends("_effect")),
        StepId::Sounds => rows.extend(lends("_sound")),
        _ => {}
    }
    let needed = matches!(id, StepId::Concept | StepId::Model | StepId::Materials | StepId::Physics);
    Step { id, state: state(made && !faults.iter().any(|f| f.stops), needed), rows, faults }
}

fn physics(asset: &Asset, rows: &mut Vec<(String, State)>, faults: &mut Vec<Fault>) -> bool {
    if asset.kind != Kind::Vehicle {
        let muzzle = asset.physics.marks.iter().any(|m| m.what == What::Muzzle);
        rows.push(("Muzzle".into(), state(muzzle, true)));
        return muzzle;
    }
    let p = &asset.physics;
    let stands = match p.drive {
        Drive::Wheels | Drive::Tracks => {
            let n = p.wheels().count();
            rows.push(("Wheels".into(), state(n >= 3, true)));
            if (1..3).contains(&n) {
                faults.push(fault("It falls over", format!("It has {n} of the 3 wheels it needs to stand"), Some(Fix::Guess), true));
            }
            for part in asset.model.parts.iter().filter(|w| w.role == Role::Wheel) {
                if n > 0 && !p.wheels().any(|(m, _)| m.on.as_deref() == Some(part.name.as_str())) {
                    faults.push(fault(format!("{} is not a wheel yet", part.name), "It is drawn as one, and nothing turns it", Some(Fix::Guess), false));
                }
            }
            n >= 3
        }
        Drive::Hover | Drive::Fly => {
            rows.push(("Lift".into(), state(p.lifts() >= 3, true)));
            p.lifts() >= 3
        }
        Drive::Still => true,
    };
    rows.push(("Weight".into(), State::Done));
    for (mark, seat) in p.seats() {
        rows.push((mark.name.clone(), state(seat.enter.is_some(), true)));
        if seat.enter.is_none() {
            faults.push(fault(format!("{} has no way in", mark.name), "Nobody can get in it", Some(Fix::WayIn(mark.name.clone())), false));
        }
    }
    let driver = p.drive == Drive::Still || p.seats().any(|(_, s)| s.role == Sits::Driver && s.enter.is_some());
    if !driver {
        rows.push(("Driver's seat".into(), State::Missing));
    }
    stands && driver
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{Material, Part, Start, Try};
    use crate::marks::{Mark, Seat, Side, Wheel};

    fn wheel(n: usize) -> Mark {
        Mark { name: format!("wheel_{n}"), at: [n as f32, 0.0, 0.15], facing: 0.0, on: Some(format!("wheel_{n}")), what: What::Wheel(Wheel { radius: 0.15, width: 0.1, driven: true, steers: 0.0, spring: 0.14 }) }
    }

    fn driver(enter: Option<[f32; 3]>) -> Mark {
        Mark { name: "driver".into(), at: [0.0, 0.1, 0.35], facing: 0.0, on: None, what: What::Seat(Seat { role: Sits::Driver, enter, from: enter.map(|_| Side::Left), reach: 0.15, moves_like: Some("warthog_d".into()) }) }
    }

    fn at(asset: &Asset, facts: Option<&Facts>, id: StepId) -> Step {
        steps(asset, facts).into_iter().find(|s| s.id == id).unwrap()
    }

    #[test]
    fn a_new_vehicle_needs_four_steps_and_three_can_wait() {
        let asset = Asset::new("farm_truck", Kind::Vehicle, Start::Scratch).unwrap();
        let all = steps(&asset, None);
        assert_eq!(all[..4].iter().filter(|s| s.state == State::Missing).count(), 4);
        assert_eq!(all[4..7].iter().filter(|s| s.state == State::CanWait).count(), 3);
        assert_eq!(all[7].state, State::Missing);
        assert!(Asset::new("farm truck", Kind::Vehicle, Start::Scratch).is_err());
    }

    #[test]
    fn it_goes_in_a_level_once_nothing_stops_it() {
        let mut asset = Asset::new("farm_truck", Kind::Vehicle, Start::Scratch).unwrap();
        asset.concept.tries.push(Try { picture: "assets/farm_truck/concept/1.png".into(), words: String::new() });
        asset.concept.picked = Some(0);
        asset.model.file = Some("assets/farm_truck/model.glb".into());
        asset.model.parts.push(Part { name: "wheel_0".into(), role: Role::Wheel, pivot: [0.0; 3] });
        asset.physics.marks = vec![wheel(0), wheel(1), driver(None)];
        let mut facts = Facts { triangles: 214_742, materials: vec!["paint".into()], joined: vec!["wheel_0".into()], ..Facts::default() };
        assert_eq!(at(&asset, Some(&facts), StepId::Model).faults.iter().filter(|f| f.stops).count(), 2);
        assert_eq!(at(&asset, Some(&facts), StepId::Materials).faults[0].fix, Some(Fix::Paint("paint".into())));
        assert_eq!(at(&asset, Some(&facts), StepId::Physics).state, State::Missing);

        facts = Facts { triangles: 6_000, materials: vec!["paint".into()], ..Facts::default() };
        asset.materials.insert("paint".into(), Material { colour: Some("paint.png".into()), ..Material::default() });
        asset.physics.marks = vec![wheel(0), wheel(1), wheel(2), driver(Some([0.0, 0.4, 0.0]))];
        asset.check().unwrap();
        let all = steps(&asset, Some(&facts));
        assert_eq!(all[7].state, State::Done, "{all:?}");
    }

    #[test]
    fn the_file_reads_back_the_same() {
        let mut asset = Asset::new("skiff", Kind::Vehicle, Start::From(r"vehi:objects\vehicles\ghost\ghost".into())).unwrap();
        asset.physics.drive = Drive::Hover;
        asset.physics.marks = vec![driver(None)];
        let text = serde_json::to_string(&asset).unwrap();
        assert_eq!(serde_json::from_str::<Asset>(&text).unwrap(), asset);
        asset.physics.marks.push(driver(None));
        assert!(asset.check().is_err());
    }
}
