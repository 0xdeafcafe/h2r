//! Players' samples from the ticks between frames
//! (docs/live/web/replay-fidelity.md): frames go out every second tick, and
//! each carries where its players on foot were on the tick before it, so
//! their motion is recorded at the game's own 30 Hz. The game thread reads
//! every player's object every tick already; this keeps the odd tick's.

use live_proto::game::FrameMid;

use crate::event::{ObjectState, Snapshot};
use crate::memory::yaw;

/// One tick's samples. It holds a tick no longer than until the next one.
#[derive(Debug, Default)]
pub(crate) struct Mids {
    tick: u64,
    /// The unit it was, by its datum, and its sample.
    seen: Vec<(u32, FrameMid)>,
}

impl Mids {
    /// Keeps a tick that sends no frame.
    pub(crate) fn note(&mut self, snapshot: &Snapshot) {
        self.tick = snapshot.tick;
        self.seen.clear();
        for (player, object) in snapshot.players.iter().zip(&snapshot.objects) {
            if let Some(o) = object.as_ref().filter(|o| on_foot(player.unit, o)) {
                let mid = FrameMid {
                    pos: o.pos,
                    yaw: yaw(o.forward),
                    aim: o.aim,
                };
                self.seen.push((player.unit, mid));
            }
        }
    }

    /// `unit`'s sample from the tick before engine tick `tick`, while it is
    /// still on foot. A tick that was not sampled (the worker fell behind,
    /// a load, a cutscene) has none, and neither has a new life's first
    /// frame: its unit is another one.
    pub(crate) fn before(&self, tick: u64, unit: u32, now: &ObjectState) -> Option<FrameMid> {
        if tick.checked_sub(1) != Some(self.tick) || !on_foot(unit, now) {
            return None;
        }
        let (_, mid) = self.seen.iter().find(|(u, _)| *u == unit)?;
        Some(mid.clone())
    }

    pub(crate) fn clear(&mut self) {
        self.seen.clear();
    }
}

fn on_foot(unit: u32, o: &ObjectState) -> bool {
    unit != u32::MAX && o.vehicle.is_none()
}
