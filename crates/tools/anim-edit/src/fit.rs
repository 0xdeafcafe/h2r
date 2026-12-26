//! Keys that play given frames. A clip is played at whole frames, so that is
//! where an edit has to be right: it says what every frame should show and
//! which keys it would like to keep, and [`fit`] keeps those that are right
//! and puts straight lines ([`Curve::from_samples`]) where they are not.

use key_curves::Curve;
use tags::anim_keys::{Kind, Tolerance, distance};

use crate::turn::unit;
use crate::{Interp, Key, dot, value_at};

/// How far a frame may be from what it should show. A fifth of what a clip
/// is read with, so edits upon edits stay inside that.
pub(crate) const NEAR: Tolerance = Tolerance {
    rotation: Tolerance::DEFAULT.rotation / 5.0,
    translation: Tolerance::DEFAULT.translation / 5.0,
    scale: Tolerance::DEFAULT.scale / 5.0,
};

pub(crate) fn near(kind: Kind, a: [f32; 4], b: [f32; 4]) -> bool {
    let most = match kind {
        Kind::Rotation => NEAR.rotation,
        Kind::Translation => NEAR.translation,
        Kind::Scale => NEAR.scale,
    };
    distance(kind, a, b) <= most
}

/// Keys that show `want[f]` at every frame `f`. `like` are keys to keep
/// where they do: their values are taken from `want`, their eases and
/// slopes kept. One key is enough for a channel that does not move.
pub(crate) fn fit(kind: Kind, like: &[Key], want: &[[f32; 4]]) -> Vec<Key> {
    let want = clean(kind, want);
    let Some(&first) = want.first() else {
        return Vec::new();
    };
    if want.iter().all(|v| near(kind, first, *v)) {
        return vec![key(0, first)];
    }
    let mut keys: Vec<Key> = Vec::with_capacity(like.len() + 2);
    for k in like.iter().filter(|k| k.frame < want.len()) {
        if keys.last().is_some_and(|last| last.frame >= k.frame) {
            continue;
        }
        let value = want[k.frame];
        // A turn and its negative are one turn, but not one slope.
        let flip = kind == Kind::Rotation && dot(k.value, value) < 0.0;
        let tangent = if flip {
            k.tangent.map(|v| -v)
        } else {
            k.tangent
        };
        keys.push(Key {
            value,
            tangent,
            ..*k
        });
    }
    // Outside its keys a channel holds the nearest.
    let last = want.len() - 1;
    if keys
        .first()
        .is_none_or(|k| !(0..k.frame).all(|f| near(kind, k.value, want[f])))
    {
        keys.insert(0, key(0, first));
    }
    if keys
        .last()
        .is_some_and(|k| !(k.frame..=last).all(|f| near(kind, k.value, want[f])))
    {
        if let Some(k) = keys.last_mut().filter(|k| k.interp == Interp::Step) {
            k.interp = Interp::Linear;
        }
        keys.push(key(last, want[last]));
    }
    let mut out = Vec::with_capacity(keys.len());
    for pair in keys.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let right =
            |f: usize| value_at(kind, pair, f as f32).is_some_and(|v| near(kind, v, want[f]));
        if (a.frame + 1..b.frame).all(right) {
            out.push(a);
        } else {
            let mut between = line(kind, a.frame, &want[a.frame..=b.frame]);
            between.pop();
            // The slope still shapes the way to `a`.
            between[0].tangent = a.tangent;
            out.extend(between);
        }
    }
    out.extend(keys.last());
    out
}

/// `want` with finite, unit values, and each turn on its neighbour's side.
fn clean(kind: Kind, want: &[[f32; 4]]) -> Vec<[f32; 4]> {
    let mut out: Vec<[f32; 4]> = Vec::with_capacity(want.len());
    for v in want {
        let mut v = *v;
        v[kind.width()..].fill(0.0);
        if kind == Kind::Rotation {
            if (dot(v, v) - 1.0).abs() > f32::EPSILON * 2.0 {
                v = unit(v);
            }
            if out.last().is_some_and(|last| dot(*last, v) < 0.0) {
                v = v.map(|x| -x);
            }
        }
        out.push(v);
    }
    out
}

fn key(frame: usize, value: [f32; 4]) -> Key {
    Key {
        frame,
        value,
        interp: Interp::Linear,
        tangent: [0.0; 4],
    }
}

/// Straight lines through frames `from` on: the first and the last are keys.
fn line(kind: Kind, from: usize, want: &[[f32; 4]]) -> Vec<Key> {
    // A turn's angle is up to four times what one of its parts is off by,
    // a distance up to the square root of three.
    let part = match kind {
        Kind::Rotation => NEAR.rotation / 4.0,
        Kind::Translation => NEAR.translation / 2.0,
        Kind::Scale => NEAR.scale,
    };
    match Curve::from_samples(0.0, 1.0, want, [part; 4]) {
        Ok(curve) => curve
            .keys()
            .iter()
            .map(|k| key(from + k.at as usize, k.value))
            .collect(),
        // Values that are not finite: every frame as it is.
        Err(_) => want
            .iter()
            .enumerate()
            .map(|(i, v)| key(from + i, *v))
            .collect(),
    }
}
