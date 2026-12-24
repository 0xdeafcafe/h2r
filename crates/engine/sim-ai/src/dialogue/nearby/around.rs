//! The actors near a point (`1e4770` sets the iterator up, `1e47d0` steps it): the clumps
//! (`[0x502420]`) of the asked side of a team whose centre is within the radius and a margin,
//! in slot order, and of each such clump the actors (by `next_in_clump`) within the radius.

use sim_world::Handle;

use crate::cx::AiCx;
use crate::fp::{self, ld};
use crate::{l2, x};

const NONE: u32 = u32::MAX;

/// `[0x45e160]`, the double `6.0` (exact as a float): how far past the radius a clump's centre
/// may be and its actors still be looked at.
const CLUMP_MARGIN: f32 = 6.0;

/// The clumps whose actors are visited, by the clump's team against the iterator's (`[it+0x2c]`:
/// the speaker search sets it to whether it looks for enemies).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    /// 0: the clump's team does not stand apart from the iterator's (`1df560`).
    Friends,
    /// 1: it does.
    Enemies,
}

/// The iterator `1e4770` lays out.
pub(super) struct NearbyActors {
    centre: [f32; 3],
    radius: f32,
    radius_squared: f32,
    team: i16,
    side: Side,
    /// The last clump slot looked at (`[it+0x1c]`), -1 before the first.
    index: i32,
    /// The clump whose actors are being visited, none between clumps (`[it+0x38]`).
    clump: u32,
    /// Its next actor (`[it+0x28]`).
    next: u32,
}

impl NearbyActors {
    /// `1e4770` (`ecx` the point, `xmm0` the radius, `dx` the team; stack 0 the side).
    pub(super) fn new(centre: [f32; 3], radius: f32, team: i16, side: Side) -> Self {
        Self { centre, radius, radius_squared: radius * radius, team, side, index: -1, clump: NONE, next: NONE }
    }

    /// `1e47d0` (`edi` the iterator): the next actor, none at the end or while the AI is off.
    pub(super) async fn step(&mut self, cx: &mut AiCx<'_>) -> Option<Handle> {
        loop {
            if self.clump == NONE {
                self.clump = self.next_clump(cx).await?;
                self.next = l2::clump(cx.ai, self.clump).first_actor();
            }
            while self.next != NONE {
                let actor = Handle::from_raw(self.next);
                let record = cx.actor(actor);
                self.next = record.next_in_clump();
                if self.radius_squared > squared_distance(self.centre, record.o238()) {
                    return Some(actor);
                }
            }
            self.clump = NONE;
        }
    }

    /// The next clump of the side whose centre is near enough, none at the end of the array or
    /// while the AI is off. Past the end the iterator stays there.
    async fn next_clump(&mut self, cx: &mut AiCx<'_>) -> Option<u32> {
        loop {
            if cx.ai.globals.enabled() == 0 {
                return None;
            }
            let from = self.index + 1;
            let high_water = cx.ai.clumps.high_water() as i32;
            let found = (from.max(0)..high_water).find_map(|i| cx.ai.clumps.handle_at(i as u16));
            let Some(clump) = found else {
                self.index = cx.ai.clumps.capacity() as i32;
                return None;
            };
            self.index = i32::from(clump.index());
            let record = l2::clump(cx.ai, clump.raw());
            let (team, centre) = (record.team(), record.centre());
            let apart = x::game::game_team_is_enemy(cx, team, self.team).await;
            let on_side = match self.side {
                Side::Friends => !apart,
                Side::Enemies => apart,
            };
            if on_side && self.reaches(centre) {
                return Some(clump.raw());
            }
        }
    }

    /// Whether a clump centred at `centre` is within the radius and [`CLUMP_MARGIN`], on the x87:
    /// the length of `centre - self.centre` summed `z² + y²`, then `+ x²`, against `radius + 6`.
    fn reaches(&self, centre: [f32; 3]) -> bool {
        let x = fp::x87();
        let d: [_; 3] = std::array::from_fn(|i| x.sub(ld(&x, centre[i]), ld(&x, self.centre[i])));
        let sum = x.add(x.add(x.mul(d[2], d[2]), x.mul(d[1], d[1])), x.mul(d[0], d[0]));
        let distance = x.sqrt(sum);
        let reach = x.add(ld(&x, self.radius), ld(&x, CLUMP_MARGIN));
        fp::above(&x, reach, distance)
    }
}

/// `|from - to|²` in the SSE order `1e47d0` sums it: `z² + y²`, then `+ x²`.
fn squared_distance(from: [f32; 3], to: [f32; 3]) -> f32 {
    let (dx, dy, dz) = (from[0] - to[0], from[1] - to[1], from[2] - to[2]);
    dz * dz + dy * dy + dx * dx
}
