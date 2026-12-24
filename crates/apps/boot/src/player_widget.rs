//! `c_player_widget_representation`'s accessors and rank setter, with the
//! representation in EAX. Each optional value is gated by a bit of the flag
//! word at `+0`. All are leaves and return with a plain `ret`.
//! See docs/recompiler/emit/lift-pruning.md.

use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::{logic_flags, sub_flags};
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:player_widget";
pub(crate) const NAME: &str = "Player widget accessor";

/// Offsets of the representation's fields.
const FLAGS: u32 = 0;
const PLAYER_NAME: u32 = 4;
const NAME_OVERRIDE: u32 = 0x58;
const TEAM_INDEX: u32 = 0x5c;
const IS_FAKE_PLAYER: u32 = 0x5e;
const OBSERVER: u32 = 0x5f;
const RANK_INDEX: u32 = 0x60;
const BUNGIENET_USER: u32 = 0x64;
/// The flag bit that says the rank index is set.
const HAS_RANK: u32 = 1 << 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Method {
    PlayerName,
    NameOverride,
    TeamIndex,
    Observer,
    IsFakePlayer,
    SetRankIndex,
    RankIndex,
    BungienetUser,
}

struct Site {
    entry: u32,
    method: Method,
    body: &'static [u8],
}

// In address order, with each complete retail body.
#[rustfmt::skip]
static SITES: &[Site] = &[
    Site { entry: 0x2b014f, method: Method::PlayerName, body: &[
        0xf6, 0x00, 1, 0x74, 4, 0x8b, 0x40, 4, 0xc3, 0x33, 0xc0, 0xc3,
    ] },
    Site { entry: 0x2b015b, method: Method::NameOverride, body: &[
        0x8b, 0x08, 0xc1, 0xe9, 3, 0xf6, 0xc1, 1, 0x74, 4, 0x8b, 0x40, 0x58, 0xc3,
        0x83, 0xc8, 0xff, 0xc3,
    ] },
    Site { entry: 0x2b016d, method: Method::TeamIndex, body: &[
        0x8b, 0x08, 0xc1, 0xe9, 2, 0xf6, 0xc1, 1, 0x74, 5, 0x0f, 0xbf, 0x40, 0x5c, 0xc3,
        0x83, 0xc8, 0xff, 0xc3,
    ] },
    Site { entry: 0x2b0180, method: Method::Observer, body: &[
        0x8b, 0x08, 0xc1, 0xe9, 7, 0xf6, 0xc1, 1, 0x74, 4, 0x8a, 0x40, 0x5f, 0xc3,
        0x32, 0xc0, 0xc3,
    ] },
    Site { entry: 0x2b0191, method: Method::IsFakePlayer, body: &[
        0x8b, 0x08, 0xc1, 0xe9, 5, 0xf6, 0xc1, 1, 0x74, 4, 0x8a, 0x40, 0x5e, 0xc3,
        0x32, 0xc0, 0xc3,
    ] },
    Site { entry: 0x2b01b5, method: Method::SetRankIndex, body: &[
        0x66, 0x83, 0xf9, 0xff, 0x66, 0x89, 0x48, 0x60, 0x74, 4, 0x83, 0x08, 0x40, 0xc3,
        0x83, 0x20, 0xbf, 0xc3,
    ] },
    Site { entry: 0x2b01c7, method: Method::RankIndex, body: &[
        0x8b, 0x08, 0xc1, 0xe9, 6, 0xf6, 0xc1, 1, 0x74, 5, 0x0f, 0xbf, 0x40, 0x60, 0xc3,
        0x83, 0xc8, 0xff, 0xc3,
    ] },
    Site { entry: 0x2b01da, method: Method::BungienetUser, body: &[
        0x8b, 0x08, 0xc1, 0xe9, 8, 0xf6, 0xc1, 1, 0x74, 4, 0x8b, 0x40, 0x64, 0xc3,
        0x33, 0xc0, 0xc3,
    ] },
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    std::iter::empty()
}

fn set_logic(cpu: &mut CpuAbi, value: u32) -> u32 {
    logic_flags(cpu, value);
    value
}

/// `mov ecx, [eax]; shr ecx, bit; test cl, 1`.
fn flag(cpu: &mut CpuAbi, mem: &Guest, bit: u32) -> Result<bool, GuestFault> {
    cpu.ecx = mem.u32(cpu.eax.wrapping_add(FLAGS))? >> bit;
    Ok(set_logic(cpu, cpu.ecx & 1) != 0)
}

/// A sign-extended index, or -1 when the flag is clear.
fn index(cpu: &mut CpuAbi, mem: &Guest, bit: u32, at: u32) -> Result<(), GuestFault> {
    cpu.eax = if flag(cpu, mem, bit)? {
        let word = u16::from_le_bytes(mem.read(cpu.eax.wrapping_add(at))?);
        word as i16 as u32
    } else {
        set_logic(cpu, u32::MAX)
    };
    Ok(())
}

/// A boolean in AL, false when the flag is clear. The rest of EAX stays.
fn boolean(cpu: &mut CpuAbi, mem: &Guest, bit: u32, at: u32) -> Result<(), GuestFault> {
    let value = if flag(cpu, mem, bit)? {
        mem.u8(cpu.eax.wrapping_add(at))?
    } else {
        set_logic(cpu, 0) as u8
    };
    cpu.eax = (cpu.eax & !0xff) | u32::from(value);
    Ok(())
}

impl Method {
    fn run(self, cpu: &mut CpuAbi, mem: &mut Guest) -> Result<TransferAbi, GuestFault> {
        match self {
            Self::PlayerName => {
                let present = u32::from(mem.u8(cpu.eax.wrapping_add(FLAGS))? & 1);
                cpu.eax = if set_logic(cpu, present) != 0 {
                    mem.u32(cpu.eax.wrapping_add(PLAYER_NAME))?
                } else {
                    set_logic(cpu, 0)
                };
            }
            Self::NameOverride => {
                cpu.eax = if flag(cpu, mem, 3)? {
                    mem.u32(cpu.eax.wrapping_add(NAME_OVERRIDE))?
                } else {
                    set_logic(cpu, u32::MAX)
                };
            }
            Self::TeamIndex => index(cpu, mem, 2, TEAM_INDEX)?,
            Self::Observer => boolean(cpu, mem, 7, OBSERVER)?,
            Self::IsFakePlayer => boolean(cpu, mem, 5, IS_FAKE_PLAYER)?,
            Self::SetRankIndex => {
                // CX is the rank index; -1 clears it.
                let rank = cpu.ecx as u16;
                sub_flags(cpu, u32::from(rank), 0xffff, 16);
                mem.write(cpu.eax.wrapping_add(RANK_INDEX), rank.to_le_bytes())?;
                let at = cpu.eax.wrapping_add(FLAGS);
                let flags = mem.u32(at)?;
                let flags = if rank == u16::MAX {
                    flags & !HAS_RANK
                } else {
                    flags | HAS_RANK
                };
                mem.set_u32(at, flags)?;
                logic_flags(cpu, flags);
            }
            Self::RankIndex => index(cpu, mem, 6, RANK_INDEX)?,
            Self::BungienetUser => {
                cpu.eax = if flag(cpu, mem, 8)? {
                    mem.u32(cpu.eax.wrapping_add(BUNGIENET_USER))?
                } else {
                    set_logic(cpu, 0)
                };
            }
        }
        mem.ret(cpu, 0)
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, x: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let index = SITES
            .binary_search_by_key(&entry, |s| s.entry)
            .map_err(|_| anyhow::anyhow!("unknown player widget method at {entry:#x}"))?;
        let site = &SITES[index];
        ensure!(
            dispatch.override_name(entry).is_none(),
            "duplicate player widget method at {entry:#x}"
        );
        ensure!(
            x.bytes_at(entry, site.body.len())? == site.body,
            "unexpected player widget method at {entry:#x}"
        );
        let method = site.method;
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            method.run(cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
