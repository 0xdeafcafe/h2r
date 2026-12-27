use guest_callback::site::{
    Run, imul, logic_flags, pop_at, push_at, read, ret, set_al, stack, sub_flags, word,
};
use runtime::{CpuAbi, Guest};
use sim_game::visibility_regions::{ClusterIndex, cluster_index_after};
use sim_objects::hud_fade::{self, FadeSource};

const REGION_STRIDE: u32 = 0x1a;
const REGION_CLUSTER: u32 = 0xa6e;
const HUD_FADE_VALUES: u32 = 0x004e_69c0;
const FULL_OPACITY: u32 = 0x0045_dbc0;

const _: [Run; 2] = [compare_region_cluster_indices, get_global_hud_fade];

pub(super) fn compare_region_cluster_indices(
    _: u32,
    c: &mut CpuAbi,
    g: &mut Guest,
) -> guest_callback::Result {
    c.ecx = stack(c, g, 0x0013_4950, 4)?;
    c.edx = stack(c, g, 0x0013_4954, 8)?;
    let left_index = c.ecx;
    c.ecx = imul(c, left_index, REGION_STRIDE);
    c.eax = stack(c, g, 0x0013_495b, 12)?;
    let right_index = c.edx;
    c.edx = imul(c, right_index, REGION_STRIDE);

    let clusters = c.eax.wrapping_add(REGION_CLUSTER);
    let left_address = clusters.wrapping_add(c.ecx);
    let left = word(c, g, 0x0013_4962, left_address)?;
    c.ecx = (c.ecx & 0xffff_0000) | u32::from(left);
    let saved_ebx = c.ebx;
    push_at(c, g, 0x0013_496a, saved_ebx)?;
    c.ebx = 0;
    logic_flags(c, 0);
    let right_address = clusters.wrapping_add(c.edx);
    let right = word(c, g, 0x0013_496d, right_address)?;
    let after = cluster_index_after(ClusterIndex(left as i16), ClusterIndex(right as i16));
    sub_flags(c, u32::from(left), u32::from(right), 16);
    c.ebx = u32::from(after);
    set_al(c, u8::from(after));
    c.ebx = pop_at(c, g, 0x0013_497a)?;
    ret(c, g, 0x0013_497b, 12)
}

pub(super) fn get_global_hud_fade(_: u32, c: &mut CpuAbi, g: &mut Guest) -> guest_callback::Result {
    let user = c.eax;
    // Serialize the selected value and the flags at its read instruction.
    let (address, load_pc, return_pc) = match hud_fade::source_for_output_user(user as i32) {
        FadeSource::User(slot) => {
            sub_flags(c, user, sim_objects::hud_aux::USERS as u32, 32);
            (
                HUD_FADE_VALUES + 4 * u32::from(slot),
                0x0013_92b2,
                0x0013_92bb,
            )
        }
        FadeSource::Unassigned => {
            logic_flags(c, user);
            (FULL_OPACITY, 0x0013_92bc, 0x0013_92c4)
        }
        FadeSource::OutsideLocalUsers => {
            sub_flags(c, user, sim_objects::hud_aux::USERS as u32, 32);
            (FULL_OPACITY, 0x0013_92bc, 0x0013_92c4)
        }
    };
    c.xmm[0] = u128::from(read(c, g, load_pc, address)?).to_le_bytes();
    ret(c, g, return_pc, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::{CpuAbi, runner::HARNESS_EXIT};

    const REGION_COMPARE: u32 = 0x0013_4950;
    const HUD_FADE: u32 = 0x0013_92a9;
    const BASE: u32 = 0x0060_0000;
    const SIZE: usize = 0x1000;
    const END: u32 = BASE + SIZE as u32;
    const SP: u32 = BASE + 0x800;
    const FIRST_CLUSTER: u32 = BASE + 0x100;
    const VISIBILITY: u32 = FIRST_CLUSTER - REGION_CLUSTER;

    fn site(entry: u32) -> &'static Site {
        super::super::SITES
            .iter()
            .find(|site| site.entry == entry)
            .unwrap()
    }

    fn initial(entry: u32, sp: u32) -> CpuAbi {
        let mut cpu = CpuAbi {
            eip: entry,
            esp: sp,
            eax: 0x1234_5678,
            ecx: 0x2345_6789,
            edx: 0x3456_789a,
            ebx: 0x4567_89ab,
            ebp: 0x5678_9abc,
            esi: 0x6789_abcd,
            edi: 0x789a_bcde,
            eflags: 0x8d7,
            xmm: [[0x55; 16]; 8],
            ..CpuAbi::default()
        };
        cpu.x87.tag = 0xffff;
        cpu
    }

    fn put(bytes: &mut [u8], address: u32, value: u32) {
        let offset = (address - BASE) as usize;
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn visibility_cluster_order_matches_the_original() {
        compare(
            std::slice::from_ref(site(REGION_COMPARE)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(BASE, SIZE)],
                sp: SP,
                cases: 6,
                world: |_, case, _, put| {
                    let [left, right] = [
                        [7i16, 5],
                        [5, 7],
                        [-1, -1],
                        [i16::MIN, i16::MAX],
                        [i16::MAX, i16::MIN],
                        [7, 5],
                    ][case as usize];
                    let left_index = if case == 5 { 0x8000_0000 } else { 0 };
                    put(SP, HARNESS_EXIT);
                    put(SP + 4, left_index);
                    put(SP + 8, 1);
                    put(SP + 12, VISIBILITY);
                    put(FIRST_CLUSTER, u32::from(left as u16));
                    put(FIRST_CLUSTER + REGION_STRIDE, u32::from(right as u16));
                },
                answer: |_, _, _| None,
            },
        );
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn visibility_cluster_order_preserves_fault_state() {
        let site = site(REGION_COMPARE);
        // End the mapped region immediately before each successive argument.
        let mut ram = vec![0x5a; SIZE];
        put(&mut ram, END - 4, 2);
        put(&mut ram, END - 8, 1);
        let missing_argument = [END - 4, END - 8, END - 12].map(|sp| initial(site.entry, sp));
        compare_leaf_faults(site, BASE, &ram, &missing_argument);

        put(&mut ram, SP + 4, 0x8000_0000);
        put(&mut ram, SP + 8, 1);
        put(&mut ram, SP + 12, END - REGION_CLUSTER);
        compare_leaf_faults(site, BASE, &ram, &[initial(site.entry, SP)]);

        put(&mut ram, SP + 12, END - REGION_STRIDE - REGION_CLUSTER);
        compare_leaf_faults(site, BASE, &ram, &[initial(site.entry, SP)]);

        // A successful save implies the restore reads the same mapped word.
        // A single mapped range containing the save and arguments also
        // contains the return word.
        put(&mut ram, BASE + 4, 0);
        put(&mut ram, BASE + 8, 1);
        put(&mut ram, BASE + 12, VISIBILITY);
        compare_leaf_faults(site, BASE, &ram, &[initial(site.entry, BASE)]);
    }

    const USERS: [i32; 8] = [i32::MIN, -1, 0, 1, 2, 3, 4, i32::MAX];

    #[test]
    #[ignore = "requires H2_XBE"]
    fn global_hud_fade_matches_the_original() {
        compare(
            std::slice::from_ref(site(HUD_FADE)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(BASE, SIZE), (HUD_FADE_VALUES, 16), (FULL_OPACITY, 4)],
                sp: SP,
                cases: USERS.len() as u32,
                world: |_, case, cpu, put| {
                    cpu.eax = USERS[case as usize] as u32;
                    put(SP, HARNESS_EXIT);
                    put(FULL_OPACITY, 1.0f32.to_bits());
                    for (slot, value) in [0x8000_0000, 0x3e80_0000, 0x7f80_1234, 0x3f80_0000]
                        .into_iter()
                        .enumerate()
                    {
                        put(HUD_FADE_VALUES + 4 * slot as u32, value);
                    }
                },
                answer: |_, _, _| None,
            },
        );
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn global_hud_fade_preserves_fault_state() {
        let site = site(HUD_FADE);
        let mut stack = vec![0x5a; SIZE];
        put(&mut stack, SP, HARNESS_EXIT);
        let cases = USERS.map(|user| CpuAbi {
            eax: user as u32,
            ..initial(site.entry, SP)
        });
        compare_leaf_faults(site, BASE, &stack, &cases);
        compare_leaf_faults(site, HUD_FADE_VALUES, &[0x5a; 16], &cases[2..6]);
        compare_leaf_faults(site, FULL_OPACITY, &[0x5a; 4], &[cases[1], cases[6]]);
    }
}
