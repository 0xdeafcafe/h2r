//! Object lighting cache lookup and the render setup's lighting copies.

use super::staged::Staged;
use super::*;
use engine::light_constants::{Error, Fpu};
use engine::render::object_lighting;

const LIGHTING_CACHE: u32 = 0x0050_9434;
const DEFAULT_LIGHTING: u32 = 0x004d_e2f4;
const ACTIVE_BSP: u32 = 0x004e_0348;

/// The float state the setup runs under: it refuses any other
/// (`setup`'s `fp_supported` and x87 control checks).
const SETUP_FPU: Fpu = Fpu {
    mxcsr: 0x1f80,
    x87_control: 0x027f,
};

fn refused(e: Error) -> Refusal {
    match e {
        Error::Memory(_) => Refusal::Memory,
        _ => Refusal::Unsupported,
    }
}

/// The object's lighting record (`0x0003ddd0`,
/// [`object_lighting::record`]): its own, a new one or the oldest taken
/// over. A full cache with nothing old enough gives none, which the guest
/// body owns.
pub(super) fn cache(m: &mut Staged<'_>, handle: u32) -> Result<u32> {
    let header = ptr(m, LIGHTING_CACHE)?;
    let pool = Pool::read(m, header, 0x100)?;
    let record = object_lighting::record(m, handle, SETUP_FPU).map_err(refused)?;
    if record == NONE {
        return Err(Refusal::Lighting(LightingRefusal::CacheFull {
            object: handle,
        }));
    }
    at(pool.data, (record & 0xffff) * pool.stride)
}

pub(super) fn refresh(
    m: &mut Staged<'_>,
    handle: u32,
    body: u32,
    definition: u32,
    entry: u32,
    frame: u32,
    pixels: f32,
) -> Result<()> {
    if m.u8(at(definition, 0x1c)?)? & 1 != 0 {
        object_lighting::colours(m, handle, true, SETUP_FPU).map_err(refused)?;
    }
    let source = if m.u8(at(body, 7)?)? & 1 != 0 {
        at(ptr(m, DEFAULT_LIGHTING)?, 0x1c)?
    } else {
        let bsp_light = m.u16(at(body, 0xd0)?)?;
        if bsp_light != u16::MAX {
            let block = ptr(m, ACTIVE_BSP)?;
            let count = m.u32(at(block, 0x22c)?)?;
            if u32::from(bsp_light) >= count {
                return Err(Refusal::Lighting(LightingRefusal::BspLight {
                    object: handle,
                    index: bsp_light,
                    count,
                }));
            }
            at(ptr(m, at(block, 0x230)?)?, u32::from(bsp_light) * 0x5c + 8)?
        } else {
            let root = lights::root_owner(m, handle)?;
            if root == handle {
                return match light_sample(m, entry, body, frame, pixels)? {
                    Sample::Kept => Ok(()),
                    Sample::Due { period } => Err(Refusal::Lighting(LightingRefusal::SampleDue {
                        object: handle,
                        record: entry,
                        last: m.u32(at(entry, 8)?)?,
                        frame,
                        sampled: m.u8(at(entry, 2)?)?,
                        lit: m.u8(at(entry, 3)?)?,
                        period,
                        pixels: pixels.to_bits(),
                    })),
                };
            }
            Pool::read(m, ptr(m, OBJECTS)?, 12)?.body(m, root)?;
            let root_entry = cache(m, root)?;
            let owner = m.u32(at(entry, 4)?)?;
            if owner != handle {
                return Err(Refusal::Lighting(LightingRefusal::ChildOwner {
                    object: handle,
                    owner,
                }));
            }
            let sample = m.bytes(at(root_entry, 0x1c)?, 0x14)?;
            m.write(at(entry, 0x30)?, &sample)?;
            m.write(at(entry, 0x1c)?, &sample)?;
            at(root_entry, 0x54)?
        }
    };
    let light = m.bytes(source, 0x54)?;
    m.write(at(entry, 0x54)?, &light)?;
    Ok(())
}

/// What `0x0003dfe0` does with a root's record this frame, as far as the
/// setup builds it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sample {
    /// Sampled this frame (`0x0003e009`); a lit, sampled record of a body
    /// that holds its sample (`+0xc1` bit 0, `0x0003e06f`); or a record
    /// with no sample yet (`+2` clear) whose last try (`+8`) is younger
    /// than its period.
    Kept,
    /// What `0x0003dfe0` would write: a sample (never sampled, `+8` -1, or
    /// older than `period` frames), or the light `+0x54` it rebuilds from
    /// a sampled record (`+2` set) at `0x0003e309`.
    Due { period: u32 },
}

fn light_sample(
    m: &dyn GuestMemory,
    entry: u32,
    body: u32,
    frame: u32,
    pixels: f32,
) -> Result<Sample> {
    let last_sample = m.u32(at(entry, 8)?)?;
    if last_sample == frame {
        return Ok(Sample::Kept);
    }
    let mut period = 60;
    for (threshold, frames) in [
        (0x0045_e17c, 3),
        (0x0045_e314, 6),
        (0x0044_5420, 9),
        (0x0045_dc94, 15),
        (0x0045_dc00, 45),
    ] {
        if pixels > m.f32(threshold)? {
            period = frames;
            break;
        }
    }
    // 0x0003e03d..0x0003e06f: a lit and sampled record whose body holds
    // its sample takes none. Any other sampled record gets its light
    // rebuilt (0x0003e16f..0x0003e30e), due or not.
    if m.u8(at(entry, 2)?)? != 0 {
        let kept = m.u8(at(entry, 3)?)? != 0 && m.u8(at(body, 0xc1)?)? & 1 != 0;
        return Ok(if kept {
            Sample::Kept
        } else {
            Sample::Due { period }
        });
    }
    let age = frame.wrapping_sub(last_sample) as i32;
    let age = if age < 0 { 1 } else { age };
    Ok(if last_sample != NONE && age <= period as i32 {
        Sample::Kept
    } else {
        Sample::Due { period }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const ENTRY: u32 = 0x1000;
    const BODY: u32 = 0x2000;

    /// A record and body, and the period thresholds: above 100 pixels a
    /// sample lasts 3 frames, at 1 pixel or below 60.
    fn fixture(last: u32, sampled: u8, lit: u8, holds: u8) -> FakeGuest {
        let mut m = FakeGuest::new();
        m.map(ENTRY, 0x100)
            .map(BODY, 0x200)
            .map(0x0044_5000, 0x1000)
            .map(0x0045_d000, 0x2000)
            .put_u32(ENTRY + 8, last)
            .put_u8(ENTRY + 2, sampled)
            .put_u8(ENTRY + 3, lit)
            .put_u8(BODY + 0xc1, holds)
            .put_f32(0x0045_e17c, 100.0)
            .put_f32(0x0045_e314, 50.0)
            .put_f32(0x0044_5420, 20.0)
            .put_f32(0x0045_dc94, 10.0)
            .put_f32(0x0045_dc00, 1.0);
        m
    }

    #[test]
    fn a_record_never_sampled_is_due_whatever_its_size() {
        let m = fixture(NONE, 0, 0, 0);
        assert_eq!(
            light_sample(&m, ENTRY, BODY, 40, 200.0),
            Ok(Sample::Due { period: 3 })
        );
        assert_eq!(
            light_sample(&m, ENTRY, BODY, 40, 0.5),
            Ok(Sample::Due { period: 60 })
        );
    }

    #[test]
    fn a_sample_lasts_its_period_by_pixels() {
        let m = fixture(30, 0, 0, 0);
        assert_eq!(
            light_sample(&m, ENTRY, BODY, 30, 200.0),
            Ok(Sample::Kept),
            "sampled this frame"
        );
        assert_eq!(light_sample(&m, ENTRY, BODY, 33, 200.0), Ok(Sample::Kept));
        assert_eq!(
            light_sample(&m, ENTRY, BODY, 34, 200.0),
            Ok(Sample::Due { period: 3 })
        );
        assert_eq!(light_sample(&m, ENTRY, BODY, 45, 15.0), Ok(Sample::Kept));
        assert_eq!(
            light_sample(&m, ENTRY, BODY, 46, 15.0),
            Ok(Sample::Due { period: 15 })
        );
        assert_eq!(
            light_sample(&m, ENTRY, BODY, 20, 200.0),
            Ok(Sample::Kept),
            "a stamp in the future counts as 1"
        );
    }

    /// `0x0003e03d..0x0003e06f`: only a lit, sampled record whose body
    /// holds its sample takes nothing; any other sampled record has its
    /// light rebuilt at `0x0003e309`.
    #[test]
    fn a_sampled_record_is_kept_only_lit_and_held() {
        assert_eq!(
            light_sample(&fixture(30, 1, 1, 1), ENTRY, BODY, 31, 200.0),
            Ok(Sample::Kept)
        );
        assert_eq!(
            light_sample(&fixture(30, 1, 0, 1), ENTRY, BODY, 31, 200.0),
            Ok(Sample::Due { period: 3 })
        );
        assert_eq!(
            light_sample(&fixture(30, 1, 1, 0), ENTRY, BODY, 31, 200.0),
            Ok(Sample::Due { period: 3 })
        );
    }

    /// The one_frame panic names the source and its values.
    #[test]
    fn a_due_sample_names_the_object_and_its_record() {
        let why = Refusal::Lighting(LightingRefusal::SampleDue {
            object: 0xe272_0003,
            record: 0x0123_4500,
            last: NONE,
            frame: 7,
            sampled: 0,
            lit: 0,
            period: 60,
            pixels: 0.5f32.to_bits(),
        });
        let text = format!("{why:?}");
        assert!(
            text.contains(
                "sample due: 0xe2720003's record 0x1234500 last sampled at frame -1 (now 7"
            ),
            "{text}"
        );
        assert!(text.contains("at 0.5 pixels"), "{text}");
        assert!(text.contains("0x0003dfe0 is not built"), "{text}");
    }
}
