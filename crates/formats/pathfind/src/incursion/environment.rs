//! Shared player paths. Only the last four outbound stations use a packed
//! AI flight. The approach, return and lower entrance are independent.
use super::profile;

type Point = [f32; 3];

#[derive(Debug)]
pub struct Route {
    pub outbound: Vec<Point>,
    pub back: Vec<Point>,
    pub intel: Vec<Point>,
    pub drive: Vec<Point>,
}

/// Translate and mirror once. The host compares the received route with
/// this solution before allowing the encounter to own a squad.
pub fn route(index: u8, y: i32) -> Option<Route> {
    if !(1..=4).contains(&index) {
        return None;
    }
    let (turn, floor, rise) = profile(y)?;
    let origin = 224. + 256. * f32::from(index - 1);
    let s = y.signum() as f32;
    let v = y.unsigned_abs() as f32;
    let top = floor + rise;
    let p = |x, depth, z| [origin + x, s * depth, z];
    let deck = p(turn + 54., v, top);
    let (mut outbound, mut back, mut intel, drive) = match y.unsigned_abs() {
        // Drop through the ravine, emerge under the upstream shelf.
        48 => (
            vec![
                p(104., 0., 4.),
                p(88., 0., 4.),
                p(88., 6., 4.),
                p(88., 44., floor),
                p(88., v, floor),
            ],
            vec![
                deck,
                p(160., v, top),
                p(160., 44., top),
                p(160., 12., 4.),
                p(160., 0., 4.),
            ],
            vec![
                p(128., 0., 4.),
                p(128., 6., 4.),
                p(128., 42., floor),
                p(148., 42., floor),
            ],
            vec![],
        ),
        // Leave the vehicle on the pier. A separate bridge returns along
        // the seaward side of the tower, past the foot of the ascent.
        56 => (
            vec![p(122., 38., 4.), p(122., v, floor)],
            vec![
                deck,
                p(182., v, top),
                p(182., 66., top),
                p(180., 66., top),
                p(146., 66., floor),
                p(108., 66., floor),
                p(108., 48., floor),
                p(122., 48., floor),
            ],
            vec![p(122., 48., floor), p(180., 48., floor)],
            vec![p(122., 0., 4.), p(122., 38., 4.)],
        ),
        // Double back through the cave, cross between the two spires,
        // then descend through the service basement on the eastern face.
        62 => (
            vec![
                p(112., 0., 4.),
                p(112., 22., 4.),
                p(82., 22., 4.),
                p(82., 42., floor),
                p(82., v, floor),
            ],
            vec![
                deck,
                p(156., v, top),
                p(156., 56., top),
                p(156., 28., floor),
                p(156., 12., 4.),
                p(156., 0., 4.),
            ],
            vec![
                p(120., 0., 4.),
                p(120., 22., 4.),
                p(120., 48., floor),
                p(148., 48., floor),
            ],
            vec![],
        ),
        _ => return None,
    };
    back.push(outbound[0]);
    intel.insert(0, outbound[0]);
    intel.extend([
        p(turn + 54., v, floor + 0.03),
        p(turn + 60., v + 3.5, floor + 0.03),
    ]);
    outbound.extend([
        p(turn, v, floor),
        p(turn + 6., v, floor),
        p(turn + 42., v, top),
        deck,
    ]);
    Some(Route {
        outbound,
        back,
        intel,
        drive,
    })
}
