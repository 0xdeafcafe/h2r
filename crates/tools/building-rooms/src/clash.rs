//! Whether a piece runs through those that stand there: an edge of one goes
//! well through a face of the other, or the two lie on each other.

use building_kit::Library;
use building_kit::geom::{Transform, Vec3, add, cross, dot, length, scale, sub};
use building_kit::modules::Module;

use crate::stood::{Stand, Stood, faces, is_near};

/// An edge may go this far through a face: levels let a wall's end stand in
/// the next wall.
const THROUGH: f32 = 0.15;
/// Two faces nearer than this, seen from one side, are one.
const FLAT: f32 = 0.02;
/// How much of a piece may lie on another.
const OVER: f32 = 0.05;

type Face = [Vec3; 3];

fn bounds(face: &Face) -> [Vec3; 2] {
    let of = |pick: fn(f32, f32) -> f32| {
        std::array::from_fn(|k| pick(pick(face[0][k], face[1][k]), face[2][k]))
    };
    [of(f32::min), of(f32::max)]
}

/// Twice its area, towards the side it shows.
fn normal([a, b, c]: &Face) -> Vec3 {
    cross(sub(*b, *a), sub(*c, *a))
}

/// Whether a place on a face's plane is in the face.
fn is_in([a, b, c]: &Face, n: Vec3, p: Vec3) -> bool {
    let left = |from: Vec3, to: Vec3| dot(cross(sub(to, from), sub(p, from)), n) > 0.0;
    left(*a, *b) && left(*b, *c) && left(*c, *a)
}

/// Whether an edge of `a` goes well through `b`.
fn pierces(a: &Face, b: &Face) -> bool {
    let n = normal(b);
    let long = length(n);
    if long <= 1e-6 {
        return false;
    }
    let off = a.map(|p| dot(sub(p, b[0]), n) / long);
    (0..3).any(|i| {
        let (from, to) = (off[i], off[(i + 1) % 3]);
        if from * to >= 0.0 {
            return false;
        }
        let d = sub(a[(i + 1) % 3], a[i]);
        let t = from / (from - to);
        let way = length(d);
        // Well through, both by the way it goes and by how deep it ends up.
        let is_well = t * way > THROUGH && (1.0 - t) * way > THROUGH && from.abs().min(to.abs()) > THROUGH;
        is_well && is_in(b, n, add(a[i], scale(d, t)))
    })
}

/// Whether the middle of `a` lies on `b`, both seen from the same side.
fn lies_on(a: &Face, b: &Face) -> bool {
    let (na, nb) = (normal(a), normal(b));
    let (la, lb) = (length(na), length(nb));
    if la <= 1e-6 || lb <= 1e-6 || dot(na, nb) < 0.99 * la * lb {
        return false;
    }
    let middle = scale(add(add(a[0], a[1]), a[2]), 1.0 / 3.0);
    (dot(sub(middle, b[0]), nb) / lb).abs() < FLAT && is_in(b, nb, middle)
}

fn runs_into(own: &[Face], reach: &[Vec3; 2], area: f32, stand: &Stand) -> bool {
    if !is_near(reach, &stand.bounds, 0.0) {
        return false;
    }
    let near = |faces: &[Face], of: &[Vec3; 2]| -> Vec<(Face, [Vec3; 2])> {
        let all = faces.iter().map(|f| (*f, bounds(f)));
        all.filter(|(_, b)| is_near(b, of, FLAT)).collect()
    };
    let (mine, theirs) = (near(own, &stand.bounds), near(&stand.faces, reach));
    let mut over = 0.0;
    for (a, around) in &mine {
        for (b, _) in theirs.iter().filter(|(_, b)| is_near(around, b, FLAT)) {
            if pierces(a, b) || pierces(b, a) {
                return true;
            }
            if lies_on(a, b) {
                over += 0.5 * length(normal(a));
                break;
            }
        }
    }
    over > OVER * area
}

/// Whether `module` at `at` runs through a piece that stands there.
pub fn is_blocked(stood: &Stood, module: &Module, at: &Transform) -> bool {
    let own = faces(module, at);
    let mut reach = building_kit::geom::EMPTY;
    own.iter().flatten().for_each(|p| building_kit::geom::grow(&mut reach, *p));
    stood.stands.iter().any(|s| runs_into(&own, &reach, module.area, s))
}

/// The same for a module by its place in `library`.
pub fn is_blocked_at(stood: &Stood, library: &Library, module: usize, at: &Transform) -> bool {
    is_blocked(stood, &library.modules[module], at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{begun, had, library};

    const FLOOR: Face = [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [0.0, 4.0, 0.0]];

    #[test]
    fn a_face_through_another_is_seen_and_one_beside_it_is_not() {
        let through = [[1.0, 1.0, -1.0], [1.2, 1.0, 1.0], [1.0, 1.5, 1.0]];
        assert!(pierces(&through, &FLOOR));
        let on = through.map(|[x, y, z]| [x, y, z + 1.0]);
        assert!(!pierces(&on, &FLOOR));
        let beside = through.map(|[x, y, z]| [x + 9.0, y, z]);
        assert!(!pierces(&beside, &FLOOR));
        assert!(lies_on(&FLOOR, &FLOOR));
        let back = [FLOOR[0], FLOOR[2], FLOOR[1]];
        assert!(!lies_on(&back, &FLOOR));
    }

    #[test]
    fn a_piece_cannot_stand_twice_and_its_neighbour_can_stand_beside_it() {
        let library = library();
        let building = begun(&library);
        let stood = Stood::new(&building, &library).unwrap();
        let first = &building.pieces[0];
        let module = library.module(&first.module).unwrap();
        assert!(is_blocked(&stood, module, &first.at));
        let key = stood.open(&building)[0].key;
        let (id, at) = had(&stood.target(&library, key).unwrap());
        assert!(!is_blocked(&stood, library.module(&id).unwrap(), &at));
    }
}
