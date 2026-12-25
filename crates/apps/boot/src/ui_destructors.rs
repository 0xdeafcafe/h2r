//! UI destructors for screens with embedded lists and lists with item arrays.
//! Each stage can call guest code, including another destructor in this family.
//! See docs/recompiler/emit/lift-pruning.md.

use crate::callback_abi::{fnv32, pop, push};
use anyhow::{Result, ensure};
use emit::pruned::Root;
use engine::sim_native::logic_flags;
use runtime::{CpuAbi, Dispatch, Guest, GuestFault, TransferAbi};
use xbe::Xbe;

pub(crate) const FEATURE: &str = "host:ui_destructor";
pub(crate) const NAME: &str = "UI screen and list destructor";

const SCREEN_BASE: u32 = 0x1473d0;
const LIST_BASE: u32 = 0x1474e8;
const UNLINK: u32 = 0x22f092;
const DESTROY_ARRAY: u32 = 0x0318d0;
const ITEM: u32 = 0x14750b;
const ALT_ITEM: u32 = 0x147640;

#[derive(Clone, Copy)]
enum Body {
    Screen {
        list: u32,
        destroy: u32,
    },
    List {
        link: u32,
        items: u32,
        count: u32,
        destroy: u32,
    },
}

struct Site {
    entry: u32,
    hash: u32,
    body: Body,
    resumes: [u32; 3],
}

const fn screen(entry: u32, hash: u32, list: u32, destroy: u32) -> Site {
    Site {
        entry,
        hash,
        body: Body::Screen { list, destroy },
        resumes: [entry + 14, entry + 19, 0],
    }
}

const fn list(entry: u32, hash: u32, link: u32, items: u32, count: u32, destroy: u32) -> Site {
    Site {
        entry,
        hash,
        body: Body::List {
            link,
            items,
            count,
            destroy,
        },
        resumes: [entry + 23, entry + 47, entry + 52],
    }
}

const SITES: &[Site] = &[
    list(0x1474b2, 0xbe02478c, 0x188, 0x88, 2, ITEM),
    list(0x19ba66, 0x5fb5a961, 0x190, 0x88, 2, ITEM),
    screen(0x19bbf7, 0xede93f53, 0xe1c, 0x19ba66),
    list(0x230e4d, 0x3c344096, 0x2e250, 0x88, 16, ITEM),
    screen(0x230e83, 0x77263628, 0x614, 0x230e4d),
    screen(0x23115b, 0x869902d6, 0x818, 0x2325c5),
    list(0x23135d, 0x7aed9c81, 0x298, 0x88, 4, ITEM),
    screen(0x231393, 0xdfba293f, 0x614, 0x23135d),
    list(0x231443, 0xac9c6abf, 0x398, 0x88, 6, ITEM),
    screen(0x231479, 0xe1529388, 0x614, 0x231443),
    list(0x2317f0, 0x101bc3b7, 0x48c, 0x8c, 8, ITEM),
    screen(0x231826, 0x5e75ad99, 0x818, 0x2317f0),
    list(0x231f36, 0xd9552c35, 0x308, 0x88, 5, ALT_ITEM),
    screen(0x2320af, 0x95add14c, 0x614, 0x231f36),
    list(0x2324e3, 0xfdc48bfa, 0x308, 0x88, 5, ITEM),
    screen(0x232519, 0xdfbfdc2b, 0x614, 0x2324e3),
    list(0x2325c5, 0x7c35973d, 0x288, 0x88, 4, ITEM),
    list(0x232671, 0x70051b88, 0x208, 0x88, 3, ITEM),
    screen(0x2326a7, 0xf7940774, 0x614, 0x232671),
    screen(0x2332a7, 0xbbaf483d, 0x610, 0x233319),
    list(0x2376c8, 0x35bf8499, 0x388, 0x88, 6, ITEM),
    screen(0x2376fe, 0x1ea430d7, 0x614, 0x2376c8),
    list(0x24aee4, 0x290ab9b4, 0x1388, 0x88, 4, ITEM),
    screen(0x24b537, 0x1b2e0174, 0x614, 0x24aee4),
    screen(0x251a91, 0x55e22cf1, 0x1424, 0x2514b5),
    list(0x252c28, 0xa6f6a5d4, 0x30c, 0x88, 5, ITEM),
    screen(0x253286, 0xc9aa35e5, 0x614, 0x252c28),
    list(0x2b141c, 0x8f31007e, 0x808, 0x88, 15, ITEM),
    screen(0x2b1452, 0x0fcb7adb, 0x614, 0x2b141c),
    list(0x2b1c7f, 0x92b41282, 0x50c, 0x88, 9, ITEM),
    screen(0x2b1cb5, 0x4acd2d24, 0x614, 0x2b1c7f),
    screen(0x2b2877, 0xd4c1f750, 0x614, 0x1474b2),
    screen(0x2b2902, 0x77d68886, 0x614, 0x2b488c),
    list(0x2b488c, 0xbcab8dde, 0x18c, 0x88, 2, ITEM),
    list(0x2b783c, 0xc3427036, 0x408, 0x88, 7, ITEM),
    screen(0x2b7872, 0x4dde3906, 0x614, 0x2b783c),
    list(0x2b83a5, 0x8b87c70d, 0x28c, 0x88, 4, ITEM),
    screen(0x2b85c4, 0xc88f8769, 0x610, 0x2b83a5),
    screen(0x2b86e5, 0xdfebe2ba, 0x614, 0x2b862d),
    screen(0x2b8bf0, 0x633e209d, 0x614, 0x2b83a5),
    list(0x2ba762, 0x92555725, 0x20c, 0x8c, 3, ITEM),
    screen(0x2bab8d, 0x199c8ea1, 0x618, 0x2ba762),
    screen(0x2bb4bd, 0x4632cc5c, 0x614, 0x2325c5),
    screen(0x2c72db, 0xf0c67275, 0x614, 0x2c6a3a),
    screen(0x2c8a7a, 0x211f7f30, 0x7f8, 0x2325c5),
    screen(0x2c8b50, 0xb6e659ff, 0x7f8, 0x1474b2),
];

pub(crate) fn entries() -> impl Iterator<Item = u32> {
    SITES.iter().map(|s| s.entry)
}

pub(crate) fn targets() -> impl Iterator<Item = u32> {
    // The array helper invokes the supplied element destructor indirectly.
    SITES
        .iter()
        .map(|s| match s.body {
            Body::Screen { destroy, .. } | Body::List { destroy, .. } => destroy,
        })
        .chain([SCREEN_BASE, LIST_BASE, UNLINK, DESTROY_ARRAY])
}

impl Site {
    fn returns(&self) -> &[u32] {
        match self.body {
            Body::Screen { .. } => &self.resumes[..2],
            Body::List { .. } => &self.resumes,
        }
    }

    fn len(&self) -> usize {
        // Both forms end in pop esi, ret.
        (self.returns().last().unwrap() - self.entry) as usize + 2
    }

    fn run(&self, pc: u32, c: &mut CpuAbi, m: &mut Guest) -> Result<TransferAbi, GuestFault> {
        let [first, second, third] = self.resumes;
        c.eip = pc;
        if pc == self.entry {
            push(c, m, c.esi)?;
            c.esi = c.eax;
            match self.body {
                Body::Screen { list, destroy } => {
                    c.eax = c.esi.wrapping_add(list);
                    c.eip = first - 5;
                    return m.call(c, destroy, first);
                }
                Body::List { link, .. } => {
                    // NEG and SBB form a non-null mask. The final AND
                    // supplies all observable arithmetic flags.
                    let member = c.esi.wrapping_add(link);
                    c.ecx = member.wrapping_add(4);
                    c.eax = if member == 0 { 0 } else { c.ecx };
                    logic_flags(c, c.eax);
                    c.eip = first - 5;
                    return m.call(c, UNLINK, first);
                }
            }
        }
        match self.body {
            Body::Screen { .. } if pc == first => m.call(c, SCREEN_BASE, second),
            Body::List {
                items,
                count,
                destroy,
                ..
            } if pc == first => {
                push(c, m, destroy)?;
                c.eip = first + 5;
                push(c, m, count)?;
                c.eip = first + 7;
                push(c, m, 0x80)?;
                c.eax = c.esi.wrapping_add(items);
                c.eip = second - 6;
                push(c, m, c.eax)?;
                c.eip = second - 5;
                m.call(c, DESTROY_ARRAY, second)
            }
            Body::List { .. } if pc == second => m.call(c, LIST_BASE, third),
            _ => {
                debug_assert_eq!(pc, *self.returns().last().unwrap());
                c.esi = pop(c, m)?;
                c.eip = pc + 1;
                m.ret(c, 0)
            }
        }
    }
}

pub(crate) fn install(dispatch: &mut Dispatch, image: &Xbe<'_>, roots: &[Root]) -> Result<()> {
    for root in roots.iter().filter(|r| r.feature == FEATURE) {
        let entry = root.entry;
        let site = SITES
            .iter()
            .find(|s| s.entry == entry)
            .ok_or_else(|| anyhow::anyhow!("unknown UI destructor at {entry:#x}"))?;
        ensure!(
            dispatch.override_name(entry).is_none()
                && !site.returns().iter().any(|&pc| dispatch.resume_claimed(pc)),
            "duplicate UI destructor or resume at {entry:#x}"
        );
        ensure!(
            fnv32(image.bytes_at(entry, site.len())?) == site.hash,
            "unexpected UI destructor at {entry:#x}"
        );
        dispatch.register_override(entry, NAME, move |cpu, ctx, _| {
            site.run(entry, cpu, &mut ctx.memory())
        });
        dispatch.implement_resumes(entry, site.returns(), move |cpu, ctx, pc| {
            site.run(pc, cpu, &mut ctx.memory())
        });
        dispatch.mark_context_only(entry);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
