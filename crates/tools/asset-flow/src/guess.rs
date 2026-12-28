//! A first guess at the marks, from where the model's parts are. It is
//! arithmetic on boxes: a person drags what it got wrong.

use crate::doc::{Asset, Kind, Role, Way};
use crate::marks::{Drive, Mark, Seat, Side, Sits, What, Wheel};
use crate::shape::{Shaped, whole};

/// How far past the side a person stands to get in.
const BESIDE: f32 = 0.2;
/// How near they must stand.
const REACH: f32 = 0.35;
/// How far the front wheels turn, in degrees.
const STEERS: f32 = 30.0;

fn mark(name: &str, at: [f32; 3], on: Option<&str>, what: What) -> Mark {
    Mark { name: name.to_owned(), at, facing: 0.0, on: on.map(str::to_owned), what }
}

/// Every mark the model says something about. Empty with no parts.
pub fn guess(asset: &Asset, parts: &[Shaped]) -> Vec<Mark> {
    let Some(all) = whole(parts) else { return Vec::new() };
    let role = |r: Role| parts.iter().filter(move |p| asset.part(&p.name).is_some_and(|d| d.role == r));
    let (mid, size) = (all.middle(), all.size());
    let mut out = Vec::new();

    if let Some(gun) = role(Role::TurretPitch).next() {
        let m = gun.middle();
        out.push(mark("muzzle", [gun.high[0], m[1], m[2]], Some(&gun.name), What::Muzzle));
    } else if asset.kind == Kind::Weapon {
        out.push(mark("muzzle", [all.high[0], mid[1], all.low[2] + size[2] * 0.7], None, What::Muzzle));
    }
    if asset.kind != Kind::Vehicle {
        return out;
    }

    match asset.physics.drive {
        Drive::Wheels | Drive::Tracks => {
            let wheels: Vec<&Shaped> = role(Role::Wheel).collect();
            for w in &wheels {
                let (at, s) = (w.middle(), w.size());
                let radius = s[0].max(s[2]) / 2.0;
                let steers = if asset.physics.drive == Drive::Wheels && at[0] > mid[0] + size[0] * 0.1 { STEERS } else { 0.0 };
                out.push(mark(&w.name, at, Some(&w.name), What::Wheel(Wheel { radius, width: s[1], driven: true, steers, spring: radius / 2.0 })));
            }
        }
        Drive::Hover | Drive::Fly => {
            let radius = size[0].min(size[1]) / 6.0;
            for (name, x, y) in [("lift_fl", 1.0, 1.0), ("lift_fr", 1.0, -1.0), ("lift_bl", -1.0, 1.0), ("lift_br", -1.0, -1.0)] {
                let at = [mid[0] + x * size[0] / 3.0, mid[1] + y * size[1] / 3.0, all.low[2]];
                out.push(mark(name, at, None, What::Lift { radius }));
            }
        }
        Drive::Still => {}
    }
    out.push(mark("balance", [mid[0], mid[1], all.low[2] + size[2] / 3.0], None, What::Balance));

    if asset.physics.drive != Drive::Still {
        let (y, like) = match asset.physics.drive {
            Drive::Wheels | Drive::Tracks => (mid[1] + size[1] / 5.0, "warthog_d"),
            _ => (mid[1], "ghost_d"),
        };
        let at = [mid[0], y, all.low[2] + size[2] / 2.0];
        out.push(mark("driver", at, None, seat(Sits::Driver, at, &all, like)));
    }
    if let Some(turret) = role(Role::TurretYaw).next() {
        let at = [turret.low[0], turret.middle()[1], turret.low[2]];
        let mut gunner = mark("gunner", at, Some(&turret.name), seat(Sits::Gunner, at, &all, "warthog_g"));
        if let What::Seat(s) = &mut gunner.what {
            (s.from, s.enter) = (Some(Side::Back), Some(beside(at, &all, Side::Back)));
        }
        out.push(gunner);
    }
    out.push(mark("exhaust", [all.low[0], mid[1], all.low[2] + size[2] / 4.0], None, What::Exhaust));
    for (name, side) in [("headlamp_l", 1.0), ("headlamp_r", -1.0)] {
        out.push(mark(name, [all.high[0], mid[1] + side * size[1] / 3.0, all.low[2] + size[2] * 0.4], None, What::Lamp));
    }
    out
}

fn seat(role: Sits, at: [f32; 3], all: &Shaped, like: &str) -> What {
    let from = if at[1] >= all.middle()[1] - 1e-4 { Side::Left } else { Side::Right };
    What::Seat(Seat { role, enter: Some(beside(at, all, from)), from: Some(from), reach: REACH, moves_like: Some(like.to_owned()) })
}

/// Where a person stands on the ground to get in a seat at `at` from `side`.
pub fn beside(at: [f32; 3], all: &Shaped, side: Side) -> [f32; 3] {
    match side {
        Side::Left => [at[0], all.high[1] + BESIDE, 0.0],
        Side::Right => [at[0], all.low[1] - BESIDE, 0.0],
        Side::Back => [all.low[0] - BESIDE, at[1], 0.0],
        Side::Front => [all.high[0] + BESIDE, at[1], 0.0],
        Side::Top => [at[0], at[1], all.high[2]],
    }
}

/// The side of `all` that `at` is nearest, for a way in dragged there.
pub fn side_of(at: [f32; 3], all: &Shaped) -> Side {
    if at[2] > all.high[2] * 0.9 {
        return Side::Top;
    }
    let out = [
        (at[1] - all.high[1], Side::Left),
        (all.low[1] - at[1], Side::Right),
        (all.low[0] - at[0], Side::Back),
        (at[0] - all.high[0], Side::Front),
    ];
    out.into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).map_or(Side::Left, |o| o.1)
}

/// Puts every mark where the model says, in place of what was there.
pub fn set(asset: &mut Asset, parts: &[Shaped]) {
    asset.physics.marks = guess(asset, parts);
    asset.physics.way = Way::Ai;
    asset.physics.copied_from = None;
}

/// Adds only what is missing, and moves nothing a person put there.
pub fn fill(asset: &mut Asset, parts: &[Shaped]) {
    let same = |a: &Mark, b: &Mark| {
        a.name == b.name
            || match (&a.what, &b.what) {
                (What::Wheel(_), What::Wheel(_)) => a.on.is_some() && a.on == b.on,
                (What::Seat(x), What::Seat(y)) => x.role == y.role,
                (What::Balance, What::Balance) => true,
                _ => false,
            }
    };
    for new in guess(asset, parts) {
        if !asset.physics.marks.iter().any(|m| same(m, &new)) {
            asset.physics.marks.push(new);
        }
    }
}

/// Puts a way in beside the seat called `name`; false when it is no seat.
pub fn way_in(asset: &mut Asset, parts: &[Shaped], name: &str) -> bool {
    let Some(all) = whole(parts) else { return false };
    let Some(m) = asset.physics.marks.iter_mut().find(|m| m.name == name) else { return false };
    let at = m.at;
    let What::Seat(s) = &mut m.what else { return false };
    let side = s.from.unwrap_or(if at[1] >= all.middle()[1] { Side::Left } else { Side::Right });
    (s.from, s.enter) = (Some(side), Some(beside(at, &all, side)));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::doc::{Part, Start};
    use crate::steps::{State, StepId, steps};

    fn truck() -> (Asset, Vec<Shaped>) {
        let mut asset = Asset::new("truck", Kind::Vehicle, Start::Scratch).unwrap();
        let mut parts = vec![Shaped { name: "body".into(), low: [-0.8, -0.3, 0.1], high: [0.8, 0.3, 0.7] }];
        for (name, x, y) in [("wheel_fl", 0.5, 0.3), ("wheel_fr", 0.5, -0.3), ("wheel_bl", -0.5, 0.3), ("wheel_br", -0.5, -0.3)] {
            parts.push(Shaped { name: name.into(), low: [x - 0.15, y - 0.05, 0.0], high: [x + 0.15, y + 0.05, 0.3] });
        }
        asset.model.parts = parts.iter().map(|p| Part { name: p.name.clone(), role: crate::shape::role(&p.name), pivot: p.middle() }).collect();
        (asset, parts)
    }

    #[test]
    fn a_truck_stands_and_can_be_driven_from_the_first_guess() {
        let (mut asset, parts) = truck();
        set(&mut asset, &parts);
        asset.check().unwrap();
        let wheels: Vec<_> = asset.physics.wheels().map(|(m, w)| (m.name.clone(), w.radius, w.steers)).collect();
        assert_eq!(wheels.len(), 4);
        assert!((wheels[0].1 - 0.15).abs() < 1e-5 && wheels[0].2 == STEERS && wheels[2].2 == 0.0);
        let physics = steps(&asset, None).into_iter().find(|s| s.id == StepId::Physics).unwrap();
        assert_eq!(physics.state, State::Done, "{physics:?}");
        assert_eq!(asset.physics.seats().next().unwrap().1.from, Some(Side::Left));
    }

    #[test]
    fn filling_in_moves_nothing_a_person_placed() {
        let (mut asset, parts) = truck();
        set(&mut asset, &parts);
        asset.physics.marks.retain(|m| m.name != "wheel_br");
        asset.physics.marks[0].at = [0.6, 0.31, 0.15];
        let before = asset.physics.marks.clone();
        fill(&mut asset, &parts);
        assert_eq!(asset.physics.marks[..before.len()], before[..]);
        assert_eq!(asset.physics.wheels().count(), 4);
    }

    #[test]
    fn a_hovering_one_is_held_up_and_a_way_in_goes_on_its_side() {
        let (mut asset, parts) = truck();
        asset.physics.drive = Drive::Hover;
        set(&mut asset, &parts);
        assert_eq!(asset.physics.lifts(), 4);
        for m in &mut asset.physics.marks {
            if let What::Seat(s) = &mut m.what {
                (s.enter, s.from) = (None, Some(Side::Right));
            }
        }
        assert!(way_in(&mut asset, &parts, "driver") && !way_in(&mut asset, &parts, "balance"));
        let enter = asset.physics.seats().next().unwrap().1.enter.unwrap();
        assert!(enter[1] < -0.3 && enter[2] == 0.0);
        assert_eq!(side_of(enter, &whole(&parts).unwrap()), Side::Right);
        assert!(guess(&asset, &[]).is_empty());
    }
}
