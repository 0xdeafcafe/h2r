//! CRT startup and shutdown callbacks. Startup optionally constructs a
//! static object and registers its exit callback. Preserve both calls and
//! their guest return sites, including the argument that POP ECX reads.
//! See docs/recompiler/emit/lift-pruning.md, "Static initializers".

use anyhow::{Result, ensure};
use emit::pruned::Root;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:lifetime";
pub(crate) const NAME: &str = "CRT lifetime callback";
const CONSTRUCT: u32 = 0x2d9750;
const ATEXIT: u32 = 0x320fb4;

// Initializer, exit callback, return sites in call order.
#[rustfmt::skip]
const START: &[(u32, u32, &[u32])] = &[
    (0x3762e0, 0x3796c0, &[0x3762ea]),
    (0x376300, 0x3796d0, &[0x37630a]),
    (0x376410, 0x3796f0, &[0x37641a]),
    (0x376420, 0x379700, &[0x37642a]),
    (0x376ab0, 0x379750, &[0x376aba]),
    (0x376ac0, 0x379760, &[0x376aca]),
    (0x376ad0, 0x379770, &[0x376ada]),
    (0x376ae0, 0x379780, &[0x376aea]),
    (0x376af0, 0x379790, &[0x376afa]),
    (0x376b00, 0x3797a0, &[0x376b0a]),
    (0x376b10, 0x3797b0, &[0x376b1a]),
    (0x376b20, 0x3797c0, &[0x376b2a]),
    (0x376b30, 0x3797d0, &[0x376b3a]),
    (0x376b40, 0x3797e0, &[0x376b4a]),
    (0x376b50, 0x3797f0, &[0x376b5a]),
    (0x376b60, 0x379800, &[0x376b6a]),
    (0x376b70, 0x379810, &[0x376b7a]),
    (0x376b80, 0x379820, &[0x376b8a]),
    (0x376b90, 0x379830, &[0x376b9a]),
    (0x376ba0, 0x379840, &[0x376baa]),
    (0x376bb0, 0x379850, &[0x376bba]),
    (0x377130, 0x379860, &[0x37713a]),
    (0x377140, 0x379870, &[0x37714a]),
    (0x377260, 0x379880, &[0x37726a]),
    (0x377ec0, 0x3798c0, &[0x377eca]),
    (0x378b30, 0x379900, &[0x378b50, 0x378b5a]),
    (0x378b60, 0x3798f0, &[0x378b86, 0x378b90]),
    (0x378bc0, 0x379910, &[0x378be6, 0x378bf0]),
    (0x378c20, 0x379920, &[0x378c43, 0x378c4d]),
    (0x378c50, 0x379930, &[0x378c70, 0x378c7a]),
    (0x378c80, 0x379940, &[0x378ca3, 0x378cad]),
    (0x378cb0, 0x379950, &[0x378cd6, 0x378ce0]),
    (0x378cf0, 0x379960, &[0x378d13, 0x378d1d]),
    (0x378d20, 0x379970, &[0x378d46, 0x378d50]),
    (0x378d60, 0x379980, &[0x378d89, 0x378d93]),
    (0x378da0, 0x379990, &[0x378dc0, 0x378dca]),
    (0x378dd0, 0x3799a0, &[0x378df6, 0x378e00]),
    (0x378e10, 0x3799b0, &[0x378e33, 0x378e3d]),
    (0x378e40, 0x3799c0, &[0x378e66, 0x378e70]),
    (0x378e80, 0x3799d0, &[0x378ea6, 0x378eb0]),
    (0x378ec0, 0x3799e0, &[0x378ee6, 0x378ef0]),
    (0x378f00, 0x3799f0, &[0x378f26, 0x378f30]),
    (0x378f40, 0x379a00, &[0x378f60, 0x378f6a]),
    (0x378f70, 0x379a10, &[0x378f96, 0x378fa0]),
    (0x378fb0, 0x379a20, &[0x378fd6, 0x378fe0]),
    (0x378ff0, 0x379a30, &[0x379016, 0x379020]),
    (0x379030, 0x379a40, &[0x379050, 0x37905a]),
    (0x3790a0, 0x379a60, &[0x3790c3, 0x3790cd]),
    (0x3790d0, 0x379a70, &[0x3790fc, 0x379106]),
    (0x379110, 0x379a80, &[0x37913c, 0x379146]),
    (0x379150, 0x379a90, &[0x379176, 0x379180]),
    (0x379190, 0x379aa0, &[0x3791b9, 0x3791c3]),
    (0x3791d0, 0x379ab0, &[0x3791f9, 0x379203]),
    (0x379210, 0x379ac0, &[0x379236, 0x379240]),
    (0x379250, 0x379ad0, &[0x379276, 0x379280]),
    (0x379290, 0x379ae0, &[0x3792b6, 0x3792c0]),
    (0x3792d0, 0x379af0, &[0x3792f6, 0x379300]),
    (0x379310, 0x379b00, &[0x379339, 0x379343]),
    (0x3793b0, 0x379b50, &[0x3793d0, 0x3793da]),
    (0x3793e0, 0x379b40, &[0x379406, 0x379410]),
    (0x379420, 0x379b60, &[0x379440, 0x37944a]),
    (0x379450, 0x379b70, &[0x379473, 0x37947d]),
    (0x379480, 0x379b80, &[0x3794a6, 0x3794b0]),
    (0x3794c0, 0x379b90, &[0x3794e3, 0x3794ed]),
    (0x3794f0, 0x379ba0, &[0x379513, 0x37951d]),
    (0x379540, 0x379bc0, &[0x379560, 0x37956a]),
    (0x379570, 0x379bd0, &[0x379590, 0x37959a]),
    (0x3795a0, 0x379be0, &[0x3795c0, 0x3795ca]),
    (0x3795d0, 0x379bf0, &[0x3795f3, 0x3795fd]),
    (0x379600, 0x379c10, &[0x37960a]),
    (0x379690, 0x379c40, &[0x3796b3, 0x3796bd]),
];

#[derive(Clone, Copy)]
enum Exit {
    Return,
    Store,
    Destroy(u32),
}

#[rustfmt::skip]
const END: &[(Exit, &[u32])] = &[
    (Exit::Return, &[
        0x3796c0, 0x3796f0, 0x379700, 0x379710, 0x379730, 0x379740, 0x379860, 0x379870,
        0x3798b0,
    ]),
    (Exit::Store, &[
        0x379750, 0x379760, 0x379770, 0x379780, 0x379790, 0x3797a0, 0x3797b0, 0x3797c0,
        0x3797d0, 0x3797e0, 0x3797f0, 0x379800, 0x379810, 0x379820, 0x379830, 0x379840,
        0x379850, 0x3798a0, 0x379c10,
    ]),
    (Exit::Destroy(0x3192b0), &[
        0x3798e0, 0x3798f0, 0x379900, 0x379910, 0x379920, 0x379930, 0x379940, 0x379950,
        0x379960, 0x379970, 0x379980, 0x379990, 0x3799a0, 0x3799b0, 0x3799c0, 0x3799d0,
        0x3799e0, 0x3799f0, 0x379a00, 0x379a10, 0x379a20, 0x379a30, 0x379a40, 0x379a60,
        0x379a70, 0x379a80, 0x379a90, 0x379aa0, 0x379ab0, 0x379ac0, 0x379ad0, 0x379ae0,
        0x379af0, 0x379b00, 0x379b40, 0x379b50, 0x379b60, 0x379b70, 0x379b80, 0x379b90,
        0x379ba0, 0x379bb0, 0x379bc0, 0x379bd0, 0x379be0, 0x379bf0, 0x379c40,
    ]),
    (Exit::Destroy(0x318970), &[0x379a50]),
    (Exit::Destroy(0x315510), &[0x379b10]),
    (Exit::Destroy(0x3156c0), &[0x379b20, 0x379b30]),
    (Exit::Destroy(0x3202df), &[0x379bfa]),
    (Exit::Destroy(0x32b070), &[0x379c20]),
    (Exit::Destroy(0x32ed60), &[0x379c30]),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    START
        .iter()
        .map(|s| s.0)
        .chain(END.iter().flat_map(|&(_, group)| group.iter().copied()))
}

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    [CONSTRUCT, ATEXIT]
        .into_iter()
        .chain(START.iter().map(|s| s.1))
        .chain(END.iter().filter_map(|&(exit, _)| match exit {
            Exit::Destroy(addr) => Some(addr),
            _ => None,
        }))
}

fn word(bytes: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Startup {
    Register,
    Construct { args: [u32; 8], this: u32 },
}

fn startup(entry: u32, exit: u32, sites: &[u32], bytes: &[u8]) -> Option<Startup> {
    let (&last, first) = sites.split_last()?;
    let (mut prefix, tail) = bytes.split_at_checked(last.checked_sub(entry + 10)? as usize)?;
    if !matches!(*tail, [0x68, _, _, _, _, 0xe8, _, _, _, _, 0x59, 0xc3])
        || word(&tail[1..])? != exit
        || last.wrapping_add(word(&tail[6..])?) != ATEXIT
    {
        return None;
    }
    if first.is_empty() {
        return prefix.is_empty().then_some(Startup::Register);
    }
    if first != [last - 10] {
        return None;
    }
    let mut args = [0; 8];
    for arg in &mut args {
        (*arg, prefix) = match *prefix {
            [0x6a, imm, ref rest @ ..] => (imm as i8 as u32, rest),
            [0x68, ref rest @ ..] => (word(rest)?, &rest[4..]),
            _ => return None,
        };
    }
    if !matches!(*prefix, [0xb9, _, _, _, _, 0xe8, _, _, _, _])
        || first[0].wrapping_add(word(&prefix[6..])?) != CONSTRUCT
    {
        return None;
    }
    Some(Startup::Construct {
        args,
        this: word(&prefix[1..])?,
    })
}

fn push(cpu: &mut CpuAbi, mem: &mut Guest, value: u32) -> Result<(), GuestFault> {
    let sp = cpu.esp.wrapping_sub(4);
    mem.set_u32(sp, value)?;
    cpu.esp = sp;
    Ok(())
}

fn register(
    cpu: &mut CpuAbi,
    mem: &mut Guest,
    exit: u32,
    last: u32,
) -> Result<TransferAbi, GuestFault> {
    push(cpu, mem, exit)?;
    mem.call(cpu, ATEXIT, last)
}

#[derive(Clone, Copy)]
enum Finish {
    Return,
    Store { at: u32, value: u32 },
    Destroy { this: u32, target: u32 },
}

impl Finish {
    fn bind(entry: u32, exit: Exit, bytes: &[u8]) -> Option<Self> {
        match (exit, bytes) {
            (Exit::Return, [0xc3, ..]) => Some(Self::Return),
            (Exit::Store, [0xc7, 0x05, _, _, _, _, _, _, _, _, 0xc3]) => Some(Self::Store {
                at: word(&bytes[2..])?,
                value: word(&bytes[6..])?,
            }),
            (Exit::Destroy(target), [0xb9, _, _, _, _, 0xe9, _, _, _, _, ..])
                if (entry + 10).wrapping_add(word(&bytes[6..])?) == target =>
            {
                Some(Self::Destroy {
                    this: word(&bytes[1..])?,
                    target,
                })
            }
            _ => None,
        }
    }

    fn run(self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
        match self {
            Self::Destroy { this, target } => {
                cpu.ecx = this;
                Ok(TransferAbi::jump(target))
            }
            Self::Store { at, value } => {
                mem.set_u32(at, value)?;
                mem.ret(cpu, 0)
            }
            Self::Return => mem.ret(cpu, 0),
        }
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|root| root.feature == FEATURE) {
        let entry = root.entry;
        ensure!(
            dispatch.override_name(entry).is_none(),
            "duplicate CRT callback at {entry:#x}"
        );
        if let Ok(i) = START.binary_search_by_key(&entry, |s| s.0) {
            let (_, exit, sites) = START[i];
            ensure!(
                sites.iter().all(|&pc| !dispatch.resume_claimed(pc)),
                "duplicate CRT return at {entry:#x}"
            );
            let last = *sites.last().unwrap();
            let bytes = x.bytes_at(entry, (last - entry + 2) as usize)?;
            let init = startup(entry, exit, sites, bytes)
                .ok_or_else(|| anyhow::anyhow!("unexpected static registration at {entry:#x}"))?;
            dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
                let mut mem = ctx.memory();
                if let Startup::Construct { args, this } = init {
                    for arg in args {
                        push(cpu, &mut mem, arg)?;
                    }
                    cpu.ecx = this;
                    mem.call(cpu, CONSTRUCT, sites[0])
                } else {
                    register(cpu, &mut mem, exit, last)
                }
            });
            dispatch.implement_resumes(entry, sites, move |cpu, ctx, pc| {
                let mut mem = ctx.memory();
                if pc != last {
                    return register(cpu, &mut mem, exit, last);
                }
                cpu.ecx = mem.u32(cpu.esp)?;
                cpu.esp = cpu.esp.wrapping_add(4);
                mem.ret(cpu, 0)
            });
        } else {
            let &(exit, _) = END
                .iter()
                .find(|(_, group)| group.binary_search(&entry).is_ok())
                .ok_or_else(|| anyhow::anyhow!("unknown static exit at {entry:#x}"))?;
            let finish = Finish::bind(entry, exit, x.bytes_at(entry, 11)?)
                .ok_or_else(|| anyhow::anyhow!("unexpected static exit at {entry:#x}"))?;
            dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
                finish.run(cpu, &mut ctx.memory())
            });
        }
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
