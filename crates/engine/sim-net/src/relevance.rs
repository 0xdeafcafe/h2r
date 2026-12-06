//! An entity's relevance to one viewing machine (`0xaa4d0`): 1 for the
//! viewer's own unit, else a linear falloff with the distance to the
//! nearest of the viewer's players, raised to the aim floor for a biped or
//! vehicle inside a player's aim cone. Exact against the lifted body
//! (`sim_bridge::net_diff`): the nearest distance squared is single
//! precision, the cone test's direction double then single, as retail's
//! SSE and x87 halves are.

use crate::tuning::NetTuning;

/// One of the viewing machine's players (retail: a `0x24`-byte row from
/// `view + 0x14`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewerPlayer {
    /// `+0x00`: the player's unit's entity handle.
    pub unit: u32,
    /// `+0x04`: where the player looks from.
    pub position: [f32; 3],
    /// `+0x10`: the player's facing, unit length.
    pub forward: [f32; 3],
    /// `+0x1c`: the zoom level; 0 and 1 pick a cone, `0xff` is none, any
    /// other level takes a cone of 1 and leaves the floor as it is.
    pub zoom: u8,
}

/// Where an entity is, as the relevance test sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// The entity's object's origin (`0xb9dd0`).
    pub position: [f32; 3],
    /// The object is a biped or a vehicle (object types 0 and 1), so the
    /// aim cone applies.
    pub aimable: bool,
}

/// One entity to rate: its handle, and its place when its type has one
/// (the type's `+0x1c` virtual), its handle is live and it has an object.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub handle: u32,
    pub place: Option<Place>,
}

/// The result, and whether it came from the viewer's own unit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Relevance {
    pub value: f32,
    pub own: bool,
}

/// `0xaa4d0` over `targets` (retail passes one) within `range`.
// The negated comparisons are retail's NaN handling, kept on purpose.
#[allow(clippy::neg_cmp_op_on_partial_ord)]
pub fn relevance(t: &NetTuning, targets: &[Target], range: f32, viewer: &[ViewerPlayer]) -> Relevance {
    // Each (target, player) pair tests ownership first and returns on the
    // first match; what earlier pairs gathered is then unused.
    if targets.iter().any(|e| viewer.iter().any(|p| p.unit == e.handle)) {
        return Relevance { value: 1.0, own: true };
    }
    let mut nearest = t.far;
    let mut floor = 0.0f32;
    let mut aimed = false;
    for e in targets {
        if e.handle == u32::MAX {
            continue;
        }
        let Some(place) = e.place else { continue };
        for p in viewer {
            let o = place.position;
            let dx = p.position[0] - o[0];
            let dy = p.position[1] - o[1];
            let dz = p.position[2] - o[2];
            let d2 = (dz * dz + dy * dy) + dx * dx;
            if nearest > d2 {
                nearest = d2;
            }
            if !place.aimable || p.zoom == 0xff {
                continue;
            }
            // x87 under the game's 53-bit control word: double, stored single.
            // The z difference stays on the stack: it multiplies its own
            // stored single, where x and y are reloaded singles squared.
            let ax = (f64::from(o[0]) - f64::from(p.position[0])) as f32;
            let ay = (f64::from(o[1]) - f64::from(p.position[1])) as f32;
            let az_held = f64::from(o[2]) - f64::from(p.position[2]);
            let az = az_held as f32;
            let (ax64, ay64) = (f64::from(ax), f64::from(ay));
            let dist64 = ((az_held * f64::from(az) + ay64 * ay64) + ax64 * ax64).sqrt();
            if f64::from(t.epsilon) > dist64.abs() {
                continue;
            }
            let dist = dist64 as f32;
            if dist == 0.0 {
                continue;
            }
            let inv = 1.0f32 / dist;
            let (ux, uy, uz) = (inv * ax, ay * inv, az * inv);
            let cone = match p.zoom as i8 {
                0 => {
                    floor = t.aim.floor[0];
                    t.aim.cone[0]
                }
                1 => {
                    floor = t.aim.floor[1];
                    t.aim.cone[1]
                }
                _ => 1.0,
            };
            let dot = (p.forward[2] * uz + p.forward[1] * uy) + p.forward[0] * ux;
            if dot >= cone {
                aimed = true;
            }
        }
    }
    let mut value = 0.0f32;
    if range > 0.0 {
        let r = (f64::from(range) - f64::from(nearest).sqrt()) / f64::from(range);
        // `fcomip` against 0: a NaN is kept, as retail keeps it.
        if !(0.0 > r) {
            value = r as f32;
        }
    }
    if aimed && !(value > floor) {
        value = floor;
    }
    Relevance { value, own: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(at: [f32; 3], forward: [f32; 3], zoom: u8) -> ViewerPlayer {
        ViewerPlayer { unit: 7, position: at, forward, zoom }
    }

    fn target(at: [f32; 3], aimable: bool) -> Target {
        Target { handle: 3, place: Some(Place { position: at, aimable }) }
    }

    const T: NetTuning = NetTuning::RETAIL;

    #[test]
    fn the_viewers_own_unit_is_fully_relevant() {
        let mut own = target([500.0, 0.0, 0.0], false);
        own.handle = 7;
        let r = relevance(&T, &[own], 100.0, &[player([0.0; 3], [1.0, 0.0, 0.0], 0xff)]);
        assert_eq!(r, Relevance { value: 1.0, own: true });
    }

    #[test]
    fn relevance_falls_linearly_to_zero_at_the_range() {
        let v = [player([0.0; 3], [0.0, 1.0, 0.0], 0xff)];
        assert_eq!(relevance(&T, &[target([25.0, 0.0, 0.0], false)], 100.0, &v).value, 0.75);
        assert_eq!(relevance(&T, &[target([150.0, 0.0, 0.0], false)], 100.0, &v).value, 0.0);
        assert_eq!(relevance(&T, &[target([1.0, 0.0, 0.0], false)], 0.0, &v).value, 0.0);
    }

    #[test]
    fn a_target_in_the_cone_gets_the_floor() {
        let v = [player([0.0; 3], [1.0, 0.0, 0.0], 0)];
        let far = target([95.0, 0.0, 0.0], true);
        assert_eq!(relevance(&T, &[far], 100.0, &v).value, 0.95);
        let zoomed = [player([0.0; 3], [1.0, 0.0, 0.0], 1)];
        assert_eq!(relevance(&T, &[far], 100.0, &zoomed).value, 1.0);
        // Off the cone, or not a biped or vehicle: distance only.
        let off = target([0.0, 95.0, 0.0], true);
        assert!((relevance(&T, &[off], 100.0, &v).value - 0.05).abs() < 1e-6);
        let item = target([95.0, 0.0, 0.0], false);
        assert!((relevance(&T, &[item], 100.0, &v).value - 0.05).abs() < 1e-6);
    }

    #[test]
    fn the_nearest_player_counts() {
        let v = [player([90.0, 0.0, 0.0], [0.0, 0.0, 1.0], 0xff), player([0.0; 3], [0.0, 0.0, 1.0], 0xff)];
        assert_eq!(relevance(&T, &[target([100.0, 0.0, 0.0], false)], 100.0, &v).value, 0.9);
    }
}
