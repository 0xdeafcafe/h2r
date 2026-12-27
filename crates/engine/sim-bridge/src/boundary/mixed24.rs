//! Guest boundaries for the per-map physics constants and kill volumes.

#[cfg(test)]
mod tests;

use guest_callback::site::{add_flags, read, ret, set_byte, write, zero};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_game::kill_volumes::{self, KillVolumes};
use sim_game::physics_constants::{self, Constants};

type Outcome = Result<TransferAbi, GuestFault>;

const PHYSICS: u32 = 0x0051_e9c4;
const KILL_VOLUMES: u32 = 0x0051_e9c8;
const GRAVITY: u32 = 0x0044_55d8;
const SECOND_SCALAR: u32 = 0x0045_dbc0;
const THIRD_SCALAR: u32 = 0x0044_55e0;
/// The pointer to the default velocity frame.
const VELOCITY: u32 = 0x0046_87a4;

// Each handler receives its own entry as `entry`. The offsets added to it
// follow the retail instructions so that a fault reports the access that failed.

/// The registers of the physics reset while the owner drives it.
struct Physics<'a> {
    entry: u32,
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
    gravity: u32,
}

impl Physics<'_> {
    fn load_scalar(&mut self, offset: u32, at: u32) -> Result<u32, GuestFault> {
        let bits = read(self.cpu, self.mem, self.entry + offset, at)?;
        self.cpu.xmm[0] = u128::from(bits).to_le_bytes();
        Ok(bits)
    }
}

impl Constants for Physics<'_> {
    type Error = GuestFault;

    fn scalar_default(&mut self, index: usize) -> Result<u32, GuestFault> {
        match index {
            // Loaded ahead of the velocity pointer.
            0 => Ok(self.gravity),
            1 => self.load_scalar(0x17, SECOND_SCALAR),
            _ => self.load_scalar(0x24, THIRD_SCALAR),
        }
    }

    fn velocity_default(&mut self, axis: usize) -> Result<u32, GuestFault> {
        let from = self.cpu.ecx;
        let (offset, at) = [(0x38, 0), (0x3f, 4), (0x45, 8)][axis];
        let bits = read(self.cpu, self.mem, self.entry + offset, from.wrapping_add(at))?;
        match axis {
            0 => {
                self.cpu.edx = bits;
                // EAX moves on to the frame after the first load.
                let block = self.cpu.eax;
                add_flags(self.cpu, block, physics_constants::VELOCITY_FRAME);
                self.cpu.eax = block.wrapping_add(physics_constants::VELOCITY_FRAME);
            }
            1 => self.cpu.edx = bits,
            _ => self.cpu.ecx = bits,
        }
        Ok(bits)
    }

    fn set(&mut self, offset: u32, bits: u32) -> Result<(), GuestFault> {
        let [a, b, c] = physics_constants::SCALARS;
        let frame = physics_constants::VELOCITY_FRAME;
        let (pc, block) = match offset {
            o if o == a => (0x13, self.cpu.eax),
            o if o == b => (0x1f, self.cpu.eax),
            o if o == c => (0x2c, self.cpu.eax),
            physics_constants::TICK => (0x31, self.cpu.eax),
            o => {
                let pc = [0x3d, 0x42, 0x48][((o - frame) / 4) as usize];
                (pc, self.cpu.eax.wrapping_sub(frame))
            }
        };
        write(self.cpu, self.mem, self.entry + pc, block.wrapping_add(offset), bits)
    }
}

pub(super) fn reset_physics_constants(entry: u32, cpu: &mut CpuAbi, g: &mut Guest) -> Outcome {
    cpu.eax = read(cpu, g, entry, PHYSICS)?;
    let gravity = read(cpu, g, entry + 0x5, GRAVITY)?;
    cpu.xmm[0] = u128::from(gravity).to_le_bytes();
    cpu.ecx = read(cpu, g, entry + 0xd, VELOCITY)?;
    physics_constants::reset(&mut Physics { entry, cpu: &mut *cpu, mem: &mut *g, gravity })?;
    ret(cpu, g, entry + 0x4b, 0)
}

/// The kill volume block named by EAX.
struct Volumes<'a> {
    entry: u32,
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
    /// Where the live flag is stored from.
    live_offset: u32,
}

impl KillVolumes for Volumes<'_> {
    type Error = GuestFault;

    fn set_disabled_word(&mut self, index: u32, bits: u32) -> Result<(), GuestFault> {
        // The first store has no displacement, so it is a byte shorter.
        let pc = if index == 0 { 0x9 } else { 0xb + 3 * (index - 1) };
        let at = self.cpu.eax.wrapping_add(4 * index);
        write(self.cpu, self.mem, self.entry + pc, at, bits)
    }

    fn set_live(&mut self, live: bool) -> Result<(), GuestFault> {
        let at = self.cpu.eax.wrapping_add(kill_volumes::LIVE);
        set_byte(self.cpu, self.mem, self.entry + self.live_offset, at, live.into())
    }
}

pub(super) fn start_kill_volumes(entry: u32, cpu: &mut CpuAbi, g: &mut Guest) -> Outcome {
    cpu.eax = read(cpu, g, entry, KILL_VOLUMES)?;
    cpu.ecx = zero(cpu);
    cpu.edx = cpu.eax;
    kill_volumes::start_map(&mut Volumes { entry, cpu: &mut *cpu, mem: &mut *g, live_offset: 0x20 })?;
    ret(cpu, g, entry + 0x24, 0)
}

pub(super) fn end_kill_volumes(entry: u32, cpu: &mut CpuAbi, g: &mut Guest) -> Outcome {
    cpu.eax = read(cpu, g, entry, KILL_VOLUMES)?;
    kill_volumes::end_map(&mut Volumes { entry, cpu: &mut *cpu, mem: &mut *g, live_offset: 0x5 })?;
    ret(cpu, g, entry + 0x9, 0)
}
