//! The air's one or two fogs as a gradient by distance: a stop in the colour
//! of each, where it is full. A stop that goes in is a second fog, and one
//! that is taken out is a fog less.

use key_curves::{Curve, Key, Keyed};
use sky_edit::{Ramp, Ramps};

/// Two stops are never nearer than this, in world units.
const APART: f64 = 0.05;

/// The fogs there are, the nearer one to be full first, and whether they are
/// the other way round in the air.
fn in_order(ramps: &Ramps) -> (Vec<Ramp>, bool) {
    let mut all: Vec<Ramp> = ramps.near.into_iter().chain(ramps.beyond).collect();
    let turned = all.len() == 2 && all[0].full > all[1].full;
    if turned {
        all.reverse();
    }
    (all, turned)
}

/// The gradient a pane shows. Clear air has none.
pub(super) fn of(ramps: &Ramps) -> Option<Keyed<[f32; 3]>> {
    let mut keys: Vec<Key<[f32; 3]>> = in_order(ramps).0.iter().map(|r| Key::new(f64::from(r.full), r.colour)).collect();
    if let [first, second] = &mut keys[..] {
        second.at = second.at.max(first.at + APART);
    }
    Curve::new(keys).ok().map(Keyed::Curve)
}

/// The air with the gradient a pane changed. `None` for what an air cannot
/// have: no stop, or a third.
pub(super) fn back(ramps: &Ramps, was: &Keyed<[f32; 3]>, now: &Keyed<[f32; 3]>) -> Option<Ramps> {
    let (all, turned) = in_order(ramps);
    let (was, now) = (was.curve()?.keys(), now.curve()?.keys());
    let at = |mut fog: Ramp, was: &Key<[f32; 3]>, now: &Key<[f32; 3]>| {
        fog.colour = now.value;
        if now.at != was.at {
            fog.full = now.at as f32;
            fog.starts = fog.starts.min(fog.full * 0.95).max(0.0);
        }
        fog
    };
    match (&all[..], was, now) {
        ([only], [a], [b]) => {
            let to = Some(at(*only, a, b));
            Some(if ramps.near.is_some() { Ramps { near: to, ..*ramps } } else { Ramps { beyond: to, ..*ramps } })
        }
        ([first, second], [a, b], [x, y]) => {
            // One was dragged past the other: each keeps its own.
            let past = a.value != b.value && x.value == b.value && y.value == a.value;
            let [x, y] = if past { [y, x] } else { [x, y] };
            let (one, two) = (at(*first, a, x), at(*second, b, y));
            let (near, beyond) = if turned { (two, one) } else { (one, two) };
            Some(Ramps { near: Some(near), beyond: Some(beyond) })
        }
        ([first, second], [a, _], [left]) => {
            let kept = if left.at == a.at { *first } else { *second };
            Some(Ramps { near: Some(kept), beyond: None })
        }
        ([only], [a], [x, y]) => Some(if x.at == a.at {
            let beyond = Ramp { colour: y.value, starts: only.full, full: y.at as f32, thickest: 0.5 };
            Ramps { near: Some(*only), beyond: Some(beyond) }
        } else {
            let full = x.at as f32;
            let near = Ramp { colour: x.value, starts: only.starts.min(full * 0.5), full, thickest: only.thickest * 0.5 };
            Ramps { near: Some(near), beyond: Some(Ramp { starts: only.starts.max(full), ..*only }) }
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [f32; 3] = [0.4, 0.1, 0.1];
    const BLUE: [f32; 3] = [0.1, 0.1, 0.4];
    const NEAR: Ramp = Ramp { colour: RED, starts: 5.0, full: 100.0, thickest: 0.6 };
    const FAR: Ramp = Ramp { colour: BLUE, starts: 90.0, full: 400.0, thickest: 0.9 };
    const BOTH: Ramps = Ramps { near: Some(NEAR), beyond: Some(FAR) };

    fn curve(keys: &[(f64, [f32; 3])]) -> Keyed<[f32; 3]> {
        Keyed::Curve(Curve::new(keys.iter().map(|(at, v)| Key::new(*at, *v)).collect()).unwrap())
    }

    #[test]
    fn stops_that_stay_change_nothing_and_a_dragged_one_moves_its_fog() {
        let was = of(&BOTH).unwrap();
        assert_eq!(back(&BOTH, &was, &was), Some(BOTH));
        let to = back(&BOTH, &was, &curve(&[(100.0, RED), (300.0, BLUE)])).unwrap();
        assert_eq!(to, Ramps { near: Some(NEAR), beyond: Some(Ramp { full: 300.0, ..FAR }) });
        let past = back(&BOTH, &was, &curve(&[(400.0, BLUE), (500.0, RED)])).unwrap();
        assert_eq!(past, Ramps { near: Some(Ramp { full: 500.0, ..NEAR }), beyond: Some(FAR) }, "each keeps its colour");
        let still = back(&past, &of(&past).unwrap(), &of(&past).unwrap()).unwrap();
        assert_eq!(still, past, "the other way round it is the same two");
    }

    #[test]
    fn a_stop_put_in_is_a_second_fog_and_one_taken_out_a_fog_less() {
        let one = Ramps { near: Some(NEAR), beyond: None };
        let was = of(&one).unwrap();
        let far = back(&one, &was, &curve(&[(100.0, RED), (250.0, BLUE)])).unwrap();
        assert_eq!((far.near, far.beyond.map(|b| (b.starts, b.full, b.colour))), (Some(NEAR), Some((100.0, 250.0, BLUE))));
        let near = back(&one, &was, &curve(&[(40.0, BLUE), (100.0, RED)])).unwrap();
        assert_eq!((near.near.map(|n| n.full), near.beyond.map(|b| (b.colour, b.full))), (Some(40.0), Some((RED, 100.0))));
        let both = of(&BOTH).unwrap();
        assert_eq!(back(&BOTH, &both, &curve(&[(400.0, BLUE)])), Some(Ramps { near: Some(FAR), beyond: None }));
        assert_eq!(back(&BOTH, &both, &curve(&[(100.0, RED), (200.0, RED), (400.0, BLUE)])), None, "the game has two");
        assert!(of(&Ramps::default()).is_none());
    }
}
