//! The structures that stand on the level and are not in its map yet, on
//! their way to the renderer's process, which draws them solid
//! (docs/apps/studio/level-view.md, "What is not built yet").

use std::collections::BTreeSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::Arc;

use ::level_view::wire::{STAND_BYTES, StandParams, StandPiece};
use scenario_edit::geometry::Vec3;

use crate::app::App;

/// One of them. Two of one shape share its name.
#[derive(Clone, Debug)]
pub(super) struct One {
    pub id: u32,
    shape: String,
    faces: Arc<Vec<[Vec3; 3]>>,
    at: Vec3,
    yaw: f32,
}

impl PartialEq for One {
    fn eq(&self, o: &Self) -> bool {
        self.id == o.id && Arc::ptr_eq(&self.faces, &o.faces) && self.at == o.at && self.yaw == o.yaw
    }
}

fn name(faces: &[[Vec3; 3]]) -> String {
    let mut h = DefaultHasher::new();
    faces.len().hash(&mut h);
    faces.iter().flatten().flatten().for_each(|v| v.to_bits().hash(&mut h));
    format!("{:016x}", h.finish())
}

/// Every one that stands. A later list takes the place of one that waits.
#[derive(Debug, Default)]
pub(super) struct Stood(Vec<One>);

impl Stood {
    /// All of them when they are others than `there`, or elsewhere.
    pub(super) fn of(app: &App, there: &mut Vec<One>) -> Option<Self> {
        let shown = || {
            let stood = app.session.stood().iter().filter(|_| !app.forge_mode_on());
            stood.filter(|s| !s.faces.is_empty() && !app.standing.is_built(s))
        };
        let same = |(s, o): (&scenario_edit::Stood, &One)| {
            s.id == o.id && Arc::ptr_eq(&s.faces, &o.faces) && s.position == o.at && s.yaw == o.yaw
        };
        if shown().count() == there.len() && shown().zip(there.iter()).all(same) {
            return None;
        }
        let now: Vec<One> = shown()
            .map(|s| {
                let known = there.iter().find(|o| Arc::ptr_eq(&o.faces, &s.faces)).map(|o| o.shape.clone());
                One {
                    id: s.id,
                    shape: known.unwrap_or_else(|| name(&s.faces)),
                    faces: Arc::clone(&s.faces),
                    at: s.position,
                    yaw: s.yaw,
                }
            })
            .collect();
        there.clone_from(&now);
        Some(Self(now))
    }

    /// The call that brings them over. The triangles of a shape the process
    /// does not `hold` go in a file of `dir`, which it has read when it
    /// answers.
    pub(super) fn call(&self, serial: u64, dir: &Path, hold: &mut BTreeSet<String>) -> Result<StandParams, String> {
        let mut pieces = Vec::with_capacity(self.0.len());
        for one in &self.0 {
            let file = if hold.insert(one.shape.clone()) {
                let file = dir.join(format!("stood-{}.f32", one.shape));
                std::fs::write(&file, bytes(&one.faces)).map_err(|e| format!("writing {}: {e}", file.display()))?;
                Some(file)
            } else {
                None
            };
            pieces.push(StandPiece { shape: one.shape.clone(), file, at: one.at, yaw: one.yaw });
        }
        hold.retain(|shape| self.0.iter().any(|one| one.shape == *shape));
        Ok(StandParams { serial, pieces })
    }
}

fn bytes(faces: &[[Vec3; 3]]) -> Vec<u8> {
    let mut out = Vec::with_capacity(faces.len() * 3 * STAND_BYTES);
    faces.iter().flatten().flatten().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
    out
}

#[cfg(test)]
mod tests {
    use super::super::super::testing::Temp;
    use super::*;

    #[test]
    fn a_shape_goes_over_once_and_then_only_its_place() {
        let dir = Temp::new("stood");
        let faces = Arc::new(vec![[[0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]]);
        let one = |id, x| One { id, shape: name(&faces), faces: Arc::clone(&faces), at: [x, 0.0, 0.0], yaw: 0.5 };
        let mut hold = BTreeSet::new();
        let first = Stood(vec![one(1, 0.0), one(2, 5.0)]).call(3, dir.path(), &mut hold).unwrap();
        assert_eq!((first.serial, first.pieces.len()), (3, 2));
        let file = first.pieces[0].file.as_ref().unwrap();
        assert_eq!(std::fs::metadata(file).unwrap().len(), 3 * STAND_BYTES as u64);
        assert!(first.pieces[1].file.is_none(), "the same shape");
        let moved = Stood(vec![one(1, 9.0)]).call(3, dir.path(), &mut hold).unwrap();
        assert_eq!((moved.pieces[0].file.is_none(), moved.pieces[0].at), (true, [9.0, 0.0, 0.0]));
        assert!(Stood::default().call(3, dir.path(), &mut hold).unwrap().pieces.is_empty() && hold.is_empty());
        assert!(Stood(vec![one(1, 0.0)]).call(3, dir.path(), &mut hold).unwrap().pieces[0].file.is_some());
    }
}
