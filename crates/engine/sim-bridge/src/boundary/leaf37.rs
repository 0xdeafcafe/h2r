//! Custom game profile screen ABI. The loader pointers are return values only.
use guest_callback::site::{byte, read, ret, sub_flags};
use runtime::{CpuAbi, Guest, GuestFault, TransferAbi};
use sim_game::custom_game_profile::{GameType, select_loader};

#[cfg(test)]
use super::SITES;

const SAVE_CONTENT_TYPE: u32 = 0x4fd8;
const EDIT_FLAGS: [u32; 2] = [0x4fdc, 0x4fdd];

// The last comparison of the save-content type is visible on a read fault.
// Read offsets follow EditTarget. Return offsets and pointers follow Purpose
// (edit game, play, edit playlist). Slayer shares its last two returns.
struct LoaderAbi {
    game: GameType,
    reads: [u32; 2],
    returns: [u32; 3],
    pointers: [u32; 3],
}

static LOADERS: [LoaderAbi; 7] = [
    LoaderAbi {
        game: GameType::Slayer,
        reads: [0x108, 0x117],
        returns: [0x116, 0x12a, 0x12a],
        pointers: [0x002c_a4cd, 0x002c_a525, 0x002c_a580],
    },
    LoaderAbi {
        game: GameType::King,
        reads: [0xe4, 0xf3],
        returns: [0xf2, 0x107, 0x101],
        pointers: [0x002c_a5d8, 0x002c_a630, 0x002c_a68b],
    },
    LoaderAbi {
        game: GameType::Oddball,
        reads: [0xc0, 0xcf],
        returns: [0xce, 0xe3, 0xdd],
        pointers: [0x002c_a6e3, 0x002c_a73b, 0x002c_a796],
    },
    LoaderAbi {
        game: GameType::Juggernaut,
        reads: [0x9c, 0xab],
        returns: [0xaa, 0xbf, 0xb9],
        pointers: [0x002c_a7ee, 0x002c_a846, 0x002c_a8a1],
    },
    LoaderAbi {
        game: GameType::Ctf,
        reads: [0x78, 0x87],
        returns: [0x86, 0x9b, 0x95],
        pointers: [0x002c_a8f9, 0x002c_a951, 0x002c_a9ac],
    },
    LoaderAbi {
        game: GameType::Assault,
        reads: [0x54, 0x63],
        returns: [0x62, 0x77, 0x71],
        pointers: [0x002c_aa04, 0x002c_aa5c, 0x002c_aab7],
    },
    LoaderAbi {
        game: GameType::Territories,
        reads: [0x30, 0x3f],
        returns: [0x3e, 0x53, 0x4d],
        pointers: [0x002c_ab0f, 0x002c_ab67, 0x002c_abc2],
    },
];

fn loader_abi(game: GameType) -> &'static LoaderAbi {
    LOADERS
        .iter()
        .find(|row| row.game == game)
        .expect("built-in profile loader")
}

pub(super) fn custom_game_profile_loader(
    entry: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
) -> Result<TransferAbi, GuestFault> {
    let screen = cpu.ecx;
    let content = read(cpu, mem, entry, screen.wrapping_add(SAVE_CONTENT_TYPE))?;
    cpu.eax = content;
    let (game, purpose) = select_loader(content as i32, |game, target| {
        let abi = loader_abi(game);
        let i = target as usize;
        // A playlist read follows a zero game-edit byte.
        // The last explicit comparison is against Assault (8).
        let compared = game
            .content_type()
            .expect("built-in save-content type")
            .min(8);
        let (lhs, rhs, width) = [(content, compared, 32), (0, 0, 8)][i];
        sub_flags(cpu, lhs, rhs, width);
        let address = screen.wrapping_add(EDIT_FLAGS[i]);
        let value = byte(cpu, mem, entry + abi.reads[i], address)?;
        sub_flags(cpu, u32::from(value), 0, 8);
        Ok::<_, GuestFault>(value != 0)
    })?;
    let abi = loader_abi(game);
    cpu.eax = abi.pointers[purpose as usize];
    ret(cpu, mem, entry + abi.returns[purpose as usize], 0)
}

#[cfg(test)]
mod tests {
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use guest_callback::site::Site;
    use runtime::{CpuAbi, runner::HARNESS_EXIT};

    const ENTRY: u32 = 0x002c_ac1a;
    const BASE: u32 = 0x0080_0000;
    const SAVE_CONTENT_TYPES: [i32; 14] = [i32::MIN, -1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, i32::MAX];
    const FLAGS: [u16; 4] = [0, 0x0080, 0xff00, 0x7f01];

    fn site() -> &'static Site {
        super::SITES.iter().find(|s| s.entry == ENTRY).unwrap()
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn profile_loaders_match_image() {
        let references: Vec<_> = super::LOADERS.iter().flat_map(|row| row.pointers).collect();
        compare(
            std::slice::from_ref(site()),
            &[],
            &references,
            Fixture {
                virtuals: &[],
                regions: &[(BASE, 0x1000)],
                sp: BASE + 0x800,
                cases: (SAVE_CONTENT_TYPES.len() * FLAGS.len()) as u32,
                world: |_, k, cpu, put| {
                    let k = k as usize;
                    cpu.ecx = BASE - 0x4fd8;
                    put(BASE, SAVE_CONTENT_TYPES[k / FLAGS.len()] as u32);
                    put(BASE + 4, u32::from(FLAGS[k % FLAGS.len()]));
                    put(cpu.esp, HARNESS_EXIT);
                },
                answer: |_, _, _| unreachable!(),
            },
        );
    }

    #[test]
    #[ignore = "requires H2_XBE"]
    fn profile_read_and_return_faults_match_image() {
        // Put the first unavailable field just beyond the mapped region.
        // Leave the return address unmapped for each completed selection.
        let check = |bytes: &[u8]| {
            let cpu = CpuAbi {
                eip: ENTRY,
                ecx: BASE + 0x1000 - bytes.len() as u32 - 0x4fd8,
                esp: BASE + 0x2000,
                eax: 0xdead_beef,
                eflags: 0x8d7,
                ..CpuAbi::default()
            };
            let mut page = [0; 0x1000];
            page[0x1000 - bytes.len()..].copy_from_slice(bytes);
            compare_leaf_faults(site(), BASE, &page, &[cpu]);
        };
        check(&[]);
        for content in SAVE_CONTENT_TYPES {
            let mut fields = [0; 6];
            fields[..4].copy_from_slice(&content.to_le_bytes());
            check(&fields[..4]);
            check(&fields[..5]);
            for flags in FLAGS {
                fields[4..].copy_from_slice(&flags.to_le_bytes());
                check(&fields);
            }
        }
    }
}
