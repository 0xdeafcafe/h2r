//! Pictures of the actual posed joints, composed on the character's rest rig.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use crate::app::map_pack::Picture;
use crate::app::pose::Character;
use crate::app::pose_hand::ShelfPose;

pub(super) struct Prepared {
    pub(super) start: ShelfPose,
    pub(super) picture: Option<Arc<Picture>>,
}

pub(super) type Cache = HashMap<String, ((u64, Paint), Result<Rc<Prepared>, String>)>;

type Paint = [[u8; 4]; 3];

/// Include the resolved inks in the cache key so live-look edits also
/// repaint a thumbnail without invalidating the model or the pose.
pub(super) fn paint() -> Paint {
    use crate::ui::kit::tokens as t;
    [t::POSE_BG, t::POSE_BONE, t::POSE_JOINT].map(|c| {
        crate::theme::look_colour(c).map(|v| (v * 255.0).round() as u8)
    })
}

const WIDTH: u32 = 78;
const HEIGHT: u32 = 48;
const MARGIN: f32 = 4.0;

pub(super) fn project(character: &Character, start: &ShelfPose) -> Option<Picture> {
    let locals = start.sample.merged(&character.rest).ok()?;
    let parents: Vec<_> = character.rest.iter().map(|n| n.parent).collect();
    let world = locals.world_matrices(&parents).ok()?;
    let points: Vec<_> = world.iter().map(|m| {
        let [x, y, z, _] = m[3];
        [0.94 * y - 0.34 * x, -0.98 * z - 0.17 * x]
    }).collect();
    let [first, ..] = points.as_slice() else { return None };
    if !points.iter().flatten().all(|v| v.is_finite()) {
        return None;
    }
    let (mut lo, mut hi) = (*first, *first);
    for p in &points {
        for axis in 0..2 {
            lo[axis] = lo[axis].min(p[axis]);
            hi[axis] = hi[axis].max(p[axis]);
        }
    }
    let span = [hi[0] - lo[0], hi[1] - lo[1]];
    let size = [WIDTH as f32, HEIGHT as f32];
    let scale = ((size[0] - 2.0 * MARGIN) / span[0].max(f32::EPSILON))
        .min((size[1] - 2.0 * MARGIN) / span[1].max(f32::EPSILON));
    let points: Vec<[f32; 2]> = points.iter().map(|p| {
        std::array::from_fn(|i| (p[i] - lo[i] - span[i] * 0.5) * scale + size[i] * 0.5)
    }).collect();
    let [back, bone, joint] = paint();
    let mut rgba = back.repeat((WIDTH * HEIGHT) as usize);
    let dot = |rgba: &mut [u8], [x, y]: [f32; 2], radius: i32, ink: [u8; 4]| {
        let (x, y) = (x.round() as i32, y.round() as i32);
        for y in (y - radius).max(0)..=(y + radius).min(HEIGHT as i32 - 1) {
            for x in (x - radius).max(0)..=(x + radius).min(WIDTH as i32 - 1) {
                let at = ((y as u32 * WIDTH + x as u32) * 4) as usize;
                rgba[at..at + 4].copy_from_slice(&ink);
            }
        }
    };
    for (&at, &parent) in points.iter().zip(&parents) {
        let Some(&from) = usize::try_from(parent).ok().and_then(|i| points.get(i)) else { continue };
        let [dx, dy] = [at[0] - from[0], at[1] - from[1]];
        let steps = dx.abs().max(dy.abs()).ceil().max(1.0) as u32;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            dot(&mut rgba, [from[0] + t * dx, from[1] + t * dy], 1, bone);
        }
    }
    for at in points {
        dot(&mut rgba, at, 1, joint);
    }
    Some(Picture { width: WIDTH, height: HEIGHT, rgba })
}
