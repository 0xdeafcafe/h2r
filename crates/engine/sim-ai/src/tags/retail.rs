//! What retail reads where a view holds nothing: a tag the views do not hold (a group the view
//! was not read for, a tag the index does not place), a global the views were not read with (no
//! map's tags, as the lifecycle entries get) or an index past a block. Retail's reads check none
//! of that: `tag_get` is `[[0x4e3b44] + (tag & 0xffff) * 16 + 8]` whatever the tag's group, and a
//! block's element is its pointer plus the index times the stride. Each read here is that read of
//! guest memory through the installed reader ([`crate::guest::guest_bytes`]); one that faults is
//! zero, as an unmapped guest read is. The callers leave a gap once per site before they read.

use sim_tags::{Decode, Fault, TagBytes, TagLoc};

/// `[0x4e3b44]`: the tag index, 16 bytes a tag, the definition at `+8`.
pub(crate) const TAG_INDEX: u32 = 0x004e_3b44;
/// `[0x4e0350]`: the scenario.
pub(crate) const SCENARIO: u32 = 0x004e_0350;
/// `[0x4e0348]`: the structure bsp.
pub(crate) const BSP: u32 = 0x004e_0348;
/// `[0x4e034c]`: the globals tag.
pub(crate) const GLOBALS: u32 = 0x004e_034c;

fn read<const N: usize>(at: u32) -> [u8; N] {
    let mut b = [0u8; N];
    crate::guest::guest_bytes(at, &mut b);
    b
}

pub(crate) fn u32(at: u32) -> u32 {
    u32::from_le_bytes(read(at))
}

pub(crate) fn i32(at: u32) -> i32 {
    i32::from_le_bytes(read(at))
}

pub(crate) fn f32(at: u32) -> f32 {
    f32::from_le_bytes(read(at))
}

pub(crate) fn i16(at: u32) -> i16 {
    i16::from_le_bytes(read(at))
}

pub(crate) fn u8(at: u32) -> u8 {
    read::<1>(at)[0]
}

/// `tag_get`: the definition of the tag in slot `tag & 0xffff`, whatever its group.
pub(crate) fn definition(tag: u32) -> u32 {
    u32(u32(TAG_INDEX).wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
}

/// The element `index` of the block whose pointer is at `pointer_at`, `T::SIZE` bytes an element:
/// before or past the block's count as the index says.
pub(crate) fn element<T: Decode>(pointer_at: u32, index: i32) -> T {
    decode(u32(pointer_at).wrapping_add((index as u32).wrapping_mul(T::SIZE)))
}

/// `T` decoded from guest memory at `at`, its unreadable bytes zero.
pub(crate) fn decode<T: Decode>(at: u32) -> T {
    match T::decode(&Guest, at) {
        Ok(t) => t,
        // `Guest::read` never refuses.
        Err(_) => unreachable!("the guest's tag bytes read every address"),
    }
}

/// Guest memory as tag bytes: every read answers, zero where the guest's faults.
struct Guest;

impl TagBytes for Guest {
    fn tag_count(&self) -> u32 {
        0
    }
    fn locate(&self, _: u16) -> Result<Option<TagLoc>, Fault> {
        Ok(None)
    }
    fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), Fault> {
        crate::guest::guest_bytes(at, buf);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tags::AiTags;
    use crate::tags_l2::{CharImage, Lane2Tags, RawBlock};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    /// Guest memory of the words put: every other byte faults, as an unmapped read does.
    #[derive(Default)]
    struct Words(BTreeMap<u32, u8>);

    impl Words {
        fn put(&mut self, at: u32, v: u32) -> &mut Self {
            for (i, b) in v.to_le_bytes().into_iter().enumerate() {
                self.0.insert(at + i as u32, b);
            }
            self
        }
        fn put_f32(&mut self, at: u32, v: f32) -> &mut Self {
            self.put(at, v.to_bits())
        }
        /// `f` with gaps carried on and this memory as the thread's guest.
        fn run<R>(self, f: impl FnOnce() -> R) -> R {
            let bytes = Arc::new(self.0);
            let reader: crate::guest::GuestReader = Arc::new(move |addr, buf: &mut [u8]| -> Result<(), guest_layout::Fault> {
                for (i, b) in buf.iter_mut().enumerate() {
                    let at = addr.wrapping_add(i as u32);
                    *b = *bytes.get(&at).ok_or(guest_layout::Fault { addr: at, len: 1, write: false })?;
                }
                Ok(())
            });
            crate::guest::with_thread_reader(reader, || logging::gap::carry_on(f))
        }
    }

    /// A tag index at `0x10000` whose slot 5 has its definition at `0x20000`.
    fn tag5() -> Words {
        let mut w = Words::default();
        w.put(TAG_INDEX, 0x1_0000).put(0x1_0000 + 5 * 16 + 8, 0x2_0000);
        w
    }

    #[test]
    fn a_definition_the_views_do_not_hold_reads_the_tags_words_as_retail() {
        let mut w = tag5();
        w.put(0x2_0000 + 0xbc, 0x0008_0000).put_f32(0x2_0000 + 0x238, 2.5).put(0x2_0000 + 0xe6, 0x0000_0007);
        let (flags, f238, limit) = w.run(|| {
            let t = AiTags::default();
            (t.unit_definition_flags(0xabcd_0005), t.unit_definition_f238(0xabcd_0005), t.item_definition_limit(0xabcd_0005))
        });
        assert_eq!((flags, f238, limit), (0x0008_0000, 2.5, 7));
    }

    #[test]
    fn views_with_no_globals_tag_read_the_globals_as_retail() {
        let mut w = Words::default();
        w.put(GLOBALS, 0x3_0000).put(0x3_0000 + 0xc8, 1).put(0x3_0000 + 0xcc, 0x3_1000);
        w.put_f32(0x3_1000 + 0x158, 2.0).put_f32(0x3_1000 + 0x15c, 3.0).put(0x3_1000 + 0x120, 0);
        let (hold, ai) = w.run(|| (AiTags::default().hold(), AiTags::default().scenario_ai()));
        assert_eq!(hold, Some((2.0, 3.0)));
        assert_eq!(ai, None);
        // No globals tag at all: `[0x4e034c]` is null and every read of it zero, as retail's.
        assert_eq!(Words::default().run(|| AiTags::default().hold()), None);
    }

    #[test]
    fn a_squad_past_the_views_block_reads_past_it_as_retail() {
        let mut w = Words::default();
        w.put(SCENARIO, 0x4_0000).put(0x4_0000 + 0x244, 0x4_1000).put(0x4_1000 + 3 * 0x7c + 0x28, 9);
        assert_eq!(w.run(|| AiTags::default().squad_level(3)), 9);
    }

    #[test]
    fn views_with_no_bsp_read_the_bsps_planes_as_retail() {
        let mut w = Words::default();
        w.put(BSP, 0x5_0000).put(0x5_0000 + 0x68, 0x5_1000);
        let p = 0x5_1000 + 2 * 0x18;
        w.put(p, 0).put_f32(p + 4, 1.0).put_f32(p + 8, 0.0).put_f32(p + 0xc, 0.0).put_f32(p + 0x10, 4.0).put(p + 0x14, 0);
        w.put(0x5_0000 + 0xa0, 0x5_2000).put(0x5_2000 + 0xb0 + 0x70, 0x0000_0042);
        let (plane, region) = w.run(|| (AiTags::default().scenario_plane(0x82), AiTags::default().scenario_region_plane(1)));
        assert_eq!(plane, Some([1.0, 0.0, 0.0, 4.0]));
        assert_eq!(region, 0x42);
    }

    #[test]
    fn views_with_no_bsp_hear_through_no_cluster() {
        let s = logging::gap::carry_on(|| Lane2Tags::default().bsp_sound(0x249c20).clone());
        assert_eq!((s.clusters, s.coarse_at), (0, 0));
    }

    #[test]
    fn a_looping_chain_ends_and_a_tag_that_is_no_character_reads_as_retail() {
        let block = RawBlock { count: 0, stride: 0xc, data: Vec::new() };
        let mut image = CharImage { parent: 0x0000_0007, blocks: BTreeMap::new() };
        image.blocks.insert(0x34, block.clone());
        let mut looped = image.clone();
        looped.parent = 0x0000_0006;
        let l2 = Lane2Tags::default().with_char(6, image).with_char(7, looped);
        assert_eq!(logging::gap::carry_on(|| l2.chain_block(6, 0x34, 0).cloned()), None);

        // Slot 5 is no character in the views: its count at `+0x2c` and element 1 come from the guest.
        let mut w = tag5();
        w.put(0x2_0000 + 0x2c, 2).put(0x2_0000 + 0x30, 0x2_1000).put(0x2_1000 + 0xc, 0x77).put(0x2_1000 + 0x10, 0).put(0x2_1000 + 0x14, 0);
        let (count, e) = w.run(|| (Lane2Tags::default().char_count(5, 0x2c), Lane2Tags::default().char_element(5, 0x2c, 1)));
        assert_eq!(count, 2);
        assert_eq!(e, [0x77, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    /// Views of a bsp of three clusters whose sound tables hold no pair: `coarse`, `fine` as given.
    fn sound(fine: Option<crate::tags_l2::FineAudibility>) -> AiTags {
        let mut t = AiTags::default();
        let s = crate::tags_l2::BspSound { clusters: 3, fine, coarse: Some(Vec::new()), coarse_at: 0x6_0000, rows: Vec::new() };
        t.l2 = Lane2Tags::default().with_bsp_sound(s);
        t
    }

    /// `249ed0`, `249c20`, `249d60`: a cluster pair past the bsp's tables reads the byte or word the pair names
    /// past them in guest memory (pair 0, 2 of three clusters is pair 1), a gap each.
    #[test]
    fn a_sound_pair_past_the_bsps_tables_reads_the_guests_bytes_there() {
        let fine = crate::tags_l2::FineAudibility { near: 0.0, far: 10.0, bits: Vec::new(), distance: Vec::new(), bits_at: 0x7_0000, dist_at: 0x8_0000 };
        let mut w = Words::default();
        w.put(0x6_0000, 0x0000_8500).put(0x7_0000, 1 << 1).put(0x8_0000, 0x0000_ff00);
        let (coarse, deaf, distance) = w.run(|| {
            let with_fine = sound(Some(fine));
            (crate::perception::sound_coarse(&sound(None), 0, 2), crate::perception::sound_deafened(&with_fine, 0, 2), crate::perception::sound_distance(&with_fine, 0, 2))
        });
        assert_eq!(coarse, 0x85);
        assert!(deaf);
        assert_eq!(distance, 256.0);
    }
}
