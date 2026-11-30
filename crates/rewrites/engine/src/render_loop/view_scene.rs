//! The per-view setup of `render_view_scene` (`0x0002ba10`) that the
//! native frame writes itself, in the original's order: the light render
//! fields (`0x000c15a0`), the pixel scales (`0x0001beb0`), the movie
//! overlay's list (`0x0002bc48..0x0002bc5c`), the first-person item reset
//! (`0x0003fd70`) and the visible-cluster bits (`0x0003f3f0`). The audit
//! that found them is docs/rewrites/native-render/notes/2026-11-28-one-frame-audit.md.
//!
//! Every address here is a research point from the read of the 1.0 XBE;
//! no game data.

use guest_layout::datum::DatumArray;
use guest_layout::memory::{GuestMemory, MemFault};

use crate::light_constants::{Error, Fpu, Sse, X87};
use crate::render::light;

/// The render camera: position `+0`, viewport `+0x30` (i16 top, left,
/// bottom, right).
const CAMERA: u32 = 0x004b_9da0;
const CAMERA_TOP: u32 = CAMERA + 0x30;
const CAMERA_BOTTOM: u32 = CAMERA + 0x34;
/// The cinematic globals; their byte `+5` doubles the last pixel scale.
const CINEMATIC: u32 = 0x0051_0c50;
const TAGS: u32 = 0x004e_3b44;

const ZERO_F: u32 = 0;
const ONE: u32 = 0x0045_dbc0;
const HALF: u32 = 0x0045_dbbc;
const TWO: u32 = 0x0045_dc0c;
const FOUR: u32 = 0x0045_dc10;
const FIVE: u32 = 0x0045_dbf0;
const TEN: u32 = 0x0045_dc00;
/// The smallest falloff range `0x000c0a50` divides by.
const MIN_RANGE: u32 = 0x0045_dc68;

/// `0x0002baba`: the byte the light gather reads to take its source
/// visibility from the main view; each view starts it clear.
pub const NO_SOURCE_VIS: u32 = 0x004b_a010;

/// `0x0001beb0`'s seven floats: `1/h, 0, 0, 2/h, 4/h, 0, 1/h` for the
/// render camera's viewport height `h`, the last doubled while the
/// cinematic byte is set. The section LOD and decorator size read them.
pub const PIXEL_SCALES: u32 = 0x0048_5b28;

/// `0x0003fd70`'s tables: sixteen first-person records, their count, eight
/// light slots of `0x408` bytes (handle `+0`, u16 count `+4`) and the
/// slot count.
pub const FIRST_PERSON_RECORDS: u32 = 0x004c_8740;
pub const FIRST_PERSON_RECORD_COUNT: u32 = 0x0050_943c;
pub const FIRST_PERSON_SLOTS: u32 = 0x004c_6b00;
pub const FIRST_PERSON_SLOT_SIZE: u32 = 0x408;
pub const FIRST_PERSON_SLOT_COUNT: u32 = 0x0050_9440;
const FIRST_PERSON_RECORD_SLOTS: u32 = 16;
const FIRST_PERSON_LIGHT_SLOTS: u32 = 8;

/// `0x0002bc48..0x0002bc5c`: the structure-miss count, the movie
/// overlay's list count, its default light and the light's draw callback.
pub const STRUCTURE_MISSES: u32 = 0x004e_64a8;
pub const MOVIE_LIST_COUNT: u32 = 0x004e_92e0;
pub const MOVIE_LIGHT: u32 = 0x004e_9268;
pub const MOVIE_CALLBACK: u32 = 0x0015_6b30;

/// `0x0003f3f0`'s bits, one per visible cluster (512 clusters); the frame
/// begin clears them.
pub const VISIBLE_CLUSTER_BITS: u32 = 0x004c_56c0;
pub const VISIBLE_CLUSTER_LIMIT: u16 = 512;

/// A light's flag (`+2`, u16) that `0x000c15a0` refreshes its render
/// fields for.
pub const VIEW_FIELDS: u16 = 0x0002;

/// The falloff tables `0x000c12d0` hands `0x000c0a50`: five floats each,
/// indexed by the `ligh` tag's i16 at `+0xb8`, `+0xba` and `+0xbc`.
const TABLE_WEIGHT: u32 = 0x0044_05f0;
const TABLE_SHADOW: u32 = 0x0044_0604;
const TABLE_NEAR: u32 = 0x0044_0618;
const TABLE_DETAIL: u32 = 0x0044_062c;
const TABLE_HALF: u32 = 0x0044_0640;

/// `0x0001beb0`.
pub fn pixel_scales(m: &mut dyn GuestMemory, fpu: Fpu) -> Result<(), Error> {
    let mut sse = Sse { mxcsr: fpu.mxcsr };
    let top = i32::from(m.u16(CAMERA_TOP)? as i16);
    let bottom = i32::from(m.u16(CAMERA_BOTTOM)? as i16);
    let height = sse.int(bottom.wrapping_sub(top))?;
    let two = m.u32(TWO)?;
    let half = sse.div(two, height)?;
    m.set_u32(PIXEL_SCALES + 0xc, half)?;
    let zero = sse.div(ZERO_F, height)?;
    let unit = sse.div(m.u32(ONE)?, height)?;
    let quarter = sse.div(m.u32(FOUR)?, height)?;
    m.set_u32(PIXEL_SCALES, unit)?;
    m.set_u32(PIXEL_SCALES + 0x4, zero)?;
    m.set_u32(PIXEL_SCALES + 0x8, zero)?;
    m.set_u32(PIXEL_SCALES + 0x10, quarter)?;
    m.set_u32(PIXEL_SCALES + 0x14, zero)?;
    m.set_u32(PIXEL_SCALES + 0x18, unit)?;
    let cinematic = m.u32(CINEMATIC)?;
    if cinematic != 0 && m.u8(cinematic.wrapping_add(5))? != 0 {
        let doubled = sse.mul(unit, two)?;
        m.set_u32(PIXEL_SCALES + 0x18, doubled)?;
    }
    Ok(())
}

/// `0x0003fd70`.
pub fn reset_first_person(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    for i in 0..FIRST_PERSON_RECORD_SLOTS {
        m.set_u32(FIRST_PERSON_RECORDS + 4 * i, u32::MAX)?;
    }
    m.set_u32(FIRST_PERSON_RECORD_COUNT, 0)?;
    for i in 0..FIRST_PERSON_LIGHT_SLOTS {
        let slot = FIRST_PERSON_SLOTS + FIRST_PERSON_SLOT_SIZE * i;
        m.set_u32(slot, u32::MAX)?;
        m.set_u16(slot + 4, 0)?;
    }
    m.set_u32(FIRST_PERSON_SLOT_COUNT, 0)
}

/// `0x0002bc48..0x0002bc5c`, before the scene: the structure misses and
/// the movie list start at zero, then its light is the default one
/// (`0x0002c3b0`) with the overlay's callback in its `+4`.
pub fn reset_scene_lists(m: &mut dyn GuestMemory, fpu: Fpu) -> Result<(), Error> {
    m.set_u32(STRUCTURE_MISSES, 0)?;
    m.set_u32(MOVIE_LIST_COUNT, 0)?;
    crate::render::object_lighting::default_light(m, MOVIE_LIGHT, fpu)?;
    m.set_u32(MOVIE_LIGHT + 4, MOVIE_CALLBACK)?;
    Ok(())
}

/// `0x0003f3f0`: sets the bit of each of the view's visible clusters.
pub fn mark_visible_clusters(m: &mut dyn GuestMemory, clusters: &[u16]) -> Result<(), MemFault> {
    for &cluster in clusters {
        assert!(cluster < VISIBLE_CLUSTER_LIMIT, "one_frame: visible cluster {cluster} past the cluster bits");
        let word = VISIBLE_CLUSTER_BITS + 4 * u32::from(cluster >> 5);
        let bits = m.u32(word)? | 1 << (cluster & 31);
        m.set_u32(word, bits)?;
    }
    Ok(())
}

/// `0x000c15a0`: every live light with [`VIEW_FIELDS`] gets its render
/// fields for this view's camera (`0x000c12d0`).
pub fn light_fields(m: &mut dyn GuestMemory, fpu: Fpu) -> Result<(), Error> {
    let array = DatumArray::at(m.u32(light::ARRAY_POINTER)?);
    let mut next = array.next_index(m, 0)?;
    while let Some(index) = next {
        let record = array.element_addr(m, index)?;
        if m.u16(record.wrapping_add(2))? & VIEW_FIELDS != 0 {
            record_fields(m, record, fpu)?;
        }
        next = array.next_index(m, index + 1)?;
    }
    Ok(())
}

/// `0x000c12d0` for the light at `record`: five falloffs of the distance
/// from the camera to the sphere at `+0x28` (radius `+0x34`), stored at
/// `+0x100`, `+0xf8`, `+0xfc`, `+0x104` and `+0x108`, then `+0xf8` capped
/// by `+0x100` and `+0x104` by `+0xf8`.
fn record_fields(m: &mut dyn GuestMemory, record: u32, fpu: Fpu) -> Result<(), Error> {
    let at = |offset: u32| record.wrapping_add(offset);
    let definition = m.u32(at(4))? & 0xffff;
    let tags = m.u32(TAGS)?;
    let tag = m.u32(tags.wrapping_add(definition << 4).wrapping_add(8))?;
    let index = |offset: u32| -> Result<i32, MemFault> {
        Ok(i32::from(m.u16(tag.wrapping_add(offset))? as i16))
    };
    let (weight_at, shadow_at, detail_at) = (index(0xb8)?, index(0xba)?, index(0xbc)?);
    let radius = m.u32(at(0x34))?;
    let (ten, five, one) = (m.u32(TEN)?, m.u32(FIVE)?, m.u32(ONE)?);
    let sphere = at(0x28);
    let weight = falloff(m, fpu, sphere, radius, ten, weight_at, TABLE_WEIGHT)?;
    m.set_u32(at(0x100), weight)?;
    let shadow = falloff(m, fpu, sphere, radius, five, shadow_at, TABLE_SHADOW)?;
    m.set_u32(at(0xf8), shadow)?;
    let near = falloff(m, fpu, sphere, radius, radius, shadow_at, TABLE_NEAR)?;
    m.set_u32(at(0xfc), near)?;
    let detail = falloff(m, fpu, sphere, radius, one, detail_at, TABLE_DETAIL)?;
    m.set_u32(at(0x104), detail)?;
    let mut sse = Sse { mxcsr: fpu.mxcsr };
    let half = sse.mul(radius, m.u32(HALF)?)?;
    let last = falloff(m, fpu, sphere, radius, half, 0, TABLE_HALF)?;
    m.set_u32(at(0x108), last)?;
    if sse.above(shadow, weight)? {
        m.set_u32(at(0xf8), weight)?;
    }
    let shadow = m.u32(at(0xf8))?;
    if sse.above(detail, shadow)? {
        m.set_u32(at(0x104), shadow)?;
    }
    Ok(())
}

/// `0x000c0a50`: `1 - clamp(v / max(range, MIN), 0, 1)` for `v` the
/// camera's distance to `sphere` less `radius` and `table[index]`, the
/// distance on the x87, the rest SSE.
fn falloff(m: &dyn GuestMemory, fpu: Fpu, sphere: u32, radius: u32, range: u32, index: i32,
    table: u32) -> Result<u32, Error> {
    use x87::abi::arith_op::{ADD, MUL, SUB};
    let mut x = X87::new(fpu.x87_control);
    for axis in 0..3 {
        x.fld(m.u32(sphere.wrapping_add(4 * axis))?)?;
        x.arith_m(SUB, m.u32(CAMERA + 4 * axis)?)?;
    }
    x.fld_st(0)?;
    x.arith_reg(MUL, 0, 1, false)?;
    x.fld_st(3)?;
    x.arith_reg(MUL, 0, 4, false)?;
    x.arith_reg(ADD, 1, 0, true)?;
    x.fld_st(2)?;
    x.arith_reg(MUL, 0, 3, false)?;
    x.arith_reg(ADD, 1, 0, true)?;
    x.unary(x87::abi::unary_op::SQRT)?;
    x.fstp_st(3)?;
    x.fstp_st(0)?;
    x.fstp_st(0)?;
    x.arith_m(SUB, radius)?;
    x.arith_m(SUB, m.u32(table.wrapping_add((index as u32).wrapping_mul(4)))?)?;
    let distance = x.fstp_m32()?;

    let mut sse = Sse { mxcsr: fpu.mxcsr };
    let min = m.u32(MIN_RANGE)?;
    let one = m.u32(ONE)?;
    let range = if sse.above(range, min)? { range } else { min };
    let ratio = sse.div(distance, range)?;
    if sse.above(0, ratio)? {
        return sse.sub(one, 0);
    }
    if sse.above(ratio, one)? {
        return sse.sub(one, one);
    }
    sse.sub(one, ratio)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::FlatMemory;

    const FPU: Fpu = Fpu { mxcsr: 0x1f80, x87_control: 0x027f };

    fn memory() -> FlatMemory {
        let mut m = FlatMemory::new(0x0040_0000, 0x0018_0000);
        for (at, v) in [(ONE, 1.0f32), (HALF, 0.5), (TWO, 2.0), (FOUR, 4.0), (FIVE, 5.0), (TEN, 10.0),
            (MIN_RANGE, 0.1)] {
            m.set_f32(at, v).unwrap();
        }
        let tables: [(u32, [f32; 5]); 5] = [
            (TABLE_WEIGHT, [20.0, 15.0, 10.0, 5.0, 0.0]),
            (TABLE_SHADOW, [15.0, 10.0, 7.0, 3.0, 0.0]),
            (TABLE_NEAR, [2.5, 2.0, 1.5, 1.0, 0.5]),
            (TABLE_DETAIL, [2.5, 2.0, 1.5, 1.0, 0.5]),
            (TABLE_HALF, [0.0; 5]),
        ];
        for (table, values) in tables {
            for (i, v) in values.into_iter().enumerate() {
                m.set_f32(table + 4 * i as u32, v).unwrap();
            }
        }
        m
    }

    #[test]
    fn pixel_scales_follow_the_viewport_height() {
        let mut m = memory();
        m.set_u16(CAMERA_TOP, 40).unwrap();
        m.set_u16(CAMERA_BOTTOM, 440).unwrap();
        pixel_scales(&mut m, FPU).unwrap();
        let scales: Vec<f32> = (0..7).map(|i| m.f32(PIXEL_SCALES + 4 * i).unwrap()).collect();
        assert_eq!(scales, [1.0 / 400.0, 0.0, 0.0, 2.0 / 400.0, 4.0 / 400.0, 0.0, 1.0 / 400.0]);

        let cinematic = 0x0050_0000;
        m.set_u32(CINEMATIC, cinematic).unwrap();
        m.set_u8(cinematic + 5, 1).unwrap();
        pixel_scales(&mut m, FPU).unwrap();
        assert_eq!(m.f32(PIXEL_SCALES + 0x18).unwrap(), 2.0 / 400.0);
    }

    #[test]
    fn first_person_tables_start_empty_each_view() {
        let mut m = memory();
        m.set_u32(FIRST_PERSON_SLOT_COUNT, 5).unwrap();
        m.set_u32(FIRST_PERSON_RECORD_COUNT, 3).unwrap();
        m.set_u16(FIRST_PERSON_SLOTS + FIRST_PERSON_SLOT_SIZE * 7 + 4, 9).unwrap();
        reset_first_person(&mut m).unwrap();
        assert_eq!(m.u32(FIRST_PERSON_SLOT_COUNT).unwrap(), 0);
        assert_eq!(m.u32(FIRST_PERSON_RECORD_COUNT).unwrap(), 0);
        assert_eq!(m.u32(FIRST_PERSON_RECORDS + 4 * 15).unwrap(), u32::MAX);
        let last = FIRST_PERSON_SLOTS + FIRST_PERSON_SLOT_SIZE * 7;
        assert_eq!((m.u32(last).unwrap(), m.u16(last + 4).unwrap()), (u32::MAX, 0));
        // The word past the eighth slot is not the table's.
        assert_eq!(m.u32(last + FIRST_PERSON_SLOT_SIZE).unwrap(), 0);
    }

    #[test]
    fn scene_lists_reset_and_the_movie_light_takes_the_callback() {
        let mut m = memory();
        m.set_u32(STRUCTURE_MISSES, 7).unwrap();
        m.set_u32(MOVIE_LIST_COUNT, 0x40).unwrap();
        reset_scene_lists(&mut m, FPU).unwrap();
        assert_eq!(m.u32(STRUCTURE_MISSES).unwrap(), 0);
        assert_eq!(m.u32(MOVIE_LIST_COUNT).unwrap(), 0);
        assert_eq!(m.u32(MOVIE_LIGHT).unwrap(), u32::MAX);
        assert_eq!(m.u32(MOVIE_LIGHT + 4).unwrap(), MOVIE_CALLBACK);
        assert_eq!(m.u32(MOVIE_LIGHT + 8).unwrap(), u32::MAX);
    }

    #[test]
    fn visible_clusters_set_their_bits_and_keep_the_others() {
        let mut m = memory();
        m.set_u32(VISIBLE_CLUSTER_BITS + 4, 1).unwrap();
        mark_visible_clusters(&mut m, &[0, 33, 511, 33]).unwrap();
        assert_eq!(m.u32(VISIBLE_CLUSTER_BITS).unwrap(), 1);
        assert_eq!(m.u32(VISIBLE_CLUSTER_BITS + 4).unwrap(), 0b11);
        assert_eq!(m.u32(VISIBLE_CLUSTER_BITS + 60).unwrap(), 1 << 31);
    }

    /// A one-light array at `0x0050_0000`, its `ligh` tag at `0x0051_0000`.
    fn one_light(m: &mut FlatMemory, flags: u16, sphere: [f32; 4]) -> u32 {
        let header = 0x0050_0000;
        let data = 0x0050_1000;
        m.set_u32(light::ARRAY_POINTER, header).unwrap();
        m.set_i32(header + guest_layout::datum::layout::ELEMENT_SIZE, light::RECORD_SIZE as i32).unwrap();
        m.set_i32(header + guest_layout::datum::layout::HIGH_WATER, 1).unwrap();
        m.set_u32(header + guest_layout::datum::layout::DATA, data).unwrap();
        m.set_u32(header + guest_layout::datum::layout::BITMAP, 0x0050_0800).unwrap();
        m.set_u32(0x0050_0800, 1).unwrap();
        m.set_u16(data, 0x1234).unwrap();
        m.set_u16(data + 2, flags).unwrap();
        m.set_u32(data + 4, 0xe000_0002).unwrap();
        for (i, v) in sphere.into_iter().enumerate() {
            m.set_f32(data + 0x28 + 4 * i as u32, v).unwrap();
        }
        let tags = 0x0051_0000;
        let tag = 0x0051_1000;
        m.set_u32(TAGS, tags).unwrap();
        m.set_u32(tags + (2 << 4) + 8, tag).unwrap();
        m.set_u16(tag + 0xb8, 1).unwrap();
        m.set_u16(tag + 0xba, 2).unwrap();
        m.set_u16(tag + 0xbc, 4).unwrap();
        data
    }

    #[test]
    fn light_fields_fall_off_with_the_camera_distance() {
        let mut m = memory();
        // Distance 25 from the camera at the origin, radius 2.
        let record = one_light(&mut m, light::flags::LIVE | VIEW_FIELDS, [15.0, 20.0, 0.0, 2.0]);
        light_fields(&mut m, FPU).unwrap();
        let field = |o| m.f32(record + o).unwrap();
        // +0x100: 1 - (25 - 2 - 15) / 10.
        assert!((field(0x100) - 0.2).abs() < 1e-6);
        // +0xf8: 1 - (25 - 2 - 7) / 5 clamps to 0, under the weight.
        assert_eq!(field(0xf8), 0.0);
        // +0xfc: (25 - 2 - 1.5) / 2 clamps to 0.
        assert_eq!(field(0xfc), 0.0);
        // +0x104: (25 - 2 - 0.5) / 1 clamps to 0, already under +0xf8.
        assert_eq!(field(0x104), 0.0);
        // +0x108: range 1, (25 - 2) / 1 clamps to 0.
        assert_eq!(field(0x108), 0.0);
    }

    #[test]
    fn light_fields_cap_shadow_by_weight_and_detail_by_shadow() {
        let mut m = memory();
        // At the camera every other ratio is negative and its falloff one;
        // the weight's table entry pushes it to zero, which caps the rest.
        let record = one_light(&mut m, light::flags::LIVE | VIEW_FIELDS, [0.0, 0.0, 0.0, 1.0]);
        m.set_f32(TABLE_WEIGHT + 4, -15.0).unwrap();
        light_fields(&mut m, FPU).unwrap();
        let field = |o| m.f32(record + o).unwrap();
        // +0x100: (0 - 1 + 15) / 10 is past one: 0.
        assert_eq!(field(0x100), 0.0);
        assert_eq!(field(0xf8), 0.0);
        assert_eq!(field(0xfc), 1.0);
        assert_eq!(field(0x104), 0.0);
        assert_eq!(field(0x108), 1.0);
    }

    #[test]
    fn lights_without_the_flag_keep_their_fields() {
        let mut m = memory();
        let record = one_light(&mut m, light::flags::LIVE, [1.0, 0.0, 0.0, 1.0]);
        m.set_f32(record + 0x100, 0.75).unwrap();
        light_fields(&mut m, FPU).unwrap();
        assert_eq!(m.f32(record + 0x100).unwrap(), 0.75);
    }
}
