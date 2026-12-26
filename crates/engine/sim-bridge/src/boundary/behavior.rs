use guest_callback::site::{
    add_flags, imul, logic_flags, pop_at, push_at, read, ret, set_byte, set_word, stack, sub_flags,
    word, write,
};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_ai::behavior_vehicle_flip_control::{
    ALERT_LEVEL, FlipControl, JointAim, VehicleInteraction, control_vehicle_flip,
};
use sim_ai::behaviour::action::LookRequest;

const ACTOR_TABLE: u32 = 0x004f_55f0;
const JOINT_TABLE: u32 = 0x0050_2424;
const DATA_ARRAY: u32 = 0x44;
const ACTOR_STRIDE: u32 = 0x888;
const JOINT_STRIDE: u32 = 0xbc;
const DIRECTION_WEIGHT: u32 = 0x0045_dc5c;

pub(super) fn vehicle_flip_control(
    _entry: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    cpu.ecx = read(cpu, mem, 0x001b_dd70, ACTOR_TABLE)?;
    cpu.eax = stack(cpu, mem, 0x001b_dd76, 4)?;
    let saved_esi = cpu.esi;
    push_at(cpu, mem, 0x001b_dd7a, saved_esi)?;
    cpu.esi = read(cpu, mem, 0x001b_dd7b, JOINT_TABLE)?;
    let joint_data = cpu.esi.wrapping_add(DATA_ARRAY);
    cpu.esi = read(cpu, mem, 0x001b_dd81, joint_data)?;
    let saved_edi = cpu.edi;
    push_at(cpu, mem, 0x001b_dd84, saved_edi)?;
    let actor_data = cpu.ecx.wrapping_add(DATA_ARRAY);
    cpu.edi = read(cpu, mem, 0x001b_dd85, actor_data)?;
    cpu.ecx = stack(cpu, mem, 0x001b_dd88, 0x10)?;
    let joint_handle = cpu.ecx.wrapping_add(0x10);
    cpu.edx = read(cpu, mem, 0x001b_dd8c, joint_handle)?;

    let joint_index = cpu.edx & 0xffff;
    let actor_index = cpu.eax & 0xffff;
    cpu.edx = imul(cpu, joint_index, JOINT_STRIDE);
    cpu.eax = imul(cpu, actor_index, ACTOR_STRIDE);
    cpu.esi = cpu.esi.wrapping_add(cpu.edx).wrapping_add(0x80);
    cpu.edx = stack(cpu, mem, 0x001b_ddad, 0x14)?;
    let actor_offset = cpu.eax;
    let actor_data = cpu.edi;
    add_flags(cpu, actor_offset, actor_data);
    cpu.eax = actor_offset.wrapping_add(actor_data);

    let mut args = FlipArgs {
        cpu,
        mem,
        restore_edi: Some(0x001b_de71),
        restore_esi: 0x001b_de72,
        return_pc: 0x001b_de73,
    };
    control_vehicle_flip(&mut args)?;
    if let Some(pc) = args.restore_edi {
        args.cpu.edi = pop_at(args.cpu, args.mem, pc)?;
    }
    args.cpu.esi = pop_at(args.cpu, args.mem, args.restore_esi)?;
    ret(args.cpu, args.mem, args.return_pc, 12)
}

struct FlipArgs<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
    restore_edi: Option<u32>,
    restore_esi: u32,
    return_pc: u32,
}

impl FlipArgs<'_> {
    fn write_look(
        &mut self,
        request: LookRequest,
        priority_pc: u32,
        mode_pc: u32,
    ) -> Result<(), GuestFault> {
        let actor = self.cpu.eax;
        let [(priority_offset, priority), (mode_offset, mode)] = request.actor_words();
        set_word(
            self.cpu,
            self.mem,
            priority_pc,
            actor.wrapping_add(priority_offset),
            priority,
        )?;
        set_word(
            self.cpu,
            self.mem,
            mode_pc,
            actor.wrapping_add(mode_offset),
            mode,
        )
    }
}

impl FlipControl for FlipArgs<'_> {
    type Error = GuestFault;

    fn joint_active(&mut self) -> Result<bool, GuestFault> {
        let joint_state = self.cpu.edx;
        let active = word(self.cpu, self.mem, 0x001b_ddb3, joint_state.wrapping_add(2))?;
        sub_flags(self.cpu, u32::from(active), 0, 16);
        Ok(active != 0)
    }

    fn awareness_level(&mut self) -> Result<i16, GuestFault> {
        let actor = self.cpu.eax;
        let level = word(self.cpu, self.mem, 0x001b_ddba, actor.wrapping_add(0x86))?;
        sub_flags(self.cpu, u32::from(level), ALERT_LEVEL as u32, 16);
        Ok(level as i16)
    }

    fn participant_flags(&mut self) -> Result<u16, GuestFault> {
        let behavior = self.cpu.ecx;
        let flags = word(self.cpu, self.mem, 0x001b_ddf8, behavior.wrapping_add(0x1c))?;
        self.cpu.edx = (self.cpu.edx & !0xffff) | u32::from(flags);
        Ok(flags)
    }

    fn follow_target(&mut self, look: LookRequest) -> Result<(), GuestFault> {
        self.write_look(look, 0x001b_ddc2, 0x001b_ddcb)
    }

    fn focus_on_target(&mut self, look: LookRequest, track_target: bool) -> Result<(), GuestFault> {
        self.cpu.edi = pop_at(self.cpu, self.mem, 0x001b_ddda)?;
        self.restore_edi = None;
        self.restore_esi = 0x001b_ddf4;
        self.return_pc = 0x001b_ddf5;
        let actor = self.cpu.eax;
        set_byte(
            self.cpu,
            self.mem,
            0x001b_dddb,
            actor.wrapping_add(0x488),
            u8::from(track_target),
        )?;
        self.write_look(look, 0x001b_dde2, 0x001b_ddeb)
    }

    fn joint_direction_weight(&mut self) -> Result<f32, GuestFault> {
        // The last TEST set the flags of a nonzero single bit.
        logic_flags(self.cpu, 0x10);
        let weight = read(self.cpu, self.mem, 0x001b_de06, DIRECTION_WEIGHT)?;
        self.cpu.xmm[0].fill(0);
        self.cpu.xmm[0][..4].copy_from_slice(&weight.to_le_bytes());
        Ok(f32::from_bits(weight))
    }

    fn face_joint_direction(&mut self, aim: JointAim) -> Result<(), GuestFault> {
        let joint = self.cpu.esi;
        add_flags(self.cpu, joint, 8);
        self.cpu.esi = joint.wrapping_add(8);
        self.write_look(aim.look, 0x001b_de11, 0x001b_de1a)?;

        let actor = self.cpu.eax;
        let direction = self.cpu.esi;
        let destination = actor.wrapping_add(0x424);
        let x = read(self.cpu, self.mem, 0x001b_de23, direction)?;
        self.cpu.edx = x;
        self.cpu.ecx = destination;
        write(self.cpu, self.mem, 0x001b_de2b, destination, x)?;
        let y = read(self.cpu, self.mem, 0x001b_de2d, direction.wrapping_add(4))?;
        self.cpu.edx = y;
        write(
            self.cpu,
            self.mem,
            0x001b_de30,
            destination.wrapping_add(4),
            y,
        )?;
        let z = read(self.cpu, self.mem, 0x001b_de33, direction.wrapping_add(8))?;
        self.cpu.edx = z;
        self.cpu.edi = pop_at(self.cpu, self.mem, 0x001b_de36)?;
        self.restore_edi = None;
        self.restore_esi = 0x001b_de49;
        self.return_pc = 0x001b_de4a;
        write(
            self.cpu,
            self.mem,
            0x001b_de37,
            destination.wrapping_add(8),
            z,
        )?;
        set_byte(
            self.cpu,
            self.mem,
            0x001b_de3a,
            actor.wrapping_add(0x44d),
            u8::from(aim.enable_aim),
        )?;
        write(
            self.cpu,
            self.mem,
            0x001b_de41,
            actor.wrapping_add(0x4cc),
            aim.weight.to_bits(),
        )
    }

    fn interact_with_vehicle(&mut self, request: VehicleInteraction) -> Result<(), GuestFault> {
        // Either rejected bit leaves the flags of a zero TEST result.
        logic_flags(self.cpu, 0);
        let actor = self.cpu.eax;
        set_word(
            self.cpu,
            self.mem,
            0x001b_de4d,
            actor.wrapping_add(0x430),
            request.priority,
        )?;
        set_word(
            self.cpu,
            self.mem,
            0x001b_de56,
            actor.wrapping_add(0x434),
            request.target_mode as u16,
        )?;
        let vehicle_arg = self.cpu.ecx.wrapping_add(0x20);
        let vehicle = read(self.cpu, self.mem, 0x001b_de5f, vehicle_arg)?;
        self.cpu.ecx = vehicle;
        write(
            self.cpu,
            self.mem,
            0x001b_de62,
            actor.wrapping_add(0x438),
            vehicle,
        )?;
        set_word(
            self.cpu,
            self.mem,
            0x001b_de68,
            actor.wrapping_add(0x444),
            request.seat.unwrap_or(u16::MAX),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::runner::HARNESS_EXIT;

    const ENTRY: u32 = 0x001b_dd70;
    const BASE: u32 = 0x0045_d000;
    const END: u32 = 0x0050_3000;
    const SP: u32 = 0x004f_f000;
    const ACTORS: u32 = 0x004f_c000;
    const JOINTS: u32 = 0x004f_c100;
    const ACTOR_DATA: u32 = 0x004f_d000;
    const JOINT_DATA: u32 = 0x004f_e000;
    const BEHAVIOR: u32 = 0x004f_c200;
    const JOINT_STATE: u32 = 0x004f_c300;
    const ACTOR_HANDLE: u32 = 0xa127_0002;
    const JOINT_HANDLE: u32 = 0x43ab_0003;
    const ACTOR_OFFSET: u32 = 2 * ACTOR_STRIDE;
    const JOINT_OFFSET: u32 = 3 * JOINT_STRIDE;
    const SUCCESS_SP: u32 = 0x0060_0800;
    const REGIONS: [(u32, usize); 4] = [
        (0x0060_0000, 0x1000),
        (BASE, 0x1000),
        (0x004f_5000, 0x1000),
        (0x004f_c000, (END - 0x004f_c000) as usize),
    ];

    fn site() -> &'static Site {
        super::super::SITES
            .iter()
            .find(|site| site.entry == ENTRY)
            .expect("vehicle flip control is registered")
    }

    struct Scene {
        sp: u32,
        actors: u32,
        joints: u32,
        actor_data: u32,
        joint_data: u32,
        behavior: u32,
        joint_state: u32,
        active: u16,
        awareness: i16,
        flags: u16,
        weight: u32,
    }

    impl Scene {
        fn active(flags: u16) -> Self {
            Self {
                sp: SP,
                actors: ACTORS,
                joints: JOINTS,
                actor_data: ACTOR_DATA,
                joint_data: JOINT_DATA,
                behavior: BEHAVIOR,
                joint_state: JOINT_STATE,
                active: 1,
                awareness: 7,
                flags,
                weight: 0.6_f32.to_bits(),
            }
        }

        fn put(&self, put: &mut dyn FnMut(u32, u32)) {
            let actor = self.actor_data + ACTOR_OFFSET;
            let direction = self.joint_data + JOINT_OFFSET + 0x88;
            put(ACTOR_TABLE, self.actors);
            put(JOINT_TABLE, self.joints);
            put(self.actors + DATA_ARRAY, self.actor_data);
            put(self.joints + DATA_ARRAY, self.joint_data);
            put(self.sp, HARNESS_EXIT);
            put(self.sp + 4, ACTOR_HANDLE);
            put(self.sp + 8, self.behavior);
            put(self.sp + 12, self.joint_state);
            put(self.behavior + 0x10, JOINT_HANDLE);
            put(self.behavior + 0x1c, 0x9a8b_0000 | u32::from(self.flags));
            put(self.behavior + 0x20, 0x84cd_002f);
            put(self.joint_state, (u32::from(self.active) << 16) | 0x53a5);
            put(actor + 0x86, u32::from(self.awareness as u16));
            put(direction, 0.25_f32.to_bits());
            put(direction + 4, (-0.75_f32).to_bits());
            put(direction + 8, (-0.0_f32).to_bits());
            put(DIRECTION_WEIGHT, self.weight);
        }
    }

    #[test]
    #[ignore = "requires the original default.xbe in H2_XBE"]
    fn vehicle_flip_control_matches_original() {
        compare(
            std::slice::from_ref(site()),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &REGIONS,
                sp: SUCCESS_SP,
                cases: 8,
                world: |_, case, _, put| {
                    let scene = match case {
                        0 => Scene {
                            active: 0,
                            awareness: 6,
                            ..Scene::active(0)
                        },
                        1 => Scene {
                            active: 0,
                            awareness: 7,
                            ..Scene::active(0x12)
                        },
                        2 => Scene {
                            active: 0,
                            awareness: i16::MIN,
                            ..Scene::active(0x12)
                        },
                        3 => Scene::active(0),
                        4 => Scene::active(2),
                        5 => Scene::active(0x10),
                        6 => Scene::active(0x12),
                        7 => Scene {
                            active: 0x8000,
                            weight: 0x7f80_1234,
                            ..Scene::active(0x8492)
                        },
                        _ => unreachable!(),
                    };
                    Scene { sp: SUCCESS_SP, ..scene }.put(put);
                },
                answer: |_, _, _| unreachable!("vehicle flip control has no calls"),
            },
        );
    }

    #[test]
    #[ignore = "requires the original default.xbe in H2_XBE"]
    fn vehicle_flip_control_matches_each_reachable_read_fault() {
        for (base, end, scene) in [
            // Table pointers and the first stack argument.
            (0x004f_6000, END, Scene::active(0x12)),
            (
                BASE,
                END,
                Scene {
                    sp: END - 4,
                    ..Scene::active(0x12)
                },
            ),
            (BASE, 0x0050_2000, Scene::active(0x12)),
            // Data array bases.
            (
                BASE,
                END,
                Scene {
                    joints: END - DATA_ARRAY,
                    ..Scene::active(0x12)
                },
            ),
            (
                BASE,
                END,
                Scene {
                    actors: END - DATA_ARRAY,
                    ..Scene::active(0x12)
                },
            ),
            // Behaviour state, joint handle and joint state.
            (
                BASE,
                END,
                Scene {
                    sp: END - 8,
                    ..Scene::active(0x12)
                },
            ),
            (
                BASE,
                END,
                Scene {
                    behavior: END - 0x10,
                    ..Scene::active(0x12)
                },
            ),
            (
                BASE,
                END,
                Scene {
                    sp: END - 12,
                    ..Scene::active(0x12)
                },
            ),
            (
                BASE,
                END,
                Scene {
                    joint_state: END - 2,
                    ..Scene::active(0x12)
                },
            ),
            // Inactive joint: actor awareness.
            (
                BASE,
                END,
                Scene {
                    active: 0,
                    actor_data: END - 0x86 - ACTOR_OFFSET,
                    ..Scene::active(0)
                },
            ),
            // Active joint: participant flags and alignment weight.
            (
                BASE,
                END,
                Scene {
                    behavior: END - 0x1c,
                    ..Scene::active(0x12)
                },
            ),
            (BASE + 0x1000, END, Scene::active(0x12)),
            // Each component of the alignment direction.
            (
                BASE,
                END,
                Scene {
                    joint_data: END - 0x88 - JOINT_OFFSET,
                    ..Scene::active(0x12)
                },
            ),
            (
                BASE,
                END,
                Scene {
                    joint_data: END - 0x8c - JOINT_OFFSET,
                    ..Scene::active(0x12)
                },
            ),
            (
                BASE,
                END,
                Scene {
                    joint_data: END - 0x90 - JOINT_OFFSET,
                    ..Scene::active(0x12)
                },
            ),
            // A participant that still needs to issue the interaction request.
            (
                BASE,
                END,
                Scene {
                    behavior: END - 0x20,
                    ..Scene::active(2)
                },
            ),
        ] {
            let mut bytes = vec![0xa5; (end - base) as usize];
            scene.put(&mut |at, value| {
                for (offset, byte) in value.to_le_bytes().into_iter().enumerate() {
                    let offset = at.wrapping_sub(base) as usize + offset;
                    if let Some(target) = bytes.get_mut(offset) {
                        *target = byte;
                    }
                }
            });
            let cpu = CpuAbi {
                eip: ENTRY,
                esp: scene.sp,
                eax: 0x1122_3344,
                ecx: 0x2233_4455,
                edx: 0x3344_5566,
                esi: 0x4455_6677,
                edi: 0x5566_7788,
                eflags: 0x8d7,
                xmm: [[0x55; 16]; 8],
                ..CpuAbi::default()
            };
            compare_leaf_faults(site(), base, &bytes, &[cpu]);
        }
    }
}
