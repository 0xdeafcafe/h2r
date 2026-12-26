//! Collision leaf argument and result layouts. The field accesses stay
//! ordered because the output may overlap an input or a saved stack word.
use guest_callback::{Result as Return, at, site};
use runtime::{CpuAbi, Guest, GuestFault};
use sim_collision::bsp::block;
use sim_collision::collision_permutations::{self, Region, Selection};
use sim_collision::instance_child::{self as child_shape, ChildBuffer, InstanceChild};
use sim_collision::model_bsps::{self, Cursor, Part, Regions};
use sim_collision::surface_polygon::{self as polygon, Incident, Links, SurfaceRing};
use sim_collision_bridge::mopp::ray::callbacks::data::INSTANCE_SHAPE;

struct Child<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
}

impl ChildBuffer for Child<'_> {
    type Error = GuestFault;

    fn collection_owner(&mut self) -> Result<u32, GuestFault> {
        let c = &mut *self.cpu;
        c.ecx = site::read(c, self.mem, 0x0024_4bb8, at(c.ecx, 12))?;
        Ok(c.ecx)
    }

    fn set_owner(&mut self, owner: u32) -> Result<(), GuestFault> {
        site::write(self.cpu, self.mem, 0x0024_4bbb, at(self.cpu.eax, 12), owner)
    }

    fn key(&mut self) -> Result<u32, GuestFault> {
        self.cpu.ecx = site::stack(self.cpu, self.mem, 0x0024_4bbe, 4)?;
        Ok(self.cpu.ecx)
    }

    fn finish(&mut self, child: InstanceChild) -> Result<(), GuestFault> {
        let c = &mut *self.cpu;
        let dst = c.eax;
        site::set_word(c, self.mem, 0x0024_4bc2, at(dst, 6), child.references)?;
        site::write(c, self.mem, 0x0024_4bc8, at(dst, 8), child.user_data)?;
        site::write(c, self.mem, 0x0024_4bcf, dst, INSTANCE_SHAPE)?;
        site::write(c, self.mem, 0x0024_4bd5, at(dst, 16), child.key)
    }
}

pub(super) fn instance_child(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Return {
    c.eax = site::stack(c, g, 0x0024_4bb0, 8)?;
    let present = site::test(c, c.eax);
    let built = child_shape::build(present.then_some(Child { cpu: c, mem: g }))?;
    let ret = [0x0024_4bdd, 0x0024_4bd8][usize::from(built)];
    site::ret(c, g, ret, 8)
}

struct Polygon<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
}

impl SurfaceRing for Polygon<'_> {
    type Edge = u32;
    type Error = GuestFault;

    fn incident(&mut self, index: u32, count: u32) -> Result<Incident<u32>, GuestFault> {
        let (c, g) = (&mut *self.cpu, &*self.mem);
        c.eax = count;
        c.edx = site::read(c, g, 0x001d_ddb6, at(c.edi, 0x34))?;
        c.ebx = site::stack(c, g, 0x001d_ddb9, 20)?;
        c.ebp = site::read(c, g, 0x001d_ddbd, at(c.edi, 0x3c))?;
        c.ecx = at(c.edx, index.wrapping_mul(block::STRIDE[block::EDGES]));
        c.edx = site::word(c, g, 0x001d_ddc6, at(c.ecx, 10))? as i16 as u32;
        site::sub_flags(c, c.edx, c.ebx, 32);
        Ok(Incident {
            edge: c.ecx,
            surface: c.ebx,
            right_surface: c.edx,
        })
    }

    fn emit(&mut self, edge: u32, side: usize, slot: i16) -> Result<Links, GuestFault> {
        let (c, g) = (&mut *self.cpu, &mut *self.mem);
        c.edx = side as u32;
        let pair = at(edge, 2 * c.edx);
        let vertex = u32::from(site::word(c, g, 0x001d_ddd2, pair)?);
        let offset = vertex * block::STRIDE[block::VERTICES];
        site::add_flags(c, offset, c.ebp);
        c.ebx = at(c.ebp, offset);
        c.ebp = site::stack(c, g, 0x001d_dddb, 24)?;
        c.esi = at(c.ebp, (slot as u32).wrapping_mul(12));
        c.ebp = site::read(c, g, 0x001d_dde9, c.ebx)?;
        site::write(c, g, 0x001d_ddeb, c.esi, c.ebp)?;
        c.ebp = site::read(c, g, 0x001d_dded, at(c.ebx, 4))?;
        site::write(c, g, 0x001d_ddf0, at(c.esi, 4), c.ebp)?;
        c.ebx = site::read(c, g, 0x001d_ddf3, at(c.ebx, 8))?;
        site::write(c, g, 0x001d_ddf6, at(c.esi, 8), c.ebx)?;
        c.ecx = u32::from(site::word(c, g, 0x001d_ddf9, at(pair, 4))?);
        c.edx = site::stack(c, g, 0x001d_ddfe, 12)?;
        site::sub_flags(c, c.ecx, c.edx, 32);
        Ok(Links {
            next: c.ecx,
            first: c.edx,
        })
    }
}

pub(super) fn surface_polygon(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Return {
    site::push_at(c, g, 0x001d_dda0, c.ecx)?;
    c.ecx = site::read(c, g, 0x001d_dda1, at(c.edi, 0x2c))?;
    c.edx = site::stack(c, g, 0x001d_dda4, 8)?;
    let row = at(c.ecx, c.edx.wrapping_mul(block::STRIDE[block::SURFACES]));
    c.ecx = u32::from(site::word(c, g, 0x001d_dda8, at(row, 2))?);
    site::push_at(c, g, 0x001d_ddad, c.ebx)?;
    site::push_at(c, g, 0x001d_ddae, c.ebp)?;
    c.eax = site::zero(c);
    site::write(c, g, 0x001d_ddb1, at(c.esp, 8), c.ecx)?;
    site::push_at(c, g, 0x001d_ddb5, c.esi)?;
    c.eax = polygon::surface_polygon(c.ecx, Polygon { cpu: c, mem: g })?;
    c.esi = site::pop_at(c, g, 0x001d_de07)?;
    c.ebp = site::pop_at(c, g, 0x001d_de08)?;
    c.ebx = site::pop_at(c, g, 0x001d_de09)?;
    c.ecx = site::pop_at(c, g, 0x001d_de0a)?;
    site::ret(c, g, 0x001d_de0b, 8)
}

struct IteratorSlots<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
}

impl Selection for IteratorSlots<'_> {
    type Error = GuestFault;

    fn defaults(&mut self, value: i8) -> Result<(), GuestFault> {
        let (c, g) = (&mut *self.cpu, &mut *self.mem);
        c.edx = u32::from_le_bytes([value as u8; 4]);
        site::add_flags(c, c.ecx, 4);
        c.ecx = at(c.ecx, 4);
        site::write(c, g, 0x001e_fbeb, c.ecx, c.edx)?;
        site::write(c, g, 0x001e_fbed, at(c.ecx, 4), c.edx)?;
        site::write(c, g, 0x001e_fbf0, at(c.ecx, 8), c.edx)?;
        site::write(c, g, 0x001e_fbf3, at(c.ecx, 12), c.edx)
    }

    fn copy_states(&mut self) -> Result<(), GuestFault> {
        let (c, g) = (&mut *self.cpu, &mut *self.mem);
        site::logic_flags(c, c.ebp);
        c.eax = site::read(c, g, 0x001e_fbfe, c.ebx)?;
        site::add_flags(c, c.ecx, 4);
        c.ecx = at(c.ecx, 4);
        site::write(c, g, 0x001e_fc03, c.ecx, c.eax)?;
        c.edx = site::read(c, g, 0x001e_fc05, at(c.ebx, 4))?;
        site::write(c, g, 0x001e_fc08, at(c.ecx, 4), c.edx)?;
        c.eax = site::read(c, g, 0x001e_fc0b, at(c.ebx, 8))?;
        site::write(c, g, 0x001e_fc0e, at(c.ecx, 8), c.eax)?;
        c.edx = site::read(c, g, 0x001e_fc11, at(c.ebx, 12))?;
        site::write(c, g, 0x001e_fc14, at(c.ecx, 12), c.edx)
    }

    fn region_count(&mut self, capacity: i32) -> Result<i32, GuestFault> {
        let (c, g) = (&mut *self.cpu, &mut *self.mem);
        site::logic_flags(c, c.ebp);
        c.eax = site::read(c, g, 0x001e_fc1b, at(c.ebp, 0x70))?;
        site::sub_flags(c, c.eax, capacity as u32, 32);
        site::write(c, g, 0x001e_fc21, at(c.esp, 12), capacity as u32)?;
        Ok(c.eax as i32)
    }

    fn limit(&mut self, count: i32) -> Result<(), GuestFault> {
        let c = &mut *self.cpu;
        site::write(c, self.mem, 0x001e_fc2b, at(c.esp, 12), count as u32)
    }

    fn reset(&mut self, empty: i8) -> Result<i32, GuestFault> {
        let (c, g) = (&mut *self.cpu, &mut *self.mem);
        c.eax = u32::from_le_bytes([empty as u8; 4]);
        site::add_flags(c, c.ecx, 4);
        c.ecx = at(c.ecx, 4);
        site::write(c, g, 0x001e_fc35, c.ecx, c.eax)?;
        site::write(c, g, 0x001e_fc37, at(c.ecx, 4), c.eax)?;
        site::write(c, g, 0x001e_fc3a, at(c.ecx, 8), c.eax)?;
        site::write(c, g, 0x001e_fc3d, at(c.ecx, 12), c.eax)?;
        c.eax = site::stack(c, g, 0x001e_fc40, 12)?;
        site::push_at(c, g, 0x001e_fc44, c.esi)?;
        c.esi = 0;
        site::logic_flags(c, c.eax);
        Ok(c.eax as i32)
    }

    fn begin_regions(&mut self) -> Result<(), GuestFault> {
        let c = &mut *self.cpu;
        site::push_at(c, self.mem, 0x001e_fc4b, c.edi)?;
        c.edi = site::zero(c);
        Ok(())
    }

    fn region(&mut self, index: u32) -> Result<Region, GuestFault> {
        let (c, g) = (&mut *self.cpu, &*self.mem);
        c.eax = site::read(c, g, 0x001e_fc50, at(c.ebp, 0x74))?;
        let slot = site::byte(c, g, 0x001e_fc53, at(at(c.eax, c.edi), 4))?;
        c.edx = (c.edx & !0xff) | u32::from(slot);
        let state = site::byte(c, g, 0x001e_fc57, at(c.ebx, index))? as i8;
        c.ecx = state as u32;
        c.eax = at(c.eax, c.edi);
        Ok(Region {
            slot: slot as i8,
            state,
        })
    }

    fn state_count(&mut self) -> Result<i32, GuestFault> {
        let c = &mut *self.cpu;
        site::logic_flags(c, c.ecx);
        let count = site::read(c, self.mem, 0x001e_fc66, at(c.eax, 8))?;
        site::sub_flags(c, c.ecx, count, 32);
        Ok(count as i32)
    }

    fn permutation(&mut self, state: u32) -> Result<i8, GuestFault> {
        let (c, g) = (&mut *self.cpu, &*self.mem);
        c.eax = site::read(c, g, 0x001e_fc6b, at(c.eax, 12))?;
        c.eax = at(c.eax, state * 8);
        let perm = site::byte(c, g, 0x001e_fc71, at(c.eax, 5))?;
        site::set_al(c, perm);
        site::sub_flags(c, u32::from(perm), 0xff, 8);
        Ok(perm as i8)
    }

    fn select(&mut self, slot: i8, permutation: i8) -> Result<(), GuestFault> {
        let (c, g) = (&mut *self.cpu, &mut *self.mem);
        c.ecx = slot as u32;
        c.edx = site::stack(c, g, 0x001e_fc7b, 16)?;
        site::set_byte(c, g, 0x001e_fc7f, at(at(c.edx, 4), c.ecx), permutation as u8)
    }

    fn advance(&mut self, index: u32) -> Result<i32, GuestFault> {
        let c = &mut *self.cpu;
        c.eax = site::stack(c, self.mem, 0x001e_fc83, 20)?;
        c.esi = index;
        c.edi = index.wrapping_mul(16);
        site::sub_flags(c, c.esi, c.eax, 32);
        Ok(c.eax as i32)
    }

    fn end_regions(&mut self) -> Result<(), GuestFault> {
        self.cpu.edi = site::pop_at(self.cpu, self.mem, 0x001e_fc8f)?;
        Ok(())
    }

    fn finish_damage(&mut self) -> Result<(), GuestFault> {
        self.cpu.esi = site::pop_at(self.cpu, self.mem, 0x001e_fc90)?;
        Ok(())
    }
}

pub(super) fn bsp_iterator_new(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Return {
    let states = site::test(c, c.ebx);
    c.ecx = site::stack(c, g, 0x001e_fbd2, 4)?;
    site::push_at(c, g, 0x001e_fbd6, c.ebp)?;
    c.ebp = site::stack(c, g, 0x001e_fbd7, 12)?;
    site::write(c, g, 0x001e_fbdb, c.ecx, c.eax)?;
    site::write(c, g, 0x001e_fbdd, at(c.ecx, 20), u32::MAX)?;
    let model = c.ebp != 0;
    let source = collision_permutations::initialize(&mut IteratorSlots { cpu: c, mem: g }, states, model)?;
    let (restore, ret) = [
        (0x001e_fbf6, 0x001e_fbf7),
        (0x001e_fc17, 0x001e_fc18),
        (0x001e_fc91, 0x001e_fc92),
    ][source as usize];
    c.ebp = site::pop_at(c, g, restore)?;
    site::ret(c, g, ret, 8)
}

struct BspCursor<'a> {
    cpu: &'a mut CpuAbi,
    mem: &'a mut Guest,
}

impl Regions for BspCursor<'_> {
    type Error = GuestFault;

    fn selected(&mut self, region: u32) -> Result<i8, GuestFault> {
        let (c, g) = (&mut *self.cpu, &*self.mem);
        c.ecx = region;
        site::sub_flags(c, region, c.ebp, 32);
        c.edx = site::read(c, g, 0x001e_fcee, at(c.ebx, 0x20))?;
        c.eax = region.wrapping_mul(3);
        c.edx = at(c.edx, c.eax.wrapping_mul(4));
        let p = site::byte(c, g, 0x001e_fcf7, at(at(c.esi, 4), region))? as i8;
        c.eax = p as u32;
        site::logic_flags(c, c.eax);
        Ok(p)
    }

    fn permutation_count(&mut self) -> Result<i32, GuestFault> {
        let c = &mut *self.cpu;
        let count = site::read(c, self.mem, 0x001e_fd00, at(c.edx, 4))?;
        site::sub_flags(c, c.eax, count, 32);
        Ok(count as i32)
    }

    fn part_count(&mut self, permutation: u8) -> Result<i32, GuestFault> {
        let (c, g) = (&mut *self.cpu, &*self.mem);
        c.edx = site::read(c, g, 0x001e_fd05, at(c.edx, 8))?;
        c.edi = at(c.edx, u32::from(permutation) * 20);
        c.edx = site::read(c, g, 0x001e_fd0e, at(c.edi, 4))?;
        site::logic_flags(c, c.edx);
        Ok(c.edx as i32)
    }
}

impl Cursor for BspCursor<'_> {
    fn current(&mut self) -> Result<(Part, bool), GuestFault> {
        let (c, g) = (&mut *self.cpu, &*self.mem);
        c.ecx = u32::from(site::byte(c, g, 0x001e_fcad, at(c.esi, 23))?);
        c.eax = u32::from(site::byte(c, g, 0x001e_fcb1, at(c.esi, 22))?);
        c.edi = site::read(c, g, 0x001e_fcb5, c.esi)?;
        c.edi = site::read(c, g, 0x001e_fcb7, at(c.edi, 0x20))?;
        c.edx = u32::from(site::byte(c, g, 0x001e_fcba, at(c.esi, 21))?);
        c.ebx = c.ecx * 3;
        c.edi = site::read(c, g, 0x001e_fcc1, at(c.edi, c.ebx * 4 + 8))?;
        c.ebp = c.eax * 5;
        c.edi = at(c.edi, c.ebp * 4);
        let part = Part {
            region: c.ecx,
            permutation: c.eax as u8,
            index: c.edx,
        };
        Ok((part, site::test(c, c.edi)))
    }

    fn current_count(&mut self, next: u32) -> Result<i32, GuestFault> {
        let c = &mut *self.cpu;
        c.ebx = site::read(c, self.mem, 0x001e_fccf, at(c.edi, 4))?;
        c.edx = next;
        site::sub_flags(c, next, c.ebx, 32);
        Ok(c.ebx as i32)
    }

    fn region_count(&mut self) -> Result<i32, GuestFault> {
        let (c, g) = (&mut *self.cpu, &*self.mem);
        c.ebx = site::read(c, g, 0x001e_fcdb, c.esi)?;
        c.ebp = site::read(c, g, 0x001e_fcdd, at(c.ebx, 0x1c))?;
        Ok(c.ebp as i32)
    }

    fn found(&mut self, part: Part) -> Result<(), GuestFault> {
        let (c, g) = (&mut *self.cpu, &mut *self.mem);
        c.ebx = part.index;
        site::sub_flags(c, part.region, u32::MAX, 32);
        c.ebp = site::read(c, g, 0x001e_fd38, at(c.edi, 8))?;
        c.edx = at(c.ebp, part.index * 0x44);
        c.eax = (part.region << 8) | u32::from(part.permutation);
        c.ecx = site::zero(c);
        let node = site::byte(c, g, 0x001e_fd4e, c.edx)?;
        c.ecx = u32::from(node);
        c.ebx &= 0xff;
        c.eax = part.key(0);
        site::add_flags(c, c.edx, 4);
        c.edx = at(c.edx, 4);
        c.edi = site::pop_at(c, g, 0x001e_fd61)?;
        c.eax = part.key(node);
        site::logic_flags(c, c.eax);
        site::write(c, g, 0x001e_fd6a, at(c.esi, 20), c.eax)?;
        c.eax = 0;
        c.ecx = c.edx;
        let valid = site::test(c, c.ecx);
        c.ebp = site::pop_at(c, g, 0x001e_fd73)?;
        site::write(c, g, 0x001e_fd74, at(c.esi, 24), c.edx)?;
        c.eax = u32::from(valid);
        c.ebx = site::pop_at(c, g, 0x001e_fd7a)?;
        Ok(())
    }

    fn exhausted(&mut self, region: u32) -> Result<(), GuestFault> {
        let (c, g) = (&mut *self.cpu, &mut *self.mem);
        c.ecx = region;
        site::sub_flags(c, region, c.ebp, 32);
        site::write(c, g, 0x001e_fd1c, at(c.esi, 24), 0)?;
        c.ecx = site::read(c, g, 0x001e_fd23, at(c.esi, 24))?;
        c.edi = site::pop_at(c, g, 0x001e_fd26)?;
        c.eax = 0;
        let valid = site::test(c, c.ecx);
        c.ebp = site::pop_at(c, g, 0x001e_fd2b)?;
        site::write(c, g, 0x001e_fd2c, at(c.esi, 20), u32::MAX)?;
        c.eax = u32::from(valid);
        c.ebx = site::pop_at(c, g, 0x001e_fd36)?;
        Ok(())
    }
}

pub(super) fn bsp_iterator_next(_: u32, c: &mut CpuAbi, g: &mut Guest) -> Return {
    c.eax = site::read(c, g, 0x001e_fca0, at(c.esi, 20))?;
    site::push_at(c, g, 0x001e_fca3, c.ebx)?;
    c.ecx = u32::MAX;
    site::sub_flags(c, c.eax, c.ecx, 32);
    site::push_at(c, g, 0x001e_fca9, c.ebp)?;
    site::push_at(c, g, 0x001e_fcaa, c.edi)?;
    let key = c.eax;
    let found = model_bsps::advance(&mut BspCursor { cpu: c, mem: g }, key)?;
    let ret = [0x001e_fd37, 0x001e_fd7b][usize::from(found)];
    site::ret(c, g, ret, 0)
}

#[cfg(test)]
fn registered(entry: u32) -> &'static site::Site {
    super::SITES
        .iter()
        .find(|s| s.entry == entry)
        .expect("collision callback")
}

#[cfg(test)]
mod tests {
    use super::registered;
    use callback_tests::{Fixture, compare, compare_leaf_faults};
    use runtime::{CpuAbi, runner::HARNESS_EXIT};

    const CHILD: u32 = 0x0024_4bb0;
    const POLYGON: u32 = 0x001d_dda0;
    const BASE: u32 = 0x60_0000;
    const SIZE: usize = 0x1000;
    const END: u32 = BASE + SIZE as u32;
    const SP: u32 = BASE + 0xd00;
    const BSP: u32 = BASE + 0x100;
    const SURFACES: u32 = BASE + 0x200;
    const EDGES: u32 = BASE + 0x300;
    const VERTICES: u32 = BASE + 0x400;
    const OUT: u32 = BASE + 0x600;

    fn normal(entry: u32, cases: u32, world: fn(u32, u32, &mut CpuAbi, &mut dyn FnMut(u32, u32))) {
        compare(
            std::slice::from_ref(registered(entry)),
            &[],
            &[],
            Fixture {
                virtuals: &[],
                regions: &[(BASE, SIZE)],
                sp: SP,
                cases,
                world,
                answer: |_, _, _| unreachable!("leaf"),
            },
        );
    }

    fn fault(entry: u32, esp: u32, setup: impl FnOnce(&mut CpuAbi, &mut dyn FnMut(u32, u32))) {
        let mut cpu = CpuAbi {
            eip: entry,
            esp,
            eax: 0x7654_3210,
            ebx: 0x5555_6666,
            ecx: BSP,
            edx: 0x7777_8888,
            ebp: 0x3333_4444,
            esi: 0x1111_2222,
            edi: BSP,
            eflags: 0x8d7,
            ..CpuAbi::default()
        };
        let mut bytes = [0xa5; SIZE];
        setup(&mut cpu, &mut |addr, value| {
            let at = (addr - BASE) as usize;
            bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        });
        compare_leaf_faults(registered(entry), BASE, &bytes, &[cpu]);
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn child_matches_image() {
        normal(CHILD, 5, |_, k, c, put| {
            c.ecx = if k == 0 { END } else { BSP };
            put(SP, HARNESS_EXIT);
            put(SP + 4, u32::MAX - k);
            put(SP + 8, [0, OUT, BSP, OUT + 1, SP + 4][k as usize]);
            put(BSP + 12, 0x1248_ace0);
        });
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn child_faults_match_image() {
        fault(CHILD, END - 8, |_, _| {}); // buffer argument
        fault(CHILD, SP, |c, put| {
            c.ecx = END - 12;
            put(SP + 8, OUT);
        });
        fault(CHILD, BASE - 8, |_, put| put(BASE, OUT)); // key after owner store
        for dst in [0, OUT] {
            fault(CHILD, BASE - 4, |_, put| put(BASE + 4, dst)); // both returns
        }
        // Owner, reference count, vtable and key stores. The user data
        // lies between the already writable reference count and owner.
        for dst in [END - 12, BASE - 8, BASE - 4, END - 16] {
            fault(CHILD, SP, |_, put| put(SP + 8, dst));
        }
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn polygon_matches_image() {
        normal(POLYGON, 5, |_, k, c, put| {
            c.edi = BSP;
            let surface = if k == 3 { u32::MAX } else { 2 };
            let n = [1, 3, 5, 3, 1][k as usize];
            put(SP, HARNESS_EXIT);
            put(SP + 4, surface);
            put(SP + 8, if k == 4 { VERTICES + 20 } else { OUT });
            put(BSP + 0x2c, SURFACES.wrapping_sub(surface.wrapping_mul(8)));
            put(BSP + 0x34, EDGES);
            put(BSP + 0x3c, VERTICES);
            put(SURFACES, 1 << 16);
            for i in 1..=n {
                let edge = EDGES + 12 * i;
                let next = i % n + 1;
                let right = (i + k) % 2 == 0;
                let pair = |v: u32| if right { v << 16 | 9 } else { 9 << 16 | v };
                put(edge, pair(i));
                put(edge + 4, pair(next));
                put(edge + 8, if right { surface << 16 } else { surface & 0xffff });
            }
        });
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn polygon_faults_match_image() {
        // Each stack restore and each reread of the surface or ring origin
        // is covered by a successful access to that word earlier in the walk.
        for sp in [BASE, BASE + 4, BASE + 8, BASE + 12, END - 4, END - 8] {
            fault(POLYGON, sp, |_, put| {
                put(BSP + 0x2c, SURFACES);
                put(BSP + 0x34, EDGES);
                put(BSP + 0x3c, VERTICES);
                put(SURFACES, 0);
                put(EDGES, 0);
                if sp <= END - 8 {
                    put(sp + 4, 0);
                }
            });
        }
        for offset in [0x2c, 0x34, 0x3c] {
            fault(POLYGON, SP, |c, put| {
                c.edi = END - offset;
                put(SP + 4, 0);
                if offset > 0x2c {
                    put(c.edi + 0x2c, SURFACES);
                    put(SURFACES, 0);
                }
            });
        }
        // First edge, right surface, selected vertex index, then each
        // component read and write. The next link lies between the two
        // already readable edge fields in the single mapped region.
        for (surfaces, edges, vertex, dst) in [
            (END - 2, EDGES, VERTICES, OUT),
            (SURFACES, END - 10, VERTICES, OUT),
            (SURFACES, BASE - 8, VERTICES, OUT),
            (SURFACES, EDGES, END, OUT),
            (SURFACES, EDGES, END - 4, OUT),
            (SURFACES, EDGES, END - 8, OUT),
            (SURFACES, EDGES, VERTICES, END),
            (SURFACES, EDGES, VERTICES, END - 4),
            (SURFACES, EDGES, VERTICES, END - 8),
        ] {
            fault(POLYGON, SP, |_, put| {
                put(SP + 4, 0);
                put(SP + 8, dst);
                put(BSP + 0x2c, surfaces);
                put(BSP + 0x34, edges);
                put(BSP + 0x3c, vertex);
                put(SURFACES, 0);
                put(EDGES, 0);
            });
        }
        fault(POLYGON, SP, |_, put| {
            put(SP + 4, 0);
            put(SP + 8, OUT);
            put(BSP + 0x2c, SURFACES);
            put(BSP + 0x34, EDGES);
            put(BSP + 0x3c, VERTICES);
            put(SURFACES, 0);
            put(EDGES, 0);
            put(EDGES + 4, 0xffff); // next edge is outside after one complete point
        });
    }

    const NEW: u32 = 0x001e_fbd0;
    const STATES: u32 = BASE + 0x700;
    const REGIONS: u32 = BASE + 0x800;
    const PERMS: u32 = BASE + 0x900;

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn iterator_selection_matches_image() {
        normal(NEW, 9, |_, k, c, put| {
            c.eax = SURFACES;
            c.ebx = match k {
                0 => 0,
                2 => OUT,
                _ => STATES,
            };
            put(SP, HARNESS_EXIT);
            put(SP + 4, OUT);
            put(
                SP + 8,
                if k == 0 {
                    END
                } else if k <= 2 {
                    0
                } else {
                    BSP
                },
            );
            put(BSP + 0x70, [0, 0, 0, u32::MAX, 0, 1, 7, 16, 20][k as usize]);
            put(BSP + 0x74, REGIONS);
            put(STATES, 0x0201_ff00);
            put(STATES + 4, 0x0000_0001);
            put(STATES + 8, 0);
            put(STATES + 12, 0);
            for i in 0..16 {
                let row = REGIONS + i * 16;
                put(row + 4, if i == 2 { 0xff } else { 15 - i });
                put(row + 8, 2);
                put(row + 12, PERMS);
            }
            put(PERMS + 5, 0x35);
            put(PERMS + 13, 0xff);
        });
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn iterator_selection_faults_match_image() {
        // Both argument reads and each stack save. All restores, both
        // live bound reads and the return word are inside that span.
        for sp in [END - 4, END - 8, BASE, BASE + 4, BASE + 8] {
            fault(NEW, sp, |c, put| {
                c.ebx = STATES;
                if sp < BASE + 12 {
                    put(sp + 4, OUT);
                    put(sp + 8, BSP);
                    put(BSP + 0x70, 1);
                }
            });
        }
        for dst in [END, END - 20] {
            fault(NEW, SP, |_, put| put(SP + 4, dst));
        }
        for off in [0, 4, 8, 12] {
            fault(NEW, SP, |c, put| {
                c.ebx = END - off;
                put(SP + 4, OUT);
                put(SP + 8, 0);
            });
        }
        // Region count, regions pointer, slot, state, state count,
        // permutation table, permutation byte, and a bad output slot.
        for (model, rows, states, perms, slot) in [
            (END - 0x70, REGIONS, STATES, PERMS, 0),
            (END - 0x74, REGIONS, STATES, PERMS, 0),
            (BSP, END - 4, STATES, PERMS, 0),
            (BSP, REGIONS, END, PERMS, 0),
            (BSP, END - 8, STATES, PERMS, 0),
            (BSP, END - 12, STATES, PERMS, 0),
            (BSP, REGIONS, STATES, END - 5, 0),
            (BSP, REGIONS, STATES, PERMS, 0x80),
        ] {
            fault(NEW, SP, |c, put| {
                c.ebx = states;
                put(SP + 4, BASE + 32);
                put(SP + 8, model);
                put(STATES, 0);
                if model + 0x70 < END {
                    put(model + 0x70, 1);
                }
                if model + 0x74 < END {
                    put(model + 0x74, rows);
                }
                if rows + 4 < END {
                    put(rows + 4, slot);
                }
                if rows + 8 < END {
                    put(rows + 8, 1);
                }
                if rows + 12 < END {
                    put(rows + 12, perms);
                }
                put(PERMS + 5, 2);
            });
        }
    }

    const NEXT: u32 = 0x001e_fca0;
    const PARTS: u32 = BASE + 0xa00;

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn iterator_next_matches_image() {
        normal(NEXT, 10, |_, k, c, put| {
            c.esi = OUT;
            put(SP, HARNESS_EXIT);
            put(OUT, BSP);
            put(OUT + 4, 0x0100_02ff);
            let current = match k {
                0..=3 => u32::MAX,
                4 => 0x0301_0037,
                5 => 0x0301_0137,
                6 => 0x0200_0000,
                7 => 0x0100_0000,
                8 => 0x0301_ff37,
                _ => 0x0301_0037,
            };
            put(OUT + 20, current);
            put(BSP + 0x1c, [0, 3, 4, u32::MAX, 4, 4, 4, 4, 4, 4][k as usize]);
            put(BSP + 0x20, REGIONS);
            for region in 0..4 {
                put(REGIONS + region * 12 + 4, 2);
                put(
                    REGIONS + region * 12 + 8,
                    if k == 7 && region == 1 { 0 } else { PERMS },
                );
            }
            put(PERMS + 4, 0);
            put(PERMS + 24, if k == 8 { 257 } else { 2 });
            put(PERMS + 28, if k == 8 { PARTS - 256 * 68 } else { PARTS });
            put(PARTS, 0x37);
            put(PARTS + 68, 0xf3);
            if k == 9 {
                put(OUT + 20, 0x0301_0137);
                put(BSP + 0x1c, 5);
                put(OUT + 8, 1);
                put(REGIONS + 4 * 12 + 4, 2);
                put(REGIONS + 4 * 12 + 8, PERMS);
            }
        });
    }

    #[test]
    #[ignore = "needs the retail default.xbe in $H2_XBE"]
    fn iterator_next_faults_match_image() {
        fault(NEXT, SP, |c, _| c.esi = END - 20);
        for sp in [BASE, BASE + 4, BASE + 8] {
            fault(NEXT, sp, |c, _| c.esi = OUT);
        }
        // The three cursor bytes are within the initial key read. The
        // model pointer can fault on either path, as can the regions,
        // permutation table, part count, part block and node.
        for key in [0, u32::MAX] {
            fault(NEXT, SP, |c, put| {
                c.esi = BASE - 20;
                put(BASE, key);
            });
            for (model, rows, perms, parts) in [
                (END - 0x20, REGIONS, PERMS, PARTS),
                (BSP, END - 8, PERMS, PARTS),
                (BSP, REGIONS, END - 4, PARTS),
                (BSP, REGIONS, END - 8, PARTS),
                (BSP, REGIONS, PERMS, END),
            ] {
                fault(NEXT, SP, |c, put| {
                    c.esi = OUT;
                    put(OUT, model);
                    put(OUT + 4, 0);
                    put(OUT + 20, key);
                    put(model + 0x1c, 1);
                    if model + 0x20 < END {
                        put(model + 0x20, rows);
                    }
                    put(rows + 4, 1);
                    if rows + 8 < END {
                        put(rows + 8, perms);
                    }
                    if perms + 4 < END {
                        put(perms + 4, 2);
                    }
                    if perms + 8 < END {
                        put(perms + 8, parts);
                    }
                });
            }
        }
        // Region count, permutation count, and the selected byte of
        // a region beyond the inline array.
        for (model, rows) in [(END - 0x1c, REGIONS), (BSP, END - 4)] {
            fault(NEXT, SP, |c, put| {
                c.esi = OUT;
                put(OUT, model);
                put(OUT + 4, 0);
                put(OUT + 20, u32::MAX);
                put(BSP + 0x1c, 1);
                put(BSP + 0x20, rows);
            });
        }
        fault(NEXT, SP, |c, put| {
            c.esi = END - 24;
            put(c.esi, BSP);
            for i in 1..=5 {
                put(c.esi + 4 * i, u32::MAX);
            }
            put(BSP + 0x1c, 21);
            put(BSP + 0x20, REGIONS);
        });
        // The BSP pointer store and the return word on both exits.
        for count in [0, 1] {
            for (iter, sp) in [(END - 24, SP), (OUT, END)] {
                fault(NEXT, sp, |c, put| {
                    c.esi = iter;
                    put(iter, BSP);
                    put(iter + 4, 0);
                    put(iter + 20, u32::MAX);
                    put(BSP + 0x1c, count);
                    put(BSP + 0x20, REGIONS);
                    put(REGIONS + 4, 1);
                    put(REGIONS + 8, PERMS);
                    put(PERMS + 4, 1);
                    put(PERMS + 8, PARTS);
                });
            }
        }
    }
}
