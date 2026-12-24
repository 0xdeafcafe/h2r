//! `user_interface`'s lifecycle, loader, variant and profile file, input,
//! online task and disposal methods over the channel records at `0x54d5c4`.
//! Retained calls stay guest calls, so every callee and callback runs as
//! the lift left it.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:interface_methods";
pub(crate) const NAME: &str = "UI interface method";

type Outcome = Result<TransferAbi, GuestFault>;
/// One method: `pc` is its entry, or the call of its own it resumes after.
type Run = fn(u32, &mut CpuAbi, &mut Guest) -> Outcome;

struct Site {
    entry: u32,
    /// The retail body from the entry, in hex.
    bytes: &'static str,
    run: Run,
    resumes: &'static [u32],
}

const fn site(entry: u32, bytes: &'static str, run: Run, resumes: &'static [u32]) -> Site {
    Site {
        entry,
        bytes,
        run,
        resumes,
    }
}

/// Two out-of-line arms of `0x14954a`. The viewport hook at `0x147cdb`
/// and its shared return at `0x147d10` stay with the generated code.
const TAILS: [(u32, u32, &str); 2] = [
    (
        0x14954a,
        0x149366,
        "578bf8833f05757f8b470883f803744883f80c75728b7f048bc769c0700c000083b8e4e85400ff745ee87fe9ffff84c074096a02585fe9f8ce0e00e89a37ffff84c0754333c0408bcfd3e068c420230050e8620b00005fc3568b7704e8100d000084c07421be2cd654008b068bceff500c83c64081fe6cd754007cee8b4f045e5fe9db0200005e5fc3",
    ),
    (
        0x14954a,
        0x1493ef,
        "558bec83ec20578bf8833f050f85ab0000008b470883f803747683f80c0f859a0000008b7f048bc769c0700c000083b8e4e85400ff0f8482000000e8e4e8ffff84c0740a6a0258e85ece0e00eb6fe84eeef1ff84c075668bc7e86b7c040085c07c5b83f8037f568365ec0068c77514005033c0408bcfd3e06a0533d28d4de0506633c0e8d20a00008bc150ff55fceb2d568b7704e84f0c000084c0741fbe2cd654008b068bceff500c83c64081fe6cd754007cee8b4f04e81c0200005e5fc9c3",
    ),
];

// In address order.
static SITES: &[Site] = &[
    site(
        0x14741b,
        "535768b8070000e8d6d3050085c08b5c240c741833c9668b4b028bf851ff7308ff7304e8160000008bf8eb0233ffc6476c01e81b0b00008bc75f5bc20400",
        load_small,
        &[0x147427, 0x147443, 0x147452],
    ),
    site(
        0x14752c,
        "53576838090000e8c5d2050085c08b5c240c741833c9668b4b028bf851ff7308ff7304e8160000008bf8eb0233ffc6476c01e80a0a00008bc75f5bc20400",
        load_medium,
        &[0x147538, 0x147554, 0x147563],
    ),
    site(
        0x1475c7,
        "53576834090000e82ad2050085c08b5c240c741833c9668b4b028bf851ff7308ff7304e8160000008bf8eb0233ffc6476c01e86f0900008bc75f5bc20400",
        load_large,
        &[0x1475d3, 0x1475ef, 0x1475fe],
    ),
    site(
        0x147645,
        "8d562ce817d60e0068334e23006a056a408d869400000050e80e90edff68434e23006a056a388d86d401000050e8f98fedff68c95723006a056a388d86ec02000050e8e48fedff8d9604040000e8fee00e008d9648040000e837e10e008d8e10060000e896d70e008d8648120000834810ff33c9890889480489480c8948088bc6c3",
        construct,
        &[
            0x14764d, 0x147662, 0x147677, 0x14768c, 0x147697, 0x1476a2, 0x1476ad,
        ],
    ),
    site(
        0x1476c7,
        "0f57c0830d98d55400ff535533db5657b9c4d55400881d9cd55400881d9dd55400881d9ed55400881d9fd55400881da0d55400891da4d55400c605a8d55400fff30f1105acd55400f30f1105b0d55400f30f1105b4d55400e867d50e006a0433ff5d8bf7c1e6068d8e2cd654008b01ff1089be30d654008bf76bf6388d8e6cd754008b01ff108d8e84d854008b0189be70d75400ff103bfd89be88d854007530b99cd95400e8f3d60e00b9e0d95400892da0d95400e8e3d60e00b9a8db5400892de4d95400e8d3d60e00892dacdb54004783ff057c8ce8ea7d04006a1e33c05983caffbf6cdc5400f3ab8915e4dc54008915e8dc5400b9a8010000bfecdc5400f3ab66ab6a2433c059bf8ee35400f3ab66ab33c0bf20e45400ababab6a085933c0881db8e75400881dcce75400891dfce75400bfc4e44e00f3ab881da0d5540089159ce454008915d0e554008915d4e554008915bce754008915c0e754008915c4e754008915c8e75400bfcee75400abababab5f5e5d5bc3",
        initialize,
        &[
            0x147724, 0x147738, 0x14774d, 0x14775d, 0x147771, 0x147781, 0x147791, 0x1477a2,
        ],
    ),
    site(
        0x14783f,
        "e83b200500e809290000e94ccf0500",
        dispose,
        &[0x147844, 0x147849],
    ),
    site(
        0x147cbc,
        "558bec51518b088b4004894df88945fc8b45088d4df8e87943ffffc9c20400",
        quad_in_window,
        &[0x147cd7],
    ),
    site(
        0x147dbe,
        "578bf8e89ae1000084c0740c8bc7e879170000e9dc000000536a045b555683fb04751c833da4d95400007509833da8d9540000740ab89cd95400e98a0000008bf36bf6388dae84d854008bc5e8a7f5ffff84c0752f83fb047519833db0db5400007509833db4db5400007407b8a8db5400eb568dae6cd754008bc5e878f5ffff84c074048bc5eb4183fb047519833de8d95400007509833decd95400007407b8e0d95400eb238bc3c1e0068db02cd654008bc6e840f5ffff84c074168bc5e835f5ffff84c0750b8bc6e8d1d20e0084c0751f83fb0475138b4704e81b9204008bd883fbff0f8534ffffff8bc7e89b1600005e5d5ba1b8d55400a3bcd554005fc3",
        process_event,
        &[
            0x147dc6, 0x147dd1, 0x147e0f, 0x147e3e, 0x147e76, 0x147e81, 0x147e8c, 0x147e9d,
            0x147eaf,
        ],
    ),
    site(
        0x147ebe,
        "535657bfc4d55400e8f5d30e00be84d85400bb2cd654008bfbe8e4d30e008dbee8feffffe8d9d30e008bfee8d2d30e0083c34083c63881fb6cd754007cd9bf9cd95400e8bad30e00bfe0d95400e8b0d30e00bfa8db5400e8a6d30e005f5e5bc3",
        reclaim_memory,
        &[
            0x147ecb, 0x147edc, 0x147ee7, 0x147eee, 0x147f06, 0x147f10, 0x147f1a,
        ],
    ),
    site(
        0x147f1e,
        "e82d04000085c07427f30f104060f30f1105acd55400f30f104064f30f1105b0d55400f30f104068f30f1105b4d55400c3",
        update_tag_globals,
        &[0x147f23],
    ),
    site(
        0x148148,
        "8b0653578bceff50548bf88b068bceff50508bc88bc7e8ff0000008b10568bc8ff522033db391dccd55400753c391dd0d554007534391da4d95400752c391da8d954007524391de8d95400751c391decd954007514391db0db5400750c391db4db5400750432c0eb02b0013ac3754f55bf84d85400bd2cd6540081fd6cd754007d318bc5e8e5f1ffff84c0751a8d87e8feffffe8d6f1ffff84c0750b8bc7e8cbf1ffff84c07402b00183c54083c7383ac374c73ac35d7506881d9cd5540033c98d81e0db540039307502891883c10481f98c00000072e95f5bc3",
        dispose_screen,
        &[
            0x148151, 0x14815a, 0x148163, 0x14816b, 0x1481d1, 0x1481e0, 0x1481eb,
        ],
    ),
    site(
        0x148241,
        "e81c00000085c074158b480885c9740e8b49703b4c24047505e82cd10e00c20400",
        dispose_on_channel,
        &[0x148246, 0x14825f],
    ),
    site(
        0x1482c4,
        "e877e5ffff84c0741ae8550f000084c07511a1540c5100c640010033c040e9a9d7fdffc3",
        check_unpause,
        &[0x1482c9, 0x1482d2],
    ),
    site(
        0x1484f4,
        "558bec83ec208365ec00684f3323006a046a05e8f07c040033d28d4de05066b80400e82e1a00008bc150ff55fcc9c3",
        postgame_stats,
        &[0x14850c, 0x14851b, 0x148521],
    ),
    site(
        0x148523,
        "558d6c248881ec9000000033c03905e8d95400750c3905ecd954000f846a010000535657c745e82f000000c745ec34000000c745f074000000c745f475000000c745f876000000c745fc7a000000c745007d000000c745047e000000c745087f000000c7450c83000000c7451084000000c7451485000000c7451886000000c7451c8c000000c745208d000000c7452497000000c7452898000000c7452ca1000000c74530a2000000c74534a3000000c74538a4000000c7453ca5000000c74540a6000000c74544af000000c74548b0000000c7454cba000000c74550bb000000c74554b1000000c74558b2000000c7455cbc000000c74560bd000000c74564be000000c74568b3000000c7456cb4000000c74570b5000000894574bb84d854008db3e8feffff8bc6e865edffff84c074078bc6e82fcd0e008bc3e853edffff84c0742433f68b7cb5e88b457433c941e85e0c000084c075084683fe2372e7eb078bc3e800cd0e00ff457483c33881fb9cd954007cabb8e0d95400e8e8cc0e006a0458e8eedb0e005f5e5be8a90c000083c578c9c3",
        dispose_online_menu,
        &[
            0x148651, 0x14865c, 0x148663, 0x148678, 0x14868b, 0x1486a3, 0x1486ab, 0x1486b3,
        ],
    ),
    site(
        0x1487c3,
        "558bec83ec208365ec0083f9047d0733c040d3e0eb05b8ff00000068e72d1a006a046a015033d26633c08d4de0e8541700008bc150ff55fc8b4d0889881c0600008b4d0c8988100600008b4d108988140600008b4d14898818060000c9c21000",
        task_progress,
        &[0x1487f5, 0x1487fb],
    ),
    site(
        0x148823,
        "558bec83ec0c6a01e8300bf1ff6a01e8690bf1ffb890d854008b48fc894df48b08894df88b4824894dfc33d28b4c95f485c97410817970b6000000750783891c060000ff4283fa0372e283c0383da8d954007cc5e8e442f2ffc9c3",
        disconnect,
        &[0x148830, 0x148837, 0x14887c],
    ),
    site(
        0x1489b5,
        "558bec5153568bf0e83ee10c0050ff7508e855480500e818f9ffff8b401483f8ff74468b15443b4e008365fc0025ffff0000c1e0048b4410088d0cb6578d7c881c837f08007e218b470c8b4dfc8b75088d04c88b58048b00e8ace90e00ff45fc8b45fc3b47087cdf5f8b5d08e82a4c05005e5bc9c20400",
        create_variant,
        &[0x1489c2, 0x1489cb, 0x1489d0, 0x148a12, 0x148a26],
    ),
    site(
        0x148a2c,
        "a19ce4540083f8ff741a8bc8c1e915f6c101750850e8e1000000eb086a0258e849d80e00830d9ce45400ffc3",
        delete_variant,
        &[0x148a46, 0x148a50],
    ),
    site(
        0x148a58,
        "a19ce4540083f8ff57bfa0e45400741c8bc8c1e915f6c101750b6a0057506affe8eac80c00830d9ce45400ff6a4c5933c0f3ab5fc3",
        end_variant_editing,
        &[0x148a7d],
    ),
    site(
        0x148aa3,
        "486a0068b72325007416486889692300ff7424106a0474046a0deb116a4feb0d6864692300ff7424106a046a4b6a03e8d82a0500c20400",
        variant_file_error,
        &[0x148ad7],
    ),
    site(
        0x148afb,
        "a1d4e5540083f8ff741a8bc8c1e915f6c101750850e812000000eb086a0258e87ad70e00830dd4e55400ffc3",
        delete_profile,
        &[0x148b15, 0x148b1f],
    ),
    site(
        0x148b27,
        "558bec81ece40100005356ff7508e826d30c0033f68d5dfc8d851cfeffff8bcee8f8700400837dfcff741e8b45fc8b4d08e8a3e70c003b45fc740e508d851cfeffff5056e8c46f040083c8ff85f67c0883fe037d038d460183f8ff8bf075b65e5bc9c20400",
        delete_saved_file,
        &[0x148b3a, 0x148b4c, 0x148b5d, 0x148b70],
    ),
    site(
        0x148b8c,
        "558bec81ece4010000578b3dd4e5540083ffff745b568b35d0e5540085f67d0433c0eb096a03583bc67c2d8bc63bc67527538d5dfc8d851cfeffff8bcee876700400397dfc5b7510ff75fc68d8e5540056e83e710400eb178bc7c1e815a801750e6a0068d8e554005756e8e2c70c005e5fc9c3",
        save_profile,
        &[0x148bce, 0x148be2, 0x148bfb],
    ),
    site(
        0x148bff,
        "57e887ffffff6a785933c0bfd8e55400f3ab830dd0e55400ff830dd4e55400ff5fc3",
        end_profile_editing,
        &[0x148c05],
    ),
    site(
        0x148c3e,
        "558bec81ec00010000538d8500ffffff33db5053891d54c15500e8e3d20c0084c0742856576a205e8d8d00ffffffbfe0e55400e84a6effff8b4d085657ff750ce89eff0e005fb3015eeb0dff7508a154c15500e8120000008ac35bc9c20800",
        create_profile,
        &[0x148c5d, 0x148c76, 0x148c83, 0x148c96],
    ),
    site(
        0x148c9d,
        "6800c44000e8c9df0c00c3",
        progress_block_size,
        &[0x148ca7],
    ),
    site(
        0x148ca8,
        "48743348741a484875476a0068b72325006873692300ff7424106a046a0ceb2a6a0068b72325006873692300ff7424106a046a4eeb146a0068b72325006864692300ff7424106a046a4a6a03e8b6280500c20400",
        profile_file_error,
        &[0x148cf9],
    ),
    site(
        0x148d0d,
        "5633c05740e829df0c008bf033c0e820df0c008bf8e876ffffff03fe8d4438015f5ec3",
        storage_block_size,
        &[0x148d17, 0x148d20, 0x148d27],
    ),
    site(
        0x148f36,
        "8b4424045355565732dbe8738104008be883fdff75036a045d83fd047512be9cd95400e8e8c20e0084c00f85830000008bfd6bff388db784d85400e8d0c20e0084c0754983fd04750ebea8db5400e8bdc20e0084c075558db76cd75400e8aec20e0084c0752783fd04750ebee0d95400e89bc20e0084c0753a8bc5c1e0068db02cd65400e887c20e0084c0740dff7424148bcee8c6c20e008ad883fd04742184db6a045d0f846fffffffeb14b9a8db5400eb028bceff742414e8a0c20e008ad85f5e5d8ac35bc20400",
        specific_controller,
        &[
            0x148f45, 0x148f5e, 0x148f76, 0x148f89, 0x148f98, 0x148fab, 0x148fbf, 0x148fce,
            0x148ff4,
        ],
    ),
    site(
        0x148fff,
        "8b4424045355565732dbe8aa8004008bf883ffff75036a045f83ff04751a833da4d95400000f859b000000833da8d95400000f858e0000008bf76bf6388dae84d854008bc5e86de3ffff84c074048bcdeb5783ff047512833db0db540000756d833db4db54000075648db66cd754008bc6e841e3ffff84c0752d83ff047512833de8d9540000754c833decd954000075438bc7c1e0068db02cd654008bc6e814e3ffff84c0740d8bceff742414e8c5c10e008ad883ff04742b84db6a045f0f8455ffffffeb1eb99cd95400eb0cb9a8db5400eb05b9e0d95400ff742414e895c10e008ad85f5e5d8ac35bc20400",
        attached_to_controller,
        &[0x14900e, 0x149049, 0x149075, 0x1490a2, 0x1490b1, 0x1490e1],
    ),
    site(
        0x14917c,
        "535633db32c033f63ac30f85960000008b4c240c2bcb746f49746049744949743a497427497413497572391dccd554007565391dd0d55400eb3b8bc6c1e006052cd65400e8f1e1ffffeb51391de8d954007544391decd95400eb1a8bc66bc038056cd75400ebdd391db0db54007528391db4db5400752032c0eb1e8bc66bc0380584d85400ebbd391da4d954007508391da8d95400ebdeb0016a055e4683fe050f8c62ffffff5e5bc20400",
        active_on_channel,
        &[0x1491c5],
    ),
    site(
        0x149227,
        "6a00e84effffff84c075436a01e843ffffff84c075386a03e838ffffff84c0752d6a05e82dffffff84c075226a06e822ffffff84c075176a04e817ffffff84c0750c6a02e80cffffff84c07501c3b001c3",
        active_anywhere,
        &[
            0x14922e, 0x149239, 0x149244, 0x14924f, 0x14925a, 0x149265, 0x149270,
        ],
    ),
    site(
        0x149318,
        "558bec83ec0c535632db57c745f43a000000c745f823000000c745fc3800000033f68b7cb5f46a0433c95841e88dffffff84c07402b3014683fe0372e55f5e8ac35bc9c3",
        map_switch_dialog,
        &[0x149349],
    ),
    site(0x14935c, "b8a8db5400e925c00e00", dispose_keyboard, &[]),
    site(
        0x1494af,
        "833e050f8591000000837e08030f8587000000e81933f2ff84c0747e8b46048bc869c9700c00008b89e0e85400c1e905f6c1017465e8bc6b040084c0755c6a04e888fcffff84c075516a02e87dfcffff84c075466a00e872fcffff84c0753b6a01e867fcffff84c075306a03e85cfcffff84c07525e85308050083f806741be84908050083f8077411803dcd7046000075088b4e04e97e010000c3",
        mainmenu_event,
        &[
            0x1494c7, 0x1494e9, 0x1494f4, 0x1494ff, 0x14950a, 0x149515, 0x149520, 0x149529,
            0x149533,
        ],
    ),
    site(
        0x14954a,
        "0fbe0da8d5540083e900741549740d497509568bf0e84bffffff5ec3e984feffffe9f6fdffff",
        unhandled_event,
        &[
            0x149564, 0x149394, 0x1493a6, 0x1493bc, 0x1493c7, 0x1493d7, 0x14942f, 0x14943b,
            0x149442, 0x14944d, 0x149477, 0x14947d, 0x149488, 0x149498, 0x1494ab,
        ],
    ),
    site(
        0x149570,
        "558bec518d45fc50e84332f2ff84c074278b4dfc5333db4385c974063bcb740232db6a00e81ff1ffff84db5b740ae807000000e896000000c9c3",
        online_update,
        &[0x14957d, 0x149599, 0x1495a3, 0x1495a8],
    ),
    site(
        0x1495aa,
        "558bec83ec68578b3de4dc540083ffff747f8bc7e80d20f2ff85c00f9545ff85c07e5683f8027f51538d4598508d5df8c745f808000000e81a27f6ff837df8007e36566a01e8596404008bf085f67c2783fe047d228b1de4dc540068ecdc54008d459850e89d27f6ff568d5d98e8f42af6ffa3e8dc54005e5b807dff0074128b3de4dc5400e80c20f2ff830de4dc5400ff5fc9c3",
        clan_search_task,
        &[0x1495c3, 0x1495e6, 0x1495f4, 0x149613, 0x14961c, 0x149634],
    ),
    site(
        0x14963e,
        "558bec81ecb8040000578b3de8dc540083ffff74718bc7e8761ff2ff85c0740983f801c645ff017504c645ff0048487543a16cdc5400535633f6487403487505be70dc54008d8548fbffff508d5df8c745f864000000e8172bf6ff8b1de8dc5400688ee3540056e8a62bf6ff8b3de8dc54005e5b807dff00740ce8831ff2ff830de8dc5400ff5fc9c3",
        clan_list_task,
        &[0x14965a, 0x149699, 0x1496aa, 0x1496bd],
    ),
    site(
        0x1496c7,
        "558bec83ec208365ec0033c0689519230040d3e06a046a0433d25066b806008d4de0e85b0800008bc150ff55fcc9c3",
        online_menu,
        &[0x1496ee, 0x1496f4],
    ),
    site(
        0x1496f6,
        "558d6c248c81ecb8000000e84aecffff8365bc008365c00085f6c745c401000000c745c8ce06000fc745cc02000000c745d0cf060011c745d403000000c745d8d0060010c745dc04000000c745e0d1060013c745e405000000c745e8d2060011c745ec06000000c745f0d306000ec745f407000000c745f8d4060018c745fc08000000c74500d5060009c7450409000000c74508d6060008c7450c0a000000c74510d706001ac745140b000000c74518d8060018c7451c0c000000c74520d9060008c745240d000000c74528da060008c7452c0e000000c74530db060023c745340f000000c74538dc060025c7453c10000000c74540dd060024c7454411000000c74548de06001cc7454c12000000c74550df060023c7455413000000c74558e006001cc7455c14000000c74560e106001cc7456415000000c74568e2060018c7456c16000000c74570e30600047c2283fe177d1d85c074198b804401000083f8ff740e57ff757c8b7cf5c0e8196905005f83c574c9c20400",
        button_key_string,
        &[0x149706, 0x149867],
    ),
    site(
        0x149ef3,
        "558bec83ec20ff750c8365ec006a046a03ff750833d26633c08d4de0e8350000008bc150ff55fcc9c20800",
        console_dialog,
        &[0x149f14, 0x149f1a],
    ),
    site(
        0x14a08f,
        "a1a4d5540085c0568bf0743ae84027f2ff84c0742a6a00e8a259040083f8ff741e83fe01750850e8eced0e00eb1183fe0375046a02eb026a0350e8e7ed0e008325a4d55400005ec3",
        join_friend,
        &[0x14a0a0, 0x14a0ab, 0x14a0bb, 0x14a0ce],
    ),
    site(
        0x14a0d7,
        "e80427f2ff84c0746f8bc669c0700c00008b80e0e85400c1e805a801745a8bc6e8a95f040084c0754f6a04e875f0ffff84c075446a02e86af0ffff84c075396a00e85ff0ffff84c0752e6a01e854f0ffff84c075236a03e849f0ffff84c075186a05e83ef0ffff84c0740d56e825edffff84c07403b001c332c0c3",
        y_menu_allowed,
        &[
            0x14a0dc, 0x14a0fc, 0x14a107, 0x14a112, 0x14a11d, 0x14a128, 0x14a133, 0x14a13e,
            0x14a148,
        ],
    ),
    site(
        0x14a152,
        "a1c4d554005657b9c4d55400ff500c33ff8bc7c1e0068d882cd654008b01ff50048bf76bf6388d8e6cd754008b01ff50048d8e84d854008b01ff500483ff047527a19cd95400b99cd95400ff500ca1e0d95400b9e0d95400ff500ca1a8db5400b9a8db5400ff500c4783ff057ca35f5ec3",
        dispose_all,
        &[
            0x14a161, 0x14a173, 0x14a183, 0x14a18e, 0x14a1a0, 0x14a1ad, 0x14a1ba,
        ],
    ),
    site(
        0x14a1c3,
        "a1c4d5540056b9c4d55400ff500c33f68bc66bc0388d886cd754008b01ff500483fe047527a19cd95400b99cd95400ff500ca1e0d95400b9e0d95400ff500ca1a8db5400b9a8db5400ff500c4683fe057cbe5ec3",
        dispose_overlays,
        &[0x14a1d1, 0x14a1e3, 0x14a1f5, 0x14a202, 0x14a20f],
    ),
    site(
        0x14a224,
        "5332dbe8d4e5feff84c0741ca148694e00837808037511e80fddffff83f806740583f8097502b3018ac35bc3",
        render_fancy,
        &[0x14a22c, 0x14a240],
    ),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// Addresses passed as arguments to guest helpers. They remain callable
/// after the method which supplies the pointer has returned.
const CALLBACKS: &[u32] = &[
    0x234e33, 0x234e43, 0x2357c9, // channel array destructors
    0x23334f, 0x1a2de7, 0x2320c4, 0x231995, // screen loaders
    0x236964, 0x236989, 0x236973, 0x2523b7, // file error callbacks
];

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    CALLEES
        .iter()
        .map(|&(target, _)| target)
        .chain(CALLBACKS.iter().copied())
}

/// Each with the bytes of arguments it pops.
const CALLEES: [(u32, u32); 77] = [
    (0x125a90, 0),
    (0x138800, 0),
    (0x13c050, 0),
    (0x13cb40, 0),
    (0x13fac0, 0),
    (0x146840, 0),
    (0x1473b6, 0),
    (0x147459, 0x0C),
    (0x14756a, 0x0C),
    (0x147605, 0x0C),
    (0x147d13, 0),
    (0x147f4f, 0),
    (0x147f6d, 0),
    (0x148262, 0),
    (0x1482e8, 0),
    (0x148350, 0),
    (0x1486b8, 4),
    (0x148e6d, 4),
    (0x1492d6, 0),
    (0x149f1e, 8),
    (0x149f49, 0x10),
    (0x155f60, 0),
    (0x18f58c, 0),
    (0x18fa4d, 4),
    (0x18fb34, 0x0C),
    (0x18fc44, 0),
    (0x18fd20, 0x0C),
    (0x1900a5, 0),
    (0x1901fc, 0),
    (0x1910b8, 0),
    (0x19987f, 0),
    (0x199d7c, 0),
    (0x19b5af, 0x1C),
    (0x19d220, 8),
    (0x19d650, 0),
    (0x1a0180, 4),
    (0x1a479a, 0),
    (0x1a47fd, 4),
    (0x20670, 0x10),
    (0x215367, 0x10),
    (0x2153dd, 0x10),
    (0x215e60, 4),
    (0x215f40, 8),
    (0x216b00, 0),
    (0x216c40, 0),
    (0x216c70, 4),
    (0x217300, 0),
    (0x234c64, 0),
    (0x234c8b, 0),
    (0x234e43, 0),
    (0x234e64, 0),
    (0x23515d, 0),
    (0x235246, 0),
    (0x235276, 4),
    (0x235294, 4),
    (0x2352c0, 0),
    (0x23538b, 0),
    (0x235795, 0),
    (0x2357d9, 0),
    (0x236299, 0),
    (0x2373be, 0),
    (0x238c21, 0x0C),
    (0x238ea7, 4),
    (0x238eb5, 8),
    (0x59360, 4),
    (0x593a0, 4),
    (0x68290, 0),
    (0x6b5d0, 0),
    (0x6b640, 0),
    (0x6c7c0, 4),
    (0x6c7e0, 0),
    (0x6cb60, 0),
    (0xabd00, 4),
    (0xabdb0, 8),
    (0xac110, 4),
    (0xac1b0, 4),
    (0xac250, 8),
];

// Instruction helpers. Each leaves the flags its x86 form leaves.

const CF: u32 = 1;
const PF: u32 = 1 << 2;
const AF: u32 = 1 << 4;
const ZF: u32 = 1 << 6;
const SF: u32 = 1 << 7;
const OF: u32 = 1 << 11;
const STATUS: u32 = CF | PF | AF | ZF | SF | OF;

fn set_flags(cpu: &mut CpuAbi, mask: u32, value: u32, defined: u32) {
    cpu.eflags = (cpu.eflags & !mask) | value;
    cpu.eflags_defined = (cpu.eflags_defined & !mask) | defined;
}

fn result_flags(result: u32, sign: u32) -> u32 {
    u32::from(result == 0) * ZF
        + u32::from(result & sign != 0) * SF
        + u32::from((result as u8).count_ones() % 2 == 0) * PF
}

/// `inc`/`dec`: every status flag but CF, which keeps its value.
fn step_flags(cpu: &mut CpuAbi, a: u32, result: u32, overflow: bool) {
    let flags = result_flags(result, 1 << 31) | ((a ^ 1 ^ result) & AF) | u32::from(overflow) * OF;
    set_flags(cpu, STATUS & !CF, flags, STATUS & !CF);
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_add(1);
    step_flags(cpu, a, result, a == 0x7fff_ffff);
    result
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_sub(1);
    step_flags(cpu, a, result, a == 0x8000_0000);
    result
}

/// `imul r, imm`: CF and OF say whether the signed product was cut; the
/// other status flags are undefined, and zero.
fn imul(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    let product = i64::from(a as i32) * i64::from(b as i32);
    let cut = i64::from(product as i32) != product;
    set_flags(cpu, STATUS, u32::from(cut) * (CF | OF), CF | OF);
    product as u32
}

/// `shl r, count`: a zero count leaves the flags, OF is defined for a
/// count of one only and AF never.
fn shl(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let count = count & 31;
    if count == 0 {
        return a;
    }
    let result = a << count;
    let carry = (a >> (32 - count)) & 1;
    let mut flags = result_flags(result, 1 << 31) | carry * CF;
    let mut defined = CF | PF | ZF | SF;
    if count == 1 {
        flags |= ((result >> 31) ^ carry) * OF;
        defined |= OF;
    }
    set_flags(cpu, STATUS, flags, defined);
    result
}

/// `shr r, count` by 2 to 31: OF and AF are undefined, and zero.
fn shr(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let result = a >> count;
    let carry = (a >> (count - 1)) & 1;
    let flags = result_flags(result, 1 << 31) | carry * CF;
    set_flags(cpu, STATUS, flags, CF | PF | ZF | SF);
    result
}

fn logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

fn add(cpu: &mut CpuAbi, a: u32, b: u32) -> u32 {
    add_flags(cpu, a, b);
    a.wrapping_add(b)
}

fn cmp(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a, b, 32);
}

/// `cmp al, bl` and the like.
fn cmp8(cpu: &mut CpuAbi, a: u32, b: u32) {
    sub_flags(cpu, a & 0xff, b & 0xff, 8);
}

/// `test r8, r8` of the low byte: whether it is zero, sign from bit 7.
fn zero8(cpu: &mut CpuAbi, value: u32) -> bool {
    logic_flags(cpu, value as u8 as i8 as u32);
    value as u8 == 0
}

fn set_low(value: u32, byte: u8) -> u32 {
    (value & !0xff) | u32::from(byte)
}

/// Consecutive pushes, first one first.
fn pushes(cpu: &mut CpuAbi, mem: &mut Guest, values: &[u32]) -> Result<(), GuestFault> {
    values.iter().try_for_each(|&v| push(cpu, mem, v))
}

/// `push ebp; mov ebp, esp`.
fn frame(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    push(cpu, mem, cpu.ebp)?;
    cpu.ebp = cpu.esp;
    Ok(())
}

/// `sub esp, size`.
fn reserve(cpu: &mut CpuAbi, size: u32) {
    sub_flags(cpu, cpu.esp, size, 32);
    cpu.esp = cpu.esp.wrapping_sub(size);
}

fn leave(cpu: &mut CpuAbi, mem: &Guest) -> Result<(), GuestFault> {
    cpu.esp = cpu.ebp;
    cpu.ebp = pop(cpu, mem)?;
    Ok(())
}

/// The stack slot `offset` bytes from EBP.
fn local(cpu: &CpuAbi, offset: i32) -> u32 {
    cpu.ebp.wrapping_add_signed(offset)
}

/// The argument or other dword `offset` bytes above ESP.
fn stack(cpu: &CpuAbi, mem: &Guest, offset: u32) -> Result<u32, GuestFault> {
    mem.u32(cpu.esp.wrapping_add(offset))
}

/// `call [object's table + slot]`, the table read into EAX or EDX first.
fn virtual_call(cpu: &mut CpuAbi, mem: &mut Guest, table: u32, slot: u32, resume: u32) -> Outcome {
    let target = mem.u32(table.wrapping_add(slot))?;
    mem.call(cpu, target, resume)
}

/// `rep stosd`, element-wise so a fault leaves the same progress.
fn fill(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        stosd(cpu, mem)?;
        cpu.ecx -= 1;
    }
    Ok(())
}

fn string_step(cpu: &CpuAbi, size: u32) -> u32 {
    if cpu.eflags & (1 << 10) != 0 {
        size.wrapping_neg()
    } else {
        size
    }
}

fn stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    mem.set_u32(cpu.edi, cpu.eax)?;
    cpu.edi = cpu.edi.wrapping_add(string_step(cpu, 4));
    Ok(())
}

fn stosw(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    mem.write(cpu.edi, (cpu.eax as u16).to_le_bytes())?;
    cpu.edi = cpu.edi.wrapping_add(string_step(cpu, 2));
    Ok(())
}

// Screen loaders.

fn load_small(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    load(pc, cpu, mem, (0x14741b, 0x7b8, 0x147459))
}

fn load_medium(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    load(pc, cpu, mem, (0x14752c, 0x938, 0x14756a))
}

fn load_large(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    load(pc, cpu, mem, (0x1475c7, 0x934, 0x147605))
}

/// Allocates a screen of `size` bytes, constructs it from the request and
/// advances to it.
fn load(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    (entry, size, construct): (u32, u32, u32),
) -> Outcome {
    match pc - entry {
        0 => {
            pushes(cpu, mem, &[cpu.ebx, cpu.edi, size])?;
            mem.call(cpu, 0x1a47fd, entry + 0xc)
        }
        0xc => {
            let allocated = logic(cpu, cpu.eax) != 0;
            cpu.ebx = stack(cpu, mem, 0xc)?;
            if allocated {
                logic(cpu, 0);
                cpu.ecx = u16::from_le_bytes(mem.read(cpu.ebx.wrapping_add(2))?).into();
                cpu.edi = cpu.eax;
                push(cpu, mem, cpu.ecx)?;
                for offset in [8, 4] {
                    let value = mem.u32(cpu.ebx.wrapping_add(offset))?;
                    push(cpu, mem, value)?;
                }
                mem.call(cpu, construct, entry + 0x28)
            } else {
                cpu.edi = logic(cpu, 0);
                advance(cpu, mem, entry)
            }
        }
        0x28 => {
            cpu.edi = cpu.eax;
            advance(cpu, mem, entry)
        }
        _ => {
            cpu.eax = cpu.edi;
            cpu.edi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn advance(cpu: &mut CpuAbi, mem: &mut Guest, entry: u32) -> Outcome {
    // A failed allocation still reaches the store through a null EDI.
    cpu.eip = entry + 0x2e;
    mem.set_u8(cpu.edi.wrapping_add(0x6c), 1)?;
    mem.call(cpu, 0x147f6d, entry + 0x37)
}

/// The loader request `0x149f49` fills at `[ebp-0x20]`: call its loader.
fn run_request(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Outcome {
    cpu.eax = cpu.ecx;
    push(cpu, mem, cpu.eax)?;
    let target = mem.u32(local(cpu, -4))?;
    mem.call(cpu, target, resume)
}

/// `push ebp; mov ebp, esp; sub esp, 0x20; and [ebp-0x14], 0`.
fn request_frame(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    frame(cpu, mem)?;
    reserve(cpu, 0x20);
    let at = local(cpu, -0x14);
    mem.u32(at)?;
    mem.set_u32(at, logic(cpu, 0))
}

/// `xor ax, ax; lea ecx, [ebp-0x20]` over `xor edx, edx`.
fn request_registers(cpu: &mut CpuAbi) {
    cpu.edx = 0;
    cpu.eax &= 0xffff_0000;
    logic(cpu, 0);
    cpu.ecx = local(cpu, -0x20);
}

fn postgame_stats(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x1484f4 => {
            request_frame(cpu, mem)?;
            pushes(cpu, mem, &[0x23334f, 4, 5])?;
            mem.call(cpu, 0x1901fc, 0x14850c)
        }
        0x14850c => {
            cpu.edx = logic(cpu, 0);
            cpu.ecx = local(cpu, -0x20);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = (cpu.eax & 0xffff_0000) | 4;
            mem.call(cpu, 0x149f49, 0x14851b)
        }
        0x14851b => run_request(cpu, mem, 0x148521),
        _ => {
            leave(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

fn task_progress(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x1487c3 => {
            request_frame(cpu, mem)?;
            cmp(cpu, cpu.ecx, 4);
            if (cpu.ecx as i32) < 4 {
                cpu.eax = logic(cpu, 0);
                cpu.eax = inc(cpu, cpu.eax);
                cpu.eax = shl(cpu, cpu.eax, cpu.ecx);
            } else {
                cpu.eax = 0xff;
            }
            pushes(cpu, mem, &[0x1a2de7, 4, 1, cpu.eax])?;
            request_registers(cpu);
            mem.call(cpu, 0x149f49, 0x1487f5)
        }
        0x1487f5 => run_request(cpu, mem, 0x1487fb),
        _ => {
            for (argument, field) in [(8, 0x61c), (0xc, 0x610), (0x10, 0x614), (0x14, 0x618)] {
                cpu.ecx = mem.u32(local(cpu, argument))?;
                mem.set_u32(cpu.eax.wrapping_add(field), cpu.ecx)?;
            }
            leave(cpu, mem)?;
            mem.ret(cpu, 0x10)
        }
    }
}

fn online_menu(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x1496c7 => {
            request_frame(cpu, mem)?;
            cpu.eax = logic(cpu, 0);
            push(cpu, mem, 0x231995)?;
            cpu.eax = inc(cpu, cpu.eax);
            cpu.eax = shl(cpu, cpu.eax, cpu.ecx);
            pushes(cpu, mem, &[4, 4])?;
            cpu.edx = logic(cpu, 0);
            push(cpu, mem, cpu.eax)?;
            cpu.eax = (cpu.eax & 0xffff_0000) | 6;
            cpu.ecx = local(cpu, -0x20);
            mem.call(cpu, 0x149f49, 0x1496ee)
        }
        0x1496ee => run_request(cpu, mem, 0x1496f4),
        _ => {
            leave(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

fn console_dialog(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x149ef3 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x20);
            let b = mem.u32(local(cpu, 0xc))?;
            push(cpu, mem, b)?;
            let at = local(cpu, -0x14);
            mem.u32(at)?;
            mem.set_u32(at, logic(cpu, 0))?;
            pushes(cpu, mem, &[4, 3])?;
            let a = mem.u32(local(cpu, 8))?;
            push(cpu, mem, a)?;
            request_registers(cpu);
            mem.call(cpu, 0x149f49, 0x149f14)
        }
        0x149f14 => run_request(cpu, mem, 0x149f1a),
        _ => {
            leave(cpu, mem)?;
            mem.ret(cpu, 8)
        }
    }
}

// Lifecycle.

fn construct(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    /// `0x20670` over an array: element destructor, count, size, base.
    fn array(cpu: &mut CpuAbi, mem: &mut Guest, what: [u32; 4], resume: u32) -> Outcome {
        let [destroy, count, size, offset] = what;
        pushes(cpu, mem, &[destroy, count, size])?;
        cpu.eax = cpu.esi.wrapping_add(offset);
        push(cpu, mem, cpu.eax)?;
        mem.call(cpu, 0x20670, resume)
    }
    let member = |offset| cpu.esi.wrapping_add(offset);
    match pc {
        0x147645 => {
            cpu.edx = member(0x2c);
            mem.call(cpu, 0x234c64, 0x14764d)
        }
        0x14764d => array(cpu, mem, [0x234e33, 5, 0x40, 0x94], 0x147662),
        0x147662 => array(cpu, mem, [0x234e43, 5, 0x38, 0x1d4], 0x147677),
        0x147677 => array(cpu, mem, [0x2357c9, 5, 0x38, 0x2ec], 0x14768c),
        0x14768c => {
            cpu.edx = member(0x404);
            mem.call(cpu, 0x235795, 0x147697)
        }
        0x147697 => {
            cpu.edx = member(0x448);
            mem.call(cpu, 0x2357d9, 0x1476a2)
        }
        0x1476a2 => {
            cpu.ecx = member(0x610);
            mem.call(cpu, 0x234e43, 0x1476ad)
        }
        _ => {
            cpu.eax = member(0x1248);
            let flags = cpu.eax.wrapping_add(0x10);
            mem.u32(flags)?;
            mem.set_u32(flags, logic(cpu, u32::MAX))?;
            cpu.ecx = logic(cpu, 0);
            for offset in [0, 4, 0xc, 8] {
                mem.set_u32(cpu.eax.wrapping_add(offset), 0)?;
            }
            cpu.eax = cpu.esi;
            mem.ret(cpu, 0)
        }
    }
}

fn initialize(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x1476c7 => {
            cpu.xmm[0] = [0; 16];
            mem.u32(0x54_d598)?;
            mem.set_u32(0x54_d598, logic(cpu, u32::MAX))?;
            pushes(cpu, mem, &[cpu.ebx, cpu.ebp])?;
            cpu.ebx = logic(cpu, 0);
            pushes(cpu, mem, &[cpu.esi, cpu.edi])?;
            cpu.ecx = 0x54_d5c4;
            for at in 0x54_d59c..=0x54_d5a0 {
                mem.set_u8(at, 0)?;
            }
            mem.set_u32(0x54_d5a4, 0)?;
            mem.set_u8(0x54_d5a8, 0xff)?;
            for at in [0x54_d5ac, 0x54_d5b0, 0x54_d5b4] {
                mem.set_u32(at, 0)?;
            }
            mem.call(cpu, 0x234c8b, 0x147724)
        }
        0x147724 => {
            push(cpu, mem, 4)?;
            cpu.edi = logic(cpu, 0);
            cpu.ebp = pop(cpu, mem)?;
            initialize_channel(cpu, mem)
        }
        0x147738 => {
            mem.set_u32(cpu.esi.wrapping_add(0x54_d630), cpu.edi)?;
            cpu.esi = cpu.edi;
            cpu.esi = imul(cpu, cpu.esi, 0x38);
            cpu.ecx = cpu.esi.wrapping_add(0x54_d76c);
            cpu.eax = mem.u32(cpu.ecx)?;
            virtual_call(cpu, mem, cpu.eax, 0, 0x14774d)
        }
        0x14774d => {
            cpu.ecx = cpu.esi.wrapping_add(0x54_d884);
            cpu.eax = mem.u32(cpu.ecx)?;
            mem.set_u32(cpu.esi.wrapping_add(0x54_d770), cpu.edi)?;
            virtual_call(cpu, mem, cpu.eax, 0, 0x14775d)
        }
        0x14775d => {
            cmp(cpu, cpu.edi, cpu.ebp);
            let last = cpu.edi == cpu.ebp;
            mem.set_u32(cpu.esi.wrapping_add(0x54_d888), cpu.edi)?;
            if last {
                cpu.ecx = 0x54_d99c;
                mem.call(cpu, 0x234e64, 0x147771)
            } else {
                next_channel(cpu, mem)
            }
        }
        0x147771 => {
            cpu.ecx = 0x54_d9e0;
            mem.set_u32(0x54_d9a0, cpu.ebp)?;
            mem.call(cpu, 0x234e64, 0x147781)
        }
        0x147781 => {
            cpu.ecx = 0x54_dba8;
            mem.set_u32(0x54_d9e4, cpu.ebp)?;
            mem.call(cpu, 0x234e64, 0x147791)
        }
        0x147791 => {
            mem.set_u32(0x54_dbac, cpu.ebp)?;
            next_channel(cpu, mem)
        }
        _ => initialize_globals(cpu, mem),
    }
}

fn initialize_channel(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = cpu.edi;
    cpu.esi = shl(cpu, cpu.esi, 6);
    cpu.ecx = cpu.esi.wrapping_add(0x54_d62c);
    cpu.eax = mem.u32(cpu.ecx)?;
    virtual_call(cpu, mem, cpu.eax, 0, 0x147738)
}

fn next_channel(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = inc(cpu, cpu.edi);
    cmp(cpu, cpu.edi, 5);
    if (cpu.edi as i32) < 5 {
        initialize_channel(cpu, mem)
    } else {
        mem.call(cpu, 0x18f58c, 0x1477a2)
    }
}

fn initialize_globals(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, 0x1e)?;
    cpu.eax = logic(cpu, 0);
    cpu.ecx = pop(cpu, mem)?;
    cpu.edx = logic(cpu, u32::MAX);
    cpu.edi = 0x54_dc6c;
    fill(cpu, mem)?;
    mem.set_u32(0x54_dce4, cpu.edx)?;
    mem.set_u32(0x54_dce8, cpu.edx)?;
    cpu.ecx = 0x1a8;
    cpu.edi = 0x54_dcec;
    fill(cpu, mem)?;
    stosw(cpu, mem)?;
    push(cpu, mem, 0x24)?;
    cpu.eax = logic(cpu, 0);
    cpu.ecx = pop(cpu, mem)?;
    cpu.edi = 0x54_e38e;
    fill(cpu, mem)?;
    stosw(cpu, mem)?;
    cpu.eax = logic(cpu, 0);
    cpu.edi = 0x54_e420;
    for _ in 0..3 {
        stosd(cpu, mem)?;
    }
    push(cpu, mem, 8)?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.eax = logic(cpu, 0);
    let bl = cpu.ebx as u8;
    mem.set_u8(0x54_e7b8, bl)?;
    mem.set_u8(0x54_e7cc, bl)?;
    mem.set_u32(0x54_e7fc, cpu.ebx)?;
    cpu.edi = 0x4e_e4c4;
    fill(cpu, mem)?;
    mem.set_u8(0x54_d5a0, bl)?;
    for at in [
        0x54_e49c, 0x54_e5d0, 0x54_e5d4, 0x54_e7bc, 0x54_e7c0, 0x54_e7c4, 0x54_e7c8,
    ] {
        mem.set_u32(at, cpu.edx)?;
    }
    cpu.edi = 0x54_e7ce;
    for _ in 0..4 {
        stosd(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn dispose(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x14783f => mem.call(cpu, 0x19987f, 0x147844),
        0x147844 => mem.call(cpu, 0x14a152, 0x147849),
        _ => Ok(TransferAbi::jump(0x1a479a)),
    }
}

/// `push ebp; mov ebp, esp; push ecx; push ecx`: an eight byte rectangle.
fn rectangle_frame(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    frame(cpu, mem)?;
    pushes(cpu, mem, &[cpu.ecx, cpu.ecx])
}

fn draw(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Outcome {
    cpu.eax = mem.u32(local(cpu, 8))?;
    cpu.ecx = local(cpu, -8);
    mem.call(cpu, 0x13c050, resume)
}

fn quad_in_window(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x147cbc {
        rectangle_frame(cpu, mem)?;
        cpu.ecx = mem.u32(cpu.eax)?;
        cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
        mem.set_u32(local(cpu, -8), cpu.ecx)?;
        mem.set_u32(local(cpu, -4), cpu.eax)?;
        draw(cpu, mem, 0x147cd7)
    } else {
        leave(cpu, mem)?;
        mem.ret(cpu, 4)
    }
}

fn reclaim_memory(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    /// `0x2352c0` on the channel record EDI names.
    fn reclaim(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Outcome {
        mem.call(cpu, 0x2352c0, resume)
    }
    match pc {
        0x147ebe => {
            pushes(cpu, mem, &[cpu.ebx, cpu.esi, cpu.edi])?;
            cpu.edi = 0x54_d5c4;
            reclaim(cpu, mem, 0x147ecb)
        }
        0x147ecb => {
            cpu.esi = 0x54_d884;
            cpu.ebx = 0x54_d62c;
            cpu.edi = cpu.ebx;
            reclaim(cpu, mem, 0x147edc)
        }
        0x147edc => {
            cpu.edi = cpu.esi.wrapping_sub(0x118);
            reclaim(cpu, mem, 0x147ee7)
        }
        0x147ee7 => {
            cpu.edi = cpu.esi;
            reclaim(cpu, mem, 0x147eee)
        }
        0x147eee => {
            cpu.ebx = add(cpu, cpu.ebx, 0x40);
            cpu.esi = add(cpu, cpu.esi, 0x38);
            cmp(cpu, cpu.ebx, 0x54_d76c);
            if (cpu.ebx as i32) < 0x54_d76c {
                cpu.edi = cpu.ebx;
                reclaim(cpu, mem, 0x147edc)
            } else {
                cpu.edi = 0x54_d99c;
                reclaim(cpu, mem, 0x147f06)
            }
        }
        0x147f06 => {
            cpu.edi = 0x54_d9e0;
            reclaim(cpu, mem, 0x147f10)
        }
        0x147f10 => {
            cpu.edi = 0x54_dba8;
            reclaim(cpu, mem, 0x147f1a)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

fn update_tag_globals(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x147f1e {
        return mem.call(cpu, 0x148350, 0x147f23);
    }
    if logic(cpu, cpu.eax) != 0 {
        for (from, to) in [(0x60, 0x54_d5ac), (0x64, 0x54_d5b0), (0x68, 0x54_d5b4)] {
            let value: [u8; 4] = mem.read(cpu.eax.wrapping_add(from))?;
            cpu.xmm[0] = [0; 16];
            cpu.xmm[0][..4].copy_from_slice(&value);
            mem.write(to, value)?;
        }
    }
    mem.ret(cpu, 0)
}

// Input events.

fn process_event(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x147dbe => {
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu.eax;
            mem.call(cpu, 0x155f60, 0x147dc6)
        }
        0x147dc6 => {
            if !zero8(cpu, cpu.eax) {
                cpu.eax = cpu.edi;
                return mem.call(cpu, 0x14954a, 0x147dd1);
            }
            pushes(cpu, mem, &[cpu.ebx, 4])?;
            cpu.ebx = pop(cpu, mem)?;
            pushes(cpu, mem, &[cpu.ebp, cpu.esi])?;
            offer_window(cpu, mem)
        }
        0x147dd1 => event_done(cpu, mem),
        0x147e0f => {
            if !zero8(cpu, cpu.eax) {
                cpu.eax = cpu.ebp;
                return offer(cpu, mem);
            }
            if shared_channel(cpu, mem, 0x54_dbb0)? {
                cpu.eax = 0x54_dba8;
                return offer(cpu, mem);
            }
            cpu.ebp = cpu.esi.wrapping_add(0x54_d76c);
            cpu.eax = cpu.ebp;
            mem.call(cpu, 0x1473b6, 0x147e3e)
        }
        0x147e3e => {
            if !zero8(cpu, cpu.eax) {
                cpu.eax = cpu.ebp;
                return offer(cpu, mem);
            }
            if shared_channel(cpu, mem, 0x54_d9e8)? {
                cpu.eax = 0x54_d9e0;
                return offer(cpu, mem);
            }
            cpu.eax = cpu.ebx;
            cpu.eax = shl(cpu, cpu.eax, 6);
            cpu.esi = cpu.eax.wrapping_add(0x54_d62c);
            cpu.eax = cpu.esi;
            mem.call(cpu, 0x1473b6, 0x147e76)
        }
        0x147e76 => {
            if zero8(cpu, cpu.eax) {
                return next_window(cpu, mem);
            }
            cpu.eax = cpu.ebp;
            mem.call(cpu, 0x1473b6, 0x147e81)
        }
        0x147e81 => {
            if !zero8(cpu, cpu.eax) {
                return next_window(cpu, mem);
            }
            cpu.eax = cpu.esi;
            offer(cpu, mem)
        }
        0x147e8c => {
            if zero8(cpu, cpu.eax) {
                next_window(cpu, mem)
            } else {
                offered(cpu, mem)
            }
        }
        0x147e9d => {
            cpu.ebx = cpu.eax;
            cmp(cpu, cpu.ebx, u32::MAX);
            if cpu.ebx != u32::MAX {
                offer_window(cpu, mem)
            } else {
                offer_screen(cpu, mem)
            }
        }
        _ => offered(cpu, mem),
    }
}

/// For window 4, whether the channel at `at` has either of its screens.
fn shared_channel(cpu: &mut CpuAbi, mem: &Guest, at: u32) -> Result<bool, GuestFault> {
    cmp(cpu, cpu.ebx, 4);
    if cpu.ebx != 4 {
        return Ok(false);
    }
    either(cpu, mem, at)
}

fn either(cpu: &mut CpuAbi, mem: &Guest, at: u32) -> Result<bool, GuestFault> {
    for at in [at, at + 4] {
        let screen = mem.u32(at)?;
        cmp(cpu, screen, 0);
        if screen != 0 {
            return Ok(true);
        }
    }
    Ok(false)
}

fn offer_window(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if shared_channel(cpu, mem, 0x54_d9a4)? {
        cpu.eax = 0x54_d99c;
        return offer(cpu, mem);
    }
    cpu.esi = cpu.ebx;
    cpu.esi = imul(cpu, cpu.esi, 0x38);
    cpu.ebp = cpu.esi.wrapping_add(0x54_d884);
    cpu.eax = cpu.ebp;
    mem.call(cpu, 0x1473b6, 0x147e0f)
}

fn offer(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    mem.call(cpu, 0x23515d, 0x147e8c)
}

fn next_window(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cmp(cpu, cpu.ebx, 4);
    if cpu.ebx == 4 {
        cpu.eax = mem.u32(cpu.edi.wrapping_add(4))?;
        mem.call(cpu, 0x1910b8, 0x147e9d)
    } else {
        offer_screen(cpu, mem)
    }
}

fn offer_screen(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.edi;
    mem.call(cpu, 0x14954a, 0x147eaf)
}

fn offered(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    event_done(cpu, mem)
}

fn event_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(0x54_d5b8)?;
    mem.set_u32(0x54_d5bc, cpu.eax)?;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn dispose_screen(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x148148 => {
            cpu.eax = mem.u32(cpu.esi)?;
            pushes(cpu, mem, &[cpu.ebx, cpu.edi])?;
            cpu.ecx = cpu.esi;
            virtual_call(cpu, mem, cpu.eax, 0x54, 0x148151)
        }
        0x148151 => {
            cpu.edi = cpu.eax;
            cpu.eax = mem.u32(cpu.esi)?;
            cpu.ecx = cpu.esi;
            virtual_call(cpu, mem, cpu.eax, 0x50, 0x14815a)
        }
        0x14815a => {
            cpu.ecx = cpu.eax;
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x148262, 0x148163)
        }
        0x148163 => {
            cpu.edx = mem.u32(cpu.eax)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ecx = cpu.eax;
            virtual_call(cpu, mem, cpu.edx, 0x20, 0x14816b)
        }
        0x14816b => {
            cpu.ebx = logic(cpu, 0);
            let mut open = false;
            for at in [0x54_d5cc, 0x54_d9a4, 0x54_d9e8, 0x54_dbb0] {
                if either(cpu, mem, at)? {
                    open = true;
                    break;
                }
            }
            if open {
                cpu.eax = set_low(cpu.eax, 1);
            } else {
                logic(cpu, 0);
                cpu.eax = set_low(cpu.eax, 0);
            }
            cmp8(cpu, cpu.eax, cpu.ebx);
            if open {
                return forget_screen(cpu, mem);
            }
            push(cpu, mem, cpu.ebp)?;
            cpu.edi = 0x54_d884;
            cpu.ebp = 0x54_d62c;
            scan_channels(cpu, mem)
        }
        0x1481d1 => {
            if !zero8(cpu, cpu.eax) {
                return channel_found(cpu, mem);
            }
            cpu.eax = cpu.edi.wrapping_sub(0x118);
            mem.call(cpu, 0x1473b6, 0x1481e0)
        }
        0x1481e0 => {
            if !zero8(cpu, cpu.eax) {
                return channel_found(cpu, mem);
            }
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x1473b6, 0x1481eb)
        }
        _ => {
            if zero8(cpu, cpu.eax) {
                next_scan(cpu, mem)
            } else {
                channel_found(cpu, mem)
            }
        }
    }
}

fn scan_channels(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cmp(cpu, cpu.ebp, 0x54_d76c);
    if cpu.ebp as i32 >= 0x54_d76c {
        return scanned(cpu, mem);
    }
    cpu.eax = cpu.ebp;
    mem.call(cpu, 0x1473b6, 0x1481d1)
}

fn channel_found(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = set_low(cpu.eax, 1);
    next_scan(cpu, mem)
}

fn next_scan(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebp = add(cpu, cpu.ebp, 0x40);
    cpu.edi = add(cpu, cpu.edi, 0x38);
    cmp8(cpu, cpu.eax, cpu.ebx);
    if cpu.eax as u8 == cpu.ebx as u8 {
        scan_channels(cpu, mem)
    } else {
        scanned(cpu, mem)
    }
}

fn scanned(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cmp8(cpu, cpu.eax, cpu.ebx);
    let empty = cpu.eax as u8 == cpu.ebx as u8;
    cpu.ebp = pop(cpu, mem)?;
    if empty {
        mem.set_u8(0x54_d59c, cpu.ebx as u8)?;
    }
    forget_screen(cpu, mem)
}

/// Clears the disposed screen from the list at `0x54dbe0`.
fn forget_screen(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = logic(cpu, 0);
    loop {
        cpu.eax = cpu.ecx.wrapping_add(0x54_dbe0);
        let screen = mem.u32(cpu.eax)?;
        cmp(cpu, screen, cpu.esi);
        if screen == cpu.esi {
            mem.set_u32(cpu.eax, cpu.ebx)?;
        }
        cpu.ecx = add(cpu, cpu.ecx, 4);
        cmp(cpu, cpu.ecx, 0x8c);
        if cpu.ecx >= 0x8c {
            break;
        }
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn dispose_on_channel(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x148241 => mem.call(cpu, 0x148262, 0x148246),
        0x148246 => {
            if logic(cpu, cpu.eax) != 0 {
                cpu.ecx = mem.u32(cpu.eax.wrapping_add(8))?;
                if logic(cpu, cpu.ecx) != 0 {
                    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x70))?;
                    let id = stack(cpu, mem, 4)?;
                    cmp(cpu, cpu.ecx, id);
                    if cpu.ecx == id {
                        return mem.call(cpu, 0x23538b, 0x14825f);
                    }
                }
            }
            mem.ret(cpu, 4)
        }
        _ => mem.ret(cpu, 4),
    }
}

fn check_unpause(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x1482c4 => mem.call(cpu, 0x146840, 0x1482c9),
        0x1482c9 => {
            if zero8(cpu, cpu.eax) {
                mem.ret(cpu, 0)
            } else {
                mem.call(cpu, 0x149227, 0x1482d2)
            }
        }
        _ => {
            if !zero8(cpu, cpu.eax) {
                return mem.ret(cpu, 0);
            }
            cpu.eax = mem.u32(0x51_0c54)?;
            mem.set_u8(cpu.eax.wrapping_add(1), 0)?;
            cpu.eax = logic(cpu, 0);
            cpu.eax = inc(cpu, cpu.eax);
            Ok(TransferAbi::jump(0x125a90))
        }
    }
}

// Online menu, task and variant dialogs.

/// The screen ids `0x148523` closes, in the order of its stack table.
const ONLINE_SCREENS: [u32; 35] = [
    0x2f, 0x34, 0x74, 0x75, 0x76, 0x7a, 0x7d, 0x7e, 0x7f, 0x83, 0x84, 0x85, 0x86, 0x8c, 0x8d, 0x97,
    0x98, 0xa1, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xaf, 0xb0, 0xba, 0xbb, 0xb1, 0xb2, 0xbc, 0xbd, 0xbe,
    0xb3, 0xb4, 0xb5,
];

fn dispose_online_menu(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x148523 => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.esp.wrapping_sub(0x78);
            reserve(cpu, 0x90);
            cpu.eax = logic(cpu, 0);
            if !either(cpu, mem, 0x54_d9e8)? {
                return mem.call(cpu, 0x14935c, 0x1486b3);
            }
            pushes(cpu, mem, &[cpu.ebx, cpu.esi, cpu.edi])?;
            for (i, &id) in (0..).zip(&ONLINE_SCREENS) {
                mem.set_u32(local(cpu, 4 * i - 0x18), id)?;
            }
            mem.set_u32(local(cpu, 0x74), cpu.eax)?;
            cpu.ebx = 0x54_d884;
            online_window(cpu, mem)
        }
        0x148651 => {
            if zero8(cpu, cpu.eax) {
                online_screens(cpu, mem)
            } else {
                cpu.eax = cpu.esi;
                mem.call(cpu, 0x23538b, 0x14865c)
            }
        }
        0x14865c => online_screens(cpu, mem),
        0x148663 => {
            if zero8(cpu, cpu.eax) {
                next_online_window(cpu, mem)
            } else {
                cpu.esi = logic(cpu, 0);
                online_screen(cpu, mem)
            }
        }
        0x148678 => {
            if !zero8(cpu, cpu.eax) {
                cpu.eax = cpu.ebx;
                return mem.call(cpu, 0x23538b, 0x14868b);
            }
            cpu.esi = inc(cpu, cpu.esi);
            cmp(cpu, cpu.esi, 0x23);
            if cpu.esi < 0x23 {
                online_screen(cpu, mem)
            } else {
                next_online_window(cpu, mem)
            }
        }
        0x14868b => next_online_window(cpu, mem),
        0x1486a3 => {
            push(cpu, mem, 4)?;
            cpu.eax = pop(cpu, mem)?;
            mem.call(cpu, 0x236299, 0x1486ab)
        }
        0x1486ab => {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            mem.call(cpu, 0x14935c, 0x1486b3)
        }
        _ => {
            cpu.ebp = add(cpu, cpu.ebp, 0x78);
            leave(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

fn online_window(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = cpu.ebx.wrapping_sub(0x118);
    cpu.eax = cpu.esi;
    mem.call(cpu, 0x1473b6, 0x148651)
}

fn online_screens(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.ebx;
    mem.call(cpu, 0x1473b6, 0x148663)
}

fn online_screen(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let at = local(cpu, -0x18).wrapping_add(cpu.esi.wrapping_mul(4));
    cpu.edi = mem.u32(at)?;
    cpu.eax = mem.u32(local(cpu, 0x74))?;
    cpu.ecx = logic(cpu, 0);
    cpu.ecx = inc(cpu, cpu.ecx);
    mem.call(cpu, 0x1492d6, 0x148678)
}

fn next_online_window(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let at = local(cpu, 0x74);
    let window = inc(cpu, mem.u32(at)?);
    mem.set_u32(at, window)?;
    cpu.ebx = add(cpu, cpu.ebx, 0x38);
    cmp(cpu, cpu.ebx, 0x54_d99c);
    if (cpu.ebx as i32) < 0x54_d99c {
        online_window(cpu, mem)
    } else {
        cpu.eax = 0x54_d9e0;
        mem.call(cpu, 0x23538b, 0x1486a3)
    }
}

fn disconnect(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x148823 => {
            frame(cpu, mem)?;
            reserve(cpu, 0xc);
            push(cpu, mem, 1)?;
            mem.call(cpu, 0x59360, 0x148830)
        }
        0x148830 => {
            push(cpu, mem, 1)?;
            mem.call(cpu, 0x593a0, 0x148837)
        }
        0x148837 => {
            cpu.eax = 0x54_d890;
            loop {
                clear_progress(cpu, mem)?;
                cpu.eax = add(cpu, cpu.eax, 0x38);
                cmp(cpu, cpu.eax, 0x54_d9a8);
                if cpu.eax as i32 >= 0x54_d9a8 {
                    break;
                }
            }
            mem.call(cpu, 0x6cb60, 0x14887c)
        }
        _ => {
            leave(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

/// Resets the progress of any task dialog on the record around EAX.
fn clear_progress(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    for (from, to) in [(-4, -0xc), (0, -8), (0x24, -4)] {
        cpu.ecx = mem.u32(cpu.eax.wrapping_add_signed(from))?;
        mem.set_u32(local(cpu, to), cpu.ecx)?;
    }
    cpu.edx = logic(cpu, 0);
    loop {
        cpu.ecx = mem.u32(local(cpu, -0xc).wrapping_add(cpu.edx.wrapping_mul(4)))?;
        if logic(cpu, cpu.ecx) != 0 {
            let id = mem.u32(cpu.ecx.wrapping_add(0x70))?;
            cmp(cpu, id, 0xb6);
            if id == 0xb6 {
                let at = cpu.ecx.wrapping_add(0x61c);
                mem.u32(at)?;
                mem.set_u32(at, logic(cpu, u32::MAX))?;
            }
        }
        cpu.edx = inc(cpu, cpu.edx);
        cmp(cpu, cpu.edx, 3);
        if cpu.edx >= 3 {
            return Ok(());
        }
    }
}

fn create_variant(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x1489b5 => {
            frame(cpu, mem)?;
            pushes(cpu, mem, &[cpu.ecx, cpu.ebx, cpu.esi])?;
            cpu.esi = cpu.eax;
            mem.call(cpu, 0x216b00, 0x1489c2)
        }
        0x1489c2 => {
            push(cpu, mem, cpu.eax)?;
            let name = mem.u32(local(cpu, 8))?;
            push(cpu, mem, name)?;
            mem.call(cpu, 0x19d220, 0x1489cb)
        }
        0x1489cb => mem.call(cpu, 0x1482e8, 0x1489d0),
        0x1489d0 => {
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x14))?;
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                return commit_variant(cpu, mem);
            }
            cpu.edx = mem.u32(0x4e_3b44)?;
            let at = local(cpu, -4);
            mem.u32(at)?;
            mem.set_u32(at, logic(cpu, 0))?;
            cpu.eax = logic(cpu, cpu.eax & 0xffff);
            cpu.eax = shl(cpu, cpu.eax, 4);
            cpu.eax = mem.u32(cpu.eax.wrapping_add(cpu.edx).wrapping_add(8))?;
            cpu.ecx = cpu.esi.wrapping_mul(5);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = cpu
                .eax
                .wrapping_add(cpu.ecx.wrapping_mul(4))
                .wrapping_add(0x1c);
            let count = mem.u32(cpu.edi.wrapping_add(8))?;
            cmp(cpu, count, 0);
            if count as i32 > 0 {
                variant_setting(cpu, mem)
            } else {
                cpu.edi = pop(cpu, mem)?;
                commit_variant(cpu, mem)
            }
        }
        0x148a12 => {
            let at = local(cpu, -4);
            let index = inc(cpu, mem.u32(at)?);
            mem.set_u32(at, index)?;
            cpu.eax = mem.u32(at)?;
            let count = mem.u32(cpu.edi.wrapping_add(8))?;
            cmp(cpu, cpu.eax, count);
            if (cpu.eax as i32) < count as i32 {
                variant_setting(cpu, mem)
            } else {
                cpu.edi = pop(cpu, mem)?;
                commit_variant(cpu, mem)
            }
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            mem.ret(cpu, 4)
        }
    }
}

fn variant_setting(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.edi.wrapping_add(0xc))?;
    cpu.ecx = mem.u32(local(cpu, -4))?;
    cpu.esi = mem.u32(local(cpu, 8))?;
    cpu.eax = cpu.eax.wrapping_add(cpu.ecx.wrapping_mul(8));
    cpu.ebx = mem.u32(cpu.eax.wrapping_add(4))?;
    cpu.eax = mem.u32(cpu.eax)?;
    mem.call(cpu, 0x2373be, 0x148a12)
}

fn commit_variant(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebx = mem.u32(local(cpu, 8))?;
    mem.call(cpu, 0x19d650, 0x148a26)
}

fn delete_variant(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    delete_edited(pc, cpu, mem, (0x148a2c, 0x54_e49c))
}

fn delete_profile(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    delete_edited(pc, cpu, mem, (0x148afb, 0x54_e5d4))
}

/// Deletes the saved game being edited, or raises error 2 for one with
/// handle bit 21, then forgets it.
fn delete_edited(
    pc: u32,
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    (entry, handle): (u32, u32),
) -> Outcome {
    if pc == entry {
        cpu.eax = mem.u32(handle)?;
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax != u32::MAX {
            cpu.ecx = cpu.eax;
            cpu.ecx = shr(cpu, cpu.ecx, 0x15);
            return if zero8(cpu, cpu.ecx & 1) {
                push(cpu, mem, cpu.eax)?;
                mem.call(cpu, 0x148b27, entry + 0x1a)
            } else {
                push(cpu, mem, 2)?;
                cpu.eax = pop(cpu, mem)?;
                mem.call(cpu, 0x236299, entry + 0x24)
            };
        }
    }
    mem.u32(handle)?;
    mem.set_u32(handle, logic(cpu, u32::MAX))?;
    mem.ret(cpu, 0)
}

fn end_variant_editing(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x148a58 {
        cpu.eax = mem.u32(0x54_e49c)?;
        cmp(cpu, cpu.eax, u32::MAX);
        let editing = cpu.eax != u32::MAX;
        push(cpu, mem, cpu.edi)?;
        cpu.edi = 0x54_e4a0;
        if !editing {
            return clear_variant(cpu, mem);
        }
        cpu.ecx = cpu.eax;
        cpu.ecx = shr(cpu, cpu.ecx, 0x15);
        if zero8(cpu, cpu.ecx & 1) {
            pushes(cpu, mem, &[0, cpu.edi, cpu.eax, u32::MAX])?;
            return mem.call(cpu, 0x215367, 0x148a7d);
        }
    }
    mem.u32(0x54_e49c)?;
    mem.set_u32(0x54_e49c, logic(cpu, u32::MAX))?;
    clear_variant(cpu, mem)
}

fn clear_variant(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, 0x4c)?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.eax = logic(cpu, 0);
    fill(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Pushes the error dialog `0x19b5af` shows: its callbacks, the argument,
/// its user mask and string, then calls it.
fn file_error(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    (callback, string, resume): (u32, u32, u32),
) -> Outcome {
    push(cpu, mem, callback)?;
    let argument = stack(cpu, mem, 0x10)?;
    pushes(cpu, mem, &[argument, 4, string, 3])?;
    mem.call(cpu, 0x19b5af, resume)
}

fn variant_file_error(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc != 0x148aa3 {
        return mem.ret(cpu, 4);
    }
    cpu.eax = dec(cpu, cpu.eax);
    let first = cpu.eax == 0;
    pushes(cpu, mem, &[0, 0x2523b7])?;
    let (callback, string) = if first {
        (0x236964, 0x4b)
    } else {
        cpu.eax = dec(cpu, cpu.eax);
        (0x236989, if cpu.eax == 0 { 0x4f } else { 0x0d })
    };
    file_error(cpu, mem, (callback, string, 0x148ad7))
}

fn profile_file_error(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc != 0x148ca8 {
        return mem.ret(cpu, 4);
    }
    cpu.eax = dec(cpu, cpu.eax);
    let (callback, string) = if cpu.eax == 0 {
        (0x236964, 0x4a)
    } else {
        cpu.eax = dec(cpu, cpu.eax);
        if cpu.eax == 0 {
            (0x236973, 0x4e)
        } else {
            cpu.eax = dec(cpu, cpu.eax);
            cpu.eax = dec(cpu, cpu.eax);
            if cpu.eax != 0 {
                return mem.ret(cpu, 4);
            }
            (0x236973, 0x0c)
        }
    };
    pushes(cpu, mem, &[0, 0x2523b7])?;
    file_error(cpu, mem, (callback, string, 0x148cf9))
}

// Saved game files and player profiles.

fn delete_saved_file(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x148b27 => {
            frame(cpu, mem)?;
            reserve(cpu, 0x1e4);
            pushes(cpu, mem, &[cpu.ebx, cpu.esi])?;
            let file = mem.u32(local(cpu, 8))?;
            push(cpu, mem, file)?;
            mem.call(cpu, 0x215e60, 0x148b3a)
        }
        0x148b3a => {
            cpu.esi = logic(cpu, 0);
            profile_of(cpu, mem)
        }
        0x148b4c => {
            let held = mem.u32(local(cpu, -4))?;
            cmp(cpu, held, u32::MAX);
            if held == u32::MAX {
                return next_profile(cpu, mem);
            }
            cpu.eax = mem.u32(local(cpu, -4))?;
            cpu.ecx = mem.u32(local(cpu, 8))?;
            mem.call(cpu, 0x217300, 0x148b5d)
        }
        0x148b5d => {
            let held = mem.u32(local(cpu, -4))?;
            cmp(cpu, cpu.eax, held);
            if cpu.eax == held {
                return next_profile(cpu, mem);
            }
            push(cpu, mem, cpu.eax)?;
            cpu.eax = local(cpu, -0x1e4);
            pushes(cpu, mem, &[cpu.eax, cpu.esi])?;
            mem.call(cpu, 0x18fb34, 0x148b70)
        }
        _ => next_profile(cpu, mem),
    }
}

/// `0x18fc44` reads controller ESI's profile and its file at `[ebp-4]`.
fn profile_of(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebx = local(cpu, -4);
    cpu.eax = local(cpu, -0x1e4);
    cpu.ecx = cpu.esi;
    mem.call(cpu, 0x18fc44, 0x148b4c)
}

fn next_profile(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = logic(cpu, u32::MAX);
    logic(cpu, cpu.esi);
    if cpu.esi as i32 >= 0 {
        cmp(cpu, cpu.esi, 3);
        if (cpu.esi as i32) < 3 {
            cpu.eax = cpu.esi.wrapping_add(1);
        }
    }
    cmp(cpu, cpu.eax, u32::MAX);
    cpu.esi = cpu.eax;
    if cpu.eax != u32::MAX {
        profile_of(cpu, mem)
    } else {
        cpu.esi = pop(cpu, mem)?;
        cpu.ebx = pop(cpu, mem)?;
        leave(cpu, mem)?;
        mem.ret(cpu, 4)
    }
}

fn save_profile(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x148b8c => {
            frame(cpu, mem)?;
            reserve(cpu, 0x1e4);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(0x54_e5d4)?;
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi == u32::MAX {
                return saved(cpu, mem);
            }
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(0x54_e5d0)?;
            logic(cpu, cpu.esi);
            let in_range = if (cpu.esi as i32) < 0 {
                cpu.eax = logic(cpu, 0);
                true
            } else {
                push(cpu, mem, 3)?;
                cpu.eax = pop(cpu, mem)?;
                cmp(cpu, cpu.eax, cpu.esi);
                let in_range = cpu.eax as i32 >= cpu.esi as i32;
                if in_range {
                    cpu.eax = cpu.esi;
                }
                in_range
            };
            if in_range {
                cmp(cpu, cpu.eax, cpu.esi);
                if cpu.eax == cpu.esi {
                    push(cpu, mem, cpu.ebx)?;
                    cpu.ebx = local(cpu, -4);
                    cpu.eax = local(cpu, -0x1e4);
                    cpu.ecx = cpu.esi;
                    return mem.call(cpu, 0x18fc44, 0x148bce);
                }
            }
            write_profile(cpu, mem)
        }
        0x148bce => {
            let held = mem.u32(local(cpu, -4))?;
            cmp(cpu, held, cpu.edi);
            let signed_in = held == cpu.edi;
            cpu.ebx = pop(cpu, mem)?;
            if !signed_in {
                return write_profile(cpu, mem);
            }
            let file = mem.u32(local(cpu, -4))?;
            pushes(cpu, mem, &[file, 0x54_e5d8, cpu.esi])?;
            mem.call(cpu, 0x18fd20, 0x148be2)
        }
        _ => {
            cpu.esi = pop(cpu, mem)?;
            saved(cpu, mem)
        }
    }
}

fn write_profile(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.edi;
    cpu.eax = shr(cpu, cpu.eax, 0x15);
    if zero8(cpu, cpu.eax & 1) {
        pushes(cpu, mem, &[0, 0x54_e5d8, cpu.edi, cpu.esi])?;
        return mem.call(cpu, 0x2153dd, 0x148bfb);
    }
    cpu.esi = pop(cpu, mem)?;
    saved(cpu, mem)
}

fn saved(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn end_profile_editing(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x148bff {
        push(cpu, mem, cpu.edi)?;
        return mem.call(cpu, 0x148b8c, 0x148c05);
    }
    push(cpu, mem, 0x78)?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.eax = logic(cpu, 0);
    cpu.edi = 0x54_e5d8;
    fill(cpu, mem)?;
    for at in [0x54_e5d0, 0x54_e5d4] {
        mem.u32(at)?;
        mem.set_u32(at, logic(cpu, u32::MAX))?;
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn create_profile(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x148c3e => {
            frame(cpu, mem)?;
            reserve(cpu, 0x100);
            push(cpu, mem, cpu.ebx)?;
            cpu.eax = local(cpu, -0x100);
            cpu.ebx = logic(cpu, 0);
            pushes(cpu, mem, &[cpu.eax, cpu.ebx])?;
            mem.set_u32(0x55_c154, cpu.ebx)?;
            mem.call(cpu, 0x215f40, 0x148c5d)
        }
        0x148c5d => {
            if zero8(cpu, cpu.eax) {
                let user = mem.u32(local(cpu, 8))?;
                push(cpu, mem, user)?;
                cpu.eax = mem.u32(0x55_c154)?;
                return mem.call(cpu, 0x148ca8, 0x148c96);
            }
            pushes(cpu, mem, &[cpu.esi, cpu.edi, 0x20])?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ecx = local(cpu, -0x100);
            cpu.edi = 0x54_e5e0;
            mem.call(cpu, 0x13fac0, 0x148c76)
        }
        0x148c76 => {
            cpu.ecx = mem.u32(local(cpu, 8))?;
            pushes(cpu, mem, &[cpu.esi, cpu.edi])?;
            let name = mem.u32(local(cpu, 0xc))?;
            push(cpu, mem, name)?;
            mem.call(cpu, 0x238c21, 0x148c83)
        }
        0x148c83 => {
            cpu.edi = pop(cpu, mem)?;
            cpu.ebx = set_low(cpu.ebx, 1);
            cpu.esi = pop(cpu, mem)?;
            created(cpu, mem)
        }
        _ => created(cpu, mem),
    }
}

fn created(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 8)
}

fn progress_block_size(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x148c9d {
        push(cpu, mem, 0x40_c400)?;
        mem.call(cpu, 0x216c70, 0x148ca7)
    } else {
        mem.ret(cpu, 0)
    }
}

fn storage_block_size(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x148d0d => {
            push(cpu, mem, cpu.esi)?;
            cpu.eax = logic(cpu, 0);
            push(cpu, mem, cpu.edi)?;
            cpu.eax = inc(cpu, cpu.eax);
            mem.call(cpu, 0x216c40, 0x148d17)
        }
        0x148d17 => {
            cpu.esi = cpu.eax;
            cpu.eax = logic(cpu, 0);
            mem.call(cpu, 0x216c40, 0x148d20)
        }
        0x148d20 => {
            cpu.edi = cpu.eax;
            mem.call(cpu, 0x148c9d, 0x148d27)
        }
        _ => {
            cpu.edi = add(cpu, cpu.edi, cpu.esi);
            cpu.eax = cpu.eax.wrapping_add(cpu.edi).wrapping_add(1);
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
    }
}

// Which controller drives the screens.

/// `0x235294` or `0x235276` on the screen ECX holds, with the argument.
fn ask_screen(cpu: &mut CpuAbi, mem: &mut Guest, target: u32, resume: u32) -> Outcome {
    let argument = stack(cpu, mem, 0x14)?;
    push(cpu, mem, argument)?;
    mem.call(cpu, target, resume)
}

/// The prologue `0x148f36` and `0x148fff` share, up to their window call.
fn controller_window(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Outcome {
    cpu.eax = stack(cpu, mem, 4)?;
    pushes(cpu, mem, &[cpu.ebx, cpu.ebp, cpu.esi, cpu.edi])?;
    cpu.ebx = set_low(cpu.ebx, 0);
    logic(cpu, 0);
    mem.call(cpu, 0x1910b8, resume)
}

fn controller_answer(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn specific_controller(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    // `call 0x235246` on the channel in ESI.
    let driven = |cpu: &mut CpuAbi, mem: &mut Guest, resume| mem.call(cpu, 0x235246, resume);
    match pc {
        0x148f36 => controller_window(cpu, mem, 0x148f45),
        0x148f45 => {
            cpu.ebp = cpu.eax;
            cmp(cpu, cpu.ebp, u32::MAX);
            if cpu.ebp == u32::MAX {
                push(cpu, mem, 4)?;
                cpu.ebp = pop(cpu, mem)?;
            }
            drive_window(cpu, mem)
        }
        0x148f5e => {
            if !zero8(cpu, cpu.eax) {
                cpu.ecx = cpu.esi;
                return ask_screen(cpu, mem, 0x235294, 0x148ff4);
            }
            primary_channel(cpu, mem)
        }
        0x148f76 => {
            if !zero8(cpu, cpu.eax) {
                return ask_channel(cpu, mem);
            }
            cmp(cpu, cpu.ebp, 4);
            if cpu.ebp == 4 {
                cpu.esi = 0x54_dba8;
                driven(cpu, mem, 0x148f89)
            } else {
                cpu.esi = cpu.edi.wrapping_add(0x54_d76c);
                driven(cpu, mem, 0x148f98)
            }
        }
        0x148f89 => {
            if !zero8(cpu, cpu.eax) {
                cpu.ecx = 0x54_dba8;
                return ask_screen(cpu, mem, 0x235294, 0x148ff4);
            }
            cpu.esi = cpu.edi.wrapping_add(0x54_d76c);
            driven(cpu, mem, 0x148f98)
        }
        0x148f98 => {
            if !zero8(cpu, cpu.eax) {
                return ask_channel(cpu, mem);
            }
            cmp(cpu, cpu.ebp, 4);
            if cpu.ebp == 4 {
                cpu.esi = 0x54_d9e0;
                driven(cpu, mem, 0x148fab)
            } else {
                window_channel(cpu, mem)
            }
        }
        0x148fab => {
            if !zero8(cpu, cpu.eax) {
                cpu.ecx = cpu.esi;
                return ask_screen(cpu, mem, 0x235294, 0x148ff4);
            }
            window_channel(cpu, mem)
        }
        0x148fbf => {
            if zero8(cpu, cpu.eax) {
                next_driven(cpu, mem)
            } else {
                ask_channel(cpu, mem)
            }
        }
        0x148fce => {
            cpu.ebx = set_low(cpu.ebx, cpu.eax as u8);
            next_driven(cpu, mem)
        }
        _ => {
            cpu.ebx = set_low(cpu.ebx, cpu.eax as u8);
            controller_answer(cpu, mem)
        }
    }
}

fn drive_window(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cmp(cpu, cpu.ebp, 4);
    if cpu.ebp == 4 {
        cpu.esi = 0x54_d99c;
        mem.call(cpu, 0x235246, 0x148f5e)
    } else {
        primary_channel(cpu, mem)
    }
}

fn primary_channel(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = cpu.ebp;
    cpu.edi = imul(cpu, cpu.edi, 0x38);
    cpu.esi = cpu.edi.wrapping_add(0x54_d884);
    mem.call(cpu, 0x235246, 0x148f76)
}

fn window_channel(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.ebp;
    cpu.eax = shl(cpu, cpu.eax, 6);
    cpu.esi = cpu.eax.wrapping_add(0x54_d62c);
    mem.call(cpu, 0x235246, 0x148fbf)
}

fn ask_channel(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let argument = stack(cpu, mem, 0x14)?;
    push(cpu, mem, argument)?;
    cpu.ecx = cpu.esi;
    mem.call(cpu, 0x235294, 0x148fce)
}

fn next_driven(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cmp(cpu, cpu.ebp, 4);
    if cpu.ebp == 4 {
        return controller_answer(cpu, mem);
    }
    let found = !zero8(cpu, cpu.ebx);
    push(cpu, mem, 4)?;
    cpu.ebp = pop(cpu, mem)?;
    if found {
        controller_answer(cpu, mem)
    } else {
        drive_window(cpu, mem)
    }
}

fn attached_to_controller(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x148fff => controller_window(cpu, mem, 0x14900e),
        0x14900e => {
            cpu.edi = cpu.eax;
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi == u32::MAX {
                push(cpu, mem, 4)?;
                cpu.edi = pop(cpu, mem)?;
            }
            attached_window(cpu, mem)
        }
        0x149049 => {
            if !zero8(cpu, cpu.eax) {
                cpu.ecx = cpu.ebp;
                return ask_screen(cpu, mem, 0x235276, 0x1490b1);
            }
            if shared_attached(cpu, mem, 0x54_dbb0)? {
                cpu.ecx = 0x54_dba8;
                return ask_screen(cpu, mem, 0x235276, 0x1490e1);
            }
            cpu.esi = cpu.esi.wrapping_add(0x54_d76c);
            cpu.eax = cpu.esi;
            mem.call(cpu, 0x1473b6, 0x149075)
        }
        0x149075 => {
            if !zero8(cpu, cpu.eax) {
                cpu.ecx = cpu.esi;
                return ask_screen(cpu, mem, 0x235276, 0x1490b1);
            }
            if shared_attached(cpu, mem, 0x54_d9e8)? {
                cpu.ecx = 0x54_d9e0;
                return ask_screen(cpu, mem, 0x235276, 0x1490e1);
            }
            cpu.eax = cpu.edi;
            cpu.eax = shl(cpu, cpu.eax, 6);
            cpu.esi = cpu.eax.wrapping_add(0x54_d62c);
            cpu.eax = cpu.esi;
            mem.call(cpu, 0x1473b6, 0x1490a2)
        }
        0x1490a2 => {
            if zero8(cpu, cpu.eax) {
                next_attached(cpu, mem)
            } else {
                cpu.ecx = cpu.esi;
                ask_screen(cpu, mem, 0x235276, 0x1490b1)
            }
        }
        0x1490b1 => {
            cpu.ebx = set_low(cpu.ebx, cpu.eax as u8);
            next_attached(cpu, mem)
        }
        _ => {
            cpu.ebx = set_low(cpu.ebx, cpu.eax as u8);
            controller_answer(cpu, mem)
        }
    }
}

fn shared_attached(cpu: &mut CpuAbi, mem: &Guest, at: u32) -> Result<bool, GuestFault> {
    cmp(cpu, cpu.edi, 4);
    if cpu.edi != 4 {
        return Ok(false);
    }
    either(cpu, mem, at)
}

fn attached_window(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if shared_attached(cpu, mem, 0x54_d9a4)? {
        cpu.ecx = 0x54_d99c;
        return ask_screen(cpu, mem, 0x235276, 0x1490e1);
    }
    cpu.esi = cpu.edi;
    cpu.esi = imul(cpu, cpu.esi, 0x38);
    cpu.ebp = cpu.esi.wrapping_add(0x54_d884);
    cpu.eax = cpu.ebp;
    mem.call(cpu, 0x1473b6, 0x149049)
}

fn next_attached(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cmp(cpu, cpu.edi, 4);
    if cpu.edi == 4 {
        return controller_answer(cpu, mem);
    }
    let found = !zero8(cpu, cpu.ebx);
    push(cpu, mem, 4)?;
    cpu.edi = pop(cpu, mem)?;
    if found {
        controller_answer(cpu, mem)
    } else {
        attached_window(cpu, mem)
    }
}

// Whether channels hold screens.

fn active_on_channel(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x14917c {
        pushes(cpu, mem, &[cpu.ebx, cpu.esi])?;
        cpu.ebx = logic(cpu, 0);
        cpu.eax = set_low(cpu.eax, 0);
        cpu.esi = logic(cpu, 0);
    } else {
        cpu.esi = inc(cpu, cpu.esi);
        cmp(cpu, cpu.esi, 5);
        if cpu.esi as i32 >= 5 {
            return channel_answer(cpu, mem);
        }
    }
    loop {
        cmp8(cpu, cpu.eax, cpu.ebx);
        if cpu.eax as u8 != cpu.ebx as u8 {
            return channel_answer(cpu, mem);
        }
        cpu.ecx = stack(cpu, mem, 0xc)?;
        sub_flags(cpu, cpu.ecx, cpu.ebx, 32);
        cpu.ecx = cpu.ecx.wrapping_sub(cpu.ebx);
        let mut kind = 0;
        while cpu.ecx != 0 && kind < 6 {
            cpu.ecx = dec(cpu, cpu.ecx);
            kind += 1;
        }
        if cpu.ecx == 0 {
            // Per window records are asked through `0x1473b6`.
            let record = match kind {
                1 | 3 => {
                    cpu.eax = cpu.esi;
                    cpu.eax = imul(cpu, cpu.eax, 0x38);
                    Some(if kind == 1 { 0x54_d884 } else { 0x54_d76c })
                }
                5 => {
                    cpu.eax = cpu.esi;
                    cpu.eax = shl(cpu, cpu.eax, 6);
                    Some(0x54_d62c)
                }
                _ => None,
            };
            if let Some(base) = record {
                cpu.eax = add(cpu, cpu.eax, base);
                return mem.call(cpu, 0x1473b6, 0x1491c5);
            }
            let at = [0x54_d9a4, 0, 0x54_dbb0, 0, 0x54_d9e8, 0, 0x54_d5cc][kind];
            let first = mem.u32(at)?;
            cmp(cpu, first, cpu.ebx);
            let mut held = first != cpu.ebx;
            if !held {
                let second = mem.u32(at + 4)?;
                cmp(cpu, second, cpu.ebx);
                held = second != cpu.ebx;
            }
            if held {
                cpu.eax = set_low(cpu.eax, 1);
            } else {
                logic(cpu, 0);
                cpu.eax = set_low(cpu.eax, 0);
            }
            push(cpu, mem, 5)?;
            cpu.esi = pop(cpu, mem)?;
        }
        cpu.esi = inc(cpu, cpu.esi);
        cmp(cpu, cpu.esi, 5);
        if cpu.esi as i32 >= 5 {
            return channel_answer(cpu, mem);
        }
    }
}

fn channel_answer(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

/// `push channel; call 0x14917c` for each channel kind in turn.
fn ask_kind(cpu: &mut CpuAbi, mem: &mut Guest, kind: u32, resume: u32) -> Outcome {
    push(cpu, mem, kind)?;
    mem.call(cpu, 0x14917c, resume)
}

fn active_anywhere(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    const ASKS: [(u32, u32); 7] = [
        (0, 0x14922e),
        (1, 0x149239),
        (3, 0x149244),
        (5, 0x14924f),
        (6, 0x14925a),
        (4, 0x149265),
        (2, 0x149270),
    ];
    let next = match ASKS.iter().position(|&(_, resume)| resume == pc) {
        None => 0,
        Some(done) => {
            if !zero8(cpu, cpu.eax) {
                cpu.eax = set_low(cpu.eax, 1);
                return mem.ret(cpu, 0);
            }
            done + 1
        }
    };
    match ASKS.get(next) {
        Some(&(kind, resume)) => ask_kind(cpu, mem, kind, resume),
        None => mem.ret(cpu, 0),
    }
}

fn map_switch_dialog(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x149318 {
        frame(cpu, mem)?;
        reserve(cpu, 0xc);
        pushes(cpu, mem, &[cpu.ebx, cpu.esi])?;
        cpu.ebx = set_low(cpu.ebx, 0);
        logic(cpu, 0);
        push(cpu, mem, cpu.edi)?;
        for (offset, id) in [(-0xc, 0x3a), (-8, 0x23), (-4, 0x38)] {
            mem.set_u32(local(cpu, offset), id)?;
        }
        cpu.esi = logic(cpu, 0);
    } else {
        if !zero8(cpu, cpu.eax) {
            cpu.ebx = set_low(cpu.ebx, 1);
        }
        cpu.esi = inc(cpu, cpu.esi);
        cmp(cpu, cpu.esi, 3);
        if cpu.esi >= 3 {
            cpu.edi = pop(cpu, mem)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
            cpu.ebx = pop(cpu, mem)?;
            leave(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
    }
    cpu.edi = mem.u32(local(cpu, -0xc).wrapping_add(cpu.esi.wrapping_mul(4)))?;
    push(cpu, mem, 4)?;
    cpu.ecx = logic(cpu, 0);
    cpu.eax = pop(cpu, mem)?;
    cpu.ecx = inc(cpu, cpu.ecx);
    mem.call(cpu, 0x1492d6, 0x149349)
}

fn dispose_keyboard(_: u32, cpu: &mut CpuAbi, _: &mut Guest) -> Outcome {
    cpu.eax = 0x54_dba8;
    Ok(TransferAbi::jump(0x23538b))
}

// Events no screen handled.

fn mainmenu_event(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x1494af => {
            for (offset, wanted) in [(0, 5), (8, 3)] {
                let value = mem.u32(cpu.esi.wrapping_add(offset))?;
                cmp(cpu, value, wanted);
                if value != wanted {
                    return mem.ret(cpu, 0);
                }
            }
            mem.call(cpu, 0x6c7e0, 0x1494c7)
        }
        0x1494c7 => {
            if zero8(cpu, cpu.eax) {
                return mem.ret(cpu, 0);
            }
            if !player_enabled(cpu, mem)? {
                return mem.ret(cpu, 0);
            }
            mem.call(cpu, 0x1900a5, 0x1494e9)
        }
        0x1494e9 | 0x1494f4 | 0x1494ff | 0x14950a | 0x149515 | 0x149520 => {
            if !zero8(cpu, cpu.eax) {
                return mem.ret(cpu, 0);
            }
            match pc {
                0x1494e9 => ask_kind(cpu, mem, 4, 0x1494f4),
                0x1494f4 => ask_kind(cpu, mem, 2, 0x1494ff),
                0x1494ff => ask_kind(cpu, mem, 0, 0x14950a),
                0x14950a => ask_kind(cpu, mem, 1, 0x149515),
                0x149515 => ask_kind(cpu, mem, 3, 0x149520),
                _ => mem.call(cpu, 0x199d7c, 0x149529),
            }
        }
        0x149529 => {
            cmp(cpu, cpu.eax, 6);
            if cpu.eax == 6 {
                return mem.ret(cpu, 0);
            }
            mem.call(cpu, 0x199d7c, 0x149533)
        }
        _ => {
            cmp(cpu, cpu.eax, 7);
            if cpu.eax == 7 {
                return mem.ret(cpu, 0);
            }
            let blocked = mem.u8(0x46_70cd)?;
            cmp8(cpu, blocked.into(), 0);
            if blocked != 0 {
                return mem.ret(cpu, 0);
            }
            cpu.ecx = mem.u32(cpu.esi.wrapping_add(4))?;
            Ok(TransferAbi::jump(0x1496c7))
        }
    }
}

/// Bit 5 of the flags of the player at index EAX.
fn player_enabled(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.eax = mem.u32(cpu.esi.wrapping_add(4))?;
    cpu.ecx = cpu.eax;
    cpu.ecx = imul(cpu, cpu.ecx, 0xc70);
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x54_e8e0))?;
    cpu.ecx = shr(cpu, cpu.ecx, 5);
    Ok(!zero8(cpu, cpu.ecx & 1))
}

fn unhandled_event(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x14954a => {
            let mode = mem.u8(0x54_d5a8)? as i8;
            cpu.ecx = mode as u32;
            sub_flags(cpu, cpu.ecx, 0, 32);
            if mode == 0 {
                return game_event(cpu, mem);
            }
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx == 0 {
                return pause_event(cpu, mem);
            }
            cpu.ecx = dec(cpu, cpu.ecx);
            if cpu.ecx != 0 {
                return mem.ret(cpu, 0);
            }
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            mem.call(cpu, 0x1494af, 0x149564)
        }
        0x149564 => {
            cpu.esi = pop(cpu, mem)?;
            mem.ret(cpu, 0)
        }
        // The game arm, `0x149366`.
        0x149394 => {
            if !zero8(cpu, cpu.eax) {
                push(cpu, mem, 2)?;
                cpu.eax = pop(cpu, mem)?;
                cpu.edi = pop(cpu, mem)?;
                return Ok(TransferAbi::jump(0x236299));
            }
            mem.call(cpu, 0x13cb40, 0x1493a6)
        }
        0x1493a6 => {
            if !zero8(cpu, cpu.eax) {
                return game_done(cpu, mem);
            }
            cpu.eax = logic(cpu, 0);
            cpu.eax = inc(cpu, cpu.eax);
            cpu.ecx = cpu.edi;
            cpu.eax = shl(cpu, cpu.eax, cpu.ecx);
            pushes(cpu, mem, &[0x2320c4, cpu.eax])?;
            mem.call(cpu, 0x149f1e, 0x1493bc)
        }
        0x1493bc => game_done(cpu, mem),
        0x1493c7 => {
            if zero8(cpu, cpu.eax) {
                cpu.esi = pop(cpu, mem)?;
                return game_done(cpu, mem);
            }
            cpu.esi = 0x54_d62c;
            close_window(cpu, mem, 0x1493d7)
        }
        0x1493d7 => {
            if next_record(cpu) {
                return close_window(cpu, mem, 0x1493d7);
            }
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(4))?;
            cpu.esi = pop(cpu, mem)?;
            cpu.edi = pop(cpu, mem)?;
            Ok(TransferAbi::jump(0x1496c7))
        }
        // The pause arm, `0x1493ef`.
        0x14942f => {
            if zero8(cpu, cpu.eax) {
                mem.call(cpu, 0x68290, 0x149442)
            } else {
                push(cpu, mem, 2)?;
                cpu.eax = pop(cpu, mem)?;
                mem.call(cpu, 0x236299, 0x14943b)
            }
        }
        0x149442 => {
            if !zero8(cpu, cpu.eax) {
                return pause_done(cpu, mem);
            }
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x1910b8, 0x14944d)
        }
        0x14944d => {
            logic(cpu, cpu.eax);
            if (cpu.eax as i32) < 0 {
                return pause_done(cpu, mem);
            }
            cmp(cpu, cpu.eax, 3);
            if cpu.eax as i32 > 3 {
                return pause_done(cpu, mem);
            }
            let at = local(cpu, -0x14);
            mem.u32(at)?;
            mem.set_u32(at, logic(cpu, 0))?;
            pushes(cpu, mem, &[0x1475c7, cpu.eax])?;
            cpu.eax = logic(cpu, 0);
            cpu.eax = inc(cpu, cpu.eax);
            cpu.ecx = cpu.edi;
            cpu.eax = shl(cpu, cpu.eax, cpu.ecx);
            push(cpu, mem, 5)?;
            cpu.edx = logic(cpu, 0);
            cpu.ecx = local(cpu, -0x20);
            push(cpu, mem, cpu.eax)?;
            cpu.eax &= 0xffff_0000;
            logic(cpu, 0);
            mem.call(cpu, 0x149f49, 0x149477)
        }
        0x149477 => run_request(cpu, mem, 0x14947d),
        0x149488 => {
            if zero8(cpu, cpu.eax) {
                cpu.esi = pop(cpu, mem)?;
                return pause_done(cpu, mem);
            }
            cpu.esi = 0x54_d62c;
            close_window(cpu, mem, 0x149498)
        }
        0x149498 => {
            if next_record(cpu) {
                return close_window(cpu, mem, 0x149498);
            }
            cpu.ecx = mem.u32(cpu.edi.wrapping_add(4))?;
            mem.call(cpu, 0x1496c7, 0x1494ab)
        }
        0x1494ab => {
            cpu.esi = pop(cpu, mem)?;
            pause_done(cpu, mem)
        }
        // `0x14943b` and `0x14947d` leave the pause arm.
        _ => pause_done(cpu, mem),
    }
}

/// What both arms test first: a type 5 event of kind 3 or 12. Whether to
/// go on, and if so whether it is kind 12.
fn arm_event(cpu: &mut CpuAbi, mem: &Guest) -> Result<Option<bool>, GuestFault> {
    let kind = mem.u32(cpu.edi)?;
    cmp(cpu, kind, 5);
    if kind != 5 {
        return Ok(None);
    }
    cpu.eax = mem.u32(cpu.edi.wrapping_add(8))?;
    cmp(cpu, cpu.eax, 3);
    if cpu.eax == 3 {
        return Ok(Some(false));
    }
    cmp(cpu, cpu.eax, 0xc);
    Ok((cpu.eax == 0xc).then_some(true))
}

/// The event's player and whether it has one; then `call 0x147d13`.
fn has_player(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    cpu.edi = mem.u32(cpu.edi.wrapping_add(4))?;
    cpu.eax = cpu.edi;
    cpu.eax = imul(cpu, cpu.eax, 0xc70);
    let player = mem.u32(cpu.eax.wrapping_add(0x54_e8e4))?;
    cmp(cpu, player, u32::MAX);
    Ok(player != u32::MAX)
}

fn game_event(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.eax;
    match arm_event(cpu, mem)? {
        None => game_done(cpu, mem),
        Some(true) if has_player(cpu, mem)? => mem.call(cpu, 0x147d13, 0x149394),
        Some(true) => game_done(cpu, mem),
        Some(false) => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.edi.wrapping_add(4))?;
            mem.call(cpu, 0x14a0d7, 0x1493c7)
        }
    }
}

fn pause_event(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    frame(cpu, mem)?;
    reserve(cpu, 0x20);
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.eax;
    match arm_event(cpu, mem)? {
        None => pause_done(cpu, mem),
        Some(true) if has_player(cpu, mem)? => mem.call(cpu, 0x147d13, 0x14942f),
        Some(true) => pause_done(cpu, mem),
        Some(false) => {
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.edi.wrapping_add(4))?;
            mem.call(cpu, 0x14a0d7, 0x149488)
        }
    }
}

fn game_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn pause_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn close_window(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Outcome {
    cpu.eax = mem.u32(cpu.esi)?;
    cpu.ecx = cpu.esi;
    virtual_call(cpu, mem, cpu.eax, 0xc, resume)
}

/// Steps ESI through the window records at `0x54d62c`.
fn next_record(cpu: &mut CpuAbi) -> bool {
    cpu.esi = add(cpu, cpu.esi, 0x40);
    cmp(cpu, cpu.esi, 0x54_d76c);
    (cpu.esi as i32) < 0x54_d76c
}

// Online tasks.

fn online_update(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x149570 => {
            frame(cpu, mem)?;
            push(cpu, mem, cpu.ecx)?;
            cpu.eax = local(cpu, -4);
            push(cpu, mem, cpu.eax)?;
            mem.call(cpu, 0x6c7c0, 0x14957d)
        }
        0x14957d => {
            if zero8(cpu, cpu.eax) {
                return updated(cpu, mem);
            }
            cpu.ecx = mem.u32(local(cpu, -4))?;
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = logic(cpu, 0);
            cpu.ebx = inc(cpu, cpu.ebx);
            if logic(cpu, cpu.ecx) != 0 {
                cmp(cpu, cpu.ecx, cpu.ebx);
                if cpu.ecx != cpu.ebx {
                    cpu.ebx = set_low(cpu.ebx, 0);
                    logic(cpu, 0);
                }
            }
            push(cpu, mem, 0)?;
            mem.call(cpu, 0x1486b8, 0x149599)
        }
        0x149599 => {
            let online = !zero8(cpu, cpu.ebx);
            cpu.ebx = pop(cpu, mem)?;
            if online {
                mem.call(cpu, 0x1495aa, 0x1495a3)
            } else {
                updated(cpu, mem)
            }
        }
        0x1495a3 => mem.call(cpu, 0x14963e, 0x1495a8),
        _ => updated(cpu, mem),
    }
}

fn updated(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    leave(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `edi; leave; ret`.
fn polled(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    updated(cpu, mem)
}

fn clan_search_task(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    const TASK: u32 = 0x54_dce4;
    match pc {
        0x1495aa => {
            frame(cpu, mem)?;
            reserve(cpu, 0x68);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(TASK)?;
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi == u32::MAX {
                return polled(cpu, mem);
            }
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x6b5d0, 0x1495c3)
        }
        0x1495c3 => {
            logic(cpu, cpu.eax);
            mem.set_u8(local(cpu, -1), u8::from(cpu.eax != 0))?;
            logic(cpu, cpu.eax);
            if cpu.eax as i32 <= 0 {
                return search_checked(cpu, mem);
            }
            cmp(cpu, cpu.eax, 2);
            if cpu.eax as i32 > 2 {
                return search_checked(cpu, mem);
            }
            push(cpu, mem, cpu.ebx)?;
            cpu.eax = local(cpu, -0x68);
            push(cpu, mem, cpu.eax)?;
            cpu.ebx = local(cpu, -8);
            mem.set_u32(local(cpu, -8), 8)?;
            mem.call(cpu, 0xabd00, 0x1495e6)
        }
        0x1495e6 => {
            let found = mem.u32(local(cpu, -8))?;
            cmp(cpu, found, 0);
            if found as i32 <= 0 {
                cpu.ebx = pop(cpu, mem)?;
                return search_checked(cpu, mem);
            }
            pushes(cpu, mem, &[cpu.esi, 1])?;
            mem.call(cpu, 0x18fa4d, 0x1495f4)
        }
        0x1495f4 => {
            cpu.esi = cpu.eax;
            logic(cpu, cpu.esi);
            if (cpu.esi as i32) >= 0 {
                cmp(cpu, cpu.esi, 4);
                if (cpu.esi as i32) < 4 {
                    cpu.ebx = mem.u32(TASK)?;
                    push(cpu, mem, 0x54_dcec)?;
                    cpu.eax = local(cpu, -0x68);
                    push(cpu, mem, cpu.eax)?;
                    return mem.call(cpu, 0xabdb0, 0x149613);
                }
            }
            searched(cpu, mem)
        }
        0x149613 => {
            push(cpu, mem, cpu.esi)?;
            cpu.ebx = local(cpu, -0x68);
            mem.call(cpu, 0xac110, 0x14961c)
        }
        0x14961c => {
            mem.set_u32(0x54_dce8, cpu.eax)?;
            searched(cpu, mem)
        }
        _ => {
            mem.u32(TASK)?;
            mem.set_u32(TASK, logic(cpu, u32::MAX))?;
            polled(cpu, mem)
        }
    }
}

fn searched(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    search_checked(cpu, mem)
}

fn search_checked(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let done = mem.u8(local(cpu, -1))?;
    cmp8(cpu, done.into(), 0);
    if done == 0 {
        return polled(cpu, mem);
    }
    cpu.edi = mem.u32(0x54_dce4)?;
    mem.call(cpu, 0x6b640, 0x149634)
}

fn clan_list_task(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    const TASK: u32 = 0x54_dce8;
    match pc {
        0x14963e => {
            frame(cpu, mem)?;
            reserve(cpu, 0x4b8);
            push(cpu, mem, cpu.edi)?;
            cpu.edi = mem.u32(TASK)?;
            cmp(cpu, cpu.edi, u32::MAX);
            if cpu.edi == u32::MAX {
                return polled(cpu, mem);
            }
            cpu.eax = cpu.edi;
            mem.call(cpu, 0x6b5d0, 0x14965a)
        }
        0x14965a => {
            let mut done = false;
            if logic(cpu, cpu.eax) != 0 {
                cmp(cpu, cpu.eax, 1);
                mem.set_u8(local(cpu, -1), 1)?;
                done = cpu.eax != 1;
            }
            if !done {
                mem.set_u8(local(cpu, -1), 0)?;
            }
            cpu.eax = dec(cpu, cpu.eax);
            cpu.eax = dec(cpu, cpu.eax);
            if cpu.eax != 0 {
                return list_checked(cpu, mem);
            }
            cpu.eax = mem.u32(0x54_dc6c)?;
            pushes(cpu, mem, &[cpu.ebx, cpu.esi])?;
            cpu.esi = logic(cpu, 0);
            cpu.eax = dec(cpu, cpu.eax);
            let mut named = cpu.eax == 0;
            if !named {
                cpu.eax = dec(cpu, cpu.eax);
                named = cpu.eax == 0;
            }
            if named {
                cpu.esi = 0x54_dc70;
            }
            cpu.eax = local(cpu, -0x4b8);
            push(cpu, mem, cpu.eax)?;
            cpu.ebx = local(cpu, -8);
            mem.set_u32(local(cpu, -8), 0x64)?;
            mem.call(cpu, 0xac1b0, 0x149699)
        }
        0x149699 => {
            cpu.ebx = mem.u32(TASK)?;
            pushes(cpu, mem, &[0x54_e38e, cpu.esi])?;
            mem.call(cpu, 0xac250, 0x1496aa)
        }
        0x1496aa => {
            cpu.edi = mem.u32(TASK)?;
            cpu.esi = pop(cpu, mem)?;
            cpu.ebx = pop(cpu, mem)?;
            list_checked(cpu, mem)
        }
        _ => {
            mem.u32(TASK)?;
            mem.set_u32(TASK, logic(cpu, u32::MAX))?;
            polled(cpu, mem)
        }
    }
}

fn list_checked(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let done = mem.u8(local(cpu, -1))?;
    cmp8(cpu, done.into(), 0);
    if done == 0 {
        polled(cpu, mem)
    } else {
        mem.call(cpu, 0x6b640, 0x1496bd)
    }
}

// Menus and strings.

/// The high bytes of the string ids `0x1496f6` pairs with button keys 1 to
/// 22, which run from `0x6ce`.
const BUTTON_KEYS: [u8; 22] = [
    0x0f, 0x11, 0x10, 0x13, 0x11, 0x0e, 0x18, 0x09, 0x08, 0x1a, 0x18, 0x08, 0x08, 0x23, 0x25, 0x24,
    0x1c, 0x23, 0x1c, 0x1c, 0x18, 0x04,
];

fn button_key_string(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x1496f6 => {
            push(cpu, mem, cpu.ebp)?;
            cpu.ebp = cpu.esp.wrapping_sub(0x74);
            reserve(cpu, 0xb8);
            mem.call(cpu, 0x148350, 0x149706)
        }
        0x149706 => {
            for offset in [-0x44, -0x40] {
                let at = local(cpu, offset);
                mem.u32(at)?;
                mem.set_u32(at, logic(cpu, 0))?;
            }
            logic(cpu, cpu.esi);
            for (i, &high) in (0..).zip(&BUTTON_KEYS) {
                let id = u32::from(high) << 24 | (0x6ce + i as u32);
                mem.set_u32(local(cpu, 8 * i - 0x3c), i as u32 + 1)?;
                mem.set_u32(local(cpu, 8 * i - 0x38), id)?;
            }
            if (cpu.esi as i32) >= 0 {
                cmp(cpu, cpu.esi, 0x17);
                if (cpu.esi as i32) < 0x17 && logic(cpu, cpu.eax) != 0 {
                    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x144))?;
                    cmp(cpu, cpu.eax, u32::MAX);
                    if cpu.eax != u32::MAX {
                        push(cpu, mem, cpu.edi)?;
                        let out = mem.u32(local(cpu, 0x7c))?;
                        push(cpu, mem, out)?;
                        let slot = local(cpu, -0x40).wrapping_add(cpu.esi.wrapping_mul(8));
                        cpu.edi = mem.u32(slot)?;
                        return mem.call(cpu, 0x1a0180, 0x149867);
                    }
                }
            }
            button_done(cpu, mem)
        }
        _ => {
            cpu.edi = pop(cpu, mem)?;
            button_done(cpu, mem)
        }
    }
}

fn button_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ebp = add(cpu, cpu.ebp, 0x74);
    leave(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn join_friend(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    const PENDING: u32 = 0x54_d5a4;
    match pc {
        0x14a08f => {
            cpu.eax = mem.u32(PENDING)?;
            let pending = logic(cpu, cpu.eax) != 0;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = cpu.eax;
            if pending {
                mem.call(cpu, 0x6c7e0, 0x14a0a0)
            } else {
                joined(cpu, mem)
            }
        }
        0x14a0a0 => {
            if zero8(cpu, cpu.eax) {
                return forget_join(cpu, mem);
            }
            push(cpu, mem, 0)?;
            mem.call(cpu, 0x18fa4d, 0x14a0ab)
        }
        0x14a0ab => {
            cmp(cpu, cpu.eax, u32::MAX);
            if cpu.eax == u32::MAX {
                return forget_join(cpu, mem);
            }
            cmp(cpu, cpu.esi, 1);
            if cpu.esi == 1 {
                push(cpu, mem, cpu.eax)?;
                return mem.call(cpu, 0x238ea7, 0x14a0bb);
            }
            cmp(cpu, cpu.esi, 3);
            let kind = if cpu.esi == 3 { 2 } else { 3 };
            pushes(cpu, mem, &[kind, cpu.eax])?;
            mem.call(cpu, 0x238eb5, 0x14a0ce)
        }
        _ => forget_join(cpu, mem),
    }
}

fn forget_join(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    mem.u32(0x54_d5a4)?;
    mem.set_u32(0x54_d5a4, logic(cpu, 0))?;
    joined(cpu, mem)
}

fn joined(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn y_menu_allowed(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let refuse = |cpu: &mut CpuAbi, mem: &mut Guest| {
        logic(cpu, 0);
        cpu.eax = set_low(cpu.eax, 0);
        mem.ret(cpu, 0)
    };
    match pc {
        0x14a0d7 => mem.call(cpu, 0x6c7e0, 0x14a0dc),
        0x14a0dc => {
            if zero8(cpu, cpu.eax) {
                return refuse(cpu, mem);
            }
            cpu.eax = cpu.esi;
            cpu.eax = imul(cpu, cpu.eax, 0xc70);
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x54_e8e0))?;
            cpu.eax = shr(cpu, cpu.eax, 5);
            if zero8(cpu, cpu.eax & 1) {
                return refuse(cpu, mem);
            }
            cpu.eax = cpu.esi;
            mem.call(cpu, 0x1900a5, 0x14a0fc)
        }
        0x14a13e => {
            if zero8(cpu, cpu.eax) {
                return refuse(cpu, mem);
            }
            push(cpu, mem, cpu.esi)?;
            mem.call(cpu, 0x148e6d, 0x14a148)
        }
        0x14a148 => {
            if zero8(cpu, cpu.eax) {
                return refuse(cpu, mem);
            }
            cpu.eax = set_low(cpu.eax, 1);
            mem.ret(cpu, 0)
        }
        _ => {
            if !zero8(cpu, cpu.eax) {
                return refuse(cpu, mem);
            }
            match pc {
                0x14a0fc => ask_kind(cpu, mem, 4, 0x14a107),
                0x14a107 => ask_kind(cpu, mem, 2, 0x14a112),
                0x14a112 => ask_kind(cpu, mem, 0, 0x14a11d),
                0x14a11d => ask_kind(cpu, mem, 1, 0x14a128),
                0x14a128 => ask_kind(cpu, mem, 3, 0x14a133),
                _ => ask_kind(cpu, mem, 5, 0x14a13e),
            }
        }
    }
}

/// `mov eax, [record]; mov ecx, record; call [eax + slot]`.
fn record_call(cpu: &mut CpuAbi, mem: &mut Guest, record: u32, slot: u32, resume: u32) -> Outcome {
    cpu.eax = mem.u32(record)?;
    cpu.ecx = record;
    virtual_call(cpu, mem, cpu.eax, slot, resume)
}

fn dispose_all(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x14a152 => {
            cpu.eax = mem.u32(0x54_d5c4)?;
            pushes(cpu, mem, &[cpu.esi, cpu.edi])?;
            cpu.ecx = 0x54_d5c4;
            virtual_call(cpu, mem, cpu.eax, 0xc, 0x14a161)
        }
        0x14a161 => {
            cpu.edi = logic(cpu, 0);
            dispose_window(cpu, mem)
        }
        0x14a173 => {
            cpu.esi = cpu.edi;
            cpu.esi = imul(cpu, cpu.esi, 0x38);
            cpu.ecx = cpu.esi.wrapping_add(0x54_d76c);
            cpu.eax = mem.u32(cpu.ecx)?;
            virtual_call(cpu, mem, cpu.eax, 4, 0x14a183)
        }
        0x14a183 => {
            cpu.ecx = cpu.esi.wrapping_add(0x54_d884);
            cpu.eax = mem.u32(cpu.ecx)?;
            virtual_call(cpu, mem, cpu.eax, 4, 0x14a18e)
        }
        0x14a18e => {
            cmp(cpu, cpu.edi, 4);
            if cpu.edi == 4 {
                record_call(cpu, mem, 0x54_d99c, 0xc, 0x14a1a0)
            } else {
                dispose_next(cpu, mem)
            }
        }
        0x14a1a0 => record_call(cpu, mem, 0x54_d9e0, 0xc, 0x14a1ad),
        0x14a1ad => record_call(cpu, mem, 0x54_dba8, 0xc, 0x14a1ba),
        _ => dispose_next(cpu, mem),
    }
}

fn dispose_window(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.edi;
    cpu.eax = shl(cpu, cpu.eax, 6);
    cpu.ecx = cpu.eax.wrapping_add(0x54_d62c);
    cpu.eax = mem.u32(cpu.ecx)?;
    virtual_call(cpu, mem, cpu.eax, 4, 0x14a173)
}

fn dispose_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = inc(cpu, cpu.edi);
    cmp(cpu, cpu.edi, 5);
    if (cpu.edi as i32) < 5 {
        return dispose_window(cpu, mem);
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn dispose_overlays(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x14a1c3 => {
            cpu.eax = mem.u32(0x54_d5c4)?;
            push(cpu, mem, cpu.esi)?;
            cpu.ecx = 0x54_d5c4;
            virtual_call(cpu, mem, cpu.eax, 0xc, 0x14a1d1)
        }
        0x14a1d1 => {
            cpu.esi = logic(cpu, 0);
            dispose_overlay(cpu, mem)
        }
        0x14a1e3 => {
            cmp(cpu, cpu.esi, 4);
            if cpu.esi == 4 {
                record_call(cpu, mem, 0x54_d99c, 0xc, 0x14a1f5)
            } else {
                overlay_next(cpu, mem)
            }
        }
        0x14a1f5 => record_call(cpu, mem, 0x54_d9e0, 0xc, 0x14a202),
        0x14a202 => record_call(cpu, mem, 0x54_dba8, 0xc, 0x14a20f),
        _ => overlay_next(cpu, mem),
    }
}

fn dispose_overlay(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.esi;
    cpu.eax = imul(cpu, cpu.eax, 0x38);
    cpu.ecx = cpu.eax.wrapping_add(0x54_d76c);
    cpu.eax = mem.u32(cpu.ecx)?;
    virtual_call(cpu, mem, cpu.eax, 4, 0x14a1e3)
}

fn overlay_next(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = inc(cpu, cpu.esi);
    cmp(cpu, cpu.esi, 5);
    if (cpu.esi as i32) < 5 {
        return dispose_overlay(cpu, mem);
    }
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn render_fancy(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x14a224 => {
            push(cpu, mem, cpu.ebx)?;
            cpu.ebx = set_low(cpu.ebx, 0);
            logic(cpu, 0);
            mem.call(cpu, 0x138800, 0x14a22c)
        }
        0x14a22c => {
            if !zero8(cpu, cpu.eax) {
                cpu.eax = mem.u32(0x4e_6948)?;
                let mode = mem.u32(cpu.eax.wrapping_add(8))?;
                cmp(cpu, mode, 3);
                if mode == 3 {
                    return mem.call(cpu, 0x147f4f, 0x14a240);
                }
            }
            fancy_answer(cpu, mem)
        }
        _ => {
            cmp(cpu, cpu.eax, 6);
            let mut fancy = cpu.eax == 6;
            if !fancy {
                cmp(cpu, cpu.eax, 9);
                fancy = cpu.eax == 9;
            }
            if fancy {
                cpu.ebx = set_low(cpu.ebx, 1);
            }
            fancy_answer(cpu, mem)
        }
    }
}

fn fancy_answer(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = set_low(cpu.eax, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn unhex(hex: &str) -> Vec<u8> {
    let digit = |b: u8| (b as char).to_digit(16).unwrap_or(0) as u8;
    hex.as_bytes()
        .chunks_exact(2)
        .map(|p| digit(p[0]) << 4 | digit(p[1]))
        .collect()
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown UI interface method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate UI interface method or resume at {entry:#x}"
        );
        let tails = TAILS.iter().filter(|t| t.0 == entry).map(|t| (t.1, t.2));
        for (at, hex) in std::iter::once((entry, site.bytes)).chain(tails) {
            let body = unhex(hex);
            ensure!(
                x.bytes_at(at, body.len())? == body.as_slice(),
                "unexpected UI interface method at {at:#x}"
            );
        }
        let run = site.run;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            run(entry, cpu, &mut ctx.memory())
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                run(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
