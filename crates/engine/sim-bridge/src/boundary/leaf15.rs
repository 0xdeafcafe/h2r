use crate::behavior_math::cpu::shl;
use guest_callback::site::{
    add_flags, byte, imul, logic_flags, pop_at, push_at, read, ret, sub_flags, word,
};
use guest_layout::{datum::layout::DATA, points};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_objects::{
    liquid_state_queries::{self, LiquidId, LiquidStates},
    scenery_lightmapping::{self, LightmappingPolicy, SceneryDefinitions},
};

const LIQUID_ARRAY: u32 = 0x004e_031c;
const ARRAY_ACTIVE: u32 = 0x29;
const LIQUID_SIZE: u32 = 0x110;
const LIQUID_OBJECT: u32 = 0x0c;
const LIQUID_ARCS: u32 = 0x20;
const ARC_SIZE: u32 = 0x50;

#[derive(Clone, Copy)]
enum LiquidResult {
    Arc,
    Object,
}

struct LiquidAccess<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
    result: LiquidResult,
}

impl LiquidStates for LiquidAccess<'_> {
    type Array = u32;
    type Liquid = u32;
    type ArcState = u32;
    type ObjectIndex = u32;
    type Error = GuestFault;

    fn array(&mut self) -> Result<Option<u32>, GuestFault> {
        let (pc, default) = match self.result {
            LiquidResult::Arc => (0xc4210, 0),
            LiquidResult::Object => (0xc4250, u32::MAX),
        };
        let array = read(self.cpu, self.mem, pc, LIQUID_ARRAY)?;
        self.cpu.edx = array;
        self.cpu.eax = default;
        logic_flags(self.cpu, array);
        Ok((array != 0).then_some(array))
    }

    fn is_active(&mut self, array: u32) -> Result<bool, GuestFault> {
        let (save, load) = match self.result {
            LiquidResult::Arc => (0xc421c, 0xc421d),
            LiquidResult::Object => (0xc425d, 0xc425e),
        };
        let ebx = self.cpu.ebx;
        push_at(self.cpu, self.mem, save, ebx)?;
        let active = byte(self.cpu, self.mem, load, array.wrapping_add(ARRAY_ACTIVE))?;
        self.cpu.ebx = (ebx & !0xff) | u32::from(active);
        logic_flags(self.cpu, active as i8 as i32 as u32);
        if matches!(self.result, LiquidResult::Object) {
            self.cpu.ebx = pop_at(self.cpu, self.mem, 0xc4263)?;
        }
        Ok(active != 0)
    }

    fn liquid_id(&mut self) -> LiquidId {
        let id = self.cpu.ecx;
        sub_flags(self.cpu, id, u32::MAX, 32);
        LiquidId::from_raw(id)
    }

    fn liquid(&mut self, array: u32, slot: u16) -> Result<u32, GuestFault> {
        let pc = match self.result {
            LiquidResult::Arc => 0xc4229,
            LiquidResult::Object => 0xc426b,
        };
        let data = read(self.cpu, self.mem, pc, array.wrapping_add(DATA))?;
        let offset = imul(self.cpu, u32::from(slot), LIQUID_SIZE);
        let liquid = data.wrapping_add(offset);
        match self.result {
            LiquidResult::Arc => {
                self.cpu.ebx = data;
                add_flags(self.cpu, offset, data);
                self.cpu.ecx = liquid;
            }
            LiquidResult::Object => {
                self.cpu.eax = data;
                self.cpu.ecx = offset;
            }
        }
        Ok(liquid)
    }

    fn arc(&mut self, liquid: u32, index: i32) -> u32 {
        const ARC_WORDS: u32 = ARC_SIZE / 16;
        let offset = shl(self.cpu, (index as u32).wrapping_mul(ARC_WORDS), 4);
        liquid.wrapping_add(offset).wrapping_add(LIQUID_ARCS)
    }

    fn object(&mut self, liquid: u32) -> Result<u32, GuestFault> {
        read(
            self.cpu,
            self.mem,
            0xc427a,
            liquid.wrapping_add(LIQUID_OBJECT),
        )
    }
}

pub(super) fn liquid_arc_state(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let arc = cpu.esi as i32;
    let entry_sp = cpu.esp;
    let mut access = LiquidAccess {
        cpu,
        mem,
        result: LiquidResult::Arc,
    };
    let state = liquid_state_queries::arc_state(&mut access, arc)?;
    cpu.eax = state.unwrap_or(0);
    if cpu.esp != entry_sp {
        cpu.ebx = pop_at(cpu, mem, 0xc4244)?;
    }
    ret(cpu, mem, 0xc4245, 0)
}

pub(super) fn liquid_object_index(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let mut access = LiquidAccess {
        cpu,
        mem,
        result: LiquidResult::Object,
    };
    let index = liquid_state_queries::object_index(&mut access)?;
    cpu.eax = index.unwrap_or(u32::MAX);
    ret(cpu, mem, 0xc427e, 0)
}

struct SceneryAccess<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a Guest,
}

impl SceneryDefinitions for SceneryAccess<'_> {
    type Object = u32;
    type Definition = u32;
    type Error = GuestFault;

    fn object(&mut self, slot: u16) -> Result<u32, GuestFault> {
        let array = read(self.cpu, self.mem, 0x10a0b0, points::OBJECTS.base)?;
        self.cpu.ecx = array;
        let headers = read(self.cpu, self.mem, 0x10a0b6, array.wrapping_add(DATA))?;
        self.cpu.edx = headers;
        let slot = u32::from(slot);
        logic_flags(self.cpu, slot);
        self.cpu.eax = slot * 3;
        let at = headers.wrapping_add(slot * 12 + 8);
        let body = read(self.cpu, self.mem, 0x10a0c1, at)?;
        self.cpu.eax = body;
        Ok(body)
    }

    fn definition_slot(&mut self, body: u32) -> Result<u16, GuestFault> {
        let tag = read(self.cpu, self.mem, 0x10a0c5, body)?;
        self.cpu.ecx = tag;
        Ok(tag as u16)
    }

    fn definition(&mut self, slot: u16) -> Result<u32, GuestFault> {
        let tags = read(self.cpu, self.mem, 0x10a0c7, points::TAG_ENTRIES.base)?;
        self.cpu.edx = tags;
        let slot = u32::from(slot);
        logic_flags(self.cpu, slot);
        let offset = shl(self.cpu, slot, 4);
        self.cpu.ecx = offset;
        let definition = read(self.cpu, self.mem, 0x10a0d6, tags.wrapping_add(offset + 8))?;
        self.cpu.eax = definition;
        Ok(definition)
    }

    fn lightmapping(&mut self, definition: u32) -> Result<LightmappingPolicy, GuestFault> {
        word(self.cpu, self.mem, 0x10a0da, definition.wrapping_add(0xc0))
            .map(|raw| LightmappingPolicy(raw as i16))
    }
}

pub(super) fn scenery_lightmapping_policy(
    _: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let object_slot = cpu.eax as u16;
    let mut access = SceneryAccess { cpu, mem };
    let policy = scenery_lightmapping::lightmapping_policy(&mut access, object_slot)?;
    cpu.eax = (cpu.eax & 0xffff_0000) | u32::from(policy.0 as u16);
    ret(cpu, mem, 0x10a0e1, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::runner::HARNESS_EXIT;

    const ARC_ENTRY: u32 = 0xc4210;
    const OBJECT_ENTRY: u32 = 0xc4250;
    const LIGHTMAPPING_ENTRY: u32 = 0x10a0b0;
    const BASE: u32 = 0x004e_0000;
    const LENGTH: usize = 0x6000;
    const END: u32 = BASE + LENGTH as u32;
    const SP: u32 = BASE + 0x5000;
    // The global addresses are inside the retail image. Give the original
    // image fixture a separate scratch stack above its last section.
    const STACK: u32 = 0x0060_0000;
    const ARRAY: u32 = BASE + 0x0800;
    const HEADERS: u32 = BASE + 0x1000;
    const BODY: u32 = BASE + 0x1800;
    const TAGS: u32 = BASE + 0x4000;
    const DEFINITION: u32 = BASE + 0x4400;
    const INDEX: u32 = 0xcafe_0002;
    const TAG: u32 = 0x4bad_0003;

    fn site(entry: u32) -> &'static Site {
        super::super::SITES
            .iter()
            .find(|site| site.entry == entry)
            .unwrap()
    }

    fn liquid_world(case: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
        cpu.ecx = if case == 2 { u32::MAX } else { INDEX };
        cpu.esi = [0, 0, 0, 2, u32::MAX, 0x4000_0000, 4][case as usize];
        put(LIQUID_ARRAY, if case == 0 { 0 } else { ARRAY });
        put(ARRAY + ARRAY_ACTIVE, if case == 1 { 0 } else { 0x81 });
        put(ARRAY + DATA, HEADERS);
        put(
            HEADERS + 2 * LIQUID_SIZE + LIQUID_OBJECT,
            if case == 6 { u32::MAX } else { 0xfedc_4567 },
        );
    }

    fn scenery_world(case: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
        cpu.eax = if case == 4 { u32::MAX } else { INDEX };
        let slot = u32::from(cpu.eax as u16);
        // Keep the entry in the small fixture even when the index is 0xffff.
        let headers = (HEADERS + 24).wrapping_sub(slot * 12);
        put(points::OBJECTS.base, ARRAY);
        put(ARRAY + DATA, headers);
        put(HEADERS + 32, BODY);
        put(BODY, if case == 3 { 0xffff_0000 } else { TAG });
        put(points::TAG_ENTRIES.base, TAGS);
        put(TAGS + 8, DEFINITION);
        put(TAGS + 3 * 16 + 8, DEFINITION);
        put(DEFINITION + 0xc0, [0, 1, 2, 0xffff, 0x8000][case as usize]);
    }

    fn world(entry: u32, case: u32, cpu: &mut CpuAbi, put: &mut dyn FnMut(u32, u32)) {
        put(cpu.esp, HARNESS_EXIT);
        match entry {
            ARC_ENTRY | OBJECT_ENTRY => liquid_world(case, cpu, put),
            LIGHTMAPPING_ENTRY => scenery_world(case, cpu, put),
            _ => unreachable!(),
        }
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn original_liquid_arc_state() {
        compare(
            std::slice::from_ref(site(ARC_ENTRY)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(BASE, LENGTH), (STACK, 0x1000)],
                sp: STACK + 0x800,
                cases: 7,
                world,
                answer: |_, _, _| None,
            },
        );
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn original_liquid_object_index() {
        compare(
            std::slice::from_ref(site(OBJECT_ENTRY)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(BASE, LENGTH), (STACK, 0x1000)],
                sp: STACK + 0x800,
                cases: 7,
                world,
                answer: |_, _, _| None,
            },
        );
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn original_scenery_lightmapping() {
        compare(
            std::slice::from_ref(site(LIGHTMAPPING_ENTRY)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(BASE, LENGTH), (STACK, 0x1000)],
                sp: STACK + 0x800,
                cases: 5,
                world,
                answer: |_, _, _| None,
            },
        );
    }

    fn compare_fault(
        entry: u32,
        length: usize,
        case: u32,
        change: impl FnOnce(&mut CpuAbi, &mut dyn FnMut(u32, u32)),
    ) {
        let mut bytes = vec![0x5a; length];
        let mut cpu = CpuAbi {
            eip: entry,
            esp: SP,
            eax: INDEX,
            ebx: 0x1234_5678,
            ecx: 0xaaaa_5555,
            edx: 0x7654_3210,
            eflags: 0x8d7,
            ..CpuAbi::default()
        };
        cpu.x87.tag = 0xffff;
        let mut put = |at, value: u32| {
            let from = (at - BASE) as usize;
            bytes[from..from + 4].copy_from_slice(&value.to_le_bytes());
        };
        if entry == LIGHTMAPPING_ENTRY {
            // The tag-table global itself is outside the shortened fixture.
            if length == 0x3000 {
                put(points::OBJECTS.base, ARRAY);
                put(ARRAY + DATA, HEADERS);
                put(HEADERS + 2 * 12 + 8, BODY);
                put(BODY, TAG);
            } else if length >= LENGTH {
                scenery_world(case, &mut cpu, &mut put);
            }
        } else if length >= LENGTH {
            liquid_world(case, &mut cpu, &mut put);
        }
        change(&mut cpu, &mut put);
        compare_leaf_faults(site(entry), BASE, &bytes, &[cpu]);
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn original_liquid_faults() {
        for entry in [ARC_ENTRY, OBJECT_ENTRY] {
            compare_fault(entry, 0x100, 3, |_, _| {});
            compare_fault(entry, LENGTH, 3, |cpu, _| cpu.esp = BASE);
            compare_fault(entry, LENGTH, 3, |_, put| put(LIQUID_ARRAY, END));
            compare_fault(entry, LENGTH, 3, |_, put| {
                let array = END - 0x30;
                put(LIQUID_ARRAY, array);
                put(array + ARRAY_ACTIVE, 0x81);
            });
            for case in [0, 1, 2, 3] {
                compare_fault(entry, LENGTH, case, |cpu, _| cpu.esp = END);
            }
        }
        compare_fault(OBJECT_ENTRY, LENGTH, 3, |_, put| put(ARRAY + DATA, END));
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn original_scenery_lightmapping_faults() {
        compare_fault(LIGHTMAPPING_ENTRY, 0x100, 0, |_, _| {});
        compare_fault(LIGHTMAPPING_ENTRY, LENGTH, 0, |_, put| {
            put(points::OBJECTS.base, END)
        });
        compare_fault(LIGHTMAPPING_ENTRY, LENGTH, 0, |_, put| {
            put(ARRAY + DATA, END)
        });
        compare_fault(LIGHTMAPPING_ENTRY, LENGTH, 0, |_, put| {
            put(HEADERS + 2 * 12 + 8, END)
        });
        compare_fault(LIGHTMAPPING_ENTRY, 0x3000, 0, |_, _| {});
        compare_fault(LIGHTMAPPING_ENTRY, LENGTH, 0, |_, put| {
            put(points::TAG_ENTRIES.base, END)
        });
        compare_fault(LIGHTMAPPING_ENTRY, LENGTH, 0, |_, put| {
            put(TAGS + 3 * 16 + 8, END)
        });
        compare_fault(LIGHTMAPPING_ENTRY, LENGTH, 0, |cpu, _| cpu.esp = END);
    }
}
