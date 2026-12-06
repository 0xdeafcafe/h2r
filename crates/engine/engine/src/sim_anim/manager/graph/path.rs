//! Name search through the mode, weapon class and weapon type blocks.
use super::*;

pub(super) const ENTRY: u32 = 0x2963f0;
pub(super) const SITES: &[u32] = &[0x296447, 0x296494, 0x2964c9];
pub(super) const ANY: u32 = 0x0300_00d9;

#[derive(Clone, Copy)]
pub(super) enum Level {
    Mode,
    Class,
    Type,
}

impl Level {
    pub(super) const fn stride(self) -> u32 {
        match self {
            Self::Mode | Self::Class => 0x14,
            Self::Type => 0x34,
        }
    }

    fn wildcard_bit(self) -> u32 {
        match self {
            Self::Mode => 4,
            Self::Class => 2,
            Self::Type => 1,
        }
    }

    fn name_offset(self) -> u32 {
        (self as u32 + 1) * 4
    }

    fn resume(self) -> u32 {
        SITES[self as usize]
    }

    fn name(self, original: u32, combination: u32) -> Option<u32> {
        if combination & self.wildcard_bit() == 0 {
            Some(original)
        } else if original == ANY {
            None
        } else {
            Some(ANY)
        }
    }
}

/// A suspended search caches the mode and class records until their
/// respective bit in the exact/any combination changes.
#[derive(Clone, Copy)]
struct PathCursor(u32);

impl PathCursor {
    fn combination(self, g: &Bus<'_>) -> Result<u32, GuestFault> {
        g.u32(at(self.0, 0x10))
    }

    fn mode(self, g: &Bus<'_>) -> Result<u32, GuestFault> {
        g.u32(at(self.0, 0x14))
    }

    fn class(self, g: &Bus<'_>) -> Result<u32, GuestFault> {
        g.u32(at(self.0, 0x18))
    }

    fn advance(self, g: &mut Bus<'_>, level: Level, zero: u32) -> Result<u32, GuestFault> {
        let bit = level.wildcard_bit();
        let combination = self.combination(g)?.wrapping_add(bit) & !(bit - 1);
        g.set_u32(at(self.0, 0x10), combination)?;
        match level {
            Level::Mode => g.set_u32(at(self.0, 0x18), zero)?,
            Level::Class if combination & 2 == 0 => g.set_u32(at(self.0, 0x14), zero)?,
            Level::Type if combination & 1 == 0 => {
                g.set_u32(at(self.0, 0x18), zero)?;
                if combination & 2 == 0 {
                    g.set_u32(at(self.0, 0x14), zero)?;
                }
            }
            Level::Class | Level::Type => {}
        }
        Ok(combination)
    }

    fn lookup(
        self,
        c: &mut CpuAbi,
        g: &mut Bus<'_>,
        level: Level,
    ) -> Result<Option<TransferAbi>, GuestFault> {
        let offset = level.name_offset();
        let original = g.u32(at(self.0, offset))?;
        let Some(name) = level.name(original, self.combination(g)?) else {
            return Ok(None);
        };
        let output = match level {
            Level::Mode => g.u32(at(c.esp, 12))?,
            Level::Class => g.u32(at(c.esp, 16))?,
            Level::Type => c.ebx,
        };
        // Preserve the scratch-register values seen by the named record
        // lookup, as well as the ordered stores to the selected-name slots.
        if name != original {
            if !matches!(level, Level::Type) {
                c.eax = output;
            }
        } else if matches!(level, Level::Type) {
            c.eax = name;
        } else {
            c.ecx = name;
            c.edx = output;
        }
        g.set_u32(output, name)?;
        if !matches!(level, Level::Type) {
            c.eax = g.u32(at(c.esp, 8 + offset))?;
        }
        let live_output = if matches!(level, Level::Type) {
            output
        } else {
            c.eax
        };
        c.ecx = g.u32(live_output)?;
        c.edx = match level {
            Level::Mode => g.u32(self.0)?,
            Level::Class => self.mode(g)?,
            Level::Type => self.class(g)?,
        };
        push(c, g, level.stride())?;
        push(c, g, c.ecx)?;
        c.edx = arithmetic(
            c,
            c.edx,
            if matches!(level, Level::Mode) {
                0x34
            } else {
                4
            },
            false,
        );
        push(c, g, c.edx)?;
        g.call(c, super::overlay::FIND_RECORD, level.resume())
            .map(Some)
    }
}

pub(super) fn run(c: &mut CpuAbi, g: &mut Bus<'_>, pc: u32) -> sim_native::Result {
    let path = PathCursor(c.esi);
    let mut resumed = match pc {
        ENTRY => {
            push(c, g, c.ebp)?;
            push(c, g, c.edi)?;
            c.edi = 0;
            c.ebp = 0;
            None
        }
        0x296447 => {
            g.set_u32(at(path.0, 0x14), c.eax)?;
            g.set_u32(at(path.0, 0x18), c.edi)?;
            Some(Level::Mode)
        }
        0x296494 => {
            g.set_u32(at(path.0, 0x18), c.eax)?;
            Some(Level::Class)
        }
        0x2964c9 => {
            c.ebp = c.eax;
            c.edx = path.advance(g, Level::Type, c.edi)?;
            None
        }
        _ => return Err(bad(pc)),
    };
    if c.ebp == c.edi {
        // Each miss skips the combinations that share its missing prefix.
        // Names already equal to 'any' are tried once.
        loop {
            if resumed.is_none() {
                c.eax = path.combination(g)?;
                sub_flags(c, c.eax, 8, 32);
                if c.eax >= 8 {
                    break;
                }
            }
            let mode_missing = !matches!(resumed, Some(Level::Class)) && path.mode(g)? == c.edi;
            let level = if mode_missing {
                if resumed.is_none() {
                    if let Some(call) = path.lookup(c, g, Level::Mode)? {
                        return Ok(call);
                    }
                }
                Level::Mode
            } else if path.class(g)? == c.edi {
                if !matches!(resumed, Some(Level::Class)) {
                    if let Some(call) = path.lookup(c, g, Level::Class)? {
                        return Ok(call);
                    }
                }
                Level::Class
            } else {
                if let Some(call) = path.lookup(c, g, Level::Type)? {
                    return Ok(call);
                }
                Level::Type
            };
            let next = path.advance(g, level, c.edi)?;
            if matches!(level, Level::Type) {
                c.edx = next;
            }
            resumed = None;
        }
    } else {
        sub_flags(c, c.ebp, c.edi, 32);
    }
    c.edi = pop(c, g)?;
    c.eax = c.ebp;
    c.ebp = pop(c, g)?;
    g.ret(c, 8)
}
