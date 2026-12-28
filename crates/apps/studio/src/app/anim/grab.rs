//! What a handle over the picture or a point of a curve does to a clip's
//! keys: a bone's place in the model back to its own turn and place, a
//! turn as the three angles a person reads, and a curve through them.
//! Pure over [`AnimDoc`]; the Clip and the Rig screens and `clip.*` use it.

use anim_edit::turn::{conj, hamilton, unit};
use anim_edit::{AnimDoc, Gesture, Interp, Key, angles_near, angles_to_rotation, rotation_to_angles};
use scenario_edit::geometry;
use tags::anim_keys::Kind;
use tags::anim_sample::Mat4;

use super::PoseNode;

/// The world matrix has only rigid transforms and uniform scale. Invert the
/// parent basis directly so a gizmo edits the child in its own local space.
pub(crate) fn parent_local(world: [f32; 16], parent: Option<Mat4>) -> Result<[f32; 16], String> {
    let Some(parent) = parent else {
        return Ok(world);
    };
    let xyz = |c: [f32; 4]| [c[0], c[1], c[2]];
    let [x, y, z, pos] = parent.map(xyz);
    let scale2 = geometry::dot(x, x);
    if !(scale2 > 0.0 && scale2.is_finite()) {
        return Err("The parent has a degenerate scale".to_owned());
    }
    let mut local = world;
    for c in 0..4 {
        let start = 4 * c;
        let mut v = [world[start], world[start + 1], world[start + 2]];
        if c == 3 {
            v = geometry::sub(v, pos);
        }
        for (r, axis) in [x, y, z].into_iter().enumerate() {
            local[start + r] = geometry::dot(axis, v) / scale2;
        }
    }
    Ok(local)
}

/// Convert an orthonormal basis using its largest quaternion component,
/// which remains well-conditioned even for a half-turn or at Euler lock.
pub(crate) fn matrix_rotation([x, y, z]: [[f32; 3]; 3], scale: f32) -> [f32; 4] {
    let [[xx, xy, xz], [yx, yy, yz], [zx, zy, zz]] = [x, y, z].map(|c| c.map(|v| v / scale));
    let candidates = [
        1.0 + xx - yy - zz,
        1.0 - xx + yy - zz,
        1.0 - xx - yy + zz,
        1.0 + xx + yy + zz,
    ];
    let i = (0..4)
        .max_by(|&a, &b| candidates[a].total_cmp(&candidates[b]))
        .expect("four components");
    let largest = candidates[i].sqrt() * 0.5;
    let d = 4.0 * largest;
    match i {
        0 => [largest, (xy + yx) / d, (xz + zx) / d, (yz - zy) / d],
        1 => [(xy + yx) / d, largest, (yz + zy) / d, (zx - xz) / d],
        2 => [(xz + zx) / d, (yz + zy) / d, largest, (xy - yx) / d],
        _ => [(yz - zy) / d, (zx - xz) / d, (xy - yx) / d, largest],
    }
}

/// The value a key holds for the bone's own matrix `local`. An overlay's is
/// relative to the clip under it, `base`.
pub(crate) fn key_value(kind: Kind, local: [f32; 16], base: Option<&PoseNode>) -> Result<[f32; 4], String> {
    if kind == Kind::Translation {
        let delta = base.map_or([0.0; 3], |base| base.translation);
        return Ok([local[12] - delta[0], local[13] - delta[1], local[14] - delta[2], 0.0]);
    }
    let x = [local[0], local[1], local[2]];
    let y = [local[4], local[5], local[6]];
    let z = [local[8], local[9], local[10]];
    let sign = geometry::dot(x, geometry::cross(y, z)).signum();
    let scale = geometry::dot(x, x).sqrt() * sign;
    if !scale.is_finite() || scale == 0.0 {
        return Err("The node has a degenerate scale".to_owned());
    }
    if kind == Kind::Scale {
        return Ok([scale / base.map_or(1.0, |base| base.scale), 0.0, 0.0, 0.0]);
    }
    let q = matrix_rotation([x, y, z], scale);
    Ok(base.map_or(q, |base| hamilton(conj(base.rotation), q)))
}

/// Store the same local channel as an RPC key.
pub(crate) fn key_gizmo(
    doc: &mut AnimDoc,
    node: usize,
    kind: Kind,
    frame: usize,
    local: [f32; 16],
    base: Option<&PoseNode>,
    gesture: Option<Gesture>,
) -> Result<bool, String> {
    let value = key_value(kind, local, base)?;
    doc.set_key_during_gesture(node, kind, frame, value, None, gesture)
}

/// `keys` with every one changed as `was` was to become `now`: how a bone is
/// turned, moved or sized for the whole of a clip.
pub(crate) fn shifted(kind: Kind, keys: &[Key], was: [f32; 4], now: [f32; 4]) -> Vec<Key> {
    let turn = unit(hamilton(now, conj(was)));
    let by = if was[0].abs() > 1e-6 { now[0] / was[0] } else { 1.0 };
    let one = |k: &Key| match kind {
        Kind::Rotation => Key { value: unit(hamilton(turn, k.value)), tangent: hamilton(turn, k.tangent), ..*k },
        Kind::Translation => Key { value: std::array::from_fn(|i| k.value[i] + now[i] - was[i]), ..*k },
        Kind::Scale => Key { value: k.value.map(|v| v * by), tangent: k.tangent.map(|v| v * by), ..*k },
    };
    keys.iter().map(one).collect()
}

/// How many numbers a person sees of a channel: X, Y and Z, or one.
pub(crate) fn axes(kind: Kind) -> usize {
    if kind == Kind::Scale { 1 } else { 3 }
}

/// A key's value as a person reads it: a turn as degrees about X, Y and Z,
/// on the side of `previous`, and the others as they are.
pub(crate) fn shown(kind: Kind, value: [f32; 4], previous: Option<[f32; 3]>) -> [f32; 3] {
    if kind == Kind::Rotation {
        let flip = |[z, y, x]: [f32; 3]| [x, y, z];
        flip(previous.map_or_else(|| rotation_to_angles(value), |prev| angles_near(value, flip(prev))))
    } else {
        [value[0], value[1], value[2]]
    }
}

/// The value a key holds for what a person typed.
pub(crate) fn stored(kind: Kind, [x, y, z]: [f32; 3]) -> [f32; 4] {
    match kind {
        Kind::Rotation => angles_to_rotation([z, y, x]),
        Kind::Translation => [x, y, z, 0.0],
        Kind::Scale => [x, 0.0, 0.0, 0.0],
    }
}

/// Points along the clip for a curve, beside its keys.
const POINTS: usize = 192;

/// The channel as a curve: frames and what is shown at each, with every key
/// and both sides of a step.
pub(crate) fn curve(doc: &AnimDoc, node: usize, kind: Kind) -> Vec<(f32, [f32; 3])> {
    let last = (doc.frames() - 1) as f32;
    let mut frames: Vec<_> = (0..=POINTS).map(|f| last * f as f32 / POINTS as f32).collect();
    let keys = doc.keys(node, kind);
    frames.extend(keys.iter().map(|k| k.frame as f32));
    for pair in keys.windows(2) {
        let [a, b] = [pair[0].frame as f32, pair[1].frame as f32];
        match pair[0].interp {
            Interp::Step => frames.push(b - 1.0 / 64.0),
            Interp::Smooth => frames.extend([a + (b - a) / 3.0, b - (b - a) / 3.0]),
            Interp::Linear => {}
        }
    }
    frames.sort_unstable_by(f32::total_cmp);
    frames.dedup();
    let mut points = Vec::with_capacity(frames.len());
    let mut previous = None;
    for frame in frames {
        if let Some(value) = doc.value_at(node, kind, frame) {
            let value = shown(kind, value, previous);
            points.push((frame, value));
            previous = Some(value);
        }
    }
    points
}

/// What `points` show at `frame`, the nearest before it.
pub(crate) fn at(points: &[(f32, [f32; 3])], frame: usize) -> Option<[f32; 3]> {
    let after = points.partition_point(|(f, _)| *f <= frame as f32);
    after.checked_sub(1).or(Some(0)).and_then(|i| points.get(i)).map(|p| p.1)
}

/// The numbers at the foot and the top of a curve, with room round it.
pub(crate) fn plot_range(points: &[(f32, [f32; 3])], kind: Kind) -> [f32; 2] {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for &(_, values) in points {
        for &v in &values[..axes(kind)] {
            lo = lo.min(f64::from(v));
            hi = hi.max(f64::from(v));
        }
    }
    if lo > hi {
        return [0.0, 1.0];
    }
    let minimum = match kind {
        Kind::Rotation => 15.0,
        Kind::Translation => 0.25,
        Kind::Scale => 0.1,
    };
    let pad = ((hi - lo) * 0.12).max(lo.abs().max(hi.abs()) * 1e-6).max(minimum);
    let limit = f64::from(f32::MAX);
    [(lo - pad).max(-limit) as f32, (hi + pad).min(limit) as f32]
}

/// The Animations element a field path is in: `animations[12]` and
/// `animations[12].name` are clip 12.
pub(crate) fn clip_of_path(path: &str) -> Option<usize> {
    let rest = path.strip_prefix("animations[")?;
    let (n, _) = rest.split_once(']')?;
    n.parse().ok()
}

/// Where clip `i` is in the Animations list: a place Back returns to, which
/// has to be a field.
pub(crate) fn clip_path(i: usize) -> String {
    format!("animations[{i}].name")
}

#[cfg(test)]
mod tests {
    use super::*;
    use anim_edit::Node;
    use tags::anim_keys::distance;
    use tags::anim_sample::NodeTransform;

    fn clip() -> AnimDoc {
        AnimDoc::new("invented".into(), 5, vec![Node { name: None, parent: -1 }]).unwrap()
    }

    /// The Motion lens's clip and the Animations table's element name
    /// each other: a path in element n is clip n, and clip n is that element.
    #[test]
    fn a_clip_and_its_animations_element_name_each_other() {
        assert_eq!(clip_of_path("animations[12]"), Some(12));
        assert_eq!(clip_of_path("animations[892].weight"), Some(892));
        assert_eq!(clip_of_path(&clip_path(7)), Some(7));
        assert_eq!(clip_of_path("modes[0].classes[1]"), None);
        assert_eq!(clip_of_path("animations"), None);
        assert_eq!(clip_of_path("animations[x]"), None);
    }

    #[test]
    fn gizmo_rotation_is_local_and_relative_to_the_overlay_base() {
        let basis = angles_to_rotation([10.0, 31.0, -15.0]);
        let delta = angles_to_rotation([20.0, 90.0, -18.0]);
        let local = NodeTransform { rotation: hamilton(basis, delta), translation: [1.0, 0.0, 0.0], scale: -2.0, ..NodeTransform::default() }.matrix();
        let parent = NodeTransform { rotation: angles_to_rotation([60.0, 2.0, 20.0]), translation: [1.0, 2.0, 3.0], scale: 0.66, ..NodeTransform::default() }.matrix();
        let world = geometry::flat(&geometry::mul(&parent, &local));
        let local = parent_local(world, Some(parent)).unwrap();
        let mut clip = AnimDoc::new("invented".to_owned(), 1, vec![Node { name: None, parent: -1 }]).unwrap();
        let base = PoseNode { name: None, parent: -1, rotation: basis, translation: [0.0; 3], scale: 1.0, has: [true; 3], world: None };
        key_gizmo(&mut clip, 0, Kind::Rotation, 0, local, Some(&base), None).unwrap();
        let stored = clip.key(0, Kind::Rotation, 0).unwrap().value;
        let off = distance(Kind::Rotation, stored, delta);
        assert!(off < 0.00001, "{off}");
    }

    #[test]
    fn a_whole_track_shifts_by_what_one_moment_did() {
        let mut doc = clip();
        for (f, x) in [(0, 10.0), (4, 50.0)] {
            doc.set_key(0, Kind::Rotation, f, stored(Kind::Rotation, [x, 0.0, 0.0]), None).unwrap();
        }
        let was = doc.value_at(0, Kind::Rotation, 0.0).unwrap();
        let now = stored(Kind::Rotation, [30.0, 0.0, 0.0]);
        let keys = shifted(Kind::Rotation, doc.keys(0, Kind::Rotation), was, now);
        let shown = keys.iter().map(|k| shown(Kind::Rotation, k.value, None)[0]).collect::<Vec<_>>();
        assert!((shown[0] - 30.0).abs() < 0.01 && (shown[1] - 70.0).abs() < 0.01, "{shown:?}");
        let place = Key { frame: 0, value: [1.0, 2.0, 3.0, 0.0], interp: Interp::Linear, tangent: [0.0; 4] };
        assert_eq!(shifted(Kind::Translation, &[place], [0.0; 4], [0.5, 0.0, 0.0, 0.0])[0].value, [1.5, 2.0, 3.0, 0.0]);
        let size = Key { value: [2.0, 0.0, 0.0, 0.0], ..place };
        assert_eq!(shifted(Kind::Scale, &[size], [1.0, 0.0, 0.0, 0.0], [1.5, 0.0, 0.0, 0.0])[0].value[0], 3.0);
    }

    #[test]
    fn a_turn_is_shown_as_it_was_typed() {
        for typed in [[12.0, -30.0, 80.0], [0.0, 0.0, 179.0], [-90.0, 10.0, 5.0]] {
            let back = shown(Kind::Rotation, stored(Kind::Rotation, typed), None);
            assert!(back.iter().zip(typed).all(|(a, b)| (a - b).abs() < 0.01), "{back:?}, not {typed:?}");
        }
    }

    #[test]
    fn drawing_a_rotation_curve_preserves_the_stored_quaternions() {
        let mut doc = clip();
        let kind = Kind::Rotation;
        for (frame, yaw) in [(0, 175.0), (4, 185.0)] {
            doc.set_key(0, kind, frame, angles_to_rotation([yaw, 40.0, 18.0]), None).unwrap();
        }
        let original = doc.keys(0, kind).to_vec();
        let revision = doc.revision();
        let points = curve(&doc, 0, kind);
        let yaw = at(&points, 4).unwrap()[2];
        assert!((yaw - 185.0).abs() < 0.01, "the curve goes on past half a turn: {yaw}");
        assert_eq!(doc.keys(0, kind), original);
        assert_eq!(doc.revision(), revision);
    }

    #[test]
    fn a_flat_curve_has_room_round_it() {
        assert_eq!(plot_range(&[(0.0, [2.0; 3])], Kind::Translation), [1.75, 2.25]);
        assert_eq!(plot_range(&[], Kind::Scale), [0.0, 1.0]);
    }
}
