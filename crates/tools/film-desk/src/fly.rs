//! Moving a camera by hand: round what it looks at, nearer, to the side.

use short_film::{Camera, Person, Vec3};

/// The nearest and the furthest a camera is from what it looks at.
const FAR: [f64; 2] = [0.15, 80.0];
/// How near straight up or down it looks, in radians.
const STEEP: f64 = 1.5;

fn apart(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|n| a[n] - b[n])
}

/// `v` as how long it is, which way round and how steep.
fn angles(v: Vec3) -> [f64; 3] {
    let flat = v[0].hypot(v[1]);
    [flat.hypot(v[2]), v[1].atan2(v[0]), v[2].atan2(flat)]
}

fn way([long, round, steep]: [f64; 3]) -> Vec3 {
    [long * steep.cos() * round.cos(), long * steep.cos() * round.sin(), long * steep.sin()]
}

/// Round what it looks at: to the right and down, in radians of the drag.
pub fn orbit(camera: Camera, [right, down]: [f64; 2]) -> Camera {
    let [long, round, steep] = angles(apart(camera.position, camera.target));
    let back = way([long, round - right, (steep + down).clamp(-STEEP, STEEP)]);
    Camera { position: std::array::from_fn(|n| camera.target[n] + back[n]), ..camera }
}

/// So many times nearer to what it looks at.
pub fn nearer(camera: Camera, times: f64) -> Camera {
    let [long, round, steep] = angles(apart(camera.position, camera.target));
    let back = way([(long / times.max(1e-3)).clamp(FAR[0], FAR[1]), round, steep]);
    Camera { position: std::array::from_fn(|n| camera.target[n] + back[n]), ..camera }
}

/// To the right and up, in shares of the picture's height, as far as what it
/// looks at goes by.
pub fn slide(camera: Camera, [right, up]: [f64; 2]) -> Camera {
    let to = apart(camera.target, camera.position);
    let [long, round, steep] = angles(to);
    let high = 2.0 * long * (camera.fov.to_radians() * 0.5).tan();
    let side = [round.sin(), -round.cos(), 0.0];
    let over = [-steep.sin() * round.cos(), -steep.sin() * round.sin(), steep.cos()];
    let by: Vec3 = std::array::from_fn(|n| (side[n] * right + over[n] * up) * high);
    Camera { position: std::array::from_fn(|n| camera.position[n] + by[n]), target: std::array::from_fn(|n| camera.target[n] + by[n]), ..camera }
}

/// Before somebody's face, who stands at `at`.
pub fn before_face(person: &Person, at: Vec3) -> Camera {
    let target = [at[0], at[1], at[2] + person.head_height];
    let ahead = way([person.head_height * 0.9, person.place.facing, 0.05]);
    Camera { position: std::array::from_fn(|n| target[n] + ahead[n]), target, roll: 0.0, fov: 26.0, focus: None, shake: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAMERA: Camera = Camera { position: [0.0, -2.0, 0.5], target: [0.0, 0.0, 0.5], roll: 0.0, fov: 40.0, focus: None, shake: None };

    fn far(camera: Camera) -> f64 {
        angles(apart(camera.position, camera.target))[0]
    }

    #[test]
    fn it_goes_round_and_keeps_its_distance() {
        let round = orbit(CAMERA, [0.7, 0.3]);
        assert!((far(round) - 2.0).abs() < 1e-9 && round.target == CAMERA.target);
        assert!(round.position[2] > 0.5 && round.position[0] < 0.0, "a drag down looks from above, and one to the right goes round to the left");
        let over = orbit(CAMERA, [0.0, 100.0]);
        assert!(over.position[2] < 2.5, "never straight down, where there is no way round");
    }

    #[test]
    fn nearer_stops_before_what_it_looks_at() {
        assert!((far(nearer(CAMERA, 2.0)) - 1.0).abs() < 1e-9);
        assert!((far(nearer(CAMERA, 1e9)) - FAR[0]).abs() < 1e-9);
    }

    #[test]
    fn a_slide_takes_what_it_looks_at_along() {
        let slid = slide(CAMERA, [1.0, 0.0]);
        assert!((far(slid) - 2.0).abs() < 1e-9);
        assert!(slid.position[0] > 1.0 && slid.position[2] == 0.5, "right of the picture is +x when it looks along +y");
    }
}
