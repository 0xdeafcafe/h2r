//! What version 9 adds to a version 8 frame: each player's sample from the
//! tick before the frame's ([`FrameMid`]), so players move at 30 Hz while a
//! frame still comes every second tick, and the active camouflage of players
//! and actors.
//!
//! The values follow the frame's lists on the same range stream, in the
//! lists' order. A sample between two frames is close to the point their
//! ends imply, so only its error from there is sent. Camouflage is one bit a
//! frame while nobody's changes.
use super::*;
use crate::game::{FrameMid, MAX_FRAME_CAMO};

/// The models this section uses, after the version 8 ones.
pub(super) const CONTEXTS: usize = 288;
const BASE: usize = META + 256;
/// A delta's ticks since the frame before, in a recorded run (`run.rs`).
pub(super) const STEP: usize = BASE + 256;
/// Whether every row's camouflage is the last frame's.
const CAMO_HELD: usize = BASE;
/// Two binary contexts: whether the player's last frame had a sample.
const PRESENT: usize = BASE + 1;
const AIMED: usize = BASE + 3;
const CAMO: usize = BASE + 32;
/// Six integer models: position x, y, z, yaw and the two aim axes.
const AXES: usize = BASE + 64;

/// One player's in-between sample on the wire grids.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Mid {
    pos: [i64; 3],
    yaw: i64,
    aim: Option<[i64; 2]>,
}

impl Mid {
    fn of(m: &FrameMid) -> Result<Self> {
        Ok(Self {
            pos: qpos(m.pos)?,
            yaw: qyaw(m.yaw)? as i64,
            aim: m.aim.map(oct).transpose()?.map(|q| q.map(i64::from)),
        })
    }

    fn sample(&self) -> FrameMid {
        FrameMid {
            pos: dpos(self.pos),
            yaw: dyaw(self.yaw as u64),
            aim: self.aim.map(|q| unoct(q.map(|v| v as u32))),
        }
    }
}

/// A frame's version 9 values, quantised.
#[derive(Default)]
pub(super) struct Extras {
    mids: Vec<Option<Mid>>,
    /// The players' camouflage, then the actors'; 0 for none.
    camo: Vec<u8>,
}

impl Extras {
    /// Everything that can fail to quantise fails here, before any of the
    /// frame is written.
    pub(super) fn of(frame: &Frame) -> Result<Self> {
        Ok(Self {
            mids: frame
                .players
                .iter()
                .map(|p| p.mid.as_ref().map(Mid::of).transpose())
                .collect::<Result<_>>()?,
            camo: (frame.players.iter().map(|p| p.camo))
                .chain(frame.actors.iter().map(|a| a.camo))
                .map(|c| match c.unwrap_or(0) {
                    c @ 0..=MAX_FRAME_CAMO => Ok(c as u8),
                    _ => Err(PackError::Value("camo")),
                })
                .collect::<Result<_>>()?,
        })
    }

    /// Puts the values on a decoded frame, or a quantised one.
    pub(super) fn put(&self, frame: &mut Frame) {
        for (p, m) in frame.players.iter_mut().zip(&self.mids) {
            p.mid = m.map(|m| m.sample());
        }
        let units = (frame.players.iter_mut().map(|p| &mut p.camo))
            .chain(frame.actors.iter_mut().map(|a| &mut a.camo));
        for (unit, camo) in units.zip(&self.camo) {
            *unit = (*camo > 0).then_some(u32::from(*camo));
        }
    }
}

/// Where a player was in a frame, on the wire grids.
#[derive(Clone, Copy)]
struct Pose {
    index: u64,
    pos: [i64; 3],
    vel: Option<[i64; 3]>,
    yaw: i64,
    aim: Option<[i64; 2]>,
}

impl Pose {
    fn of(e: &Entity) -> Result<Self> {
        let (Val::Int(index), Val::Pos(pos), Val::Int(yaw)) = (&e[0], &e[2], &e[3]) else {
            return Err(PackError::Bad("player row"));
        };
        Ok(Self {
            index: *index,
            pos: *pos,
            vel: match &e[13] {
                Val::Vel(v) => Some(*v),
                _ => None,
            },
            yaw: *yaw as i64,
            aim: match &e[6] {
                Val::Dir(q) => Some(q.map(i64::from)),
                _ => None,
            },
        })
    }
}

/// `n / 30`, rounded with ties away from zero, as the browser does it.
fn thirtieth(n: i64) -> i64 {
    (n + 15 * n.signum()) / 30
}

/// A 14-bit turn, the short way round.
fn turn(d: i64) -> i64 {
    (d + 8192).rem_euclid(16384) - 8192
}

/// Where a player was a tick before `now`: the middle of the Hermite curve
/// from the frame two ticks back, else straight back along its velocity.
fn guess(before: Option<&Pose>, now: &Pose) -> Mid {
    let Some(a) = before else {
        return Mid {
            pos: std::array::from_fn(|i| now.pos[i] - thirtieth(8 * now.vel.map_or(0, |v| v[i]))),
            yaw: now.yaw,
            aim: now.aim,
        };
    };
    let bend = match (a.vel, now.vel) {
        (Some(a), Some(b)) => std::array::from_fn(|i| 2 * (a[i] - b[i])),
        _ => [0; 3],
    };
    Mid {
        pos: std::array::from_fn(|i| thirtieth(15 * (a.pos[i] + now.pos[i]) + bend[i])),
        yaw: (a.yaw + (turn(now.yaw - a.yaw) >> 1)).rem_euclid(16384),
        aim: match (a.aim, now.aim) {
            (Some(a), Some(b)) => Some([(a[0] + b[0]) >> 1, (a[1] + b[1]) >> 1]),
            (_, b) => b,
        },
    }
}

/// What the writer and the reader both keep from the frame before.
#[derive(Default)]
pub(super) struct State {
    poses: Vec<Pose>,
    had: Vec<bool>,
    camo: Vec<u8>,
}

impl State {
    /// Codes the values of the frame whose lists are `lists`, `dt` ticks
    /// after the last one (0 for a key). A reader passes no `want`.
    pub(super) fn code<T: Symbols>(
        &mut self,
        r: &mut T,
        lists: &[Vec<Entity>; LIST_COUNT],
        dt: u64,
        want: Option<&Extras>,
    ) -> Result<Extras> {
        let poses = lists[0].iter().map(Pose::of).collect::<Result<Vec<_>>>()?;
        self.had.resize(poses.len(), false);
        let mut mids = Vec::with_capacity(poses.len());
        for (i, now) in poses.iter().enumerate() {
            let source = want.and_then(|w| w.mids[i]);
            let had = &mut self.had[i];
            *had = r.bit(PRESENT + usize::from(*had), source.is_some());
            if !*had {
                mids.push(None);
                continue;
            }
            let before = self
                .poses
                .get(i)
                .filter(|p| dt == 2 && p.index == now.index);
            let base = guess(before, now);
            let source = source.unwrap_or(base);
            let mut m = base;
            for k in 0..3 {
                m.pos[k] += r.signed(AXES + 32 * k, source.pos[k] - base.pos[k]);
            }
            m.yaw = (base.yaw + r.signed(AXES + 96, turn(source.yaw - base.yaw))).rem_euclid(16384);
            m.aim = if r.bit(AIMED, source.aim.is_some()) {
                let from = base.aim.unwrap_or([DIR_MAX as i64 / 2; 2]);
                let to = source.aim.unwrap_or(from);
                Some(std::array::from_fn(|k| {
                    from[k] + r.signed(AXES + 128 + 32 * k, to[k] - from[k])
                }))
            } else {
                None
            };
            if !T::WRITING {
                validate_number(Kind::Pos, m.pos, [0; 3])?;
                if let Some([x, y]) = m.aim {
                    validate_number(Kind::Dir, [x, y, 0], [0; 3])?;
                }
            }
            mids.push(Some(m));
        }
        self.poses = poses;
        let camo = self.code_camo(r, lists[0].len() + lists[2].len(), want)?;
        Ok(Extras { mids, camo })
    }

    /// The camouflage of `rows` units, by their place in the lists.
    fn code_camo<T: Symbols>(
        &mut self,
        r: &mut T,
        rows: usize,
        want: Option<&Extras>,
    ) -> Result<Vec<u8>> {
        self.camo.resize(rows, 0);
        if !r.bit(CAMO_HELD, want.is_none_or(|w| w.camo == self.camo)) {
            for (i, last) in self.camo.iter_mut().enumerate() {
                let c = r.uint(CAMO, want.map_or(0, |w| u64::from(w.camo[i])));
                if c > u64::from(MAX_FRAME_CAMO) {
                    return Err(PackError::Bad("camo"));
                }
                *last = c as u8;
            }
        }
        Ok(self.camo.clone())
    }
}

#[cfg(test)]
#[path = "extras_tests.rs"]
mod tests;
