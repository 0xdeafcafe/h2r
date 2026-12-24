//! `user_interface`'s screen, channel and string-id queries: the four
//! windows' channel records from `0x54d5c4`, the editing globals at
//! `0x54e4a0` and the emblem colour and picture id tables.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{add_flags, logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:screen_queries";
pub(crate) const NAME: &str = "UI screen query";

// This module's own entries that others call.
const CHANNEL_ACTIVE: u32 = 0x1473b6;
const GET_CHANNEL: u32 = 0x148262;
const TAG_GLOBALS: u32 = 0x1482e8;
const SHARED_GLOBALS: u32 = 0x148350;
const CAMPAIGN_MAP: u32 = 0x148d61;
const DRIVEN_BY: u32 = 0x148e6d;
const IS_ERROR_DIALOG: u32 = 0x149278;
// Callees elsewhere.
const CONTROLLER_FOR_USER: u32 = 0x18f8ce;
const RENDER_WINDOW: u32 = 0x1910b8;
const LOCATE_SCREEN: u32 = 0x148098;
const DRIVING_SCREEN: u32 = 0x22eeee;
const FIND_CAMPAIGN_MAP: u32 = 0x19c270;
const FOCUS_WIDGET: u32 = 0x23536a;
const SCREEN_DRIVEN: u32 = 0x235246;
const SCREEN_DRIVEN_BY: u32 = 0x235276;
const MUSIC_DONE: u32 = 0x235cbf;

/// The channel records and their sizes, by channel kind.
const CHANNEL_0: u32 = 0x54_d99c;
const CHANNEL_1: u32 = 0x54_d884;
const CHANNEL_2: u32 = 0x54_dba8;
const CHANNEL_3: u32 = 0x54_d76c;
const CHANNEL_4: u32 = 0x54_d9e0;
const CHANNEL_5: u32 = 0x54_d62c;
const CHANNEL_DEFAULT: u32 = 0x54_d5c4;

type Outcome = Result<TransferAbi, GuestFault>;
type Enter = fn(&mut CpuAbi, &mut Guest) -> Outcome;
type Resume = fn(u32, &mut CpuAbi, &mut Guest) -> Outcome;

struct Site {
    entry: u32,
    /// The complete retail body, in hex.
    bytes: &'static str,
    enter: Enter,
    resume: Resume,
    resumes: &'static [u32],
}

const fn leaf(entry: u32, bytes: &'static str, enter: Enter) -> Site {
    Site {
        entry,
        bytes,
        enter,
        resume: no_resume,
        resumes: &[],
    }
}

const fn caller(
    entry: u32,
    bytes: &'static str,
    enter: Enter,
    resume: Resume,
    resumes: &'static [u32],
) -> Site {
    Site {
        entry,
        bytes,
        enter,
        resume,
        resumes,
    }
}

fn no_resume(_: u32, _: &mut CpuAbi, _: &mut Guest) -> Outcome {
    unreachable!("leaf methods register no resume")
}

// In address order.
static SITES: &[Site] = &[
    leaf(
        0x1473b6,
        "83780800750983780c00750333c0c333c040c3",
        channel_active,
    ),
    caller(
        0x147d13,
        "5333db32c0391dccd554007508391dd0d554007404b0015bc35657be84d85400bf2cd6540081ff6cd754007d618bc7e86ff6ffff84c0754a8d86e8feffffe860f6ffff84c0753b8bc6e855f6ffff84c07530391da4d954007528391da8d954007520391de8d954007518391decd954007510391db0db54007508391db4db54007402b00183c74083c6383ac374975f5e5bc3",
        is_active,
        is_active_resume,
        &[0x147d47, 0x147d56, 0x147d61],
    ),
    caller(
        0x147da5,
        "5332dbe8217b040083f8ff740850e8b51000008ad88ac35bc3",
        active_for_user,
        active_for_user_resume,
        &[0x147dad, 0x147db8],
    ),
    caller(
        0x147f4f,
        "8b1560d754005683ceff85d2740ce88c6f0e0085c074038b70708bc65ec3",
        driving_screen,
        driving_screen_resume,
        &[0x147f62],
    ),
    caller(
        0x1480ed,
        "ff742404e8a2ffffff83f8ff0f95c0c20400",
        tag_exists,
        tag_exists_resume,
        &[0x1480f6],
    ),
    caller(
        0x1480ff,
        "56e893ffffff83f8ff750e3b3554ff47007406893554ff4700c3",
        locate_tag,
        locate_tag_resume,
        &[0x148105],
    ),
    leaf(
        0x148119,
        "33c03988e0db5400742483c0043d8c00000072ee33c0833c85e0db54000074074083f82372f0c3890c85e0db5400c3",
        dispose_screen,
    ),
    caller(
        0x148222,
        "e83b0000008b400885c0740e8b40703b442404750533c040eb0233c0c20400",
        screen_active,
        screen_active_resume,
        &[0x148227],
    ),
    leaf(
        0x148262,
        "83e900744e497442497430497424497412497406b8c4d55400c3c1e006052cd65400c383e804f7d81bc0f7d025e0d95400c36bc038056cd75400c383e804f7d81bc0f7d025a8db5400c36bc0380584d85400c383e804f7d81bc0f7d0259cd95400c3",
        get_channel,
    ),
    leaf(
        0x1482e8,
        "8b1550034e0033c03bd0745b8b0d4c034e003bc8745139811001000074088b8914010000eb0233c93bc8743b0fbf52102bd074164a740b4a752d8b8984000000eb0e8b8994000000eb068b898c00000083f9ff7412a1443b4e0081e1ffff0000c1e1048b440108c3",
        tag_globals,
    ),
    caller(
        0x148350,
        "5633f6e890ffffff85c0741a8b400483f8ff74128b0d443b4e0025ffff0000c1e0048b7408088bc65ec3",
        shared_globals,
        shared_globals_resume,
        &[0x148358],
    ),
    leaf(
        0x14887e,
        "578bf885ff740c566a1e59be6cdc5400f3a55e5fc3",
        target_player,
    ),
    leaf(
        0x148956,
        "8b114ab8e1e54300740a4a74074a75078d4104c38d4110c3",
        target_gamertag,
    ),
    leaf(
        0x14896e,
        "5657b9a8010000beecdc54008bf8f3a566a58b7c240c6a2459be8ee35400f3a566a55f5ec20400",
        target_clan,
    ),
    leaf(
        0x148995,
        "56578bf085f66a1c597409bf2ce45400f3a5eb0933c0bf2ce45400f3ab5f5ec3",
        driving_menu_player,
    ),
    leaf(
        0x148a8d,
        "830d9ce45400ff576a4c5933c0bfa0e45400f3ab5fc3",
        cancel_variant_editing,
    ),
    leaf(
        0x148ada,
        "56576a78a3d0e554008b442410598bf2bfd8e55400a3d4e55400f3a55f5ec20400",
        begin_profile_editing,
    ),
    leaf(
        0x148c21,
        "576a785933c0bfd8e55400f3ab830dd0e55400ff830dd4e55400ff5fc3",
        cancel_profile_editing,
    ),
    leaf(
        0x148d30,
        "83c8ff803db8e75400000f4505bce75400c3",
        playlist_hopper,
    ),
    leaf(
        0x148d42,
        "85c07d088325c8e7540000c36a03593bc1890dc8e754007f05a3c8e75400c3",
        campaign_difficulty,
    ),
    caller(
        0x148d61,
        "ff35c4e75400ff35c0e75400e8fe340500c3",
        campaign_map,
        campaign_map_resume,
        &[0x148d72],
    ),
    caller(
        0x148d73,
        "5633f6e8e6ffffff85c08d4808740b85c9740780390074028bf18bc65ec3",
        campaign_path,
        campaign_path_resume,
        &[0x148d7b],
    ),
    leaf(
        0x148d91,
        "83e9007454497447497434497427497414497407b8c4d55400eb4cc1e006052cd65400eb4283e804f7d81bc0f7d025e0d95400eb326bc038056cd75400eb2883e804f7d81bc0f7d025a8db5400eb186bc0380584d85400eb0e83e804f7d81bc0f7d0259cd954008b4034c3",
        focused_widget,
    ),
    caller(
        0x148dfc,
        "83e9007454497447497434497427497414497407b8c4d55400eb4cc1e006052cd65400eb4283e804f7d81bc0f7d025e0d95400eb326bc038056cd75400eb2883e804f7d81bc0f7d025a8db5400eb186bc0380584d85400eb0e83e804f7d81bc0f7d0259cd95400568bf0e8ffc40e005ec3",
        set_focused_widget,
        set_focused_widget_resume,
        &[0x148e6b],
    ),
    caller(
        0x148e6d,
        "8b4424045355565732dbe83c8204008be883fdff75036a045d83fd047512be9cd95400e8b1c30e0084c00f85830000008bfd6bff388db784d85400e899c30e0084c0754983fd04750ebea8db5400e886c30e0084c075558db76cd75400e877c30e0084c0752783fd04750ebee0d95400e864c30e0084c0753a8bc5c1e0068db02cd65400e850c30e0084c0740dff7424148bcee871c30e008ad883fd04742184db6a045d0f846fffffffeb14b9a8db5400eb028bceff742414e84bc30e008ad85f5e5d8ac35bc20400",
        driven,
        driven_resume,
        &[
            0x148e7c, 0x148e95, 0x148ead, 0x148ec0, 0x148ecf, 0x148ee2, 0x148ef6, 0x148f05,
            0x148f2b,
        ],
    ),
    leaf(
        0x1490ec,
        "33d22bca746f49745f49744749743a49742249741583f80475733915ccd5540075683915d0d55400eb5ec1e006052cd65400eb3c83f80475543915e8d9540075493915ecd95400eb3f6bc038056cd75400eb1d83f80475353915b0db5400752a3915b4db5400eb206bc0380584d85400e955e2ffff83f80475133915a4d9540075083915a8d954007403b001c332c0c3",
        active_on_channel,
    ),
    leaf(
        0x149278,
        "32c085c974178b497083f9077c0f83f9087e0881f9f00000007502b001c3",
        is_error_dialog,
    ),
    caller(
        0x149296,
        "535632db33f68b4c240c8bc6e8bbefffff8bd085d274188b4a08e8c3ffffff84c075148b4a0ce8b7ffffff84c075084683fe057cd1eb02b3015e8ac35bc20400",
        any_error_dialog,
        any_error_dialog_resume,
        &[0x1492a7, 0x1492b5, 0x1492c1],
    ),
    caller(
        0x1492d6,
        "5332dbe884efffff85c074328b5008568b700c8bcae888ffffff84c0740a39ba100600007502fec38bcee873ffffff84c0740a39be100600007502b3015e8ac35bc3",
        error_dialog,
        error_dialog_resume,
        &[0x1492de, 0x1492f0, 0x149305],
    ),
    leaf(
        0x14986f,
        "558bec83ec488a4d0883c8ff3ac8c745b80a030001c745bc0b030001c745c00c030001c745c40d030001c745c80e030001c745cc0f030001c745d010030001c745d411030001c745d812030001c745dc13030001c745e014030002c745e415030002c745e816030002c745ec17030002c745f018030002c745f419030002c745f81a030002c745fc1b030002740e7c0c80f9127d070fbec18b4485b8c9c20400",
        color_string,
    ),
    leaf(
        0x14990f,
        "558bec81ec000100006a3f5a83c8ff385508c78500ffffff0a030001c78504ffffff0b030001c78508ffffff0c030001c7850cffffff0d030001c78510ffffff0e030001c78514ffffff0f030001c78518ffffff10030001c7851cffffff11030001c78520ffffff12030001c78524ffffff13030001c78528ffffff14030002c7852cffffff15030002c78530ffffff16030002c78534ffffff17030002c78538ffffff18030002c7853cffffff19030002c78540ffffff1a030002c78544ffffff1b030002c78548ffffff1c030002c7854cffffff1d030002c78550ffffff1e030002c78554ffffff1f030002c78558ffffff20030002c7855cffffff21030002c78560ffffff22030002c78564ffffff23030002c78568ffffff24030002c7856cffffff25030002c78570ffffff26030002c78574ffffff27030002c78578ffffff28030002c7857cffffff29030002c745802a030002c745842b030002c745882c030002c7458c2d030002c745902e030002c745942f030002c7459830030002c7459c31030002c745a032030002c745a433030002c745a834030002c745ac35030002c745b036030002c745b437030002c745b838030002c745bc39030002c745c03a030002c745c43b030002c745c83c030002c745cc3d030002c745d03e030002c745d43f030002c745d840030002c745dc41030002c745e042030002c745e443030002c745e844030002c745ec45030002c745f046030002c745f447030002c745f848030002c745fc4903000277040fb655080fb64d083bd175078b848d00ffffffc9c20400",
        emblem_string,
    ),
    leaf(
        0x149b5a,
        "558bec81ec000100006a3f5a83c8ff385508c78500ffffff6f03000bc78504ffffff7003000bc78508ffffff7103000bc7850cffffff7203000bc78510ffffff7303000bc78514ffffff7403000bc78518ffffff7503000bc7851cffffff7603000bc78520ffffff7703000bc78524ffffff7803000bc78528ffffff7903000cc7852cffffff7a03000cc78530ffffff7b03000cc78534ffffff7c03000cc78538ffffff7d03000cc7853cffffff7e03000cc78540ffffff7f03000cc78544ffffff8003000cc78548ffffff8103000cc7854cffffff8203000cc78550ffffff8303000cc78554ffffff8403000cc78558ffffff8503000cc7855cffffff8603000cc78560ffffff8703000cc78564ffffff8803000cc78568ffffff8903000cc7856cffffff8a03000cc78570ffffff8b03000cc78574ffffff8c03000cc78578ffffff8d03000cc7857cffffff8e03000cc745808f03000cc745849003000cc745889103000cc7458c9203000cc745909303000cc745949403000cc745989503000cc7459c9603000cc745a09703000cc745a49803000cc745a89903000cc745ac9a03000cc745b09b03000cc745b49c03000cc745b89d03000cc745bc9e03000cc745c09f03000cc745c4a003000cc745c8a103000cc745cca203000cc745d0a303000cc745d4a403000cc745d8a503000cc745dca603000cc745e0a703000cc745e4a803000cc745e8a903000cc745ecaa03000cc745f0ab03000cc745f4ac03000cc745f8ad03000cc745fcae03000c77040fb655080fb64d083bd175078b848d00ffffffc9c20400",
        foreground_string,
    ),
    leaf(
        0x149da5,
        "558bec81ec800000006a3f5a83c8ff385508c74580af03000bc74584b003000bc74588b103000bc7458cb203000bc74590b303000bc74594b403000bc74598b503000bc7459cb603000bc745a0b703000bc745a4b803000bc745a8b903000cc745acba03000cc745b0bb03000cc745b4bc03000cc745b8bd03000cc745bcbe03000cc745c0bf03000cc745c4c003000cc745c8c103000cc745ccc203000cc745d0c303000cc745d4c403000cc745d8c503000cc745dcc603000cc745e0c703000cc745e4c803000cc745e8c903000cc745ecca03000cc745f0cb03000cc745f4cc03000cc745f8cd03000cc745fcce03000c77040fb655080fb64d083bd175048b448d80c9c20400",
        background_string,
    ),
    caller(
        0x149ead,
        "5383cbffe89ae4ffff85c074358b90580100005633f685d27e278b805c0100000fbf083bcf7f0e0fbf48023bcf7c068bcf3bcf740a4683c0043bf27ce3eb028bde5e8bc35bc3",
        rank_index,
        rank_index_resume,
        &[0x149eb6],
    ),
    caller(
        0x14a217,
        "56bee0e75400e89dba0e005ec3",
        music_done,
        music_done_resume,
        &[0x14a222],
    ),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

/// The callees outside this module that the lift must keep.
pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [
        CONTROLLER_FOR_USER,
        RENDER_WINDOW,
        LOCATE_SCREEN,
        DRIVING_SCREEN,
        FIND_CAMPAIGN_MAP,
        FOCUS_WIDGET,
        SCREEN_DRIVEN,
        SCREEN_DRIVEN_BY,
        MUSIC_DONE,
    ]
    .into_iter()
}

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
fn step_flags(cpu: &mut CpuAbi, a: u32, result: u32, sign: u32, overflow: bool) {
    let flags = result_flags(result, sign) | ((a ^ 1 ^ result) & AF) | u32::from(overflow) * OF;
    set_flags(cpu, STATUS & !CF, flags, STATUS & !CF);
}

fn inc(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_add(1);
    step_flags(cpu, a, result, 1 << 31, a == 0x7fff_ffff);
    result
}

fn inc8(cpu: &mut CpuAbi, a: u8) -> u8 {
    let result = a.wrapping_add(1);
    step_flags(cpu, a.into(), result.into(), 1 << 7, a == 0x7f);
    result
}

fn dec(cpu: &mut CpuAbi, a: u32) -> u32 {
    let result = a.wrapping_sub(1);
    step_flags(cpu, a, result, 1 << 31, a == 0x8000_0000);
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

/// `shl r, count` by 2 to 31: OF and AF are undefined, and zero.
fn shl(cpu: &mut CpuAbi, a: u32, count: u32) -> u32 {
    let result = a << count;
    let carry = (a >> (32 - count)) & 1;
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

fn set_al(cpu: &mut CpuAbi, value: u8) {
    cpu.eax = (cpu.eax & !0xff) | u32::from(value);
}

/// `xor al, al`.
fn clear_al(cpu: &mut CpuAbi) {
    logic_flags(cpu, 0);
    set_al(cpu, 0);
}

fn set_bl(cpu: &mut CpuAbi, value: u8) {
    cpu.ebx = (cpu.ebx & !0xff) | u32::from(value);
}

/// `test al, al`: whether AL is zero, with the sign from bit 7.
fn al_zero(cpu: &mut CpuAbi) -> bool {
    logic_flags(cpu, cpu.eax as u8 as i8 as u32);
    cpu.eax as u8 == 0
}

/// The string step the direction flag gives.
fn string_step(cpu: &CpuAbi, size: u32) -> u32 {
    if cpu.eflags & (1 << 10) != 0 {
        size.wrapping_neg()
    } else {
        size
    }
}

/// Element-wise, so a fault leaves the same progress.
fn rep_movsd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = string_step(cpu, 4);
    while cpu.ecx != 0 {
        let value = mem.u32(cpu.esi)?;
        mem.set_u32(cpu.edi, value)?;
        cpu.esi = cpu.esi.wrapping_add(step);
        cpu.edi = cpu.edi.wrapping_add(step);
        cpu.ecx -= 1;
    }
    Ok(())
}

fn movsw(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = string_step(cpu, 2);
    let value: [u8; 2] = mem.read(cpu.esi)?;
    mem.write(cpu.edi, value)?;
    cpu.esi = cpu.esi.wrapping_add(step);
    cpu.edi = cpu.edi.wrapping_add(step);
    Ok(())
}

fn stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    let step = string_step(cpu, 4);
    mem.set_u32(cpu.edi, cpu.eax)?;
    cpu.edi = cpu.edi.wrapping_add(step);
    Ok(())
}

fn rep_stosd(cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
    while cpu.ecx != 0 {
        stosd(cpu, mem)?;
        cpu.ecx -= 1;
    }
    Ok(())
}

// Channels.

fn channel_active(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut active = false;
    for offset in [8, 0xc] {
        let screen = mem.u32(cpu.eax.wrapping_add(offset))?;
        cmp(cpu, screen, 0);
        if screen != 0 {
            active = true;
            break;
        }
    }
    cpu.eax = logic(cpu, 0);
    if active {
        cpu.eax = inc(cpu, cpu.eax);
    }
    mem.ret(cpu, 0)
}

/// The dispatch `0x148262`, `0x148d91` and `0x148dfc` share: the channel
/// record of kind ECX and window EAX, in EAX.
fn channel_record(cpu: &mut CpuAbi) {
    sub_flags(cpu, cpu.ecx, 0, 32);
    let mut kind = 0;
    while cpu.ecx != 0 && kind < 5 {
        cpu.ecx = dec(cpu, cpu.ecx);
        kind += 1;
    }
    if cpu.ecx != 0 {
        cpu.eax = CHANNEL_DEFAULT;
        return;
    }
    match kind {
        // `sub eax, 4; neg; sbb; not; and`: the record in window 4 only.
        0 | 2 | 4 => {
            let base = [CHANNEL_0, CHANNEL_2, CHANNEL_4][kind / 2];
            cpu.eax = logic(cpu, if cpu.eax == 4 { base } else { 0 });
        }
        1 | 3 => {
            let base = if kind == 1 { CHANNEL_1 } else { CHANNEL_3 };
            let offset = imul(cpu, cpu.eax, 0x38);
            cpu.eax = add(cpu, offset, base);
        }
        _ => {
            let offset = shl(cpu, cpu.eax, 6);
            cpu.eax = add(cpu, offset, CHANNEL_5);
        }
    }
}

fn get_channel(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    channel_record(cpu);
    mem.ret(cpu, 0)
}

fn focused_widget(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    channel_record(cpu);
    cpu.eax = mem.u32(cpu.eax.wrapping_add(0x34))?;
    mem.ret(cpu, 0)
}

fn set_focused_widget(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    channel_record(cpu);
    push(cpu, mem, cpu.esi)?;
    cpu.esi = cpu.eax;
    mem.call(cpu, FOCUS_WIDGET, 0x148e6b)
}

fn set_focused_widget_resume(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn active_on_channel(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edx = logic(cpu, 0);
    sub_flags(cpu, cpu.ecx, cpu.edx, 32);
    let mut kind = 0;
    while cpu.ecx != 0 && kind < 5 {
        cpu.ecx = dec(cpu, cpu.ecx);
        kind += 1;
    }
    let record = if cpu.ecx != 0 {
        CHANNEL_DEFAULT
    } else {
        match kind {
            0 => CHANNEL_0,
            2 => CHANNEL_2,
            4 => CHANNEL_4,
            _ => {
                let (offset, base) = if kind == 5 {
                    (shl(cpu, cpu.eax, 6), CHANNEL_5)
                } else {
                    let base = if kind == 1 { CHANNEL_1 } else { CHANNEL_3 };
                    (imul(cpu, cpu.eax, 0x38), base)
                };
                cpu.eax = add(cpu, offset, base);
                return Ok(TransferAbi::jump(CHANNEL_ACTIVE));
            }
        }
    };
    cmp(cpu, cpu.eax, 4);
    let mut active = false;
    if cpu.eax == 4 {
        for offset in [8, 0xc] {
            let screen = mem.u32(record + offset)?;
            cmp(cpu, screen, cpu.edx);
            if screen != cpu.edx {
                active = true;
                break;
            }
        }
    }
    if active {
        set_al(cpu, 1);
    } else {
        clear_al(cpu);
    }
    mem.ret(cpu, 0)
}

fn is_active(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = logic(cpu, 0);
    clear_al(cpu);
    for at in [CHANNEL_DEFAULT + 8, CHANNEL_DEFAULT + 0xc] {
        let screen = mem.u32(at)?;
        cmp(cpu, screen, cpu.ebx);
        if screen != cpu.ebx {
            set_al(cpu, 1);
            cpu.ebx = pop(cpu, mem)?;
            return mem.ret(cpu, 0);
        }
    }
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.esi = CHANNEL_1;
    cpu.edi = CHANNEL_5;
    is_active_window(cpu, mem)
}

/// The head of `0x147d13`'s loop over the windows.
fn is_active_window(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cmp(cpu, cpu.edi, CHANNEL_3);
    if (cpu.edi as i32) >= CHANNEL_3 as i32 {
        return is_active_leave(cpu, mem);
    }
    cpu.eax = cpu.edi;
    mem.call(cpu, CHANNEL_ACTIVE, 0x147d47)
}

fn is_active_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn is_active_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let mut active = !al_zero(cpu);
    if !active {
        if pc == 0x147d47 {
            cpu.eax = cpu.esi.wrapping_sub(0x118);
            return mem.call(cpu, CHANNEL_ACTIVE, 0x147d56);
        }
        if pc == 0x147d56 {
            cpu.eax = cpu.esi;
            return mem.call(cpu, CHANNEL_ACTIVE, 0x147d61);
        }
        for record in [CHANNEL_0, CHANNEL_4, CHANNEL_2] {
            for offset in [8, 0xc] {
                let screen = mem.u32(record + offset)?;
                cmp(cpu, screen, cpu.ebx);
                active = screen != cpu.ebx;
                if active {
                    break;
                }
            }
            if active {
                break;
            }
        }
    }
    if active {
        set_al(cpu, 1);
    }
    cpu.edi = add(cpu, cpu.edi, 0x40);
    cpu.esi = add(cpu, cpu.esi, 0x38);
    sub_flags(cpu, cpu.eax & 0xff, cpu.ebx & 0xff, 8);
    if cpu.eax as u8 == cpu.ebx as u8 {
        return is_active_window(cpu, mem);
    }
    is_active_leave(cpu, mem)
}

fn active_for_user(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.ebx)?;
    logic_flags(cpu, 0);
    set_bl(cpu, 0);
    mem.call(cpu, CONTROLLER_FOR_USER, 0x147dad)
}

fn active_for_user_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x147dad {
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax != u32::MAX {
            push(cpu, mem, cpu.eax)?;
            return mem.call(cpu, DRIVEN_BY, 0x147db8);
        }
    } else {
        set_bl(cpu, cpu.eax as u8);
    }
    set_al(cpu, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn driven(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.esp.wrapping_add(4))?;
    for value in [cpu.ebx, cpu.ebp, cpu.esi, cpu.edi] {
        push(cpu, mem, value)?;
    }
    logic_flags(cpu, 0);
    set_bl(cpu, 0);
    mem.call(cpu, RENDER_WINDOW, 0x148e7c)
}

/// `cmp ebp, 4`, window 4's own channel first.
fn driven_window(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cmp(cpu, cpu.ebp, 4);
    if cpu.ebp == 4 {
        cpu.esi = CHANNEL_0;
        return mem.call(cpu, SCREEN_DRIVEN, 0x148e95);
    }
    driven_first(cpu, mem)
}

fn driven_first(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = cpu.ebp;
    cpu.edi = imul(cpu, cpu.edi, 0x38);
    cpu.esi = cpu.edi.wrapping_add(CHANNEL_1);
    mem.call(cpu, SCREEN_DRIVEN, 0x148ead)
}

fn driven_third(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = cpu.edi.wrapping_add(CHANNEL_3);
    mem.call(cpu, SCREEN_DRIVEN, 0x148ecf)
}

fn driven_last(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.ebp;
    cpu.eax = shl(cpu, cpu.eax, 6);
    cpu.esi = cpu.eax.wrapping_add(CHANNEL_5);
    mem.call(cpu, SCREEN_DRIVEN, 0x148ef6)
}

/// `push [esp+0x14]; call 0x235276` on the screen in ECX.
fn driven_by(cpu: &mut CpuAbi, mem: &mut Guest, resume: u32) -> Outcome {
    let controller = mem.u32(cpu.esp.wrapping_add(0x14))?;
    push(cpu, mem, controller)?;
    mem.call(cpu, SCREEN_DRIVEN_BY, resume)
}

/// Retry window 4 unless this one answered.
fn driven_again(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cmp(cpu, cpu.ebp, 4);
    if cpu.ebp != 4 {
        let found = logic(cpu, cpu.ebx as u8 as i8 as u32) != 0;
        push(cpu, mem, 4)?;
        cpu.ebp = pop(cpu, mem)?;
        if !found {
            return driven_window(cpu, mem);
        }
    }
    driven_leave(cpu, mem)
}

fn driven_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    cpu.ebp = pop(cpu, mem)?;
    set_al(cpu, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn driven_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x148e7c => {
            cpu.ebp = cpu.eax;
            cmp(cpu, cpu.ebp, u32::MAX);
            if cpu.ebp == u32::MAX {
                push(cpu, mem, 4)?;
                cpu.ebp = pop(cpu, mem)?;
            }
            driven_window(cpu, mem)
        }
        0x148f05 => {
            set_bl(cpu, cpu.eax as u8);
            driven_again(cpu, mem)
        }
        0x148f2b => {
            set_bl(cpu, cpu.eax as u8);
            driven_leave(cpu, mem)
        }
        _ => {
            let hit = !al_zero(cpu);
            match pc {
                0x148e95 | 0x148ee2 if hit => {
                    cpu.ecx = cpu.esi;
                    driven_by(cpu, mem, 0x148f2b)
                }
                0x148ec0 if hit => {
                    cpu.ecx = CHANNEL_2;
                    driven_by(cpu, mem, 0x148f2b)
                }
                0x148ead | 0x148ecf | 0x148ef6 if hit => {
                    cpu.ecx = cpu.esi;
                    driven_by(cpu, mem, 0x148f05)
                }
                0x148e95 => driven_first(cpu, mem),
                0x148ead => {
                    cmp(cpu, cpu.ebp, 4);
                    if cpu.ebp == 4 {
                        cpu.esi = CHANNEL_2;
                        return mem.call(cpu, SCREEN_DRIVEN, 0x148ec0);
                    }
                    driven_third(cpu, mem)
                }
                0x148ec0 => driven_third(cpu, mem),
                0x148ecf => {
                    cmp(cpu, cpu.ebp, 4);
                    if cpu.ebp == 4 {
                        cpu.esi = CHANNEL_4;
                        return mem.call(cpu, SCREEN_DRIVEN, 0x148ee2);
                    }
                    driven_last(cpu, mem)
                }
                0x148ee2 => driven_last(cpu, mem),
                _ => driven_again(cpu, mem),
            }
        }
    }
}

fn is_error_dialog(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    clear_al(cpu);
    if logic(cpu, cpu.ecx) != 0 {
        cpu.ecx = mem.u32(cpu.ecx.wrapping_add(0x70))?;
        cmp(cpu, cpu.ecx, 7);
        if cpu.ecx as i32 >= 7 {
            cmp(cpu, cpu.ecx, 8);
            let mut dialog = cpu.ecx as i32 <= 8;
            if !dialog {
                cmp(cpu, cpu.ecx, 0xf0);
                dialog = cpu.ecx == 0xf0;
            }
            if dialog {
                set_al(cpu, 1);
            }
        }
    }
    mem.ret(cpu, 0)
}

fn any_error_dialog(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.ebx)?;
    push(cpu, mem, cpu.esi)?;
    logic_flags(cpu, 0);
    set_bl(cpu, 0);
    cpu.esi = logic(cpu, 0);
    any_error_window(cpu, mem)
}

fn any_error_window(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.ecx = mem.u32(cpu.esp.wrapping_add(0xc))?;
    cpu.eax = cpu.esi;
    mem.call(cpu, GET_CHANNEL, 0x1492a7)
}

fn any_error_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    set_al(cpu, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn any_error_dialog_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if pc == 0x1492a7 {
        cpu.edx = cpu.eax;
        if logic(cpu, cpu.edx) != 0 {
            cpu.ecx = mem.u32(cpu.edx.wrapping_add(8))?;
            return mem.call(cpu, IS_ERROR_DIALOG, 0x1492b5);
        }
    } else if !al_zero(cpu) {
        set_bl(cpu, 1);
        return any_error_leave(cpu, mem);
    } else if pc == 0x1492b5 {
        cpu.ecx = mem.u32(cpu.edx.wrapping_add(0xc))?;
        return mem.call(cpu, IS_ERROR_DIALOG, 0x1492c1);
    }
    cpu.esi = inc(cpu, cpu.esi);
    cmp(cpu, cpu.esi, 5);
    if (cpu.esi as i32) < 5 {
        return any_error_window(cpu, mem);
    }
    any_error_leave(cpu, mem)
}

fn error_dialog(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.ebx)?;
    logic_flags(cpu, 0);
    set_bl(cpu, 0);
    mem.call(cpu, GET_CHANNEL, 0x1492de)
}

fn error_dialog_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    set_al(cpu, cpu.ebx as u8);
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// Whether the dialog AL reported belongs to user EDI.
fn owned_dialog(cpu: &mut CpuAbi, mem: &Guest, screen: u32) -> Result<bool, GuestFault> {
    if al_zero(cpu) {
        return Ok(false);
    }
    let user = mem.u32(screen.wrapping_add(0x610))?;
    cmp(cpu, user, cpu.edi);
    Ok(user == cpu.edi)
}

fn error_dialog_resume(pc: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    match pc {
        0x1492de => {
            if logic(cpu, cpu.eax) == 0 {
                return error_dialog_leave(cpu, mem);
            }
            cpu.edx = mem.u32(cpu.eax.wrapping_add(8))?;
            push(cpu, mem, cpu.esi)?;
            cpu.esi = mem.u32(cpu.eax.wrapping_add(0xc))?;
            cpu.ecx = cpu.edx;
            mem.call(cpu, IS_ERROR_DIALOG, 0x1492f0)
        }
        0x1492f0 => {
            if owned_dialog(cpu, mem, cpu.edx)? {
                let count = inc8(cpu, cpu.ebx as u8);
                set_bl(cpu, count);
            }
            cpu.ecx = cpu.esi;
            mem.call(cpu, IS_ERROR_DIALOG, 0x149305)
        }
        _ => {
            if owned_dialog(cpu, mem, cpu.esi)? {
                set_bl(cpu, 1);
            }
            cpu.esi = pop(cpu, mem)?;
            error_dialog_leave(cpu, mem)
        }
    }
}

fn dispose_screen(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    const SCREENS: u32 = 0x54_dbe0;
    cpu.eax = logic(cpu, 0);
    loop {
        let screen = mem.u32(cpu.eax.wrapping_add(SCREENS))?;
        cmp(cpu, screen, cpu.ecx);
        if screen == cpu.ecx {
            return mem.ret(cpu, 0);
        }
        cpu.eax = add(cpu, cpu.eax, 4);
        cmp(cpu, cpu.eax, 0x8c);
        if cpu.eax >= 0x8c {
            break;
        }
    }
    cpu.eax = logic(cpu, 0);
    loop {
        let slot = cpu.eax.wrapping_mul(4).wrapping_add(SCREENS);
        let screen = mem.u32(slot)?;
        cmp(cpu, screen, 0);
        if screen == 0 {
            mem.set_u32(slot, cpu.ecx)?;
            break;
        }
        cpu.eax = inc(cpu, cpu.eax);
        cmp(cpu, cpu.eax, 0x23);
        if cpu.eax >= 0x23 {
            break;
        }
    }
    mem.ret(cpu, 0)
}

fn screen_active(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    mem.call(cpu, GET_CHANNEL, 0x148227)
}

fn screen_active_resume(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = mem.u32(cpu.eax.wrapping_add(8))?;
    let mut matches = false;
    if logic(cpu, cpu.eax) != 0 {
        cpu.eax = mem.u32(cpu.eax.wrapping_add(0x70))?;
        let wanted = mem.u32(cpu.esp.wrapping_add(4))?;
        cmp(cpu, cpu.eax, wanted);
        matches = cpu.eax == wanted;
    }
    cpu.eax = logic(cpu, 0);
    if matches {
        cpu.eax = inc(cpu, cpu.eax);
    }
    mem.ret(cpu, 4)
}

// Tag globals.

fn tag_globals(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edx = mem.u32(0x4e_0350)?;
    cpu.eax = logic(cpu, 0);
    cmp(cpu, cpu.edx, cpu.eax);
    if cpu.edx == cpu.eax {
        return mem.ret(cpu, 0);
    }
    cpu.ecx = mem.u32(0x4e_034c)?;
    cmp(cpu, cpu.ecx, cpu.eax);
    if cpu.ecx == cpu.eax {
        return mem.ret(cpu, 0);
    }
    let count = mem.u32(cpu.ecx.wrapping_add(0x110))?;
    cmp(cpu, count, cpu.eax);
    cpu.ecx = if count == cpu.eax {
        logic(cpu, 0)
    } else {
        mem.u32(cpu.ecx.wrapping_add(0x114))?
    };
    cmp(cpu, cpu.ecx, cpu.eax);
    if cpu.ecx == cpu.eax {
        return mem.ret(cpu, 0);
    }
    let kind: [u8; 2] = mem.read(cpu.edx.wrapping_add(0x10))?;
    cpu.edx = i16::from_le_bytes(kind) as u32;
    sub_flags(cpu, cpu.edx, cpu.eax, 32);
    let offset = if cpu.edx == 0 {
        0x8c
    } else {
        cpu.edx = dec(cpu, cpu.edx);
        if cpu.edx == 0 {
            0x94
        } else {
            cpu.edx = dec(cpu, cpu.edx);
            if cpu.edx != 0 {
                return mem.ret(cpu, 0);
            }
            0x84
        }
    };
    cpu.ecx = mem.u32(cpu.ecx.wrapping_add(offset))?;
    cmp(cpu, cpu.ecx, u32::MAX);
    if cpu.ecx != u32::MAX {
        cpu.eax = mem.u32(0x4e_3b44)?;
        cpu.ecx = logic(cpu, cpu.ecx & 0xffff);
        cpu.ecx = shl(cpu, cpu.ecx, 4);
        cpu.eax = mem.u32(cpu.ecx.wrapping_add(cpu.eax).wrapping_add(8))?;
    }
    mem.ret(cpu, 0)
}

fn shared_globals(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = logic(cpu, 0);
    mem.call(cpu, TAG_GLOBALS, 0x148358)
}

fn shared_globals_resume(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if logic(cpu, cpu.eax) != 0 {
        cpu.eax = mem.u32(cpu.eax.wrapping_add(4))?;
        cmp(cpu, cpu.eax, u32::MAX);
        if cpu.eax != u32::MAX {
            cpu.ecx = mem.u32(0x4e_3b44)?;
            cpu.eax = logic(cpu, cpu.eax & 0xffff);
            cpu.eax = shl(cpu, cpu.eax, 4);
            cpu.esi = mem.u32(cpu.eax.wrapping_add(cpu.ecx).wrapping_add(8))?;
        }
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn tag_exists(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let id = mem.u32(cpu.esp.wrapping_add(4))?;
    push(cpu, mem, id)?;
    mem.call(cpu, LOCATE_SCREEN, 0x1480f6)
}

fn tag_exists_resume(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cmp(cpu, cpu.eax, u32::MAX);
    set_al(cpu, u8::from(cpu.eax != u32::MAX));
    mem.ret(cpu, 4)
}

fn locate_tag(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    mem.call(cpu, LOCATE_SCREEN, 0x148105)
}

fn locate_tag_resume(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    const LAST_MISSING: u32 = 0x47_ff54;
    cmp(cpu, cpu.eax, u32::MAX);
    if cpu.eax == u32::MAX {
        let last = mem.u32(LAST_MISSING)?;
        cmp(cpu, cpu.esi, last);
        if cpu.esi != last {
            mem.set_u32(LAST_MISSING, cpu.esi)?;
        }
    }
    mem.ret(cpu, 0)
}

fn driving_screen(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edx = mem.u32(0x54_d760)?;
    push(cpu, mem, cpu.esi)?;
    cpu.esi = logic(cpu, u32::MAX);
    if logic(cpu, cpu.edx) != 0 {
        return mem.call(cpu, DRIVING_SCREEN, 0x147f62);
    }
    driving_screen_leave(cpu, mem)
}

fn driving_screen_leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn driving_screen_resume(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if logic(cpu, cpu.eax) != 0 {
        cpu.esi = mem.u32(cpu.eax.wrapping_add(0x70))?;
    }
    driving_screen_leave(cpu, mem)
}

// Target player, profile and variant editing, lobby choices.

fn target_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.edi)?;
    cpu.edi = cpu.eax;
    if logic(cpu, cpu.edi) != 0 {
        push(cpu, mem, cpu.esi)?;
        push(cpu, mem, 0x1e)?;
        cpu.ecx = pop(cpu, mem)?;
        cpu.esi = 0x54_dc6c;
        rep_movsd(cpu, mem)?;
        cpu.esi = pop(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn target_gamertag(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.edx = mem.u32(cpu.ecx)?;
    cpu.edx = dec(cpu, cpu.edx);
    cpu.eax = 0x43_e5e1;
    let mut offset = Some(0x10);
    if cpu.edx != 0 {
        cpu.edx = dec(cpu, cpu.edx);
        if cpu.edx != 0 {
            cpu.edx = dec(cpu, cpu.edx);
            offset = (cpu.edx == 0).then_some(4);
        }
    }
    if let Some(offset) = offset {
        cpu.eax = cpu.ecx.wrapping_add(offset);
    }
    mem.ret(cpu, 0)
}

fn target_clan(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.ecx = 0x1a8;
    cpu.esi = 0x54_dcec;
    cpu.edi = cpu.eax;
    rep_movsd(cpu, mem)?;
    movsw(cpu, mem)?;
    cpu.edi = mem.u32(cpu.esp.wrapping_add(0xc))?;
    push(cpu, mem, 0x24)?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.esi = 0x54_e38e;
    rep_movsd(cpu, mem)?;
    movsw(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn driving_menu_player(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    const PLAYER: u32 = 0x54_e42c;
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    cpu.esi = cpu.eax;
    let given = logic(cpu, cpu.esi) != 0;
    push(cpu, mem, 0x1c)?;
    cpu.ecx = pop(cpu, mem)?;
    if given {
        cpu.edi = PLAYER;
        rep_movsd(cpu, mem)?;
    } else {
        cpu.eax = logic(cpu, 0);
        cpu.edi = PLAYER;
        rep_stosd(cpu, mem)?;
    }
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

/// `or dword [at], -1`.
fn set_none(cpu: &mut CpuAbi, mem: &mut Guest, at: u32) -> Result<(), GuestFault> {
    mem.u32(at)?;
    mem.set_u32(at, u32::MAX)?;
    logic_flags(cpu, u32::MAX);
    Ok(())
}

fn cancel_variant_editing(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    set_none(cpu, mem, 0x54_e49c)?;
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, 0x4c)?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.eax = logic(cpu, 0);
    cpu.edi = 0x54_e4a0;
    rep_stosd(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn begin_profile_editing(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, 0x78)?;
    mem.set_u32(0x54_e5d0, cpu.eax)?;
    cpu.eax = mem.u32(cpu.esp.wrapping_add(0x10))?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.esi = cpu.edx;
    cpu.edi = 0x54_e5d8;
    mem.set_u32(0x54_e5d4, cpu.eax)?;
    rep_movsd(cpu, mem)?;
    cpu.edi = pop(cpu, mem)?;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 4)
}

fn cancel_profile_editing(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.edi)?;
    push(cpu, mem, 0x78)?;
    cpu.ecx = pop(cpu, mem)?;
    cpu.eax = logic(cpu, 0);
    cpu.edi = 0x54_e5d8;
    rep_stosd(cpu, mem)?;
    set_none(cpu, mem, 0x54_e5d0)?;
    set_none(cpu, mem, 0x54_e5d4)?;
    cpu.edi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn playlist_hopper(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.eax = logic(cpu, u32::MAX);
    let chosen = mem.u8(0x54_e7b8)?;
    sub_flags(cpu, chosen.into(), 0, 8);
    let hopper = mem.u32(0x54_e7bc)?;
    if chosen != 0 {
        cpu.eax = hopper;
    }
    mem.ret(cpu, 0)
}

fn campaign_difficulty(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    const DIFFICULTY: u32 = 0x54_e7c8;
    if logic(cpu, cpu.eax) >> 31 != 0 {
        mem.u32(DIFFICULTY)?;
        mem.set_u32(DIFFICULTY, 0)?;
        logic_flags(cpu, 0);
    } else {
        push(cpu, mem, 3)?;
        cpu.ecx = pop(cpu, mem)?;
        cmp(cpu, cpu.eax, cpu.ecx);
        mem.set_u32(DIFFICULTY, cpu.ecx)?;
        if cpu.eax as i32 <= 3 {
            mem.set_u32(DIFFICULTY, cpu.eax)?;
        }
    }
    mem.ret(cpu, 0)
}

fn campaign_map(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    for at in [0x54_e7c4, 0x54_e7c0] {
        let value = mem.u32(at)?;
        push(cpu, mem, value)?;
    }
    mem.call(cpu, FIND_CAMPAIGN_MAP, 0x148d72)
}

fn campaign_map_resume(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    mem.ret(cpu, 0)
}

fn campaign_path(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = logic(cpu, 0);
    mem.call(cpu, CAMPAIGN_MAP, 0x148d7b)
}

fn campaign_path_resume(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let found = logic(cpu, cpu.eax) != 0;
    cpu.ecx = cpu.eax.wrapping_add(8);
    if found && logic(cpu, cpu.ecx) != 0 {
        let first = mem.u8(cpu.ecx)?;
        sub_flags(cpu, first.into(), 0, 8);
        if first != 0 {
            cpu.esi = cpu.ecx;
        }
    }
    cpu.eax = cpu.esi;
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn music_done(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.esi)?;
    cpu.esi = 0x54_e7e0;
    mem.call(cpu, MUSIC_DONE, 0x14a222)
}

fn music_done_resume(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    cpu.esi = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn rank_index(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    push(cpu, mem, cpu.ebx)?;
    cpu.ebx = logic(cpu, u32::MAX);
    mem.call(cpu, SHARED_GLOBALS, 0x149eb6)
}

/// The index of the first skill range `[low, high]` holding EDI.
fn rank_index_resume(_: u32, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    if logic(cpu, cpu.eax) != 0 {
        cpu.edx = mem.u32(cpu.eax.wrapping_add(0x158))?;
        push(cpu, mem, cpu.esi)?;
        cpu.esi = logic(cpu, 0);
        if logic(cpu, cpu.edx) as i32 > 0 {
            cpu.eax = mem.u32(cpu.eax.wrapping_add(0x15c))?;
            loop {
                if in_range(cpu, mem)? {
                    cpu.ebx = cpu.esi;
                    break;
                }
                cpu.esi = inc(cpu, cpu.esi);
                cpu.eax = add(cpu, cpu.eax, 4);
                cmp(cpu, cpu.esi, cpu.edx);
                if cpu.esi as i32 >= cpu.edx as i32 {
                    break;
                }
            }
        }
        cpu.esi = pop(cpu, mem)?;
    }
    cpu.eax = cpu.ebx;
    cpu.ebx = pop(cpu, mem)?;
    mem.ret(cpu, 0)
}

fn in_range(cpu: &mut CpuAbi, mem: &Guest) -> Result<bool, GuestFault> {
    let bound = |mem: &Guest, at| -> Result<u32, GuestFault> {
        Ok(i16::from_le_bytes(mem.read(at)?) as u32)
    };
    cpu.ecx = bound(mem, cpu.eax)?;
    cmp(cpu, cpu.ecx, cpu.edi);
    if cpu.ecx as i32 > cpu.edi as i32 {
        return Ok(false);
    }
    cpu.ecx = bound(mem, cpu.eax.wrapping_add(2))?;
    cmp(cpu, cpu.ecx, cpu.edi);
    if (cpu.ecx as i32) < cpu.edi as i32 {
        return Ok(false);
    }
    cpu.ecx = cpu.edi;
    cmp(cpu, cpu.ecx, cpu.edi);
    Ok(true)
}

// Emblem string ids.

/// A string id table the retail code builds on its stack: `first` upwards,
/// with one more in the top byte from the eleventh entry.
struct Table {
    first: u32,
    len: u32,
}

impl Table {
    /// `push ebp; mov ebp, esp; sub esp, 4 * len`.
    fn enter(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
        push(cpu, mem, cpu.ebp)?;
        cpu.ebp = cpu.esp;
        sub_flags(cpu, cpu.esp, 4 * self.len, 32);
        cpu.esp = cpu.esp.wrapping_sub(4 * self.len);
        Ok(())
    }

    fn fill(&self, cpu: &CpuAbi, mem: &mut Guest) -> Result<(), GuestFault> {
        let base = cpu.ebp.wrapping_sub(4 * self.len);
        for i in 0..self.len {
            let set = if i >= 10 { 0x100_0000 } else { 0 };
            mem.set_u32(base.wrapping_add(4 * i), self.first + i + set)?;
        }
        Ok(())
    }

    /// `mov eax, [ebp + index*4 - 4*len]`.
    fn entry(&self, cpu: &mut CpuAbi, mem: &Guest, index: u32) -> Result<(), GuestFault> {
        let at = cpu.ebp.wrapping_add(index.wrapping_mul(4));
        cpu.eax = mem.u32(at.wrapping_sub(4 * self.len))?;
        Ok(())
    }

    fn leave(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        cpu.esp = cpu.ebp;
        cpu.ebp = pop(cpu, mem)?;
        mem.ret(cpu, 4)
    }

    /// The emblem forms: an index past 63 reads as -1.
    fn emblem(&self, cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
        self.enter(cpu, mem)?;
        push(cpu, mem, 0x3f)?;
        cpu.edx = pop(cpu, mem)?;
        cpu.eax = logic(cpu, u32::MAX);
        let arg = mem.u8(cpu.ebp.wrapping_add(8))?;
        sub_flags(cpu, arg.into(), cpu.edx & 0xff, 8);
        self.fill(cpu, mem)?;
        if u32::from(arg) <= 0x3f {
            cpu.edx = mem.u8(cpu.ebp.wrapping_add(8))?.into();
        }
        cpu.ecx = mem.u8(cpu.ebp.wrapping_add(8))?.into();
        cmp(cpu, cpu.edx, cpu.ecx);
        if cpu.edx == cpu.ecx {
            self.entry(cpu, mem, cpu.ecx)?;
        }
        Self::leave(cpu, mem)
    }
}

fn color_string(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    let table = Table {
        first: 0x100_030a,
        len: 18,
    };
    table.enter(cpu, mem)?;
    cpu.ecx = (cpu.ecx & !0xff) | u32::from(mem.u8(cpu.ebp.wrapping_add(8))?);
    cpu.eax = logic(cpu, u32::MAX);
    let color = cpu.ecx as u8 as i8;
    sub_flags(cpu, cpu.ecx & 0xff, 0xff, 8);
    table.fill(cpu, mem)?;
    if color > -1 {
        sub_flags(cpu, cpu.ecx & 0xff, 0x12, 8);
        if color < 0x12 {
            cpu.eax = color as u32;
            table.entry(cpu, mem, cpu.eax)?;
        }
    }
    Table::leave(cpu, mem)
}

fn emblem_string(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    Table {
        first: 0x100_030a,
        len: 64,
    }
    .emblem(cpu, mem)
}

fn foreground_string(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    Table {
        first: 0xb00_036f,
        len: 64,
    }
    .emblem(cpu, mem)
}

fn background_string(cpu: &mut CpuAbi, mem: &mut Guest) -> Outcome {
    Table {
        first: 0xb00_03af,
        len: 32,
    }
    .emblem(cpu, mem)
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
            .map_err(|_| anyhow::anyhow!("unknown UI screen query at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.resumes.iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate UI screen query or resume at {entry:#x}"
        );
        let body = unhex(site.bytes);
        ensure!(
            x.bytes_at(entry, body.len())? == body.as_slice(),
            "unexpected UI screen query at {entry:#x}"
        );
        let (enter, resume) = (site.enter, site.resume);
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            enter(cpu, &mut ctx.memory())
        });
        if !site.resumes.is_empty() {
            dispatch.implement_resumes(entry, site.resumes, move |cpu, ctx, pc| {
                resume(pc, cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
