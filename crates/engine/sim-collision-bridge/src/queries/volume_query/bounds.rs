//! The private contact query can omit an instance test or object-list call
//! that cannot produce a record. Other callers still get the full call and
//! scratch.
use super::super::sphere_contact;
use crate::glue::Memory;
use runtime::CpuAbi;
use sim_core::det::{self, Fp};

const OBJECTS: u32 = 0x004e_0300;

pub(super) struct Query {
    headers: Option<u32>,
    placements: Option<u32>,
    center: [u32; 3],
    radius: u32,
}

impl Query {
    pub(super) fn read(c: &CpuAbi, g: &impl Memory) -> Option<Self> {
        // 16a994 returns with eight arguments popped. Sphere contact
        // supplied its own output at +168 before pushing them. This
        // caller reads the volume records, never the rejected call's
        // volatile registers or the scratch below its stack.
        let entry = c.esp.wrapping_add(super::FRAME + 16);
        if g.u32(entry).ok()? != sphere_contact::AFTER_VOLUME
            || g.u32(entry.wrapping_add(0x20)).ok()? != entry.wrapping_add(0x24 + 0x168)
            // The filter can reject an object before the sphere math.
            // Only skip the call if neither path can newly raise PE.
            || !det::fast_env(c.mxcsr)
            || !det::host_fast_env()
        {
            return None;
        }
        let table = |root: u32, at: u32| g.u32(root).and_then(|p| g.u32(p.wrapping_add(at))).ok();
        let headers = table(OBJECTS, 0x44);
        let placements = table(super::STRUCTURE, 0x144);
        let point = g.u32(entry.wrapping_add(8)).ok()?;
        let radius = g.u32(entry.wrapping_add(12)).ok()?; // already widened by 16a440
        let position = g.load::<12>(point).ok()?;
        Some(Self {
            headers,
            placements,
            center: std::array::from_fn(|i| word(&position, i)),
            radius,
        })
    }

    /// `0x16a0a0` writes nothing outside its frame when the instance's
    /// sphere at `+0x3c` is out of reach, whatever its filter `0x1689b0`
    /// (which only reads) answers first.
    pub(super) fn instance_disjoint(&self, g: &impl Memory, key: u32) -> bool {
        let Some(placements) = self.placements else {
            return false;
        };
        let placement = placements.wrapping_add(key.wrapping_mul(0x58));
        // 16a0f3..16a14a sums z, x, then y.
        g.load::<16>(placement.wrapping_add(0x3c))
            .is_ok_and(|bounds| self.outside(&bounds, [2, 0, 1]))
    }

    pub(super) fn object_disjoint(&self, g: &impl Memory, handle: u32) -> bool {
        let Some(headers) = self.headers else {
            return false;
        };
        let slot = headers.wrapping_add((handle & 0xffff) * 12);
        let Ok(body) = g.u32(slot.wrapping_add(8)) else {
            return false;
        };
        // 16a404 follows +0xc even on a rejected root. Do not discard
        // a sibling chain on the strength of its first sphere. Children
        // at +0x10 are visited only after this sphere test passes.
        if g.u32(body.wrapping_add(0xc)).ok() != Some(u32::MAX) {
            return false;
        }
        let Ok(bounds) = g.load::<16>(body.wrapping_add(0x40)) else {
            return false;
        };
        // 16a2cd..16a31c after the read-only filter at 168a10.
        self.outside(&bounds, [0, 1, 2])
    }

    /// Whether the sphere `bounds` is strictly out of reach, adding the
    /// squares in `order`. Tangency passes, as do inputs outside the exact
    /// binary32 model. The segment pretest uses a different order again.
    fn outside(&self, bounds: &[u8], order: [usize; 3]) -> bool {
        let mut fp = Fp::new();
        let r = fp.add(word(bounds, 3), self.radius);
        let d: [u32; 3] = std::array::from_fn(|i| fp.sub(word(bounds, i), self.center[i]));
        let square = d.map(|v| fp.mul(v, v));
        let [a, b, last] = order.map(|i| square[i]);
        let pair = fp.add(a, b);
        let distance = fp.add(pair, last);
        let reach = fp.mul(r, r);
        let outside = fp.comiss(reach, distance) == Some(std::cmp::Ordering::Less);
        fp.exact() && outside
    }
}

fn word(bytes: &[u8], index: usize) -> u32 {
    let at = index * 4;
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;
    use runtime::Guest;
    use runtime::guest::Permissions;

    const ENTRY: u32 = 0x0060_3000;
    const POINT: u32 = 0x0060_4000;
    const ARRAY: u32 = 0x0060_5000;
    const HEADERS: u32 = 0x0060_6000;
    const LIST: u32 = 0x0060_7000;
    const BODY: u32 = 0x0060_8000;
    const OTHER: u32 = BODY + 0x100;
    const HANDLE: u32 = 0x8010_0000;

    fn setup() -> (CpuAbi, Guest) {
        let mut g = Guest::new();
        g.map(0x0040_0000, 0x0030_0000, 0x0040_0000, Permissions::RW)
            .unwrap();
        let c = CpuAbi {
            esp: ENTRY - super::super::FRAME - 16,
            mxcsr: 0x1fa0,
            ecx: HANDLE,
            ..CpuAbi::default()
        };
        for (at, value) in [
            (ENTRY, sphere_contact::AFTER_VOLUME),
            (ENTRY + 8, POINT),
            (ENTRY + 12, 0.5f32.to_bits()),
            (ENTRY + 0x20, ENTRY + 0x24 + 0x168),
            (OBJECTS, ARRAY),
            (ARRAY + 0x44, HEADERS),
            (HEADERS + 8, BODY),
            (BODY + 0x0c, u32::MAX),
            (BODY + 0x40, 2.0f32.to_bits()),
            (BODY + 0x4c, 0.5f32.to_bits()),
        ] {
            g.set_u32(at, value).unwrap();
        }
        (c, g)
    }

    #[test]
    fn object_clip_keeps_tangents_siblings_and_nonfinite_bounds() {
        let (mut c, mut g) = setup();
        let query = Query::read(&c, &g).unwrap();
        assert!(query.object_disjoint(&g, HANDLE));
        g.set_u32(BODY + 0xc, HANDLE + 1).unwrap();
        assert!(!query.object_disjoint(&g, HANDLE));
        g.set_u32(BODY + 0xc, u32::MAX).unwrap();
        for x in [1.0f32, 0.8, f32::NAN, f32::INFINITY] {
            g.set_u32(BODY + 0x40, x.to_bits()).unwrap();
            assert!(!query.object_disjoint(&g, HANDLE));
        }
        c.mxcsr |= 0x2000;
        assert!(Query::read(&c, &g).is_none());
        c.mxcsr = 0x1fa0;
        g.set_u32(ENTRY + 0x20, ENTRY + 0x180).unwrap();
        assert!(Query::read(&c, &g).is_none());
        g.set_u32(ENTRY + 0x20, ENTRY + 0x24 + 0x168).unwrap();
        g.set_u32(ENTRY, 0x1234).unwrap();
        assert!(Query::read(&c, &g).is_none());
    }

    #[test]
    fn instance_clip_keeps_tangents_and_nonfinite_bounds() {
        const PLACEMENTS: u32 = 0x0060_9000;
        const AT: u32 = PLACEMENTS + 0x58 * 3 + 0x3c;
        let (c, mut g) = setup();
        for (at, value) in [
            (super::super::STRUCTURE, ARRAY + 0x200),
            (ARRAY + 0x200 + 0x144, PLACEMENTS),
            (AT, 2.0f32.to_bits()),
            (AT + 12, 0.5f32.to_bits()),
        ] {
            g.set_u32(at, value).unwrap();
        }
        let query = Query::read(&c, &g).unwrap();
        assert!(query.instance_disjoint(&g, 3));
        for x in [1.0f32, 0.8, f32::NAN, f32::INFINITY] {
            g.set_u32(AT, x.to_bits()).unwrap();
            assert!(!query.instance_disjoint(&g, 3));
        }
    }

    #[test]
    fn object_clip_leaves_precision_changes_to_the_filtered_call() {
        let (mut c, mut g) = setup();
        // 2.1f squared rounds. A filtered-out object would never do it.
        g.set_u32(BODY + 0x40, 2.1f32.to_bits()).unwrap();
        assert!(Query::read(&c, &g).unwrap().object_disjoint(&g, HANDLE));
        c.mxcsr &= !0x20;
        assert!(Query::read(&c, &g).is_none());
        assert_eq!(c.mxcsr, 0x1f80);
    }

    #[test]
    fn object_clip_marks_culled_links_and_dispatches_the_first_possible_hit() {
        use super::super::{OBJECT_COUNTER, OBJECT_MARKS, OBJECT_TEST, object};
        let (mut c, mut g) = setup();
        c.ebp = ARRAY;
        c.esi = 0;
        c.ebx = 8;
        for (at, value) in [
            (OBJECT_COUNTER, 77),
            (ARRAY + 0x24, 12),
            (ARRAY + 0x44, LIST),
            (OBJECTS, ARRAY + 0x100),
            (ARRAY + 0x144, HEADERS),
            (LIST + 4, HANDLE),
            (LIST + 8, 1),
            (LIST + 16, HANDLE + 1),
            (LIST + 20, u32::MAX),
            (HEADERS + 20, OTHER),
            (OTHER + 0xc, u32::MAX),
            (OTHER + 0x40, 1.0f32.to_bits()),
            (OTHER + 0x4c, 0.5f32.to_bits()),
        ] {
            g.set_u32(at, value).unwrap();
        }
        let t = object(&mut c, &mut g).unwrap();
        assert_eq!(t.target_pc, OBJECT_TEST);
        assert_eq!(g.u32(c.esp + 4).unwrap(), HANDLE + 1);
        assert_eq!(g.u32(OBJECT_MARKS).unwrap(), 77);
        assert_eq!(g.u32(OBJECT_MARKS + 4).unwrap(), 77);
    }
}
