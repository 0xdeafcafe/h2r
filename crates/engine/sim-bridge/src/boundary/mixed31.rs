//! Guest boundaries for what an actor knows and where an object can path.

#[cfg(test)]
mod tests;

use guest_callback::site::{
    add_flags, byte, logic_flags, pop_at, push_at, read, ret, set_al, sub_flags, test, word, zero,
};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_ai::immediate_pathfinding::{
    FLAGGED_VEHICLE_STATE, PathfindingObjects, VEHICLE, has_immediate_place,
};
use sim_ai::l2::NONE;
use sim_ai::perception_knowledge::{
    FULL_AWARENESS, PARTIAL_UPDATE_LEVEL, PerceptionKnowledge, PerceptionLevels,
    perception_knowledge,
};

const ACTOR_TABLE: u32 = 0x004f_55f0;
const OBJECT_TABLE: u32 = 0x004e_0300;
const GAME_TIME: u32 = 0x0051_0c54;
const DATA_ARRAY: u32 = 0x44;
const ACTOR_STRIDE: u32 = 0x888;

/// Reads the levels of the actor whose record is in EAX.
struct ActorLevels<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a Guest,
}

impl PerceptionLevels for ActorLevels<'_> {
    type Error = GuestFault;

    fn awareness(&mut self) -> Result<i16, GuestFault> {
        let at = self.cpu.eax.wrapping_add(0x86);
        let level = word(self.cpu, self.mem, 0x0026_3d46, at)?;
        sub_flags(self.cpu, u32::from(level), FULL_AWARENESS as u32, 16);
        Ok(level as i16)
    }

    fn update_level(&mut self) -> Result<i16, GuestFault> {
        self.cpu.edx = zero(self.cpu);
        let at = self.cpu.eax.wrapping_add(0x84);
        let level = word(self.cpu, self.mem, 0x0026_3d58, at)?;
        sub_flags(self.cpu, u32::from(level), PARTIAL_UPDATE_LEVEL as u32, 16);
        Ok(level as i16)
    }
}

pub(super) fn actor_get_perception_knowledge(
    _entry: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = read(cpu, mem, 0x0026_3d30, ACTOR_TABLE)?;
    let data = cpu.ecx.wrapping_add(DATA_ARRAY);
    cpu.edx = read(cpu, mem, 0x0026_3d36, data)?;
    let offset = (cpu.eax & 0xffff) * ACTOR_STRIDE;
    let records = cpu.edx;
    add_flags(cpu, offset, records);
    cpu.eax = offset.wrapping_add(records);

    let knowledge = perception_knowledge(&mut ActorLevels { cpu, mem })?;
    cpu.eax = knowledge as u32;
    // The two lower answers are built in EDX and share a return.
    let return_pc = if knowledge == PerceptionKnowledge::Full {
        0x0026_3d55
    } else {
        cpu.edx = cpu.eax;
        0x0026_3d65
    };
    ret(cpu, mem, return_pc, 0)
}

/// How the routine leaves: where EDI is restored, ESI is restored and the
/// return is, and whether the answer itself set the flags.
struct Exit {
    pcs: [u32; 3],
    answer_flags: bool,
}

const UNPLACED_KIND: Exit = Exit {
    pcs: [0x0026_bf5c, 0x0026_bf5f, 0x0026_bf60],
    answer_flags: true,
};
const VEHICLE_FLAG: Exit = Exit {
    pcs: [0x0026_bf75, 0x0026_bf78, 0x0026_bf79],
    answer_flags: true,
};
const LAST_COMPARE: Exit = Exit {
    pcs: [0x0026_bf96, 0x0026_bf97, 0x0026_bf98],
    answer_flags: false,
};

/// Follows the object table in EDI. ECX holds the root's record once its
/// kind is known.
struct ObjectRecords<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a Guest,
    walking: bool,
    exit: Exit,
}

impl ObjectRecords<'_> {
    fn field(&self, offset: u32) -> u32 {
        self.cpu.ecx.wrapping_add(offset)
    }
}

impl PathfindingObjects for ObjectRecords<'_> {
    type Error = GuestFault;

    fn carrier(&mut self, object: u32) -> Result<u32, GuestFault> {
        if !self.walking {
            let data = self.cpu.edi.wrapping_add(DATA_ARRAY);
            self.cpu.esi = read(self.cpu, self.mem, 0x0026_bf22, data)?;
            self.walking = true;
        }
        self.cpu.edx = object;
        let index = object & 0xffff;
        logic_flags(self.cpu, index);
        self.cpu.ecx = index * 3;
        let slot = self.cpu.esi.wrapping_add(index * 12 + 8);
        self.cpu.ecx = read(self.cpu, self.mem, 0x0026_bf30, slot)?;
        let carrier = self.field(0x14);
        self.cpu.ecx = read(self.cpu, self.mem, 0x0026_bf34, carrier)?;
        let carrier = self.cpu.ecx;
        sub_flags(self.cpu, carrier, NONE, 32);
        Ok(carrier)
    }

    fn kind(&mut self, root: u32) -> Result<i8, GuestFault> {
        let data = self.cpu.edi.wrapping_add(DATA_ARRAY);
        self.cpu.ecx = read(self.cpu, self.mem, 0x0026_bf3c, data)?;
        let index = root & 0xffff;
        logic_flags(self.cpu, index);
        self.cpu.edx = index * 3;
        let slot = self.field(index * 12 + 8);
        self.cpu.ecx = read(self.cpu, self.mem, 0x0026_bf48, slot)?;
        let at = self.field(0xaa);
        let kind = byte(self.cpu, self.mem, 0x0026_bf4c, at)? as i8;
        self.cpu.edx = kind as u32;
        test(self.cpu, kind as u32);
        Ok(kind)
    }

    fn biped_location(&mut self, _: u32) -> Result<u32, GuestFault> {
        self.exit = LAST_COMPARE;
        let at = self.field(0x354);
        let location = read(self.cpu, self.mem, 0x0026_bf7a, at)?;
        sub_flags(self.cpu, location, NONE, 32);
        Ok(location)
    }

    fn biped_stamp(&mut self, _: u32) -> Result<u32, GuestFault> {
        let at = self.field(0x350);
        self.cpu.edx = read(self.cpu, self.mem, 0x0026_bf83, at)?;
        Ok(self.cpu.edx)
    }

    fn tick(&mut self) -> Result<u32, GuestFault> {
        self.cpu.ecx = read(self.cpu, self.mem, 0x0026_bf89, GAME_TIME)?;
        let at = self.field(8);
        let tick = read(self.cpu, self.mem, 0x0026_bf8f, at)?;
        let stamp = self.cpu.edx;
        sub_flags(self.cpu, stamp, tick, 32);
        Ok(tick)
    }

    fn vehicle_state(&mut self, _: u32) -> Result<u8, GuestFault> {
        self.exit = LAST_COMPARE;
        sub_flags(self.cpu, VEHICLE as u32, VEHICLE as u32, 32);
        let at = self.field(0x17c);
        let state = byte(self.cpu, self.mem, 0x0026_bf61, at)?;
        sub_flags(self.cpu, u32::from(state), FLAGGED_VEHICLE_STATE.into(), 8);
        Ok(state)
    }

    fn vehicle_flags(&mut self, _: u32) -> Result<u8, GuestFault> {
        self.exit = VEHICLE_FLAG;
        let at = self.field(0x12c);
        byte(self.cpu, self.mem, 0x0026_bf6a, at)
    }
}

pub(super) fn object_pathfinding_immediate(
    entry: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let object = cpu.ecx;
    let saved_esi = cpu.esi;
    push_at(cpu, mem, entry, saved_esi)?;
    set_al(cpu, 0);
    cpu.edx = NONE;
    sub_flags(cpu, object, NONE, 32);
    let saved_edi = cpu.edi;
    push_at(cpu, mem, 0x0026_bf19, saved_edi)?;
    cpu.edi = read(cpu, mem, 0x0026_bf1a, OBJECT_TABLE)?;

    let mut objects = ObjectRecords {
        cpu,
        mem,
        walking: false,
        exit: UNPLACED_KIND,
    };
    let answer = has_immediate_place(&mut objects, object)?;
    let Exit {
        pcs: [restore_edi, restore_esi, return_pc],
        answer_flags,
    } = objects.exit;

    set_al(cpu, answer.into());
    if answer_flags {
        logic_flags(cpu, answer.into());
    }
    cpu.edi = pop_at(cpu, mem, restore_edi)?;
    cpu.esi = pop_at(cpu, mem, restore_esi)?;
    ret(cpu, mem, return_pc, 0)
}
