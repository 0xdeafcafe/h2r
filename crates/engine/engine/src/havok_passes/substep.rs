//! Adaptive time search (0x316460). First bring the later motion back
//! to the earlier fraction. If that separates the bodies, bisect that
//! interval. If it still penetrates, search the shared sweep instead.
//! Every sample goes through the regular agent dispatch. It may suspend
//! for a leaf, a manager call, or the rest of a shape list.

use super::{
    FAR_TOI, GuestMemory, I_WORLD, P, Pairs, R, TOLERANCE_SCALE, W_COLLIDE_INPUT, X87, X87_CONTROL,
    below, narrow, op, wide,
};
use crate::havok_agent::retime;
use std::cmp::Ordering;

const MIN_WIDTH: u32 = 0x24c;
const FRACTION: u32 = sim_havok::motion_solve::field::CENTER + 0xc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Search {
    motion: [u32; 2],
    original: [u32; 2],
    later: usize,
    sample: Sample,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sample {
    Align,
    One { width: u32, time: u32 },
    Both { width: u32, time: u32 },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResultAtTime {
    Penetrating,
    Contact,
    Separated,
}

impl Search {
    fn earlier_time(&self) -> u32 {
        let [a, b] = self.original;
        if below(a, b) { a } else { b }
    }
}

impl Pairs {
    pub(super) fn start_search(&mut self, m: &mut dyn GuestMemory) -> R<()> {
        let motion = |at| -> R<u32> {
            let handle = m.u32(at)?;
            let entity = m.u32(handle.wrapping_add(0x10))?;
            m.u32(entity.wrapping_add(0x3c))
        };
        let motion = [motion(self.pair)?, motion(self.pair.wrapping_add(4))?];
        let original = fractions(m, motion)?;
        let [a, b] = original;
        let later = usize::from(!below(b, a));
        let search = Search {
            motion,
            original,
            later,
            sample: Sample::Align,
        };
        if f32::from_bits(a) == f32::from_bits(b) {
            self.shared_sweep(m, search)
        } else {
            self.move_body(m, motion[later], search.earlier_time())?;
            self.sample_pair(m, search)
        }
    }

    fn move_body(&self, m: &mut dyn GuestMemory, motion: u32, time: u32) -> R<()> {
        let dt = m.u32(self.input.wrapping_add(0x10))?;
        retime(m, motion, time, dt)
    }

    fn collision_input(&self, m: &dyn GuestMemory) -> R<u32> {
        let world = m.u32(self.island.wrapping_add(I_WORLD))?;
        m.u32(world.wrapping_add(W_COLLIDE_INPUT))
    }

    fn clear_points(&self, m: &mut dyn GuestMemory) -> R<()> {
        let array = m.u32(self.handle)?;
        m.set_u32(array.wrapping_add(4), 0)
    }

    fn retry(&mut self, m: &dyn GuestMemory) -> R<()> {
        let agent = m.u32(self.pair.wrapping_add(8))?;
        self.collide(m, agent)?;
        Ok(())
    }

    fn sample_pair(&mut self, m: &mut dyn GuestMemory, search: Search) -> R<()> {
        let both = matches!(search.sample, Sample::Both { .. });
        if !both {
            self.clear_points(m)?;
        }
        let input = self.collision_input(m)?;
        m.set_u32(input.wrapping_add(0xc), 2)?;
        let input = self.collision_input(m)?;
        m.set_u32(input.wrapping_add(0x10), self.toi)?;
        if both {
            self.clear_points(m)?;
        }
        self.stage = P::Retry(search);
        self.retry(m)
    }

    fn result_at_time(&self, m: &dyn GuestMemory) -> R<ResultAtTime> {
        let input = self.collision_input(m)?;
        if m.u32(input.wrapping_add(0xc))? == 0 || self.any_below(m, self.toi)? {
            return Ok(ResultAtTime::Penetrating);
        }
        let array = m.u32(self.handle)?;
        Ok(if m.i32(array.wrapping_add(4))? > 0 {
            ResultAtTime::Contact
        } else {
            ResultAtTime::Separated
        })
    }

    pub(super) fn resume_search(&mut self, m: &mut dyn GuestMemory, search: Search) -> R<()> {
        let result = self.result_at_time(m)?;
        if result == ResultAtTime::Contact {
            self.stage = P::Process;
            return Ok(());
        }
        let mut x = X87::new(X87_CONTROL);
        let scale = wide(m.u32(TOLERANCE_SCALE)?);
        match search.sample {
            Sample::Align if result == ResultAtTime::Penetrating => self.shared_sweep(m, search),
            Sample::Align => {
                // The first midpoint adds the full x87 half-width before
                // either operand is rounded to its stored binary32.
                let [a, b] = search.original;
                let delta = op(x.sub(wide(a), wide(b)), "the sweep interval") & !(1 << 63);
                let half = op(x.mul(delta, scale), "the initial interval");
                let low = search.earlier_time();
                let time = narrow(op(x.add(wide(low), half), "the initial midpoint"));
                self.bisect(m, search, false, half, time)
            }
            Sample::One { width, time } | Sample::Both { width, time } => {
                let both = matches!(search.sample, Sample::Both { .. });
                let half = op(x.mul(wide(width), scale), "the reduced interval");
                let stored = wide(narrow(half));
                let next = if result == ResultAtTime::Penetrating {
                    x.sub(wide(time), stored)
                } else {
                    // 0x3168a8 keeps the product on the x87 stack.
                    x.add(if both { half } else { stored }, wide(time))
                };
                let time = narrow(op(next, "the next midpoint"));
                self.bisect(m, search, both, stored, time)
            }
        }
    }

    fn shared_sweep(&mut self, m: &mut dyn GuestMemory, search: Search) -> R<()> {
        // The first probe can change the motions. Read both fractions again.
        let [a, b] = fractions(m, search.motion)?;
        let low = if below(a, b) { a } else { b };
        let mut x = X87::new(X87_CONTROL);
        let half = op(
            x.mul(wide(low), wide(m.u32(TOLERANCE_SCALE)?)),
            "the shared sweep",
        );
        self.bisect(m, search, true, half, narrow(half))
    }

    fn bisect(
        &mut self,
        m: &mut dyn GuestMemory,
        mut search: Search,
        both: bool,
        width: u64,
        time: u32,
    ) -> R<()> {
        let world = m.u32(self.island.wrapping_add(I_WORLD))?;
        let limit = m.f32(world.wrapping_add(MIN_WIDTH))?;
        if f64::from_bits(width) > f64::from(limit) {
            let width = narrow(width);
            search.sample = if both {
                for motion in search.motion {
                    self.move_body(m, motion, time)?;
                }
                Sample::Both { width, time }
            } else {
                self.move_body(m, search.motion[search.later], time)?;
                Sample::One { width, time }
            };
            return self.sample_pair(m, search);
        }

        self.stage = P::Process;
        // 0x3168eb compares the rounded width a second time. Unordered
        // and above both skip the final two-body retry.
        if both
            && matches!(
                f32::from_bits(narrow(width)).partial_cmp(&limit),
                None | Some(Ordering::Greater)
            )
        {
            return Ok(());
        }
        if self.result_at_time(m)? != ResultAtTime::Penetrating {
            return if both {
                Ok(())
            } else {
                self.shared_sweep(m, search)
            };
        }

        // The two exits deliberately differ. The one-body exit goes
        // back to the earlier time and resets mode. The shared exit
        // restores both original times and preserves the agent's mode.
        let state = self.pair.wrapping_add(0xc);
        if both {
            m.set_u32(state, (-3i32) as u32)?;
            for i in 0..2 {
                self.move_body(m, search.motion[i], search.original[i])?;
            }
        } else {
            self.move_body(m, search.motion[search.later], search.earlier_time())?;
            m.set_u32(state, (-3i32) as u32)?;
            self.clear_points(m)?;
            let input = self.collision_input(m)?;
            m.set_u32(input.wrapping_add(0xc), 2)?;
        }
        let input = self.collision_input(m)?;
        m.set_u32(input.wrapping_add(0x10), FAR_TOI)?;
        if both {
            self.clear_points(m)?;
        }
        self.retry(m)
    }
}

fn fractions(m: &dyn GuestMemory, motion: [u32; 2]) -> R<[u32; 2]> {
    Ok([
        m.u32(motion[0].wrapping_add(FRACTION))?,
        m.u32(motion[1].wrapping_add(FRACTION))?,
    ])
}
