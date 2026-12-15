use super::*;

/// The overlay as a plain map of bytes: the reference the chunked one is
/// held to, read for read and write for write.
struct MapOverlay<'a> {
    base: &'a dyn GuestMemory,
    writes: BTreeMap<u32, u8>,
}

impl GuestMemory for MapOverlay<'_> {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        self.base.read(addr, buf)?;
        if buf.is_empty() || self.writes.is_empty() {
            return Ok(());
        }
        match addr.checked_add(buf.len() as u32 - 1) {
            Some(last) => {
                for (&at, &w) in self.writes.range(addr..=last) {
                    buf[(at - addr) as usize] = w;
                }
            }
            None => {
                for (i, b) in buf.iter_mut().enumerate() {
                    if let Some(&w) = self.writes.get(&addr.wrapping_add(i as u32)) {
                        *b = w;
                    }
                }
            }
        }
        Ok(())
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), MemFault> {
        let len = data.len() as u32;
        let rewritten = len > 0
            && addr.checked_add(len - 1).is_some_and(|last| self.writes.range(addr..=last).count() == data.len());
        if !rewritten {
            let mut small = [0u8; 16];
            if data.len() <= small.len() {
                self.base.read(addr, &mut small[..data.len()])?;
            } else {
                self.base.read(addr, &mut vec![0; data.len()])?;
            }
        }
        for (i, &b) in data.iter().enumerate() {
            self.writes.insert(addr.wrapping_add(i as u32), b);
        }
        Ok(())
    }
}

/// Every address reads a byte of its own, but `hole..hole + 0x40`, which
/// faults; the address space wraps.
struct Pattern {
    hole: u32,
}

impl GuestMemory for Pattern {
    fn read(&self, addr: u32, buf: &mut [u8]) -> Result<(), MemFault> {
        for i in 0..buf.len() as u32 {
            if addr.wrapping_add(i).wrapping_sub(self.hole) < 0x40 {
                return Err(MemFault { addr, len: buf.len() as u32, write: false });
            }
        }
        for (i, b) in buf.iter_mut().enumerate() {
            let a = addr.wrapping_add(i as u32);
            *b = (a ^ a >> 8 ^ a >> 19) as u8;
        }
        Ok(())
    }

    fn write(&mut self, _: u32, _: &[u8]) -> Result<(), MemFault> {
        unreachable!("the overlay writes nothing to its base")
    }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
}

#[test]
fn the_chunked_overlay_reads_and_faults_as_the_map_of_bytes() {
    // Spans around chunk edges, the faulting hole and the address
    // space's ends, written and read at random: every read's bytes or
    // fault, every write's fault and the writes left are the map's.
    let base = Pattern { hole: 0x0010_0120 };
    let around = [0x004c_2000u32, 0x004c_203c, 0x0047_9868, 0x0010_0100, 0xffff_ffd0, 0];
    for seed in 1..=8u64 {
        let mut r = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let (mut new, mut old) = (Overlay::new(&base), MapOverlay { base: &base, writes: BTreeMap::new() });
        for step in 0..4000 {
            let at = around[r.next() as usize % around.len()].wrapping_add(r.next() % 0x90).wrapping_sub(0x10);
            let len = [0, 1, 2, 4, 4, 4, 16, 0x40, 0x54, 0x90][r.next() as usize % 10];
            if r.next() % 3 == 0 {
                let data: Vec<u8> = (0..len).map(|_| r.next() as u8).collect();
                let (a, b) = (new.write(at, &data), old.write(at, &data));
                assert_eq!(a, b, "seed {seed} step {step}: write {at:#x}+{len}");
            } else {
                let (mut a, mut b) = (vec![0u8; len], vec![0u8; len]);
                let (ra, rb) = (new.read(at, &mut a), old.read(at, &mut b));
                assert_eq!(ra, rb, "seed {seed} step {step}: read {at:#x}+{len}");
                if ra.is_ok() {
                    assert_eq!(a, b, "seed {seed} step {step}: read {at:#x}+{len}");
                }
            }
            assert_eq!(new.writes.len(), old.writes.len(), "seed {seed} step {step}: bytes written");
        }
        assert_eq!(new.writes.into_map(), old.writes, "seed {seed}: the writes");
    }
}

#[test]
fn a_write_that_wraps_the_address_space_lands_at_both_ends() {
    let base = Pattern { hole: 0x1000 };
    let mut o = Overlay::new(&base);
    o.write(0xffff_fffe, &[1, 2, 3, 4]).unwrap();
    assert_eq!(o.writes.get(0xffff_fffe), Some(1));
    assert_eq!(o.writes.get(0xffff_ffff), Some(2));
    assert_eq!(o.writes.get(0), Some(3));
    assert_eq!(o.writes.get(1), Some(4));
    assert_eq!(o.u32(0xffff_fffe).unwrap(), 0x0403_0201);
    assert_eq!(o.writes.into_map().into_iter().collect::<Vec<_>>(), [(0, 3), (1, 4), (0xffff_fffe, 1), (0xffff_ffff, 2)]);
}
